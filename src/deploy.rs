//! Deploying a new version while runs wait: which of them can be moved to it,
//! moved when the policy says so, and a signal that says it happened.
//!
//! The rule that decides is the one `leash migrate` applies to a single run
//! (`migrate.rs`): what a run has played or decided must still be in the
//! program, at the same place, written the same way. Here it is applied to
//! every run that waits on an earlier version, and what the program says
//! (`migrate waiting runs auto | ask | never`, §11) decides what is done with
//! those that pass it:
//!
//! - `auto`: moved, when the server starts on the new version and when
//!   `leash versions migrate` is run;
//! - `ask`: proposed. Nothing moves until the owner approves, one run
//!   (`--run ID`) or all (`--approve yes`);
//! - `never`: left where they are (the default, as before this existed).
//!
//! A run is moved under the mark that says it is played (nobody plays it
//! meanwhile), and the move is one line of its journal, written after the new
//! version is kept: a crash leaves the run on the version it was on, whole,
//! or on the new one, whole.
//!
//! A deployment is the first start of the server on a plan other than the
//! one the last start saw (or, in a folder with no record yet, other than
//! a version kept there). It is written down, in `.versions/deployments.jsonl` beside the
//! versions: `deploying` before the runs are looked at, `deployed` with what
//! was found, `delivered` once the signal `version_deployed` has been handed
//! over. A restart finds where it stopped and goes on from there, so the
//! signal is said once.

use crate::ast::{File, Policy, SignalDecl, Type, TypeDecl};
use crate::journal::Journal;
use crate::migrate::Proof;
use crate::Program;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// The signal a deployment says. Declared by the engine, in a program that
/// names it (`on signal version_deployed`, `wait for signal ...`).
pub const SIGNAL: &str = "version_deployed";
/// The type of what it carries.
pub const TYPE: &str = "VersionDeployed";
const LOG: &str = "deployments.jsonl";

/// What the policy says is done with a run that can be moved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Auto,
    Ask,
    Never,
}

impl Mode {
    pub fn word(self) -> &'static str {
        match self {
            Mode::Auto => "auto",
            Mode::Ask => "ask",
            Mode::Never => "never",
        }
    }
    fn of(word: &str) -> Mode {
        match word {
            "auto" => Mode::Auto,
            "ask" => Mode::Ask,
            _ => Mode::Never,
        }
    }
    fn caution(self) -> u8 {
        match self {
            Mode::Never => 0,
            Mode::Ask => 1,
            Mode::Auto => 2,
        }
    }
}

/// What the program says of the runs of `workflow`: a line that names the
/// workflow beats one that names none; of several of one kind the most
/// cautious holds. Nothing said: `never`, which is how a run always
/// finished.
pub fn mode_for(file: &File, workflow: &str) -> Mode {
    let pick = |named: bool| {
        file.policy
            .iter()
            .filter_map(|p| match p {
                Policy::Migrate(m, only, _)
                    if if named {
                        only.iter().any(|w| w == workflow)
                    } else {
                        only.is_empty()
                    } =>
                {
                    Some(Mode::of(m))
                }
                _ => None,
            })
            .min_by_key(|m| m.caution())
    };
    pick(true).or_else(|| pick(false)).unwrap_or(Mode::Never)
}

/// The mode that holds for the program as a whole (a line naming no
/// workflow), for what is said of it.
pub fn general(file: &File) -> Mode {
    mode_for(file, "")
}

