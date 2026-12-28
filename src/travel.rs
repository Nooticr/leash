//! Going back in a run: its history, step by step, and a new run forked
//! from any point of it, with a step's result changed if one wishes.
//!
//! The journal is the run, and a run resumed from its journal plays what
//! is not on record and reads back what is. So the run as it stood after
//! any event is the journal cut there, and a fork is that cut written to a
//! new file, with the results and inputs that were changed: playing it goes on
//! from that point, asks again what had not been answered there, and redoes
//! what came after. The run it came from is not touched, or ends in the new
//! one's favour (`--instead`): what it did since that point is put right first.

use crate::ast::{File, Step, Type};
use crate::expr::short;
use crate::host::Next;
use serde_json::{json, Value};

/// A point of a run one can go back to: the run as it stood after the
/// event numbered `n` (its line in the journal, from 1).
#[derive(Debug, Clone)]
pub struct Point {
    pub n: usize,
    pub addr: String,
    pub path: String,
    pub kind: String,
    /// What happened there, in a few words.
    pub what: String,
}

impl Point {
    /// As a server lists it: `step` is the name it can be gone back to by.
    pub fn json(&self) -> Value {
        let step = self.path.rsplit('/').next().unwrap_or("");
        json!({"n": self.n, "step": step, "addr": self.addr, "path": self.path,
            "kind": self.kind, "what": self.what})
    }
}

/// The kinds of event a run is worth going back to.
const POINTS: &[&str] = &[
    "task.done",
    "call.done",
    "ask.waiting",
    "ask.answered",
    "signal.waiting",
    "until.waiting",
    "until.held",
    "until.timeout",
    "signal.received",
    "signal.timeout",
    "branch.taken",
    "repeat.round",
    "listen.begun",
    "listen.round",
    "listen.over",
    "stage.begun",
    "stages.over",
    "loop.expanded",
    "loop.broke",
    "loop.enough",
    "loop.grew",
    "loop.closed",
    "block.left",
    "branch.begun",
    "branch.skipped",
    "branch.stopped",
    "stop.said",
    "branch.settled",
    "race.won",
    "race.failed",
    "workflow.done",
    "workflow.failed",
    "run.done",
    "run.failed",
    "run.forked",
];

fn events(journal: &str) -> Result<Vec<Value>, String> {
    let text = std::fs::read_to_string(journal).map_err(|e| format!("{journal}: {e}"))?;
    // A last line a crash left half written is not part of the run.
    let whole = text.rfind('\n').map(|i| &text[..i + 1]).unwrap_or("");
    whole
        .lines()
        .enumerate()
        .map(|(i, l)| {
            serde_json::from_str(l)
                .map_err(|e| format!("{journal}: line {} is not an event ({e})", i + 1))
        })
        .collect()
}

/// The points of a run, in order.
pub fn history(journal: &str) -> Result<Vec<Point>, String> {
    let evs = events(journal)?;
    if evs.is_empty() {
        return Err(format!("{journal}: no run here"));
    }
    Ok(evs
        .iter()
        .enumerate()
        .filter(|(_, e)| POINTS.contains(&e["kind"].as_str().unwrap_or("")))
        .map(|(i, e)| {
            let d = &e["data"];
            let what = match e["kind"].as_str().unwrap_or("") {
                "task.done" | "call.done" if d["skipped"].is_string() => {
                    format!("gone on without: {}", short(&d["skipped"], 80))
                }
                "task.done" | "call.done" => short(&d["output"], 80),
                "ask.waiting" => format!("asks {}", d["id"].as_str().unwrap_or("")),
                // Who answered (the role, and the person where named),
                // and the value only where one was given.
                "ask.answered" => format!(
                    "{} by {}{}{}",
                    d["answer"].as_str().unwrap_or(""),
                    d["by"].as_str().unwrap_or(""),
                    d["who"]
                        .as_str()
                        .map(|w| format!(" ({w})"))
                        .unwrap_or_default(),
                    if d["value"].is_null() {
                        String::new()
                    } else if !d["value"]["always"].is_null() {
                        match d["value"]["always"].as_str() {
                            Some("run") => ", and for the rest of the run".to_string(),
                            _ => ", and from now on".to_string(),
                        }
                    } else {
                        format!(": {}", short(&d["value"], 60))
                    }
                ),
                "signal.waiting" => {
                    format!("waits for {}", d["signal"].as_str().unwrap_or(""))
                }
                "signal.received" => format!(
                    "{} from {}: {}",
                    d["signal"].as_str().unwrap_or(""),
                    d["by"].as_str().unwrap_or("nobody named"),
                    short(&d["value"], 60)
                ),
                "until.waiting" if d["connect"].is_object() => format!(
                    "waits for {} to sign in to {}",
                    d["connect"]["for"].as_str().unwrap_or(""),
                    d["connect"]["set"].as_str().unwrap_or("")
                ),
                "until.waiting" => {
                    format!("waits until {}", d["cond"].as_str().unwrap_or(""))
                }
                "until.held" => "it holds".to_string(),
                "until.timeout" => "it did not hold in time".to_string(),
                "signal.timeout" if d["over"] == true => "the loop is over".to_string(),
                "signal.timeout" => "nothing came in time".to_string(),
                "branch.taken" => short(d, 60),
                "repeat.round" => short(d, 60),
                "listen.begun" | "listen.round" | "listen.over" => crate::journal::listen_told(e),
                "stage.begun" | "stages.over" => crate::journal::stages_told(e),
                "loop.broke" => crate::journal::left_early(d, "broke"),
                "race.won" | "race.failed" | "loop.enough" | "block.left" => {
                    crate::journal::race_told(e)
                }
                "branch.begun" | "branch.skipped" | "branch.stopped" | "branch.settled"
                | "stop.said" => crate::journal::branch_told(e),
                "run.failed" | "workflow.failed" => short(&d["reason"], 80),
                "run.forked" if d["failed"].is_array() => format!(
                    "goes on from what failed in {}",
                    d["from"].as_str().unwrap_or("")
                ),
                "run.forked" => format!(
                    "forked from {} after event {}{}",
                    d["from"].as_str().unwrap_or(""),
                    d["at"],
                    match d["beside"].as_u64() {
                        Some(n) => format!(", with {n} more of what was done beside that step"),
                        None => String::new(),
                    }
                ),
                _ => String::new(),
            };
            Point {
                n: i + 1,
                addr: e["addr"].as_str().unwrap_or("").to_string(),
                path: e["path"].as_str().unwrap_or("").to_string(),
                kind: e["kind"].as_str().unwrap_or("").to_string(),
                what,
            }
        })
        .collect())
}

/// Where a fork goes back to, and what it changes there.
#[derive(Debug, Clone, Default)]
pub struct Back {
    /// The run as it stood after the event of this number.
    pub at: Option<usize>,
    /// The run as it stood before this step began: its address (`1.2`), its
    /// path (`main/draft`) or its name.
    pub before: Option<String>,
    /// The run as it goes on from what failed in it (`tried_again`).
    pub failed: bool,
    /// So many events are the run: what came after them came of its being
    /// told to stop for this fork, which is asked for again.
    pub of: Option<usize>,
    /// Steps (a `run` too), by their name or by what the result is called:
    /// one that had ended has another result, one that had not is given
    /// this one and is not played; inputs of the run, with
    /// another value; and `let`s, which give this one in the new run.
    pub set: Vec<(String, Value)>,
}

/// What a fork did.
#[derive(Debug, Clone)]
pub struct Forked {
    /// Events kept from the run it came from: those up to `at`, and those
    /// of what was done beside the step it goes back to.
    pub kept: usize,
    /// The event it goes on after.
    pub at: usize,
    /// Events of the run it came from left behind, to be played again.
    pub dropped: usize,
    /// The steps, the inputs and the `let`s that were changed, and what each
    /// had been (null for a `let`: a run keeps no record of it).
    pub changed: Vec<(String, Value)>,
    /// With `--failed`: the steps that are tried again, by their path.
    pub again: Vec<String>,
    /// What the run it came from did after that point and has no `undo` for.
    pub stands: Vec<String>,
}

/// The names an `undo { … }` writes, by what it says: those it may put
/// right. None where it plays a workflow, which may put anything right, or
/// is not in the program any more.
fn names_of(file: &File, undo: &Value) -> Option<Vec<String>> {
    fn find(steps: &[Step], def: u64) -> Option<&crate::ast::Undo> {
        steps.iter().find_map(|s| match s {
            Step::Undo(u) if u64::from(u.def) == def => Some(u),
            Step::Workflow(w) => find(&w.body.steps, def),
            s => s.blocks().into_iter().find_map(|b| find(b, def)),
        })
    }
    fn plays(steps: &[Step]) -> bool {
        steps.iter().any(|s| {
            matches!(s, Step::Run(_) | Step::Workflow(_)) || s.blocks().into_iter().any(plays)
        })
    }
    let def = undo["def"].as_u64()?;
    let u = (file.workflows.iter()).find_map(|w| find(&w.body.steps, def))?;
    (!plays(&u.steps)).then(|| u.words.clone())
}

/// What a run did in the events it leaves behind that nothing puts right: it
/// acted, and no `undo` stands after it. One `undo` answers for the calls
/// written above it in the same steps, and for what is kept there (a note, a
/// memory, a queue) where it names it.
fn stands(file: &File, evs: &[Value], kept: &[Value]) -> Vec<String> {
    let kept: std::collections::HashSet<&str> =
        kept.iter().filter_map(|e| e["k"].as_str()).collect();
    let mut out: Vec<(&str, String)> = vec![];
    // What is kept, by its name, and where it was written.
    let mut stores: Vec<(&str, String)> = vec![];
    let left = |e: &&Value| !e["k"].as_str().is_some_and(|k| kept.contains(k));
    for e in evs.iter().filter(left) {
        let (d, addr) = (&e["data"], e["addr"].as_str().unwrap_or(""));
        let of = |k: &str| d[k].as_str().unwrap_or("").to_string();
        let acts = |tool: &str| (file.contract(tool)).is_none_or(crate::taint::acts);
        let what = match e["kind"].as_str().unwrap_or("") {
            // Alone, it is of the steps it names and no other.
            "undo.ready" if d["back"].is_array() => {
                let (steps, own) = addr.rsplit_once('.').unwrap_or(("", addr));
                let idx = own.trim_start_matches(|c: char| c.is_ascii_digit());
                let back = d["back"].as_array().into_iter().flatten();
                let of: Vec<String> = back.map(|n| format!("{steps}.{n}{idx}")).collect();
                out.retain(|(a, _)| !of.iter().any(|x| x == a));
                continue;
            }
            _ if d["back"] == true => continue,
            "undo.ready" => {
                let steps = addr.rsplit_once('.').map_or("", |(before, _)| before);
                let above = |a: &str| {
                    let rest = a.strip_prefix(steps);
                    rest.is_some_and(|r| steps.is_empty() || r.starts_with(['.', '[']))
                };
                let names = names_of(file, d);
                let says = |store: &str| {
                    let mut parts = store.split('.');
                    let all = names.as_ref();
                    all.is_none_or(|names| parts.all(|p| names.iter().any(|n| n == p)))
                };
                out.retain(|(a, _)| {
                    let its = stores.iter().find(|(at, _)| at == a);
                    !above(a) || its.is_some_and(|(_, store)| !says(store))
                });
                continue;
            }
            "note.written" if d["per_run"] != true => format!("wrote `{}`", of("note")),
            "memory.written" | "memory.forgotten" => {
                format!("changed the memory `{}`", of("memory"))
            }
            "queue.put" => format!("added to `{}`", of("queue")),
            "signal.emitted" => format!("said the signal `{}`", of("signal")),
            "metric.posted" => format!("posted `{}`", of("metric")),
            "tool.called" if acts(&of("tool")) => format!("called `{}`", of("tool")),
            _ => continue,
        };
        let path = e["path"].as_str().unwrap_or("");
        for (kind, store) in [
            ("note.", "note"),
            ("memory.", "memory"),
            ("queue.", "queue"),
        ] {
            if e["kind"].as_str().unwrap_or("").starts_with(kind) {
                stores.push((addr, of(store)));
            }
        }
        out.push((
            addr,
            format!("{path}: {what}, and no `undo` stands after it"),
        ));
    }
    let mut said: Vec<String> = out.into_iter().map(|(_, s)| s).collect();
    said.dedup();
    said
}