/// Declares `version_deployed` and the type it carries when the program
/// names the signal and has not declared it: the engine says it, so a
/// program need only listen. Neither is part of what a run is carried over
/// on (they have line 0).
pub fn declare(file: &mut File, sources: &[String]) {
    if file.signal(SIGNAL).is_some() || !sources.iter().any(|s| s.contains(SIGNAL)) {
        return;
    }
    if !file.types.iter().any(|t| t.name == TYPE) {
        let text = Type::Text;
        let int = Type::Int;
        let fields = vec![
            ("member".to_string(), text.clone()),
            ("plan".to_string(), text.clone()),
            ("previous".to_string(), text.clone()),
            ("policy".to_string(), text.clone()),
            ("moved".to_string(), int.clone()),
            ("stayed".to_string(), int.clone()),
            ("proposed".to_string(), int),
            ("reasons".to_string(), Type::List(Box::new(text))),
        ];
        file.types.push(TypeDecl {
            held: Default::default(),
            guards: vec![],
            from: None,
            name: TYPE.to_string(),
            params: vec![],
            origin: None,
            fields,
            docs: vec![],
            choices: vec![],
            untrusted: vec![],
            labels: vec![],
            variants: vec![],
            line: 0,
        });
    }
    file.signals.push(SignalDecl {
        name: SIGNAL.to_string(),
        ty: Type::Named(TYPE.to_string()),
        priority: None,
        kept: None,
        line: 0,
    });
}

// ---------------------------------------------------------------------------
// What each run that waits on an earlier version can do

/// Where one run stands against the newest version.
#[derive(Debug, Clone)]
pub enum State {
    /// It can be moved: what was compared.
    Movable(Proof),
    /// It cannot, and why.
    Stays(Vec<String>),
}

#[derive(Debug, Clone)]
pub struct Verdict {
    pub run: String,
    pub workflow: String,
    pub from: String,
    pub mode: Mode,
    pub state: State,
}

impl Verdict {
    pub fn json(&self) -> Value {
        match &self.state {
            State::Movable(p) => json!({
                "run": self.run, "workflow": self.workflow, "from": self.from,
                "policy": self.mode.word(), "can_move": true, "proof": p.json(),
            }),
            State::Stays(why) => json!({
                "run": self.run, "workflow": self.workflow, "from": self.from,
                "policy": self.mode.word(), "can_move": false, "reasons": why,
            }),
        }
    }
}

fn journal_of(runs: &Path, id: &str) -> PathBuf {
    runs.join(format!("{id}.jsonl"))
}

/// How many of these runs a deployment leaves on an earlier version: those
/// that cannot move, and those that could but the policy (`never`) keeps
/// where they are. A run the policy puts to the owner (`ask`) is asked
/// about, not left.
pub fn left_behind(verdicts: &[Verdict]) -> usize {
    verdicts
        .iter()
        .filter(|v| match v.state {
            State::Movable(_) => matches!(v.mode, Mode::Never),
            _ => true,
        })
        .count()
}

/// Every run not ended that is on a version other than the newest, with
/// whether the compiler can show that it can go on there. Nothing is written.
pub fn survey(program: &Program, runs: &Path) -> Vec<Verdict> {
    let mut out = vec![];
    for row in crate::versions::list(runs, Some(&program.plan)) {
        if row.newest {
            continue;
        }
        for id in &row.live {
            out.push(verdict(program, runs, id, &row.plan));
        }
    }
    out.sort_by(|a, b| a.run.cmp(&b.run));
    out
}