/// Whether an event is of the step a person named: by its address, its path
/// or its name (`seen` is any item's of a loop, `seen[1]` the second's).
fn is_of(e: &Value, step: &str) -> bool {
    let path = e["path"].as_str().unwrap_or("");
    let last = path.rsplit('/').next().unwrap_or("");
    e["addr"] == *step
        || path == step
        || last == step
        || (!step.contains('[') && last.split('[').next() == Some(step))
}

fn ends(e: &Value) -> bool {
    let kind = e["kind"].as_str();
    // A `run` hands something in too; the run itself is no step of its own.
    matches!(kind, Some("task.done" | "call.done"))
        || (kind == Some("workflow.done") && e["addr"] != "1")
}

/// A step a person named by what its result is called: `joke`, for `run
/// a_joke(topic) -> joke` or `task write -> joke: Text`. Its place in the
/// workflow it stands in is what tells two runs of one workflow apart.
struct Handed {
    /// `joke[2]`: which time round.
    idx: String,
    /// The workflow it is in, and its number there.
    at: Vec<(String, usize)>,
}

impl Handed {
    fn of(file: &File, step: &str) -> Handed {
        fn walk(list: &[Step], within: &str, name: &str, out: &mut Vec<(String, usize)>) {
            for s in list {
                match s {
                    Step::Run(r) if r.out_name == name && !r.background => {
                        out.push((within.into(), r.num))
                    }
                    Step::Task(t) if t.out_name == name && t.name != name => {
                        out.push((within.into(), t.num))
                    }
                    Step::Workflow(w) => walk(&w.body.steps, &w.name, name, out),
                    other => {
                        for b in other.blocks() {
                            walk(b, within, name, out);
                        }
                    }
                }
            }
        }
        let (name, idx) = step.split_at(step.find('[').unwrap_or(step.len()));
        let mut at = vec![];
        for w in &file.workflows {
            walk(&w.body.steps, &w.name, name, &mut at);
        }
        Handed {
            idx: idx.into(),
            at,
        }
    }

    fn is(&self, e: &Value) -> bool {
        let own = |x: &Value| x.as_str().and_then(|x| x.rsplit_once(['.', '/'])).is_some();
        if self.at.is_empty() || !own(&e["addr"]) {
            return false;
        }
        let (_, num) = e["addr"].as_str().unwrap_or("").rsplit_once('.').unwrap();
        let (num, idx) = num.split_at(num.find('[').unwrap_or(num.len()));
        let mut up = e["path"].as_str().unwrap_or("").rsplit('/').skip(1);
        let within = up.next().unwrap_or("").split('[').next().unwrap_or("");
        (self.idx.is_empty() || self.idx == idx)
            && (self.at.iter()).any(|(w, n)| w == within && *num == n.to_string())
    }
}

/// The steps of a run that `pick` takes, each once, as a message lists them.
fn steps_of(evs: &[Value], pick: impl Fn(&Value) -> bool) -> String {
    let mut out: Vec<String> = vec![];
    for e in evs.iter().filter(|e| pick(e)) {
        let (addr, path) = (&e["addr"], &e["path"]);
        let said = format!(
            "{} ({})",
            addr.as_str().unwrap_or(""),
            path.as_str().unwrap_or("")
        );
        if !out.contains(&said) {
            out.push(said);
        }
    }
    out.join(", ")
}

/// Where the events of a step begin: what was there before is kept.
fn begins(file: &File, evs: &[Value], step: &str, from: &str) -> Result<usize, String> {
    // The last step of that name, from its first event. One named by what
    // its result is called is looked for once no step has the name.
    let handed = match evs.iter().any(|e| e["addr"] != "1" && is_of(e, step)) {
        true => None,
        false => Some(Handed::of(file, step)),
    };
    let of =
        |e: &Value| e["addr"] != "1" && handed.as_ref().map_or_else(|| is_of(e, step), |h| h.is(e));
    let Some(last) = evs.iter().rposition(of) else {
        let all = steps_of(evs, |e| {
            matches!(
                e["kind"].as_str(),
                Some(
                    "task.started"
                        | "call.started"
                        | "ask.waiting"
                        | "signal.waiting"
                        | "until.waiting"
                )
            )
        });
        return Err(match all.is_empty() {
            true => format!("no step {step} in {from}"),
            false => format!("no step {step} in {from}. Its steps: {all}"),
        });
    };
    let addr = evs[last]["addr"].clone();
    Ok(evs.iter().position(|e| e["addr"] == addr).unwrap_or(last))
}

/// Writes to `to` a new run: `from` as it stood where `back` says, with what
/// it changes. Nothing is played; the new run is played (resumed) like any
/// other.
pub fn fork(file: &File, from: &str, to: &str, back: &Back, by: &str) -> Result<Forked, String> {
    fork_if(file, from, to, back, by, None, &mut |_, _| Ok(()))
}

/// Whether a run may be gone back in: asked with the events that are kept and
/// the point, once both are known.
type May<'a> = dyn FnMut(&[Value], usize) -> Result<(), String> + 'a;

/// As `fork`, for a server: under the `id` it gives the run, and once `may`,
/// asked with what the new run begins with and how many events of the old one
/// that is, when all else is right, lets it begin.
pub fn fork_if(
    file: &File,
    from: &str,
    to: &str,
    back: &Back,
    by: &str,
    id: Option<&str>,
    may: &mut May<'_>,
) -> Result<Forked, String> {
    if std::path::Path::new(to)
        .metadata()
        .is_ok_and(|m| m.len() > 0)
    {
        return Err(format!(
            "{to} already exists: a fork is written to a new file"
        ));
    }
    // Its tail may be half a step: read it once it rests.
    if let Some(who) = crate::journal::still(from, || crate::journal::playing(from)) {
        return Err(format!(
            "{from} is being played right now ({who}): fork it once it waits or has ended"
        ));
    }
    let (kept, done) = cut(file, events(from)?, from, back, by, id)?;
    let mut text = String::new();
    for e in &kept {
        text.push_str(&e.to_string());
        text.push('\n');
    }
    // The fork is a journal of its own: chained from its first line, and
    // signed as the run it came from was, or as the program says.
    let source = std::fs::read_to_string(from).unwrap_or_default();
    let signer = match crate::chain::signer_of(&source)? {
        Some(s) => Some(s),
        None => match file.signing_var() {
            Some(var) => Some(crate::chain::Signer::from_env(var)?),
            None => None,
        },
    };
    if let Some(s) = &signer {
        let mut first: Value =
            serde_json::from_str(text.lines().next().unwrap_or("{}")).map_err(|e| e.to_string())?;
        first["data"]["signing"] = s.declared();
        let rest: Vec<&str> = text.lines().skip(1).collect();
        text = format!(
            "{first}\n{}{}",
            rest.join("\n"),
            if rest.is_empty() { "" } else { "\n" }
        );
    }
    let (text, head) = crate::chain::reseal(&text, signer.as_ref());
    may(&kept, done.at)?;
    let tmp = format!("{to}.writing");
    crate::private::write(&tmp, text).map_err(|e| format!("{to}: {e}"))?;
    crate::durable::rename(&tmp, to).map_err(|e| format!("{to}: {e}"))?;
    if let Some(h) = head {
        crate::chain::keep_head(to, &h, signer.as_ref())?;
    }
    Ok(done)
}

/// The run `run`, that begins with the events `kept`, as what goes on in the
/// place of the one they are from.
pub fn next(run: &str, kept: &[Value], at: usize) -> Next {
    let over = |addr: &Value| {
        kept.iter().any(|e| {
            e["addr"] == *addr && matches!(e["kind"].as_str(), Some("undo.done" | "undo.failed"))
        })
    };
    let ready = kept
        .iter()
        .filter(|e| e["kind"] == "undo.ready" && !over(&e["addr"]));
    let mut items = vec![];
    let mut holds: Vec<String> = vec![];
    for e in kept {
        let (d, addr) = (&e["data"], e["addr"].as_str().unwrap_or(""));
        match e["kind"].as_str().unwrap_or("") {
            "queue.taken" => {
                let all = d["items"].as_array().into_iter().flatten();
                let of = d["queue"].as_str().unwrap_or("");
                items.extend(all.filter_map(|i| Some((of.into(), i["id"].as_str()?.into()))));
            }
            "queue.released" => {
                let back = |k: &str| d[k].as_array().cloned().unwrap_or_default();
                let back = [back("items"), back("failed")].concat();
                items.retain(|(q, id): &(String, String)| {
                    let same = |i: &Value| i["queue"] == q.as_str() && i["id"] == id.as_str();
                    !back.iter().any(same)
                });
            }
            // One held around it already is not its own, and one of a
            // workspace is held by the member: the new run takes that anew.
            "lock.taken" if d["around"] != true && d["workspace"] != true => {
                holds.push(addr.into())
            }
            "lock.released" => holds.retain(|a| a != addr),
            _ => {}
        }
    }
    let forked = kept.last().map(|e| &e["data"]["of"]);
    Next {
        run: run.to_string(),
        at,
        of: forked.and_then(Value::as_u64).unwrap_or(0) as usize,
        id: kept[0]["data"]["id"].as_str().unwrap_or("").to_string(),
        items,
        holds,
        keeps: ready
            .filter_map(|e| Some(e["addr"].as_str()?.to_string()))
            .collect(),
    }
}