fn verdict(program: &Program, runs: &Path, id: &str, from: &str) -> Verdict {
    let path = journal_of(runs, id);
    let shown = path.to_string_lossy().to_string();
    let stays = |workflow: &str, why: Vec<String>| Verdict {
        run: id.to_string(),
        workflow: workflow.to_string(),
        from: from.to_string(),
        mode: mode_for(&program.file, workflow),
        state: State::Stays(why),
    };
    let j = match Journal::existing(&shown) {
        Ok(j) => j,
        Err(e) => return stays("", vec![e]),
    };
    let workflow = j
        .events
        .first()
        .and_then(|e| e["data"]["workflow"].as_str())
        .unwrap_or("")
        .to_string();
    if j.ended().is_some() {
        return stays(&workflow, vec!["it has ended".into()]);
    }
    if let Some(who) = crate::journal::playing(&shown) {
        return stays(
            &workflow,
            vec![format!("it is being played by another process ({who})")],
        );
    }
    if !crate::versions::is_kept(&shown, from) {
        return stays(
            &workflow,
            vec![format!(
                "its version {} is not kept (it began on a Leash that kept none), so what it waits for cannot be compared with what it was: `leash migrate` can carry it over",
                &from[..12.min(from.len())]
            )],
        );
    }
    match crate::migrate::prove(program, &j, &shown, "") {
        Err(why) => stays(&workflow, why),
        Ok(p) if p.waiting.is_empty() => stays(
            &workflow,
            vec!["it is not waiting at a question, a `wait` or a signal (it was cut short, or is held): it goes on from where it is, on its own version".into()],
        ),
        Ok(p) => Verdict {
            run: id.to_string(),
            workflow: workflow.clone(),
            from: from.to_string(),
            mode: mode_for(&program.file, &workflow),
            state: State::Movable(p),
        },
    }
}

/// What a pass over the runs did or would do.
#[derive(Debug, Default, Clone)]
pub struct Pass {
    pub moved: Vec<(String, Proof)>,
    /// Could move, and the policy waits for the owner (`ask`, `never`).
    pub proposed: Vec<Verdict>,
    /// Cannot move, with the reasons.
    pub stayed: Vec<Verdict>,
}

impl Pass {
    pub fn reasons(&self) -> Vec<String> {
        self.stayed
            .iter()
            .map(|v| {
                format!(
                    "{} ({}): {}",
                    v.run,
                    v.workflow,
                    match &v.state {
                        State::Stays(w) => w.join("; "),
                        _ => String::new(),
                    }
                )
            })
            .collect()
    }
    pub fn json(&self, dry: bool) -> Value {
        json!({
            "dry_run": dry,
            "moved": self.moved.iter().map(|(r, p)| json!({"run": r, "proof": p.json()})).collect::<Vec<_>>(),
            "proposed": self.proposed.iter().map(Verdict::json).collect::<Vec<_>>(),
            "stayed": self.stayed.iter().map(Verdict::json).collect::<Vec<_>>(),
        })
    }
}

/// How a pass decides.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// Move what the policy says `auto` for.
    pub auto: bool,
    /// The owner approves every run that can move, whatever the policy says.
    pub approve_all: bool,
    /// Only this run.
    pub only: Option<String>,
    /// Write nothing.
    pub dry: bool,
    /// Who is on the line (`auto`, or the person).
    pub by: String,
    /// Hold `by` to the workflow's rule for stopping a run (whoever began
    /// it, runs it or decides in it). Not for `auto`, which is the
    /// program's own policy, nor for the operator at the command line.
    pub check: bool,
    /// What a move is said to be part of: the plan of a deployment.
    pub deployment: Option<String>,
}