/// Why a run ends that another goes on in the place of, where nobody says.
pub const GOES_ON: &str = "another run goes on from an earlier point of it";

/// What a run that ended could not put right, each with why.
pub fn not_undone(journal: &str) -> Vec<String> {
    let Ok(j) = crate::journal::Journal::existing(journal) else {
        return vec![];
    };
    let left = j.of_kind("undo.failed");
    left.map(|e| {
        let why = e["data"]["reason"].as_str().unwrap_or("");
        format!("{}: {why}", e["path"].as_str().unwrap_or(""))
    })
    .collect()
}

/// Whether another run may go on in the place of `from`, which must not have
/// ended. One that was told to end for that already, by somebody who was cut
/// short before the other was written, says which was to go on, and is gone on
/// from as if it had not been.
pub fn told(from: &str) -> Result<Option<Next>, String> {
    let j = crate::journal::Journal::existing(from)?;
    let word = crate::stop_word(from).or(j.cancelled());
    if let Some(next) = word.and_then(|w| w.next) {
        let there = std::path::Path::new(from).with_file_name(format!("{}.jsonl", next.run));
        return match there.exists() {
            true => Err(format!("run `{}` goes on in its place already", next.run)),
            false => Ok(Some(next)),
        };
    }
    match (j.over(), crate::stop_word(from)) {
        (None, None) => Ok(None),
        (None, _) => Err(format!("{from}: the run was told to stop")),
        (Some(e), _) => Err(format!(
            "the run has ended ({}): another goes on in the place of one that has not. Without `instead`, it is a run of its own",
            e["kind"].as_str().unwrap_or("").trim_start_matches("run.")
        )),
    }
}

/// Makes these events a run of its own: its id is new, so what it asks of a
/// tool is asked under keys of its own, and nothing it does is taken for a
/// step of the run it came from. Handed back: what writes the event that says
/// where it came from.
fn named(kept: &mut [Value], id: Option<&str>) -> impl FnOnce(Value) -> Value {
    let old = kept[0]["data"]["id"].as_str().unwrap_or("run").to_string();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let id = id.map_or_else(|| format!("{old}-fork-{stamp:x}"), String::from);
    kept[0]["data"]["id"] = json!(id);
    let (plan, path) = (kept[0]["plan"].clone(), kept[0]["path"].clone());
    let forks = kept.iter().filter(|e| e["kind"] == "run.forked").count();
    move |data| {
        json!({"ts": stamp, "plan": plan, "addr": "1", "path": path, "kind": "run.forked",
            "k": format!("1|run.forked|0|{forks}"), "data": data})
    }
}

/// The events a fork begins with: those of a run as it stood where `back`
/// says, with what it changes, under an id of its own. `from` is what the run
/// is called.
pub fn cut(
    file: &File,
    mut evs: Vec<Value>,
    from: &str,
    back: &Back,
    by: &str,
    id: Option<&str>,
) -> Result<(Vec<Value>, Forked), String> {
    if evs.is_empty() || evs[0]["kind"] != "run.started" {
        return Err(format!("{from}: not a run (no `run.started` first)"));
    }
    if let Some(of) = back.of.filter(|n| *n > 0) {
        evs.truncate(of);
    }
    let total = evs.len();
    if back.failed {
        if back.at.is_some() || back.before.is_some() || !back.set.is_empty() {
            return Err("`--failed` says by itself where the new run goes on from: `--before`, `--at` and `--set` are for a run that goes on from somewhere else".into());
        }
        let it = crate::tried_again::events(file, &evs, from)?;
        let dropped = total - it.events.len();
        let paths: Vec<String> = it.steps.into_iter().map(|(_, path)| path).collect();
        let mut kept = it.events;
        let (head, name) = (
            evs.last().and_then(|e| e["h"].as_str()),
            named(&mut kept, id),
        );
        let mut data = json!({"from": from, "at": total, "by": by, "of": total,
            "failed": paths, "keys": it.keys});
        if let Some(h) = head {
            data["head"] = json!(h);
        }
        kept.push(name(data));
        let done = Forked {
            kept: kept.len() - 1,
            at: kept.len() - 1,
            dropped,
            changed: vec![],
            again: paths,
            stands: vec![],
        };
        return Ok((kept, done));
    }
    let point = match (back.at, &back.before) {
        (Some(_), Some(_)) => {
            return Err("give `--at` or `--before`, not both: each is where the fork goes on from".into())
        }
        (None, None) if back.set.is_empty() => {
            return Err("say where to go back to: `--before <step>`, `--at <event>` (see `leash history`) or `--set <step>=<value>`".into())
        }
        (None, None) => None,
        (Some(n), None) => {
            if n == 0 || n > total {
                return Err(format!("{from} has events 1 to {total}: there is no event {n}"));
            }
            Some(n)
        }
        (None, Some(step)) => Some(begins(file, &evs, step, from)?),
    };
    let mut changed = vec![];
    let mut now = vec![];
    let mut given: Vec<(Given, Value)> = vec![];
    // With no point said, the run goes on from the last thing changed.
    let mut cut = point.unwrap_or(1);
    // The event of the step it goes on from.
    let mut goes_on = cut;
    for (name, value) in &back.set {
        let handed = match evs.iter().any(|e| ends(e) && is_of(e, name)) {
            true => None,
            false => Some(Handed::of(file, name)),
        };
        let of = |e: &Value| ends(e) && handed.as_ref().map_or_else(|| is_of(e, name), |h| h.is(e));
        let sits = evs[..point.unwrap_or(total)].iter().rposition(of);
        let Some(i) = sits else {
            if let Some(was) = input(file, &mut evs[0], name, value)? {
                let value = &evs[0]["data"]["inputs"][name];
                now.push(json!({"input": name, "was": was, "now": value}));
                changed.push((name.clone(), was));
                continue;
            }
            if let Some(why) = heard(&evs, name) {
                return Err(why);
            }
            if let Some(place) = a_let(file, &evs, name, point.is_some(), value)? {
                now.push(place);
                changed.push((name.clone(), Value::Null));
                continue;
            }
            // A step that has not ended there is given its result, and the
            // new run goes on past it.
            if let Some(g) = a_step(file, &evs, name)? {
                let has = evs[..point.unwrap_or(total)]
                    .iter()
                    .position(|e| e["addr"] == g.addr.as_str());
                let over = |e: &Value| {
                    e["addr"] == "1"
                        && matches!(
                            e["kind"].as_str(),
                            Some("run.done" | "run.failed" | "run.cancelled")
                        )
                };
                if point.is_none() {
                    match has {
                        Some(i) if i > cut => (cut, goes_on) = (i, i),
                        Some(_) => {}
                        None if evs.iter().any(over) => {
                            return Err(format!(
                                "step {name} was not reached in {from}, which has ended: say where the new run goes on from too, with `--before <step>` or `--at <event>`"
                            ))
                        }
                        None => (cut, goes_on) = (total, total),
                    }
                }
                let mut value = value.clone();
                crate::expr::fit(&mut value, &g.ty, file).map_err(|why| {
                    format!(
                        "{} hands in a {}: {why}",
                        g.path,
                        crate::expr::type_name(&g.ty)
                    )
                })?;
                let key = if g.kind == "run" { "run" } else { "addr" };
                now.push(json!({key: g.addr, "now": value, "given": true}));
                changed.push((g.addr.clone(), Value::Null));
                given.push((g, value));
                continue;
            }
            let done = steps_of(&evs, ends);
            return Err(match done.is_empty() {
                true => format!("no step of {from} has ended, `{name}` neither: `leash history` lists its events, and `--at <event>` goes back to one of them"),
                false => format!("no step {name} ended in {from}, and the run has no such input. The steps that ended: {done}"),
            });
        };
        let path = evs[i]["path"].as_str().unwrap_or("").to_string();
        let Some(ty) = type_of(file, &path) else {
            return Err(format!(
                "{path}: no such step in this program, so its result cannot be checked"
            ));
        };
        let mut value = value.clone();
        crate::expr::fit(&mut value, &ty, file)
            .map_err(|why| format!("{path} hands in a {}: {why}", crate::expr::type_name(&ty)))?;
        let addr = evs[i]["addr"].as_str().unwrap_or(name).to_string();
        let mut was = Value::Null;
        if evs[i]["kind"] == "workflow.done" {
            // Its steps stay as they were played; what it hands in is this,
            // given where the runtime comes to its end.
            evs[i]["data"]["gave"] = crate::journal::brief(&value);
            now.push(json!({"run": addr, "now": value}));
        } else {
            was = evs[i]["data"]["output"].take();
            evs[i]["data"]["output"] = value.clone();
            now.push(json!({"addr": addr, "was": was, "now": value}));
        }
        changed.push((addr, was));
        if point.is_none() && i + 1 > cut {
            (cut, goes_on) = (i + 1, i);
        }
    }
    // What was done beside the step it goes back to stands (`beside`): asked
    // for a moment, `--at`, it is the run as it stood then. Nor where an
    // input or a `let` is another: whoever read it did so before.
    let steps: Option<Vec<String>> = (now.iter())
        .map(|n: &Value| Some(n["addr"].as_str().or(n["run"].as_str())?.to_string()))
        .collect();
    let beside = match (steps, back.at, evs.get(goes_on)) {
        (Some(changed), None, Some(step)) if step["addr"] != "1" => {
            crate::beside::kept(file, &evs, cut, step, &changed)
        }
        _ => vec![],
    };
    let left = evs.split_off(cut.min(evs.len()));
    let mut kept = evs;
    let mut data = json!({"from": from, "at": cut, "by": by, "of": total});
    // The hash of the line it goes on from: the new run's chain starts anew,
    // and this says which line of the old one it began after.
    if let Some(h) = kept.last().and_then(|e| e["h"].as_str()) {
        data["head"] = json!(h);
    }
    if !beside.is_empty() {
        data["beside"] = json!(beside.len());
    }
    kept.extend(beside);
    let stood = kept.len();
    let stands = stands(file, &left, &kept);
    let forked = named(&mut kept, id);
    if !now.is_empty() {
        data["set"] = Value::Array(now);
    }
    let forked = forked(data);
    let (stamp, plan) = (forked["ts"].clone(), forked["plan"].clone());
    kept.push(forked);
    // The step a run was forked past reads its result where it would have
    // written it. A `run` finds it on the line above.
    for (g, value) in given.iter().filter(|(g, _)| g.kind != "run") {
        let (kind, n) = match g.kind {
            "task" => ("task.done", 1),
            _ => ("call.done", 0),
        };
        kept.push(json!({
            "ts": stamp, "plan": plan, "addr": g.addr, "path": g.path, "kind": kind,
            "k": format!("{}|{kind}|{n}|0", g.addr),
            "data": {"output": value, "given": by},
        }));
    }
    let done = Forked {
        kept: stood,
        at: cut,
        dropped: total - stood,
        changed,
        again: vec![],
        stands,
    };
    Ok((kept, done))
}