/// Looks at every run that waits on an earlier version and moves those the
/// compiler proves can go on in `program` and that `opts` allows.
pub fn pass(program: &Program, runs: &Path, opts: &Options) -> Pass {
    let mut out = Pass::default();
    for v in survey(program, runs) {
        if opts.only.as_ref().is_some_and(|o| *o != v.run) {
            continue;
        }
        match &v.state {
            State::Stays(_) => out.stayed.push(v),
            State::Movable(_) => {
                let allowed =
                    opts.approve_all || opts.only.is_some() || (opts.auto && v.mode == Mode::Auto);
                if !allowed {
                    out.proposed.push(v);
                    continue;
                }
                if opts.dry {
                    if let State::Movable(p) = v.state {
                        out.moved.push((v.run, p));
                    }
                    continue;
                }
                let shown = journal_of(runs, &v.run).to_string_lossy().to_string();
                let policy = if opts.approve_all || opts.only.is_some() {
                    "approved"
                } else {
                    "auto"
                };
                let mut note = json!({"policy": policy, "by": opts.by});
                if let Some(d) = &opts.deployment {
                    note["deployment"] = json!(d);
                }
                let who = if opts.check { opts.by.as_str() } else { "" };
                match crate::migrate::migrate_as(program, &shown, who, false, Some(note)) {
                    Ok((_, proof)) => out.moved.push((v.run.clone(), proof)),
                    // Looked at again under the mark, it could not: the run
                    // moved on meanwhile, or is being played.
                    Err(why) => out.stayed.push(Verdict {
                        state: State::Stays(why),
                        ..v
                    }),
                }
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// The deployments, written down

fn log_path(runs: &Path) -> PathBuf {
    runs.join(crate::versions::DIR).join(LOG)
}

/// The records of the log, oldest first.
pub fn records(runs: &Path) -> Vec<Value> {
    std::fs::read_to_string(log_path(runs))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|v| v["event"].is_string() && v["plan"].is_string())
        .collect()
}

fn append(runs: &Path, record: Value) -> Result<(), String> {
    use std::io::Write;
    let path = log_path(runs);
    if let Some(dir) = path.parent() {
        crate::private::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    // Begins on a line of its own, whatever a crash left.
    let ragged = std::fs::read(&path)
        .map(|b| !b.is_empty() && b.last() != Some(&b'\n'))
        .unwrap_or(false);
    let line = if ragged {
        format!("\n{record}\n")
    } else {
        format!("{record}\n")
    };
    f.write_all(line.as_bytes())
        .map_err(|e| format!("{}: {e}", path.display()))?;
    f.sync_data()
        .map_err(|e| format!("{}: {e}", path.display()))
}

fn now_ms() -> u64 {
    crate::inbox::now_ms()
}

/// How many runs a deployment moved: counted from the journals, so that a
/// start that was cut short and made again says the same.
fn moved_by(runs: &Path, plan: &str) -> usize {
    let needle = format!("\"deployment\":\"{plan}\"");
    let mut n = 0;
    for e in std::fs::read_dir(runs).into_iter().flatten().flatten() {
        let p = e.path();
        if p.extension().is_none_or(|x| x != "jsonl") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&p) else {
            continue;
        };
        if text
            .lines()
            .any(|l| l.contains("\"kind\":\"run.migrated\"") && l.contains(&needle))
        {
            n += 1;
        }
    }
    n
}

/// The version the last deployment came from, when the log has none: the
/// newest kept version that is not this one.
fn guess_previous(program: &Program, runs: &Path) -> Option<String> {
    crate::versions::list(runs, Some(&program.plan))
        .into_iter()
        .find(|r| !r.newest && r.kept())
        .map(|r| r.plan)
}

/// What starting on `program` did.
#[derive(Debug, Default)]
pub struct Outcome {
    pub pass: Pass,
    /// A deployment that has not been handed over yet: the signal to say.
    pub announce: Option<Announce>,
    /// This start is the first on this plan.
    pub new_deployment: bool,
}

/// The signal of a deployment, as it is said.
#[derive(Debug, Clone)]
pub struct Announce {
    pub plan: String,
    /// The id the signal is kept under everywhere, so that a second delivery
    /// is the same one.
    pub id: String,
    pub value: Value,
    pub at: u64,
}

/// The server starts on `program`, or a deployment is made by hand: finds out
/// whether this plan is new, moves what the policy says, and writes down what
/// was found. Idempotent: done again on the same plan it moves what became
/// movable since, and says nothing twice.
pub fn deploy(
    program: &Program,
    runs: &Path,
    member: &str,
    opts: &Options,
) -> Result<Outcome, String> {
    let mut out = Outcome::default();
    let plan = &program.plan;
    let recs = records(runs);
    let last = recs.last().cloned();
    // Where this plan stands in the log.
    let (previous, state): (Option<String>, &str) = match &last {
        Some(l) if l["plan"] == json!(plan) => (
            l["previous"]
                .as_str()
                .map(String::from)
                .filter(|p| !p.is_empty()),
            l["event"].as_str().unwrap_or(""),
        ),
        Some(l) => (l["plan"].as_str().map(String::from), "new"),
        None => (guess_previous(program, runs), "new"),
    };
    let dep = Options {
        deployment: Some(plan.clone()),
        ..opts.clone()
    };
    if state == "new" && previous.is_none() {
        // The first start of this program here: no earlier version is known,
        // so there is nothing to say and nothing is written (a server that
        // began and was never used leaves no trace in its folder).
        out.pass = pass(program, runs, &dep);
        return Ok(out);
    }
    let previous = previous.unwrap_or_default();
    let fresh = state == "new";
    let pending = matches!(state, "deploying" | "deployed");
    out.new_deployment = fresh || pending;
    if fresh && !opts.dry {
        append(
            runs,
            json!({"event": "deploying", "plan": plan, "previous": previous, "at": now_ms()}),
        )?;
    }
    out.pass = pass(program, runs, &dep);
    if opts.dry || !(fresh || pending) {
        return Ok(out);
    }
    if state == "deployed" {
        // Counted already; only the hand-over was cut short.
        let l = last.unwrap_or(Value::Null);
        out.announce = Some(Announce {
            plan: plan.clone(),
            id: l["id"].as_str().unwrap_or_default().to_string(),
            value: l["value"].clone(),
            at: l["at"].as_u64().unwrap_or_else(now_ms),
        });
        return Ok(out);
    }
    let live_left = crate::versions::list(runs, Some(plan))
        .into_iter()
        .filter(|r| !r.newest)
        .map(|r| r.live.len())
        .sum::<usize>();
    let mut reasons = out.pass.reasons();
    reasons.truncate(20);
    let value = json!({
        "member": if member.is_empty() { "server" } else { member },
        "plan": plan, "previous": previous,
        "policy": general(&program.file).word(),
        "moved": moved_by(runs, plan),
        "stayed": live_left,
        "proposed": out.pass.proposed.len(),
        "reasons": reasons,
    });
    let at = now_ms();
    let id = format!(
        "{}:vd-{}",
        value["member"].as_str().unwrap_or("server"),
        &plan[..12.min(plan.len())]
    );
    append(
        runs,
        json!({"event": "deployed", "plan": plan, "previous": previous, "at": at,
               "id": id, "value": value}),
    )?;
    out.announce = Some(Announce {
        plan: plan.clone(),
        id,
        value,
        at,
    });
    Ok(out)
}

/// The signal of a deployment has been handed over: not said again.
pub fn delivered(runs: &Path, plan: &str) -> Result<(), String> {
    append(
        runs,
        json!({"event": "delivered", "plan": plan, "at": now_ms()}),
    )
}

/// The lines the server says when it starts, about what was found.
pub fn summary(program: &Program, out: &Outcome) -> Vec<String> {
    let mut lines = vec![];
    let short = |p: &str| p[..12.min(p.len())].to_string();
    for (run, p) in &out.pass.moved {
        lines.push(format!(
            "run {run} moved to version {}: {} step(s) already played are the same, and it waits where the new program has the same step",
            short(&program.plan),
            p.played
        ));
    }
    if !out.pass.proposed.is_empty() {
        lines.push(format!(
            "{} waiting run(s) can move to version {} and wait for the owner (`leash versions migrate <program> --approve yes`): {}",
            out.pass.proposed.len(),
            short(&program.plan),
            out.pass
                .proposed
                .iter()
                .map(|v| v.run.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    for v in &out.pass.stayed {
        if let State::Stays(why) = &v.state {
            lines.push(format!(
                "run {} stays on version {}: {}",
                v.run,
                short(&v.from),
                why.join("; ")
            ));
        }
    }
    lines
}