/// What a person answered, or what a signal brought, is never rewritten: the
/// record would say of somebody what they did not say, and a no made a yes
/// would let a call through. The run goes back to before it was heard, and
/// hears it anew. `None`: the step is neither.
fn heard(evs: &[Value], addr: &str) -> Option<String> {
    let e = evs.iter().rfind(|e| {
        matches!(e["kind"].as_str(), Some("ask.answered" | "signal.received")) && is_of(e, addr)
    })?;
    Some(if e["kind"] == "ask.answered" {
        format!(
            "{addr} is a question, and what a person answered is theirs alone to change: go back to where it was asked with `--before {addr}`, then answer it again with `leash answer`"
        )
    } else {
        format!(
            "{addr} is a wait for a signal, and what came is not a step's result to change: `--before {addr}` goes back to where it waited, and the new run hears what its inbox holds, that signal among it if it is still there"
        )
    })
}

/// Gives an input of the run another value, held to its type: what it was.
/// `None`: the workflow has no input of that name.
fn input(
    file: &File,
    first: &mut Value,
    name: &str,
    value: &Value,
) -> Result<Option<Value>, String> {
    let wf = first["data"]["workflow"].as_str().unwrap_or("");
    let Some(p) = file
        .workflow(wf)
        .and_then(|w| w.params.iter().find(|p| p.name == name))
    else {
        return Ok(None);
    };
    let mut value = value.clone();
    crate::expr::fit(&mut value, &p.ty, file).map_err(|why| {
        format!(
            "input {name} is of type {}: {why}",
            crate::expr::type_name(&p.ty)
        )
    })?;
    let was = first["data"]["inputs"][name].take();
    first["data"]["inputs"][name] = value;
    Ok(Some(was))
}

/// The place of a `let` of the run a fork gives another value, and that
/// value, held to its type: what the runtime looks for when it gets there. A
/// `let` leaves no record, so the point the run goes on from is said with it.
/// `None`: no workflow the run began has a `let` of that name.
fn a_let(
    file: &File,
    evs: &[Value],
    said: &str,
    pointed: bool,
    value: &Value,
) -> Result<Option<Value>, String> {
    let (at, name) = said.rsplit_once('/').unwrap_or(("", said));
    let (name, idx) = name.split_at(name.find('[').unwrap_or(name.len()));
    // The last one begun that has it, as with a step.
    let begun = (evs.iter().rev()).filter(|e| e["kind"] == "workflow.started");
    let mut found = None;
    for e in begun {
        let path = e["path"].as_str().unwrap_or("");
        let last = path.rsplit('/').next().unwrap_or("");
        let of = last.split('[').next().unwrap_or("");
        if !at.is_empty() && at != path && at != last {
            continue;
        }
        let mut lets = vec![];
        for w in bodies(file, of) {
            lets_of(w, name, false, &mut lets);
        }
        if !lets.is_empty() {
            found = Some((e, lets));
            break;
        }
    }
    let Some((e, lets)) = found else {
        return Ok(None);
    };
    let looped = lets.iter().any(|(_, looped)| *looped);
    if looped && idx.is_empty() {
        return Err(format!(
            "`{name}` is worked out in a loop, once each time: say which, `{said}[1]`, by the number `leash history` gives the steps beside it"
        ));
    }
    if !looped && !idx.is_empty() {
        return Err(format!(
            "`{name}` is worked out once, not in a loop: name it `{}`",
            said.strip_suffix(idx).unwrap_or(said)
        ));
    }
    if !pointed {
        return Err(format!(
            "`{name}` is a `let`, which leaves no record of its own: say where the run goes on from too, with `--before <step>` or `--at <event>`"
        ));
    }
    let mut value = value.clone();
    for (line, _) in lets {
        let Some(ty) = file.lets.get(&format!("{name}@{line}")) else {
            return Err(format!(
                "what `{name}` holds is not known, so a value for it cannot be checked: say it in the program, `let {name}: Type = ...`"
            ));
        };
        crate::expr::fit(&mut value, ty, file)
            .map_err(|why| format!("`{name}` is a {}: {why}", crate::expr::type_name(ty)))?;
    }
    Ok(Some(json!({
        "let": name, "addr": e["addr"], "path": e["path"], "idx": idx, "now": value,
    })))
}

/// A step a fork is given the result of, and goes on past.
struct Given {
    kind: &'static str,
    addr: String,
    path: String,
    ty: Type,
}

/// The step of a name (its own, or what its result is called) in the last
/// workflow begun that has it: where the runtime comes to it. `None`: no
/// workflow the run began has a step of that name whose result can be given.
fn a_step(file: &File, evs: &[Value], said: &str) -> Result<Option<Given>, String> {
    let (at, name) = said.rsplit_once('/').unwrap_or(("", said));
    let (name, idx) = name.split_at(name.find('[').unwrap_or(name.len()));
    let begun = (evs.iter().rev()).filter(|e| e["kind"] == "workflow.started");
    for e in begun {
        let (addr, path) = (
            e["addr"].as_str().unwrap_or(""),
            e["path"].as_str().unwrap_or(""),
        );
        let last = path.rsplit('/').next().unwrap_or("");
        if !at.is_empty() && at != path && at != last {
            continue;
        }
        let of = last.split('[').next().unwrap_or("");
        let mut steps = vec![];
        for w in bodies(file, of) {
            steps_named(file, w, name, false, &mut steps);
        }
        // By its own name before what its result is called.
        steps.sort_by_key(|s| s.called != name);
        let own = steps.first().is_some_and(|s| s.called == name);
        steps.retain(|s| !own || s.called == name);
        let step = match steps.len() {
            0 => continue,
            1 => steps.remove(0),
            n => {
                return Err(format!(
                    "`{of}` has {n} steps called `{name}`: go back to before the one meant, and let the run play it"
                ))
            }
        };
        if step.looped && idx.is_empty() {
            return Err(format!(
                "`{name}` is a step of a loop, played once each time: say which, `{said}[0]` for the first, by the number `leash history` gives the steps beside it"
            ));
        }
        if !step.looped && !idx.is_empty() {
            return Err(format!(
                "`{name}` is played once, not in a loop: name it `{}`",
                said.strip_suffix(idx).unwrap_or(said)
            ));
        }
        return Ok(Some(Given {
            kind: step.kind,
            addr: format!("{addr}.{}{idx}", step.num),
            path: format!("{path}/{}{idx}", step.called),
            ty: step.ty,
        }));
    }
    Ok(None)
}

struct Named {
    kind: &'static str,
    called: String,
    num: usize,
    ty: Type,
    looped: bool,
}

/// The tasks, calls and `run`s of this name in the steps of one workflow.
fn steps_named(file: &File, list: &[Step], name: &str, looped: bool, out: &mut Vec<Named>) {
    for s in list {
        let (kind, called, made, num, ty) = match s {
            Step::Task(t) => ("task", &t.name, &t.out_name, t.num, t.out_type.clone()),
            Step::Call(c) => ("call", &c.out_name, &c.out_name, c.num, c.out_type.clone()),
            Step::Run(r) if !r.background => {
                let Some(w) = file.workflow(&r.target) else {
                    continue;
                };
                ("run", &r.target, &r.out_name, r.num, w.out_type.clone())
            }
            // Another workflow, whose steps are its own.
            Step::Workflow(w) => ("run", &w.name, &w.name, w.num, w.out_type.clone()),
            other => {
                let looped = looped
                    || matches!(
                        other,
                        Step::For(_)
                            | Step::Repeat(_)
                            | Step::Listen(_)
                            | Step::Stages(_)
                            | Step::Follow(_)
                    );
                for b in other.blocks() {
                    steps_named(file, b, name, looped, out);
                }
                continue;
            }
        };
        if called == name || made == name {
            out.push(Named {
                kind,
                called: called.clone(),
                num,
                ty,
                looped,
            });
        }
    }
}

/// The steps of the workflows of this name, one inside another included.
fn bodies<'a>(file: &'a File, name: &str) -> Vec<&'a [Step]> {
    fn inside<'a>(list: &'a [Step], name: &str, out: &mut Vec<&'a [Step]>) {
        for s in list {
            if let Step::Workflow(w) = s {
                if w.name == name {
                    out.push(&w.body.steps);
                }
                inside(&w.body.steps, name, out);
            } else {
                for b in s.blocks() {
                    inside(b, name, out);
                }
            }
        }
    }
    let mut out = vec![];
    for w in &file.workflows {
        if w.name == name {
            out.push(&w.body.steps[..]);
        }
        inside(&w.body.steps, name, &mut out);
    }
    out
}

/// The `let`s of this name in the steps of one workflow: the line of each,
/// and whether it is in a loop.
fn lets_of(list: &[Step], name: &str, looped: bool, out: &mut Vec<(usize, bool)>) {
    for s in list {
        match s {
            Step::Let(n, _, line, _) if n == name => out.push((*line, looped)),
            // Another workflow, whose names are its own.
            Step::Workflow(_) => {}
            other => {
                let looped = looped
                    || matches!(
                        other,
                        Step::For(_)
                            | Step::Repeat(_)
                            | Step::Listen(_)
                            | Step::Stages(_)
                            | Step::Follow(_)
                    );
                for b in other.blocks() {
                    lets_of(b, name, looped, out);
                }
            }
        }
    }
}

/// The type a step hands in, found from its path in the run
/// (`main/decide/recommend[1]` is a step named `recommend`).
fn type_of(file: &File, path: &str) -> Option<Type> {
    let last = path.rsplit('/').next()?;
    let name = last.split('[').next()?;
    let mut found: Vec<Type> = vec![];
    fn walk(list: &[Step], name: &str, out: &mut Vec<Type>) {
        for s in list {
            match s {
                Step::Task(t) if t.name == name => out.push(t.out_type.clone()),
                Step::Call(c) if c.out_name == name => out.push(c.out_type.clone()),
                Step::Workflow(w) => {
                    if w.name == name {
                        out.push(w.out_type.clone());
                    }
                    walk(&w.body.steps, name, out)
                }
                other => {
                    for b in other.blocks() {
                        walk(b, name, out);
                    }
                }
            }
        }
    }
    for w in &file.workflows {
        if w.name == name {
            found.push(w.out_type.clone());
        }
        walk(&w.body.steps, name, &mut found);
    }
    found.dedup();
    match found.as_slice() {
        [one] => Some(one.clone()),
        _ => None,
    }
}
