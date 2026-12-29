//! The runtime owns the control flow. An agent is handed one task at a time,
//! never the plan: it cannot skip a step, reorder two, or call a task done.
//! "Done" is the runtime's own verdict, after the output's type and every
//! `ensure` have passed.

mod scope;

use crate::ast::*;
use crate::expr::{self, conform, Env};
use crate::failure::{self, FailKind, Failure, GoesOn};
use crate::host::{Call, Host, Msg, Said, ToolResult, ToolSpec, TurnRequest};
use crate::journal::{as_it_was, key_of, Journal, Shared, Walk};
use crate::real::Real as _;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

mod accounts;
mod again;
mod began;
mod branches;
mod call;
mod coming;
mod condense;
mod desk;
mod hands;
mod hold;
mod kept;
mod learn;
mod lent;
mod listen;
mod looks;
mod loose;
mod moves;
mod nap;
mod stages;
pub(crate) use nap::spelled;
mod notes;
mod once;
pub mod others;
pub mod queued;
mod race;
mod reuse;
mod room;
mod rubric;
mod sent;
mod several;
use several::received;
mod stops;
mod talk;
mod together;
mod tries;
mod turnstile;
use turnstile::Pass;
mod undo;
mod until;
mod when;
mod whole;

pub enum Stop {
    /// A human has to answer before this branch can go on.
    Waiting,
    Failed(String),
    /// The run was told to stop. Not a failure: no `on fail` plays, nothing
    /// is tried again, nobody is asked.
    Cancelled,
}

#[derive(Debug)]
pub enum Outcome {
    Done(Value),
    Waiting,
    Failed(String),
    /// Stopped from outside before it ended: by whom, and why.
    Cancelled(crate::host::Stopped),
}

/// What a workflow's budget allows and what has been spent of it. Shared by
/// everything the workflow contains, side by side or not.
#[derive(Default)]
pub struct Spend {
    credits: Option<i64>,
    used: i64,
    ms: Option<i64>,
    used_ms: i64,
    cost: Option<Limit>,
    used_micros: i64,
}

/// The `cost` of a budget: so many millionths of a currency.
struct Limit {
    micros: i64,
    currency: String,
}

/// A value written one way only: the entries of every object in the order
/// of their names. A model that lists the same arguments in another order has
/// asked for the same thing.
fn canonical(v: &Value) -> String {
    match v {
        Value::Object(m) => {
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort();
            let parts: Vec<String> = keys
                .iter()
                .map(|k| format!("{}:{}", Value::from(k.as_str()), canonical(&m[*k])))
                .collect();
            format!("{{{}}}", parts.join(","))
        }
        Value::Array(a) => format!(
            "[{}]",
            a.iter().map(canonical).collect::<Vec<_>>().join(",")
        ),
        other => other.to_string(),
    }
}

/// `nth` tells apart the same call made again within one attempt (reading a
/// second page, asking whether a job is finished): each is its own call.
fn call_key(run: &str, addr: &str, tool: &str, args: &Value, nth: u32) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    for part in [run, addr, tool, &canonical(args), &nth.to_string()] {
        h.update(part.as_bytes());
        h.update([0]);
    }
    h.finalize()
        .iter()
        .take(12)
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// What a turn cost in money, when the agent has a price: millionths of the
/// currency, counted in whole numbers.
/// What a turn cost: input read from the provider's cache at the share the
/// provider bills for it, input written to it at a quarter more.
fn turn_money(agent: &AgentDecl, t: &crate::host::Turn) -> Value {
    let Some((p_in, p_out, currency)) = &agent.price else {
        return Value::Null;
    };
    if let Some((micros, _)) = t.paid.as_ref().filter(|(_, c)| c == currency) {
        return json!({"currency": currency, "micros": micros});
    }
    let (p_in, p_out) = (*p_in as i128, *p_out as i128);
    // Read back from the cache: at the price the program gives, or else at
    // a Claude model's own share of the input price. Another provider's
    // share is its own and changes from one model to the next (a half, a
    // quarter, a tenth): unsaid, such a token is counted at the whole input
    // price, which is never less than what it cost.
    let read = match (agent.cached_price, cache_read_share(&agent.model)) {
        (Some(c), _) => t.cache_read as i128 * c as i128,
        (None, Some(share)) => t.cache_read as i128 * p_in / share as i128,
        (None, None) => t.cache_read as i128 * p_in,
    };
    let micros = (t.input_tokens as i128 * p_in
        + read
        + t.cache_write as i128 * p_in * 5 / 4
        + t.output_tokens as i128 * p_out)
        / 1_000_000;
    // And the searches its provider made meanwhile, each at its price.
    let micros = micros as i64 + crate::by_provider::cost(agent, &t.raw);
    json!({"currency": currency, "micros": micros})
}

/// How many cached input tokens cost as much as one sent afresh, for the
/// Claude models, whose share is known.
fn cache_read_share(model: &str) -> Option<u64> {
    if !model.contains("claude-") {
        return None;
    }
    Some(
        if [
            "claude-fable-5-1",
            "claude-fable-5-2",
            "claude-mythos-5-1",
            "claude-mythos-5-2",
        ]
        .iter()
        .any(|m| model.contains(m))
        {
            40
        } else if [
            "claude-opus-5-5",
            "claude-opus-5-6",
            "claude-sonnet-5-5",
            "claude-sonnet-5-6",
        ]
        .iter()
        .any(|m| model.contains(m))
        {
            20
        } else {
            10
        },
    )
}

fn money(agent: &AgentDecl, input: u64, output: u64) -> Value {
    match &agent.price {
        Some((p_in, p_out, currency)) => {
            let micros =
                (input as i128 * *p_in as i128 + output as i128 * *p_out as i128) / 1_000_000;
            json!({"currency": currency, "micros": micros as i64})
        }
        None => Value::Null,
    }
}

/// What a judge says is wrong, on one line and short: it is told to the
/// agent that wrote the result.
fn reason_line(w: &str) -> String {
    let one = w.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() > 300 {
        format!("{}...", one.chars().take(300).collect::<String>())
    } else {
        one
    }
}

/// A name for a run that no other run has: the time, the process, and a
/// count within the process.
fn new_run_id() -> String {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    format!(
        "{:x}-{:x}-{:x}",
        now_ms(),
        std::process::id(),
        COUNT.fetch_add(1, Ordering::SeqCst)
    )
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Why an attempt did not produce a result.
enum Fault {
    /// A reason, and the model turns it cost.
    Attempt(String, i64),
    Budget(String),
    /// A limit of the program's policy is reached.
    Policy(String),
    /// A person must say yes to a tool call first: the run waits.
    Waiting,
    /// The run was told to stop.
    Cancelled,
    /// An attempt that failed in a way with a kind (SPEC §7, failure kinds):
    /// what it said, and the model turns it cost.
    Kinded(Failure, i64),
    /// Not a failure: the agent handed the task to another (`handoffs:`), or
    /// gave it the floor (`speakers:`), after so many turns.
    Handed(desk::Over, i64),
}

/// Which of a task's checks are asked now. A task with `best of` asks the
/// checks it computes of each candidate, and the judges of the one picked.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
enum Asked {
    #[default]
    All,
    /// Not the judges.
    Computed,
    /// Only the judges.
    Judges,
    /// Of a result used again: not the judges, who accepted it, nor what is
    /// held against the answers of tools this run did not call.
    Again,
}

/// The state of a task that makes candidates, and of the checks of a step
/// that is judged only now and then.
#[derive(Debug, Clone, Default)]
struct Picking {
    /// The candidate being made (counted from 1), 0 when there is none.
    cand: u32,
    asked: Asked,
    /// What names a step's record of judged runs (`sampling::id`): the task
    /// being validated, and its fingerprint.
    step: (String, u32),
    /// The path of the task being validated, for what is written on the journal.
    path: String,
    /// The last check asked was a judge this run was not picked to meet.
    skipped: bool,
    /// A result that passed every `ensure`, held while the agent is asked
    /// once more for what a `should` says. Whatever comes of the asking, the
    /// task has this one.
    kept: Option<Kept>,
}

/// The number the checks of a value set by a fork are written under: no
/// attempt of the task has it.
const SET_BY_FORK: u32 = 2000;

/// One `notify` of a workflow's `on fail`, for a step that failed under it.
/// Those words are the workflow's: a step set aside by an `isolated` loop
/// leaves the workflow going, so they are held, and said if it fails itself.
#[derive(Debug)]
struct Word {
    /// Which hook on the stack it is of, and which of its actions.
    hook: usize,
    act: usize,
    /// The step that failed: of several, the last in the plan's order speaks.
    step: String,
    role: String,
    message: String,
    /// Said already, by a step no loop set aside.
    said: bool,
}

/// The items of queues a run took, by the queue and the item's id: those a
/// loop began, and those that failed in a loop that goes on without them.
#[derive(Debug, Default)]
struct Hands {
    /// The queue behind each name a `for ... in q.ready` takes under.
    queues: HashMap<String, String>,
    begun: Vec<(String, String)>,
    failed: Vec<(String, String)>,
}

/// The first wait of an item a run failed on: five minutes
/// (`LEASH_RETRY_SECS` changes it). It is four times longer each time.
fn retry_first_ms() -> u64 {
    std::env::var("LEASH_RETRY_SECS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|n| *n >= 1)
        .unwrap_or(300)
        * 1000
}

/// A result good enough to take, and what it falls short of.
#[derive(Debug, Clone)]
struct Kept {
    output: Value,
    turns: i64,
    unmet: Vec<Unmet>,
}

/// A `should` a result does not meet: as written, what was measured with
/// what it means in words, and by how much a bound is passed (0 when the
/// condition has no measure). `slight`: a length passed by a tenth or less,
/// and nothing else: on the record, and not asked about.
#[derive(Debug, Clone)]
struct Unmet {
    src: String,
    why: String,
    by: i64,
    slight: bool,
}

/// What of a result is its task said again (`own_words`).
enum Own {
    /// It is not a result, or must not go out: refused.
    Refused(String),
    /// A text of it is worded as its task: asked about once more, and kept.
    Wording(Vec<Unmet>),
}

/// A text of a result that says its task again, as what it falls short of.
fn echo(shown: &str, what: &str, text: &str) -> Unmet {
    Unmet {
        src: format!("`{shown}` says what was found or done, not {what} again"),
        why: format!(" (it says {})", expr::short(&Value::from(text), 80)),
        by: 0,
        slight: false,
    }
}

/// How many values a result holds, whatever they are nested in.
fn leaves(v: &Value) -> usize {
    match v {
        Value::Null => 0,
        Value::Array(items) => items.iter().map(leaves).sum(),
        Value::Object(m) => m.values().map(leaves).sum(),
        _ => 1,
    }
}

/// How the engine's answer begins when it asks once more.
const AGAIN: &str = "Almost: everything required holds, and one more pass is asked for.";

/// How it begins when what was handed in does not have its form.
const FORM: &str = "Not taken yet, for its form alone:";

/// Whether the last thing said to the agent asks it once more for its
/// result: for what a `should` of its task says, or for its form.
pub(crate) fn asked_again(messages: &[Msg]) -> bool {
    matches!(messages.last(), Some(Msg::ToolResults(r)) if r.iter().any(|r| r.content.starts_with(AGAIN) || r.content.starts_with(FORM)))
}

/// Why a rule of the policy held a call back.
enum Held {
    /// `never`: refused as a shut gate refuses.
    Shut(String),
    /// `ask`, and the person said no, or nobody answered in time.
    Refused(String),
    /// The same where the policy says `refused skip`: an agent is told, with
    /// the words the policy has for it, and goes on. For the engine's own
    /// calls it is a no like any other.
    Told(String, String),
    /// Waiting for the answer, or told to stop.
    Stop(Stop),
}

/// What an `emit` says: the value, the id that the program gives the signal,
/// if it does, and what else it says of it.
type Spoken = (Value, Option<String>, crate::inbox::About);

/// A call that is not made, since its service is not there, or is left alone.
fn not_asked(full: &str, said: &str) -> Value {
    let mut d = json!({"tool": full, "broken": true});
    if crate::rest::said(said) {
        d["why"] = json!(said);
    }
    d
}

/// `received`: what a run's first line says of the signals that began it.
fn received_of(file: &File, origin: &Value) -> Value {
    let name = origin["signal"].as_str().unwrap_or("");
    let urgent = origin["from"] == "urgent";
    let list: Vec<Value> = origin["signals"]
        .as_array()
        .into_iter()
        .flatten()
        // One of several says which signal it is.
        .map(|s| crate::attributes::record(file, s["signal"].as_str().unwrap_or(name), s, urgent))
        .collect();
    Value::Array(list)
}

/// The host as an `ensure` sees it: tools only, behind the gates, on record.
struct Guard<'g> {
    inner: &'g mut dyn Host,
    root: Option<&'g std::path::Path>,
    blocked: &'g HashMap<String, String>,
    log: &'g mut Vec<(String, Value, Result<String, String>, bool)>,
    said: &'g mut Option<Result<Value, String>>,
    ms: &'g mut i64,
    early: &'g mut HashMap<String, Value>,
    /// Asked before the model writes: keep the answer for the check.
    keep: bool,
    /// What the policy holds a call to: where it goes, what it is given.
    file: &'g File,
    fence: crate::data_policy::Fence,
    /// Whose account each set acts on here, or why it cannot.
    acting: HashMap<String, Result<Option<crate::host::Acting>, String>>,
}

impl Host for Guard<'_> {
    fn turn(&mut self, _: &TurnRequest) -> Result<crate::host::Turn, String> {
        Err("an `ensure` cannot call an agent".into())
    }
    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        self.inner.tool_spec(full)
    }
    fn lacks(&mut self, full: &str) -> bool {
        self.inner.lacks(full)
    }
    fn not_listed(&mut self, full: &str) -> Option<String> {
        self.inner.not_listed(full)
    }
    fn tool(&mut self, full: &str, args: &Value) -> Result<Value, String> {
        *self.said = None;
        if let Some(src) = self.blocked.get(full) {
            self.log
                .push((full.to_string(), args.clone(), Err(src.clone()), true));
            if crate::rest::said(src) {
                *self.said = Some(Err(src.clone()));
                return Err(src.clone());
            }
            return Err(format!("`{full}` blocked by gate: {src}"));
        }
        // The engine's own `check` goes where the policy lets it, with what
        // the policy lets it have.
        let _pin = match self.fence.call(self.file, None, full, args) {
            Ok(pin) => pin,
            Err(r) => {
                let said = format!("`{full}` blocked by {}: {}", r.by(), r.why);
                self.log
                    .push((full.to_string(), args.clone(), Err(said.clone()), true));
                return Err(said);
            }
        };
        let key = format!("{full}\u{0}{args}");
        // Already asked for this attempt, and on the record then: two
        // checks on one page ask it once.
        if let Some(v) = self.early.get(&key) {
            *self.said = Some(Ok(v.clone()));
            return Ok(v.clone());
        }
        let began = Instant::now();
        // The engine's own tools answer here, past the gate and on the
        // record like any other.
        let own = if self.inner.answers_for(full) {
            None
        } else {
            let writes = self.inner.writes_files();
            crate::builtin::call_reading_in(
                full,
                args,
                &Value::Null,
                self.root,
                writes,
                crate::egress::sandbox_for(self.file, None).as_ref(),
            )
        };
        let r = match own {
            Some(own) => own,
            None => match self.acting.get(full.split('.').next().unwrap_or("")) {
                Some(Err(why)) => Err(why.clone()),
                Some(Ok(of)) => {
                    self.inner.on_account(of.as_ref());
                    let r = self.inner.tool(full, args);
                    self.inner.on_account(None);
                    r
                }
                None => self.inner.tool(full, args),
            },
        };
        *self.ms += began.elapsed().as_millis() as i64;
        *self.said = Some(r.clone());
        let shown = match &r {
            Ok(v) => Ok(expr::text(v)),
            Err(m) => Err(m.clone()),
        };
        self.log
            .push((full.to_string(), args.clone(), shown, false));
        if let (true, Ok(v)) = (self.keep, &r) {
            self.early.insert(key, v.clone());
        }
        r
    }
    fn judge(&mut self, a: &AgentDecl, t: &str, p: &str, o: &Value) -> Option<bool> {
        self.inner.judge(a, t, p, o)
    }
    fn judge_why(&mut self, a: &AgentDecl, t: &str, p: &str, o: &Value) -> Option<(bool, String)> {
        self.inner.judge_why(a, t, p, o)
    }
    fn judge_kit(
        &mut self,
        a: &AgentDecl,
        t: &str,
        p: &str,
        o: &Value,
        kit: &crate::host::JudgeKit,
    ) -> Option<crate::host::Said> {
        self.inner.judge_kit(a, t, p, o, kit)
    }
    fn pick_one(
        &mut self,
        a: &AgentDecl,
        t: &str,
        p: &str,
        c: &[Value],
    ) -> Option<(usize, String)> {
        self.inner.pick_one(a, t, p, c)
    }
    fn handler(&mut self, c: &Call) -> Result<(), String> {
        self.inner.handler(c)
    }
}

/// Whether a run may start at all: the role, the context, the inputs. Checked
/// before anything is written, so a refused launch leaves no half-run behind.
pub fn preflight(
    file: &File,
    wf: &Workflow,
    inputs: &Value,
    context: &Value,
    role: &str,
) -> Result<(), String> {
    if let Some(acc) = &wf.body.access {
        if !acc.run.is_empty() && !acc.run.iter().any(|r| r == role) {
            let who = match (role, acc.run.first()) {
                ("", Some(r)) => {
                    format!(": nobody is said to run it, `run {}(...) as {r}`", wf.name)
                }
                _ => String::new(),
            };
            return Err(format!("role `{role}` may not run `{}`{who}", wf.name));
        }
    }
    for name in &file.context {
        let ty = file.context_type(name);
        match (context.get(name), ty) {
            (None, Some(Type::Optional(_))) => {}
            (None, _) => return Err(format!("context value `{name}` is missing")),
            (Some(v), Some(ty)) => conform(&expr::whole(v.clone(), ty, file), ty, file)
                .map_err(|m| format!("context value `{name}`: {m}"))?,
            (Some(_), None) => {}
        }
    }
    if !inputs.is_object() {
        return Err("inputs must be an object: one entry per input".into());
    }
    for (name, _) in inputs.as_object().into_iter().flatten() {
        if !wf.params.iter().any(|p| &p.name == name) {
            let known: Vec<&str> = wf.params.iter().map(|p| p.name.as_str()).collect();
            return Err(format!(
                "`{}` has no input `{name}` (it takes: {})",
                wf.name,
                known.join(", ")
            ));
        }
    }
    for p in &wf.params {
        match inputs.get(&p.name) {
            Some(v) => conform(&expr::whole(v.clone(), &p.ty, file), &p.ty, file)
                .map_err(|m| format!("input `{}`: {m}", p.name))?,
            None if p.default.is_none() => return Err(format!("input `{}` is missing", p.name)),
            None => {}
        }
        // A workflow that leaves failures to the agent it is handed is handed
        // one that says what happens then, wherever it is in the value.
        if let (true, Some(v)) = (wf.leans.contains(&p.name), inputs.get(&p.name)) {
            let mut named = vec![];
            expr::agents_in(v, &p.ty, file, &mut named);
            if let Some(agent) = named.iter().find(|a| file.agent_policy(a).is_none()) {
                return Err(format!(
                    "input `{}`: {}",
                    p.name,
                    crate::flow::unheard(&wf.name, &p.name, agent)
                ));
            }
        }
    }
    Ok(())
}

/// Whether a run may begin at `at`: `preflight`, and what the workflow
/// requires of its inputs. A run played again has begun: on the day it did,
/// they met it.
pub fn may_begin(
    file: &File,
    wf: &Workflow,
    inputs: &Value,
    context: &Value,
    role: &str,
    at: u64,
) -> Result<(), String> {
    preflight(file, wf, inputs, context, role)?;
    match crate::required::refuses(file, wf, inputs, at) {
        Some(words) => Err(words),
        None => Ok(()),
    }
}

/// Whether `preflight` refused for who asks, not for what was given.
pub fn not_for_role(why: &str) -> bool {
    why.starts_with("role `") && why.contains("` may not run `")
}

/// Who may tell a run to stop: whoever began it, whoever may run its
/// workflow, whoever decides in it, or whom it names (`access { cancel: … }`),
/// and then nobody else. A workflow that says nothing of who runs it or
/// decides in it is stopped by anyone who can reach it.
pub fn may_cancel(wf: &Workflow, role: &str, began: &str) -> Result<(), String> {
    may_stop(wf, "cancel", role, began)
}

/// The same for `cancel`, or `pause`: to hold it, and let it go on.
pub fn may_stop(wf: &Workflow, what: &str, role: &str, began: &str) -> Result<(), String> {
    let Some(acc) = &wf.body.access else {
        return Ok(());
    };
    let own = acc.own(what).is_some();
    let who = acc.who(what);
    let theirs = !own && !role.is_empty() && role == began;
    if who.is_empty() && !own || theirs || who.iter().any(|r| *r == role) {
        return Ok(());
    }
    let who = who.iter().map(|r| r.as_str()).collect::<Vec<_>>();
    Err(format!(
        "role `{role}` may not {} `{}`: that is for {}",
        if what == "cancel" { "stop" } else { "pause" },
        wf.name,
        match own {
            true => who.join(", "),
            false => format!(
                "whoever began the run, runs the workflow or decides in it ({})",
                who.join(", ")
            ),
        }
    ))
}

/// Whether `role` may say something to the agents of a run of `wf`: a role
/// that decides in it, or one that runs it where nobody is said to decide,
/// or whom it names (`access { tell: … }`). Not whoever began it: what a
/// visitor writes is not the program's own word, and an agent that acts is
/// kept from it.
pub fn may_tell(wf: &Workflow, role: &str) -> Result<(), String> {
    let Some(acc) = &wf.body.access else {
        return Ok(());
    };
    let own = acc.own("tell").is_some();
    let who = acc.who("tell");
    if who.is_empty() && !own || who.iter().any(|r| *r == role) {
        return Ok(());
    }
    let who = who.iter().map(|r| r.as_str()).collect::<Vec<_>>();
    Err(format!(
        "role `{role}` may not speak to the agents of `{}`: that is for {}",
        wf.name,
        match (own, acc.decide.is_empty()) {
            (true, _) => who.join(", "),
            (_, true) => format!("whoever runs it ({})", who.join(", ")),
            _ => format!("whoever decides in it ({})", who.join(", ")),
        }
    ))
}

/// Whether `role` may go back in a run of `wf`: begin another one from a point
/// of it, as whoever runs the workflow or decides in it may. With a result or
/// an input changed (`changes`), that is for who decides (who runs it, where
/// nobody is said to): what they write stands where an agent's checked work did.
pub fn may_fork(wf: &Workflow, role: &str, changes: bool) -> Result<(), String> {
    let Some(acc) = &wf.body.access else {
        return Ok(());
    };
    let own = acc.own("fork").is_some();
    let who: Vec<&String> = match changes && !acc.decide.is_empty() && !own {
        true => acc.decide.iter().collect(),
        false => acc.who("fork"),
    };
    let anyone = !own && acc.run.is_empty() && acc.decide.is_empty();
    if anyone || who.iter().any(|r| *r == role) {
        return Ok(());
    }
    let who: Vec<&str> = who.iter().map(|r| r.as_str()).collect();
    Err(format!(
        "role `{role}` may not go back in a run of `{}`{}: that is for {}",
        wf.name,
        if changes {
            " with something changed"
        } else {
            ""
        },
        who.join(", ")
    ))
}

/// Who is told when a run fails and nothing on the way told anyone: those
/// who decide, else those the workflow's `on fail` names, else those the
/// `on fail` of its agents name.
fn heard_roles(file: &File, wf: &Workflow) -> Vec<String> {
    if let Some(acc) = wf.body.access.as_ref().filter(|a| !a.decide.is_empty()) {
        return acc.decide.clone();
    }
    let mut roles = vec![];
    let own = wf.body.hooks.iter().filter_map(|h| match h {
        Hook::OnFail(acts, _) => Some(acts.as_slice()),
        _ => None,
    });
    let agents = wf
        .body
        .agents
        .iter()
        .filter_map(|r| file.agent_policy(&r.name));
    for acts in own.chain(agents) {
        for a in acts {
            if let Action::Notify(r, _) | Action::Ask(r, _, _) = a {
                if !roles.contains(r) {
                    roles.push(r.clone());
                }
            }
        }
    }
    roles
}

/// An agent as a workflow or a task named it: with what it was given written
/// into its text and its settings, and the values themselves, for what its
/// `on fail` tells people.
#[derive(Debug)]
pub struct Bound {
    agent: AgentDecl,
    values: HashMap<String, Value>,
}

impl Bound {
    /// The agent as a value a workflow can be handed: its name and what it
    /// was given.
    fn value(&self) -> Value {
        json!({"agent": self.agent.name, "given": self.values})
    }
}

/// One level of the policies a task can fail under: what is written, and
/// whether it is an agent's own (what it tells people reads that agent).
#[derive(Clone, Copy)]
struct Level<'a> {
    acts: &'a [Action],
    agent_owned: bool,
}

/// The plain part of a level's `on fail`, if the level has one: a level
/// that holds only sections for kinds of failure says nothing of the rest.
fn plain_level(l: Option<&[Action]>) -> Option<&[Action]> {
    l.filter(|l| !failure::plain(l).is_empty() || !l.iter().any(|a| matches!(a, Action::Kind(..))))
        .map(failure::plain)
}

/// The section of an `on fail` that takes charge of a failure.
#[derive(Clone, Copy)]
struct Charge<'a> {
    acts: &'a [Action],
    /// Whether the policy is an agent's own.
    agent_owned: bool,
    /// The kind of the failure.
    kind: FailKind,
    /// Which level, and which of its sections.
    at: (usize, usize),
    /// Whether a condition chose it.
    chosen: bool,
}

impl Charge<'_> {
    /// What its question is known by, which stands in the journal.
    fn key(&self) -> String {
        match (self.chosen, self.at) {
            (false, _) => self.kind.name().to_string(),
            (true, (level, nth)) => format!("{}#{level}.{nth}", self.kind.name()),
        }
    }

    /// What its retries are counted under, and its message: one count for the
    /// section, of however many kinds its failures are.
    fn counted(&self) -> String {
        format!("{}.{}", self.at.0, self.at.1)
    }
}

/// What an `on fail` message can read of the failure itself.
fn failure_values(last: &Value, reason: &str) -> Vec<(&'static str, Value)> {
    vec![
        ("failure", last["kind"].as_str().unwrap_or("other").into()),
        ("source", last["source"].as_str().unwrap_or("").into()),
        ("failed_tool", last["tool"].as_str().unwrap_or("").into()),
        (
            "failure_status",
            last["status"]
                .as_u64()
                .map(|n| n.to_string())
                .unwrap_or_default()
                .into(),
        ),
        ("failure_code", last["code"].as_str().unwrap_or("").into()),
        ("failure_title", last["title"].as_str().unwrap_or("").into()),
        ("failure_step", last["step"].as_str().unwrap_or("").into()),
        ("failure_path", last["path"].as_str().unwrap_or("").into()),
        ("failure_at", last["at"].as_str().unwrap_or("").into()),
        ("failure_reason", reason.into()),
    ]
}

/// Passages of a source a task was given. `of`: the agent whose own the
/// knowledge is, which alone reads them.
#[derive(Debug, Clone)]
struct Known {
    source: String,
    hits: Vec<Value>,
    untrusted: bool,
    of: Option<String>,
}

/// One step of a failed task's climb: who tries, how many times, and the
/// `on fail` that is played while the task is with them.
struct Rung<'a> {
    agent: Arc<Bound>,
    attempts: u32,
    policy: &'a [Action],
    /// The agent whose `on fail` that is, when it is an agent's: what it
    /// tells people reads what that agent was given.
    owner: Option<Arc<Bound>>,
}

/// What a run is given when nobody is there to give it: the values written
/// with a schedule or a test, worked out with nothing around them.
pub fn plain_inputs(file: &File, wf: &Workflow, given: &[(String, Expr)]) -> Result<Value, String> {
    let globals: HashMap<String, Value> = file
        .texts
        .iter()
        .map(|t| (t.name.clone(), t.value.clone()))
        .collect();
    let env = Env {
        file,
        globals: &globals,
        scopes: &[],
        agents: &[],
    };
    let mut inputs = serde_json::Map::new();
    for (name, e) in given {
        if !wf.params.iter().any(|p| &p.name == name) {
            continue;
        }
        let v = expr::eval(e, &env, &[], &mut crate::host::NoHost)
            .map_err(|m| format!("input `{name}`: {m}"))?;
        inputs.insert(name.clone(), v);
    }
    Ok(Value::Object(inputs))
}

enum Flow {
    Next,
    Return(Value),
    /// `begin again`: the run ends, and this one is begun in its place.
    Again(Box<Spawn>),
    /// `break`: the innermost loop around ends after this item or round.
    Break,
    /// `continue`: this item or round ends here; the loop goes on.
    Continue,
    /// `go to review(text: text)`: the stage it stands in ends here, and that
    /// one is played next, with this.
    Go(Box<(String, HashMap<String, Value>)>),
}

type R<T> = Result<T, Stop>;

/// What a workflow under way reads by name, the innermost block last.
type Scopes = Vec<HashMap<String, Value>>;

/// What a run waits for in `await_signal`: a signal under a condition, or a
/// time alone, for how long.
struct SigWait<'x> {
    signal: Option<&'x str>,
    bind: &'x str,
    cond: Option<&'x Expr>,
    within_ms: u64,
    for_text: &'x str,
    def: u32,
    follow: bool,
    /// What was said before the wait began is not heard.
    fresh: bool,
    /// It was looked for before in this play of the run, which has said so.
    again: bool,
}

pub type Observer<'a> = Box<dyn FnMut(&Value) + Send + 'a>;

/// One level of what a run is inside, as a debugger shows it: a workflow,
/// or a block of steps (an `if`'s branch, an item of a `for`, a round of a
/// `repeat`, a branch of a `parallel`), with the step it is at.
#[derive(Debug, Clone)]
pub struct Frame {
    /// `workflow welcome`, `for lead [2]`.
    pub name: String,
    /// The step it is at, in a few words (`task draft`), and its line (its
    /// file times `FILE_SPAN`). None until it has begun one.
    pub step: Option<String>,
    pub line: usize,
    /// The workflow's address in the plan (`1`, `1.3`).
    pub addr: String,
}

/// Where a run stands when a debugger is told: the levels it is inside,
/// the innermost last (its `step` is the step at hand), and what can be
/// read there.
pub struct Here<'x> {
    pub file: &'x File,
    pub frames: &'x [Frame],
    /// The step's own address and path, with the index of the loops around.
    pub addr: &'x str,
    pub path: &'x str,
    pub idx: &'x str,
    pub globals: &'x HashMap<String, Value>,
    pub scopes: &'x [HashMap<String, Value>],
    pub agents: &'x [(String, Value)],
}

impl Here<'_> {
    /// The line of the step at hand (its file times `FILE_SPAN`).
    pub fn line(&self) -> usize {
        self.frames.last().map(|f| f.line).unwrap_or(0)
    }
    /// One name for this step of this run: the same step of the same item
    /// is the same place, whichever walk of the plan reaches it.
    pub fn place(&self) -> String {
        format!("{}|{}|{}", self.addr, self.idx, self.line())
    }
    /// An expression worked out where the run stands, reaching nothing
    /// outside: no tool, no model.
    pub fn eval(&self, e: &Expr) -> Result<Value, String> {
        let env = Env {
            file: self.file,
            globals: self.globals,
            scopes: self.scopes,
            agents: self.agents,
        };
        expr::eval(e, &env, &[], &mut crate::host::NoHost)
    }
}

/// What a debugger is told of a run, as it is played: before each step
/// and after it, and each new event of the journal. It may hold the run
/// where it stands (return only when the run is to go on); the run's
/// thread waits for it. Steps side by side call it from their own threads.
/// A run with no debugger pays for none of this.
pub trait Debugger: Send + Sync {
    /// Before a step is played (or read back from the journal).
    fn before_step(&self, here: &Here<'_>);
    /// Once the step is played to its end without failing or waiting.
    fn after_step(&self, _here: &Here<'_>) {}
    /// A new event is in the journal: a failed attempt, a failed `ensure`.
    fn event(&self, _here: &Here<'_>, _event: &Value) {}
}

/// A run to begin on its own, asked for by a `spawn` step.
#[derive(Debug, Clone)]
pub struct Spawn {
    /// The id of the new run. The same step of the same run always asks for
    /// the same id: begun twice, it is still one run.
    pub id: String,
    pub workflow: String,
    pub inputs: Value,
    /// What the program is given as a run starts (`use context`): the values
    /// of the run that asks for this one.
    pub context: Value,
    pub role: String,
    /// What began it: the run and the step that asked, and the signal if
    /// there was one. It goes on the new run's first line.
    pub origin: Value,
}

/// What begins a spawned run: a process, a thread, a queue. The engine does
/// not choose; whoever embeds it does.
pub type Spawner<'a> = Arc<dyn Fn(&Spawn) -> Result<(), String> + Send + Sync + 'a>;

/// Told when a signal is put in the inbox by an `emit` step: the runs that
/// wait for it can be played now instead of at the next look.
pub type SignalWatcher<'a> = Arc<dyn Fn(&crate::inbox::Signal) + Send + Sync + 'a>;

/// Tells of a signal when it goes: at the end of the step that said it.
struct Tells<'a>(SignalWatcher<'a>, crate::inbox::Signal);

impl Drop for Tells<'_> {
    fn drop(&mut self) {
        (self.0)(&self.1);
    }
}

/// What a signal is handed to when it may be listened to beyond this program:
/// the other members of its workspace. It begins what listens there and wakes
/// what waits, and answers what it did (member, workflow, run), for the
/// journal. The same signal handed twice (a step played again after a crash)
/// does the same, and begins nobody a second time.
pub type Beyond<'a> =
    Arc<dyn Fn(&crate::inbox::Signal) -> Result<Vec<Value>, String> + Send + Sync + 'a>;

/// One run at a time takes a signal from the inbox: two waits of one run, side
/// by side, do not take the same one.
static CLAIM: Mutex<()> = Mutex::new(());

/// From how many words a text is long: one the task writes out whole is
/// then sent to the model once, in the task, and not again among what it
/// can read.
/// A hold before a retry longer than this parks the run (five minutes).
const HOLD_PARKS_PAST_MS: u64 = 300_000;

const LONG_TEXT: usize = 200;
/// The same for a model reached over an API, where every word sent is paid
/// for: a text of more than a sentence or two is not written out twice.
const SAID_ONCE: usize = 20;

/// What happens to a task that fails where no `on fail` says, on it, on its
/// agent or on a workflow above.
/// Each place of a result that holds one of a few texts (`type Team =
/// "billing" | "technical"`), with the texts: the result itself, a field of
/// it, the items of a list in it.
fn choice_places(
    file: &File,
    t: &crate::ast::Type,
    at: &str,
    depth: u8,
    out: &mut Vec<(String, Vec<String>)>,
) {
    use crate::ast::Type;
    if depth > 3 {
        return;
    }
    match file.under(t) {
        Type::Named(n) => {
            if let Some(d) = file.type_decl(n) {
                if !d.choices.is_empty() {
                    out.push((at.to_string(), d.choices.clone()));
                } else {
                    for (f, ft) in &d.fields {
                        choice_places(file, ft, &format!("{at}.{f}"), depth + 1, out);
                    }
                }
            }
        }
        Type::List(inner) => choice_places(file, inner, &format!("{at}[]"), depth + 1, out),
        Type::Optional(inner) => choice_places(file, inner, at, depth, out),
        _ => {}
    }
}

/// The names a round's `yield`s read, in its own steps and the blocks they
/// hold (a loop inside yields for itself).
pub fn yields_read(steps: &[Step], out: &mut Vec<String>) {
    for s in steps {
        match s {
            Step::Yield(e, _) => expr::reads(e, &mut vec![], out),
            Step::For(_) | Step::Repeat(_) | Step::Listen(_) | Step::Stages(_) => {}
            other => {
                for b in other.blocks() {
                    yields_read(b, out);
                }
            }
        }
    }
}

/// What an agent whose workflow the compiler refused is told to do.
const MEND: &str = ". Mend the source and send it again.";

/// What the tasks of a round are told of their loop.
#[derive(Clone, Debug)]
struct Told {
    head: String,
    /// What the rounds before this one gave, and how many of them are not
    /// said. Put into words when a task asks: a loop of a hundred thousand
    /// rounds does not write them all out each time round.
    tried: Arc<Vec<String>>,
    dropped: usize,
    /// How it begins for one that is asked to make the condition hold.
    must: String,
    /// Those that are only told what the loop waits for: see `aim`.
    plainly: Vec<String>,
}

/// The last line of it, once a round has not met the condition.
const ANOTHER: &str = "\nHand in something different from all of these, that does make it hold.";

impl Told {
    fn note(&self) -> String {
        let mut note = self.head.clone();
        if self.tried.is_empty() {
            return note;
        }
        note.push_str(" No round so far met it. They produced:");
        if self.dropped > 0 {
            let dropped = self.dropped;
            note.push_str(&format!(
                "\n- (the {dropped} rounds before these are not shown)"
            ));
        }
        for t in self.tried.iter() {
            note.push_str(&format!("\n- {}", expr::one_line(t)));
        }
        note.push_str(ANOTHER);
        note
    }

    fn to(&self, task: &str) -> String {
        let note = self.note();
        if !self.plainly.iter().any(|p| p == task) {
            return note;
        }
        let note = note.strip_prefix(&self.must).unwrap_or(&note);
        note.strip_suffix(ANOTHER).unwrap_or(note).to_string()
    }
}

static UNSAID: [Action; 2] = [Action::Retry(2), Action::Abort];

/// The places a goal keeps for what the engine words once the prompt is
/// whole: no text a program or a model writes holds these.
const CHECKS_HERE: &str = "\u{1}checks\u{1}";
const ROUNDS_HERE: &str = "\u{1}rounds\u{1}";

/// A wrong result a task's checks would let through: found by a test,
/// which makes it from the result the test hands in and plays it against
/// the checks, with no model.
#[derive(Debug, Clone)]
pub struct Hole {
    /// Where the task is: `main/welcome`.
    pub path: String,
    /// Which text of the result: `note`, `lead.reason`.
    pub text: String,
    /// Which kind of wrong result: one is reported a text, whatever the
    /// number of tests and inputs that show it.
    pub kind: &'static str,
    /// What was put there, in words: "its input `name` given back".
    pub what: String,
    /// What was put there, cut short.
    pub shown: String,
    /// Whether a check that costs a model turn or a tool call stands behind
    /// the ones played here: a `judge`, a `check`.
    pub judged: bool,
    /// The task's name, and the agent its judge is asked through.
    pub task: String,
    pub agent: Option<AgentDecl>,
    /// What each `judge` of the task is asked, with this run's values.
    pub judges: Vec<String>,
    /// Who is asked for each of them, and how many must say yes: the task's
    /// own agent where its `judge` names none.
    pub judge_by: Vec<(Vec<AgentDecl>, usize)>,
    /// Whether a `check` (a tool call) stands behind them too.
    pub checked: bool,
    /// The wrong result whole, and the right one the test handed in.
    pub made: Value,
    pub good: Value,
}

/// The most waits a test sleeps through, and the most rounds of a loop that
/// spends something it plays where the policy sets none (`unlimited`).
const MOST_NAPS: usize = 10_000;
const MOST_ROUNDS: usize = 10_000;

/// What ended a test that would go on for ever: about the test, and no
/// failure of the run it may expect. Kept outside the run, where no `try` of
/// the program takes it for one of its own.
pub(crate) type Enough = Arc<std::sync::OnceLock<String>>;

/// The pause before a step is tried again that goes by itself in a test: so
/// long at most, and so many times.
pub(crate) const SHORT_HOLD_MS: u64 = 100_000;
const SHORT_HOLDS: u32 = 20;

/// The most times a test tries one step again: a step that fails each time
/// has shown by then what it does.
const MOST_TRIES: u32 = 1_000;

/// The most turns a test plays of one agent in one try of a task: the script
/// of a test says what the model does, and one that never answers has shown
/// by then what comes of it.
const MOST_TURNS: u32 = 1_000;

/// `'a` is how long the program lives, `'h` how long this host is lent for:
/// a loop played side by side lends each item's runtime a host of its own.
pub struct Runtime<'a, 'h> {
    file: &'a File,
    host: &'h mut (dyn Host + 'h),
    pub journal: Shared,
    observers: Arc<Mutex<Vec<Observer<'a>>>>,
    /// System prompts of every enclosing workflow, outermost first. One
    /// that holds a value that cannot be worked out is kept as the reason:
    /// a task under it fails with it rather than be asked without it.
    system: Vec<Result<String, String>>,
    /// The first agent of every enclosing workflow that names one: who
    /// performs a task that names none.
    agents: Vec<Arc<Bound>>,
    /// Every agent the enclosing workflows name, innermost last: a task or
    /// an `escalate to` reaches them by name.
    bound: Vec<Arc<Bound>>,
    /// The same agents, each as the value it is where one is read.
    bound_values: Vec<(String, Value)>,
    /// The agents the `on fail` of the enclosing workflows escalate to with
    /// values of their own (`escalate to senior(company)`), each given them
    /// as its workflow began. Found by where the words are in the program.
    raised: Vec<(usize, Arc<Bound>)>,
    globals: HashMap<String, Value>,
    scopes: Scopes,
    /// What each workflow under way that called another reads, the outermost
    /// first, with how many hooks held as it did: a hook reads the names of
    /// the workflow that says it, however deep it is played.
    callers: Vec<(usize, Arc<Scopes>)>,
    /// The conversation the workflow being played shares: the session that
    /// keeps it, and its key (`crate::talk`).
    talk: Option<(String, String)>,
    /// Those of the workflows that called it, the nearest last.
    talks: Vec<Option<(String, String)>>,
    /// Inside a `for` or a `repeat`: which of `scopes` holds the item (the
    /// round) being played. What stands before it is the same for every
    /// item; what stands from it on is this item's own.
    item_at: Option<usize>,
    /// Hooks of every enclosing workflow, outermost first.
    hooks: Vec<&'a Hook>,
    /// The `on fail` of each level the task being played can fail under,
    /// nearest first: for a failure that has a kind.
    levels: Vec<Level<'a>>,
    /// The blocks around whose branches a `stop` may name, the innermost last.
    stops: Vec<Arc<stops::Stops>>,
    /// The workflows whose end is that of the branch played here, by their
    /// addresses: which of its block it is.
    closes: Option<(Vec<String>, Arc<stops::Stops>, usize)>,
    /// An `undo` stands after the step that plays the next workflow.
    undone_next: bool,
    autonomy: Vec<Autonomy>,
    decide: Vec<Vec<String>>,
    /// The workflows being played, the innermost last: where a call is
    /// made, for the settings of the policy's rules.
    flows: Vec<String>,
    /// What `access` says of the workflows being played, the outermost first.
    accesses: Vec<&'a crate::ast::Access>,
    /// `person: clerk(handler)` of the workflows around: whom a question to
    /// that role is for, where it does not say.
    whom: Vec<(String, Value)>,
    /// The locks held around these steps, by their slots.
    held: Vec<String>,
    /// (limit, spent) for every enclosing workflow that set a budget.
    budgets: Vec<Arc<Mutex<Spend>>>,
    till: Arc<Mutex<()>>,
    /// Held from looking for a question already put to putting it, across
    /// items running side by side: else two items that meet the same lapsed
    /// credential at once each ask it.
    asking: Arc<Mutex<()>>,
    /// Model turns begun and not yet on record, across everything running
    /// side by side: with them the policy's count of turns is exact.
    flying: Arc<AtomicI64>,
    /// The default count of model turns holds: see `TURNS_DEFAULT`.
    default_turns: bool,
    /// What names this run in the keys of its tool calls.
    /// Where the team's figures live, and what they were when the run began.
    board: Option<Arc<dyn crate::board::Board + 'a>>,
    /// Where the locks of the workspace are held. None: on the board, where
    /// no other member plays (a test, a run in memory).
    pub meet: Option<crate::meet::Meet>,
    /// Told once the run's first line is written.
    pub(crate) begun: Option<Box<dyn Fn() + Send + Sync + 'a>>,
    board_at_start: serde_json::Map<String, Value>,
    /// The workflow this run began as, and the version of each of its notes
    /// that the run last read or wrote. Each branch has its own.
    kept_wf: String,
    /// The name its own notes are kept under: the workflow's, or, for one
    /// that is `one per` something, the one of what this run is of.
    holder: String,
    note_versions: Arc<Mutex<HashMap<String, u64>>>,
    /// In a test, the blocks of steps side by side that these are in, from
    /// the outermost, and which of the steps they are.
    sides: Vec<notes::Beside>,
    /// Held while a note is written and its line put on the journal.
    noting: Arc<Mutex<()>>,
    /// The notes that are this run's alone (`notes claim per run`).
    case: Arc<notes::Case>,
    /// The steps that hold a lock, or wait for one, now.
    active: hold::Active,
    /// How long a step waits for a lock here before the run is parked on its
    /// journal, for whoever plays parked runs to go on with.
    pub stay_ms: u64,
    /// Whether another run waits for the place this one is played in: then a
    /// step that waits for a lock does not keep it.
    pub wanted: Option<&'a (dyn Fn() -> bool + Sync)>,
    /// What this run has read or written of each memory and session, by
    /// name and subject: the version, and the value as kept.
    kept_seen: Arc<Mutex<HashMap<String, (u64, Value)>>>,
    /// The same, of the subjects a search gave (`recall cases where ...`):
    /// what a `remember` is held to, and no task reads back.
    kept_found: Arc<Mutex<HashMap<String, (u64, Value)>>>,
    /// What the task being played was given of its knowledge: the source,
    /// the passages, and whether they came from outside.
    know: Vec<Known>,
    pub(crate) run_id: String,
    /// The run whose name a step asks its tools under, where it is not this
    /// one's: it was tried there, and may have done its work (`fork --failed`).
    asked_as: Arc<HashMap<String, String>>,
    /// The run that goes on in the place of this one (`begin again`).
    next_run: Option<String>,
    /// What began this run, when it was not a person: see `Spawn::origin`.
    pub origin: Value,
    /// Why the host will not have this run played, when it will not.
    pub refused: Option<String>,
    /// What the servers of its `use: all` sets listed as it began, for its
    /// first line. Null when it has none.
    pub listed: Value,
    /// Nothing of this run was on record when it was launched.
    fresh: bool,
    /// Who started the run: a spawned run is started by the same role.
    role: String,
    /// The person who started it, when the run was started with a name
    /// (`--who`): what `approve ... not starter` tells people apart by.
    pub who: Option<String>,
    /// The tenant the run is for, and its profile (`tenant.name` in the
    /// program): both on the run's first line, read back from it on replay.
    pub tenant: String,
    pub profile: Value,
    /// What its tenant chose for the program's agents, for a run that begins
    /// (`choice::kept`): said on its first line, and read from there.
    pub chosen: Value,
    /// Which agent each `trial` gives a run that begins (`trial.rs`): said on
    /// its first line, and read from there.
    pub trials: crate::trial::Take,
    /// Whether `reuse:` looks for a kept result, and keeps one.
    pub(crate) kept_results: bool,
    /// The moment the gates weigh the call in hand at, from the journal.
    call_at: Option<u64>,
    /// Whether the program has any policy of an agent's own: then each
    /// call and turn says which agent made it.
    scoped: bool,
    /// The agent at work keeps its words out of the journal (`record:
    /// result`).
    unrecorded: bool,
    spawner: Option<Spawner<'a>>,
    reacher: Option<crate::others::Reacher<'a>>,
    /// The runs of other workflows a test speaks of, and those a run kept in
    /// memory only has begun.
    others: others::Runs,
    /// The run a signal it had not taken began as this one ended.
    followed_by: Option<String>,
    /// What the model of a task is writing, for the loop that goes through
    /// it `as it comes`.
    writing: Option<coming::Writing>,
    /// Where signals are kept for the runs that wait for them, what is told
    /// when this run leaves one there, and what a `watch` has seen.
    inbox: Option<Arc<dyn crate::inbox::Inbox + 'a>>,
    on_signal: Option<SignalWatcher<'a>>,
    /// Where a signal goes besides this program: its workspace's other members.
    beyond: Option<Beyond<'a>>,
    /// The `events` blocks, for the steps that wait until one has sent a
    /// signal; and the name of this program in its workspace.
    buses: sent::Buses,
    pub member: String,
    seen: Option<Arc<dyn crate::events::Seen + 'a>>,
    /// The names each enclosing `repeat` condition reads.
    round_reads: Vec<Vec<String>>,
    /// A judge's turn, kept until the event that records it can be written.
    judge_turns: Vec<Value>,
    /// Where the judges being asked stand (the step and the attempt), so that
    /// a verdict already written down is read back, not asked again.
    judge_at: (String, u32),
    /// What the task being judged was given, for a judge behind `http`.
    judge_inputs: Value,
    /// The vote of the last `ensure judge by`, for the event that records it.
    last_vote: Option<Value>,
    /// What a task with `best of`, a `sample` or media for its judges is in
    /// the middle of (see `Picking`).
    picking: Picking,
    /// What the `run` about to be played says of itself.
    facts: crate::ast::Facts,
    /// The task that says `reuse:` being played: its address, and the key
    /// its result is kept under.
    reuse: Option<(String, String)>,
    /// Whether the task being played can go up to another agent.
    climbs: bool,
    /// What the tasks inside a `repeat` are told about it, innermost last.
    rounds: Vec<Told>,
    /// For each enclosing `repeat`, the results that measure its round's
    /// work (read by the condition, and not what the round yields), and those
    /// made of what somebody said in the round. The task that makes one is
    /// told nothing of the loop: it says what is so.
    round_measures: Vec<Vec<String>>,
    /// The workflows begun beside the others of their turn, by the key of the
    /// call: that they are begun is on the journal (`together.rs`).
    begun_ahead: Vec<String>,
    /// Added to the clock: a test moves time forward with it.
    pub skew_ms: u64,
    /// Which run of its test it is, from 0.
    pub nth: Option<usize>,
    /// Set once the test this is played for has had enough.
    pub(crate) enough: Enough,
    /// In a test: the moment the clock stands at when the run begins, in
    /// place of the machine's (`clock "2026-03-02T10:00:00Z"`).
    pub frozen: Option<u64>,
    /// That moment is only when the test was played: the test does not say
    /// it, and what must be the same each time is not made from it.
    pub unsaid: bool,
    /// The `together` whose steps are played.
    whole: Option<whole::Whole>,
    /// In a test, time is said, not spent: a `wait` returns at once.
    pub no_sleep: bool,
    /// Whose turn it is among those that play side by side, in `leash test
    /// --orders`.
    pub(crate) orders: Option<Arc<crate::orders::Orders>>,
    /// How many waits of a test were slept through.
    naps: usize,
    /// The test says itself how time goes by (a `later` line): nothing is
    /// slept through, however short.
    pub timed: bool,
    /// How far the clocks of those side by side got: the furthest is where
    /// this run's stands once they are done.
    reached: u64,
    /// In a test: the wrong results each task's checks would let through,
    /// written here as the tasks are played.
    pub holes: Option<Arc<Mutex<Vec<Hole>>>>,
    yields: Vec<Vec<Value>>,
    in_hook: bool,
    /// What tells apart the events a hook writes: the event that set it off.
    trigger: u32,
    /// The last lines of a run that goes on: what follows them may not have
    /// been done.
    loose: Option<Arc<Mutex<loose::Loose>>>,
    /// The hooks on one of them are played.
    again: bool,
    /// Tool calls made by `check` in the `ensure` being evaluated.
    checks: Vec<(String, Value, Result<String, String>, bool)>,
    /// What the last tool asked by a `check` answered, or why it did not.
    check_said: Option<Result<Value, String>>,
    /// What a check's tool answered when it was asked before the model
    /// wrote (`drawn_from`), by tool and arguments: the check that follows
    /// uses that answer rather than call again.
    early: HashMap<String, Value>,
    /// What the tools answered in this task, this attempt and the ones before: `worked_out`.
    worked: Vec<String>,
    /// The task `worked` was gathered for.
    worked_at: String,
    /// The files its tools of this machine told it of: those it may hand in.
    tool_files: Vec<String>,
    /// Time the checks of the `ensure` being evaluated took, and model turns
    /// its judge was paid: both go on the event that records the verdict.
    check_ms: i64,
    judged: i64,
    /// Whether a person has been told or asked about this run going wrong.
    told: Arc<AtomicBool>,
    /// Where the last failure began, and how many there have been here.
    began: Option<Box<began::Began>>,
    began_n: u32,
    /// How many hooks stand outside the innermost `isolated` loop being
    /// played: those of the workflows that go on without the item. None
    /// outside such a loop.
    apart: Option<usize>,
    /// The tries under way around what is played, the outermost first.
    trying: Vec<tries::Try>,
    /// When the time of the steps around is over (`try within 10m { ... }`),
    /// and how long it was.
    until: Option<(u64, u64)>,
    /// Why the item being played was set aside, when an earlier play of the
    /// run did so: what it did is read back, and nothing new is done in it.
    aside_for: Option<String>,
    /// What the `on fail` of a workflow had to say of steps that failed.
    words: Vec<Word>,
    /// What the run did with the items it took from queues: said of each
    /// when the run fails.
    hands: Arc<Mutex<Hands>>,
    /// Whether the run was told to stop, asked at every step.
    halt: crate::host::Halt,
    /// Whether it is paused, asked at the same places.
    brake: Option<Arc<crate::pause::Brake>>,
    /// The journal beside which people leave words for its agents.
    ear: Option<Arc<String>>,
    /// The pause this play of the run met. Every branch stops at it, though it
    /// is lifted meanwhile: the run is then played again.
    paused: Arc<Mutex<Option<Value>>>,
    /// The run is being wound up after a stop: what `on cancel` and `on
    /// finalize` do is done, not stopped in its turn.
    winding: bool,
    /// The same, and nobody comes back for it: what it waits for (a time
    /// before another try, a service that takes long) is waited for here.
    at_once: bool,
    /// A lane of a race is being played (`runtime/race.rs`).
    racing: bool,
    /// This step is one of several played side by side: another may be at
    /// work for long after this one waits.
    beside: bool,
    /// The items that have come in of loops that somebody counts (`once 2`).
    counted: Arc<Mutex<branches::Counted>>,
    /// The branch that begins once so many items of the loop played here have
    /// come in, and how many.
    counter: Option<(&'a Branch, usize)>,
    /// The debugger told of each step, if one is attached, and the levels
    /// the run is inside, as it shows them (kept only for it).
    debug: Option<Arc<dyn Debugger + 'a>>,
    frames: Vec<Frame>,
}

/// What plays when the attempts are spent: the actions, their inputs and where they come from.
type Spent<'a> = Option<(
    &'a [Action],
    Option<HashMap<String, Value>>,
    Option<Charge<'a>>,
)>;

impl<'a, 'h> Runtime<'a, 'h> {
    pub fn new(
        file: &'a File,
        host: &'h mut (dyn Host + 'h),
        journal: Journal,
        observers: Vec<Observer<'a>>,
    ) -> Self {
        Runtime {
            file,
            host,
            journal: Shared::new(journal),
            observers: Arc::new(Mutex::new(observers)),
            system: vec![],
            agents: vec![],
            bound: vec![],
            bound_values: vec![],
            raised: vec![],
            // Imported texts are values every step can read.
            globals: file
                .texts
                .iter()
                .map(|t| (t.name.clone(), t.value.clone()))
                .collect(),
            scopes: vec![],
            callers: vec![],
            talk: None,
            talks: vec![],
            item_at: None,
            hooks: vec![],
            levels: vec![],
            stops: vec![],
            closes: None,
            undone_next: false,
            autonomy: vec![Autonomy::Auto],
            decide: vec![vec![]],
            flows: vec![],
            accesses: vec![],
            whom: vec![],
            held: vec![],
            budgets: vec![],
            round_reads: vec![],
            judge_turns: vec![],
            judge_at: (String::new(), 0),
            judge_inputs: Value::Null,
            last_vote: None,
            picking: Picking::default(),
            facts: None,
            reuse: None,
            climbs: false,
            till: Arc::new(Mutex::new(())),
            asking: Arc::new(Mutex::new(())),
            flying: Arc::new(AtomicI64::new(0)),
            default_turns: !file
                .policy
                .iter()
                .any(|p| matches!(p, Policy::LimitTurns(..)))
                && endless_spending(file),
            board: None,
            meet: None,
            begun: None,
            board_at_start: Default::default(),
            kept_wf: String::new(),
            holder: String::new(),
            note_versions: Default::default(),
            sides: vec![],
            noting: Default::default(),
            case: Default::default(),
            active: Default::default(),
            stay_ms: 3_600_000,
            wanted: None,
            kept_seen: Default::default(),
            kept_found: Default::default(),
            know: vec![],
            run_id: String::new(),
            asked_as: Arc::default(),
            origin: Value::Null,
            next_run: None,
            refused: None,
            listed: Value::Null,
            fresh: false,
            role: String::new(),
            who: None,
            tenant: String::new(),
            profile: Value::Null,
            chosen: Value::Null,
            trials: Default::default(),
            kept_results: true,
            call_at: None,
            scoped: crate::policy_scope::scoped(file),
            unrecorded: false,
            spawner: None,
            reacher: None,
            others: Arc::default(),
            followed_by: None,
            writing: None,
            inbox: None,
            on_signal: None,
            beyond: None,
            buses: Default::default(),
            member: String::new(),
            seen: None,
            rounds: vec![],
            round_measures: vec![],
            begun_ahead: vec![],
            skew_ms: 0,
            nth: None,
            enough: Default::default(),
            frozen: None,
            unsaid: false,
            whole: None,
            no_sleep: false,
            orders: None,
            naps: 0,
            timed: false,
            reached: 0,
            holes: None,
            yields: vec![],
            in_hook: false,
            trigger: 0,
            loose: None,
            again: false,
            checks: vec![],
            check_said: None,
            early: HashMap::new(),
            worked: vec![],
            worked_at: String::new(),
            tool_files: vec![],
            check_ms: 0,
            judged: 0,
            told: Arc::new(AtomicBool::new(false)),
            apart: None,
            trying: vec![],
            until: None,
            aside_for: None,
            words: vec![],
            hands: Arc::default(),
            halt: Default::default(),
            brake: None,
            ear: None,
            paused: Default::default(),
            winding: false,
            at_once: false,
            racing: false,
            beside: false,
            counted: Default::default(),
            counter: None,
            debug: None,
            frames: vec![],
            began: None,
            began_n: 0,
        }
    }

    /// A second runtime for work done at the same time as this one's: it
    /// stands where this one stands and sees what it sees, with a host of
    /// its own. The journal, the budgets and the people told are shared.
    /// Where this run reads and posts the team's figures.
    pub fn board(&mut self, b: Arc<dyn crate::board::Board + 'a>) {
        self.board = Some(b);
    }

    /// The team's figures as they stand now, on the board: what another
    /// run posted a moment ago counts for this one. A run that only saw the
    /// figures of its first minute published while an incident was open,
    /// because the incident came after it began.
    ///
    /// What a run decides from them is on record (the branch taken, the
    /// check passed, the result handed in), so playing it again changes
    /// nothing already decided; what it has yet to decide, it decides on
    /// the figures of that moment.
    fn refresh_figures(&mut self) {
        let Some(team) = &self.file.team else {
            return;
        };
        // If the board cannot be read, the last figures seen stand.
        let now = match self.board.as_ref().map(|b| b.read()) {
            Some(Ok(m)) => m,
            _ => return,
        };
        for m in &team.metrics {
            let v = now.get(&m.name).cloned().unwrap_or_else(|| m.start.clone());
            self.globals.insert(m.name.clone(), v);
        }
    }

    /// The figures a step reads into a value the program goes on with
    /// (`let before = rate`, a `yield`, a `return`, what a `run` or a `call` is given): as they stood
    /// when it was first played. A run that waited is played again from its
    /// beginning, and has the value it had.
    fn figures_read(&mut self, s: &Step, addr: &str, path: &str, idx: &str) {
        let Some(team) = self.file.team.as_ref().filter(|t| !t.metrics.is_empty()) else {
            return;
        };
        let mut read = vec![];
        let mut look = |e: &Expr| expr::reads(e, &mut vec![], &mut read);
        let what = match s {
            Step::Let(name, e, ..) => {
                look(e);
                format!("let {name}")
            }
            Step::Yield(e, _) => {
                look(e);
                format!("yield {e:?}")
            }
            Step::Return(e, _) => {
                look(e);
                format!("return {e:?}")
            }
            Step::Run(r) => {
                r.args.iter().for_each(&mut look);
                format!("run {} {}", r.target, r.out_name)
            }
            Step::Call(c) => {
                c.args.iter().for_each(|(_, e)| look(e));
                format!("call {} {}", c.tool, c.out_name)
            }
            _ => return,
        };
        let its = team.metrics.iter().filter(|m| read.contains(&m.name));
        let its: Vec<&str> = its.map(|m| m.name.as_str()).collect();
        if its.is_empty() {
            return;
        }
        let (a, n) = (format!("{addr}{idx}"), key_of(&[&what]));
        let then = self.journal.with(|j| j.said_then(&a, "figures.read", n));
        if let Some(d) = then {
            for name in its {
                if let Some(v) = d["figures"].get(name) {
                    self.globals.insert(name.to_string(), v.clone());
                }
            }
            return;
        }
        let now: serde_json::Map<String, Value> = (its.iter())
            .filter_map(|m| Some((m.to_string(), self.globals.get(*m)?.clone())))
            .collect();
        self.emit(&a, path, "figures.read", n, json!({ "figures": now }));
    }

    /// What every agent of the team is told: the goal, when it is met, and
    /// where the figures stand.
    fn team_note(&self) -> Option<String> {
        let team = self.file.team.as_ref()?;
        let mut note = String::from("You are one of a team.");
        if let Some(g) = &team.goal {
            note.push_str(&format!(" Its goal: {g}"));
        }
        if !team.targets.is_empty() {
            let t: Vec<&str> = team
                .targets
                .iter()
                .map(|(_, src, _)| src.as_str())
                .collect();
            note.push_str(&format!("\nThe goal is met when: {}", t.join("; ")));
        }
        if !team.metrics.is_empty() {
            let figures: Vec<String> = team
                .metrics
                .iter()
                .map(|m| {
                    format!(
                        "{} = {}",
                        m.name,
                        self.globals.get(&m.name).unwrap_or(&m.start)
                    )
                })
                .collect();
            note.push_str(&format!("\nThe team's figures now: {}", figures.join(", ")));
        }
        Some(note)
    }

    /// A question nobody answered for as long as its `else <role> after`
    /// says is put to that role as well: on record (`ask.escalated`), once.
    /// Looked at by the step that put it, for its own.
    fn escalate_asks(&mut self, a: &str) {
        use crate::people::ByTime;
        let now = self.clock();
        let own = |j: &Journal| j.pending_at(std::iter::once(a), |_| true);
        // Each changes whose it is, and with it what time does next.
        while let Some((ask, at, what)) = self.journal.with(|j| {
            own(j).into_iter().find_map(|q| {
                let (at, what) = crate::people::by_time(&q).into_iter().next()?;
                (at <= now).then_some((q, at, what))
            })
        }) {
            let (d, context) = (&ask["data"], &ask["data"]["context"]);
            let of = |k: &str| ask[k].as_str().unwrap_or("").to_string();
            let id = d["id"].as_str().unwrap_or("");
            let had = &d["claimed"]["who"];
            match what {
                ByTime::Backup => {
                    let b = &context["backup"];
                    let said =
                        json!({"id": id, "to": b["to"], "after": b["after"], "from": d["roles"]});
                    let key = key_of(&[id, "backup"]);
                    self.emit_new(&of("addr"), &of("path"), "ask.escalated", key, said);
                }
                ByTime::Pass(i) => {
                    let m = &context["moves"][i];
                    let mut said = json!({"id": id, "to": m["to"], "only": m["only"], "after": m["after"],
                        "from": d["roles"], "held": had});
                    if m["fresh"] == true {
                        said["fresh"] = json!(true);
                    }
                    let key = key_of(&[id, "pass", &i.to_string()]);
                    self.emit_new(&of("addr"), &of("path"), "ask.moved", key, said);
                }
                ByTime::Release => {
                    let mut said = json!({"id": id, "n": d["n"], "by": "", "who": "", "at": at,
                        "after": context["release"], "from": had});
                    if context["release_fresh"] == true {
                        said["fresh"] = json!(true);
                    }
                    // Put to one person: to all of their role, as when they
                    // give it back themselves.
                    if crate::people::to_one(d) {
                        said["open"] = json!(true);
                    }
                    let key = key_of(&[id, "release", &d["claimed"]["at"].to_string()]);
                    self.emit_new(&of("addr"), &of("path"), "ask.released", key, said);
                }
            }
            if let (true, Some(board)) = (context["counted"].is_u64(), &self.board) {
                let open = self.journal.with(|j| own(j));
                let now_its = open.iter().find(|q| q["data"]["id"] == id);
                crate::staff::moved(&**board, now_its, now);
            }
        }
        self.stands_in(a);
    }

    /// A question that is in the hands of somebody away goes to whoever
    /// stands in for them, or back to all it is for.
    fn stands_in(&mut self, a: &str) {
        let Some(board) = self.board.clone().filter(|_| self.halted().is_none()) else {
            return;
        };
        let its = |j: &mut Journal| j.pending_at(std::iter::once(a), |_| true);
        let open = self.journal.with(its);
        if !open.iter().any(|q| crate::staff::whose(q).is_some()) {
            return;
        }
        let now = self.clock();
        let marks = crate::away::all(&*board, now);
        if marks.is_empty() {
            return;
        }
        let (file, frozen) = (self.file, self.frozen.is_some());
        self.journal.with(|j| {
            j.moment = frozen.then_some(now);
            let done = crate::away::hand_on(j, file, &marks, Some(a), false, now);
            crate::away::counted(j, &*board, &done, now);
        });
    }

    /// Whether an open question has been open for so long, by the run's
    /// clock.
    fn open_so_long(&self, id: &str, ms: u64) -> bool {
        let now = self.clock();
        self.journal.with(|j| {
            let open = j.pending_of(|_| true);
            let ask = open.iter().rev().find(|q| q["data"]["id"] == id);
            let at = ask.and_then(|q| crate::people::open_for(q, ms));
            at.is_some_and(|at| at <= now)
        })
    }

    /// A question of the policy left unanswered past its `timeout` is a no:
    /// a run does not wait on a person for ever.
    fn expire_approvals(&mut self, a: &str) {
        self.escalate_asks(a);
        for ap in self.journal.approvals(a) {
            // The same rule that named who is asked: the first that speaks
            // of this tool, with a time limit or without one.
            let limit = match ap.limit {
                // What the line that asked said, as the journal holds it.
                Some(said) => said.map(|ms| ms as i64),
                None => self
                    .file
                    .policy
                    .iter()
                    .find_map(|rule| match rule {
                        Policy::Approve(pattern, _, d, _) if tool_matches(pattern, &ap.tool) => {
                            Some(d.as_deref().and_then(expr::duration_ms))
                        }
                        _ => None,
                    })
                    .flatten(),
            };
            let limit = limit.filter(|_| ap.answer.is_none());
            if limit.is_some_and(|l| self.open_so_long(&ap.id, l.max(0) as u64)) {
                self.journal.time_out(&ap.id);
            }
        }
    }

    /// What this run was given as it started (`use context`): the program
    /// reads it everywhere, so a run this one begins is given the same.
    fn context_given(&self) -> Value {
        let first = self.journal.with(|j| j.events.first().cloned());
        match first {
            Some(e) if e["data"]["context"].is_object() => e["data"]["context"].clone(),
            _ => json!({}),
        }
    }

    /// The origin of a run this one begins to go on with its work: in the
    /// day of the shift that began this one, where a tenant's shift did.
    fn in_its_day(&self, mut origin: Value) -> Value {
        let zone = self.journal.with(|j| {
            j.events
                .first()
                .map(|e| e["data"]["origin"]["zone"].clone())
        });
        if let Some(z @ Value::String(_)) = zone {
            origin["zone"] = z;
        }
        origin
    }

    /// How many of each workflow that says its `depth` stand in the line of
    /// runs that began this one.
    fn line(&self) -> Value {
        self.journal.with(|j| {
            let first = j.events.first();
            first.map_or(Value::Null, |e| e["data"]["origin"]["line"].clone())
        })
    }

    /// How this run begins the runs its `spawn` steps ask for.
    pub fn spawner(&mut self, s: Spawner<'a>) {
        self.spawner = Some(s);
    }

    /// Where the signals this run waits for arrive, and where its own `emit`
    /// steps leave theirs.
    pub fn inbox(&mut self, i: Arc<dyn crate::inbox::Inbox + 'a>) {
        self.inbox = Some(i);
    }

    /// What is told when this run's `emit` steps leave a signal in the inbox.
    pub fn on_signal(&mut self, f: SignalWatcher<'a>) {
        self.on_signal = Some(f);
    }

    /// Where this run's signals go besides this program's own listeners.
    pub fn beyond(&mut self, f: Beyond<'a>) {
        self.beyond = Some(f);
    }

    /// A debugger, told of each step and event of the run.
    pub fn debugger(&mut self, d: Arc<dyn Debugger + 'a>) {
        self.debug = Some(d);
    }

    /// Where the run stands, for the debugger.
    fn here<'x>(&'x self, addr: &'x str, path: &'x str, idx: &'x str) -> Here<'x> {
        Here {
            file: self.file,
            frames: &self.frames,
            addr,
            path,
            idx,
            globals: &self.globals,
            scopes: &self.scopes,
            agents: &self.bound_values,
        }
    }

    /// What the `watch` workflows have seen, kept between their runs.
    pub fn seen(&mut self, s: Arc<dyn crate::events::Seen + 'a>) {
        self.seen = Some(s);
    }

    fn worker<'w>(&self, host: &'w mut (dyn Host + 'w)) -> Runtime<'a, 'w> {
        Runtime {
            file: self.file,
            host,
            journal: self.journal.clone(),
            observers: self.observers.clone(),
            system: self.system.clone(),
            agents: self.agents.clone(),
            bound: self.bound.clone(),
            bound_values: self.bound_values.clone(),
            raised: self.raised.clone(),
            globals: self.globals.clone(),
            scopes: self.scopes.clone(),
            callers: self.callers.clone(),
            talk: self.talk.clone(),
            talks: self.talks.clone(),
            item_at: self.item_at,
            hooks: self.hooks.clone(),
            levels: self.levels.clone(),
            stops: self.stops.clone(),
            closes: None,
            undone_next: false,
            autonomy: self.autonomy.clone(),
            decide: self.decide.clone(),
            flows: self.flows.clone(),
            accesses: self.accesses.clone(),
            whom: self.whom.clone(),
            held: self.held.clone(),
            budgets: self.budgets.clone(),
            till: self.till.clone(),
            asking: self.asking.clone(),
            flying: self.flying.clone(),
            default_turns: self.default_turns,
            board: self.board.clone(),
            meet: self.meet.clone(),
            begun: None,
            board_at_start: self.board_at_start.clone(),
            kept_wf: self.kept_wf.clone(),
            holder: self.holder.clone(),
            // Its own: what another branch writes meanwhile it has not read.
            note_versions: self.versions_alone(),
            sides: self.sides.clone(),
            noting: self.noting.clone(),
            case: self.case.clone(),
            active: self.active.clone(),
            stay_ms: self.stay_ms,
            wanted: self.wanted,
            kept_seen: self.kept_seen.clone(),
            kept_found: self.kept_found.clone(),
            know: vec![],
            run_id: self.run_id.clone(),
            asked_as: self.asked_as.clone(),
            origin: self.origin.clone(),
            next_run: None,
            refused: None,
            listed: self.listed.clone(),
            fresh: false,
            role: self.role.clone(),
            who: self.who.clone(),
            tenant: self.tenant.clone(),
            profile: self.profile.clone(),
            chosen: self.chosen.clone(),
            trials: self.trials.clone(),
            kept_results: self.kept_results,
            call_at: None,
            scoped: self.scoped,
            unrecorded: self.unrecorded,
            spawner: self.spawner.clone(),
            reacher: self.reacher.clone(),
            others: self.others.clone(),
            followed_by: None,
            writing: None,
            inbox: self.inbox.clone(),
            on_signal: self.on_signal.clone(),
            beyond: self.beyond.clone(),
            buses: self.buses.clone(),
            member: self.member.clone(),
            seen: self.seen.clone(),
            rounds: self.rounds.clone(),
            round_measures: self.round_measures.clone(),
            begun_ahead: vec![],
            round_reads: self.round_reads.clone(),
            judge_turns: vec![],
            judge_at: (String::new(), 0),
            judge_inputs: Value::Null,
            last_vote: None,
            picking: Picking::default(),
            facts: None,
            reuse: None,
            climbs: false,
            skew_ms: self.skew_ms,
            nth: self.nth,
            enough: self.enough.clone(),
            frozen: self.frozen,
            unsaid: self.unsaid,
            whole: None,
            no_sleep: self.no_sleep,
            orders: self.orders.clone(),
            naps: 0,
            timed: self.timed,
            reached: self.skew_ms,
            holes: self.holes.clone(),
            yields: vec![],
            in_hook: false,
            trigger: 0,
            loose: self.loose.clone(),
            again: false,
            checks: vec![],
            check_said: None,
            early: HashMap::new(),
            worked: vec![],
            worked_at: String::new(),
            tool_files: vec![],
            check_ms: 0,
            judged: 0,
            told: self.told.clone(),
            began: None,
            began_n: 0,
            apart: self.apart,
            trying: self.trying.clone(),
            until: self.until,
            aside_for: self.aside_for.clone(),
            words: vec![],
            hands: self.hands.clone(),
            halt: self.halt.clone(),
            brake: self.brake.clone(),
            ear: self.ear.clone(),
            paused: self.paused.clone(),
            winding: self.winding,
            at_once: self.at_once,
            racing: self.racing,
            beside: self.beside,
            counted: self.counted.clone(),
            counter: self.counter,
            debug: self.debug.clone(),
            frames: self.frames.clone(),
        }
    }

    pub fn into_journal(self) -> Journal {
        self.journal.into_inner()
    }

    /// Carries out a kept operation (`board::kept`). A board that cannot be
    /// had or written is no failure of the step: the run ends here for now, as
    /// where its journal cannot be written.
    pub(crate) fn kept(
        &self,
        board: &dyn crate::board::Board,
        key: &str,
        op: &crate::keep::Op,
        now: u64,
    ) -> Result<Value, String> {
        let out = crate::board::kept(board, key, op, now);
        if let Some(why) = (out.as_ref().err()).filter(|m| board.is_out_of_reach(m)) {
            self.journal.cut_off(why);
        }
        out
    }

    pub fn launch(
        &mut self,
        wf: &'a Workflow,
        inputs: &Value,
        context: &Value,
        role: &str,
    ) -> Outcome {
        self.say_paused(wf, true);
        let out = self.launch_run(wf, inputs, context, role);
        if matches!(out, Outcome::Waiting) {
            self.say_paused(wf, false);
        }
        self.uncount_withdrawn(!matches!(out, Outcome::Waiting));
        self.lets_go(&out);
        out
    }

    /// A run that is over lets go of the work it took and did not close: the
    /// next run finds it ready, one attempt older. A run played again from a
    /// journal that has ended holds nothing, and writes nothing.
    ///
    /// Done before the run's last line is written, and looked at once more
    /// after it: nobody plays a run that has ended, so what a process that
    /// died in between had left to let go of would be held for good. Asked
    /// twice, the second finds nothing.
    fn lets_go(&self, out: &Outcome) {
        let why = match out {
            Outcome::Done(_) => Some("the run ended without closing it"),
            Outcome::Failed(_) => Some("the run failed with it open"),
            Outcome::Cancelled(_) => Some("the run was cancelled with it open"),
            Outcome::Waiting => None,
        };
        if let (Some(why), Some(board), false) = (why, &self.board, self.run_id.is_empty()) {
            if let (Some(items), false) = (self.failed_on(out), self.file.queues.is_empty()) {
                let mut said = match out {
                    Outcome::Failed(m) => json!(expr::short(&json!(expr::one_line(m)), 300)),
                    _ => json!("it failed in a loop that went on without it"),
                };
                crate::redact::value(&mut said);
                let op = crate::keep::Op::Failed {
                    run: self.run_id.clone(),
                    items,
                    why: said.as_str().unwrap_or("").to_string(),
                    wait: retry_first_ms(),
                    tries: self.tries(),
                };
                let _ = self.kept(&**board, "", &op, self.clock());
            }
            if !self.file.queues.is_empty() || !self.file.locks.is_empty() {
                let op = crate::keep::Op::Release {
                    run: self.run_id.clone(),
                    why: why.to_string(),
                    idle: matches!(out, Outcome::Done(_)),
                    to: self.halted().and_then(|s| s.next).map(Box::new),
                };
                let _ = self.kept(&**board, "", &op, self.clock());
            }
            self.meet_over();
        }
    }

    /// The items a run that is over failed on. It failed: those it had begun
    /// (the ones behind them in its loop did nothing), or all it holds when
    /// it had begun none (`Some(None)`). It is done: those that failed in a
    /// loop that went on without them. `None` for a run that failed on none.
    #[allow(clippy::type_complexity)]
    fn failed_on(&self, out: &Outcome) -> Option<Option<Vec<(String, String)>>> {
        let h = self.hands.lock().unwrap_or_else(|e| e.into_inner());
        match out {
            Outcome::Failed(_) => Some(Some(h.begun.clone()).filter(|b| !b.is_empty())),
            Outcome::Done(_) if !h.failed.is_empty() => Some(Some(h.failed.clone())),
            _ => None,
        }
    }

    /// How many runs may fail on an item of each queue.
    fn tries(&self) -> Vec<(String, u64)> {
        self.file
            .queues
            .iter()
            .map(|q| {
                let n = q.tries.map_or(crate::keep::TRIES, |n| n.max(1) as u64);
                (q.name.clone(), n)
            })
            .collect()
    }

    /// Before the run says it is over: each item this failure sets aside is
    /// said on the record and to a person, once. No run takes it after this
    /// one, so no other would say it.
    fn say_set_aside(&mut self, wf: &'a Workflow, out: &Outcome) {
        let (Some(named), Some(board)) = (self.failed_on(out), self.board.clone()) else {
            return;
        };
        // The workflow is over, and what it says of this event still holds.
        let of_it = |h: &&&Hook| matches!(h, Hook::OnEvent(k, _) if k == "queue.aside");
        let had = self.hooks.len();
        self.hooks
            .extend(wf.body.hooks.iter().filter(|h| of_it(&h)));
        let why = match out {
            Outcome::Failed(m) => expr::short(&json!(expr::one_line(m)), 300),
            _ => "it failed in a loop that went on without it".to_string(),
        };
        self.tell_aside(&*board, wf, named.as_deref(), &why, ("1", &wf.name));
        self.hooks.truncate(had);
    }

    /// The same of steps that failed in a run that goes on without them.
    fn tell_set_aside(
        &mut self,
        wf: &'a Workflow,
        named: &[(String, String)],
        why: &str,
        at: (&str, &str),
    ) {
        if let Some(board) = self.board.clone() {
            self.tell_aside(&*board, wf, Some(named), why, at);
        }
    }

    fn tell_aside(
        &mut self,
        board: &dyn crate::board::Board,
        wf: &'a Workflow,
        named: Option<&[(String, String)]>,
        why: &str,
        (at, path): (&str, &str),
    ) {
        let now = self.clock();
        for (queue, most) in self.tries() {
            let Ok(items) = self.kept(
                board,
                "",
                &crate::keep::Op::Items {
                    queue: queue.clone(),
                },
                now,
            ) else {
                continue;
            };
            let gone: Vec<String> = crate::keep::failing(&items, &queue, &self.run_id, named)
                .iter()
                .filter(|i| i["failed"].as_u64().unwrap_or(0) + 1 >= most)
                .filter_map(|i| i["id"].as_str().map(String::from))
                .collect();
            for id in gone {
                self.emit(
                    at,
                    path,
                    "queue.aside",
                    key_of(&[&queue, &id]),
                    json!({"queue": queue, "id": id, "failed": most, "why": why}),
                );
                let mut roles = heard_roles(self.file, wf);
                if roles.is_empty() && !self.role.is_empty() {
                    roles.push(self.role.clone());
                }
                for role in roles {
                    self.note(
                        at,
                        path,
                        &role,
                        &format!("`{id}` of `{queue}` is set aside: {most} run(s) failed on it, the last: {why}. No run takes it until it is made ready again (`leash carried <program> {queue} ready {id}`)"),
                    );
                }
            }
        }
    }

    /// The items of a queue a loop goes through, by their place in it; empty
    /// for any other loop.
    fn in_hand(&self, over: &Expr, items: &[Value]) -> Vec<(String, String)> {
        let Expr::Var(name) = over else {
            return vec![];
        };
        let h = self.hands.lock().unwrap_or_else(|e| e.into_inner());
        let Some(q) = h.queues.get(name).and_then(|q| self.file.queue(q)) else {
            return vec![];
        };
        items
            .iter()
            .map(|i| {
                let id = crate::keep::identity(i, &q.by).unwrap_or_default();
                (q.name.clone(), id)
            })
            .collect()
    }

    /// What came with each item that was taken, by its id: beside the list.
    fn bind_with(&mut self, list: &str, taken: &Value) {
        let all = taken.as_array().into_iter().flatten();
        let with: serde_json::Map<String, Value> = all
            .filter(|t| t["with"].is_object())
            .map(|t| {
                (
                    t["id"].as_str().unwrap_or("").to_string(),
                    t["with"].clone(),
                )
            })
            .collect();
        if !with.is_empty() {
            self.bind(&crate::attributes::key(list), Value::Object(with));
        }
    }

    /// What `received(job)` is for each item of a loop over a queue: the name
    /// it is kept under, and its value.
    fn came_with(&self, f: &For, held: &[(String, String)]) -> Vec<(String, Value)> {
        let Expr::Var(over) = &f.iter else {
            return vec![];
        };
        let over = crate::attributes::key(over);
        let Some(all) = self.scopes.iter().rev().find_map(|s| s.get(&over)) else {
            return vec![];
        };
        let name = crate::attributes::key(&f.var);
        held.iter()
            .map(|(_, id)| (name.clone(), all[id.as_str()].clone()))
            .collect()
    }

    /// The trails of all that this step was given: the signals that began the
    /// run or that it waited for, and the items it holds, as far as they can be
    /// read here; and the ids they end on.
    fn trail_here(&self) -> Value {
        let all: Vec<_> = [&self.globals].into_iter().chain(&self.scopes).collect();
        self.trail_among(&all)
    }

    fn trail_among(&self, names: &[&HashMap<String, Value>]) -> Value {
        use crate::attributes::{joined, of_key, sources, AROUND};
        let mut all: Vec<&Value> = vec![];
        let began = self.globals.get("received").and_then(Value::as_array);
        all.extend(began.into_iter().flatten());
        for names in names {
            // (In an order that is the same each time.)
            let mut here: Vec<_> = names
                .iter()
                .filter(|(k, v)| of_key(k).is_some() && v["trail"].is_array())
                .collect();
            here.sort_by_key(|(k, _)| k.as_str());
            all.extend(here.into_iter().map(|(_, v)| v));
        }
        let (mut hops, mut last) = (vec![], vec![]);
        for v in all {
            let its = v["trail"].as_array().cloned().unwrap_or_default();
            last.extend(its.last().map(|h| h["id"].clone()));
            hops.extend(its);
        }
        // The nearest holds what stood around the farther ones too.
        if let Some(v) = names.iter().rev().find_map(|s| s.get(AROUND)) {
            hops.extend(v["hops"].as_array().cloned().unwrap_or_default());
            last.extend(v["last"].as_array().cloned().unwrap_or_default());
        }
        let mut each: Vec<Value> = vec![];
        for id in last {
            if !each.contains(&id) {
                each.push(id);
            }
        }
        json!({"hops": joined(hops, &sources(self.file)), "last": each})
    }

    /// The trail of what this step says, or puts on a queue: what led to it,
    /// and itself.
    fn trail_of(&self, name: &str, id: &str) -> Vec<Value> {
        let here = self.trail_here();
        let after = here["last"].as_array().cloned().unwrap_or_default();
        let run = Some(self.run_id.as_str());
        let own = crate::attributes::hop(name, id, &self.kept_wf, run, self.clock(), &after);
        let all = here["hops"].as_array().cloned().unwrap_or_default();
        crate::attributes::on_to(all, own, &crate::attributes::sources(self.file))
    }

    /// An item of a queue is begun, in the loop that goes through them.
    fn begin_item(&self, held: &[(String, String)], i: usize) {
        if let Some(it) = held.get(i) {
            let mut h = self.hands.lock().unwrap_or_else(|e| e.into_inner());
            if !h.begun.contains(it) {
                h.begun.push(it.clone());
            }
        }
    }

    /// The moment, in milliseconds, as the run sees it.
    fn clock(&self) -> u64 {
        self.frozen.unwrap_or_else(now_ms) + self.skew_ms
    }

    /// The zone this run reads its day in: none for UTC.
    fn zone_of_day(&self) -> Option<String> {
        self.journal
            .with(|j| j.events.first().and_then(crate::zone::recorded))
    }

    fn launch_run(
        &mut self,
        wf: &'a Workflow,
        inputs: &Value,
        context: &Value,
        role: &str,
    ) -> Outcome {
        self.role = role.to_string();
        // The policy's gates stand over every workflow of the run.
        if self.hooks.is_empty() {
            self.hooks.extend(self.file.policy_gates.iter());
        }
        // A run that has ended stays ended: looking at it again changes nothing.
        if let Some(who) = self.journal.with(|j| j.cancelled()) {
            return Outcome::Cancelled(who);
        }
        match self.journal.with(|j| j.ended()) {
            Some(Ok(v)) => return Outcome::Done(v),
            Some(Err(m)) => return Outcome::Failed(m),
            None => {}
        }
        // (`{"n": 1.0}` is a whole number too.)
        let inputs = &expr::whole_inputs(wf, inputs, self.file);
        // A run a queued call was handed to: it asks, and makes that call.
        // It is given nothing of the workflow's: it plays none of it.
        let queued = self
            .journal
            .with(|j| {
                j.events
                    .first()
                    .map(|e| e["data"]["origin"]["queued"].clone())
            })
            .unwrap_or_else(|| self.origin["queued"].clone());
        let queued = Some(queued).filter(|q| q.is_object());
        // One that is only written down as failed (`refused`) is held to
        // nothing more: its reason is the one it is given.
        let queued_or_refused = queued.is_some() || self.refused.is_some();
        if !queued_or_refused {
            let at = self.frozen.unwrap_or_else(now_ms);
            let may = match self.journal.with(|j| j.events.is_empty()) {
                true => may_begin(self.file, wf, inputs, context, role, at),
                false => preflight(self.file, wf, inputs, context, role),
            };
            if let Err(m) = may {
                return Outcome::Failed(m);
            }
        }
        for name in &self.file.context {
            let v = context[name].clone();
            let v = match self.file.context_type(name) {
                Some(ty) => expr::whole(v, ty, self.file),
                None => v,
            };
            self.globals.insert(name.clone(), v);
        }
        let mut scope = HashMap::new();
        for p in &wf.params {
            if queued_or_refused {
                break;
            }
            let mut v = match (inputs.get(&p.name), &p.default) {
                (Some(v), _) => v.clone(),
                (None, Some(d)) => match self.eval(d) {
                    Ok(v) => v,
                    Err(m) => return Outcome::Failed(format!("input `{}`: {m}", p.name)),
                },
                (None, None) => Value::Null,
            };
            if let Err(m) = expr::fit(&mut v, &p.ty, self.file) {
                return Outcome::Failed(format!("input `{}`: {m}", p.name));
            }
            scope.insert(p.name.clone(), v);
        }
        // The team's figures as they stand when the run begins. They go on
        // its first line: a run played again reads them from there.
        let mut figures = serde_json::Map::new();
        if self.board.is_none()
            && (self.file.team.is_some()
                || self.daily_limits()
                || self.file.keeps()
                || !self.file.locks.is_empty()
                || !self.file.autonomy_rules.is_empty()
                || !crate::reuse::tasks(self.file).is_empty())
        {
            self.board = Some(Arc::new(crate::board::MemoryBoard::default()));
        }
        if let Some(team) = &self.file.team {
            let begun = self.journal.with(|j| !j.events.is_empty());
            let now = if begun {
                Default::default()
            } else {
                match self.board.as_ref().unwrap().read() {
                    Ok(m) => m,
                    Err(m) => return Outcome::Failed(format!("the team's board: {m}")),
                }
            };
            for m in &team.metrics {
                figures.insert(
                    m.name.clone(),
                    now.get(&m.name).cloned().unwrap_or_else(|| m.start.clone()),
                );
            }
        }
        self.fresh = self.journal.with(|j| j.events.is_empty());
        self.case_taken_up();
        // What the workflow kept for this run, as it stands when the run
        // begins. It goes on the run's first line with the version of each
        // note: a run played again reads it from there, and a run that
        // writes is told if another wrote first.
        self.holder = match crate::others::holder(self.file, wf, inputs) {
            Ok(h) => h,
            Err(m) => return Outcome::Failed(m),
        };
        // One at a time lives for what it is of; the one before it has
        // written its last by then.
        let mut place = None;
        if self.fresh && queued.is_none() && wf.body.one_per.is_some() {
            // One kept in memory goes by the id it is about to be given.
            if self.run_id.is_empty() {
                self.run_id = self.a_name(wf, inputs);
            }
            let of = self.one_of_next(wf, inputs, &self.own_id());
            match self.engines(of) {
                Ok(others::Of::Lives(run)) => {
                    return Outcome::Failed(crate::others::taken(wf, &run));
                }
                Ok(others::Of::Free(p)) => place = p,
                Ok(_) => {}
                Err(m) => return Outcome::Failed(m),
            }
        }
        // One that does not begin after all leaves the place free.
        let unbegun = |rt: &Self, m: String| {
            if let Some(p) = &place {
                p.leave(&rt.own_id());
            }
            Outcome::Failed(m)
        };
        let mut notes = serde_json::Map::new();
        if self.fresh && !wf.body.notes.is_empty() {
            let holder = self.holder.clone();
            match self.read_notes(&holder, &wf.body.notes, "") {
                Ok(n) => notes = n,
                Err(m) => return unbegun(self, m),
            }
        }
        // The shared notes it reads or writes, the same way, each under its
        // name.
        let mut shared = serde_json::Map::new();
        if self.fresh {
            for name in &wf.body.shared {
                let Some(set) = self.file.shared(name) else {
                    continue;
                };
                match self.read_notes(&set.name, &set.notes, &format!("{}.", set.name)) {
                    Ok(n) => {
                        shared.insert(set.name.clone(), Value::Object(n));
                    }
                    Err(m) => return unbegun(self, m),
                }
            }
        }
        // Which agent each trial gives it.
        let run_id = match self.run_id.is_empty() {
            true => self.a_name(wf, inputs),
            false => self.run_id.clone(),
        };
        let mut trials = serde_json::Map::new();
        if self.fresh && queued.is_none() && !self.file.trials.is_empty() {
            let (file, take, kept) = (self.file, self.trials.clone(), self.chosen.clone());
            let around = std::mem::replace(&mut self.scopes, vec![scope.clone()]);
            trials = crate::trial::settled(file, &take, &run_id, &kept, |e| self.eval(e).ok());
            self.scopes = around;
        }
        self.emit(
            "1",
            &wf.name,
            "run.started",
            0,
            {
                let mut data = json!({"workflow": wf.name, "inputs": inputs, "context": context, "by": role, "decl": self.file.decl,
                    "id": run_id, "board": figures, "notes": notes, "origin": self.origin});
                // One that is of something has what came for it since it took
                // its place, which is before its journal was there.
                let asked = [self.journal.with(|j| j.asked), self.place_since(wf, inputs)];
                if let Some(at) = asked.into_iter().flatten().min() {
                    data["asked"] = json!(at);
                }
                // What it is the run of: `account("ana")`.
                if let Ok(Some(of)) = crate::others::subject(self.file, wf, inputs) {
                    data["of"] = of;
                }
                let marks = crate::marks::of(self.file, wf);
                if !marks.is_null() {
                    data["marks"] = marks;
                }
                let masks = crate::data_policy::masked_for_any(self.file);
                if !masks.is_empty() {
                    data["masks"] = json!(masks);
                }
                if !shared.is_empty() {
                    data["shared"] = Value::Object(shared);
                }
                if !trials.is_empty() {
                    data["trials"] = Value::Object(trials);
                }
                // The tools it is played with, where their server says which.
                if !self.listed.is_null() {
                    data["listed"] = self.listed.clone();
                }
                // Whose run it is, and what the program knows of them: said
                // here, once, and read back from here whenever it is played.
                data["tenant"] = json!(if self.tenant.is_empty() { crate::tenant::DEFAULT } else { &self.tenant });
                if self.file.tenant.is_some() {
                    data["profile"] = self.profile.clone();
                }
                // The models its tenant chose, where the program lets it: the
                // run keeps them, whatever is chosen while it waits.
                if self.chosen.as_object().is_some_and(|c| !c.is_empty()) {
                    data["agents"] = self.chosen.clone();
                }
                // The time zone of the run's day: said here, so the run reads
                // the same `today` whatever the program says when it is
                // played again. Unsaid is UTC.
                // A run a tenant's own shift began has that shift's day.
                let own = self.origin["zone"].as_str().map(str::to_string);
                if let Some(z) = own.or_else(|| crate::zone::of_run(self.file, &self.profile)) {
                    data["zone"] = json!(z);
                }
                let who = self.who.clone().or_else(|| {
                    let who = self.origin["again"].is_u64().then(|| &self.origin["who"])?;
                    who.as_str().map(String::from)
                });
                if let Some(who) = who {
                    data["who"] = json!(who);
                }
                // The packages it is played with, each at its commit (or
                // read from a folder): the plan holds them too, so a run
                // goes on with the code it began with.
                if !self.file.packages_used.is_empty() {
                    let all: serde_json::Map<String, Value> = self
                        .file
                        .packages_used
                        .iter()
                        .map(|p| {
                            let at = match &p.commit {
                                Some(c) => json!({"source": p.source, "at": p.at, "commit": c}),
                                None => json!({"source": p.source}),
                            };
                            (p.name.clone(), at)
                        })
                        .collect();
                    data["packages"] = Value::Object(all);
                }
                data
            },
        );
        if let Some(told) = self.begun.take() {
            self.journal.settle();
            told();
        }
        self.kept_wf = wf.name.clone();
        if let Some(kept) = self.journal.with(|j| {
            j.events
                .first()
                .and_then(|e| e["data"]["notes"].as_object().cloned())
        }) {
            let mut seen = self.note_versions.lock().unwrap();
            for (name, n) in kept {
                self.globals.insert(name.clone(), n["value"].clone());
                seen.insert(name, n["version"].as_u64().unwrap_or(0));
            }
        }
        // What began the run, read by a workflow that listens for signals:
        // each signal, by its id, the moment it came, who said it and how
        // pressing it is. From the run's first line: the same when played again.
        if !wf.body.listens.is_empty() {
            let origin = self
                .journal
                .with(|j| j.events.first().map(|e| e["data"]["origin"].clone()))
                .unwrap_or(Value::Null);
            let came = received_of(self.file, &origin);
            // With the input that is the signal, `received(order)`. A run
            // that nobody's signal began has none.
            for (i, p) in crate::attributes::given(wf).into_iter().enumerate() {
                let with = came.get(i).cloned().unwrap_or(Value::Null);
                self.globals.insert(crate::attributes::key(p), with);
            }
            self.globals.insert("received".into(), came);
        }
        // What led to the step of another run that spawned this one.
        if crate::attributes::hands_on(self.file) {
            let first = |j: &mut Journal| {
                j.events
                    .first()
                    .map(|e| e["data"]["origin"]["trail"].clone())
            };
            let around = self.journal.with(first).unwrap_or(Value::Null);
            if around.is_object() {
                self.globals
                    .insert(crate::attributes::AROUND.into(), around);
            }
        }
        // Each shared set reads as a record of its notes (`care.last_run`);
        // its versions are kept by the note's full name.
        if let Some(kept) = self.journal.with(|j| {
            j.events
                .first()
                .and_then(|e| e["data"]["shared"].as_object().cloned())
        }) {
            let mut seen = self.note_versions.lock().unwrap();
            for (set, notes) in kept {
                let mut record = serde_json::Map::new();
                for (name, n) in notes.as_object().into_iter().flatten() {
                    record.insert(name.clone(), n["value"].clone());
                    seen.insert(format!("{set}.{name}"), n["version"].as_u64().unwrap_or(0));
                }
                self.globals.insert(set, Value::Object(record));
            }
        }
        if let Some(kept) = self.journal.with(|j| {
            j.events
                .first()
                .and_then(|e| e["data"]["board"].as_object().cloned())
        }) {
            self.board_at_start = kept;
        }
        self.globals.extend(self.board_at_start.clone());
        // The tenant's profile, as the first line holds it.
        if self.file.tenant.is_some() {
            let kept = self
                .journal
                .with(|j| j.events.first().map(|e| e["data"]["profile"].clone()))
                .unwrap_or(Value::Null);
            self.globals.insert("tenant".into(), kept);
        }
        // The day and the moment the run began, read from its first line:
        // the same in whichever process, on whichever day, it is played on.
        // A test's `clock` says when the run began. The day is the one of
        // the zone the first line names (UTC if it names none); the moment
        // is in UTC.
        let began = match self.frozen {
            Some(at) => Some(at as i64),
            None => self
                .journal
                .with(|j| j.events.first().and_then(|e| e["ts"].as_i64())),
        };
        let zone = self
            .journal
            .with(|j| j.events.first().and_then(crate::zone::recorded));
        if let Some(ts) = began {
            use chrono::TimeZone;
            if let Some(t) = chrono::Utc.timestamp_millis_opt(ts).single() {
                if let Some(day) = crate::zone::day_at(ts, zone.as_deref()) {
                    self.globals.insert("today".into(), json!(day));
                }
                self.globals.insert(
                    "started".into(),
                    json!(t.format("%Y-%m-%dT%H:%M:%SZ").to_string()),
                );
            }
        }
        self.refresh_figures();
        // The id the run was given when it began, in whichever process. A
        // run recorded before runs had ids is named by its first line: when
        // it began and on which plan. Never by nothing, which every such run
        // would share.
        self.run_id = self
            .journal
            .with(|j| {
                j.events.first().map(|e| match e["data"]["id"].as_str() {
                    Some(id) => id.to_string(),
                    None => format!("{}-{}", e["ts"], e["plan"].as_str().unwrap_or("")),
                })
            })
            .unwrap_or_default();
        if !self.fresh {
            self.done_with();
            self.left_undone(wf);
        }
        self.asked_as = Arc::new(self.journal.with(|j| {
            j.of_kind("run.forked")
                .filter_map(|e| e["data"]["keys"].as_object())
                .flatten()
                .map(|(a, id)| (a.clone(), id.as_str().unwrap_or("").to_string()))
                .collect()
        }));
        self.scopes = vec![scope];
        // The host found the outside world changed (a locked tool that is
        // not what was locked). A run that has done nothing yet fails here,
        // on record, and its people are told like for any failure. One that
        // was under way is left as it stands, to be picked up once a person
        // has looked: but they are told now, not when someone reads a log.
        if let Some(why) = self.refused.clone() {
            if self.fresh {
                let roles = match heard_roles(self.file, wf) {
                    r if r.is_empty() => vec![self.role.clone()],
                    r => r,
                };
                for role in roles {
                    self.note(
                        "1",
                        &wf.name,
                        &role,
                        &format!("`{}` did not begin: {why}", wf.name),
                    );
                }
                self.emit("1", &wf.name, "run.failed", 0, json!({"reason": why}));
                return Outcome::Failed(why);
            }
            let roles = match heard_roles(self.file, wf) {
                r if r.is_empty() => vec![self.role.clone()],
                r => r,
            };
            // Told once for as long as the run stands still; told again if
            // it has moved since (an answer came in) and is refused again.
            let at = self.journal.with(|j| {
                j.events
                    .iter()
                    .filter(|e| {
                        // Its own notices and holds do not count as the run
                        // having moved; a release does.
                        (e["kind"] != "notify.sent" && e["kind"] != "run.held")
                            || e["data"]["released"] == true
                    })
                    .count()
            });
            let was = self.trigger;
            self.trigger ^= key_of(&[&at.to_string()]);
            for role in roles {
                self.note(
                    "1",
                    &wf.name,
                    &role,
                    &format!("`{}` was not picked up: {why}", wf.name),
                );
            }
            // On record too: whoever looks at the run sees that it is held
            // and why, not a run that seems to be going on.
            let held = self.trigger ^ key_of(&[&why]);
            self.emit("1", &wf.name, "run.held", held, json!({"reason": why}));
            self.trigger = was;
            return Outcome::Waiting;
        }
        // Held the last time it was looked at, and going on now: on record,
        // so that whoever looks sees a run that waits or works, not one that
        // is still held.
        let was_held = self.journal.with(|j| {
            j.events
                .iter()
                .rev()
                .find(|e| e["kind"] != "notify.sent")
                .is_some_and(|e| e["kind"] == "run.held" && e["data"]["released"] != true)
        });
        if was_held {
            let at = self.journal.with(|j| j.events.len());
            self.emit(
                "1",
                &wf.name,
                "run.held",
                self.trigger ^ key_of(&["released", &at.to_string()]),
                json!({"released": true}),
            );
        }
        if !self.fresh {
            self.tells_of_it();
        }
        // Where everything stands before the plan is walked: a run told to
        // stop is walked once more from here.
        let top = self.scopes.clone();
        let marks = (
            self.system.len(),
            self.agents.len(),
            self.bound.len(),
            self.bound_values.len(),
            self.raised.len(),
            self.hooks.len(),
            self.autonomy.len(),
            self.decide.len(),
            self.budgets.len(),
        );
        let mut walked = match &queued {
            Some(spec) => self.play_queued(wf, spec),
            None => self.workflow(wf, "1", &wf.name),
        };
        if queued.is_none() && matches!(walked, Err(Stop::Cancelled)) {
            // Told to stop while it worked. A branch that was waiting on a
            // person before the word came was not walked again since, and
            // a workflow under way in it has not been wound up. So the plan
            // is walked once more: what is on record is read back, nothing
            // new is done, and every workflow that was under way plays its
            // `on cancel`, each once.
            self.scopes = top;
            self.callers.clear();
            self.system.truncate(marks.0);
            self.agents.truncate(marks.1);
            self.bound.truncate(marks.2);
            self.bound_values.truncate(marks.3);
            self.raised.truncate(marks.4);
            self.hooks.truncate(marks.5);
            self.autonomy.truncate(marks.6);
            self.decide.truncate(marks.7);
            self.budgets.truncate(marks.8);
            self.round_reads.clear();
            self.rounds.clear();
            self.round_measures.clear();
            self.yields.clear();
            self.checks.clear();
            self.early.clear();
            self.judge_turns.clear();
            self.in_hook = false;
            self.trigger = 0;
            (self.winding, self.at_once) = (false, false);
            self.journal.with(|j| j.rewind());
            let wound = self.workflow(wf, "1", &wf.name);
            // An `undo` waits for a lock: the run is over once it had it.
            walked = Err(match wound {
                Err(Stop::Waiting) if self.undo_waits(|_| true) => Stop::Waiting,
                _ => Stop::Cancelled,
            });
        }
        let result = walked.and_then(|v| {
            // A queued call's run plays no plan.
            if queued.is_some() {
                return Ok((v, 0));
            }
            // "Done" is claimed only once the journal shows the whole plan played.
            let check = self
                .journal
                .with(|j| crate::audit::audit(self.file, wf, &j.events));
            if check.problems.is_empty() && check.remaining.is_empty() {
                Ok((v, check.planned))
            } else {
                let mut what = check.problems;
                what.extend(check.remaining.iter().map(|r| format!("not played: {r}")));
                Err(Stop::Failed(format!(
                    "the run did not play its whole plan: {}",
                    what.join("; ")
                )))
            }
        });
        if let Some(m) = self.journal.broken() {
            return Outcome::Failed(m);
        }
        let _turn = match (&result, &wf.body.one_per) {
            (Err(Stop::Waiting), _) | (_, None) => None,
            _ if queued.is_some() => None,
            _ => self.follow_on(wf),
        };
        if !matches!(result, Err(Stop::Waiting)) {
            let sets = self
                .journal
                .with(|j| crate::contained::used(self.file, &j.events));
            if !sets.is_empty() {
                self.host.run_over(&self.run_id, &sets);
            }
        }
        match result {
            Ok((v, steps)) => {
                let out = Outcome::Done(v);
                self.say_set_aside(wf, &out);
                self.lets_go(&out);
                let Outcome::Done(v) = out else {
                    unreachable!()
                };
                let unread = self.journal.with(|j| crate::unchecked::of(&j.events));
                let mut data = json!({"output": v, "steps": steps});
                if !unread.is_empty() {
                    data["unchecked"] = crate::unchecked::json(&unread);
                }
                if let Some(next) = &self.next_run {
                    data["goes_on"] = json!(next);
                }
                if let Some(next) = &self.followed_by {
                    data["followed_by"] = json!(next);
                }
                self.emit("1", &wf.name, "run.done", 0, data);
                Outcome::Done(v)
            }
            Err(Stop::Waiting) => Outcome::Waiting,
            Err(Stop::Cancelled) => {
                let who = self.halted().unwrap_or_default();
                let out = Outcome::Cancelled(who.clone());
                self.lets_go(&out);
                self.emit("1", &wf.name, "run.cancelled", 0, who.data());
                out
            }
            Err(Stop::Failed(m)) => {
                // No failure is silent: if no hook or question reached a
                // person on the way, the run tells one now.
                if !self.told.load(Ordering::SeqCst) {
                    let mut roles = heard_roles(self.file, wf);
                    // A workflow that names nobody (plain computing needs no
                    // failure policy) was still started as someone: a
                    // schedule's role, a spawn's, a caller's. With no one at
                    // a terminal to see it end, that is who hears.
                    if roles.is_empty() && !self.role.is_empty() {
                        roles.push(self.role.clone());
                    }
                    for role in roles {
                        self.note("1", &wf.name, &role, &format!("`{}` failed: {m}", wf.name));
                    }
                }
                let out = Outcome::Failed(m.clone());
                self.say_set_aside(wf, &out);
                let d = self.failed_with(&m);
                self.lets_go(&out);
                self.emit("1", &wf.name, "run.failed", 0, d);
                out
            }
        }
    }

    // ---- small helpers ----

    /// The items of a loop with a breaker that the journal says ended
    /// (`item.ended`), on any pass.
    fn items_ended(&self, at: &str, seq: usize) -> Vec<usize> {
        self.journal.with(|j| {
            let mut out: Vec<usize> = j
                .at(at)
                .filter(|e| e["kind"] == "item.ended")
                .filter(|e| e["data"]["seq"].as_u64() == Some(seq as u64))
                .filter_map(|e| e["data"]["item"].as_u64().map(|i| i as usize))
                .collect();
            out.sort_unstable();
            out.dedup();
            out
        })
    }

    /// An item of a loop with a breaker has ended.
    fn item_ended(&mut self, f: &For, i: usize, at: &str, path: &str) {
        let mut said = json!({"seq": f.seq, "item": i});
        if f.trip.iter().any(|t| t.at == TripAt::Share) {
            said["read"] = json!(true);
        }
        self.emit(at, path, "item.ended", i as u32, said);
    }

    /// Whether an item ended in a run of 2.8.0 or before, which read the
    /// share of the failures only where an item failed (`Breaker::passed`).
    fn ended_as_before(&self, f: &For, i: usize, at: &str) -> bool {
        let then = self.journal.recorded(at, "item.ended", i as u32);
        then.is_some_and(|e| e["data"]["seq"] == f.seq && e["data"]["read"] != true)
    }

    /// Who told the run to stop, if anyone has. Not asked while the run is
    /// wound up: what `on cancel` and `on finalize` do is done.
    fn halted(&self) -> Option<crate::host::Stopped> {
        if self.winding {
            return None;
        }
        self.halt.asked()
    }

    /// Before anything new is done: a run told to stop does no more. What is
    /// on record is read back as ever, so the walk still gets to every
    /// workflow that was under way, and each plays its `on cancel`.
    fn stop_here(&self) -> R<()> {
        // Kept already, the rest of it is played to its end.
        if self.whole.is_some() {
            return Ok(());
        }
        if let Some(why) = self.aside_for.as_ref().or(self.enough.get()) {
            return Err(Stop::Failed(why.clone()));
        }
        match self.halted() {
            Some(_) => Err(Stop::Cancelled),
            // Paused: it waits here, as it would for a person. So does one
            // whose journal cannot be gone on from: it says why as it stops,
            // it has not failed, and can be taken up again.
            None if self.held_back() || self.journal.broken().is_some() => Err(Stop::Waiting),
            None => Ok(()),
        }
    }

    /// The same before a task. A run told to stop asks its agent nothing
    /// more; but a workflow that the agent had called, and that is under way
    /// (it waits for a person, for a signal), is a workflow of the run like
    /// another: it is walked to, and wound up.
    fn stop_task(&mut self, t: &'a Task, a: &str, p: &str) -> R<()> {
        let Err(stop) = self.stop_here() else {
            return Ok(());
        };
        if !matches!(stop, Stop::Cancelled) {
            return Err(stop);
        }
        match self.no_sleep {
            true if self.halt.lost() => self.let_finish(a, p),
            _ => {}
        }
        self.cut_off(a, p);
        let called: Vec<(u32, Value)> = self.journal.with(|j| {
            let over: HashSet<&str> = j
                .at(a)
                .filter(|e| e["kind"] == "workflow.returned")
                .filter_map(|e| e["data"]["child"].as_str())
                .collect();
            let calls = j.at(a).filter(|e| e["kind"] == "workflow.called");
            calls
                .filter(|e| !over.contains(e["data"]["child"].as_str().unwrap_or("")))
                .map(|e| (crate::journal::try_of(e), e["data"].clone()))
                .collect()
        });
        for (attempt, d) in called {
            let of = |k: &str| d[k].as_str().unwrap_or("").to_string();
            let (full, agent, key) = (of("tool"), of("agent"), of("key"));
            if self
                .journal
                .recorded(&of("child"), "workflow.cancelled", 0)
                .is_some()
            {
                continue;
            }
            if let Some(wf) = self.file.offered_workflow(&full) {
                let told = (attempt, usize::MAX);
                let _ =
                    self.workflow_tool(wf, &full, &d["args"], (a, p, &t.name, &agent), &key, told);
            }
        }
        Err(stop)
    }

    /// The calls this step had sent when the process died, and whose answer
    /// never came, now that the step is over (another way won its race, the
    /// run was cancelled): what was done outside is to be known. A tool that
    /// does its thing once is asked again under the call's own key, and says
    /// what it did; of any other it is put on record that nobody knows.
    pub(super) fn cut_off(&mut self, a: &str, p: &str) {
        let (sent, agent) = self.journal.with(|j| {
            let mut sent: Vec<(u32, Value)> = vec![];
            for e in j.at(a).filter(|e| e["data"]["by"].is_null()) {
                match e["kind"].as_str() {
                    Some("tool.called") => {
                        let data = crate::journal::as_it_was(e)["data"].clone();
                        sent.push((crate::journal::try_of(e), data));
                    }
                    Some("tool.returned") => {
                        let of = sent
                            .iter()
                            .position(|(_, d)| d["tool"] == e["data"]["tool"]);
                        of.map(|i| sent.remove(i));
                    }
                    _ => {}
                }
            }
            let task = j.at(a).rev().find(|e| e["kind"] == "task.started");
            let agent = task.and_then(|e| e["data"]["agent"].as_str().map(String::from));
            (sent, agent)
        });
        for (n, call) in sent {
            let (full, args) = (call["tool"].as_str().unwrap_or(""), &call["args"]);
            let ours = full.starts_with("leash.") || crate::made::is(full);
            if ours
                || self.file.offered_workflow(full).is_some()
                || !crate::unrecorded::let_finish(self.file, full)
            {
                continue;
            }
            let agent = call["agent"].as_str().or(agent.as_deref());
            let key = call["key"].as_str().unwrap_or("");
            let fence = crate::data_policy::Fence::new(self.file, None, self.host.live());
            let pin = match self.file.is_once(full) && !key.is_empty() {
                true => fence.call(self.file, agent, full, args).ok(),
                false => None,
            };
            let d = match pin {
                None => {
                    let why = crate::crash::NOT_KNOWN;
                    // An `undo` that stands after it is not played, for the
                    // step never came to its end: somebody is to look.
                    let name = self.flows.last().cloned().unwrap_or_default();
                    let words = format!(
                        "`{name}` was stopped while `{full}` was out ({p}), and the process ended before it answered: nobody knows whether it was done, and no `undo` after it is played"
                    );
                    for role in self.who_hears() {
                        self.note(a, p, &role, &words);
                    }
                    json!({"tool": full, "ok": false, "key": key, "result": why, "doubt": true})
                }
                Some(_pin) => {
                    if let Some(whose) = call["account"].as_str() {
                        self.acts_for(full.split('.').next().unwrap_or(""), whose);
                    }
                    let said = self.tool_from(a, agent, full, args, key);
                    if let Some(Some(by)) = self.file.once_of(full) {
                        if let Some(value) = self.once_value(full, args, by) {
                            let text = said.as_ref().map(expr::text);
                            let of = match &text {
                                Ok(t) => Ok((t.as_str(), true)),
                                Err(m) => Err(m.as_str()),
                            };
                            self.once_settle(full, &value, of);
                        }
                    }
                    let (ok, shown) = match said {
                        Ok(v) => (true, expr::short(&v, 400)),
                        Err(m) => (false, m),
                    };
                    json!({"tool": full, "ok": ok, "key": key, "result": shown})
                }
            };
            self.journal.with(|j| j.write_past(a, n));
            self.emit(a, p, "tool.returned", n, d);
        }
    }

    /// In a test, the calls that an agent has out when its way lost the race:
    /// one that does something is answered in its own time, and the agent is
    /// asked nothing more; one that only reads is given up.
    fn let_finish(&mut self, a: &str, p: &str) {
        let its = format!("{a}#answer.");
        let (outs, tries, agent) = self.journal.with(|j| {
            let mut outs = j.of_kind("wait.started").map(|e| e.to_owned());
            let outs: Vec<Value> = outs
                .by_ref()
                .filter(|e| e["addr"].as_str().is_some_and(|x| x.starts_with(&its)))
                .filter(|e| e["data"]["call"].is_object())
                .collect();
            let tries = j.at(a).rev().find(|e| e["kind"] == "task.started");
            let of = |k: &str| tries.map(|e| e["data"][k].clone()).unwrap_or_default();
            (
                outs,
                of("attempt").as_u64().unwrap_or(1) as u32,
                of("agent"),
            )
        });
        for e in outs {
            let at = e["addr"].as_str().unwrap_or("");
            let (call, mut until) = (&e["data"]["call"], e["data"]["until"].as_u64());
            let (full, args) = (call["tool"].as_str().unwrap_or(""), &call["args"]);
            // One whose time is over with that of the steps around is given up.
            let late = e["data"]["late"] == true && self.until.is_some();
            if late {
                until = until.map(|u| u.saturating_sub(nap::PAST_MS));
            }
            let acts = call["acts"] == true;
            if self.journal.recorded(at, "wait.done", 0).is_some()
                || acts && until > Some(self.clock())
            {
                continue;
            }
            self.emit(at, p, "wait.done", 0, json!({"why": "answer"}));
            let said = match acts && !late {
                true => {
                    let key = call["key"].as_str().unwrap_or("");
                    self.tool_from(a, agent.as_str(), full, args, key)
                }
                false => {
                    self.host.tool_was_late(full, args);
                    Err(crate::quiet::LOST.to_string())
                }
            };
            let (ok, said) = match said {
                Ok(v) => (true, expr::short(&v, 400)),
                Err(m) => (false, m),
            };
            let d = json!({"tool": full, "ok": ok, "key": call["key"], "result": said});
            self.emit(a, p, "tool.returned", tries, d);
        }
    }

    /// Whether a round of a `repeat` left anything on the journal.
    fn round_begun(&self, r: &Repeat, addr: &str, idx: &str, round: usize) -> bool {
        let at = format!("{addr}{idx}");
        let key = key_of(&[&r.seq.to_string(), &round.to_string()]);
        let judged = self.journal.recorded(&at, "repeat.round", key).is_some();
        judged || {
            let steps = crate::race::Places::of([r.steps.as_slice()], addr, idx);
            let its = |e: &Value| steps.lane(e["addr"].as_str().unwrap_or("")) == Some(round);
            self.journal.with(|j| j.events.iter().any(its))
        }
    }

    /// What the engine's own files answered a step: another run begun, a
    /// place taken, the signals that came. What this machine could not read
    /// or write is no fault of the step's: the run stops here as it would
    /// for a line it cannot write, and goes on from here once it can.
    fn engines<T>(&self, answer: Result<T, String>) -> Result<T, String> {
        if let Err(m) = &answer {
            if crate::held_up::of_a_file(m) {
                self.journal.cut_off(m);
            }
        }
        answer
    }

    /// Whether the run is paused. Not asked while it is wound up, as `halted`.
    fn held_back(&self) -> bool {
        if self.winding {
            return false;
        }
        // The server it is played by stops: the next one goes on from here.
        if crate::serve_ops::no_new_step() {
            return true;
        }
        let mut met = self.paused.lock().unwrap_or_else(|e| e.into_inner());
        if met.is_none() {
            match self.brake.as_ref().map_or(Ok(None), |b| b.on()) {
                Ok(on) => *met = on,
                // Whether it is paused cannot be read: no step on a guess.
                Err(m) => {
                    drop(met);
                    self.journal.cut_off(&m);
                    return true;
                }
            }
        }
        met.is_some()
    }

    /// The run waits while its folder, its workflow or itself is paused.
    pub fn brake_on(&mut self, brake: crate::pause::Brake) {
        self.brake = Some(Arc::new(brake));
    }

    /// The run's agents are told what is said to them beside this journal.
    pub fn hears(&mut self, journal: &str) {
        self.ear = Some(Arc::new(journal.to_string()));
    }

    /// What people said to the task at `a` and this attempt has not read: on
    /// record as read by the turn `key`, which is about to be asked. Whether
    /// there was any. An attempt that begins anew is told all of it again.
    fn hear(
        &mut self,
        (a, p, attempt): (&str, &str, u32),
        (turn, key): (u32, &str),
        (handed, stands): (bool, &[u64]),
    ) -> bool {
        let Some(ear) = self.ear.clone() else {
            return false;
        };
        let mine = key.rsplit_once(':').map_or(key, |(attempt, _)| attempt);
        let mine = format!("{mine}:");
        let read: Vec<u64> = self.journal.with(|j| {
            let its = |e: &&Value| {
                let key = e["data"]["key"].as_str();
                e["kind"] == "task.told" && key.is_some_and(|k| k.starts_with(&mine))
            };
            let told = j.at(a).filter(its);
            told.filter_map(|e| e["data"]["n"].as_u64()).collect()
        });
        let new: Vec<crate::tell::Word> = crate::tell::said(&ear)
            .into_iter()
            .filter(|w| w.to.iter().any(|t| t == a))
            .filter(|w| !read.contains(&w.n) && !stands.contains(&w.n))
            .collect();
        for w in &new {
            let n = self.journal.with(|j| j.events.len()) as u32;
            let mut data = json!({"n": w.n, "by": w.by, "who": w.who, "text": w.text, "attempt": attempt, "turn": turn, "key": key});
            // It was handing in its result, which was not taken for it.
            if handed {
                data["handed"] = json!(true);
            }
            self.emit(a, p, "task.told", n, data);
        }
        !new.is_empty()
    }

    /// The words the turn `key` was told, as the journal has them.
    fn told_at(&self, a: &str, key: &str) -> Vec<(u64, String)> {
        self.journal.with(|j| {
            j.at(a)
                .filter(|e| e["kind"] == "task.told" && e["data"]["key"] == key)
                .map(|e| {
                    let d = &e["data"];
                    let text = d["text"].as_str().unwrap_or("");
                    let by = d["by"].as_str().unwrap_or("");
                    let said = crate::tell::to_agent(by, d["who"].as_str(), text);
                    (d["n"].as_u64().unwrap_or(0), said)
                })
                .collect()
        })
    }

    /// Paused in the middle of an attempt, between two turns or two calls:
    /// what it did is on the journal, and it goes on from there.
    fn attempt_held(&mut self, a: &str, p: &str, attempt: u32) -> bool {
        if !self.held_back() {
            return false;
        }
        let n = self.journal.with(|j| j.events.len()) as u32;
        self.emit(a, p, "task.paused", n, json!({"attempt": attempt}));
        true
    }

    /// On record: that a run stopped at a pause, or that it goes on after one.
    fn say_paused(&mut self, wf: &Workflow, began: bool) {
        let last = self.journal.with(|j| {
            let mut its = j.events.iter().rev();
            its.find(|e| e["kind"] == "run.paused" || e["kind"] == "run.resumed")
                .filter(|e| e["kind"] == "run.paused")
                .map(|e| e["data"].clone())
        });
        let n = self.journal.with(|j| j.events.len()) as u32;
        let met = self
            .paused
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        match (began, last) {
            // Played, and stopped at a pause it had not said yet.
            (false, None) => {
                if let Some(data) = met {
                    self.emit("1", &wf.name, "run.paused", n, data);
                }
            }
            (true, Some(was))
                if self
                    .brake
                    .as_ref()
                    .is_none_or(|b| matches!(b.on(), Ok(None))) =>
            {
                let by = self.brake.as_ref().map_or(Value::Null, |b| b.let_go(&was));
                self.emit("1", &wf.name, "run.resumed", n, json!({"by": by}));
            }
            _ => {}
        }
    }

    /// The run stops when `halt` says so.
    pub fn halt_on(&mut self, halt: crate::host::Halt) {
        self.halt = halt;
    }

    fn eval(&mut self, e: &Expr) -> Result<Value, String> {
        let env = Env {
            file: self.file,
            globals: &self.globals,
            scopes: &self.scopes,
            agents: &self.bound_values,
        };
        if self.winding {
            return expr::eval(e, &env, &[], self.host);
        }
        // A computation that goes on for long looks for the word to stop.
        crate::stackless::halting(&self.halt, || expr::eval(e, &env, &[], self.host))
            .map_err(|m| failure::coded_if_none(failure::EXPRESSION, m))
    }

    /// Evaluates an `ensure`. A `check tool(...)` in it is a tool call like
    /// any other: the gates apply, and what was called is kept for the journal.
    fn eval_checked(&mut self, e: &Expr) -> Result<Value, String> {
        self.eval_guarded(e, false)
    }

    /// `keep`: asked before the model writes; what the tools answer is kept
    /// for the checks of this attempt.
    fn eval_guarded(&mut self, e: &Expr, keep: bool) -> Result<Value, String> {
        if !expr::has_check(e) {
            return self.eval(e);
        }
        self.eval_noting(e, keep)
    }

    /// Evaluates what may call a tool, and keeps what was called for the
    /// journal.
    fn eval_noting(&mut self, e: &Expr, keep: bool) -> Result<Value, String> {
        let mut blocked = HashMap::new();
        for set in &self.file.tools {
            let rests = self.service_out(&format!("{}.", set.name));
            for name in &set.names {
                let full = format!("{}.{name}", set.name);
                if let Some(src) = self.gate(&full, None).or_else(|| rests.clone()) {
                    blocked.insert(full, src);
                }
            }
        }
        let env = Env {
            file: self.file,
            globals: &self.globals,
            scopes: &self.scopes,
            agents: &self.bound_values,
        };
        let mut ms = 0i64;
        let fence = crate::data_policy::Fence::new(self.file, None, self.host.live());
        let sets = (self.file.tools.iter()).filter(|e| crate::accounts::is_own(e));
        let acting = sets
            .map(|e| e.name.clone())
            .map(|set| (set.clone(), self.acting(&format!("{set}."))))
            .collect();
        let mut guard = Guard {
            inner: &mut *self.host,
            root: self.file.root.as_deref(),
            blocked: &blocked,
            log: &mut self.checks,
            said: &mut self.check_said,
            ms: &mut ms,
            early: &mut self.early,
            keep,
            file: self.file,
            fence,
            acting,
        };
        let out = expr::eval(e, &env, &[], &mut guard);
        // The time a check takes is the workflow's time too.
        for b in &self.budgets {
            b.lock().unwrap().used_ms += ms;
        }
        self.check_ms += ms;
        out
    }

    /// What each note of the workflow holds as the run begins: what is
    /// kept if it fits what the note is now declared to be, else what the
    /// note says it is before it is written. A kept value that no longer
    /// fits stops the run before it does anything: the program changed, and
    /// someone decides what becomes of the old value.
    fn read_notes(
        &mut self,
        holder: &str,
        decls: &[crate::ast::NoteDecl],
        prefix: &str,
    ) -> Result<serde_json::Map<String, Value>, String> {
        let of = crate::keep::Op::Notes {
            workflow: holder.to_string(),
        };
        let set = (!prefix.is_empty()).then_some(holder);
        let held = self
            .kept_where(set, "", &of)
            .map_err(|m| format!("the notes of `{holder}`: {m}"))?;
        let mut out = serde_json::Map::new();
        for n in decls {
            let n_held = held
                .get(&n.name)
                .filter(|h| !h["value"].is_null() || h.is_object());
            let (value, version) = match n_held {
                Some(h) => {
                    let mut v = h["value"].clone();
                    if let Err(why) = expr::fit(&mut v, &n.ty, self.file) {
                        return Err(format!(
                            "note `{prefix}{}` of `{holder}` holds {}, which is not {} as the program now declares it ({why}): `leash notes <program> {holder} set {} '<value>'` writes one that is, `leash notes <program> {holder} clear {}` lets the note start again",
                            n.name,
                            crate::expr::short(&v, 80),
                            crate::expr::a_type(&n.ty),
                            n.name,
                            n.name
                        ));
                    }
                    (v, h["version"].as_u64().unwrap_or(0))
                }
                None => {
                    let mut v = self
                        .eval(&n.default)
                        .map_err(|m| format!("note `{prefix}{}`: its start: {m}", n.name))?;
                    expr::fit(&mut v, &n.ty, self.file).map_err(|m| {
                        format!(
                            "note `{prefix}{}`: its start is not {}: {m}",
                            n.name,
                            crate::expr::a_type(&n.ty)
                        )
                    })?;
                    (v, 0)
                }
            };
            out.insert(n.name.clone(), json!({"value": value, "version": version}));
        }
        Ok(out)
    }

    /// A step that writes a note, or carries, takes or closes an item.
    fn keep_step(&mut self, k: &'a Keep, addr: &str, path: &str, idx: &str) -> R<()> {
        use crate::ast::KeepOp;
        use crate::when::Wrote;
        let a = format!("{addr}.{}{idx}", k.num);
        let before = self.journal.recorded(&a, k.event(), 0).is_some();
        self.keep_step_alone(k, addr, path, idx)?;
        if before || self.gathers() {
            return Ok(());
        }
        let what = match &k.op {
            // Nor is the data of its own case.
            KeepOp::Note { set: Some(set), .. } if self.file.per_run(set) => return Ok(()),
            KeepOp::Note { set: Some(set), .. } => Wrote::Notes(set),
            // What a run keeps for itself is no other's to begin on, and a
            // memory tells of each record it is written.
            KeepOp::Note { .. }
            | KeepOp::Recall { .. }
            | KeepOp::Remember { .. }
            | KeepOp::Forget { .. } => return Ok(()),
            _ if k.of_runs() => return Ok(()),
            _ => Wrote::Queues,
        };
        let p = format!("{path}/{}{idx}", k.label().replace(' ', "_"));
        self.wrote(&a, &p, what)
    }

    fn keep_step_alone(&mut self, k: &'a Keep, addr: &str, path: &str, idx: &str) -> R<()> {
        use crate::ast::{KeepOp, Until};
        use crate::keep::Op;
        let a = format!("{addr}.{}{idx}", k.num);
        let p = format!("{path}/{}{idx}", k.label().replace(' ', "_"));
        let event = k.event();
        if let (KeepOp::Move(m), Some(ev)) = (&k.op, self.journal.recorded(&a, event, 0)) {
            if let Some(b) = &m.bind {
                self.bind(b, json!(ev["data"]["moved"] == true));
            }
            return Ok(());
        }
        if let (KeepOp::Move(m), true) = (&k.op, k.of_runs()) {
            self.stop_here()?;
            return self.move_question(k, m, addr, idx, (&a, &p));
        }
        if k.of_runs() {
            return self.of_runs(k, &a, &p);
        }
        if let KeepOp::Recall { .. } | KeepOp::Remember { .. } | KeepOp::Forget { .. } = &k.op {
            return self.memory_step(k, &a, &p);
        }
        // Played already: what it answered is read back, and nothing is
        // written to the store again.
        if let KeepOp::Take { queue, bind, .. } = &k.op {
            let mut h = self.hands.lock().unwrap_or_else(|e| e.into_inner());
            h.queues.insert(bind.clone(), queue.clone());
        }
        if let Some(ev) = self.journal.recorded(&a, event, 0) {
            match &k.op {
                KeepOp::Note { set, name, .. } => {
                    let now = self.note_became(&ev);
                    self.noted(
                        set.as_deref(),
                        name,
                        now,
                        ev["data"]["version"].as_u64().unwrap_or(0),
                    );
                }
                KeepOp::Look { bind, .. } => {
                    self.bind(bind, ev["data"]["status"].clone());
                }
                KeepOp::Count { bind, .. } => {
                    self.bind(bind, ev["data"]["figures"].clone());
                }
                KeepOp::Take { bind, .. } => {
                    self.bind_with(bind, &ev["data"]["items"]);
                    let items: Vec<Value> = ev["data"]["items"]
                        .as_array()
                        .map(|l| l.iter().map(|i| i["value"].clone()).collect())
                        .unwrap_or_default();
                    self.bind(bind, Value::Array(items));
                }
                _ => {}
            }
            return Ok(());
        }
        self.stop_here()?;
        let board = self.board.clone().ok_or_else(|| {
            Stop::Failed(format!("`{}`: this run has nowhere to keep it", k.label()))
        })?;
        let key = format!("{}:{a}", self.run_id);
        let fail = |m: String| Stop::Failed(format!("`{}`: {m}", k.label()));
        match &k.op {
            KeepOp::Move(m) => self.move_item(k, m, &key, (&a, &p))?,
            KeepOp::Note {
                set,
                name,
                add,
                anyway,
                value,
            } => {
                let decl = self
                    .file
                    .note_decl(&self.kept_wf, set.as_deref(), name)
                    .expect("checked at compile time");
                let full = match set {
                    Some(s) => format!("{s}.{name}"),
                    None => name.clone(),
                };
                let mut v = self.ev(value)?;
                let held = match (&decl.ty, add, &v) {
                    (crate::ast::Type::List(inner), true, one) if !one.is_array() => {
                        (**inner).clone()
                    }
                    (t, _, _) => t.clone(),
                };
                expr::fit(&mut v, &held, self.file)
                    .map_err(|m| fail(format!("it is not {}: {m}", expr::a_type(&held))))?;
                let start = self.eval(&decl.default).map_err(&fail)?;
                // One write of the run at a time, until its line is on the
                // journal: what branches write at the same moment is one
                // after the other there as it is on the board, and neither
                // takes the other for another run.
                let turn = self.noting.clone();
                // (A `together` has its turn for all its steps.)
                let alone = self.whole.is_none();
                let turn = alone.then(|| crate::orders::gesture(&turn, &self.orders));
                let of = set.clone().unwrap_or_else(|| self.holder.clone());
                let expect = if *anyway {
                    None
                } else {
                    let seen = self.note_versions.lock().unwrap();
                    let seen = seen.get(&full).copied().unwrap_or(0);
                    Some(seen + self.gathered_writes(&of, name))
                };
                let op = Op::Write {
                    workflow: of,
                    name: name.clone(),
                    value: v.clone(),
                    add: *add,
                    expect,
                    start,
                    was: k.was && !*add,
                    run: self.run_id.clone(),
                };
                let mut res = match alone {
                    true => self.kept_where(set.as_deref(), &key, &op).map_err(&fail)?,
                    false => match self.keep_here(&key, &k.label(), op)? {
                        Some(res) => res,
                        None => return Ok(()),
                    },
                };
                // What the note holds is held to its type once added to.
                expr::fit(&mut res["value"], &decl.ty, self.file).map_err(&fail)?;
                self.emit(
                    &a,
                    &p,
                    event,
                    0,
                    {
                        let mut d = json!({"note": full, "add": add, "value": v, "now": res["value"], "version": res["version"], "def": k.def});
                        if let Some(was) = res.get_mut("was") {
                            d["was"] = was.take();
                        }
                        if let Some(s) = set {
                            d["shared"] = json!(s);
                            if self.file.per_run(s) {
                                d["per_run"] = json!(true);
                                let long = self.journal.with(|j| {
                                    let before = j.of_kind("note.written").rev();
                                    crate::until::said_whole(before, &full, &d["now"])
                                });
                                if let Some((n, whole)) = long.filter(|_| *add) {
                                    let d = d.as_object_mut().expect("it is a record");
                                    d.remove("now");
                                    d.insert("items".into(), json!(n));
                                    d.insert("whole".into(), json!(whole));
                                }
                            }
                        }
                        d
                    },
                );
                self.noted(
                    set.as_deref(),
                    name,
                    res["value"].take(),
                    res["version"].as_u64().unwrap_or(0),
                );
                drop(turn);
            }
            KeepOp::Show { .. }
            | KeepOp::Stand { .. }
            | KeepOp::Stop { .. }
            | KeepOp::StopEvery { .. }
            | KeepOp::Tell { .. } => unreachable!("played by `of_runs`"),
            KeepOp::Recall { .. } | KeepOp::Remember { .. } | KeepOp::Forget { .. } => {
                unreachable!("played by `memory_step`")
            }
            KeepOp::Look { queue, key, bind } => {
                let q = self.file.queue(queue).expect("checked at compile time");
                let kv = self.ev(key)?;
                let id =
                    crate::keep::identity(&json!({ q.by.clone(): kv }), &q.by).map_err(&fail)?;
                let status = crate::until::status(q, &id, &*board, self.clock()).map_err(&fail)?;
                self.emit(
                    &a,
                    &p,
                    event,
                    0,
                    json!({"queue": queue, "id": id, "status": status, "def": k.def}),
                );
                self.bind(bind, status);
            }
            KeepOp::Put {
                queue,
                item,
                until,
                reason,
                work,
                replacing,
            } => {
                let q = self.file.queue(queue).expect("checked at compile time");
                let (id, value) = self.item(q, item).map_err(&fail)?;
                let mut work_v = self.work_value(q, work)?;
                crate::keep::as_the_queue_says(q, &mut work_v);
                if crate::attributes::hands_on(self.file) {
                    work_v["trail"] = json!(self.trail_of(queue, &id));
                }
                let until_v = match until {
                    None => Value::Null,
                    Some(Until::After(d)) => {
                        let ms = expr::duration_ms(d).unwrap_or(0).max(0) as u64;
                        json!({"at": self.clock() + ms})
                    }
                    Some(Until::At(e)) => {
                        let t = self.ev(e)?;
                        let text = t.as_str().unwrap_or("").to_string();
                        match crate::keep::moment(&text, self.zone_of_day().as_deref()) {
                            Some(at) => json!({"at": at}),
                            None => {
                                return Err(fail(format!(
                                    "`until` wants a date (2027-01-04) or a moment (2027-01-04T09:00:00Z), and got {text:?}"
                                )))
                            }
                        }
                    }
                    Some(Until::Rule(rule, args)) => {
                        let mut vals = vec![];
                        for a in args {
                            vals.push(self.ev(a)?);
                        }
                        json!({"rule": rule, "args": vals})
                    }
                };
                let why = self.reason_of(reason.as_ref())?;
                let op = Op::Put {
                    queue: queue.clone(),
                    id: id.clone(),
                    value: value.clone(),
                    until: until_v.clone(),
                    reason: why.clone(),
                    run: self.run_id.clone(),
                    by: self.kept_wf.clone(),
                    work: work_v.clone(),
                    replacing: *replacing,
                };
                let Some(res) = self.keep_here(&key, &k.label(), op)? else {
                    return Ok(());
                };
                let mut data = json!({"queue": queue, "id": id, "state": res["state"], "created": res["created"],
                    "changed": res["changed"], "until": until_v, "reason": why, "value": value, "def": k.def});
                // What it took the place of, or will once its run lets go.
                for how in ["replaced", "newer"] {
                    if res[how] == true {
                        data[how] = json!(true);
                    }
                }
                if !work.is_empty() {
                    data["work"] = work_v;
                }
                // Whose it is, for a run that goes on in the place of this one.
                if k.was {
                    data["by"] = json!(self.run_id);
                }
                self.emit(&a, &p, event, 0, data);
            }
            KeepOp::Close {
                queue,
                item,
                done,
                reason,
                work,
                anyway,
            } => {
                let q = self.file.queue(queue).expect("checked at compile time");
                let (id, _) = self.item(q, item).map_err(&fail)?;
                let why = self.reason_of(reason.as_ref())?;
                let work_v = self.work_value(q, work)?;
                let op = Op::Close {
                    queue: queue.clone(),
                    id: id.clone(),
                    done: *done,
                    reason: why.clone(),
                    run: self.run_id.clone(),
                    by: self.kept_wf.clone(),
                    work: work_v.clone(),
                    anyway: *anyway,
                };
                let Some(res) = self.keep_here(&key, &k.label(), op)? else {
                    return Ok(());
                };
                let mut data = json!({"queue": queue, "id": id, "state": res["state"], "reason": why, "def": k.def});
                if !work.is_empty() {
                    data["work"] = work_v;
                }
                self.emit(&a, &p, event, 0, data);
            }
            KeepOp::Mark { queue, item, work } => {
                let q = self.file.queue(queue).expect("checked at compile time");
                let (id, _) = self.item(q, item).map_err(&fail)?;
                let mut work_v = self.work_value(q, work)?;
                // Another time: it goes where the queue says still.
                if work_v.get("expires").is_some() {
                    crate::keep::as_the_queue_says(q, &mut work_v);
                }
                let op = Op::Mark {
                    queue: queue.clone(),
                    id: id.clone(),
                    work: work_v.clone(),
                    run: self.run_id.clone(),
                    by: self.kept_wf.clone(),
                };
                let Some(res) = self.keep_here(&key, &k.label(), op)? else {
                    return Ok(());
                };
                self.emit(
                    &a,
                    &p,
                    event,
                    0,
                    json!({"queue": queue, "id": id, "state": res["state"], "work": work_v, "def": k.def}),
                );
            }
            KeepOp::Refuse {
                queue,
                item,
                reason,
            } => {
                let q = self.file.queue(queue).expect("checked at compile time");
                let (id, _) = self.item(q, item).map_err(&fail)?;
                let why = expr::text(&self.ev(reason)?);
                let op = Op::Refuse {
                    queue: queue.clone(),
                    id: id.clone(),
                    reason: why.clone(),
                    run: self.run_id.clone(),
                    by: self.kept_wf.clone(),
                };
                let Some(res) = self.keep_here(&key, &k.label(), op)? else {
                    return Ok(());
                };
                self.emit(
                    &a,
                    &p,
                    event,
                    0,
                    json!({"queue": queue, "id": id, "state": res["state"], "reason": why,
                        "back_to": res["back_to"], "def": k.def}),
                );
            }
            KeepOp::Hand {
                from,
                queue,
                item,
                accept,
                finish,
                late,
                reason,
                work,
            } => {
                let q = self.file.queue(queue).expect("checked at compile time");
                let (id, value) = self.item(q, item).map_err(&fail)?;
                let mut work_v = self.work_value(q, work)?;
                crate::keep::as_the_queue_says(q, &mut work_v);
                if crate::attributes::hands_on(self.file) {
                    work_v["trail"] = json!(self.trail_of(queue, &id));
                }
                let why = self.reason_of(reason.as_ref())?;
                let now = self.clock();
                // With its own queue forgotten it would be open in both, and
                // done twice.
                let same =
                    |o: &&crate::ast::QueueDecl| o.name != *queue && o.ty == q.ty && o.by == q.by;
                let others = self.file.queues.iter().filter(same);
                for o in others.filter(|_| from.is_none()) {
                    let at = crate::until::status(o, &id, &*board, now).map_err(&fail)?;
                    let state = at["state"].as_str().unwrap_or("none");
                    if ["ready", "deferred", "taken"].contains(&state) {
                        return Err(fail(format!(
                            "`{id}` is open in `{0}` too: `hand {0} ... to {queue}` closes it there (`add {queue} ...` puts a second one beside it)",
                            o.name
                        )));
                    }
                }
                let after = |d: &Option<String>| {
                    d.as_deref()
                        .and_then(expr::duration_ms)
                        .map(|ms| now + ms.max(0) as u64)
                };
                let mut terms = match late {
                    Some(l) => self.late_value(l)?,
                    None => json!({"notify": null, "message": ""}),
                };
                terms["accept_by"] = json!(after(accept));
                terms["done_by"] = json!(after(finish));
                let op = Op::Hand {
                    from: from.clone(),
                    queue: queue.clone(),
                    id: id.clone(),
                    value: value.clone(),
                    reason: why.clone(),
                    run: self.run_id.clone(),
                    by: self.kept_wf.clone(),
                    terms: terms.clone(),
                    work: work_v.clone(),
                };
                let Some(res) = self.keep_here(&key, &k.label(), op)? else {
                    return Ok(());
                };
                self.emit(
                    &a,
                    &p,
                    event,
                    0,
                    json!({"queue": queue, "from": from, "id": id, "state": res["state"], "handed": res["handed"],
                        "created": res["created"], "terms": terms, "reason": why, "value": value,
                        "work": work_v, "def": k.def}),
                );
            }
            KeepOp::Count { queue, bind } => {
                let figures = crate::until::figures(queue, &*board, self.clock()).map_err(&fail)?;
                self.emit(
                    &a,
                    &p,
                    event,
                    0,
                    json!({"queue": queue, "figures": figures, "def": k.def}),
                );
                self.bind(bind, figures);
            }
            KeepOp::Propose {
                rule,
                level,
                when,
                because,
                ..
            } => {
                let r = crate::autonomy::rule(self.file, rule).map_err(&fail)?;
                let lasting = r.bounds.iter().filter(|b| !b.one_run);
                let mut roles: Vec<String> = lasting.map(|b| b.role.clone()).collect();
                roles.dedup();
                let why = expr::text(&self.ev(because)?);
                let what = match when {
                    Some(w) => format!("`{}` when {w}", level.word()),
                    None => format!("`{}`", level.word()),
                };
                let message = format!(
                    "The agent proposes to set rule `{rule}` to {what}, because: {why}. Approve to set it."
                );
                let ctx =
                    json!({"propose": rule, "level": level.word(), "when": when, "because": why});
                let id = format!("{a}#propose");
                let ans = self.ask(
                    &id,
                    &a,
                    &p,
                    0,
                    &roles,
                    &message,
                    &["approve", "reject"],
                    ctx,
                    None,
                )?;
                let by = ans["by"].as_str().unwrap_or("").to_string();
                let mut data = json!({"rule": rule, "level": level.word(), "when": when, "because": why,
                    "by": by, "accepted": false, "def": k.def});
                if ans["answer"] == "approve" {
                    // Held to the bounds of the one who said yes, as on the
                    // command line: a yes beyond them sets nothing.
                    match crate::autonomy::may_set(self.file, r, level, when.as_deref(), &by) {
                        Err(m) => data["refused"] = json!(m),
                        Ok(()) => {
                            let done = crate::autonomy::record(
                                &*board,
                                &crate::autonomy::Change {
                                    rule: rule.clone(),
                                    level: Some(level.clone()),
                                    when: when.clone(),
                                    like: None,
                                    scope: Default::default(),
                                    by: by.clone(),
                                    reason: why.clone(),
                                    said: None,
                                    via: "proposed by a run".into(),
                                    key: key.clone(),
                                },
                                self.clock(),
                            )
                            .map_err(&fail)?;
                            data["accepted"] = json!(true);
                            data["version"] = done["version"].clone();
                            data["to"] = done["to"].clone();
                        }
                    }
                }
                self.emit(&a, &p, event, 0, data);
            }
            KeepOp::Take {
                queue,
                bind,
                limit,
                fit,
            } => {
                let now = self.clock();
                // A handoff whose time has passed says so before work is
                // taken: an escalated item is urgent, and taken first.
                let escalated = crate::keep::escalate_now(&*board, now).map_err(&fail)?;
                let all = self
                    .kept(
                        &*board,
                        "",
                        &Op::Items {
                            queue: queue.clone(),
                        },
                        now,
                    )
                    .map_err(&fail)?;
                let mut ready = vec![];
                let mut later = 0;
                let mut aside = 0;
                let mut others = 0;
                let mut unsure = vec![];
                let q = self.file.queue(queue).expect("checked at compile time");
                for it in all.as_array().into_iter().flatten() {
                    let until = it["until"].clone();
                    let due = match it["state"].as_str() {
                        Some("deferred") if crate::keep::is_aside(it) => {
                            aside += 1;
                            continue;
                        }
                        Some("ready") => Some(true),
                        Some("deferred") => crate::keep::due(&until, now),
                        _ => continue,
                    };
                    // One that is not asked for stays as it is.
                    if let (true, Some(f)) = (due != Some(false), fit) {
                        let seen = crate::keep::seen_as(self.file, q, it, now);
                        if !self.asked_for(f, seen).map_err(&fail)? {
                            others += 1;
                            continue;
                        }
                    }
                    let go = match due {
                        Some(d) => d,
                        None => {
                            // A rule says: asked of the item, with what it was
                            // given when it was deferred.
                            let name = until["rule"].as_str().unwrap_or("");
                            let args: Vec<Expr> = until["args"]
                                .as_array()
                                .map(|l| l.iter().cloned().map(Expr::Lit).collect())
                                .unwrap_or_default();
                            // What it asked of a tool goes on the
                            // record, as a check's calls do.
                            match self.eval_noting(&Expr::Rule(name.to_string(), args), false) {
                                Ok(Value::Bool(b)) => b,
                                Ok(other) => {
                                    unsure.push(json!({"id": it["id"], "why": format!("the rule `{name}` answered {other}, not true or false")}));
                                    false
                                }
                                Err(m) => {
                                    if crate::stackless::was_halted(&m) {
                                        return Err(Stop::Cancelled);
                                    }
                                    unsure.push(json!({"id": it["id"], "why": m}));
                                    false
                                }
                            }
                        }
                    };
                    if go {
                        ready.push((
                            it["id"].as_str().unwrap_or("").to_string(),
                            until,
                            crate::keep::order(it),
                        ));
                    } else if it["state"] == "deferred" {
                        later += 1;
                    }
                }
                self.flush_checks(&a, &p, 0);
                // The most pressing first, then the soonest due, then the oldest.
                ready.sort_by_key(|x| x.2);
                let own = crate::testing::own_fields(self.file, q);
                let limit = match limit {
                    None => None,
                    Some(Width::Fixed(n)) => Some((*n).max(0) as usize),
                    Some(Width::Of(e, src)) => match self.ev(e)?.as_i64() {
                        Some(n) if n >= 0 => Some(n as usize),
                        got => {
                            return Err(nap::not_taken(format!(
                                "`{queue}.ready limit {src}`: it is a count of items, 0 or more, not {}",
                                got.map_or("this".to_string(), |n| n.to_string())
                            )))
                        }
                    },
                };
                let op = Op::Take {
                    queue: queue.clone(),
                    ids: ready.into_iter().map(|(i, u, _)| (i, u)).collect(),
                    limit,
                    wip: q.wip.map(|w| w.max(0) as usize),
                    run: self.run_id.clone(),
                    by: self.kept_wf.clone(),
                    owner: q.owner.clone().unwrap_or_default(),
                    own,
                };
                let mut taken = self.kept(&*board, &key, &op, now).map_err(fail)?;
                // Each with what its type says of a field it was put there
                // without.
                for t in taken.as_array_mut().into_iter().flatten() {
                    t["value"] = expr::whole(t["value"].take(), &q.ty, self.file);
                }
                // What `received(job)` gives in the loop.
                if crate::attributes::comes_with_items(self.file) {
                    for t in taken.as_array_mut().into_iter().flatten() {
                        let its = all.as_array().into_iter().flatten();
                        if let Some(it) = its.into_iter().find(|i| i["id"] == t["id"]) {
                            t["with"] = crate::attributes::of_item(self.file, queue, it);
                        }
                    }
                }
                self.bind_with(bind, &taken);
                let mut data = json!({"queue": queue, "items": taken, "waiting": later, "unsure": unsure, "def": k.def});
                if !escalated.is_empty() {
                    data["escalated"] = json!(escalated);
                }
                if aside > 0 {
                    data["aside"] = json!(aside);
                }
                if others > 0 {
                    data["others"] = json!(others);
                }
                self.emit(&a, &p, event, 0, data);
                let list: Vec<Value> = taken
                    .as_array()
                    .map(|l| l.iter().map(|i| i["value"].clone()).collect())
                    .unwrap_or_default();
                self.bind(bind, Value::Array(list));
            }
        }
        Ok(())
    }

    /// The identity of an item written in a step, and what is carried: the
    /// fields of its type, whatever the queue added to it when it was handed
    /// out.
    fn item(&mut self, q: &crate::ast::QueueDecl, e: &Expr) -> Result<(String, Value), String> {
        let v = self.eval(e)?;
        let Value::Object(mut o) = v else {
            return Err("an item is a record".into());
        };
        if let crate::ast::Type::Named(base) = &q.ty {
            let own = self.file.types.iter().find(|t| &t.name == base);
            for engine in crate::keep::ENGINE_FIELDS {
                if !own.is_some_and(|t| t.fields.iter().any(|(n, _)| n == engine)) {
                    o.remove(engine);
                }
            }
        }
        let mut value = Value::Object(o);
        expr::fit(&mut value, &q.ty, self.file)?;
        let id = crate::keep::identity(&value, &q.by)?;
        Ok((id, value))
    }

    /// What a step says of an item as work, worked out: `{priority, due
    /// (ms), assignee, stage, next, evidence, comment}`, only what it says.
    fn work_value(&mut self, q: &crate::ast::QueueDecl, w: &crate::ast::Work) -> R<Value> {
        let mut out = self.pressing(w)?;
        for (k, e) in [
            ("assignee", &w.assign),
            ("stage", &w.stage),
            ("next", &w.next),
            ("comment", &w.comment),
        ] {
            if let Some(e) = e {
                let v = self.ev(e)?;
                out.insert(k.into(), json!(expr::text(&v)));
            }
        }
        if let Some(e) = &w.evidence {
            let mut v = self.ev(e)?;
            let want = q.evidence.clone().unwrap_or(crate::ast::Type::Text);
            expr::fit(&mut v, &want, self.file).map_err(|m| {
                Stop::Failed(format!("the evidence is not {}: {m}", expr::a_type(&want)))
            })?;
            out.insert("evidence".into(), v);
        }
        if let Some(l) = &w.late {
            out.insert("late".into(), self.late_value(l)?);
        }
        if let Some(at) = &w.expires {
            let at = self.moment_of(at, "expires")?;
            out.insert("expires".into(), at);
            // Another time: what is said here of it, or nothing.
            let gone = match &w.gone {
                Some(l) => self.late_value(l)?,
                None => json!({}),
            };
            out.insert("gone".into(), gone);
        }
        if let Some(said) = &w.then {
            out.insert("then".into(), self.said_later(said)?);
        }
        Ok(Value::Object(out))
    }

    /// `{priority, due (ms)}`, of an item or a question: only what it says.
    fn pressing(&mut self, w: &crate::ast::Work) -> R<serde_json::Map<String, Value>> {
        let mut out = serde_json::Map::new();
        if let Some(p) = &w.priority {
            let v = self.ev(p)?;
            let word = v.as_str().unwrap_or("").to_string();
            if !crate::ast::PRIORITIES.contains(&word.as_str()) {
                return Err(Stop::Failed(format!(
                    "`priority` is one of urgent, high, normal, low, and was {v}"
                )));
            }
            out.insert("priority".into(), json!(word));
        }
        if let Some(at) = &w.due {
            let at = self.moment_of(at, "due")?;
            out.insert("due".into(), at);
        }
        Ok(out)
    }

    /// `due in 2d`, `expires order.until`: the moment in ms, or null where
    /// the text is empty.
    fn moment_of(&mut self, at: &crate::ast::Due, word: &str) -> R<Value> {
        let e = match at {
            crate::ast::Due::In(d) => {
                let ms = expr::duration_ms(d).unwrap_or(0).max(0) as u64;
                return Ok(json!(self.clock() + ms));
            }
            crate::ast::Due::Times(e, unit) => {
                let times = self.ev(e)?;
                let ms = crate::number::times(&times, unit)
                    .map_err(|why| nap::not_taken(format!("`{word} in`: {why}")))?;
                return Ok(json!(self.clock() + ms));
            }
            crate::ast::Due::At(e) => e,
        };
        let t = self.ev(e)?;
        let text = t.as_str().unwrap_or("").to_string();
        match crate::keep::moment(&text, self.zone_of_day().as_deref()) {
            Some(at) => Ok(json!(at)),
            // `expires: how_long`, a duration: so long from now.
            None if word == "expires" && crate::span::read(&text).is_some() => {
                let ms = crate::number::times(&json!(crate::span::read(&text)), "1ms")
                    .map_err(|why| nap::not_taken(format!("`{word}`: {why}")))?;
                Ok(json!(self.clock() + ms))
            }
            None if text.is_empty() => Ok(Value::Null),
            None => Err(nap::not_taken(format!(
                "`{word}` wants a date (2027-01-04) or a moment (2027-01-04T09:00:00Z), and got {text:?}"
            ))),
        }
    }

    /// Whether an item that is ready is one the loop asks for.
    fn asked_for(&mut self, f: &crate::ast::Fit, item: Value) -> Result<bool, String> {
        self.scopes.push(HashMap::from([(f.name.clone(), item)]));
        let got = self.eval(&f.cond);
        self.scopes.pop();
        match got? {
            Value::Bool(b) => Ok(b),
            other => Err(format!("`where {}` is {other}, not true or false", f.src)),
        }
    }

    /// What is to happen once a time passes, worked out now: who is told and
    /// what, and the signal said, with its value.
    fn late_value(&mut self, l: &crate::ast::Late) -> R<Value> {
        let (to, message) = match &l.notify {
            Some((role, m)) => (json!(role), json!(expr::text(&self.ev(m)?))),
            None => (Value::Null, json!("")),
        };
        let mut out = json!({"notify": to, "message": message});
        if let Some(said) = &l.emit {
            out["signal"] = self.said_later(said)?;
        }
        Ok(out)
    }

    /// A signal that is said later, for this run, with the value it has now.
    fn said_later(&mut self, (name, e): &(String, Expr)) -> R<Value> {
        let mut v = self.ev(e)?;
        let signal = self.file.signal(name).expect("checked at compile time");
        expr::fit(&mut v, &signal.ty, self.file)
            .map_err(|m| Stop::Failed(format!("`emit {name}`: {m}")))?;
        Ok(json!({"name": name, "value": v}))
    }

    /// What a note holds now that the run wrote it (or read back what it
    /// wrote): a note of its own by its name, a shared one in its set's
    /// record; and the version this run last saw.
    fn noted(&mut self, set: Option<&str>, name: &str, value: Value, version: u64) {
        // The steps of a `together` read what was there before it.
        if let Some(w) = &mut self.whole {
            let set = set.map(String::from);
            return w.noted.push((set, name.to_string(), value, version));
        }
        self.hold_note(set, name, value);
        let full = match set {
            Some(s) => format!("{s}.{name}"),
            None => name.to_string(),
        };
        self.version_seen(&full, version);
    }

    fn reason_of(&mut self, e: Option<&Expr>) -> R<String> {
        match e {
            None => Ok(String::new()),
            Some(e) => Ok(expr::text(&self.ev(e)?)),
        }
    }

    fn ev(&mut self, e: &Expr) -> R<Value> {
        self.eval(e).map_err(|m| {
            if crate::stackless::was_halted(&m) {
                Stop::Cancelled
            } else {
                Stop::Failed(m)
            }
        })
    }

    /// What the program gives the tools of a task itself (`tools:
    /// [refund(customer: order.customer)]`), worked out as an attempt
    /// begins and held to the tool's contract: by tool, its inputs.
    fn fixed_inputs(&mut self, t: &Task) -> Result<BTreeMap<String, Value>, String> {
        let mut out = BTreeMap::new();
        for x in &t.fixed {
            let takes = self.file.contract(&x.tool);
            let mut own = serde_json::Map::new();
            for (name, e) in &x.args {
                let said = |m: String| format!("`{name}`, given to `{}`: {m}", x.tool);
                let mut v = self.eval(e).map_err(said)?;
                let ty = takes.and_then(|c| c.inputs.iter().find(|(n, _)| n == name));
                if let Some((_, ty)) = ty {
                    expr::fit(&mut v, ty, self.file).map_err(said)?;
                }
                own.insert(name.clone(), v);
            }
            out.insert(x.tool.clone(), Value::Object(own));
        }
        Ok(out)
    }

    /// `attempt`, where the program has given nothing that name.
    fn tell_attempt(&self, told: &mut HashMap<String, Value>, n: u32) {
        let name = crate::types::ATTEMPT;
        let own = self.globals.contains_key(name);
        if !own && !self.scopes.iter().any(|s| s.contains_key(name)) {
            told.insert(name.to_string(), json!(n));
        }
    }

    /// The goal in the program's own words: what the engine would put in it
    /// is left out.
    fn goal_words(&mut self, t: &'a Task) -> String {
        let (checks, rounds) = self.says(t);
        let mut written = HashMap::new();
        for (name, there) in [("checks", checks), ("rounds", rounds)] {
            if there {
                written.insert(name.to_string(), Value::from(""));
            }
        }
        self.tell_attempt(&mut written, 1);
        self.scopes.push(written);
        let said = self.render(&t.goal);
        self.scopes.pop();
        said
    }

    /// Whether the task's goal says itself where its checks are told
    /// (`{checks}`) and where the rounds of its loop are (`{rounds}`). A
    /// value of the program's that has one of these names is that value.
    fn says(&self, t: &Task) -> (bool, bool) {
        let mut named = vec![];
        expr::parts_read(&t.goal, &mut vec![], &mut named);
        let own = |name: &str| {
            self.globals.contains_key(name) || self.scopes.iter().any(|s| s.contains_key(name))
        };
        let says = |name: &str| named.iter().any(|n| n == name) && !own(name);
        (
            says("checks") && !t.ensures.is_empty(),
            says("rounds") && !self.rounds.is_empty(),
        )
    }

    /// A text a run rests on: a task's goal, what its agent is told, what a
    /// judge is asked, a line said, the reason of a `fail`. A value in it
    /// that cannot be worked out (the sixth item of a list of two, a sum
    /// divided by nothing) is an error and is said as one: sent as it
    /// stands, the model would be asked about `{?}` and the run would go on.
    fn text_of(&mut self, parts: &[Part], what: &str) -> Result<String, String> {
        let mut s = String::new();
        for p in parts {
            match p {
                Part::Lit(t) => s.push_str(t),
                Part::Expr(e) => match self.eval(e) {
                    Ok(v) => s.push_str(&expr::text(&v)),
                    Err(m) => {
                        return Err(format!(
                            "{what} holds a value that cannot be worked out: {m}"
                        ))
                    }
                },
            }
        }
        Ok(s)
    }

    /// What a `say` or a `notify` puts on record.
    #[inline(never)]
    fn told_by(&mut self, say: &crate::ast::Say) -> Result<Value, String> {
        let what = format!("this `{}`", say.word());
        if let Some((name, e)) = say.value() {
            let v = self
                .eval(e)
                .map_err(|m| format!("{what} holds a value that cannot be worked out: {m}"))?;
            return Ok(
                json!({"name": name, "value": v, "text": crate::expr::text(&v), "def": say.def}),
            );
        }
        let text = self.text_of(&say.text, &what)?;
        Ok(match &say.to {
            Some(to) => json!({"to": to, "message": text, "def": say.def}),
            None => json!({"text": text, "def": say.def}),
        })
    }

    /// Text shown to people about a failure. A name it cannot read shows as
    /// `{?}`, because a hook's message is read at every level it is
    /// inherited by. Nothing a model is asked is worded this way.
    fn render(&mut self, parts: &[Part]) -> String {
        let mut s = String::new();
        for p in parts {
            match p {
                Part::Lit(t) => s.push_str(t),
                Part::Expr(e) => match self.eval(e) {
                    Ok(v) => s.push_str(&expr::text(&v)),
                    Err(_) => s.push_str("{?}"),
                },
            }
        }
        s
    }

    /// The same, with an agent's inputs readable beside what is around:
    /// what an agent's own `on fail` tells people.
    fn render_with(&mut self, parts: &[Part], values: Option<&HashMap<String, Value>>) -> String {
        match values {
            Some(v) => {
                self.scopes.push(v.clone());
                let s = self.render(parts);
                self.scopes.pop();
                s
            }
            None => self.render(parts),
        }
    }

    fn bind(&mut self, name: &str, v: Value) {
        // Whose account a block acted on ends with it.
        if crate::accounts::is_key(name) {
            return;
        }
        self.scopes.last_mut().unwrap().insert(name.to_string(), v);
    }

    /// An agent as it is named here. With nothing in brackets it is the one
    /// a workflow above named, with what that workflow gave it; else it is
    /// given its inputs now, from what can be read where it is named, and
    /// its defaults for the rest. One handed to the workflow is the one
    /// that was handed, as it was given there.
    fn bind_agent(&mut self, r: &AgentRef) -> Result<Arc<Bound>, String> {
        let file: &'a File = self.file;
        if r.handed {
            if !self.scopes.iter().any(|s| s.contains_key(&r.name)) {
                return Err(format!("`{}` holds no agent here", r.name));
            }
            // Read as any value is: `desk.worker`, `judges.first`.
            let mut read = Expr::Var(r.name.clone());
            for f in &r.path {
                read = Expr::Field(Box::new(read), f.clone());
            }
            let v = self.eval(&read)?;
            if v.is_null() {
                return Err(format!("`{}` holds no agent here", r.spelled()));
            }
            return self
                .agent_from(&v)
                .map_err(|m| format!("`{}`: {m}", r.spelled()));
        }
        let decl = file
            .agent(&r.name)
            .ok_or_else(|| format!("no agent `{}`", r.name))?;
        if r.args.is_empty() {
            if let Some(b) = self.bound.iter().rev().find(|b| b.agent.name == r.name) {
                return Ok(b.clone());
            }
        }
        let mut values = HashMap::new();
        for (i, p) in decl.params.iter().enumerate() {
            let mut v = match (r.args.get(i), &p.default) {
                (Some(e), _) => self.eval(e)?,
                (None, Some(d)) => self.eval(d)?,
                (None, None) => {
                    return Err(format!(
                        "agent `{}` takes `{}` and nothing here gives it: it is `{}`",
                        decl.name,
                        p.name,
                        decl.signature()
                    ))
                }
            };
            expr::fit(&mut v, &p.ty, file)
                .map_err(|m| format!("agent `{}`, `{}`: {m}", decl.name, p.name))?;
            values.insert(p.name.clone(), v);
        }
        self.make_bound(decl, values)
    }

    /// What a workflow's `require` says of the inputs it would begin with
    /// here, if they do not meet it; those left out have the value they start
    /// with.
    fn not_met(&self, wf: &Workflow, given: serde_json::Map<String, Value>) -> R<Option<String>> {
        if wf.body.requires.is_empty() {
            return Ok(None);
        }
        let full =
            crate::required::filled(self.file, wf, &Value::Object(given)).map_err(Stop::Failed)?;
        let today = self.globals.get("today").and_then(|d| d.as_str());
        let today = today.map(str::to_string);
        Ok(crate::required::unmet(self.file, wf, full, today))
    }

    /// What the `require` of a workflow nested in this one says where it
    /// stands, if it does not hold there: it may read all that can be read at
    /// that point. One that has begun is not asked again.
    fn nested_unmet(&mut self, wf: &Workflow, addr: &str) -> R<Option<String>> {
        if self.journal.recorded(addr, "workflow.started", 0).is_some() {
            return Ok(None);
        }
        for r in &wf.body.requires {
            if self.ev(&r.on)? != Value::Bool(true) {
                let says = self.ev(&r.says)?;
                return Ok(Some(says.as_str().unwrap_or(&r.src).to_string()));
            }
        }
        Ok(None)
    }

    /// An agent from the value a workflow was handed: its name, and what
    /// it was given where it was named.
    fn agent_from(&mut self, v: &Value) -> Result<Arc<Bound>, String> {
        let file: &'a File = self.file;
        let (decl, given) = expr::agent_given(v, file)?;
        let mut values = HashMap::new();
        for p in &decl.params {
            let v = match (given.get(&p.name), &p.default) {
                (Some(v), _) => v.clone(),
                (None, Some(d)) => self.eval(d)?,
                (None, None) => Value::Null,
            };
            values.insert(p.name.clone(), v);
        }
        self.make_bound(decl, values)
    }

    /// The value handed to a workflow for an `Agent` input: the agent the
    /// words name, with what they give it, from what can be read here.
    fn agent_value(&mut self, e: &Expr, named: Option<&AgentRef>) -> Result<Value, String> {
        match named {
            Some(r) => Ok(self.bind_agent(r)?.value()),
            // A value like another, which holds an agent.
            None => self.eval(e),
        }
    }

    /// The agent with its inputs settled: its `system` text and the
    /// settings an input gives are worked out once, here.
    fn make_bound(
        &mut self,
        decl: &'a AgentDecl,
        values: HashMap<String, Value>,
    ) -> Result<Arc<Bound>, String> {
        // The one the run's trial gives it, under its own name.
        let agreed = decl;
        let trials = match self.file.trials.is_empty() {
            true => Value::Null,
            false => self
                .journal
                .with(|j| j.events.first().map(|e| e["data"]["trials"].clone()))
                .unwrap_or_default(),
        };
        let decl = crate::trial::stands_in(self.file, decl, &trials);
        let mut agent = crate::trial::renamed(decl.clone(), agreed);
        agent.model = agent.model_here();
        // What the run's tenant chose for it, as the first line says it.
        let chosen = self.journal.with(|j| {
            j.events
                .first()
                .map(|e| e["data"]["agents"][&agreed.name].clone())
        });
        if let Some(own) = chosen.filter(|c| c.is_object()) {
            crate::choice::put(self.file, &mut agent, &own);
        }
        // Read with its inputs alone (and the imported texts): an agent
        // sees nothing of the workflow that names it but what it is given.
        if let Some(parts) = &decl.system_parts {
            let around = std::mem::replace(&mut self.scopes, vec![values.clone()]);
            let mut text = String::new();
            let mut unread = None;
            for part in parts {
                match part {
                    Part::Lit(t) => text.push_str(t),
                    Part::Expr(e) => match self.eval(e) {
                        Ok(v) => text.push_str(&expr::text(&v)),
                        Err(m) => unread = Some(m),
                    },
                }
            }
            self.scopes = around;
            if let Some(m) = unread {
                return Err(format!("agent `{}`, its `system` text: {m}", decl.name));
            }
            agent.system = Some(text);
        }
        // What the persona and the disclosure add to what the agent is told.
        if !decl.house.persona.is_empty() || !decl.house.disclose.is_empty() {
            let around = std::mem::replace(&mut self.scopes, vec![values.clone()]);
            let said = crate::house::prompt(&decl.house, |p| {
                let mut text = String::new();
                for part in &p.parts {
                    match part {
                        Part::Lit(t) => text.push_str(t),
                        Part::Expr(e) => match self.eval(e) {
                            Ok(v) => text.push_str(&expr::text(&v)),
                            Err(m) => {
                                return Err(format!("{}, persona `{}`: {m}", p.origin, p.field))
                            }
                        },
                    }
                }
                Ok(text)
            });
            self.scopes = around;
            match said {
                Ok(Some(words)) => {
                    agent.system = Some(match agent.system.take() {
                        Some(s) if !s.trim().is_empty() => format!("{s}\n\n{words}"),
                        _ => words,
                    });
                }
                Ok(None) => {}
                Err(m) => return Err(format!("agent `{}`: {m}", decl.name)),
            }
        }
        for (setting, input) in &decl.given {
            let v = values.get(input).cloned().unwrap_or(Value::Null);
            let whole = |least: i64| {
                match v.as_i64() {
                Some(n) if n >= least => Ok(n),
                _ => Err(format!(
                    "agent `{}`: `{setting}` is a whole number of {least} or more, and `{input}` is {v}",
                    decl.name
                )),
            }
            };
            match setting.as_str() {
                "model" => agent.model = expr::text(&v),
                "url" => agent.url = Some(expr::text(&v)),
                "thinking" => {
                    let level = expr::text(&v);
                    if !["off", "low", "medium", "high", "xhigh", "max"].contains(&level.as_str()) {
                        return Err(format!(
                            "agent `{}`: thinking is off, low, medium, high, xhigh or max, and `{input}` is \"{level}\"",
                            decl.name
                        ));
                    }
                    agent.thinking = Some(level);
                }
                "max_tokens" => agent.max_tokens = Some(whole(1)?),
                "max_turns" => agent.max_turns = Some(whole(1)?),
                _ => {}
            }
        }
        if agent.model.trim().is_empty() && decl.given.iter().any(|(k, _)| k == "model") {
            return Err(format!(
                "agent `{}`: the model it is given is empty",
                decl.name
            ));
        }
        // An address kept in a variable of the machine, like a key.
        if let Some(var) = &decl.url_var {
            agent.url = std::env::var(var).ok().filter(|v| !v.trim().is_empty());
        }
        Ok(Arc::new(Bound { agent, values }))
    }

    /// What a task reads that came in from outside, where it is in what the
    /// agent is handed, and how it is to be marked.
    fn spot_sources(&self, t: &Task) -> Vec<crate::hardening::Source> {
        self.file
            .worked
            .spots
            .get_or_init(|| crate::taint::sources(self.file))
            .get(&t.line)
            .cloned()
            .unwrap_or_default()
    }

    /// Whether an expression has the same value for every item of the loop
    /// being played, as far as the names it reads tell: none is the item's
    /// own. Outside a loop nothing is known of the next time, and a value
    /// is taken to change. Only what a call costs rests on this, never what
    /// it says.
    fn same_for_items(&self, e: &Expr) -> bool {
        let Some(at) = self.item_at else {
            return false;
        };
        let mut names = vec![];
        expr::reads(e, &mut vec![], &mut names);
        let own = self.scopes.get(at..).unwrap_or(&[]);
        !names.iter().any(|n| own.iter().any(|s| s.contains_key(n)))
    }

    /// Whether the words of a check read the same for every item: what they
    /// say of the result is not known yet, and is named to all alike.
    fn same_words(&self, en: &Ensure, out: &str) -> bool {
        en.words().is_none_or(|parts| {
            parts.iter().all(|p| match p {
                Part::Lit(_) => true,
                Part::Expr(e) => {
                    let mut read = vec![];
                    expr::reads(e, &mut vec![], &mut read);
                    read.iter().any(|n| n == out) || self.same_for_items(e)
                }
            })
        })
    }

    /// How a text begins for every item of the loop being played: its own
    /// words, and the values read from outside the loop, up to the first
    /// value that is the item's.
    /// How many pieces of a text the next item will be told in the same words.
    fn opening_of(&mut self, parts: &[Part]) -> usize {
        let same = parts.iter().take_while(|p| match p {
            Part::Lit(_) => true,
            Part::Expr(e) => self.same_for_items(e),
        });
        same.count()
    }

    fn snapshot(&self) -> Value {
        let mut m = serde_json::Map::new();
        for (k, v) in &self.globals {
            m.insert(k.clone(), v.clone());
        }
        for s in &self.scopes {
            for (k, v) in s {
                m.insert(k.clone(), v.clone());
            }
        }
        Value::Object(m)
    }

    fn emit(&mut self, addr: &str, path: &str, kind: &str, n: u32, data: Value) {
        self.emit_new(addr, path, kind, n, data);
    }

    /// Returns whether the event is new to this run. A resumed run walks past
    /// events it already holds: observers, hooks and handlers see each once.
    fn emit_new(&mut self, addr: &str, path: &str, kind: &str, n: u32, mut data: Value) -> bool {
        // What is over is read back as it was, and nothing is added to it.
        if self.aside_for.is_some() && !self.journal.with(|j| j.is_met(addr, kind, n)) {
            return false;
        }
        if let ("tool.called", Some(full)) = (kind, data["tool"].as_str()) {
            if let Some(whose) = self.account_here(full) {
                data["account"] = whose.into();
            }
        }
        let data = match self.unrecorded {
            true => crate::unrecorded::stripped(kind, data),
            false => data,
        };
        // Written and shown under the same lock: observers receive events in
        // the order of the journal, even with several writers.
        let observers = self.observers.clone();
        let moment = self.frozen.map(|_| self.clock());
        let event = self.journal.with(|j| {
            j.moment = moment;
            self.journal.counted(addr, kind, n);
            let ev = j.emit_event(addr, path, kind, n, data);
            if let Some(ev) = &ev {
                for o in observers
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .iter_mut()
                {
                    o(ev);
                }
            }
            ev
        });
        let new = event.is_some();
        if !new {
            self.journal.or_leave();
        }
        if let (Some(d), Some(ev)) = (self.debug.clone(), &event) {
            d.event(&self.here(addr, path, ""), ev);
        }
        if let (true, Some(o)) = (new, &self.orders) {
            o.wrote(self.skew_ms, || crate::crash::line(kind, path));
        }
        match &event {
            _ if self.in_hook => {}
            Some(ev) => self.hooks_on(ev),
            None => self.line_again(addr, kind, n),
        }
        new
    }

    /// The `on event` hooks that hold here, on this line of the record.
    fn hooks_on(&mut self, ev: &Value) {
        let of = |k: &str| ev[k].as_str().unwrap_or("");
        let (addr, path, kind) = (of("addr"), of("path"), of("kind"));
        let was = std::mem::replace(&mut self.trigger, key_of(&[of("k")]));
        for (i, h) in self.hooks.clone().into_iter().enumerate() {
            if let Hook::OnEvent(k, acts) = h {
                if k == kind {
                    // What was just made or written is told by the event:
                    // no name has it yet.
                    let data = &ev["data"];
                    let of = json!({
                        "output": data["output"],
                        "event": {"kind": kind, "path": path, "data": data},
                    });
                    self.actions(acts, addr, path, &format!("on event {k}"), &of, Some(i));
                }
            }
        }
        self.trigger = was;
    }

    /// What the message of a hook at the end of a workflow reads of it.
    fn what_ended_it(&self, end: &Value) -> HashMap<String, Value> {
        if end["status"].is_null() {
            return HashMap::new();
        }
        let why = end["reason"].as_str().unwrap_or("");
        let kind = match why {
            "" => "",
            _ => self.kind_of_failure(why),
        };
        let stopped = end["status"] == "cancelled";
        HashMap::from([
            ("failure".to_string(), json!(kind)),
            (failure::REASON.to_string(), json!(why)),
            (failure::STOPPED.to_string(), json!(stopped)),
        ])
    }

    /// Which of the hooks that hold here says this `on fail`.
    fn hook_of(&self, acts: &'a [Action]) -> Option<usize> {
        self.hooks.iter().rposition(|h| match h {
            Hook::OnFail(all, _) => all.as_ptr_range().contains(&acts.as_ptr()),
            _ => false,
        })
    }

    /// A workflow is called: it reads what it is given, `own`, and nothing of
    /// its caller's.
    fn goes_in(&mut self, own: HashMap<String, Value>) {
        let around = std::mem::replace(&mut self.scopes, vec![own]);
        self.callers.push((self.hooks.len(), Arc::new(around)));
        self.talks.push(self.talk.take());
    }

    fn comes_out(&mut self) {
        let (_, around) = self.callers.pop().expect("a workflow was called");
        self.talk = self.talks.pop().flatten();
        self.scopes = Arc::try_unwrap(around).unwrap_or_else(|a| (*a).clone());
    }

    /// `f`, played with the names of the workflow that says the hook `hook`.
    /// A gate of the program's `policy` is no workflow's: it reads what is there.
    fn in_names_of<T>(&mut self, hook: Option<usize>, f: impl FnOnce(&mut Self) -> T) -> T {
        let hook = hook.filter(|h| *h >= self.file.policy_gates.len());
        let of = hook.and_then(|h| self.callers.iter().find(|(held, _)| h < *held));
        let Some(names) = of.map(|(_, names)| (**names).clone()) else {
            return f(self);
        };
        let around = std::mem::replace(&mut self.scopes, names);
        let out = f(self);
        self.scopes = around;
        out
    }

    /// `hook`: which of the hooks that hold here it is, where the step is not
    /// its workflow's own.
    fn actions(
        &mut self,
        acts: &'a [Action],
        addr: &str,
        path: &str,
        origin: &str,
        end: &Value,
        hook: Option<usize>,
    ) {
        // What a failure's own hooks say reaches a person about it.
        if matches!(origin, "on error" | "timeout")
            && acts
                .iter()
                .any(|a| matches!(a, Action::Notify(..) | Action::Ask(..)))
        {
            self.heard();
        }
        let was = std::mem::replace(&mut self.in_hook, true);
        for a in acts {
            match a {
                Action::Log(name) => self.emit(
                    addr,
                    path,
                    "hook.fired",
                    self.trigger ^ key_of(&[origin, name]),
                    json!({"hook": origin, "log": name}),
                ),
                Action::Notify(role, msg) => {
                    // What it ended for, under the program's own names,
                    // which win.
                    let ended = self.what_ended_it(end);
                    let m = self.in_names_of(hook, |me| {
                        me.scopes.insert(0, ended);
                        let m = me.render(msg);
                        me.scopes.remove(0);
                        m
                    });
                    self.note(addr, path, role, &m);
                }
                Action::Emit(e) => {
                    let ended = self.what_ended_it(end);
                    let said = self.in_names_of(hook, |me| {
                        me.scopes.insert(0, ended);
                        let said = me.spoken(e);
                        me.scopes.remove(0);
                        said
                    });
                    let n = self.trigger ^ key_of(&[origin, &e.signal]);
                    let (a, p) = (format!("{addr}@{n:08x}"), format!("{path}/{}", e.signal));
                    let sent = said.and_then(|s| self.send_signal(&a, &p, &e.signal, s, None));
                    // The workflow ends as it did: a hook changes nothing of it.
                    if let Err(Stop::Failed(m)) = sent {
                        let of = format!("emit {}", e.signal);
                        self.emit(
                            addr,
                            path,
                            "handler.failed",
                            n,
                            json!({"handler": of, "reason": m}),
                        );
                    }
                }
                Action::Call(name) => {
                    let data = json!({"handler": name, "hook": origin, "status": end["status"], "reason": end["reason"]});
                    // Journal first: a handler runs at most once per run,
                    // even if the process dies right after it.
                    let n = self.trigger ^ key_of(&[origin, name]);
                    if self.emit_new(addr, path, "handler.called", n, data) {
                        // Where the handler is: held to the egress policy.
                        let fence =
                            crate::data_policy::Fence::new(self.file, None, self.host.live());
                        let _pin = match crate::egress::handler_url(self.file, name) {
                            Some(u) if crate::egress::said(self.file) => {
                                match fence.url(&format!("handler `{name}`"), &u) {
                                    Ok(pin) => pin,
                                    Err(r) => {
                                        self.emit(
                                            addr,
                                            path,
                                            "tool.denied",
                                            n,
                                            json!({"tool": format!("handler {name}"), "reason": r.reason, "why": r.why}),
                                        );
                                        self.emit(
                                            addr,
                                            path,
                                            "handler.failed",
                                            n,
                                            json!({"handler": name, "reason": format!("blocked by egress: {}", r.why)}),
                                        );
                                        continue;
                                    }
                                }
                            }
                            _ => None,
                        };
                        let call = Call {
                            handler: name.clone(),
                            hook: origin.to_string(),
                            addr: addr.to_string(),
                            path: path.to_string(),
                            status: end["status"].as_str().unwrap_or("running").to_string(),
                            reason: end["reason"].as_str().map(String::from),
                            output: end.get("output").cloned(),
                            event: end.get("event").cloned(),
                            scope: self.snapshot(),
                        };
                        self.journal.settle();
                        if let Err(m) = self.host.handler(&call) {
                            self.emit(
                                addr,
                                path,
                                "handler.failed",
                                n,
                                json!({"handler": name, "reason": m}),
                            );
                        }
                    }
                }
                _ => {}
            }
        }
        self.in_hook = was;
    }

    /// A person has now heard that this run is going wrong. Not every note
    /// or question is that: a question answered an hour ago, or a "this is
    /// done" sent on the way, says nothing of a failure that comes later.
    /// Found by a review: after any answered question, a failure that no
    /// task's own policy covered was told to nobody.
    fn heard(&self) {
        self.told.store(true, Ordering::SeqCst);
    }

    fn note(&mut self, addr: &str, path: &str, to: &str, message: &str) {
        if self.again && self.said_already(addr, to) {
            return;
        }
        self.emit(
            addr,
            path,
            "notify.sent",
            self.trigger ^ key_of(&[to, message]),
            json!({"to": to, "message": message}),
        );
    }

    /// The words of an `on fail`, once a task is out of attempts under it.
    /// `acts` may stand in a hook of a workflow outside an `isolated` loop:
    /// that workflow goes on, so they wait for its end.
    fn fail_words(
        &mut self,
        acts: &'a [Action],
        told: Option<&HashMap<String, Value>>,
        addr: &str,
        path: &str,
    ) {
        let of = self.hook_of(acts);
        let held = of.is_some_and(|h| self.apart.is_some_and(|n| h < n));
        for act in acts {
            let Action::Notify(role, msg) = act else {
                continue;
            };
            let message = self.in_names_of(of, |me| me.render_with(msg, told));
            if !held {
                self.note(addr, path, role, &message);
                self.heard();
            }
            if let Some(hook) = of {
                self.words.push(Word {
                    hook,
                    act: act as *const Action as usize,
                    step: addr.to_string(),
                    role: role.clone(),
                    message,
                    said: !held,
                });
            }
        }
    }

    /// A workflow ended: if it failed, what its `on fail` held back is said
    /// now, each of its notices once; otherwise it never was true.
    fn say_held(&mut self, hook: usize, failed: bool, addr: &str, path: &str) {
        let (mut own, rest): (Vec<Word>, Vec<Word>) = std::mem::take(&mut self.words)
            .into_iter()
            .partition(|w| w.hook >= hook);
        self.words = rest;
        if !failed {
            return;
        }
        // `1.9` before `1.10`: by their numbers, not as texts.
        own.sort_by_key(|w| -> Vec<u64> {
            w.step
                .split(|c: char| !c.is_ascii_digit())
                .filter_map(|n| n.parse().ok())
                .collect()
        });
        let mut done: Vec<usize> = own.iter().filter(|w| w.said).map(|w| w.act).collect();
        for w in own.iter().rev() {
            if !done.contains(&w.act) {
                done.push(w.act);
                self.note(addr, path, &w.role, &w.message);
                self.heard();
            }
        }
    }

    /// Whom a workflow tells what is for a person to see to: those who decide
    /// in it, or else whoever began the run.
    fn who_hears(&self) -> Vec<String> {
        let mut roles = self.decide.last().cloned().unwrap_or_default();
        if roles.is_empty() && !self.role.is_empty() {
            roles.push(self.role.clone());
        }
        roles
    }

    fn note_deciders(&mut self, addr: &str, path: &str, message: &str) {
        for role in self.decide.last().cloned().unwrap_or_default() {
            self.note(addr, path, &role, message);
            self.heard();
        }
    }

    fn around(&mut self, before: bool, target: Target, addr: &str, path: &str) {
        for (i, h) in self.hooks.clone().into_iter().enumerate() {
            match h {
                Hook::Before(t, acts) if before && *t == target => {
                    self.actions(acts, addr, path, "before", &Value::Null, Some(i))
                }
                Hook::After(t, acts) if !before && *t == target => {
                    self.actions(acts, addr, path, "after", &Value::Null, Some(i))
                }
                _ => {}
            }
        }
    }

    fn charge(&mut self, turns: i64, ms: i64) {
        for b in &self.budgets {
            let mut b = b.lock().unwrap();
            b.used += turns;
            b.used_ms += ms;
        }
    }

    /// Pays for the next model turn before it is taken, or says what is
    /// spent. Taken one budget at a time, so two items working side by side
    /// cannot both spend the last credit.
    fn reserve(&self, asked: &AgentDecl) -> Result<(), String> {
        // One till for the whole run: looking and paying are one gesture.
        let till = self.till.clone();
        let _till = crate::orders::gesture(&till, &self.orders);
        for b in &self.budgets {
            let b = b.lock().unwrap();
            if b.credits.is_some_and(|c| b.used + 1 > c) {
                return Err("the workflow's credits are spent".into());
            }
            let Some(most) = &b.cost else { continue };
            if b.used_micros >= most.micros {
                return Err(format!(
                    "the workflow's budget of {} {} is spent",
                    crate::spending::written(most.micros),
                    most.currency
                ));
            }
            // (One that a run was handed: `spending::check` knows the others.)
            let paid = asked.price.as_ref().map(|p| p.2.as_str());
            if paid != Some(most.currency.as_str()) {
                return Err(format!(
                    "agent `{}` has no `price` in {}: what it spends would escape the budget of the workflow",
                    asked.name, most.currency
                ));
            }
        }
        self.time_left()?;
        for b in &self.budgets {
            b.lock().unwrap().used += 1;
        }
        Ok(())
    }

    /// What a turn cost, once it is over.
    fn charge_money(&mut self, cost: &Value) {
        let Some(micros) = cost["micros"].as_i64() else {
            return;
        };
        for b in &self.budgets {
            let mut b = b.lock().unwrap();
            if b.cost
                .as_ref()
                .is_some_and(|c| cost["currency"] == c.currency)
            {
                b.used_micros += micros;
            }
        }
    }

    /// Whether the time of every budget around has something left: asked
    /// before each model turn, and before each `call`.
    fn time_left(&self) -> Result<(), &'static str> {
        let over = |b: &Arc<Mutex<Spend>>| {
            let b = b.lock().unwrap();
            b.ms.is_some_and(|m| b.used_ms >= m)
        };
        match self.budgets.iter().any(over) {
            true => Err("the workflow's time is spent"),
            false => Ok(()),
        }
    }

    /// Asks a human and stops this branch until the journal holds the answer.
    #[allow(clippy::too_many_arguments)]
    fn ask(
        &mut self,
        id: &str,
        addr: &str,
        path: &str,
        idx: u32,
        roles: &[String],
        message: &str,
        choices: &[&str],
        context: Value,
        timeout: Option<&str>,
    ) -> R<Value> {
        if let Some(a) = self.journal.answer(id, idx) {
            return Ok(a);
        }
        // A run told to stop asks nothing, and waits for no answer.
        self.stop_here()?;
        // The same question already put to a person, by another step: one
        // answer is every step's (a lapsed credential is asked after once).
        let asking = self.asking.clone();
        let _asking = crate::orders::gesture(&asking, &self.orders);
        let put = self.journal.with(|j| j.was_put(id, idx));
        if put
            && !self.journal.with(|j| {
                j.recorded(addr, "ask.waiting", key_of(&[id]).wrapping_add(idx))
                    .is_some()
            })
        {
            return Err(Stop::Waiting);
        }
        if self.no_sleep {
            let mut scope = self.snapshot();
            // The call it is about, where the run has nothing of that name.
            if let (Some(s), Some(args)) = (scope.as_object_mut(), context["args"].as_object()) {
                for (n, v) in args {
                    s.entry(n.clone()).or_insert_with(|| v.clone());
                }
            }
            self.host.asks(crate::testing::step_name(path), id, &scope);
        }
        self.emit(
            addr,
            path,
            "ask.waiting",
            key_of(&[id]).wrapping_add(idx),
            json!({"id": id, "n": idx, "roles": roles, "message": message, "choices": choices, "context": context,
                "timeout": timeout, "at": self.clock()}),
        );
        Err(Stop::Waiting)
    }

    // ---- workflows ----

    /// The amount a budget's `cost` says, or comes to.
    fn cost_of(&mut self, c: &crate::ast::Cost) -> Result<Limit, String> {
        let on = match &c.most {
            crate::ast::Most::Fixed { micros, currency } => {
                return Ok(Limit {
                    micros: *micros,
                    currency: currency.clone(),
                })
            }
            crate::ast::Most::Of(e) => e,
        };
        let m = crate::money::Money::read(&self.eval(on)?)?;
        match crate::spending::micros(&m).filter(|n| *n > 0) {
            Some(micros) => Ok(Limit {
                micros,
                currency: m.currency,
            }),
            None => Err(format!(
                "it comes to {} {}, and is an amount above zero",
                m.amount(),
                m.currency
            )),
        }
    }

    /// Runs a workflow whose scope the caller has already pushed, and whose
    /// shared notes are read.
    fn workflow_played(&mut self, wf: &'a Workflow, addr: &str, path: &str) -> R<Value> {
        let b = &wf.body;
        let facts = self.facts.take();
        let undone_after = std::mem::take(&mut self.undone_next);
        // Forked past: what it hands in was given, and it is not played.
        if let Some(v) = self.given_by_fork(addr) {
            return Ok(v);
        }
        let begun = self.began_n;
        // A workflow that had not begun when the run was told to stop does
        // not begin, and so has nothing to wind up.
        if self.journal.recorded(addr, "workflow.started", 0).is_none() {
            self.stop_here()?;
        }
        // Its agents first, each given what it takes from what the workflow
        // reads as it begins: nothing is under way if one cannot be.
        let mut named = vec![];
        for r in &b.agents {
            match self.bind_agent(r) {
                Ok(agent) => named.push(agent),
                Err(why) => {
                    let why = format!("`{}`: {why}", wf.name);
                    self.emit(addr, path, "workflow.failed", 0, json!({"reason": why}));
                    return Err(Stop::Failed(why));
                }
            }
        }
        // What it may spend, from its inputs.
        let own_budget = (b.budget.as_ref())
            .filter(|x| x.credits.is_some() || x.time.is_some() || x.cost.is_some());
        let cost = match own_budget.and_then(|x| x.cost.as_ref()) {
            None => None,
            Some(c) => match self.cost_of(c) {
                Ok(limit) => Some(limit),
                Err(why) => {
                    let why = format!("`{}`, `cost: {}`: {why}", wf.name, c.src);
                    self.emit(addr, path, "workflow.failed", 0, json!({"reason": why}));
                    return Err(Stop::Failed(why));
                }
            },
        };
        // Whoever its `on fail` hands a task up to with values of their own
        // is given them now, from what the workflow reads as it begins.
        let raised_len = self.raised.len();
        for h in &b.hooks {
            let Hook::OnFail(acts, _) = h else { continue };
            for act in acts {
                let Action::Escalate(r) = act else { continue };
                if r.handed || r.args.is_empty() {
                    continue;
                }
                match self.bind_agent(r) {
                    Ok(agent) => self.raised.push((r as *const AgentRef as usize, agent)),
                    Err(why) => {
                        self.raised.truncate(raised_len);
                        let why = format!("`{}`, `escalate to {}`: {why}", wf.name, r.name);
                        self.emit(addr, path, "workflow.failed", 0, json!({"reason": why}));
                        return Err(Stop::Failed(why));
                    }
                }
            }
        }
        let bound_len = self.bound.len();
        let hooks_len = self.hooks.len();
        self.hooks.extend(b.hooks.iter());
        self.autonomy
            .push(b.autonomy.unwrap_or(*self.autonomy.last().unwrap()));
        let decide = match &b.access {
            Some(a) if !a.decide.is_empty() => a.decide.clone(),
            _ => self.decide.last().cloned().unwrap_or_default(),
        };
        self.decide.push(decide);
        self.flows.push(wf.name.clone());
        let accesses = self.accesses.len();
        self.accesses.extend(wf.body.access.as_ref());
        if let Some(x) = own_budget {
            // What the run already spent under this workflow, in this process
            // or an earlier one, is spent: the count starts from the journal.
            let of = cost.as_ref().map_or("", |c| c.currency.as_str());
            let (used, used_ms, used_micros) = self.journal.with(|j| j.spent_under(addr, of));
            self.budgets.push(Arc::new(Mutex::new(Spend {
                credits: x.credits,
                ms: x.time.as_deref().and_then(expr::duration_ms),
                cost,
                used,
                used_ms,
                used_micros,
            })));
        }
        if let Some(first) = named.first() {
            self.agents.push(first.clone());
        }
        let values_len = self.bound_values.len();
        self.bound_values
            .extend(named.iter().map(|b| (b.agent.name.clone(), b.value())));
        self.bound.extend(named);
        let own_system = match &b.system {
            Some(parts) => {
                let s = self.text_of(parts, &format!("the `system` of workflow `{}`", wf.name));
                self.system.push(s);
                true
            }
            None => false,
        };

        let mut said = json!({"label": b.label, "frame": wf.frame});
        // What it was given, for whoever reads the run or its trace. (What the
        // run was given is on record with the run, whole.)
        if addr.contains('.') && !wf.params.is_empty() {
            let its = |n: &str| self.scopes.iter().rev().find_map(|s| s.get(n));
            let given = wf
                .params
                .iter()
                .filter_map(|p| Some((p.name.clone(), its(&p.name)?)));
            let given = given.map(|(n, v)| (n, crate::journal::brief(v)));
            said["given"] = Value::Object(given.collect());
        }
        // What the call of it says, before what it says of itself. (What the
        // workflow of the run says is on record with the run.)
        let mut facts = facts.map(|f| *f).unwrap_or_default();
        if addr.contains('.') {
            for (k, v) in &b.marks.metadata {
                facts.entry(k.clone()).or_insert_with(|| v.clone());
            }
        }
        if !facts.is_empty() {
            said["metadata"] = Value::Object(facts);
        }
        self.emit(addr, path, "workflow.started", 0, said);
        self.around(true, Target::Workflow, addr, path);
        let depth = self.frames.len();
        if self.debug.is_some() {
            self.frames.push(Frame {
                name: format!("workflow {}", wf.name),
                step: None,
                line: wf.line,
                addr: addr.to_string(),
            });
        }
        // Stopped in an earlier play, it is over, whatever stopped it then:
        // what is on record is read back, for the notes it left, nothing is
        // added, and it ends as it did.
        let stopped = self.journal.recorded(addr, "workflow.cancelled", 0);
        let stopped = stopped.map(|e| e["data"].clone());
        let around = self.aside_for.clone();
        if let Some(d) = &stopped {
            self.aside_for = Some(d["reason"].as_str().unwrap_or("").to_string());
        }
        let played = match self.undone(addr, 0) {
            Some(why) => Err(why),
            None => match self.ask_early(&b.steps, addr, path) {
                Ok(()) => self.steps(&b.steps, addr, path, ""),
                Err(stop) => Err(stop),
            },
        };
        self.aside_for = around;
        let played = match &stopped {
            Some(_) => Err(Stop::Cancelled),
            None => played,
        };
        let result = played.and_then(|flow| {
            let over = self.journal.recorded(addr, "workflow.done", 0).is_some();
            // Told to stop during its last step: the run has not ended, and
            // stops as it would have before any other. So does a workflow it
            // plays that says how it is wound up. One that does not has ended,
            // and one with an `undo` after its `run`, which puts it all right.
            let on_cancel = |h: &Hook| matches!(h, Hook::OnCancel(_));
            let says = undo::any(&b.steps) || b.hooks.iter().any(on_cancel);
            let winds = addr == "1" || says && !undone_after;
            if winds && !over && self.whole.is_none() && self.halted().is_some() {
                return Err(Stop::Cancelled);
            }
            // Paused during its last step: it ends once it goes on.
            let pauses = addr == "1" && self.held_back() && !crate::serve_ops::no_new_step();
            if !over && pauses {
                return Err(Stop::Waiting);
            }
            let v = match flow {
                Flow::Return(v) => v,
                Flow::Again(next) => {
                    self.goes_on(addr, path, *next)?;
                    return Ok(Value::Null);
                }
                // A `break` or a `continue` stands inside a loop of its own
                // workflow, and a `go to` in one of its stages (the compiler
                // sees to it): none ever reaches here.
                Flow::Next | Flow::Break | Flow::Continue | Flow::Go(_) => {
                    let name = wf.out_name.as_deref().unwrap_or("");
                    self.scopes
                        .last()
                        .and_then(|s| s.get(name))
                        .cloned()
                        .unwrap_or(Value::Null)
                }
            };
            // What a person said it hands in when the run was forked.
            let mut v = self.handed_by_fork(addr).unwrap_or(v);
            expr::fit(&mut v, &wf.out_type, self.file)
                .map_err(|m| Stop::Failed(format!("`{}` returned the wrong type: {m}", wf.name)))?;
            match over || !winds || self.closes_branch(addr) {
                true => Ok(v),
                false => Err(Stop::Cancelled),
            }
        });
        let of = undo::Over {
            addr,
            path,
            idx: "",
            seq: 0,
            what: None,
            why: None,
        };
        let result = self.wind_back(&b.steps, &of, result);
        self.frames.truncate(depth);
        match &result {
            Ok(v) => {
                self.around(false, Target::Workflow, addr, path);
                let mut said = json!({"def": wf.def});
                if addr.contains('.') {
                    said["gave"] = crate::journal::brief(v);
                }
                self.emit(addr, path, "workflow.done", 0, said);
            }
            Err(Stop::Failed(m)) => {
                self.began_at(m, begun, path, wf.line);
                let mut d = self.failed_with(m);
                self.gives_back(m, &mut d);
                self.emit(addr, path, "workflow.failed", 0, d)
            }
            Err(Stop::Waiting) => {}
            Err(Stop::Cancelled) => {}
        }
        self.say_held(
            hooks_len,
            matches!(result, Err(Stop::Failed(_))),
            addr,
            path,
        );
        // A workflow that only waits has not ended: neither hook fires yet.
        let end = match &result {
            Ok(v) => Some(json!({"status": "done", "output": v})),
            Err(Stop::Failed(m)) => Some(json!({"status": "failed", "reason": m})),
            Err(Stop::Waiting) => None,
            Err(Stop::Cancelled) => {
                let mut who = self.halted().unwrap_or_default();
                if let Some(d) = &stopped {
                    let of = |k: &str| d[k].as_str().unwrap_or("").to_string();
                    (who.by, who.reason) = (of("by"), of("reason"));
                }
                self.emit(
                    addr,
                    path,
                    "workflow.cancelled",
                    0,
                    json!({"by": who.by, "reason": who.reason}),
                );
                // Another run goes on in its place: what it is about is not
                // over, and neither hook fires here.
                (who.next.is_none())
                    .then(|| json!({"status": "cancelled", "reason": who.reason, "by": who.by}))
            }
        };
        // What the hooks of a workflow told to stop do is done: they are
        // how it is wound up. Only they: what stands beside this workflow
        // is still told to stop.
        let was_winding = (self.winding, self.at_once);
        if matches!(result, Err(Stop::Cancelled)) {
            (self.winding, self.at_once) = (true, true);
        }
        if let Some(end) = end {
            for h in &b.hooks {
                if let Hook::OnError(acts) = h {
                    if end["status"] == "failed" {
                        self.actions(acts, addr, path, "on error", &end, None);
                    }
                }
            }
            for h in &b.hooks {
                if let Hook::OnCancel(acts) = h {
                    if end["status"] == "cancelled" {
                        self.actions(acts, addr, path, "on cancel", &end, None);
                    }
                }
            }
            for h in &b.hooks {
                if let Hook::OnFinalize(acts) = h {
                    self.actions(acts, addr, path, "on finalize", &end, None);
                }
            }
        }
        (self.winding, self.at_once) = was_winding;
        if own_system {
            self.system.pop();
        }
        if !b.agents.is_empty() {
            self.agents.pop();
        }
        self.bound.truncate(bound_len);
        self.bound_values.truncate(values_len);
        self.raised.truncate(raised_len);

        self.hooks.truncate(hooks_len);
        self.autonomy.pop();
        self.decide.pop();
        self.flows.pop();
        self.accesses.truncate(accesses);
        if own_budget.is_some() {
            self.budgets.pop();
        }
        // Read back where nobody tells it to stop now. What stopped it then
        // (one beside it failed, a loop tripped) comes again, and winds up
        // what waits: until then it waits, as it did.
        match (&stopped, &self.aside_for) {
            (Some(_), Some(why)) => Err(Stop::Failed(why.clone())),
            (Some(_), None) if addr != "1" && self.halted().is_none() => Err(Stop::Waiting),
            _ => result,
        }
    }

    fn steps(&mut self, steps: &'a [Step], addr: &str, path: &str, idx: &str) -> R<Flow> {
        // However these steps end, what stands around them is as it was.
        let apart = self.apart;
        if let Some(i) = self.coming_at(steps) {
            let r = self.steps_coming(i, steps, addr, path, idx);
            self.apart = apart;
            return r;
        }
        let r = match self.debug.clone() {
            None => self.steps_played(steps, addr, path, idx),
            Some(d) => self.steps_debugged(&*d, steps, addr, path, idx),
        };
        self.apart = apart;
        r
    }

    /// The same, one step at a time, with the debugger told before and
    /// after each. A block entered from a step is a level of its own.
    fn steps_debugged(
        &mut self,
        d: &dyn Debugger,
        steps: &'a [Step],
        addr: &str,
        path: &str,
        idx: &str,
    ) -> R<Flow> {
        let depth = self.frames.len();
        if let Some(Frame {
            step: Some(step), ..
        }) = self.frames.last()
        {
            let name = if idx.is_empty() {
                step.clone()
            } else {
                format!("{step} {idx}")
            };
            self.frames.push(Frame {
                name,
                step: None,
                line: 0,
                addr: addr.to_string(),
            });
        }
        let mut out = Ok(Flow::Next);
        for s in steps {
            // Steps in order inside a `parallel` are not a step themselves.
            if matches!(s, Step::Seq(_)) {
                out = self.steps_played(std::slice::from_ref(s), addr, path, idx);
            } else {
                if let Some(f) = self.frames.last_mut() {
                    f.step = Some(s.label());
                    f.line = s.line();
                }
                d.before_step(&self.here(addr, path, idx));
                out = self.steps_played(std::slice::from_ref(s), addr, path, idx);
                if out.is_ok() {
                    d.after_step(&self.here(addr, path, idx));
                }
            }
            if !matches!(out, Ok(Flow::Next)) {
                break;
            }
        }
        self.frames.truncate(depth);
        out
    }

    /// What branches wrote in the notes is what the steps after them read,
    /// however the branches ended.
    fn steps_played(&mut self, steps: &'a [Step], addr: &str, path: &str, idx: &str) -> R<Flow> {
        if self.file.asked.is_empty() {
            return self.steps_noted(steps, addr, path, idx);
        }
        // What the agents of its tasks did is there for the steps that
        // follow each step.
        for s in steps {
            let out = self.steps_noted(std::slice::from_ref(s), addr, path, idx)?;
            for one in crate::work::tasks_of(s) {
                if self.file.asked.contains(one.name) {
                    let at = format!("{addr}.{}{idx}{}", one.num, one.way);
                    let mut did = self.journal.with(|j| match one.asked {
                        true => crate::work::answer(j, &at),
                        false => crate::work::of(j, &at),
                    });
                    // A result kept from an earlier run may be a person's.
                    if did["by"]
                        .as_str()
                        .is_some_and(|a| self.file.agent(a).is_none())
                    {
                        did["by"] = Value::Null;
                    }
                    self.bind(&expr::work_key(one.name), did);
                }
            }
            if !matches!(out, Flow::Next) {
                return Ok(out);
            }
        }
        Ok(Flow::Next)
    }

    fn steps_noted(&mut self, steps: &'a [Step], addr: &str, path: &str, idx: &str) -> R<Flow> {
        let mut rest = steps;
        if self.reads_notes() {
            while let Some(i) = rest.iter().position(Step::parts) {
                match self.steps_walked(&rest[..i], addr, path, idx)? {
                    Flow::Next => {}
                    flow => return Ok(flow),
                }
                let parted = &rest[i..=i];
                let out = self.steps_walked(parted, addr, path, idx);
                let places = crate::race::Places::under(parted, addr, idx);
                self.notes_left(places.begin(), |a| places.has(a));
                match out? {
                    Flow::Next => {}
                    flow => return Ok(flow),
                }
                rest = &rest[i + 1..];
            }
        }
        self.steps_walked(rest, addr, path, idx)
    }

    fn steps_walked(&mut self, steps: &'a [Step], addr: &str, path: &str, idx: &str) -> R<Flow> {
        // The step being played, and how many failures had begun before it.
        let mut now = (0, self.began_n);
        let r = self.steps_one_by_one(steps, addr, path, idx, &mut now);
        if let Err(Stop::Failed(why)) = &r {
            self.began_in(why, &steps[now.0], now.1, path, idx);
        }
        r
    }

    fn steps_one_by_one(
        &mut self,
        steps: &'a [Step],
        addr: &str,
        path: &str,
        idx: &str,
        now: &mut (usize, u32),
    ) -> R<Flow> {
        for (i, s) in steps.iter().enumerate() {
            *now = (i, self.began_n);
            // What ran beside this branch may have posted since.
            self.refresh_figures();
            self.figures_read(s, addr, path, idx);
            self.hooks_again(s, addr, idx);
            match s {
                Step::Keep(k) => self.keep_step(k, addr, path, idx)?,
                Step::Made(u) => self.made_step(u, addr, path, idx)?,
                Step::Undo(u) => self.undo_step(u, addr, path, idx),
                Step::Hold(h) if h.whole => match self.whole_step(h, addr, path, idx)? {
                    Flow::Next => {}
                    flow => return Ok(flow),
                },
                Step::Hold(h) => match self.hold_named(h, addr, path, idx)? {
                    Flow::Next => {}
                    flow => return Ok(flow),
                },
                Step::Stop(s) => self.stop_step(s, addr, path, idx)?,
                Step::Post(po) => {
                    let metric = self
                        .file
                        .metric(&po.metric)
                        .expect("checked at compile time");
                    let a = format!("{addr}.{}{idx}", po.num);
                    let p = format!("{path}/{}{idx}", po.metric);
                    if self.journal.recorded(&a, "metric.posted", 0).is_none() {
                        self.stop_here()?;
                        let mut v = self.ev(&po.value)?;
                        expr::fit(&mut v, &metric.ty, self.file)
                            .map_err(|m| Stop::Failed(format!("`post {}`: {m}", po.metric)))?;
                        let board = self.board.clone().expect("set when the run began");
                        // Named by the run and the step: posted once, whatever is played again.
                        let now = board
                            .post(
                                &format!("{}:{a}", self.run_id),
                                &po.metric,
                                po.add,
                                &v,
                                &metric.start,
                            )
                            .map_err(|m| Stop::Failed(format!("`post {}`: {m}", po.metric)))?;
                        self.emit(
                            &a,
                            &p,
                            "metric.posted",
                            0,
                            json!({"metric": po.metric, "add": po.add, "value": v, "now": now, "def": po.def}),
                        );
                        self.wrote(&a, &p, crate::when::Wrote::Figure(&po.metric))?;
                    }
                    self.refresh_figures();
                }
                Step::Let(name, e, _, ty) => {
                    let mut v = match self.let_by_fork(name, addr, idx) {
                        Some(v) => v,
                        None => self.ev(e)?,
                    };
                    // Said to be of a type: held to it here.
                    if let Some(t) = ty {
                        expr::fit(&mut v, t, self.file).map_err(|m| {
                            Stop::Failed(format!("`{name}` is not {}: {m}", expr::type_name(t)))
                        })?;
                    }
                    match crate::accounts::set_of_key(name) {
                        Some(set) => self.acts_for(set, v.as_str().unwrap_or("")),
                        None => self.bind(name, v),
                    }
                }
                Step::Call(c) => self.call_step(c, addr, path, idx)?,
                Step::Fail(x) => return Err(self.step_fails(x, addr, path, idx)),
                Step::Say(say) => {
                    let a = format!("{addr}.{}{idx}", say.num);
                    // Said once: a run played again does not repeat itself.
                    if self.journal.recorded(&a, say.event(), 0).is_none() {
                        self.stop_here()?;
                        let word = say.word();
                        let data = self.told_by(say).map_err(Stop::Failed)?;
                        self.emit(&a, &format!("{path}/{word}{idx}"), say.event(), 0, data);
                    }
                    if say.talks {
                        let p = format!("{path}/{}{idx}", say.word());
                        self.said_by_step(&a, &p, say.event())?;
                    }
                }
                Step::Wait(w) => {
                    let a = format!("{addr}.{}{idx}", w.num);
                    let p = format!("{path}/wait{idx}");
                    if self.journal.recorded(&a, "wait.done", 0).is_none() {
                        self.stop_here()?;
                        // What it is worked out from is asked once: a run
                        // played again waits for the moment it wrote down.
                        let begun = self.journal.recorded(&a, "wait.started", 0);
                        let fresh = begun.is_none();
                        let (long, said) = match begun {
                            Some(e) => (
                                e["data"]["until"]
                                    .as_u64()
                                    .unwrap_or(0)
                                    .saturating_sub(e["ts"].as_u64().unwrap_or(0)),
                                String::new(),
                            ),
                            None => self.nap(w)?,
                        };
                        // Past an hour no process is kept asleep: the run is
                        // parked, with the moment it goes on on record.
                        // In a test, so is a wait that races: `later` is
                        // what says whether its moment came first.
                        // And past a few seconds where whoever plays this run
                        // comes back to it: a place is for a run at work.
                        let parked = !self.at_once
                            && (long > 3_600_000
                                || ((self.racing || self.timed) && self.no_sleep)
                                || self.leaves(long));
                        // The moment it ends is written down when it begins:
                        // a run killed while it waits waits only what is left.
                        let mut d = json!({"for": said, "until": self.clock() + long, "def": w.def, "parked": parked});
                        if w.limit {
                            d["limit"] = json!(true);
                        }
                        self.emit(&a, &p, "wait.started", 0, d);
                        let until = self
                            .journal
                            .recorded(&a, "wait.started", 0)
                            .and_then(|e| e["data"]["until"].as_u64())
                            .unwrap_or(0);
                        let left = until.saturating_sub(self.clock());
                        if parked && left > 0 {
                            return Err(Stop::Waiting);
                        }
                        if !self.no_sleep {
                            // In short stretches, saying each time that the
                            // run is still being played.
                            // And looking, each half second, whether it
                            // was told to stop: a wait is let go of at once.
                            let mut left = match self.at_once {
                                true => left,
                                false => left.min(3_600_000),
                            };
                            let mut since_beat = 0;
                            while left > 0 {
                                let nap = left.min(500);
                                self.rest(nap);
                                left -= nap;
                                since_beat += nap;
                                if since_beat >= 30_000 || left == 0 {
                                    since_beat = 0;
                                    self.journal.beat();
                                }
                                self.stop_here()?;
                            }
                        } else {
                            // Slept through in a test: its clock moves on, by
                            // the whole of it (what the test itself took is
                            // no part of the time it plays).
                            self.skew_ms += if fresh { long } else { left };
                            // A loop that waits for what never comes has no
                            // end where a wait takes no time.
                            self.naps += 1;
                            if self.naps > MOST_NAPS {
                                return Err(self.test_over(format!(
                                    "slept through {MOST_NAPS} waits and the run is not over: what it waits for does not come. A run it begins goes on until the test says how it ends (`given job(\"id\") done after 3s returns ...`), and `repeat up to 100 until ...` ends by itself"
                                )));
                            }
                        }
                        self.emit(&a, &p, "wait.done", 0, json!({"def": w.def}));
                    }
                }
                Step::Emit(em) => {
                    let a = format!("{addr}.{}{idx}", em.num);
                    let p = format!("{path}/{}{idx}", em.signal);
                    let is_said = self.journal.recorded(&a, "signal.emitted", 0).is_some();
                    if is_said && (em.sent.is_none() || self.seen_off(&a)?) {
                        continue;
                    }
                    self.stop_here()?;
                    let buses = match em.sent {
                        Some(_) => self.buses_for(&em.signal)?,
                        None => vec![],
                    };
                    if !is_said {
                        let said = self.spoken(em)?;
                        if self.gathers() {
                            self.would_say(&em.signal, &said)?;
                            continue;
                        }
                        self.send_signal(&a, &p, &em.signal, said, Some(em.def))?;
                    }
                    if em.sent.is_some() {
                        self.see_off(em, buses, (&a, &p))?;
                    }
                }
                Step::WaitSignal(w) => {
                    let a = format!("{addr}.{}{idx}", w.num);
                    let p = format!("{path}/{}{idx}", w.called());
                    let (within_ms, long) = self.heard_for(w, &a)?;
                    if !w.and.is_empty() {
                        self.wait_for_each(w, &a, &p, within_ms, &long)?;
                        continue;
                    }
                    let got = self.await_signal(
                        &a,
                        &p,
                        0,
                        &SigWait {
                            again: false,
                            signal: Some(&w.signal),
                            bind: &w.out_name,
                            cond: w.cond.as_ref(),
                            within_ms,
                            for_text: &long,
                            def: w.def,
                            follow: false,
                            fresh: w.fresh,
                        },
                    )?;
                    if got.is_none() && w.open {
                        let why = format!("no signal `{}` came in {}", w.signal, w.timeout);
                        return Err(Stop::Failed(failure::coded(failure::TIMED_OUT, why)));
                    }
                    let (v, with) = got.unwrap_or_default();
                    self.bind(&w.out_name, v);
                    self.bind(&crate::attributes::key(&w.out_name), with);
                }
                Step::WaitHeld(w) => self.wait_held(w, addr, path, idx)?,
                Step::Follow(f) => self.follow(f, addr, path, idx)?,
                Step::Watch(w) => self.watch(w, addr, path, idx)?,
                Step::Task(t) => self.task(t, addr, path, idx)?,
                Step::Workflow(w) => {
                    let a = format!("{addr}.{}{idx}", w.num);
                    let p = format!("{path}/{}{idx}", w.name);
                    // What it is given is read where it stands, as it
                    // begins, and held to what it says it takes.
                    let mut own = HashMap::new();
                    for input in &w.params {
                        let Some(d) = &input.default else { continue };
                        let mut v = self.ev(d)?;
                        expr::fit(&mut v, &input.ty, self.file).map_err(|m| {
                            Stop::Failed(format!("`{}`, `{}`: {m}", w.name, input.name))
                        })?;
                        own.insert(input.name.clone(), v);
                    }
                    self.scopes.push(own);
                    self.undone_next = w.undone;
                    let r = match self.nested_unmet(w, &a) {
                        Ok(None) => self.workflow(w, &a, &p),
                        Ok(Some(m)) => Err(Stop::Failed(format!("`{}`: {m}", w.name))),
                        Err(stop) => Err(stop),
                    };
                    self.undone_next = false;
                    self.scopes.pop();
                    let v = r?;
                    if let Some(n) = &w.out_name {
                        self.bind(n, v);
                    }
                }
                Step::Run(r) if r.background => {
                    let target = self
                        .file
                        .workflow(&r.target)
                        .expect("checked at compile time");
                    let a = format!("{addr}.{}{idx}", r.num);
                    let p = format!("{path}/{}{idx}", target.name);
                    // Begun once: a run played again from its journal does
                    // not begin its children again.
                    let begun = self.journal.recorded(&a, "run.spawned", 0);
                    if let Some(ev) = begun.filter(|_| !r.again) {
                        self.bind(&r.out_name, ev["data"]["child"].clone());
                        continue;
                    }
                    self.stop_here()?;
                    let line = self.line();
                    if !r.again {
                        crate::deep::may(target, path, &line)
                            .map_err(|m| Stop::Failed(format!("`spawn {}`: {m}", r.target)))?;
                    }
                    let mut inputs = serde_json::Map::new();
                    for (i, (e, param)) in r.args.iter().zip(&target.params).enumerate() {
                        let mut v = match param.ty {
                            Type::Agent => self
                                .agent_value(e, r.agents.get(i).and_then(|x| x.as_ref()))
                                .map_err(|m| {
                                    Stop::Failed(format!(
                                        "`spawn {}`, `{}`: {m}",
                                        r.target, param.name
                                    ))
                                })?,
                            _ => self.ev(e)?,
                        };
                        expr::fit(&mut v, &param.ty, self.file).map_err(|m| {
                            Stop::Failed(format!("`spawn {}`, `{}`: {m}", r.target, param.name))
                        })?;
                        inputs.insert(param.name.clone(), v);
                    }
                    if let Some(m) = self.not_met(target, inputs.clone())? {
                        return Err(Stop::Failed(match r.again {
                            true => format!("`begin again`: {m}"),
                            false => format!("`spawn {}`: {m}", r.target),
                        }));
                    }
                    let place: String = a
                        .chars()
                        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                        .collect();
                    if r.again {
                        // Begun once this one is out of all it stands in:
                        // the locks it holds are free for the next.
                        return Ok(Flow::Again(Box::new(Spawn {
                            id: String::new(),
                            workflow: target.name.clone(),
                            inputs: Value::Object(inputs),
                            context: self.context_given(),
                            role: self.role.clone(),
                            origin: json!({ "step": a }),
                        })));
                    }
                    let mut origin =
                        self.in_its_day(json!({"run": self.run_id, "step": a, "spawn": true}));
                    if crate::attributes::hands_on(self.file) {
                        origin["trail"] = self.trail_here();
                    }
                    if let Some(line) = crate::deep::line(self.file, path, &line) {
                        origin["line"] = line;
                    }
                    let mut req = Spawn {
                        id: format!("{}-{place}", self.run_id),
                        workflow: target.name.clone(),
                        inputs: Value::Object(inputs),
                        context: self.context_given(),
                        role: self.role.clone(),
                        origin,
                    };
                    let of = self.one_of_next(target, &req.inputs, &req.id);
                    let of = self
                        .engines(of)
                        .map_err(|m| Stop::Failed(format!("`spawn {}`: {m}", r.target)))?;
                    if let others::Of::Lives(run) = of {
                        self.emit(
                            &a,
                            &p,
                            "run.spawned",
                            0,
                            json!({"workflow": req.workflow, "inputs": req.inputs, "child": run, "lives": true}),
                        );
                        self.bind(&r.out_name, Value::String(run));
                        continue;
                    }
                    if let others::Of::New(run) = &of {
                        req.id = run.clone();
                    }
                    let begun = match &self.spawner {
                        Some(begin) => begin(&req),
                        None => Err("nothing here can begin a background run".to_string()),
                    };
                    if let Err(m) = self.engines(begun) {
                        if let others::Of::Free(Some(place)) = of {
                            place.leave(&req.id);
                        }
                        return Err(Stop::Failed(format!("`spawn {}`: {m}", r.target)));
                    }
                    self.emit(
                        &a,
                        &p,
                        "run.spawned",
                        0,
                        json!({"workflow": req.workflow, "inputs": req.inputs, "child": req.id}),
                    );
                    self.bind(&r.out_name, Value::String(req.id));
                }
                Step::Run(r) => {
                    let target = self
                        .file
                        .workflow(&r.target)
                        .expect("checked at compile time");
                    crate::deep::may(target, path, &self.line()).map_err(Stop::Failed)?;
                    let mut scope = HashMap::new();
                    for (i, p) in target.params.iter().enumerate() {
                        let named = r.agents.get(i).and_then(|x| x.as_ref());
                        let mut v = match (r.args.get(i).or(p.default.as_ref()), &p.ty) {
                            // An agent handed over: the one named here, with
                            // what it is given here.
                            (Some(e), Type::Agent) => self.agent_value(e, named).map_err(|m| {
                                Stop::Failed(format!("`run {}`, `{}`: {m}", r.target, p.name))
                            })?,
                            (Some(e), _) => self.ev(e)?,
                            (None, _) => Value::Null,
                        };
                        expr::fit(&mut v, &p.ty, self.file).map_err(|m| {
                            Stop::Failed(format!("`run {}`, `{}`: {m}", r.target, p.name))
                        })?;
                        scope.insert(p.name.clone(), v);
                    }
                    let given = scope.iter().map(|(k, v)| (k.clone(), v.clone()));
                    if let Some(m) = self.not_met(target, given.collect())? {
                        return Err(Stop::Failed(format!("`run {}`: {m}", r.target)));
                    }
                    let a = format!("{addr}.{}{idx}", r.num);
                    let p = format!("{path}/{}{idx}", target.name);
                    let around_it = self.whom.len();
                    for (role, people) in &r.whom {
                        let who = self.asked_of(role, people);
                        let who =
                            who.map_err(|m| Stop::Failed(format!("`run {}`: {m}", r.target)))?;
                        self.whom.push((role.clone(), who));
                    }
                    // A workflow run by name sees its arguments, not its caller's scope.
                    if crate::attributes::hands_on(self.file) {
                        scope.insert(crate::attributes::AROUND.into(), self.trail_here());
                    }
                    self.goes_in(scope);
                    // Called for an item, all it is given is that item's.
                    let around = self.item_at;
                    self.item_at = around.map(|_| 0);
                    // Nor is it told of the loops it stands in, where the
                    // round's own tasks are not.
                    let quiet =
                        (self.round_measures.iter()).any(|names| names.contains(&r.out_name));
                    let loops = quiet.then(|| {
                        let told = (0..self.rounds.len())
                            .filter(|i| !self.round_measures[*i].contains(&r.out_name));
                        let told: Vec<usize> = told.collect();
                        let of = |i: &usize| {
                            let names = self.round_reads[*i].clone();
                            (
                                self.rounds[*i].clone(),
                                names,
                                self.round_measures[*i].clone(),
                            )
                        };
                        let (rounds, (reads, measures)): (Vec<_>, (Vec<_>, Vec<_>)) =
                            told.iter().map(of).map(|(a, b, c)| (a, (b, c))).unzip();
                        (
                            std::mem::replace(&mut self.rounds, rounds),
                            std::mem::replace(&mut self.round_reads, reads),
                            std::mem::replace(&mut self.round_measures, measures),
                        )
                    });
                    self.facts = r.metadata.clone();
                    self.undone_next = r.undone;
                    let res = self.workflow(target, &a, &p);
                    self.undone_next = false;
                    self.whom.truncate(around_it);
                    if let Some(of) = loops {
                        (self.rounds, self.round_reads, self.round_measures) = of;
                    }
                    self.comes_out();
                    self.item_at = around;
                    let v = res?;
                    self.bind(&r.out_name, v);
                }
                Step::Ask(a) => self.ask_step(a, addr, path, idx)?,
                Step::Listen(l) => match self.listen(l, addr, path, idx)? {
                    Flow::Next => {}
                    flow => return Ok(flow),
                },
                Step::Stages(g) => match self.stages(g, addr, path, idx)? {
                    Flow::Next => {}
                    flow => return Ok(flow),
                },
                Step::Race(r) => match self.race_step(r, addr, path, idx)? {
                    Flow::Next => {}
                    flow => return Ok(flow),
                },
                Step::Branches(b) => match self.branches_step(b, addr, path, idx)? {
                    Flow::Next => {}
                    flow => return Ok(flow),
                },
                Step::Noted(x) => {
                    let (a, said) = (x.at(addr, idx), x.said(addr, idx));
                    self.emit(&a, &format!("{path}/metadata{idx}"), "step.marked", 0, said);
                }
                Step::Seq(list) => match self.steps(list, addr, path, idx)? {
                    Flow::Next => {}
                    flow => return Ok(flow),
                },
                Step::Parallel(list, _) => {
                    // Which step of the block an address belongs to.
                    let places: Vec<crate::race::Places> = (list.iter())
                        .map(|s| crate::race::Places::under(std::slice::from_ref(s), addr, idx))
                        .collect();
                    let sides = self.sides(&places);
                    let depth = self.sides.len();
                    let mut forks: Vec<Box<dyn Host + '_>> = vec![];
                    for _ in 0..list.len() {
                        match self.host.fork() {
                            Some(h) => forks.push(h),
                            None => {
                                forks.clear();
                                break;
                            }
                        }
                    }
                    // What each step produced, in the order written.
                    // (With where it began, of one that failed.)
                    type Made = (R<Flow>, HashMap<String, Value>, Option<Box<began::Began>>);
                    let mut made: Vec<Made> = vec![];
                    // Those that wait, to be wound up if another fails.
                    let mut waits: Vec<(usize, Walk)> = vec![];
                    if !forks.is_empty() {
                        let slots: Vec<Mutex<Option<Made>>> =
                            list.iter().map(|_| Mutex::new(None)).collect();
                        let beside = self.beside || list.len() > 1;
                        // The first to fail has failed the block: the others
                        // are told to stop, as the ways a race left are.
                        // What they would hand in is for nobody.
                        // In a test they go on to where they end or wait:
                        // how far each had got is no matter of which thread
                        // was the quicker, and the test sees the same each
                        // time it is played.
                        let stops = !self.no_sleep;
                        let over = crate::host::Finish::default();
                        // One that waits is looked at again while another is
                        // at work: what it waits for may come before that one
                        // has ended (`src/runtime/looks.rs`).
                        let lane = |a: &str| places.iter().position(|p| p.has(a));
                        let stop = AtomicBool::new(false);
                        let looks = looks::Looks::new(stops, list.len(), &stop);
                        let ends: Mutex<Vec<(u64, Vec<Word>)>> = Mutex::new(vec![]);
                        let seeds: Vec<Runtime> =
                            forks.iter().map(|_| self.worker(race::nobody())).collect();
                        let orders = self.orders.clone();
                        let turns = (orders.as_deref())
                            .map(|o| (o, o.open(seeds.len(), self.skew_ms, false)));
                        std::thread::scope(|sc| {
                            let hosts = forks.iter_mut();
                            for (i, (seed, host)) in seeds.into_iter().zip(hosts).enumerate() {
                                let (slots, over, looks, lane, stop, ends) =
                                    (&slots, &over, &looks, &lane, &stop, &ends);
                                let sides = &sides;
                                let played = move || {
                                    let _word = turns.map(|(o, g)| o.enter(g, i));
                                    let _unwinding = LetGoOnPanic(stop);
                                    let mut next = Some(looks::Waits::new(i));
                                    while let Some(mut it) = next {
                                        let mut w = seed.worker(&mut **host);
                                        w.beside = beside;
                                        w.halt = w.halt.clone().or(over.halt());
                                        w.walk(looks, &mut it);
                                        w.as_side(sides, it.lane, depth);
                                        w.scopes.push(HashMap::new());
                                        let step = std::slice::from_ref(&list[it.lane]);
                                        let r = w.steps(step, addr, path, idx);
                                        if stops && matches!(r, Err(Stop::Failed(_))) {
                                            stop.store(true, Ordering::SeqCst);
                                            over.fell();
                                        }
                                        let produced = w.scopes.pop().unwrap_or_default();
                                        let words = std::mem::take(&mut w.words);
                                        ends.lock().unwrap().push((w.skew_ms, words));
                                        let waits = matches!(r, Err(Stop::Waiting));
                                        let ended = (r, produced, w.began.take());
                                        *slots[it.lane].lock().unwrap() = Some(ended);
                                        looks.done(waits.then_some(it));
                                        next = seed.look(looks, lane);
                                    }
                                };
                                let at_work = sc.spawn(|| crate::journal::lane(played));
                                // And one after the other: who takes a lock
                                // first, or the next answer of the script.
                                if !stops && turns.is_none() {
                                    if let Err(panic) = at_work.join() {
                                        std::panic::resume_unwind(panic);
                                    }
                                }
                            }
                        });
                        self.journal.or_leave();
                        if let Some((o, _)) = turns {
                            o.close();
                        }
                        for (clock, words) in ends.into_inner().unwrap() {
                            self.skew_ms = self.skew_ms.max(clock);
                            self.words.extend(words);
                        }
                        drop(forks);
                        waits = looks.left();
                        made.extend(
                            slots
                                .into_iter()
                                .filter_map(|s| s.into_inner().unwrap_or(None)),
                        );
                    } else {
                        drop(forks);
                        let kept = self.notes_kept();
                        for (i, step) in list.iter().enumerate() {
                            // One after the other, yet as blind to each
                            // other as if they ran together.
                            self.notes_again(&kept);
                            self.as_side(&sides, i, depth);
                            self.scopes.push(HashMap::new());
                            let (whole, walk) = (self.journal.clone(), Walk::default());
                            self.journal = whole.walking(&walk);
                            let r = self.steps(std::slice::from_ref(step), addr, path, idx);
                            self.journal = whole;
                            if matches!(r, Err(Stop::Waiting)) {
                                waits.push((i, walk));
                            }
                            let produced = self.scopes.pop().unwrap_or_default();
                            let failed = matches!(r, Err(Stop::Failed(_)));
                            made.push((r, produced, self.began.clone().filter(|_| failed)));
                            if failed {
                                break;
                            }
                        }
                        // Those after it that an earlier play had begun.
                        let rest = made.len()..list.len();
                        waits.extend(rest.map(|i| (i, Walk::default())).filter(|(i, _)| {
                            let its = |e: &Value| places[*i].has(e["addr"].as_str().unwrap_or(""));
                            self.journal.with(|j| j.events.iter().any(its))
                        }));
                        self.sides.truncate(depth);
                    }
                    let fell = made.iter().any(|(r, ..)| matches!(r, Err(Stop::Failed(_))));
                    if fell || self.halted().is_some() {
                        let those = waits.into_iter().map(|(i, walk)| (i, (), walk));
                        let waits = self.wind_up(those.collect(), |w, i, _| {
                            w.as_side(&sides, i, depth);
                            w.scopes.push(HashMap::new());
                            let r = w.steps(std::slice::from_ref(&list[i]), addr, path, idx);
                            w.scopes.pop();
                            matches!(r, Err(Stop::Waiting))
                        });
                        self.sides.truncate(depth);
                        if waits {
                            return Err(Stop::Waiting);
                        }
                    }
                    let failed: Vec<usize> = (made.iter().enumerate())
                        .filter(|(_, (r, ..))| matches!(r, Err(Stop::Failed(_))))
                        .map(|(i, _)| i)
                        .collect();
                    // Told to stop while they worked: that is how the whole
                    // ends, whatever each of them was doing. Unless it was
                    // one of them, failing, that stopped the others.
                    if made.iter().any(|(r, ..)| matches!(r, Err(Stop::Cancelled))) {
                        let why = made
                            .into_iter()
                            .find_map(|(r, _, began)| match r {
                                Err(Stop::Failed(why)) => Some((why, began)),
                                _ => None,
                            })
                            .filter(|_| self.halted().is_none());
                        let Some((why, began)) = why else {
                            return Err(Stop::Cancelled);
                        };
                        self.hands_up(began);
                        self.heard_by_branches(list, &failed, addr, idx);
                        return Err(Stop::Failed(why));
                    }
                    let mut waiting = false;
                    for (r, produced, began) in made {
                        match r {
                            Ok(Flow::Next) => {
                                for (name, v) in produced {
                                    self.bind(&name, v);
                                }
                            }
                            // One step waiting on a person does not hold the others back.
                            Err(Stop::Waiting) => waiting = true,
                            other => {
                                self.hands_up(began);
                                self.heard_by_branches(list, &failed, addr, idx);
                                return other;
                            }
                        }
                    }
                    if waiting {
                        return Err(Stop::Waiting);
                    }
                }
                Step::If(i) => {
                    let at = format!("{addr}{idx}");
                    // Decided once. A later look at the run reads the
                    // decision back; it does not make it again.
                    let recorded = self
                        .journal
                        .recorded(&at, "branch.taken", i.seq as u32)
                        .map(|ev| (ev["data"]["taken"] == "then", ev["data"]["def"].as_u64()))
                        // Only if it is still the branch that was taken then.
                        .filter(|(then, def)| {
                            *def == Some(if *then { i.def_then } else { i.def_else } as u64)
                        });
                    let yes = match recorded {
                        Some((then, _)) => then,
                        None => match self.ev(&i.cond)? {
                            Value::Bool(b) => b,
                            _ => {
                                return Err(Stop::Failed(format!(
                                    "`if {}`: the condition is not true or false",
                                    i.src
                                )))
                            }
                        },
                    };
                    let (branch, taken) = if yes {
                        (&i.then, "then")
                    } else {
                        (&i.els, "else")
                    };
                    // The plan holds both branches. Which one is played is
                    // decided here, by a value, and written down with it.
                    self.emit(
                        &at,
                        path,
                        "branch.taken",
                        i.seq as u32,
                        json!({"seq": i.seq, "def": if yes { i.def_then } else { i.def_else }, "taken": taken, "condition": i.src}),
                    );
                    self.scopes.push(HashMap::new());
                    self.yields.push(vec![]);
                    let r = self.steps(branch, addr, path, idx);
                    self.scopes.pop();
                    let out = self.yields.pop().unwrap();
                    // A `break` or a `continue` in the branch leaves the
                    // item around it: what follows the `if` is not played.
                    let flow = r?;
                    match (&i.bind, self.yields.last_mut()) {
                        (Some(b), _) => self.bind(b, out.into_iter().last().unwrap_or(Value::Null)),
                        // With no name, it hands on what it yields.
                        (None, Some(around)) => around.extend(out),
                        (None, None) => {}
                    }
                    if !matches!(flow, Flow::Next) {
                        return Ok(flow);
                    }
                }
                Step::Repeat(r) => {
                    let mut met = false;
                    let mut last = Value::Null;
                    // Every round so far, not the last alone: shown only the
                    // last, a model hands the one before it in again.
                    let mut tried: Arc<Vec<String>> = Arc::default();
                    let mut aims = vec![];
                    expr::reads(&r.until, &mut vec![], &mut aims);
                    // A round yields its work. What the condition reads and
                    // the round does not yield is a measure of that work: a
                    // verdict, a report. Whoever makes it is not asked to
                    // make the condition hold, which would be asking a judge
                    // to say yes.
                    let mut yielded = vec![];
                    yields_read(&r.steps, &mut yielded);
                    let aim = crate::aim::of(self.file, r);
                    let mut measures: Vec<String> = if yielded.is_empty() {
                        vec![]
                    } else {
                        aims.iter()
                            .filter(|n| !yielded.contains(n))
                            .cloned()
                            .collect()
                    };
                    // So is a verdict that the round yields with the work.
                    for name in &aim.measures {
                        if !measures.contains(name) {
                            measures.push(name.clone());
                        }
                    }
                    // Nor is who reads what a person said in the round: the
                    // next round is the next thing they say.
                    let mut untold = measures.clone();
                    untold.extend(aim.judges);
                    untold.extend(crate::unsaid::not_told(r));
                    // What the round before left, read with `previous(name)`.
                    let mut left = HashMap::new();
                    // The rounds it may take: what `up to` says, or, for a
                    // loop with no ceiling of its own, the policy's.
                    let (ceiling, of) = self.round_ceiling(r)?;
                    // A loop with no ceiling is told the last rounds only: a
                    // thousandth round is not shown the first nine hundred.
                    let mut dropped = 0usize;
                    // Left by a `break`: the loop ends there, met or not.
                    let mut broke = false;
                    let mut yielded_any = false;
                    for round in 0..ceiling {
                        // A round that had begun is walked all the same:
                        // what is under way in it is wound up.
                        if let Err(stop) = self.stop_here() {
                            if !self.round_begun(r, addr, idx, round) {
                                return Err(stop);
                            }
                        }
                        let mut scope = carry(&left);
                        scope.insert("round".to_string(), json!(round + 1));
                        self.scopes.push(scope);
                        let around = self.item_at.replace(self.scopes.len() - 1);
                        self.yields.push(vec![]);
                        // An agent cannot aim at a condition it was never shown.
                        let head = if measures.is_empty() {
                            format!(
                                "Your result must make this hold: {}. This step is repeated until this holds: {}. This is round {}{of}.",
                                r.src,
                                r.src,
                                round + 1,
                            )
                        } else {
                            format!(
                                "What you hand in is then measured ({}), and this step is repeated until this holds: {}. This is round {}{of}.",
                                measures.iter().map(|m| format!("`{m}`")).collect::<Vec<_>>().join(", "),
                                r.src,
                                round + 1,
                            )
                        };
                        self.rounds.push(Told {
                            head,
                            tried: tried.clone(),
                            dropped,
                            must: format!("Your result must make this hold: {}. ", r.src),
                            plainly: aim.plainly.clone(),
                        });
                        self.round_reads.push(aims.clone());
                        self.round_measures.push(untold.clone());
                        let body = self.steps(&r.steps, addr, path, &format!("{idx}[{round}]"));
                        self.rounds.pop();
                        self.round_reads.pop();
                        self.round_measures.pop();
                        let at = format!("{addr}{idx}");
                        let key = key_of(&[&r.seq.to_string(), &round.to_string()]);
                        // A round left by `break` or `continue` did not
                        // finish its work: its condition is not read.
                        let left_early = match &body {
                            Ok(Flow::Return(_)) => Some("return"),
                            Ok(Flow::Break) => Some("break"),
                            Ok(Flow::Continue) => Some("continue"),
                            _ => None,
                        };
                        let verdict = match (&body, self.journal.recorded(&at, "repeat.round", key))
                        {
                            (Err(_), _) => None,
                            (Ok(Flow::Break | Flow::Continue | Flow::Return(_)), _) => {
                                Some(Ok(Value::Bool(false)))
                            }
                            // A round already judged keeps its verdict.
                            (Ok(_), Some(ev)) => Some(Ok(ev["data"]["met"].clone())),
                            (Ok(_), None) => Some(self.eval(&r.until)),
                        };
                        let mut was = self.measured(&r.until);
                        // A measure with more to it than the part the
                        // condition reads (a verdict and its reasons) is said
                        // whole: the reasons are what the next round needs.
                        let scope = self.snapshot();
                        for name in &measures {
                            if let Some(v @ Value::Object(_)) = scope.get(name) {
                                was.push_str(&format!("; `{name}` was {}", expr::short(v, 400)));
                            }
                        }
                        left = self.scopes.pop().unwrap_or_default();
                        self.item_at = around;
                        let out = self.yields.pop().unwrap();
                        let flow = body?;
                        met = match verdict {
                            Some(Ok(Value::Bool(b))) => b,
                            Some(Ok(v)) => {
                                return Err(Stop::Failed(format!(
                                    "`until {}` is {v}, not true or false",
                                    r.src
                                )))
                            }
                            Some(Err(m)) => {
                                return Err(Stop::Failed(format!("`until {}`: {m}", r.src)))
                            }
                            None => false,
                        };
                        self.emit(
                            &at,
                            path,
                            "repeat.round",
                            key,
                            json!({"seq": r.seq, "def": r.def, "round": round + 1, "of": if r.unbounded { Value::Null } else { json!(ceiling) }, "met": met}),
                        );
                        if let Flow::Return(_) = flow {
                            return Ok(flow);
                        }
                        match left_early {
                            Some("break") => {
                                self.emit(
                                    &at,
                                    path,
                                    "loop.broke",
                                    r.seq as u32,
                                    json!({"seq": r.seq, "def": r.def, "round": round + 1}),
                                );
                                broke = true;
                            }
                            Some(_) => self.emit(
                                &at,
                                path,
                                "item.skipped",
                                key,
                                json!({"seq": r.seq, "def": r.def, "round": round + 1}),
                            ),
                            None => {}
                        }
                        if let Some(v) = out.into_iter().last() {
                            last = v;
                            yielded_any = true;
                        }
                        let tried = Arc::make_mut(&mut tried);
                        tried.push(format!(
                            "round {}: {}{was}",
                            round + 1,
                            expr::short(&last, 300)
                        ));
                        if r.unbounded && tried.len() > 8 {
                            tried.remove(0);
                            dropped += 1;
                        }
                        if met || broke {
                            break;
                        }
                    }
                    if broke && r.bind.is_some() && !yielded_any {
                        return Err(Stop::Failed(format!(
                            "`break` left `repeat until {}` before any round yielded a value",
                            r.src
                        )));
                    }
                    if !met && !broke {
                        let step = format!("repeat until {}", r.src);
                        let test = match r.unbounded {
                            true => self.went_enough(&step, ceiling, "rounds"),
                            false => None,
                        };
                        if let Some(stop) = test {
                            return Err(stop);
                        }
                        let why = match r.unbounded {
                            true => self.rounds_spent(r, ceiling),
                            false => format!("after {ceiling} round(s), still not: {}", r.src),
                        };
                        return Err(Stop::Failed(failure::coded(failure::LIMIT_REACHED, why)));
                    }
                    if let Some(b) = &r.bind {
                        self.bind(b, last);
                    }
                }
                Step::For(f) if f.again.is_some() => {
                    let again = f.again.as_ref().expect("just looked at");
                    match self.tried(f, again, addr, path, idx)? {
                        Flow::Next => {}
                        flow => return Ok(flow),
                    }
                }
                Step::For(f) => {
                    // A map is gone through by its keys, each with its value.
                    let items = match self.ev(&f.iter)? {
                        Value::Array(items) => items,
                        Value::Object(m) => crate::maps::entries(&m),
                        _ => {
                            return Err(Stop::Failed(format!(
                                "line {}: `for` needs a list",
                                f.line
                            )))
                        }
                    };
                    let wide = self.width_of(f)?;
                    // Begun while the answer was being written, some of its
                    // items may be of an answer that was refused.
                    let numbers = self.pieces_numbered(f, &format!("{addr}{idx}"), &items);
                    let lanes = numbers.as_ref().map_or(items.len(), |(_, of)| *of);
                    // From here the loop's steps exist in the plan, one set per item.
                    self.emit(
                        &format!("{addr}{idx}"),
                        path,
                        "loop.expanded",
                        f.seq as u32,
                        json!({"seq": f.seq, "def": f.def, "over": f.var, "count": lanes, "parallel": wide, "isolated": f.isolated.is_some()}),
                    );
                    let count = items.len();
                    if let Some(numbers) = &numbers {
                        self.pieces_left(f, numbers, (addr, path, idx));
                    }
                    let need = self.first_of(f)?;
                    let beside = need.is_some()
                        || f.counted
                        || f.deep
                        || f.more.is_some()
                        || crate::ast::leaves(&f.steps);
                    if let (true, Some(width)) = (beside, wide) {
                        match self.first_items(f, items, need, width, addr, path, idx)? {
                            Flow::Next => continue,
                            flow => return Ok(flow),
                        }
                    }
                    let held = self.in_hand(&f.iter, &items);
                    let with = self.came_with(f, &held);
                    let trips = self.trips_of(f, count)?;
                    // Side by side for real when the host can be in several
                    // places at once; one after the other when it cannot.
                    let width = (wide.unwrap_or(1).max(1) as usize).min(items.len());
                    let sides = f.parallel.is_some().then(|| {
                        self.sides(&[crate::race::Places::of([f.steps.as_slice()], addr, idx)])
                    });
                    let (sides, depth) = (&sides.flatten(), self.sides.len());
                    let mut forks: Vec<Box<dyn Host + '_>> = vec![];
                    if width > 1 {
                        // In a test, one after the other in the order of the
                        // list: the same item is first each time it is played.
                        // (In `--orders`, as a run plays them.)
                        let alone = self.no_sleep && self.orders.is_none();
                        let at_once = if alone { 1 } else { width };
                        for _ in 0..at_once {
                            match self.host.fork() {
                                Some(h) => forks.push(h),
                                None => {
                                    forks.clear();
                                    break;
                                }
                            }
                        }
                    }
                    self.yields.push(vec![]);
                    let mut waiting = false;
                    // `isolated`: the items that failed and were set aside.
                    let mut aside: Vec<(usize, String, Value)> = vec![];
                    let isolated = f.isolated.is_some();
                    let around = self.apart;
                    if isolated {
                        self.apart = Some(self.hooks.len());
                    }
                    // When the failures are the loop's and not an item's.
                    let breaker = Mutex::new(Breaker::new(trips.clone(), count));
                    // How many items a trip kept from beginning, and (side
                    // by side) which were begun.
                    let mut not_begun = 0;
                    let mut begun_at: Vec<usize> = vec![];
                    // Those that wait, to be wound up if the loop fails.
                    let mut waits_at: Vec<(usize, Value, Walk)> = vec![];
                    let side_by_side = !forks.is_empty();
                    if side_by_side {
                        // A loop that tripped before, played again: only the
                        // items begun then are begun, so a replay pays for
                        // nothing new however its workers race.
                        let begun_then: Option<std::collections::HashSet<usize>> =
                            if f.trip.is_empty() {
                                None
                            } else {
                                self.journal
                                    .recorded(&format!("{addr}{idx}"), "loop.tripped", f.seq as u32)
                                    .and_then(|ev| {
                                        ev["data"]["begun"].as_array().map(|b| {
                                            b.iter()
                                                .filter_map(|i| i.as_u64())
                                                .map(|i| i as usize)
                                                .collect()
                                        })
                                    })
                            };
                        // The breaker reads the items in the order of the
                        // list, not the order they end in: the first item
                        // not ended yet holds it, so a run and its replay
                        // trip at the same item.
                        let front = AtomicUsize::new(0);
                        // And with a breaker, no item is begun more than
                        // this far past the first one not counted yet: a
                        // slow item near the front does not let the whole
                        // list be paid for before the count reaches it.
                        let least = trips.iter().map(|t| t.at_least(count)).min();
                        let ahead = least.map_or(usize::MAX, |n| forks.len().saturating_add(n));
                        let begun: Vec<AtomicBool> =
                            items.iter().map(|_| AtomicBool::new(false)).collect();
                        let next = AtomicUsize::new(0);
                        let stop = AtomicBool::new(false);
                        let cancelled = AtomicBool::new(false);
                        let run_wide = AtomicBool::new(false);
                        type Slot = Mutex<Option<(R<Flow>, Vec<Value>)>>;
                        let slots: Vec<Slot> = items.iter().map(|_| Mutex::new(None)).collect();
                        // Where those that failed began to.
                        let began_of: Mutex<HashMap<usize, Box<began::Began>>> = Mutex::default();
                        let items = &items;
                        let (held, with) = (&held, &with);
                        // Every item reads the notes as the loop found them,
                        // whoever plays it: a worker's second item does not
                        // read what its first wrote.
                        let kept = &self.notes_kept();
                        let mut workers: Vec<Runtime> =
                            forks.iter_mut().map(|h| self.worker(&mut **h)).collect();
                        let beside = self.beside || width > 1;
                        // The first failure that ends the loop ends the
                        // items under way too, as it does the branches of
                        // a `parallel` (and in a test, as there, they go
                        // on to where they end or wait).
                        let stops = !self.no_sleep;
                        let over = crate::host::Finish::default();
                        for w in workers.iter_mut() {
                            w.beside = beside;
                            w.halt = w.halt.clone().or(over.halt());
                        }
                        let starts = self.skew_ms;
                        // An item that waits is looked at again while another
                        // is at work, as the branches of a `parallel` are.
                        let looks = looks::Looks::new(stops, 0, &stop);
                        let places = crate::race::Places::of([f.steps.as_slice()], addr, idx);
                        let lane = |a: &str| places.lane(a);
                        let orders = self.orders.clone();
                        let turns =
                            (orders.as_deref()).map(|o| (o, o.open(workers.len(), starts, true)));
                        std::thread::scope(|sc| {
                            for (nth, w) in workers.iter_mut().enumerate() {
                                let (next, stop, slots, cancelled, run_wide, breaker) =
                                    (&next, &stop, &slots, &cancelled, &run_wide, &breaker);
                                let (front, begun, begun_then) = (&front, &begun, &begun_then);
                                let (over, looks, lane) = (&over, &looks, &lane);
                                let began_of = &began_of;
                                let played = move || {
                                    let _word = turns.map(|(o, g)| o.enter(g, nth));
                                    // A worker that panics leaves its item's
                                    // slot empty and the front where it is:
                                    // the others are let go, or the scope
                                    // would wait on them for ever before the
                                    // panic is heard.
                                    let _unwinding = LetGoOnPanic(stop);
                                    loop {
                                        // One that waited and may go on goes
                                        // before one that is not begun.
                                        let mut again = w.ready(looks, lane);
                                        if again.is_none() {
                                            looks.begin();
                                        }
                                        let i = match &again {
                                            Some(it) => it.lane,
                                            None => next.fetch_add(1, Ordering::SeqCst),
                                        };
                                        if stop.load(Ordering::SeqCst) {
                                            looks.done(None);
                                            break;
                                        }
                                        let i = if i < items.len() {
                                            i
                                        } else {
                                            looks.done(None);
                                            again = w.look(looks, lane);
                                            match &again {
                                                Some(it) => it.lane,
                                                None => break,
                                            }
                                        };
                                        if let Some((o, _)) = turns {
                                            o.took(i);
                                        }
                                        if again.is_some() {
                                        } else if let Some(b) = begun_then {
                                            if !b.contains(&i) {
                                                looks.done(None);
                                                continue;
                                            }
                                        } else {
                                            // Every item before this one is
                                            // taken, so the front moves on.
                                            // A run told to stop, or an item
                                            // cancelled, lets go of every waiter:
                                            // the front may never move again.
                                            // Whether the run was told to stop
                                            // is asked less often than the front
                                            // is read: it may read a file.
                                            let mut polls = 0u32;
                                            while i
                                                >= front
                                                    .load(Ordering::SeqCst)
                                                    .saturating_add(ahead)
                                                && !stop.load(Ordering::SeqCst)
                                            {
                                                if polls.is_multiple_of(HALT_EVERY)
                                                    && w.halted().is_some()
                                                {
                                                    cancelled.store(true, Ordering::SeqCst);
                                                    stop.store(true, Ordering::SeqCst);
                                                }
                                                polls = polls.wrapping_add(1);
                                                if turns.is_some_and(|(o, _)| o.stuck()) {
                                                    continue;
                                                }
                                                std::thread::sleep(
                                                    std::time::Duration::from_millis(2),
                                                );
                                            }
                                            if stop.load(Ordering::SeqCst) {
                                                looks.done(None);
                                                break;
                                            }
                                        }
                                        let mut it = again.unwrap_or_else(|| looks::Waits::new(i));
                                        begun[i].store(true, Ordering::SeqCst);
                                        // Each item's clock starts where the
                                        // loop's stood, whoever plays it.
                                        w.reached = w.reached.max(w.skew_ms);
                                        w.skew_ms = starts;
                                        w.notes_again(kept);
                                        w.as_side(sides, i, depth);
                                        w.begin_item(held, i);
                                        let mut scope =
                                            HashMap::from([(f.var.clone(), items[i].clone())]);
                                        scope.extend(with.get(i).cloned());
                                        w.scopes.push(scope);
                                        w.item_at = Some(w.scopes.len() - 1);
                                        w.yields.push(vec![]);
                                        let whole = w.journal.clone();
                                        w.walk(looks, &mut it);
                                        let r = w.item_steps(f, addr, path, &format!("{idx}[{i}]"));
                                        if !f.trip.is_empty()
                                            && matches!(r, Ok(_) | Err(Stop::Failed(_)))
                                        {
                                            w.item_ended(f, i, &format!("{addr}{idx}"), path);
                                        }
                                        w.journal = whole;
                                        w.scopes.pop();
                                        let out = w.yields.pop().unwrap_or_default();
                                        // A failure ends the loop: no new item is begun.
                                        // Not so for an isolated loop, unless what failed
                                        // is the run's own limit: every item after it
                                        // would meet the same.
                                        if let Err(Stop::Failed(why)) = &r {
                                            if isolated && w.spent_out() {
                                                run_wide.store(true, Ordering::SeqCst);
                                            }
                                            if isolated && !run_wide.load(Ordering::SeqCst) {
                                                w.item_failed(f, i, count, why, (addr, path, idx));
                                            }
                                            if let Some(b) = w.began.take() {
                                                let mut all = began_of.lock().unwrap();
                                                all.insert(i, b);
                                            }
                                            if !isolated || run_wide.load(Ordering::SeqCst) {
                                                stop.store(true, Ordering::SeqCst);
                                                if stops {
                                                    over.fell();
                                                }
                                            }
                                        }
                                        // Cancelled: with a breaker, no new item
                                        // is begun and whoever waits for the
                                        // front is let go. Without one nobody
                                        // waits, and the loop is as it was.
                                        if matches!(r, Err(Stop::Cancelled)) {
                                            cancelled.store(true, Ordering::SeqCst);
                                            if !f.trip.is_empty() {
                                                stop.store(true, Ordering::SeqCst);
                                            }
                                        }
                                        let waits = matches!(r, Err(Stop::Waiting));
                                        *slots[i].lock().unwrap() = Some((r, out));
                                        looks.done(waits.then_some(it));
                                        // The breaker, fed the items ended from
                                        // the front of the list on.
                                        let mut b = breaker.lock().unwrap();
                                        loop {
                                            let at = front.load(Ordering::SeqCst);
                                            if at >= items.len() || b.open {
                                                break;
                                            }
                                            let seen = match &*slots[at].lock().unwrap() {
                                                None => break,
                                                Some((Ok(_), _)) => Some(Ok(())),
                                                Some((Err(Stop::Failed(why)), _)) => {
                                                    Some(Err(why.clone()))
                                                }
                                                // Waiting on a person: not
                                                // counted, the count goes on past it.
                                                Some((Err(Stop::Waiting), _)) => None,
                                                // Stopped: the loop ends anyway.
                                                Some(_) => break,
                                            };
                                            front.store(at + 1, Ordering::SeqCst);
                                            match seen {
                                                None => b.waited(),
                                                Some(Ok(())) => {
                                                    let at_ = format!("{addr}{idx}");
                                                    let before = || w.ended_as_before(f, at, &at_);
                                                    if b.passed(before) {
                                                        stop.store(true, Ordering::SeqCst);
                                                        break;
                                                    }
                                                }
                                                Some(Err(why))
                                                    if isolated
                                                        && !run_wide.load(Ordering::SeqCst)
                                                        && b.failed(&why) =>
                                                {
                                                    stop.store(true, Ordering::SeqCst);
                                                    break;
                                                }
                                                Some(Err(_)) => {}
                                            }
                                        }
                                    }
                                };
                                sc.spawn(|| crate::journal::lane(played));
                            }
                        });
                        self.journal.or_leave();
                        if let Some((o, _)) = turns {
                            o.close();
                        }
                        let clocks = workers.iter().map(|w| w.reached.max(w.skew_ms));
                        self.skew_ms = clocks.fold(self.skew_ms, u64::max);
                        let words: Vec<Word> = workers.into_iter().flat_map(|w| w.words).collect();
                        self.words.extend(words);
                        drop(forks);
                        // Played again after a trip: the items begun then,
                        // so that what is said of the trip is said the same.
                        begun_at = match &begun_then {
                            Some(b) => {
                                let mut b: Vec<usize> = b.iter().copied().collect();
                                b.sort_unstable();
                                b
                            }
                            None => begun
                                .iter()
                                .enumerate()
                                .filter(|(_, b)| b.load(Ordering::SeqCst))
                                .map(|(i, _)| i)
                                .collect(),
                        };
                        not_begun = count - begun_at.len();
                        let failed = |s: &Slot| {
                            let s = s.lock().unwrap_or_else(|e| e.into_inner());
                            matches!(&*s, Some((Err(Stop::Failed(_)), _)))
                        };
                        let ends = !isolated || run_wide.load(Ordering::SeqCst);
                        let fell = ends && slots.iter().any(failed);
                        let over = fell || self.halted().is_some();
                        if over || breaker.lock().unwrap().open {
                            let mut left = looks.left();
                            // And those that only an earlier play had begun.
                            let its = self.items_begun(f, addr, idx).into_iter();
                            let new = |i: &usize| {
                                slots.get(*i).is_some_and(|s| s.lock().unwrap().is_none())
                            };
                            left.extend(its.filter(new).map(|i| (i, Walk::default())));
                            let left = left.into_iter();
                            waits_at = left.map(|(i, w)| (i, items[i].clone(), w)).collect();
                        }
                        if over {
                            let those = std::mem::take(&mut waits_at);
                            let its = (addr, path, idx);
                            if self.wind_up_items(f, those, with, held, sides, its) {
                                self.yields.pop();
                                return Err(Stop::Waiting);
                            }
                        }
                        if cancelled.load(Ordering::SeqCst) {
                            self.yields.pop();
                            // One of them, failing, stopped the others: that
                            // is how the loop ends, unless the run was told
                            // to stop as well.
                            let mut began = began_of.into_inner().unwrap_or_default();
                            let ended = slots.into_iter().enumerate().find_map(|(i, s)| {
                                let (r, _) = s.into_inner().unwrap_or(None)?;
                                matches!(r, Err(Stop::Failed(_))).then_some((i, r))
                            });
                            let ended = ended.map(|(i, r)| {
                                self.hands_up(began.remove(&i));
                                self.heard_by_items(f, i, addr, idx);
                                r
                            });
                            return match ended {
                                Some(failed) if self.halted().is_none() => failed,
                                _ => Err(Stop::Cancelled),
                            };
                        }
                        // Read back in the order of the list, whatever order they ended in.
                        let mut began = began_of.into_inner().unwrap_or_default();
                        for (i, slot) in slots.into_iter().enumerate() {
                            match slot.into_inner().unwrap_or(None) {
                                // (No `break` or `continue` stands in a
                                // parallel loop: the compiler refuses them.
                                // One with a `return` is played as a contest.)
                                Some((Ok(Flow::Next | Flow::Break | Flow::Continue), out)) => {
                                    self.yields.last_mut().unwrap().extend(out)
                                }
                                Some((Err(Stop::Failed(why)), _))
                                    if isolated && !run_wide.load(Ordering::SeqCst) =>
                                {
                                    self.hands_up(began.remove(&i));
                                    let failure = self.failure_of(&why);
                                    aside.push((i, why, failure))
                                }
                                Some((Err(Stop::Waiting), _)) => waiting = true,
                                Some((other, _)) => {
                                    self.hands_up(began.remove(&i));
                                    self.heard_by_items(f, i, addr, idx);
                                    self.yields.pop();
                                    return other;
                                }
                                // Not begun: a failure ahead of it stopped the loop.
                                None => {}
                            }
                        }
                    } else {
                        drop(forks);
                        let mut stopped = false;
                        // What the item before left, read with `previous(name)`.
                        let mut left = HashMap::new();
                        // `first N`: how many items have yielded something.
                        let mut came = 0;
                        let kept = f.parallel.is_some().then(|| self.notes_kept());
                        let mut items = items.into_iter().enumerate();
                        while let Some((i, item)) = items.next() {
                            // Side by side as far as the program can tell.
                            if let Some(kept) = &kept {
                                self.notes_again(kept);
                            }
                            let i = numbers.as_ref().map_or(i, |(n, _)| n[i]);
                            self.as_side(sides, i, depth);
                            begun_at.push(i);
                            self.begin_item(&held, i);
                            let mut scope = carry(&left);
                            scope.insert(f.var.clone(), item);
                            scope.extend(with.get(i).cloned());
                            self.scopes.push(scope);
                            let around = self.item_at.replace(self.scopes.len() - 1);
                            let had = self.yields.last().map_or(0, |y| y.len());
                            let (whole, walk) = (self.journal.clone(), Walk::default());
                            if f.parallel.is_some() {
                                self.journal = whole.walking(&walk);
                            }
                            let r = self.item_steps(f, addr, path, &format!("{idx}[{i}]"));
                            self.journal = whole;
                            if !f.trip.is_empty() && matches!(r, Ok(_) | Err(Stop::Failed(_))) {
                                self.item_ended(f, i, &format!("{addr}{idx}"), path);
                            }
                            let now = self.scopes.pop().unwrap_or_default();
                            self.item_at = around;
                            if !matches!(r, Err(Stop::Failed(_))) {
                                left = now;
                            }
                            let mut tripped = false;
                            if r.is_ok() {
                                let before = || self.ended_as_before(f, i, &format!("{addr}{idx}"));
                                tripped = breaker.lock().unwrap().passed(before);
                                came +=
                                    usize::from(self.yields.last().map_or(0, |y| y.len()) > had);
                            }
                            let enough = need.is_some_and(|n| came >= n);
                            match r {
                                Ok(Flow::Next) => {}
                                // `continue`: the rest of this item is not
                                // played, and not owed; what it yielded stays.
                                Ok(Flow::Continue) => self.emit(
                                    &format!("{addr}{idx}"),
                                    path,
                                    "item.skipped",
                                    key_of(&[&f.seq.to_string(), &i.to_string()]),
                                    json!({"seq": f.seq, "def": f.def, "item": i, "of": lanes}),
                                ),
                                // `break`: no item after this one is begun.
                                // The loop's result is what was yielded so far.
                                Ok(Flow::Break) => {
                                    self.emit(
                                        &format!("{addr}{idx}"),
                                        path,
                                        "loop.broke",
                                        f.seq as u32,
                                        json!({"seq": f.seq, "def": f.def, "item": i, "of": lanes}),
                                    );
                                    break;
                                }
                                // An isolated loop sets a failed item aside, and
                                // goes on with the next: its own yields are gone,
                                // and the item after it reads nothing of it.
                                Err(Stop::Failed(why)) if isolated && !self.spent_out() => {
                                    let failure =
                                        self.item_failed(f, i, count, &why, (addr, path, idx));
                                    let tripped = breaker.lock().unwrap().failed(&why);
                                    aside.push((i, why, failure));
                                    self.yields.last_mut().unwrap().truncate(had);
                                    if tripped {
                                        break;
                                    }
                                }
                                // In a parallel loop one item waiting on a human
                                // does not hold the others back. The breaker
                                // counts it as neither, but no streak runs
                                // across it, as side by side.
                                Err(Stop::Waiting) if f.parallel.is_some() => {
                                    breaker.lock().unwrap().waited();
                                    if let Some(item) = left.get(&f.var) {
                                        waits_at.push((i, item.clone(), walk));
                                    }
                                    waiting = true
                                }
                                // Nor one that was told to stop: the items
                                // after it that were under way are wound up.
                                Err(Stop::Cancelled) if f.parallel.is_some() => stopped = true,
                                other => {
                                    if matches!(other, Err(Stop::Failed(_))) {
                                        let its = (addr, path, idx);
                                        waits_at.extend(self.not_reached(f, items, &numbers, its));
                                        if self.wind_up_items(f, waits_at, &with, &held, sides, its)
                                        {
                                            self.yields.pop();
                                            return Err(Stop::Waiting);
                                        }
                                    }
                                    self.yields.pop();
                                    return other;
                                }
                            }
                            if tripped {
                                break;
                            }
                            // The items after it are never begun.
                            if enough {
                                self.enough(f, i, count, addr, path, idx);
                                break;
                            }
                        }
                        if breaker.lock().unwrap().open {
                            let its = (addr, path, idx);
                            waits_at.extend(self.not_reached(f, items, &numbers, its));
                        }
                        if stopped {
                            let its = (addr, path, idx);
                            let waits = self.wind_up_items(f, waits_at, &with, &held, sides, its);
                            self.yields.pop();
                            return Err(match waits {
                                true => Stop::Waiting,
                                false => Stop::Cancelled,
                            });
                        }
                    }
                    self.apart = around;
                    let out = self.yields.pop().unwrap();
                    if !aside.is_empty() && !held.is_empty() {
                        let mut h = self.hands.lock().unwrap_or_else(|e| e.into_inner());
                        h.failed
                            .extend(aside.iter().filter_map(|(i, ..)| held.get(*i).cloned()));
                    }
                    if let Some(name) = &f.isolated {
                        self.set_aside(f, name, (&format!("{addr}{idx}"), path), count, &aside);
                    }
                    // Tripped: what was set aside is on record and told, and
                    // the loop fails as a loop that is not isolated does.
                    let breaker = breaker.into_inner().unwrap();
                    if breaker.open {
                        // What this pass began, and what an earlier pass
                        // ended: an item paid for before a person's answer,
                        // and not reached by this replay, is not said not to
                        // have been begun. One begun earlier and cut off
                        // before it ended is not: the trip's `begun` is what
                        // a replay begins, and an item named there that
                        // never ended would be paid for again.
                        let mut all: std::collections::BTreeSet<usize> =
                            begun_at.iter().copied().collect();
                        all.extend(self.items_ended(&format!("{addr}{idx}"), f.seq));
                        begun_at = all.into_iter().collect();
                        not_begun = count.saturating_sub(begun_at.len());
                    }
                    if let Some(why) = breaker.tripped(f, not_begun) {
                        self.emit(
                            &format!("{addr}{idx}"),
                            path,
                            "loop.tripped",
                            f.seq as u32,
                            json!({"seq": f.seq, "def": f.def, "of": count, "ended": breaker.ended,
                                "failed": breaker.lost, "in_a_row": breaker.in_a_row, "trip": breaker.rule(),
                                "begun": begun_at, "reason": why}),
                        );
                        let its = (addr, path, idx);
                        if self.wind_up_items(f, waits_at, &with, &held, sides, its) {
                            return Err(Stop::Waiting);
                        }
                        return Err(Stop::Failed(why));
                    }
                    if waiting {
                        return Err(Stop::Waiting);
                    }
                    if let Some(b) = &f.bind {
                        self.bind(b, Value::Array(out));
                    }
                }
                Step::Ensure(en, _, seq, def) => {
                    let a = format!("{addr}{idx}");
                    // Passed is passed: a check that held when it was made is
                    // not made again each time the run is looked at. It must
                    // be this very check: one rewritten since is made anew.
                    let passed = self.journal.recorded(&a, "ensure.passed", *seq as u32);
                    if passed.is_some_and(|ev| ev["data"]["def"] == *def) {
                        continue;
                    }
                    // And failed is failed: what the item or the way was set
                    // aside for does not come right when the run is woken.
                    let failed = self.journal.recorded(&a, "ensure.failed", *seq as u32);
                    if let Some(failed) = failed.filter(|ev| ev["data"]["def"] == *def) {
                        let m = failed["data"]["said"].as_str().map(String::from);
                        let m = m.unwrap_or_else(|| {
                            format!("ensure failed: {}{}", en.src(), self.said(en))
                        });
                        return Err(Stop::Failed(failure::coded(failure::ENSURE_FAILED, m)));
                    }
                    self.stop_here()?;
                    let (ok, why) = self.verdict(en, None, "", &Value::Null);
                    self.flush_checks(&a, path, *seq as u32);
                    let kind = if ok { "ensure.passed" } else { "ensure.failed" };
                    let paid = std::mem::take(&mut self.judged);
                    let mut line = json!({"ensure": en.src(), "why": why, "seq": seq, "def": def, "credits": paid});
                    let absent = self.not_there(en, &why);
                    let m = match ok {
                        true => String::new(),
                        false => format!("ensure failed: {}{absent}{}", en.src(), self.said(en)),
                    };
                    // What the tool answered is not asked for again.
                    if !ok && (!absent.is_empty() || self.check_said_in(en).is_some()) {
                        line["said"] = json!(m);
                    }
                    self.emit(&a, path, kind, *seq as u32, line);
                    if !ok {
                        // In an `isolated` loop the item is set aside with
                        // this reason, and the run goes on.
                        if self.apart.is_none() {
                            self.note_deciders(&a, path, &m);
                        }
                        return Err(Stop::Failed(failure::coded(failure::ENSURE_FAILED, m)));
                    }
                }
                Step::Return(e, _) => return Ok(Flow::Return(self.ev(e)?)),
                Step::Break(_) => return Ok(Flow::Break),
                Step::Continue(_) => return Ok(Flow::Continue),
                Step::Go(g) => {
                    let mut given = HashMap::new();
                    for (name, e) in &g.args {
                        given.insert(name.clone(), self.ev(e)?);
                    }
                    return Ok(Flow::Go(Box::new((g.to.clone(), given))));
                }
                Step::Yield(e, _) => {
                    let v = self.ev(e)?;
                    self.yields.last_mut().unwrap().push(v);
                }
            }
        }
        Ok(Flow::Next)
    }

    /// Whether what the whole run may spend is spent (its policy's limits, a
    /// workflow's credits or time): a failure that comes of it is the run's,
    /// not an item's, and an isolated loop does not set it aside.
    fn spent_out(&self) -> bool {
        self.over_limit().is_some()
            || self.budgets.iter().any(|b| {
                let b = b.lock().unwrap();
                b.credits.is_some_and(|c| b.used >= c)
                    || b.ms.is_some_and(|m| b.used_ms >= m)
                    || (b.cost.as_ref()).is_some_and(|c| b.used_micros >= c.micros)
            })
    }

    /// Its kind alone.
    fn kind_of_failure(&self, why: &str) -> &'static str {
        let kind = self.failure_of(why)["kind"]
            .as_str()
            .and_then(FailKind::parse);
        kind.unwrap_or(FailKind::Other).name()
    }

    /// `fail ...`: why the workflow stops here, on record.
    #[inline(never)]
    fn step_fails(&mut self, x: &'a crate::ast::Fail, addr: &str, path: &str, idx: &str) -> Stop {
        use crate::ast::Why;
        let mut d = match &x.why {
            Why::Words(words, kind, named) => {
                let why = match self.text_of(words, "the reason of this `fail`") {
                    Ok(why) => why,
                    Err(e) => return Stop::Failed(e),
                };
                let mut d = json!({ "reason": why });
                if let Some(k) = kind {
                    d["kind"] = json!(k.name());
                }
                for (what, words) in [("code", &named.code), ("title", &named.title)] {
                    let Some(words) = words else { continue };
                    match self.text_of(words, &format!("the `{what}` of this `fail`")) {
                        Ok(said) => d[what] = json!(said),
                        Err(e) => return Stop::Failed(e),
                    }
                    d["kind"] = json!(kind.unwrap_or(FailKind::Other).name());
                }
                d
            }
            Why::Failure(e) => match self.ev(e) {
                Ok(v @ Value::Object(_)) => v,
                Ok(_) => json!({"reason": "nothing had failed that this `fail` could hand on"}),
                Err(stop) => return stop,
            },
        };
        let why = d["reason"].as_str().unwrap_or("").to_string();
        // Its words are the program's own, and may be told to whoever asked:
        // they are kept apart from the reasons the engine gives.
        let n = match idx {
            "" => 0,
            idx => key_of(&[idx, &x.line.to_string()]),
        };
        if self.journal.recorded(addr, "fail.given", n).is_none() {
            if let Some(d) = d.as_object_mut() {
                d.retain(|_, v| !v.is_null());
            }
            self.emit(addr, path, "fail.given", n, d);
        }
        Stop::Failed(why)
    }

    /// An item of an `isolated` loop failed, and the loop goes on without it:
    /// on record as it fails, since what the item had asked a person, beside
    /// what failed, is asked no more.
    fn item_failed(
        &mut self,
        f: &For,
        i: usize,
        count: usize,
        why: &str,
        (addr, path, idx): (&str, &str, &str),
    ) -> Value {
        let places = crate::race::Places::of([f.steps.as_slice()], addr, idx);
        let failure = self.failure_of(why);
        let mut d = json!({"seq": f.seq, "item": i, "reason": why, "of": count,
                "kind": failure["kind"], "failure": failure,
                "left": {"at": places.shown(), "only": [i]}});
        self.gives_back(why, &mut d);
        self.emit(
            &format!("{addr}{idx}"),
            path,
            "item.failed",
            key_of(&[&f.seq.to_string(), &i.to_string()]),
            d,
        );
        failure
    }

    /// An `isolated` loop's end: what failed is given to the program by the name the loop was written with,
    /// as (position, reason) in the list's order. A program that names them
    /// has the failures in hand, and one that begins with `_` says that they
    /// do not matter. Named and read by nothing (`leash check` warns of it),
    /// they would be lost in silence: those who decide are then told how many
    /// there were, in words that need no program to read.
    fn set_aside(
        &mut self,
        f: &For,
        name: &str,
        (loop_addr, path): (&str, &str),
        count: usize,
        aside: &[(usize, String, Value)],
    ) {
        let silent = || {
            let unread = self.file.worked.unread.get_or_init(|| {
                let all = crate::losses::unread(self.file);
                all.into_iter().map(|(line, _)| line).collect()
            });
            !unread.contains(&f.line)
        };
        if !aside.is_empty() && !silent() {
            let message = format!(
                "{} of {count} could not be done and {} left out; the run went on without {}",
                aside.len(),
                if aside.len() == 1 { "was" } else { "were" },
                if aside.len() == 1 { "it" } else { "them" },
            );
            let mut roles = self.decide.last().cloned().unwrap_or_default();
            if roles.is_empty() && !self.role.is_empty() {
                roles.push(self.role.clone());
            }
            for role in roles {
                self.note(loop_addr, path, &role, &message);
            }
        }
        // `items.at(position)` is the item.
        self.bind(name, race::set_aside_list(aside, f.isolated_with));
    }

    /// Writes down the tool calls an `ensure` made through `check`.
    fn flush_checks(&mut self, addr: &str, path: &str, n: u32) {
        for (tool, args, result, blocked) in std::mem::take(&mut self.checks) {
            if let (true, Err(why)) = (blocked, &result) {
                if crate::rest::said(why) {
                    let mut d = not_asked(&tool, why);
                    d["by"] = json!("ensure");
                    self.emit(addr, path, "tool.denied", n, d);
                    continue;
                }
            }
            if blocked {
                self.emit(
                    addr,
                    path,
                    "gate.blocked",
                    n,
                    json!({"tool": tool, "require": result.unwrap_err(), "by": "ensure"}),
                );
                continue;
            }
            self.emit(
                addr,
                path,
                "tool.called",
                n,
                json!({"tool": tool, "args": args, "by": "ensure"}),
            );
            let failed = result.as_ref().err().map(String::as_str);
            self.service_answered(addr, &tool, &args.to_string(), failed);
            let (ok, text) = match result {
                Ok(t) => (true, t),
                Err(t) => (false, t),
            };
            // The batch's time goes on its first call.
            let spent = std::mem::take(&mut self.check_ms);
            self.emit(
                addr,
                path,
                "tool.returned",
                n,
                json!({"tool": tool, "ok": ok, "result": expr::short(&Value::from(text), 400), "by": "ensure",
                    "ms": spent}),
            );
        }
    }

    /// What the texts with values written into them come to, here and now:
    /// `"{what.errors}" is "60"`.
    fn spelled_out(&mut self, e: &Expr) -> Vec<String> {
        let mut found = vec![];
        expr::templates(e, &mut found);
        found
            .iter()
            .filter_map(|(text, x)| {
                let v = self.eval(x).ok()?;
                Some(format!("\"{text}\" is \"{}\"", expr::short(&v, 200)))
            })
            .collect()
    }

    /// What the measured sides of a failed condition were, as ` (a.words is 5)`.
    fn measured(&mut self, e: &Expr) -> String {
        let mut sides = vec![];
        expr::measurable(e, &mut sides);
        let said: Vec<String> = sides
            .iter()
            .filter_map(|(name, x)| {
                let v = self.eval(x).ok()?;
                // Only what is short enough to help: a number, a flag, a few words.
                let v = match &v {
                    Value::String(_) => format!("\"{}\"", expr::short(&v, 80)),
                    _ => expr::short(&v, 80),
                };
                Some(format!("{name} is {v}"))
            })
            .collect();
        let mut said = said;
        if expr::matches_text(e) {
            said.push("text is matched exactly, capital letters included".into());
        }
        let mut asked = vec![];
        expr::rules_asked(e, &mut asked);
        for name in asked {
            if let Some(r) = self.file.rule(&name) {
                said.push(r.meaning());
            }
        }
        said.extend(self.spelled_out(e));
        said.extend(self.first_failing(e));
        if said.is_empty() {
            String::new()
        } else {
            format!(" ({})", said.join(", "))
        }
    }

    /// For `list.all(x => ...)` that does not hold: the first item it does
    /// not hold for. "Every metric is named as the report names it" says
    /// nothing of which one is not, and a model told nothing hands in the
    /// same list again.
    fn first_failing(&mut self, e: &Expr) -> Vec<String> {
        match e {
            Expr::Binary(l, "&&", r) => {
                let mut found = self.first_failing(l);
                found.extend(self.first_failing(r));
                found
            }
            Expr::Call(o, m, args) if m == "all" && !expr::has_check(e) => {
                let [Arg::Lambda(x, body)] = args.as_slice() else {
                    return vec![];
                };
                let Ok(Value::Array(items)) = self.eval(o) else {
                    return vec![];
                };
                for (i, item) in items.iter().enumerate() {
                    self.scopes.push(HashMap::from([(x.clone(), item.clone())]));
                    let held = self.eval(body);
                    self.scopes.pop();
                    if !matches!(held, Ok(Value::Bool(true))) {
                        return vec![format!(
                            "it does not hold for item {}: {}",
                            i + 1,
                            expr::short(item, 120)
                        )];
                    }
                }
                vec![]
            }
            _ => vec![],
        }
    }

    /// What a task was given, as its turn is (the names its goal and
    /// system text speak of, and its `reads:`): for a judge behind `http`.
    fn task_given(&self, t: &Task) -> Value {
        let scope = self.snapshot();
        let mut wanted: Vec<String> = t.reads.clone();
        let mut bound = vec![];
        expr::parts_read(&t.goal, &mut bound, &mut wanted);
        if let Some((e, _)) = &t.history {
            expr::reads(e, &mut bound, &mut wanted);
        }
        if let Some(parts) = &t.system {
            expr::parts_read(parts, &mut bound, &mut wanted);
        }
        Value::Object(
            wanted
                .iter()
                .filter_map(|n| Some((n.clone(), scope.get(n)?.clone())))
                .collect(),
        )
    }

    fn verdict(
        &mut self,
        en: &Ensure,
        agent: Option<&AgentDecl>,
        task: &str,
        output: &Value,
    ) -> (bool, String) {
        match en {
            Ensure::Expr(e, _, _) | Ensure::Should(e, _, _) => match self.eval_checked(e) {
                Ok(Value::Bool(b)) => (b, String::new()),
                Ok(v) => (false, format!("the condition is {v}, not true or false")),
                Err(m) => (false, m),
            },
            Ensure::Judge(_, _, Some(by), _) if by.rubric.is_some() => {
                self.rubric_verdict(by, agent, task, output)
            }
            Ensure::Judge(parts, _, by, _) => {
                let mut prompt = match self.text_of(parts, "what this `judge` is asked") {
                    Ok(p) => p,
                    Err(why) => return (false, why),
                };
                // Who judges: the agent that did the task, or the ones named.
                let judges: Vec<AgentDecl> = match by {
                    None => agent.cloned().into_iter().collect(),
                    Some(b) => {
                        let mut all = vec![];
                        for r in &b.agents {
                            match self.bind_agent(r) {
                                Ok(bound) => all.push(bound.agent.clone()),
                                Err(why) => return (false, format!("judge: {why}")),
                            }
                        }
                        all
                    }
                };
                if judges.is_empty() {
                    return (false, "no judge answered".into());
                }
                // A step judged only now and then: this run may not be one
                // of those judged.
                let sampled = match by.as_ref().and_then(|b| b.sample.as_ref()) {
                    Some(s) => match self.sample_gate(en, s) {
                        Some(state) => Some((s.clone(), state)),
                        None => {
                            self.picking.skipped = true;
                            return (true, String::new());
                        }
                    },
                    None => None,
                };
                // What the judges are shown besides the result: pictures,
                // and the words that stand for what is not (a transcript).
                let mut kit = match self.kit_of(by.as_ref()) {
                    Ok((kit, words)) => {
                        prompt.push_str(&words);
                        kit
                    }
                    Err(why) => return (false, why),
                };
                let cascade = by.as_ref().is_some_and(|b| b.cascade);
                let need = if cascade {
                    1
                } else {
                    by.as_ref()
                        .map(|b| b.needed())
                        .unwrap_or(1)
                        .clamp(1, judges.len())
                };
                let (mut yes, mut no) = (0usize, 0usize);
                let mut votes: Vec<Value> = vec![];
                let mut reasons: Vec<String> = vec![];
                // A cascade: the verdict of the judge asked last, and the
                // words it gave.
                let mut last: Option<(bool, String)> = None;
                let mut decided_by: Option<String> = None;
                for (i, j) in judges.iter().enumerate() {
                    if cascade {
                        if decided_by.is_some() {
                            break;
                        }
                    } else if yes >= need || judges.len() - no < need {
                        // Decided: enough have said yes, or too many no for the
                        // quorum to be reached. The rest are not asked, nor paid.
                        break;
                    }
                    let next = i + 1 < judges.len();
                    kit.sure = cascade && next;
                    let (said, why, sure) = match self.ask_judge(j, i, task, &prompt, output, &kit)
                    {
                        Ok(s) => s,
                        Err(why) => {
                            // Not paid for, not asked: counts as a no.
                            no += 1;
                            votes.push(json!({"judge": j.name, "verdict": null}));
                            reasons.push(why.clone());
                            last = Some((false, why));
                            continue;
                        }
                    };
                    match said {
                        Some(true) => {
                            yes += 1;
                            let mut v = json!({"judge": j.name, "verdict": true});
                            if sure == Some(false) {
                                v["sure"] = json!(false);
                            }
                            // Unsure of a yes, and another judge to ask: it is asked.
                            if cascade && sure == Some(false) && next {
                                v["escalated"] = json!(true);
                            } else if cascade {
                                decided_by = Some(j.name.clone());
                            }
                            votes.push(v);
                            last = Some((true, String::new()));
                        }
                        Some(false) => {
                            no += 1;
                            let mut v = json!({"judge": j.name, "verdict": false, "why": why});
                            if sure == Some(false) {
                                v["sure"] = json!(false);
                            }
                            if cascade && next {
                                v["escalated"] = json!(true);
                            } else if cascade {
                                decided_by = Some(j.name.clone());
                            }
                            votes.push(v);
                            let who = if judges.len() > 1 {
                                format!("{}: ", j.name)
                            } else {
                                String::new()
                            };
                            let line = if why.is_empty() {
                                String::new()
                            } else {
                                format!("{who}{why}")
                            };
                            if cascade {
                                // The last asked decides, and says why.
                                reasons.clear();
                            }
                            if !line.is_empty() && !reasons.contains(&line) {
                                reasons.push(line);
                            }
                            last = Some((false, why));
                        }
                        None => {
                            no += 1;
                            let mut v = json!({"judge": j.name, "verdict": null});
                            if cascade && next {
                                v["escalated"] = json!(true);
                            } else if cascade {
                                decided_by = Some(j.name.clone());
                            }
                            votes.push(v);
                            let line = if judges.len() > 1 {
                                format!("{} gave no answer", j.name)
                            } else {
                                "no judge answered".into()
                            };
                            if cascade {
                                reasons.clear();
                            }
                            reasons.push(line.clone());
                            last = Some((false, line));
                        }
                    }
                }
                let ok = if cascade {
                    last.as_ref().is_some_and(|(v, _)| *v)
                } else {
                    yes >= need
                };
                if by.is_some() {
                    let mut vote = json!({
                        "quorum": need, "judges": judges.len(), "yes": yes, "no": no,
                        "passed": ok, "votes": votes,
                        "skipped": judges.iter().skip(votes.len()).map(|j| j.name.clone()).collect::<Vec<_>>(),
                    });
                    if cascade {
                        vote["cascade"] = json!(true);
                        vote["decided_by"] =
                            json!(decided_by.or_else(|| judges.last().map(|j| j.name.clone())));
                        vote.as_object_mut().map(|m| m.remove("quorum"));
                    }
                    self.last_vote = Some(vote);
                }
                if let Some((s, state)) = sampled {
                    self.sample_verdict(&s, &state, ok);
                }
                if ok {
                    (true, String::new())
                } else {
                    (false, reasons.join("; "))
                }
            }
        }
    }

    /// One judge's turn: asked of its model (or read back from the journal
    /// when this very question was put at this very step), paid for in its own
    /// name, masked and held back as that agent's policy says. Err: not asked.
    /// What comes back: its verdict, its reason, and whether it was sure
    /// (None: not asked, or not said).
    fn ask_judge(
        &mut self,
        j: &AgentDecl,
        i: usize,
        task: &str,
        prompt: &str,
        output: &Value,
        kit: &crate::host::JudgeKit,
    ) -> Result<(Option<bool>, String, Option<bool>), String> {
        let key = {
            let mut n = format!("{}\u{0}{prompt}\u{0}{output}", j.name);
            // Asked with pictures, or for how sure it is, it is asked
            // another question: not one an earlier answer stands for.
            for m in &kit.media {
                if let crate::host::Attachment::File { bytes, .. } = m {
                    n.push_str(&format!(
                        "\u{0}media:{:08x}",
                        crate::journal::key_of(&[&String::from_utf8_lossy(bytes)])
                    ));
                } else {
                    n.push_str(&format!("\u{0}media:{}", m.name()));
                }
            }
            if kit.sure {
                n.push_str("\u{0}sure");
            }
            // A judge behind `http` is shown what the task was given: asked
            // of other words, it is asked another question.
            if j.provider == "http" && !kit.inputs.is_null() {
                n.push_str(&format!("\u{0}inputs:{}", kit.inputs));
            }
            format!("{:08x}", crate::journal::key_of(&[&n]))
        };
        let (at, attempt) = self.judge_at.clone();
        // Asked already, and answered: read back. No model, no cost.
        if !at.is_empty() {
            let back = self.journal.with(|jr| {
                jr.at(&at)
                    .rev()
                    .find(|e| {
                        e["kind"] == "agent.turn"
                            && e["data"]["judge"] == true
                            && e["data"]["key"] == key.as_str()
                            && e["data"]["verdict"].is_boolean()
                    })
                    .map(|e| e["data"].clone())
            });
            if let Some(d) = back {
                let again = json!({
                    "judge": true, "agent": j.name, "model": j.model, "provider": j.provider, "key": key, "text": prompt, "calls": [], "ms": 0,
                    "verdict": d["verdict"], "why": d["why"], "sure": d["sure"], "replayed": true,
                    "input_tokens": 0, "output_tokens": 0, "money": money(j, 0, 0),
                });
                self.judge_turns.push(again);
                return Ok((
                    d["verdict"].as_bool(),
                    d["why"].as_str().unwrap_or("").to_string(),
                    d["sure"].as_bool(),
                ));
            }
        }
        // A picture is not text: what the policy masks or denies cannot be
        // taken out of one, so a judge under such a policy is not shown any.
        if !kit.media.is_empty() {
            if let Some(why) = crate::media::cannot_see(self.file, j) {
                return Err(format!("judge `{}` cannot be shown media: {why}", j.name));
            }
        }
        if let Some(why) = self.over_limit() {
            return Err(why);
        }
        // A judge is a model turn like another: it is paid for.
        self.reserve(j)?;
        // A judge is a model that reads the words too: masked as its own
        // turns are, and not asked at all what its policy does not let that
        // model have.
        let mut masker =
            crate::data_policy::Masker::new(crate::data_policy::masked(self.file, &j.name));
        let prompt = masker.text(prompt);
        let output = masker.value(output);
        let mut told = j.clone();
        told.system = j.system.as_deref().map(|own| masker.text(own));
        let shown = crate::host::JudgeKit {
            media: kit.media.clone(),
            sure: kit.sure,
            inputs: if j.provider == "http" {
                masker.value(&kit.inputs)
            } else {
                Value::Null
            },
        };
        let kit = &shown;
        let deny = crate::data_policy::denied_to_model(self.file, j);
        let mut counts = crate::data_policy::count_in_text(&prompt, &deny);
        for (k, n) in crate::data_policy::count_in_value(&output, &deny) {
            *counts.entry(k).or_insert(0) += n;
        }
        for (k, n) in crate::data_policy::count_in_value(&kit.inputs, &deny) {
            *counts.entry(k).or_insert(0) += n;
        }
        let own = told.system.as_deref().unwrap_or_default();
        for (k, n) in crate::data_policy::count_in_text(own, &deny) {
            *counts.entry(k).or_insert(0) += n;
        }
        let held_back = if counts.is_empty() {
            None
        } else {
            Some(counts)
        };
        if held_back.is_none() && !at.is_empty() {
            let path = self.picking.path.clone();
            let mut asked = asked_of(j, &key);
            asked["what"] = json!("judge");
            self.emit(&at, &path, "turn.asked", attempt, asked);
        }
        let began = Instant::now();
        let said = match &held_back {
            None if kit.media.is_empty() && !kit.sure && kit.inputs.is_null() => self
                .host
                .judge_why(&told, task, &prompt, &output)
                .map(|(pass, why)| Said {
                    pass,
                    why,
                    sure: None,
                }),
            None => (self.host).judge_kit(&told, task, &prompt, &output, kit),
            Some(_) => None,
        };
        let ms = began.elapsed().as_millis() as i64;
        self.charge(0, ms);
        let (input, output_tokens) = self.host.judge_tokens();
        // What a quarantined judge says in words is not carried to anyone:
        // its yes or no is all that leaves it.
        let (verdict, why, sure) = match said {
            Some(s) => (
                Some(s.pass),
                if j.quarantined {
                    String::new()
                } else {
                    reason_line(&s.why)
                },
                s.sure,
            ),
            None => (None, String::new(), None),
        };
        let mut turn = json!({
            "judge": true, "agent": j.name, "model": j.model, "provider": j.provider, "key": key, "text": prompt, "calls": [], "ms": ms,
            "verdict": verdict, "why": why,
            "held_back": held_back.as_ref().map(|c| c.keys().map(|k| k.word()).collect::<Vec<_>>()),
            "input_tokens": input, "output_tokens": output_tokens,
            "money": money(j, input, output_tokens),
        });
        self.charge_money(&turn["money"]);
        if let Some(s) = crate::house::said_settings(j) {
            turn["settings"] = s;
        }
        if kit.sure {
            turn["sure"] = json!(sure);
        }
        if !kit.media.is_empty() {
            turn["media"] = json!(kit
                .media
                .iter()
                .map(|m| m.name().to_string())
                .collect::<Vec<_>>());
        }
        self.judge_turns.push(turn);
        let _ = i;
        Ok((verdict, why, sure))
    }

    /// Whether a file may be read for a model or a judge: in a server, not
    /// any that a text happens to name (`sent.rs`).
    fn readable(&self, path: &str) -> Result<(), String> {
        crate::sent::read_by_a_server(path, self.file, |p| self.named_by_its_owner(p))
    }

    /// Whether whoever began this run, a person or the application, named
    /// this file among its inputs. A run that a caller, another service or a
    /// signal began has no such word.
    fn named_by_its_owner(&self, path: &str) -> bool {
        let of_theirs = match &self.origin {
            Value::Object(m) => m.keys().all(|k| k == "who" || k == "zone"),
            _ => true,
        };
        of_theirs
            && self.journal.with(|j| {
                j.events
                    .first()
                    .is_some_and(|e| crate::sent::says(&e["data"]["inputs"], path))
            })
    }

    /// What a tool answered an agent, kept while its task lasts: what its
    /// checks look at, and which files it was told of.
    fn gathered(&mut self, full: &str, answer: String) {
        if self.is_a_command(full) && !self.file.answers_from_outside(full) {
            fn walk(v: &Value, out: &mut Vec<String>) {
                match v {
                    Value::String(s) if s.len() < 4096 && Path::new(s).is_file() => {
                        out.push(s.clone())
                    }
                    Value::Array(all) => all.iter().for_each(|v| walk(v, out)),
                    Value::Object(m) => m.values().for_each(|v| walk(v, out)),
                    _ => {}
                }
            }
            let said = serde_json::from_str::<Value>(answer.trim())
                .unwrap_or_else(|_| Value::from(answer.trim()));
            walk(&said, &mut self.tool_files);
        }
        self.worked.push(answer);
    }

    /// Whether a tool is a command of this machine, whose answer is its own. A
    /// file it reads out or a row of a database may be anybody's words.
    fn is_a_command(&self, full: &str) -> bool {
        let set = full.split('.').next().unwrap_or("");
        let runs = |e: &crate::ast::Endpoint| e.cli || e.hub || e.command.is_some();
        self.file.tools.iter().any(|e| e.name == set && runs(e))
    }

    /// Whether a tool works on another machine: a service, not a command.
    fn is_elsewhere(&self, full: &str) -> bool {
        let set = full.split('.').next().unwrap_or("");
        self.file
            .tools
            .iter()
            .any(|e| e.name == set && !(e.builtin || e.cli || e.hub || e.db || e.command.is_some()))
    }

    /// The file a result names that is not the agent's to hand over: neither
    /// the program's nor one it was given, by its task, by the run or by a
    /// tool of this machine. A page it read may have told it to.
    fn not_its_file(&self, t: &Task, v: &Value) -> Option<String> {
        let given = |path: &str| {
            self.named_by_its_owner(path)
                || self.tool_files.iter().any(|p| crate::sent::same(p, path))
                || t.reads
                    .iter()
                    .filter_map(|n| self.scopes.iter().rev().find_map(|s| s.get(n)))
                    .any(|v| crate::sent::says(v, path))
        };
        // A name made up, by a model that makes no files.
        let mut gone = None;
        if self.host.live() {
            let _ = crate::sent::each_file(v, &t.out_type, self.file, &mut |v, _| {
                let path = v.as_str().filter(|p| !crate::sent::is_address(p));
                let is_not = |p: &&str| !crate::sent::found(p, self.file).exists();
                if let (None, Some(p)) = (&gone, path.filter(is_not)) {
                    gone = Some(format!(
                        "`{}` names a file, {}, that is not there: hand in the path of one that is, from the program's folder",
                        t.out_name,
                        expr::short(&Value::from(p), 200)
                    ));
                }
                Ok(Value::Null)
            });
        }
        crate::sent::misplaced(v, &t.out_type, self.file, &given).map(|path| {
            format!(
                "`{}` names a file, {}, that is not one of the program's, nor one this task was given: hand in one that was",
                t.out_name,
                expr::short(&Value::String(path), 200)
            )
        })
        .or(gone)
    }

    /// The file a call would send to a service that is not the caller's to
    /// send. An agent (`t`) hands on a file of the program, or one it was
    /// given; the program, any that it may read.
    pub(crate) fn not_to_send(&self, full: &str, args: &Value, t: Option<&Task>) -> Option<String> {
        let (set, _) = full.split_once('.')?;
        if !(self.file.tools.iter()).any(|e| e.name == set && !e.apis.is_empty() && !e.db) {
            return None;
        }
        let known = |path: &str| {
            self.named_by_its_owner(path)
                || t.is_none()
                || self.tool_files.iter().any(|p| crate::sent::same(p, path))
                || (t.iter().flat_map(|t| &t.reads))
                    .filter_map(|n| self.scopes.iter().rev().find_map(|s| s.get(n)))
                    .any(|v| crate::sent::says(v, path))
        };
        let c = self.file.contract(full)?;
        let path = (c.inputs.iter())
            .find_map(|(n, ty)| crate::sent::misplaced(args.get(n)?, ty, self.file, &known));
        if let Some(path) = path {
            return Some(format!(
                "{} is not a file of the program, nor one this task was given: it is not sent",
                expr::short(&Value::String(path), 200)
            ));
        }
        let mut why = None;
        for (n, ty) in &c.inputs {
            let v = args.get(n).unwrap_or(&Value::Null);
            let _ = crate::sent::each_file(v, ty, self.file, &mut |v, _| {
                if let (None, Some(path)) = (&why, v.as_str()) {
                    let owner = |p: &str| self.named_by_its_owner(p);
                    why = crate::sent::read_by_a_server(path, self.file, owner).err();
                }
                Ok(Value::Null)
            });
        }
        why
    }

    /// What a tool answered, as its type. A tool elsewhere may give the
    /// address of a file, or a file itself (which is kept): not the path of
    /// one of this machine's.
    pub(crate) fn answer_as(&self, full: &str, v: &Value, ty: &Type) -> Result<Value, String> {
        // A tool that answers a text answers one: `null`, printed, is not none.
        let gives = self.file.contract(full).and_then(|c| c.output.as_ref());
        let ty = match (ty, gives) {
            (Type::Optional(t), Some(Type::Text)) if v.is_string() => t,
            _ => ty,
        };
        let v = expr::conform_answer(v, ty, self.file)?;
        if self.is_elsewhere(full) && self.host.live() {
            if let Some(path) = crate::sent::misplaced(&v, ty, self.file, &|_| false) {
                return Err(format!(
                    "it names a file of this machine, {}, and `{full}` works on another: such a tool gives the address of a file, or the file itself",
                    expr::short(&Value::String(path), 200)
                ));
            }
        }
        Ok(v)
    }

    /// What `with [...]` shows the judges now: the values it names, as
    /// pictures to look at and words to read.
    fn shown_to_judges(
        &mut self,
        e: &Expr,
        src: &str,
    ) -> Result<(Vec<crate::host::Attachment>, Vec<Value>), String> {
        let named = match e {
            Expr::List(items) => items.iter().collect(),
            one => vec![one],
        };
        let mut items: Vec<Value> = vec![];
        for x in named {
            // `with [handbook]`, of a task that says `knows: [handbook top
            // 2]`: the passages it was given, and not their names alone.
            if let Some(found) = self.passages_of(x) {
                items.extend(found);
                continue;
            }
            let v = self
                .eval(x)
                .map_err(|m| format!("judge: `with {src}`: {m}"))?;
            // Several pictures, or several texts, are each shown; a list of
            // anything else is one thing to read.
            match v {
                Value::Null => {}
                Value::Array(of) if of.iter().all(Value::is_string) => items.extend(of),
                one => items.push(one),
            }
        }
        for path in items.iter().filter_map(|v| v.as_str()) {
            if crate::media::named_as(path, &crate::media::IMAGE) {
                self.readable(path).map_err(|m| format!("judge: {m}"))?;
            }
        }
        crate::media::shown(&items, self.file.root.as_deref(), self.host.live())
            .map_err(|m| format!("judge: {m}"))
    }

    /// What the judges of a check have besides the question: the values the
    /// task was given, the pictures its `with` names, and, as words to put
    /// after the question, the texts it names.
    fn kit_of(
        &mut self,
        by: Option<&crate::ast::JudgeBy>,
    ) -> Result<(crate::host::JudgeKit, String), String> {
        let mut kit = crate::host::JudgeKit {
            inputs: self.judge_inputs.clone(),
            ..Default::default()
        };
        let mut said = String::new();
        if let Some((e, src)) = by.and_then(|b| b.with.as_ref()) {
            let (media, words) = self.shown_to_judges(e, src)?;
            kit.media = media;
            for w in words {
                said.push_str("\n\nShown with the result:\n");
                said.push_str(&expr::one_line(&w.to_string()));
            }
        }
        Ok((kit, said))
    }

    /// What an agent's model is shown of some files (`seen.rs`): those its
    /// task reads, or those a tool handed back (`from_tool`: only files
    /// under the program's folder or the engine's `out/`, and not files of
    /// text, which a tool names without showing). A recording it cannot be
    /// sent is written down by the agent its `hears:` names.
    fn show_files(
        &mut self,
        agent: &AgentDecl,
        a: &str,
        values: &[String],
        from_tool: bool,
    ) -> Result<crate::seen::Shown, String> {
        let file: &File = self.file;
        let ear = agent.hears.as_deref().and_then(|h| file.agent(h));
        let ear = ear.map(crate::ast::AgentDecl::here);
        let mut showing = crate::seen::Showing::for_agent(file, agent, self.host.live());
        if from_tool {
            let root = file.root.clone().unwrap_or_else(|| PathBuf::from("."));
            let out = crate::seen::out_dir(file.root.as_deref());
            let _ = std::fs::create_dir_all(&out);
            showing.within = [root.clone(), out, root.join("out")]
                .into_iter()
                .filter_map(|p| p.real().ok())
                .collect();
            showing.skip_text = true;
        }
        let mut hear = |path: &Path| -> Result<String, String> {
            match &ear {
                Some(ear) => self.hear_file(ear, a, path),
                None => Err("no agent writes down speech here".into()),
            }
        };
        if ear.is_some() {
            showing.hear = Some(&mut hear);
        }
        // A tool that names a file that is not there has shown nothing.
        let values: Vec<String> = if from_tool {
            values
                .iter()
                .filter(|v| {
                    let p = Path::new(v.as_str());
                    p.is_file() || file.root.as_ref().is_some_and(|r| r.join(p).is_file())
                })
                .cloned()
                .collect()
        } else {
            values.to_vec()
        };
        showing.show(&values)
    }

    /// What a recording says, as the agent that hears writes it down; read
    /// back from the journal when this very recording was heard before.
    fn hear_file(&mut self, ear: &AgentDecl, a: &str, path: &Path) -> Result<String, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let digest = crate::seen::sha256(&bytes);
        let n = key_of(&[&digest, &ear.name]);
        if let Some(ev) = self.journal.recorded(a, "file.heard", n) {
            if let Some(text) = ev["data"]["text"].as_str() {
                return Ok(text.to_string());
            }
        }
        let inputs = json!({"recording": path.to_string_lossy()});
        let reads = vec!["recording".to_string()];
        let tools = [ToolSpec {
            name: "submit".into(),
            description: "Hand in what the recording says.".into(),
            schema: json!({"type": "object", "properties": {"text": {"type": "string"}}, "required": ["text"]}),
        }];
        let key = format!("{}:{a}:heard-{}", self.run_id, &digest[..16]);
        let mut asked = asked_of(ear, &key);
        asked["what"] = json!("hear");
        asked["file"] = json!(path.file_name().map(|n| n.to_string_lossy()));
        self.emit(a, a, "turn.asked", n, asked);
        let turn = self
            .host
            .turn(&TurnRequest {
                agent: ear,
                path: a,
                task: "hear",
                attempt: 1,
                turn: 0,
                system: "",
                goal: "",
                reads: &reads,
                wants: &Type::Text,
                asked: None,
                conversation: None,
                messages: &[Msg::User("Write down what the recording says.".into())],
                tools: &tools,
                inputs: &inputs,
                scope: &Value::Null,
                stuck: 0,
                given: &Value::Null,
                key: &key,
                halt: &self.halt.clone(),
                begun: None,
                media: &[],
                same: Default::default(),
            })
            .map_err(|e| {
                format!(
                    "`{}` could not write down {}: {e}",
                    ear.name,
                    path.display()
                )
            })?;
        let text = turn
            .calls
            .first()
            .and_then(|c| c.args["text"].as_str())
            .map(String::from)
            .unwrap_or(turn.text);
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let p = a.to_string();
        self.emit(
            a,
            &p,
            "file.heard",
            n,
            json!({"file": name, "path": path.to_string_lossy(), "sha256": digest, "by": ear.name, "text": text}),
        );
        Ok(text)
    }

    /// Whether this run is judged by a step that is judged only now and
    /// then. Decided once for the step and the attempt, from what the board
    /// holds of the step's record, and written on the journal before it is
    /// acted on: asked again after a crash, the journal answers. Some: judge
    /// it, with what is needed to note the verdict. None: not this one.
    fn sample_gate(&mut self, en: &Ensure, s: &Sample) -> Option<(String, String)> {
        let (a, n) = self.judge_at.clone();
        let board = self.board.clone();
        let (task, def) = self.picking.step.clone();
        if a.is_empty() {
            return Some((String::new(), String::new()));
        }
        let src = en.src();
        let nk = crate::journal::key_of(&[&src, &n.to_string()]);
        let id = crate::sampling::id(&task, def, &src);
        let key = format!(
            "{}:{a}:{n}:{:08x}",
            self.run_id,
            crate::journal::key_of(&[&src])
        );
        // Decided already for this attempt: not decided again.
        if let Some(ev) = self.journal.recorded(&a, "judge.sampled", nk) {
            return (ev["data"]["decision"] == "judged").then_some((id, key));
        }
        // Passed over in an earlier attempt of this run: it stays so.
        let before = self.journal.with(|j| {
            j.at(&a)
                .rev()
                .find(|e| e["kind"] == "judge.sampled" && e["data"]["ensure"] == src.as_str())
                .map(|e| e["data"]["decision"].clone())
        });
        let rec = board
            .as_ref()
            .map(|b| crate::sampling::read(&**b, &id))
            .unwrap_or_default();
        let (judged, why) = match (&before, &board) {
            (_, None) => (
                true,
                "nothing keeps a record of judged runs here".to_string(),
            ),
            (Some(d), _) if d == "skipped" => (
                false,
                "not judged for this run in an earlier attempt".to_string(),
            ),
            // What it wrote to the record then counts this run as judged: it
            // would be the next one's turn.
            (Some(_), _) => (true, "judged in an earlier attempt of this run".to_string()),
            _ => crate::sampling::decide(s, &rec, &self.run_id, &format!("{a}:{src}")),
        };
        let p = self.picking.path.clone();
        self.emit(
            &a,
            &p,
            "judge.sampled",
            nk,
            crate::sampling::event(&src, s, &rec, judged, &why),
        );
        if let (Some(b), true) = (&board, before.as_ref().is_none_or(|d| d != "skipped")) {
            crate::sampling::decided(&**b, &format!("{key}#decided"), &id, &rec, judged, n <= 1);
        }
        judged.then_some((id, key))
    }

    /// The verdict of a judged run is added to the step's record: a yes
    /// to its streak, a no (or none) ends it and puts the runs that follow
    /// back under a judge.
    fn sample_verdict(&mut self, s: &Sample, state: &(String, String), ok: bool) {
        let (id, key) = state;
        if id.is_empty() {
            return;
        }
        if let Some(b) = &self.board {
            crate::sampling::judged(&**b, &format!("{key}#verdict"), id, s, ok);
        }
    }

    // ---- tasks ----

    /// The answer of one of the engine's own tools, or nothing where another
    /// answers for it. What the run did is on the disk before one that acts,
    /// and a file is changed once however often its call is made again.
    fn own_tool(
        &mut self,
        (a, p): (&str, &str),
        agent: Option<&str>,
        full: &str,
        args: &Value,
        reads: &Value,
        call: (&str, u32, bool),
    ) -> Option<Result<Value, String>> {
        if self.host.answers_for(full) {
            return None;
        }
        let name = full.strip_prefix("leash.")?;
        let writes = self.host.writes_files();
        let _changing = crate::files::WRITERS
            .contains(&name)
            .then(|| crate::changing::Changing::by(&self.journal, (a, p), call, self.unrecorded));
        if writes && name.starts_with("run_") {
            self.journal.settle();
        }
        crate::builtin::call_reading_in(
            full,
            args,
            reads,
            self.file.root.as_deref(),
            writes,
            crate::egress::sandbox_for(self.file, agent).as_ref(),
        )
    }

    /// A tool called by the host, told first which run, step and agent the
    /// call is for.
    pub(super) fn tool_from(
        &mut self,
        a: &str,
        agent: Option<&str>,
        full: &str,
        args: &Value,
        key: &str,
    ) -> Result<Value, String> {
        let run = self.run_id.clone();
        self.host.called_from(&run, a, agent);
        let acting = self.acting(full)?;
        if crate::ap2::covers(self.file, full) {
            let yes = self.yes_to(a, full, args);
            self.host.agreed(yes);
        }
        if self.file.in_a_container(full) {
            let (cut_off, resumed) = self.journal.with(|j| {
                let mut cut = false;
                for (i, e) in j.placed(a) {
                    let d = &e["data"];
                    if e["kind"] == "tool.called" && d["key"] == key {
                        cut = i < j.loaded;
                    } else if e["kind"] == "tool.returned"
                        && d["tool"] == full
                        && (d["key"].is_null() || d["key"] == key)
                    {
                        cut = false;
                    }
                }
                (cut, j.loaded > 0)
            });
            self.host.in_a_container(cut_off, resumed);
        }
        // What only reads is not waited for once another way of its race has
        // won; what a call does is done, and its answer belongs on record.
        let reads = !crate::unrecorded::let_finish(self.file, full);
        let race = reads.then(|| crate::quiet::Racing::with(&self.halt));
        let whole = crate::amount::Whole::when(agent.is_none());
        // What was sent again before is of another call.
        self.host.resent();
        self.service_tried(a, full, key)?;
        self.host.on_account(acting.as_ref());
        if !reads {
            self.journal.settle();
        }
        let answer = self.host.tool_keyed(full, args, key);
        self.host.on_account(None);
        let answer = answer.and_then(|v| self.secrets_apart(full, v));
        drop((race, whole));
        let failed = answer.as_ref().err().map(String::as_str);
        self.service_answered(a, full, key, failed);
        let beside = [
            ("tool.resent", self.host.resent()),
            ("payment.signed", self.host.paid()),
            ("mandate.signed", self.host.signed_for()),
        ];
        for (kind, what) in beside {
            let Some(mut what) = what else { continue };
            what["tool"] = json!(full);
            what["agent"] = json!(agent);
            let path = self.journal.with(|j| {
                let last = j.at(a).next_back();
                last.and_then(|e| e["path"].as_str())
                    .unwrap_or("")
                    .to_string()
            });
            let n = crate::journal::key_of(&[key, what["state"].as_str().unwrap_or("")]);
            self.emit(a, &path, kind, n, what);
        }
        answer
    }

    /// The people whose yes to this very call, all its inputs the same, is
    /// on the journal: their role, their name if they have one, and when. A
    /// call a rule let go alone has none.
    fn yes_to(&self, a: &str, full: &str, args: &Value) -> Value {
        let call = crate::ap2::call_digest(full, args);
        self.journal.with(|j| {
            let asked: Vec<&Value> = j
                .at(a)
                .filter(|e| e["kind"] == "ask.waiting")
                .filter(|e| e["data"]["context"]["call"] == call)
                .map(|e| &e["data"]["id"])
                .collect();
            j.of_kind("ask.answered")
                .filter(|e| e["data"]["answer"] == "approve")
                .filter(|e| asked.contains(&&e["data"]["id"]))
                .map(|e| {
                    let mut yes = json!({"role": e["data"]["by"], "at": e["ts"]});
                    if !e["data"]["who"].is_null() {
                        yes["who"] = e["data"]["who"].clone();
                    }
                    yes
                })
                .collect()
        })
    }

    fn task(&mut self, t: &'a Task, addr: &str, path: &str, idx: &str) -> R<()> {
        let whole = t.needs.is_empty() && t.unless.is_empty();
        if !whole && !self.needs_met(t, addr, path, idx)? {
            return Ok(());
        }
        let a = format!("{addr}.{}{idx}", t.num);
        let p = format!("{path}/{}{idx}", t.name);
        self.notes_of_its_tools(&a);
        if t.kept.is_empty() {
            let ended = self.ended_there(&a);
            self.task_run(t, addr, path, idx)?;
            if ended {
                self.once_more(|me| me.after_task(t, &a, &p));
            }
            return self.said_by_task(t, &a, &p);
        }
        // Done already: what it proposed to write is on its line, and is
        // written if the run stopped before it was.
        if self.journal.done(&a).is_some() {
            let ended = self.ended_there(&a);
            self.task_run(t, addr, path, idx)?;
            self.kept_finish(&a, &p)?;
            if ended {
                self.once_more(|me| me.after_task(t, &a, &p));
            }
            return self.said_by_task(t, &a, &p);
        }
        self.stop_task(t, &a, &p)?;
        let mut saved = vec![];
        let begun = self.kept_begin(t, &a, &p, &mut saved);
        let r = match begun {
            Ok(()) => self.task_run(t, addr, path, idx),
            Err(e) => Err(e),
        };
        let r = r.and_then(|()| self.said_by_task(t, &a, &p));
        self.kept_end(saved);
        r
    }

    /// What a task's `require`s say, in the order they are written: whether it
    /// is played. One that has begun is not asked again, however things stand
    /// since.
    fn needs_met(&mut self, t: &'a Task, addr: &str, path: &str, idx: &str) -> R<bool> {
        let a = format!("{addr}.{}{idx}", t.num);
        let begun = self
            .journal
            .with(|j| j.at(&a).any(|e| e["kind"] == "task.started"));
        if begun || self.journal.done(&a).is_some() {
            return Ok(true);
        }
        let mut from = 0;
        for u in &t.unless {
            self.steps(&t.needs[from..u.after], addr, path, idx)?;
            from = u.after;
            self.stop_here()?;
            if self.ev(&u.on)? != Value::Bool(true) {
                let p = format!("{path}/{}{idx}", t.name);
                let why = format!("`require {}` does not hold", u.src);
                self.task_skipped(t, &a, &p, 0, &why)?;
                return Ok(false);
            }
        }
        self.steps(&t.needs[from..], addr, path, idx)?;
        Ok(true)
    }

    /// The run under whose name this step asks its tools.
    fn asks_as(&self, addr: &str) -> &str {
        self.asked_as.get(addr).unwrap_or(&self.run_id)
    }

    /// What a person put in the place of what a `let` gives when the run was
    /// forked (`leash fork --set`): that value, held to its type then.
    fn let_by_fork(&self, name: &str, addr: &str, idx: &str) -> Option<Value> {
        self.journal.with(|j| {
            j.of_kind("run.forked").rev().find_map(|e| {
                let mut all = e["data"]["set"].as_array().into_iter().flatten();
                all.rfind(|s| s["let"] == *name && s["addr"] == *addr && s["idx"] == *idx)
                    .map(|s| s["now"].clone())
            })
        })
    }

    /// What a person put in the place of what a `run` handed in when the run
    /// it is in was forked (`leash fork --set`).
    fn handed_by_fork(&self, addr: &str) -> Option<Value> {
        self.journal.with(|j| {
            j.of_kind("run.forked").rev().find_map(|e| {
                let mut all = e["data"]["set"].as_array().into_iter().flatten();
                all.rfind(|s| s["run"] == *addr).map(|s| s["now"].clone())
            })
        })
    }

    /// What a `run` hands in without being played, where the run was forked
    /// past it: it had not ended there.
    fn given_by_fork(&self, addr: &str) -> Option<Value> {
        self.journal.with(|j| {
            j.of_kind("run.forked").rev().find_map(|e| {
                let mut all = e["data"]["set"].as_array().into_iter().flatten();
                all.rfind(|s| s["run"] == *addr && s["given"] == true)
                    .map(|s| s["now"].clone())
            })
        })
    }

    /// A result that a person put in the place of the task's when the run was
    /// forked (`leash fork --set`) is held to what the task's own is: once,
    /// where the task stands, with all it can read. What comes after counts
    /// on it.
    fn held_as_set(&mut self, t: &'a Task, v: &Value, a: &str, p: &str) -> R<()> {
        let set = self.journal.with(|j| {
            j.of_kind("run.forked").any(|e| {
                let mut all = e["data"]["set"].as_array().into_iter().flatten();
                all.any(|s| s["addr"] == a && s["now"] == *v)
            })
        });
        if !set || self.journal.recorded(a, "fork.held", 0).is_some() {
            return Ok(());
        }
        self.stop_here()?;
        if let Err(why) = self.validate(t, None, v, a, p, SET_BY_FORK) {
            return Err(Stop::Failed(format!(
                "{p}: what the fork set in the place of its result is refused as the task's own would be: {why}"
            )));
        }
        self.emit(a, p, "fork.held", 0, json!({"output": v}));
        Ok(())
    }

    fn task_run(&mut self, t: &'a Task, addr: &str, path: &str, idx: &str) -> R<()> {
        let a = format!("{addr}.{}{idx}", t.num);
        let p = format!("{path}/{}{idx}", t.name);
        if let Some(v) = self.journal.done(&a) {
            self.held_as_set(t, &v, &a, &p)?;
            self.bind(&t.out_name, v);
            return Ok(());
        }
        self.stop_task(t, &a, &p)?;
        let level = t.autonomy.unwrap_or(*self.autonomy.last().unwrap());
        let deciders = self.decide.last().cloned().unwrap_or_default();
        if level == Autonomy::Ask {
            let label = t.label.clone().unwrap_or_else(|| t.name.clone());
            let ans = self.ask(
                &format!("{a}#approve"),
                &a,
                &p,
                0,
                &deciders,
                &format!("Approve \"{label}\" before it runs"),
                &["approve", "reject"],
                Value::Null,
                None,
            )?;
            if ans["answer"] != "approve" {
                // The person who said no knows.
                self.heard();
                let why = scope::said(crate::journal::why_not(&ans));
                return self.task_failed(&a, &p, &format!("rejected before it ran{why}"));
            }
        }
        self.around(true, Target::Task, &a, &p);

        let around: Vec<&'a [Action]> = self
            .hooks
            .iter()
            .rev()
            .filter_map(|h| match *h {
                Hook::OnFail(acts, _) => Some(acts.as_slice()),
                _ => None,
            })
            .collect();
        // The agent the task names, given what the task gives it, or the
        // one its workflow names.
        let first: Arc<Bound> = match &t.by {
            Some(r) => match self.bind_agent(r) {
                Ok(agent) => agent,
                Err(why) => return self.task_failed(&a, &p, &why),
            },
            None => match self.agents.last() {
                Some(agent) => agent.clone(),
                None => return self.task_failed(&a, &p, "no agent for this task"),
            },
        };
        // An agent the compiler could not name (it was handed over as a
        // value) holds the task to its house rules now.
        let whole: &'a Task = t;
        let t: &'a Task = crate::house::held(t, &first.agent, self.file);
        // What happens when it fails: what the task says, else what its
        // agent says, else what the workflows around it say, innermost first.
        let file: &'a File = self.file;
        // A level's plain `on fail` is what plays for every failure that has
        // no section of its own; a level that only has sections for kinds
        // says nothing of the rest, and the next level is read for them.
        let own_all: Option<&'a [Action]> = t.on_fail.as_deref();
        let theirs_all: Option<&'a [Action]> = file.agent_policy(&first.agent.name);
        let own = plain_level(own_all);
        let theirs = plain_level(theirs_all);
        let inherited = around.iter().find_map(|l| plain_level(Some(l)));
        // Every level, nearest first, for a failure that has a kind.
        let mut levels: Vec<Level<'a>> = vec![];
        if let Some(l) = own_all {
            levels.push(Level {
                acts: l,
                agent_owned: false,
            });
        }
        if let Some(l) = theirs_all {
            levels.push(Level {
                acts: l,
                agent_owned: true,
            });
        }
        levels.extend(around.iter().map(|l| Level {
            acts: l,
            agent_owned: false,
        }));
        self.levels = levels.clone();
        // With none of them: tried again twice, then the run fails with
        // the reason, and whoever started it is told.
        let mut policy: &'a [Action] = own.or(theirs).or(inherited).unwrap_or(&UNSAID);
        // An agent's own words to people read what the agent was given.
        let mut owner: Option<Arc<Bound>> =
            (own.is_none() && theirs.is_some()).then(|| first.clone());
        // The climb: the task's agent, then each `escalate to`, in the
        // order written. An agent it reaches that has an `on fail` of its
        // own plays it from there, unless the task wrote one itself: its
        // attempts, whoever it hands the task up to, and who is told.
        let attempts_of = |acts: &[Action]| -> u32 {
            1 + acts
                .iter()
                .map(|x| if let Action::Retry(n) = x { *n } else { 0 })
                .sum::<u32>()
        };
        let mut rungs: Vec<Rung<'a>> = vec![Rung {
            agent: first.clone(),
            attempts: attempts_of(policy),
            policy,
            owner: owner.clone(),
        }];
        let mut took_over: Vec<String> = owner.iter().map(|o| o.agent.name.clone()).collect();
        'climb: loop {
            for act in policy {
                let Action::Escalate(r) = act else { continue };
                // What it is given: for a workflow's `on fail`, settled as
                // the workflow began; for an agent's, read from what that
                // agent was given; for the task's own, read here.
                let held = self
                    .raised
                    .iter()
                    .rev()
                    .find(|(at, _)| *at == r as *const AgentRef as usize)
                    .map(|(_, agent)| agent.clone());
                let next = match (held, &owner) {
                    (Some(agent), _) => Ok(agent),
                    // An agent's own `on fail` reads what that agent was
                    // given: values for whoever takes over, or the agent
                    // itself when it was given one.
                    (None, Some(o)) if !r.args.is_empty() || r.handed => {
                        let around = std::mem::replace(&mut self.scopes, vec![o.values.clone()]);
                        let made = self.bind_agent(r);
                        self.scopes = around;
                        made
                    }
                    _ => self.bind_agent(r),
                };
                let next = match next {
                    Ok(agent) => agent,
                    Err(why) => {
                        return self.task_failed(
                            &a,
                            &p,
                            &format!("`escalate to {}`: {why}", r.name),
                        )
                    }
                };
                let its_own = plain_level(file.agent_policy(&next.agent.name));
                if let (None, Some(acts)) = (own, its_own) {
                    if took_over.contains(&next.agent.name) {
                        return self.task_failed(
                            &a,
                            &p,
                            &format!(
                                "`escalate to {}`: the task has already been with it",
                                r.name
                            ),
                        );
                    }
                    took_over.push(next.agent.name.clone());
                    policy = acts;
                    owner = Some(next.clone());
                    rungs.push(Rung {
                        agent: next,
                        attempts: attempts_of(policy),
                        policy,
                        owner: owner.clone(),
                    });
                    continue 'climb;
                }
                rungs.push(Rung {
                    agent: next,
                    attempts: attempts_of(policy),
                    policy,
                    owner: owner.clone(),
                });
            }
            break;
        }
        // `explore: 3 at least 1`: what there is to pick from. One that is
        // left is the one kept, and no agent is asked; too few, and no agent
        // can do better.
        let mut few: Option<String> = None;
        if let Some(crate::ast::Open::Pick(e)) = &t.open {
            let read = |me: &mut Self, of| me.eval(of).unwrap_or(Value::Null);
            let kept = read(self, &e.kept).as_array().map_or(0, Vec::len);
            few = e.few(kept, &read(self, &e.dropped));
            if few.is_none() && kept == 1 {
                return self.finish(t, &a, &p, json!(1), 0, 0, "nobody", None, level);
            }
        }
        let mut granted = 0u32;
        let mut granted_kind: HashMap<String, u32> = HashMap::new();
        let mut asked = 0u32;
        let mut notified: Vec<String> = vec![];

        // An attempt that began and never ended either waited on a person
        // (a call it made needs a yes) or was cut by a dead process. One
        // that waited goes on as the same attempt once the answer is in: it
        // is not a new attempt and spends nothing of the retries. One that
        // was cut is recorded as such and run again under a new number, so
        // its second life is written in full; it does not count as a
        // failure either.
        let begun = self.journal.started(&a);
        let lives =
            self.journal.failed(&a) + self.journal.interrupted(&a) + self.journal.handed(&a);
        if begun > lives + self.journal.resumed(&a) {
            let (kind, attempt) = if self.journal.paused(&a) {
                ("task.attempt_resumed", lives + 1)
            } else {
                ("task.attempt_interrupted", lives + 1)
            };
            self.emit(&a, &p, kind, begun, json!({"attempt": attempt}));
        }

        loop {
            if let Some(m) = self.journal.broken() {
                return Err(Stop::Failed(m));
            }
            // Nothing is tried, tried again, handed up or asked of a
            // person for a run that was told to stop.
            self.stop_here()?;
            let failed = self.journal.failed(&a);
            // Which of the refused attempts a section of an `on fail` for
            // their kind takes charge of: the plain policy counts only the
            // others. With no sections written, all are the plain policy's.
            let fell = self.journal.with(|j| j.failures(&a));
            let mut taken = vec![];
            for f in &fell {
                taken.push(self.in_charge(&levels, f)?);
            }
            // Each failure is laid to the section that takes it, or to the
            // plain policy; one past a section's retries, where the section
            // says nothing more, is the end of the plain policy's too. Which
            // agent is up is read from it, so a run picked up again goes on
            // with the same one.
            let mut at = 0;
            let mut used = failed.saturating_sub(taken.len() as u32);
            let mut failed_plain = used;
            let mut counts: HashMap<String, u32> = HashMap::new();
            // Those after which no other try would begin in time.
            let mut late: HashMap<String, u32> = HashMap::new();
            let mut handed = false;
            for (i, (c, f)) in taken.iter().zip(&fell).enumerate() {
                handed = false;
                match c {
                    // Not asked at all: nor would it be on a retry.
                    None if f["resting"] == true => {
                        used = (used + 1).max(rungs[at].attempts + granted);
                        failed_plain += 1;
                    }
                    None => {
                        used += 1;
                        failed_plain += 1;
                    }
                    Some(c) => {
                        let n = counts.entry(c.counted()).or_default();
                        *n += 1;
                        let r = self.retries(c.acts, f)?;
                        let nth = failed.saturating_sub((fell.len() - i - 1) as u32);
                        let waits = r.waits_ms(f, *n, &format!("{}/{a}", self.run_id));
                        let over = self.too_late(&a, nth, r.limit, waits, i + 1 == fell.len());
                        if over {
                            *late.entry(c.counted()).or_default() += 1;
                        }
                        if failure::hands_on(c.acts) && (over || *n > r.count) {
                            handed = true;
                            used = (used + 1).max(rungs[at].attempts);
                        }
                    }
                }
                // Another agent has the retries of each section anew.
                if at + 1 < rungs.len() && used >= rungs[at].attempts {
                    at += 1;
                    used = 0;
                    counts.clear();
                    late.clear();
                }
            }
            // A person said no to a call of this task: trying again would
            // only ask the model to get round them. Found with a real model,
            // which spent four attempts explaining that it could not.
            self.expire_approvals(&a);
            let calls = self.journal.approvals(&a);
            let refused: Vec<String> = calls
                .iter()
                .filter(|ap| ap.answer.as_deref() == Some("reject"))
                // Unanswered, and the policy lets the call go: not a no.
                .filter(|ap| !(ap.timed_out && crate::policy_scope::skips(self.file, &ap.tool)))
                // A no the agent hears and goes on after (`refused skip`).
                .filter(|ap| !ap.goes_on)
                .map(|ap| {
                    // A time limit is not a person: say which it was.
                    if ap.timed_out {
                        format!("nobody answered in time about its call to {}", ap.tool)
                    } else {
                        format!(
                            "a person refused its call to {}{}",
                            ap.tool,
                            scope::said(ap.why.as_deref())
                        )
                    }
                })
                .collect();
            // A gate that is shut, or a limit that is reached, will not give
            // way because the same call is made again.
            let last = self.journal.last_error(&a);
            let given_up = few.is_some() && failed > 0;
            if given_up {
                at = rungs.len() - 1;
            }
            let shut = last.contains("blocked by gate")
                || last.contains("blocked: the policy allows")
                || last.contains("blocked by egress")
                || last.contains("blocked by the data policy");
            // Nor will another agent get past a person's no or a shut gate.
            let plain_spent = if given_up {
                true
            } else if refused.is_empty() && !shut {
                at + 1 == rungs.len() && used >= rungs[at].attempts + granted
            } else {
                failed_plain > granted
            };
            let up = rungs[at].agent.clone();
            self.climbs = at + 1 < rungs.len();
            // The task goes up a rung: on record once, so a test, `leash
            // status` and the coverage can tell that it was handed up.
            if at > 0
                && used == 0
                && !given_up
                && self
                    .journal
                    .recorded(&a, "task.escalated", at as u32)
                    .is_none()
            {
                self.emit(
                    &a,
                    &p,
                    "task.escalated",
                    at as u32,
                    json!({"from": rungs[at - 1].agent.agent.name, "to": up.agent.name,
                        "rung": at, "after": failed}),
                );
            }
            let policy: &'a [Action] = rungs[at].policy;
            let told_with: Option<HashMap<String, Value>> =
                rungs[at].owner.as_ref().map(|o| o.values.clone());
            let agent: &AgentDecl = &up.agent;
            // The answer came while the run waited: the task fails on it
            // without a model being called to hear the same no.
            let lost = self.journal.interrupted(&a) + self.journal.handed(&a);
            if !refused.is_empty() && failed == 0 && granted == 0 {
                self.emit(
                    &a,
                    &p,
                    "task.attempt_failed",
                    lost + 1,
                    json!({"attempt": lost + 1,
                        "reason": refused[0], "cost": 0, "kind": "other"}),
                );
                continue;
            }
            // The last refusal had a kind, and the policy in force has a
            // section for it: that section says what happens, and not the
            // plain `on fail`.
            let mut last = self.journal.last_failure(&a);
            if last.is_object() {
                last["step"] = json!(t.name);
                last["path"] = json!(p);
                last["at"] = json!(self.file.place(t.line));
            }
            let section = taken
                .last()
                .copied()
                .flatten()
                .filter(|_| refused.is_empty() && !shut && !handed);
            let mut hold: Option<(FailKind, u32, u64)> = None;
            // What plays when the attempts of its kind are spent: the
            // section, or the plain policy.
            let mut spent: Spent<'a> = None;
            match section {
                Some(c) => {
                    let key = c.counted();
                    let n = counts.get(&key).copied().unwrap_or(0);
                    let r = self.retries(c.acts, &last)?;
                    let more = granted_kind.get(&key).copied().unwrap_or(0);
                    let late = late.get(&key).copied().unwrap_or(0);
                    if n <= r.count.saturating_add(more) && late <= more && !given_up {
                        self.tried_enough(&format!("task {}", t.name), n)?;
                        // Each retry is held back as the section says: its
                        // `wait`, and its `backoff` doubled each time.
                        let waits = r.waits_ms(&last, n, &format!("{}/{a}", self.run_id));
                        hold = Some((c.kind, n, waits));
                    } else {
                        let told = c.agent_owned.then(|| first.values.clone());
                        spent = Some((c.acts, told, Some(c)));
                    }
                }
                None if plain_spent => {
                    spent = Some((policy, told_with.clone(), None));
                }
                None => self.tried_enough(&format!("task {}", t.name), failed)?,
            }
            if let Some((k, n, ms)) = hold {
                if ms > 0 {
                    self.hold(&a, &p, k, failed, n, ms)?;
                }
            }
            if let Some((xpolicy, xtold, charge)) = spent {
                let key = charge.map_or("plain".to_string(), |c| c.counted());
                // The failure says what it was, to whoever is told of it.
                let mut told = xtold.unwrap_or_default();
                let hook = self.hook_of(xpolicy);
                let said = failure_values(&last, &self.journal.last_error(&a));
                self.in_names_of(hook, |me| {
                    for (name, value) in said {
                        if !told.contains_key(name)
                            && !me.scopes.iter().any(|s| s.contains_key(name))
                        {
                            told.insert(name.to_string(), value);
                        }
                    }
                });
                let told_with = Some(told);
                let last_kind = last["kind"].as_str().and_then(FailKind::parse);
                let last_kind = last_kind.unwrap_or(FailKind::Other);
                // One of several candidates: it is one less, and whether
                // that matters is known once all are there.
                if let Some(crate::ast::Open::Candidate) = &t.open {
                    let why = self.journal.last_error(&a);
                    return self.task_failed_as(&a, &p, &why, last_kind);
                }
                // Out of attempts: from here a human hears about it.
                if !notified.contains(&key) {
                    notified.push(key.clone());
                    self.fail_words(xpolicy, told_with.as_ref(), &a, &p);
                }
                let Some((role, msg, choices)) = xpolicy.iter().find_map(|x| match x {
                    Action::Ask(r, m, c) => Some((r, m, c)),
                    _ => None,
                }) else {
                    let why = self.journal.last_error(&a);
                    if failure::skips(xpolicy) {
                        return self.task_skipped(t, &a, &p, failed.max(1), &why);
                    }
                    return self.task_failed_as(&a, &p, &why, last_kind);
                };
                let message = self.in_names_of(hook, |me| me.render_with(msg, told_with.as_ref()));
                // Nothing an answer could change: the person is told.
                if given_up {
                    self.note(&a, &p, role, &message);
                    self.heard();
                    let why = self.journal.last_error(&a);
                    return self.task_failed_as(&a, &p, &why, last_kind);
                }
                let names: Vec<&str> = choices.iter().map(|c| c.name()).collect();
                let context = json!({"task": t.name, "last_error": self.journal.last_error(&a),
                    "kind": last_kind.name()});
                // Asked about the failure, a person knows of it.
                self.heard();
                // One question for a source that is down for several: a
                // credential that lapsed is asked after once, not once a task.
                let source = last["source"].as_str().unwrap_or("");
                let id = match charge {
                    Some(c) if !source.is_empty() => format!("fail:{}:{source}", c.key()),
                    _ => a.clone(),
                };
                let ans = self.ask(
                    &id,
                    &a,
                    &p,
                    asked,
                    std::slice::from_ref(role),
                    &message,
                    &names,
                    context,
                    None,
                )?;
                asked += 1;
                match ans["answer"].as_str() {
                    Some("retry") => match charge {
                        Some(_) => *granted_kind.entry(key).or_default() += 1,
                        None => granted += 1,
                    },
                    // A human's answer is held to the same `ensure` as an agent's.
                    Some("provide") => {
                        let v = ans["value"].clone();
                        let v = self.fixed(t, v, &a, &p, 1000 + asked);
                        if self
                            .validate(t, Some(agent), &v, &a, &p, 1000 + asked)
                            .is_ok()
                        {
                            let by = ans["by"].as_str().unwrap_or("human").to_string();
                            self.finish(t, &a, &p, v, 0, 0, &by, None, level)?;
                            return Ok(());
                        }
                    }
                    _ => return self.task_failed(&a, &p, "aborted by a human"),
                }
                continue;
            }

            // A call waiting for a person's yes: nothing is tried, and no
            // model is called, until an answer is in the journal. Of several
            // calls one model turn made, each goes out on its own yes.
            if calls.iter().any(|ap| ap.answer.is_none()) && !self.journal.newly_answered(&a) {
                return Err(Stop::Waiting);
            }
            let attempt = failed + lost + 1;
            // An attempt that waited on a person is played again from its
            // start: what it writes now comes after what it wrote before.
            if self.journal.resumed(&a) > 0 {
                self.journal.write_past(&a, attempt);
            }
            // Where it changes hands: who has it now, and what was said.
            let (mut desk, up) = match &t.hands {
                None => (None, up),
                Some(h) => match self.desk((t, h), &up, &a) {
                    Ok((desk, up)) => (Some(desk), up),
                    Err(why) => return self.task_failed(&a, &p, &why),
                },
            };
            // A person has the floor, or gives it: no agent is asked.
            if let Some((d, who)) = desk.as_ref().and_then(|d| Some((d, d.person?))) {
                self.a_person_speaks(whole, (d, who), &first.agent.name, (&a, &p))?;
                continue;
            }
            let agent: &AgentDecl = &up.agent;
            let t: &'a Task = match &desk {
                Some(d) if d.speaks => {
                    let made = || Box::new(crate::desks::floor(whole));
                    d.hands.floor.get_or_init(made)
                }
                Some(d) if !d.hands.led => crate::house::held(whole, agent, self.file),
                _ => t,
            };
            self.know_own(t, &agent.name, &a, &p)?;
            // An earlier run had this result, from the same words: no agent
            // is asked.
            let given = json!(up.values);
            if failed == 0 && granted == 0 {
                if let Some((v, by)) = self.reuse_found(t, agent, &given, &a, &p, attempt) {
                    return self.finish(t, &a, &p, v, attempt, 0, &by, Some(agent), level);
                }
            }
            // The time this attempt has, from here: what a person takes to
            // answer is not of it.
            let _due = crate::quiet::Due::of(self.limits_of(t.within.as_ref(), t.quiet.as_ref())?);
            let left_alone = self.left_alone(agent, &a)?;
            let mut resting = left_alone.is_some();
            let mut done = if let Some(why) = left_alone {
                let said = json!({"attempt": attempt, "agent": agent.name, "model": agent.model, "provider": agent.provider, "resting": true});
                self.emit(&a, &p, "task.started", attempt, said);
                self.host.not_asked(&p, attempt);
                Err(Fault::Kinded(why, 0))
            } else if let Some(why) = &few {
                let said = json!({"attempt": attempt, "agent": agent.name, "model": agent.model, "provider": agent.provider, "few": true});
                self.emit(&a, &p, "task.started", attempt, said);
                self.host.not_asked(&p, attempt);
                Err(Fault::Kinded(Failure::of_output(why), 0))
            } else if t.best.is_some() {
                self.attempt_best(t, agent, &given, &a, &p, attempt)
            } else {
                self.attempt(t, agent, &given, &a, &p, attempt, desk.as_mut())
            };
            // Its words on the floor it was given: the floor goes back.
            let spoke = desk.as_ref().is_some_and(|d| d.speaks);
            let mut back = false;
            if let (true, Ok((said, turns))) = (spoke, &done) {
                back = true;
                let to = first.agent.name.clone();
                let why = expr::text(said);
                done = Err(Fault::Handed(
                    desk::Over {
                        to,
                        why,
                        waits: vec![],
                    },
                    *turns,
                ));
            }
            // In a run played again from its record, it is as it was there.
            if let (true, Err(Fault::Kinded(f, _))) = (self.no_sleep, &mut done) {
                if crate::rest::said(&f.reason) {
                    f.kind = FailKind::Unavailable;
                    resting = true;
                }
            }
            if !resting && few.is_none() {
                self.it_answered(agent, &a, &p, attempt, &done)?;
            }
            // What was asked for this attempt is its own: a later check
            // (the workflow's, a person's answer) asks again.
            self.early.clear();
            // Told to stop while it worked: what it did not finish is not a
            // failure of the agent, and nothing is made of it. What it did
            // finish is kept: it was paid for.
            if done.is_err() && self.halted().is_some() {
                return Err(Stop::Cancelled);
            }
            match done {
                Ok((output, turns)) => {
                    self.reuse_keep(t, &a, &output, &agent.name, turns);
                    self.finish(
                        t,
                        &a,
                        &p,
                        output,
                        attempt,
                        turns,
                        &agent.name,
                        Some(agent),
                        level,
                    )?;
                    return Ok(());
                }
                Err(Fault::Budget(why)) => {
                    self.emit(&a, &p, "budget.exceeded", attempt, json!({"reason": why}));
                    self.note_deciders(&a, &p, "Budget spent: the workflow stops here");
                    let why =
                        failure::coded(failure::LIMIT_REACHED, format!("budget exceeded: {why}"));
                    return self.task_failed(&a, &p, &why);
                }
                Err(Fault::Handed(over, turns)) => {
                    let mut data = json!({"attempt": attempt, "from": agent.name, "to": over.to, "why": over.why, "cost": turns});
                    if back {
                        data["back"] = json!(true);
                    }
                    let said = desk.map(|d| d.said).unwrap_or_default();
                    if !said.is_empty() {
                        data["said"] = json!(said);
                    }
                    if !over.waits.is_empty() {
                        let each = over.waits.iter();
                        let each = each.map(|(to, why)| json!({"to": to, "why": why}));
                        data["waits"] = each.collect();
                    }
                    self.emit(&a, &p, "task.handed", attempt, data);
                }
                Err(Fault::Waiting) => return Err(Stop::Waiting),
                Err(Fault::Cancelled) => return Err(Stop::Cancelled),
                Err(Fault::Policy(why)) => {
                    self.emit(&a, &p, "budget.exceeded", attempt, json!({"reason": why}));
                    self.note_deciders(
                        &a,
                        &p,
                        &format!("The program's policy stops the run: {why}"),
                    );
                    let why = failure::coded(failure::LIMIT_REACHED, why);
                    return self.task_failed(&a, &p, &why);
                }
                Err(Fault::Attempt(m, turns)) => {
                    let m = match refused.first() {
                        Some(why) if !m.contains(why.as_str()) => format!("{m} ({why})"),
                        _ => m,
                    };
                    let mut d =
                        json!({"attempt": attempt, "reason": m, "cost": turns, "kind": "other"});
                    if let Some(c) = failure::code_given(&m) {
                        d["code"] = json!(c);
                    }
                    self.emit(&a, &p, "task.attempt_failed", attempt, d)
                }
                Err(Fault::Kinded(f, turns)) => {
                    let m = match refused.first() {
                        Some(why) if !f.reason.contains(why.as_str()) => {
                            format!("{} ({why})", f.reason)
                        }
                        _ => f.reason.clone(),
                    };
                    let mut data = f.data();
                    data["attempt"] = attempt.into();
                    data["reason"] = m.into();
                    data["cost"] = turns.into();
                    if resting {
                        data["resting"] = json!(true);
                    }
                    // `retry 2 in place`: the next attempt of this agent goes
                    // on from the turn that handed the refused result in.
                    if let Some(GoesOn::Refused(turn)) = f.goes_on.as_deref() {
                        let acts = match self.in_charge(&levels, &data)? {
                            Some(c) => c.acts,
                            None => failure::plain(policy),
                        };
                        if failure::in_place(acts) {
                            data["goes_on"] = json!(agent.name);
                            data["handed"] = json!(turn);
                        }
                    }
                    self.emit(&a, &p, "task.attempt_failed", attempt, data)
                }
            }
        }
    }

    fn keeps_rest(&self, step: &str, op: crate::rest::Rop) -> R<Value> {
        let Some(board) = &self.board else {
            return Ok(Value::Null);
        };
        let key = match (self.run_id.as_str(), step) {
            ("", _) | (_, "") => String::new(),
            (run, step) => format!("{run}:{step}"),
        };
        let op = crate::keep::Op::Rest(op);
        self.kept(&**board, &key, &op, self.clock())
            .map_err(Stop::Failed)
    }

    /// `rest: 10m after 5 failures`: whether this agent is left alone now, and
    /// the failure it is for the task.
    fn left_alone(&mut self, agent: &AgentDecl, a: &str) -> R<Option<Failure>> {
        use crate::rest::Rop;
        let Some(rest) = &agent.rest else {
            return Ok(None);
        };
        let name = &agent.name;
        let kept = self.keeps_rest(
            "",
            Rop::Look {
                agent: name.clone(),
            },
        )?;
        if kept["until"].as_u64().is_none() {
            return Ok(None);
        }
        let op = Rop::Try {
            agent: name.clone(),
            who: format!("{}:{a}", self.run_id),
            rest: rest.ms(),
        };
        let said = self.keeps_rest("", op)?;
        if said["mine"] == true {
            return Ok(None);
        }
        let mut f = Failure::of_model(name, "");
        f.kind = FailKind::Unavailable;
        f.reason = crate::rest::words(name, said["until"].as_u64().unwrap_or(0), &kept["why"]);
        Ok(Some(f))
    }

    /// The `api`, or the set of tools, that a tool is of, where it says `rest:`.
    fn rests_of(&self, full: &str) -> Option<(&'a str, &'a crate::rest::Rest)> {
        let (set, _) = full.split_once('.')?;
        let e = self.file.tools.iter().find(|e| e.name == set)?;
        Some((e.name.as_str(), e.rest.as_ref()?))
    }

    /// Why a tool is not called now: its service is left alone.
    fn service_out(&self, full: &str) -> Option<String> {
        let (set, _) = self.rests_of(full)?;
        let agent = crate::rest::of_set(set);
        let kept = self.keeps_rest("", crate::rest::Rop::Look { agent }).ok()?;
        let until = |v: &Value| v["until"].as_u64().unwrap_or(0);
        // One that this run tries is settled where it is called.
        let its = |who: &str| who.starts_with(&format!("{}:", self.run_id));
        let tried = &kept["tried"];
        let others = !tried["who"].as_str().is_none_or(its) && until(tried) > self.clock();
        let till = match others {
            true => until(&kept).max(until(tried)),
            false => until(&kept),
        };
        (till > self.clock()).then(|| crate::rest::words(set, till, &kept["why"]))
    }

    /// The first call after a rest is the one that tries the service: another
    /// one meanwhile is told why it is not made.
    fn service_tried(&self, a: &str, full: &str, key: &str) -> Result<(), String> {
        use crate::rest::Rop;
        let Some((set, rest)) = self.rests_of(full) else {
            return Ok(());
        };
        let agent = crate::rest::of_set(set);
        let look = Rop::Look {
            agent: agent.clone(),
        };
        let Ok(kept) = self.keeps_rest("", look) else {
            return Ok(());
        };
        if kept["until"].as_u64().is_none() {
            return Ok(());
        }
        let who = format!("{}:{a}:{key}", self.run_id);
        let rest = rest.ms();
        match self.keeps_rest("", Rop::Try { agent, who, rest }) {
            Ok(said) if said["mine"] == false => {
                let until = said["until"].as_u64().unwrap_or(0);
                Err(crate::rest::words(set, until, &said["why"]))
            }
            _ => Ok(()),
        }
    }

    /// What came of calling it: a service that did not work is one failure
    /// more, and any answer, a refusal too, says that it does.
    pub(super) fn service_answered(
        &mut self,
        a: &str,
        full: &str,
        key: &str,
        failed: Option<&str>,
    ) {
        use crate::rest::Rop;
        let Some((set, rest)) = self.rests_of(full) else {
            return;
        };
        // Given up because another way won: it says nothing of the service.
        if failed.is_some_and(|m| m == crate::quiet::LOST || crate::rest::said(m)) {
            return;
        }
        let agent = crate::rest::of_set(set);
        // Each try of a step is one more; played again after a crash, the same.
        let (nth, path) = self.journal.with(|j| {
            let last = j.at(a).next_back();
            let path = last.and_then(|e| e["path"].as_str()).unwrap_or("");
            (j.at(a).count(), path.to_string())
        });
        let step = format!("{a}:{key}:{nth}:rest");
        let rules = self.file.contract(full).map(|c| c.fails.clone());
        let f = failed.map(|m| Failure::of_tool(full, m, &rules.unwrap_or_default()));
        let Some(f) = f.filter(crate::rest::down) else {
            let look = Rop::Look {
                agent: agent.clone(),
            };
            if self.keeps_rest("", look).is_ok_and(|kept| !kept.is_null()) {
                let _ = self.keeps_rest(&step, Rop::Well { agent });
            }
            return;
        };
        let op = Rop::Fell {
            agent,
            who: format!("{}:{a}:{key}", self.run_id),
            after: rest.after,
            rest: rest.ms(),
            why: f.reason.clone(),
        };
        let Ok(said) = self.keeps_rest(&step, op) else {
            return;
        };
        if said["began"] == true {
            let kept = json!({"n": said["n"], "until": said["until"], "why": f.reason});
            self.rests(a, &path, "service", set, 0, &kept);
        }
    }

    /// What came of asking it, for the agents that are left alone when their
    /// service does not work.
    fn it_answered(
        &mut self,
        agent: &AgentDecl,
        a: &str,
        p: &str,
        attempt: u32,
        done: &Result<(Value, i64), Fault>,
    ) -> R<()> {
        use crate::rest::Rop;
        let Some(rest) = &agent.rest else {
            return Ok(());
        };
        let name = agent.name.clone();
        let step = format!("{a}:{attempt}:rest");
        match done {
            Err(Fault::Kinded(f, _)) if crate::rest::counts(f) => {
                let op = Rop::Fell {
                    agent: name.clone(),
                    who: format!("{}:{a}", self.run_id),
                    after: rest.after,
                    rest: rest.ms(),
                    why: f.reason.clone(),
                };
                let said = self.keeps_rest(&step, op)?;
                if said["began"] == true {
                    let kept = json!({"n": said["n"], "until": said["until"], "why": f.reason});
                    self.rests(a, p, "agent", &name, attempt, &kept);
                }
            }
            // Refused, for what it wrote: it wrote something.
            Ok(_) | Err(Fault::Kinded(..) | Fault::Handed(..)) => {
                let kept = self.keeps_rest(
                    "",
                    Rop::Look {
                        agent: name.clone(),
                    },
                )?;
                if !kept.is_null() {
                    self.keeps_rest(&step, Rop::Well { agent: name })?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Whether a run that waits so long gives its place up, and is played
    /// again when the moment comes: where whoever plays it does come back
    /// (`stay_ms`), and nothing at work beside this step would hold that up.
    fn leaves(&self, ms: u64) -> bool {
        ms > self.stay_ms && !self.beside && !self.in_hook && !self.winding && !self.no_sleep
    }

    /// `retry for 10m`: whether the try after failure `nth` of a step would
    /// begin too late. `waits`: how long it is to be held, and `last`:
    /// whether nothing came after that failure. What was held is on record
    /// with the moment it ended, so that a run played again finds the same.
    fn too_late(&self, base: &str, nth: u32, limit: Option<u64>, waits: u64, last: bool) -> bool {
        // (The time a test itself takes is not the program's.)
        let Some(limit) = limit.map(|l| match self.no_sleep {
            true => l + (l / 20).min(5_000),
            false => l,
        }) else {
            return false;
        };
        let held = |k: u32| {
            let e = (self.journal).recorded(&format!("{base}#retry{k}"), "wait.started", 0)?;
            Some((e["data"]["until"].as_u64()?, e["data"]["ms"].as_u64()?))
        };
        let from = (1..=nth)
            .find_map(held)
            .map(|(until, ms)| until - ms.min(until));
        match (held(nth), from) {
            (Some((until, _)), Some(from)) => until > from + limit,
            (_, Some(from)) if last => self.clock() + waits > from + limit,
            (_, None) if last => waits > limit,
            _ => true,
        }
    }

    /// The run is held back before a retry: `wait` and `backoff` of an
    /// `on fail <kind>`. `nth`: how many times the step has failed, which
    /// tells this hold from the others; `retry`: which of its kind. The moment it ends is written down as it begins, so
    /// a run killed meanwhile waits only what is left; past five minutes no
    /// process is kept asleep, and the run is parked as a long `wait` is.
    fn hold(&mut self, a: &str, p: &str, kind: FailKind, nth: u32, retry: u32, ms: u64) -> R<()> {
        let at = format!("{a}#retry{nth}");
        if self.journal.recorded(&at, "wait.done", 0).is_some() {
            return Ok(());
        }
        self.stop_here()?;
        // In a test, a hold of a way of a race takes its time: the other
        // ways count it. So does one in a test that says how time goes by, as
        // a `wait` does. (Not a short one, of the seconds a service is given
        // to come back, which goes by itself: a `later` is about what the
        // program waits for. But one that has failed so often is not coming
        // back, and stands until the test says that its time has gone by.)
        let of_the_test = self.no_sleep
            && (self.racing || self.timed && (ms > SHORT_HOLD_MS || nth > SHORT_HOLDS));
        let long = ms > HOLD_PARKS_PAST_MS || of_the_test || self.leaves(ms);
        let parked = long && !self.at_once;
        let fresh = self.journal.recorded(&at, "wait.started", 0).is_none();
        self.emit(
            &at,
            p,
            "wait.started",
            0,
            json!({"for": format!("{ms}ms"), "until": self.clock() + ms, "parked": parked,
                "why": "retry", "kind": kind.name(), "retry": retry, "ms": ms}),
        );
        let until = self
            .journal
            .recorded(&at, "wait.started", 0)
            .and_then(|e| e["data"]["until"].as_u64())
            .unwrap_or(0);
        let left = until.saturating_sub(self.clock());
        if parked && left > 0 {
            return Err(Stop::Waiting);
        }
        if !self.no_sleep {
            let (mut left, mut since_beat) = (left, 0);
            while left > 0 {
                let nap = left.min(500);
                self.rest(nap);
                left -= nap;
                since_beat += nap;
                if since_beat >= 30_000 {
                    since_beat = 0;
                    self.journal.beat();
                }
                self.stop_here()?;
            }
        } else if !self.racing || self.at_once {
            self.skew_ms += if fresh { ms } else { left };
        }
        self.emit(&at, p, "wait.done", 0, json!({"why": "retry"}));
        Ok(())
    }

    /// Lets `ms` go by, or less if what is played here is over meanwhile. How
    /// it is wound up is played to its end, in its own time.
    fn rest(&self, ms: u64) {
        match self.winding {
            true => std::thread::sleep(Duration::from_millis(ms)),
            false => self.halt.rest(ms),
        }
    }

    /// The test ends here, and fails, whatever its program makes of it.
    fn test_over(&self, of: String) -> Stop {
        let why = format!("the test has {of}");
        let _ = self.enough.set(why.clone());
        Stop::Failed(why)
    }

    /// A step that fails each time a test plays it, and may be tried again a
    /// million times, would hold the test up for ever.
    fn tried_enough(&self, step: &str, times: u32) -> R<()> {
        if !self.no_sleep || times < MOST_TRIES {
            return Ok(());
        }
        Err(self.test_over(format!(
            "tried `{step}` {MOST_TRIES} times, it failed each time, and the program may try it again: say how long the test looks on (`later 10m`, then `expect waiting`), or have it answer in the end (`fails \"503 busy\" then returns ...`)"
        )))
    }

    /// An agent that may take a million turns, and whose script in a test
    /// never answers.
    fn turned_enough(&self, task: &str, agent: &str, most: i64) -> Fault {
        let of = format!(
            "played {MOST_TURNS} turns of `{agent}` in the task `{task}`, which has not answered: have it answer in the end (`calls ... then returns ...`), or let it take fewer turns (its `max_turns` is {most})"
        );
        match self.test_over(of) {
            Stop::Failed(why) => Fault::Policy(why),
            _ => Fault::Cancelled,
        }
    }

    /// In a test, `task draft takes 20m returns ...`: the answer is there once
    /// so much time has gone by (`later`), and the run waits for it until then.
    fn answer_takes(
        &mut self,
        t: &Task,
        a: &str,
        p: &str,
        attempt: u32,
        scope: &Value,
    ) -> Result<(), Fault> {
        let ms = self.host.takes((p, &t.name), attempt, scope);
        let at = format!("{a}#answer{attempt}");
        // An answer that was under way as the process ended (`--crash`) is
        // there when it was to be.
        let before = attempt.checked_sub(1).filter(|k| {
            let cut =
                |e: &Value| e["kind"] == "task.attempt_interrupted" && e["data"]["attempt"] == *k;
            self.journal.with(|j| j.at(a).any(cut))
        });
        let begun = before.and_then(|k| {
            self.journal
                .recorded(&format!("{a}#answer{k}"), "wait.started", 0)
        });
        let ms = match begun.and_then(|e| e["data"]["until"].as_u64()) {
            Some(until) => ms.min(until.saturating_sub(self.clock())),
            None => ms,
        };
        // What it has written by then, for a program that reads it.
        let so_far = match ms > 0 && self.file.asked.contains(&t.name) {
            true => self.host.so_far((p, &t.name), attempt, scope),
            false => None,
        };
        let there = self.answer_after(&at, p, ms, so_far.as_deref(), None);
        if let (Err(Fault::Kinded(..)), Some(so_far)) = (&there, so_far) {
            let d = json!({"turn": 0, "ms": ms, "so_far": so_far});
            self.emit(a, p, "turn.dropped", attempt, d);
        }
        there
    }

    /// Whether the answer to this turn is on record: it is not waited for.
    fn had_turn(&self, a: &str, key: &str) -> bool {
        self.journal.with(|j| {
            j.at(a)
                .any(|e| e["kind"] == "agent.turn" && e["data"]["key"] == key)
        })
    }

    /// The same, for whatever answers at `at`; `so_far` is what it has
    /// written while it is waited for.
    fn answer_after(
        &mut self,
        at: &str,
        p: &str,
        ms: u64,
        so_far: Option<&str>,
        call: Option<Value>,
    ) -> Result<(), Fault> {
        // Not waited for past the time the step has (`within: 2m`).
        let begun = self.until.and_then(|_| {
            let e = self.journal.recorded(at, "wait.started", 0)?;
            Some((e["data"]["late"] == true).then(|| e["data"]["ms"].as_u64().unwrap_or(0)))
        });
        // What is left of the time of several steps was looked at as the
        // answer began.
        let late = match begun {
            Some(late) => late,
            None => crate::quiet::allowed().filter(|most| ms > *most),
        };
        let ms = late.unwrap_or(ms);
        let there = match late {
            Some(ms) => Err(Fault::Kinded(
                Failure::of_model("", &crate::quiet::late_of(ms)),
                0,
            )),
            None => Ok(()),
        };
        if ms == 0 || self.journal.recorded(at, "wait.done", 0).is_some() {
            return there;
        }
        let now = self.clock();
        let mut said = json!({"for": format!("{ms}ms"), "until": now + ms, "parked": true, "why": "answer", "ms": ms});
        if let Some(s) = so_far {
            said["so_far"] = json!(s);
        }
        if self.until.is_some() && late.is_some() {
            said["late"] = json!(true);
        }
        // The call that is out: a test counts it while it is.
        if let Some(call) = call {
            said["call"] = call;
        }
        self.emit(at, p, "wait.started", 0, said);
        let begun = self.journal.recorded(at, "wait.started", 0);
        let mut until = begun.and_then(|e| e["data"]["until"].as_u64()).unwrap_or(0);
        // The time of the steps around is over a moment before its own is, and
        // a test looks at that very moment.
        if self.until.is_some() && late.is_some() && self.halt.lost() {
            until = until.saturating_sub(nap::PAST_MS);
        }
        if now < until {
            if !self.at_once {
                return Err(Fault::Waiting);
            }
            self.skew_ms += until - now;
        }
        // It is the workflow's time, as that of a real answer is.
        self.charge(0, ms as i64);
        let mut over = json!({"why": "answer"});
        // (Of a call that was too late, `tool.returned` says how long.)
        let of_a_task = at
            .rsplit_once("#answer")
            .is_some_and(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        if late.is_none() || of_a_task {
            over["ms"] = json!(ms);
        }
        self.emit(at, p, "wait.done", 0, over);
        there
    }

    /// The call that a tool of a test takes its time to answer, as it stands
    /// on record: none where the policy has a say in it (a yes of a person, a
    /// gate, a limit), which is asked once the answer is there.
    fn on_its_way(
        &mut self,
        agent: Option<&str>,
        full: &str,
        args: &Value,
        key: &str,
    ) -> Option<Value> {
        let held = !crate::policy_scope::needs(self.file, agent, full).is_empty()
            || !crate::autonomy::rules_for_agent(self.file, full, agent).is_empty()
            || self.gate_for(full, agent).is_some();
        let acts = crate::unrecorded::let_finish(self.file, full);
        (!held).then(|| json!({"tool": full, "args": args, "key": key, "acts": acts}))
    }

    /// Whether a call that does something is out, of the step at one of these
    /// places: another way won the race, and it is let finish all the same.
    /// Or whether an `undo` of what was stopped there has yet to be played: it
    /// waits for a lock that this run holds in another place.
    pub(super) fn still_out(&self, of: impl Fn(&str) -> bool) -> bool {
        self.no_sleep && self.journal.with(|j| crate::race::still_out(j, &of))
            || self.undo_waits(of)
    }

    pub(super) fn undo_waits(&self, of: impl Fn(&str) -> bool) -> bool {
        self.journal
            .with(|j| crate::lock::undoing(j, of).next().is_some())
    }

    /// An attempt of a task with `best of N by expert "..."`: the agent makes
    /// N candidates, one after the other and each as a whole attempt (its
    /// tools, its turns); each is held to the task's computed checks, and
    /// those that fail are dropped. Of those left, another agent picks the
    /// best and says why; the one picked is held to the task's judges. With
    /// none left, the attempt fails and the task's `on fail` plays as for any
    /// refusal: the next attempt makes N more.
    #[allow(clippy::too_many_arguments)]
    fn attempt_best(
        &mut self,
        t: &'a Task,
        agent: &AgentDecl,
        given: &Value,
        a: &str,
        p: &str,
        attempt: u32,
    ) -> Result<(Value, i64), Fault> {
        let b = t.best.as_ref().expect("a task with `best of`");
        let mut turns = 0i64;
        let mut kept: Vec<(u32, Value)> = vec![];
        let mut dropped: Vec<(u32, String)> = vec![];
        let mut out = Ok(());
        for k in 1..=b.count {
            self.picking.cand = k;
            self.picking.asked = Asked::Computed;
            match self.attempt(t, agent, given, a, p, attempt, None) {
                Ok((v, n)) => {
                    turns += n;
                    kept.push((k, v));
                }
                Err(Fault::Attempt(m, n)) => {
                    turns += n;
                    dropped.push((k, m));
                }
                Err(Fault::Kinded(f, n)) if f.kind == FailKind::Output => {
                    turns += n;
                    dropped.push((k, f.reason));
                }
                Err(other) => {
                    out = Err(other);
                    break;
                }
            }
            if let Some((_, why)) = dropped.last().filter(|(c, _)| *c == k) {
                let why = why.clone();
                self.emit(
                    a,
                    p,
                    "candidate.dropped",
                    attempt,
                    json!({"candidate": k, "reason": why}),
                );
            }
        }
        self.picking.cand = 0;
        self.picking.asked = Asked::All;
        out?;
        if kept.is_empty() {
            let why: Vec<String> = dropped
                .iter()
                .map(|(k, m)| format!("candidate {k}: {}", expr::one_line(m)))
                .collect();
            return Err(Fault::Kinded(
                Failure::of_output(&format!(
                    "none of the {} candidates passed the task's checks ({})",
                    b.count,
                    why.join("; ")
                )),
                turns,
            ));
        }
        // One left needs no judge: nothing is picked from one.
        let (choice, why) = if kept.len() == 1 {
            (
                0usize,
                "the only candidate that passed the checks".to_string(),
            )
        } else {
            match self.pick(t, b, &kept, a, p, attempt) {
                Ok(c) => c,
                Err(why) => {
                    return Err(Fault::Kinded(
                        Failure::of_output(&format!("`best of {}`: {why}", b.count)),
                        turns,
                    ))
                }
            }
        };
        let (number, winner) = kept[choice].clone();
        self.emit(
            a,
            p,
            "candidate.picked",
            attempt,
            json!({
                "candidates": b.count, "passed": kept.iter().map(|(k, _)| *k).collect::<Vec<_>>(),
                "dropped": dropped.iter().map(|(k, _)| *k).collect::<Vec<_>>(),
                "choice": number, "why": why, "output": winner,
                "picker": b.by.name,
            }),
        );
        // What is left to ask of it: the task's judges.
        self.picking.asked = Asked::Judges;
        let held = self.validate(t, Some(agent), &winner, a, p, attempt);
        self.picking.asked = Asked::All;
        match held {
            Ok(()) => Ok((winner, turns)),
            Err(m) => Err(Fault::Kinded(Failure::of_output(&m), turns)),
        }
    }

    /// The agent that picks reads the candidates that passed, and names the
    /// best with its reason. Asked of its model, or read back from the
    /// journal when this very question was put at this very step: a task
    /// played again picks the same without calling anyone. Paid for in the
    /// picker's name and under its policy (what it may not read is masked,
    /// or the pick is not asked). Gives the index in `kept`, and the reason.
    fn pick(
        &mut self,
        t: &'a Task,
        b: &BestOf,
        kept: &[(u32, Value)],
        a: &str,
        p: &str,
        attempt: u32,
    ) -> Result<(usize, String), String> {
        let picker = self
            .bind_agent(&b.by)
            .map_err(|why| format!("the picker: {why}"))?;
        let j = picker.agent.clone();
        let prompt = self.text_of(
            &b.prompt,
            "what the picker is told makes one candidate better",
        )?;
        let values: Vec<Value> = kept.iter().map(|(_, v)| v.clone()).collect();
        let key = {
            let n = format!(
                "{}\u{0}pick\u{0}{prompt}\u{0}{}",
                j.name,
                Value::Array(values.clone())
            );
            format!("{:08x}", crate::journal::key_of(&[&n]))
        };
        let back = self.journal.with(|jr| {
            jr.at(a)
                .rev()
                .find(|e| {
                    e["kind"] == "agent.turn"
                        && e["data"]["pick"].is_u64()
                        && e["data"]["key"] == key.as_str()
                })
                .map(|e| e["data"].clone())
        });
        if let Some(d) = back {
            let idx = d["pick"].as_u64().unwrap_or(1) as usize - 1;
            let again = json!({
                "judge": true, "agent": j.name, "model": j.model, "provider": j.provider, "key": key, "text": prompt, "calls": [], "ms": 0,
                "pick": d["pick"], "why": d["why"], "replayed": true,
                "input_tokens": 0, "output_tokens": 0, "money": money(&j, 0, 0),
            });
            self.flush_pick(a, p, attempt, again)?;
            return Ok((
                idx.min(kept.len() - 1),
                d["why"].as_str().unwrap_or("").to_string(),
            ));
        }
        if let Some(why) = self.over_limit() {
            return Err(why);
        }
        self.reserve(&j)?;
        // What the picker reads is masked and held back as for a judge.
        let mut masker =
            crate::data_policy::Masker::new(crate::data_policy::masked(self.file, &j.name));
        let prompt_m = masker.text(&prompt);
        let shown: Vec<Value> = values.iter().map(|v| masker.value(v)).collect();
        let mut told = j.clone();
        told.system = j.system.as_deref().map(|own| masker.text(own));
        let deny = crate::data_policy::denied_to_model(self.file, &j);
        let mut counts = crate::data_policy::count_in_text(&prompt_m, &deny);
        for v in &shown {
            for (k, n) in crate::data_policy::count_in_value(v, &deny) {
                *counts.entry(k).or_insert(0) += n;
            }
        }
        if !counts.is_empty() {
            let kinds: Vec<&str> = counts.keys().map(|k| k.word()).collect();
            return Err(format!(
                "`{}` is not shown the candidates: its policy does not let it have {}",
                j.name,
                kinds.join(", ")
            ));
        }
        let mut asked = asked_of(&j, &key);
        asked["what"] = json!("pick");
        asked["candidates"] = json!(kept.len());
        self.emit(a, p, "turn.asked", attempt, asked);
        let began = Instant::now();
        let said = self.host.pick_one(&told, &t.name, &prompt_m, &shown);
        let ms = began.elapsed().as_millis() as i64;
        self.charge(0, ms);
        let (input, output_tokens) = self.host.judge_tokens();
        // What was said, whether or not it can be used, is paid for.
        let usable = said
            .as_ref()
            .filter(|(n, _)| *n >= 1 && *n <= kept.len())
            .cloned();
        let why = usable
            .as_ref()
            .map(|(_, w)| {
                if j.quarantined {
                    String::new()
                } else {
                    reason_line(w)
                }
            })
            .unwrap_or_default();
        let mut turn = json!({
            "judge": true, "agent": j.name, "model": j.model, "provider": j.provider, "key": key, "text": prompt_m, "calls": [], "ms": ms,
            "why": why, "candidates": kept.iter().map(|(k, _)| *k).collect::<Vec<_>>(),
            "input_tokens": input, "output_tokens": output_tokens,
            "money": money(&j, input, output_tokens),
        });
        self.charge_money(&turn["money"]);
        if let Some(s) = crate::house::said_settings(&j) {
            turn["settings"] = s;
        }
        if let Some((n, _)) = &usable {
            turn["pick"] = json!(n);
        }
        let paid = self.flush_pick(a, p, attempt, turn);
        paid?;
        match usable {
            Some((n, _)) => Ok((n - 1, why)),
            None => Err(match said {
                Some((n, _)) => format!(
                    "`{}` picked candidate {n}, and there are {} that passed",
                    j.name,
                    kept.len()
                ),
                None => format!("`{}` picked none", j.name),
            }),
        }
    }

    /// A pick's turn, counted against the budget and the agent's limits, and
    /// written down.
    fn flush_pick(&mut self, a: &str, p: &str, attempt: u32, turn: Value) -> Result<(), String> {
        self.account(
            &format!("{a}:{attempt}:pick:{}", turn["key"].as_str().unwrap_or("")),
            &turn["money"],
        )?;
        self.emit(a, p, "agent.turn", attempt, turn);
        Ok(())
    }

    /// One attempt: the agent's whole loop, driven from here. The model is
    /// asked for one turn at a time; each tool it wants is checked against
    /// the task's list and the gates, then called by the runtime, never by
    /// the model. The attempt ends when the model hands in its result.
    ///
    /// A result that passes every `ensure` and not every `should` is asked
    /// for once more, in one turn of the same conversation. Whatever ends
    /// that turn (no answer, a refusal, the turns or the budget spent), the
    /// first result stands: a wish never costs the work.
    #[allow(clippy::too_many_arguments)]
    fn attempt(
        &mut self,
        t: &'a Task,
        agent: &AgentDecl,
        given: &Value,
        a: &str,
        p: &str,
        attempt: u32,
        desk: Option<&mut desk::Desk<'a>>,
    ) -> Result<(Value, i64), Fault> {
        self.picking.kept = None;
        let was = std::mem::replace(&mut self.unrecorded, agent.unrecorded);
        let done = self.attempt_played(t, agent, given, a, p, attempt, desk);
        self.unrecorded = was;
        match (done, self.picking.kept.take()) {
            (
                Err(Fault::Attempt(..) | Fault::Kinded(..) | Fault::Budget(_) | Fault::Policy(_)),
                Some(k),
            ) => Ok((k.output, k.turns)),
            (done, _) => done,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn attempt_played(
        &mut self,
        t: &'a Task,
        agent: &AgentDecl,
        given: &Value,
        a: &str,
        p: &str,
        attempt: u32,
        mut desk: Option<&mut desk::Desk<'a>>,
    ) -> Result<(Value, i64), Fault> {
        self.refresh_figures();
        // How often it was tried: going to another agent is not a try.
        let tried = attempt - self.journal.handed(a).min(attempt - 1);
        let speaks = desk.as_ref().is_some_and(|d| d.speaks);
        // What the engine tells a task beside its goal, the goal may say
        // itself: `{checks}` and, in a `repeat`, `{rounds}` are put where
        // it names them, and not a second time. On the record the goal is
        // kept as it is written.
        let (says_checks, says_rounds) = self.says(t);
        let mut places = HashMap::new();
        let mut written = HashMap::new();
        for (name, place, there) in [
            ("checks", CHECKS_HERE, says_checks),
            ("rounds", ROUNDS_HERE, says_rounds),
        ] {
            if there {
                places.insert(name.to_string(), Value::from(place));
                written.insert(name.to_string(), Value::from(format!("{{{name}}}")));
            }
        }
        for said in [&mut places, &mut written] {
            self.tell_attempt(said, tried);
        }
        self.scopes.push(written);
        let as_written = self.text_of(&t.goal, &format!("the goal of task `{}`", t.name));
        self.scopes.pop();
        let as_written = as_written.map_err(|m| Fault::Attempt(m, 0))?;
        self.scopes.push(places);
        let goal = self.text_of(&t.goal, &format!("the goal of task `{}`", t.name));
        // The same in pieces, where what is long in it may be summed up.
        let pieces = match (&agent.long_messages, &goal) {
            (Some(_), Ok(_)) => self.in_pieces(&t.goal),
            _ => vec![],
        };
        // What of all this the next item will be told in the same words: a
        // provider keeps it, and reads it back for a fraction of the price.
        let same = self.opening_of(&t.goal);
        let opening = self.render(&t.goal[..same]);
        let own_system = t.system.iter().flatten().any(|p| match p {
            Part::Lit(_) => false,
            Part::Expr(e) => self.item_at.is_some() && !self.same_for_items(e),
        });
        self.scopes.pop();
        let goal = goal.map_err(|m| Fault::Attempt(m, 0))?;
        // What was said before it, as the messages they were.
        let (mut earlier, mut just_said) = match &t.history {
            None => (vec![], None),
            Some((e, _)) => {
                let said = |m| format!("the `history` of task `{}`: {m}", t.name);
                let v = self.eval(e).map_err(|m| Fault::Attempt(said(m), 0))?;
                crate::history::messages(&v, &agent.name)
            }
        };
        let conversation = match &t.conversation {
            None => None,
            Some((e, _)) => {
                let said = |m| format!("the `conversation` of task `{}`: {m}", t.name);
                let v = self.eval(e).map_err(|m| Fault::Attempt(said(m), 0))?;
                v.as_str().filter(|c| !c.is_empty()).map(String::from)
            }
        };
        let mut system: Vec<String> = agent.system.iter().cloned().collect();
        for told in self.system.clone() {
            system.push(told.map_err(|m| Fault::Attempt(m, 0))?);
        }
        if let Some(parts) = &t.system {
            system.push(
                self.text_of(parts, &format!("the `system` of task `{}`", t.name))
                    .map_err(|m| Fault::Attempt(m, 0))?,
            );
        }
        if let Some(note) = self.team_note().filter(|_| !t.exact) {
            system.push(note);
        }
        // What an agent with skills is told of them: each one's name and what
        // it is for, and nothing more until it loads one.
        let file: &'a File = self.file;
        let skills: Vec<&'a Skill> = if agent.no_tools {
            vec![]
        } else {
            agent.skills.iter().filter_map(|n| file.skill(n)).collect()
        };
        if !skills.is_empty() {
            system.push(crate::skills::section(&skills));
        }
        let system = system.join("\n\n");
        let mut task_tools = offered_tools(t, agent);
        // The engine's own `calc` is offered to every task that has not named
        // it: not to an agent whose policy does not let it use it.
        if !t.tools.iter().any(|n| n == "calc")
            && crate::policy_scope::denied(self.file, &agent.name, "leash.calc").is_some()
        {
            task_tools.retain(|n| n != "calc");
        }
        // Nor is a tool whose condition does not hold.
        if !t.tools_when.is_empty() {
            let mut told = HashMap::new();
            self.tell_attempt(&mut told, tried);
            self.scopes.push(told);
            let mut now = Ok(vec![]);
            for n in &task_tools {
                match (&mut now, self.offered_now(t, n)) {
                    (Ok(now), Ok(true)) => now.push(n.clone()),
                    (Ok(_), Ok(false)) => {}
                    (Ok(_), Err(m)) => now = Err(m),
                    (Err(_), _) => {}
                }
            }
            self.scopes.pop();
            task_tools = now.map_err(|m| Fault::Attempt(m, 0))?;
        }
        let left_out = self.left_out(t).map_err(|m| Fault::Attempt(m, 0))?;
        // A quarantined agent is offered nothing but the words it answers in.
        if agent.quarantined {
            task_tools.retain(|n| n == "submit");
        }
        let fixed = self.fixed_inputs(t).map_err(|m| Fault::Attempt(m, 0))?;
        // A task that makes candidates begins once, with its first.
        if self.picking.cand <= 1 {
            let mut said = json!({"attempt": attempt, "agent": agent.name, "model": agent.model, "provider": agent.provider, "system": system, "goal": as_written, "tools": task_tools});
            if let Some(s) = crate::house::said_settings(agent) {
                said["settings"] = s;
            }
            if let Some(l) = &t.label {
                said["label"] = json!(l);
            }
            if t.untraced {
                said["trace"] = json!(false);
            }
            if !t.metadata.is_empty() {
                let facts: serde_json::Map<_, _> = t.metadata.iter().cloned().collect();
                said["metadata"] = Value::Object(facts);
            }
            if let Some(given) = self.given_kept(t, given) {
                said["given"] = given;
            }
            if !fixed.is_empty() {
                said["fixed"] = json!(fixed);
            }
            if !left_out.is_empty() {
                said["without"] = json!(left_out);
            }
            let gone = self.goes_without(&task_tools);
            if !gone.is_empty() {
                said["not_connected"] = json!(gone);
            }
            self.emit(a, p, "task.started", attempt, said);
        }
        if let (Some(b), true) = (&t.best, self.picking.cand > 0) {
            self.emit(
                a,
                p,
                "task.candidate",
                attempt,
                json!({"candidate": self.picking.cand, "of": b.count, "agent": agent.name, "model": agent.model}),
            );
        }

        // The agent is handed what its task speaks of, not the whole room:
        // the names in its goal, its own system text and its checks, plus
        // what `reads:` adds.
        let scope = self.snapshot();
        let mut wanted: Vec<String> = t.reads.clone();
        // What it learns from is shown as examples, once, and not again
        // among the values it reads. Nor is a session it reads as what was
        // said before.
        let mut as_messages = vec![];
        if let Some((e, _)) = &t.history {
            expr::reads(e, &mut vec![], &mut as_messages);
        }
        wanted.extend(
            t.kept
                .reads
                .iter()
                .filter(|r| t.kept.learns.as_ref().is_none_or(|l| l.store != r.name))
                .filter(|r| !as_messages.contains(&r.name))
                .map(|r| r.name.clone()),
        );
        // The goal is written before the output exists: a name in it is the
        // one from around the task, even when the output takes the same name.
        let mut bound = vec![];
        expr::parts_read(&t.goal, &mut bound, &mut wanted);
        if let Some(parts) = &t.system {
            expr::parts_read(parts, &mut bound, &mut wanted);
        }
        // What the `repeat`s around it are aiming for, it is told: so it is
        // given the values that aim is written with.
        for (names, measures) in self.round_reads.iter().zip(&self.round_measures) {
            if !measures.contains(&t.out_name) {
                wanted.extend(names.iter().cloned());
            }
        }
        let said = wanted.len();
        let mut bound = vec![t.out_name.clone()];
        for en in &t.ensures {
            match en {
                Ensure::Expr(e, ..) | Ensure::Should(e, ..) => {
                    expr::reads(e, &mut bound, &mut wanted)
                }
                Ensure::Judge(parts, ..) => expr::parts_read(parts, &mut bound, &mut wanted),
            }
        }
        // A large value only the checks read (a whole table a check looks
        // things up in) is named, not written out: the checks are given in
        // words, and a model needs the table no more to keep to them than
        // to write the result. Written out, twenty orders came to four
        // thousand tokens on every call.
        let only_checked: Vec<String> = wanted[said..]
            .iter()
            .filter(|n| !wanted[..said].contains(n))
            .cloned()
            .collect();
        let inputs = Value::Object(
            wanted
                .iter()
                .filter_map(|n| {
                    let v = scope.get(n)?;
                    if only_checked.contains(n) {
                        if let Some(note) = checked_only(v) {
                            return Some((n.clone(), Value::String(note)));
                        }
                    }
                    Some((n.clone(), v.clone()))
                })
                .collect(),
        );
        // The files it reads are shown to it (SPEC §3, *Files a model
        // sees*): a value of `reads:` that is a file (`Image`, `Audio`,
        // `Video`, `Document`, `Model3D`, `File`) or holds some goes
        // with the first message as the file itself where the model takes
        // it, else in another form (stills of a video, what a recording
        // says, the text of a document, the numbers of a 3D model), besides
        // its path among the values. A text that names a picture is shown
        // as one, as it always was.
        let mut task_files: crate::seen::Shown = {
            let typed: Vec<(String, Type)> = self
                .file
                .files_read
                .get(&format!("{}@{}", t.name, t.line))
                .cloned()
                .unwrap_or_default();
            let mut shown: Vec<String> = vec![];
            let picture = |v: &Value| {
                v.as_str().is_some_and(|s| {
                    crate::media::named_as(
                        s.split(['?', '#']).next().unwrap_or(s),
                        &crate::media::IMAGE,
                    )
                })
            };
            for n in &t.reads {
                let v = scope.get(n);
                if let (Some((_, ty)), Some(v)) = (typed.iter().find(|(of, _)| of == n), v) {
                    // Those in a record too, each once.
                    let _ = crate::sent::each_file(v, ty, self.file, &mut |v, _| {
                        let path = v.as_str().map(String::from);
                        shown.extend(path.filter(|p| !shown.contains(p)));
                        Ok(Value::Null)
                    });
                    continue;
                }
                match v {
                    Some(v) if picture(v) => shown.push(v.as_str().unwrap_or("").to_string()),
                    Some(Value::Array(items)) if !items.is_empty() && items.iter().all(picture) => {
                        shown.extend(items.iter().filter_map(|i| i.as_str().map(String::from)))
                    }
                    _ => {}
                }
            }
            // What an agent that writes down speech is given is read too.
            let listened = t
                .reads
                .iter()
                .filter(|_| agent.does == Some(crate::catalogue::Kind::SpeechToText))
                .filter_map(|n| scope.get(n)?.as_str());
            for path in shown.iter().map(String::as_str).chain(listened) {
                self.readable(path).map_err(|e| {
                    Fault::Attempt(
                        format!("task `{}` reads a file it cannot be shown: {e}", t.name),
                        0,
                    )
                })?;
            }
            if shown.is_empty() {
                crate::seen::Shown::default()
            } else {
                match self.show_files(agent, a, &shown, false) {
                    Ok(s) => s,
                    Err(e) => {
                        return Err(Fault::Attempt(
                            format!("task `{}` reads a file it cannot be shown: {e}", t.name),
                            0,
                        ));
                    }
                }
            }
        };
        let task_media: Vec<crate::host::Attachment> = task_files.media.clone();
        let mut tools: Vec<ToolSpec> = vec![];
        // A tool that said it is not connected is not offered for a while
        // (`tool.broken`): what this attempt began without, played again too.
        let gone: Vec<String> = match self.journal.recorded(a, "task.started", attempt) {
            Some(e) => (e["data"]["not_connected"].as_array().into_iter().flatten())
                .filter_map(|n| n.as_str().map(String::from))
                .collect(),
            None => self.goes_without(&task_tools),
        };
        for short in &task_tools {
            let full = self.file.full_tool(short).unwrap_or_else(|| short.clone());
            if gone.contains(short) {
                continue;
            }
            // Nor a workflow that stands inside itself as often as it may:
            // the agent there does the work.
            let own = self.file.offered_workflow(&full);
            if own.is_some_and(|w| crate::deep::may(w, p, &self.line()).is_err()) {
                continue;
            }
            // A tool held to a contract is described by the program. What
            // its server says of it never reaches the agent: a description
            // is text a model reads, and a server can change it any day.
            if self.host.live() && !self.host.answers_for(&full) {
                if let Some(why) = crate::by_provider::refuses(self.file, agent, &full) {
                    return Err(Fault::Attempt(why, 0));
                }
                // Played by the model's own provider, inside its turn.
                if crate::by_provider::plays(self.file, agent, &full) {
                    tools.push(crate::by_provider::spec(self.file));
                    continue;
                }
            }
            let spec = match self.file.contract(&full) {
                // A workflow of the program: the model is told it is one, in
                // a sentence after what it does.
                // (Not beside a `prompt:`: nothing is added to that.)
                Some(c)
                    if !t.exact
                        && (self.file.offered_workflow(&full))
                            .is_some_and(|w| !crate::offered::at_once(self.file, w)) =>
                {
                    ToolSpec {
                        name: crate::offered::shown(short),
                        description: crate::offered::described(&expr::described(c)),
                        schema: expr::contract_schema(c, self.file),
                    }
                }
                Some(c) if !c.describe.trim().is_empty() => ToolSpec {
                    name: match self.file.offered_workflow(&full).is_some() && !t.exact {
                        true => crate::offered::shown(short),
                        false => short.clone(),
                    },
                    description: expr::described(c),
                    schema: expr::contract_schema(c, self.file),
                },
                _ => {
                    let mut spec = self.described_by_host(&full);
                    if let Some(why) = self.host.not_listed(&full) {
                        let f = Failure::of_tool(&full, &why, &[]);
                        return Err(Fault::Kinded(f, 0));
                    }
                    spec.name = short.clone();
                    spec
                }
            };
            let mut spec = spec;
            if let Some(given) = fixed.get(short) {
                expr::without_inputs(&mut spec.schema, given);
            }
            tools.push(spec);
        }
        if !skills.is_empty() {
            for (name, description, schema) in crate::skills::tools(&skills) {
                tools.push(ToolSpec {
                    name,
                    description,
                    schema,
                });
            }
        }
        // A `prompt:` whose result is a text: what the model answers in words
        // is the result, and there is nothing to hand it in with.
        let in_words = t.in_words(agent);
        tools.push(ToolSpec {
            name: "submit".into(),
            description: format!(
                "Hand in the result of this task. Call it once, when `{}` is ready.{}",
                t.out_name,
                expr::as_object(&t.out_name, &t.out_type, self.file)
            ),
            schema: json!({
                "type": "object",
                "properties": {t.out_name.clone(): self.result_schema(t, agent.answers_json())},
                "required": [t.out_name],
            }),
        });
        if in_words {
            tools.pop();
        }
        // And the one that hands the task to another agent.
        let hands_on = desk.as_ref().and_then(|d| d.tool(self.file));
        let may_hand = hands_on.is_some();
        tools.extend(hands_on);
        // Each attempt asks afresh: a page may have changed since.
        self.early.clear();
        // What the task's tools worked out stays worked out from one
        // attempt to the next of the same task: a number its code printed
        // before a refusal is no less computed after it.
        if self.worked_at != a {
            self.worked.clear();
            self.tool_files.clear();
            self.worked_at = a.to_string();
        }
        if agent.answers_json() && t.fixes.is_empty() {
            self.drawn_from(t, &mut tools);
            // On the record now, under this task, whatever comes of the turn.
            self.flush_checks(a, p, attempt);
        }
        // One result of the right form, worked out now from what the task
        // can read. Shown as form, not as the answer.
        let example = t.example.as_ref().and_then(|(e, _)| self.eval(e).ok());

        // A model that answers in JSON and has one thing to write, with no
        // tool to call, is a small one on the machine itself. It is put the
        // task last, after what it may read, and its checks in the
        // program's words alone: told of `submit`, shown a condition as it
        // is written, or put the task before a block of JSON, the smallest
        // (under a billion weights) hand in a piece of the message itself
        // ("<text>", "What you can read:") more often than a result.
        let plain =
            !t.exact && (agent.provider == "local" || agent.answers_json()) && tools.len() == 1;
        // Beside a `prompt:` goes what the task's own settings name, and no
        // value because its words mention one: they hold it already.
        let shows = |name: &str| {
            let file = |f: &Value| f["path"] == scope[name];
            let named = |n: &String| n == name;
            !t.exact
                || t.reads.iter().any(named) && !task_files.files.iter().any(file)
                || t.kept.reads.iter().any(|r| r.name == name)
        };
        // What is long in all this is summed up first, where the agent says
        // so. The checks, and what is kept of the task, have it whole.
        let shorter = self.task_summed(
            &condense::Reader {
                at: (a, p),
                task: t,
                agent,
                attempt,
                goal: "",
            },
            &pieces,
            &inputs,
            &shows,
        )?;
        let (goal, opening, short) = match shorter.is_empty() {
            true => (goal, opening, None),
            false => (
                shorter.text(&pieces),
                shorter.text(&pieces[..same]),
                Some(shorter.value(&inputs)),
            ),
        };
        let shown = short.as_ref().unwrap_or(&inputs);
        // A long text the task writes out whole is sent once, not twice:
        // where it would be said again, its place is kept and its size.
        let mut read = shown.clone();
        if let Some(values) = read.as_object_mut() {
            values.retain(|name, _| shows(name));
            for v in values.values_mut() {
                let Some(text) = v.as_str() else { continue };
                let words = text.split_whitespace().count();
                if words > if plain { LONG_TEXT } else { SAID_ONCE } && goal.contains(text) {
                    *v = Value::String(format!(
                        "(written out in full in your task: {words} words, not said again here)"
                    ));
                }
            }
        }
        // Every value the task reads is given under its name, the ones its
        // goal writes out too, and each check with its condition beside
        // its words. Both were cut for models reached over an API, and
        // both cuts were measured on Claude Haiku 5.5 (twelve calls a
        // form, the same task): the call read 70 to 220 tokens less, and
        // the model reasoned for 120 to 310 tokens more, which are paid
        // five times as much. Said once and in words alone, a task cost a
        // third more than said twice.
        // The text that came from outside is kept back, to be marked as the
        // turn is sent (SPEC §3, *Spotlighting*): after what is private in
        // it has been masked, since a mark between the words of a number
        // would hide it from the detectors.
        let mut spot = if crate::hardening::uses_spotlight(self.file) {
            crate::hardening::Spotlight::new(&self.run_id, a, agent.spotlight)
        } else {
            crate::hardening::Spotlight::off()
        };
        let mut inputs_held = shown.clone();
        let goal = if spot.is_on() {
            let sources = self.spot_sources(t);
            let mut raw: Vec<(String, Option<Spot>)> = vec![];
            for src in &sources {
                let of_history = || scope.get(&src.name).filter(|_| t.history.is_some());
                if let Some(orig) = inputs.get(&src.name).or_else(of_history) {
                    let mut found = vec![];
                    crate::hardening::read_source(orig, &src.path, &mut found);
                    raw.extend(found.into_iter().map(|f| (f, src.spot)));
                }
                for target in [&mut read, &mut inputs_held] {
                    if let Some(v) = target.get_mut(&src.name) {
                        crate::hardening::walk_source(v, &src.path, &mut |x| {
                            if x.starts_with("(written out in full") {
                                x.to_string()
                            } else {
                                spot.hold(x, src.spot)
                            }
                        });
                    }
                }
            }
            // A summary is of what the text was that it is made of.
            for (text, now) in shorter.all() {
                let of = |(s, _): &&(String, Option<Spot>)| {
                    s.trim().chars().count() >= 4 && text.contains(s.as_str())
                };
                if let Some(mode) = raw.iter().find(of).map(|(_, mode)| *mode) {
                    raw.push((now.clone(), mode));
                }
            }
            raw.sort_by_key(|x| std::cmp::Reverse(x.0.len()));
            raw.dedup_by(|x, y| x.0 == y.0);
            let mut g = goal.clone();
            // And in what the person said before, as in the goal.
            let mut before: Vec<&mut String> = vec![];
            for m in &mut earlier {
                if let Msg::Earlier { agent, text, calls } = m {
                    if !*agent {
                        before.push(text);
                    }
                    before.extend(calls.iter_mut().map(|c| &mut c.answer));
                }
            }
            let mut places: Vec<&mut String> = before.into_iter().chain(&mut just_said).collect();
            places.push(&mut g);
            for (text, mode) in raw {
                if text.trim().chars().count() < 4 {
                    continue;
                }
                for place in places.iter_mut().filter(|p| p.contains(&text)) {
                    let held = spot.hold(&text, mode);
                    **place = place.replace(&text, &held);
                }
            }
            g
        } else {
            goal.clone()
        };
        let aim = spot.plain(&goal);
        let who = condense::Reader {
            at: (a, p),
            task: t,
            agent,
            attempt,
            goal: &aim,
        };
        self.before_summed(&who, &mut earlier, &mut just_said, &mut spot)?;
        let can_read = format!(
            "\n\nWhat you can read:\n{}{}{}",
            if plain {
                serde_json::to_string_pretty(&read).unwrap_or_default()
            } else {
                laid_out(&read, 0)
            },
            self.know_text(&agent.name),
            self.lessons_text(t)
        );
        let mut prompt = if plain {
            can_read.trim_start().to_string()
        } else if t.exact {
            let bare = read.as_object().is_none_or(|v| v.is_empty());
            let beside = format!("{}{}", self.know_text(&agent.name), self.lessons_text(t));
            match (bare, beside.is_empty()) {
                (true, true) => goal.clone(),
                (true, false) => format!("{goal}{beside}"),
                _ => format!("{goal}{can_read}"),
            }
        } else if agent.provider == "anthropic"
            && tools.iter().all(|t| t.name == "submit" || t.name == "calc")
        {
            // No tool of its own: its answer is the result, held to a shape
            // (or handed in through `submit`, where the shape cannot be).
            // Asked for in words instead, with no shape (tried on Claude
            // Haiku 5.5, ten runs of five programs), a call read 190 to
            // 340 tokens less; and two runs in ten handed in a text inside
            // a code fence, three in ten a list one item short, none of
            // them refused by a check.
            format!(
                "{goal}{can_read}\n\nHand in `{}` when it is ready, and nothing else.",
                t.out_name
            )
        } else {
            format!(
                "{goal}{can_read}\n\nWhen `{}` is ready, call `submit` with it. Nothing else counts as finishing.",
                t.out_name
            )
        };
        let notes: Vec<String> = self
            .rounds
            .iter()
            .zip(&self.round_measures)
            .filter(|(_, measures)| !measures.contains(&t.out_name))
            .map(|(note, _)| note.to(&t.out_name))
            .collect();
        if !says_rounds && !t.exact {
            for note in &notes {
                prompt.push_str("\n\n");
                prompt.push_str(note);
            }
        }
        // The contract is no secret: found with real models, every one of
        // which, the strongest included, failed a task whose rules it had to
        // discover one refusal at a time.
        // What answered whoever had the task before.
        let mut answered_by: Vec<String> = vec![];
        for name in desk.iter().flat_map(|d| d.answered()) {
            let own = crate::offered::own(self.file, &name).to_string();
            if t.tools.contains(&own) && !answered_by.contains(&own) {
                answered_by.push(own);
            }
        }
        let still = t.requires.iter().filter(|r| !answered_by.contains(r));
        let still: Vec<String> = still.map(|r| self.has_it(t, r, agent)).collect();
        if !still.is_empty() && !t.exact {
            prompt.push_str(&format!(
                "\n\nThis task is done with {}: call it before you hand in. You can hand in only after it has answered.",
                still.join(" and ")
            ));
        }
        if may_hand && !t.exact {
            prompt.push_str(match desk.as_ref().is_some_and(|d| d.hands.led) {
                true => "\n\nYou lead: give the floor to those whose words you need, with `hand_over`. The result is yours to hand in.",
                false => "\n\nWhere it is another's to do, hand it over with `hand_over` instead: that ends your part.",
            });
        }
        if let Some(v) = &example {
            prompt.push_str(&format!(
                "\n\nAn example of the form `{}` takes (the form, not the answer to copy):\n{}",
                t.out_name,
                json!({t.out_name.clone(): v})
            ));
        }
        // Each check as the agent is told it, and whether it reads the same
        // for every item the task is played on: not where a value of this
        // item is written in it, in its condition or in its words.
        let mut contract: Vec<(String, bool)> = vec![];
        // The same of what a `should` says. It is said after all that the
        // result must be: what follows its heading reads as a wish.
        let mut wished: Vec<(String, bool)> = vec![];
        let mut head = String::new();
        if !t.ensures.is_empty() {
            head.push_str(&format!(
                "\n\n`{}` is accepted only if every one of these holds:",
                t.out_name
            ));
            if !t.fixes.is_empty() {
                let all: Vec<String> = t.fixes.iter().map(|(_, src)| format!("`{src}`")).collect();
                head.push_str(&format!(
                    "\n(Before these are looked at, `{}` is replaced by {}.)",
                    t.out_name,
                    all.join(", then ")
                ));
            }
            let mut asked = vec![];
            for en in t.ensures.iter().filter(|e| !e.soft()) {
                // A rubric is shown criterion by criterion: what a writer
                // is told it is judged on is the criteria, not their name.
                if let Ensure::Judge(_, _, Some(by), _) = en {
                    if let Some(r) = by.rubric.as_ref().and_then(|r| self.file.rubric(r)) {
                        for c in &r.criteria {
                            contract.push((
                                format!(
                                    "\n- {}{}",
                                    if c.must { "" } else { "(preferably) " },
                                    expr::one_line(&c.text)
                                ),
                                true,
                            ));
                        }
                        continue;
                    }
                }
                // In the program's own words where it gave some: a small
                // model reads "at most five words" better than a condition.
                // The values written into a text are known now: the check
                // is shown with them in place. Shown the braces, with the
                // values on a line below, a small model copies the braces
                // (it asked for the page of `https://{company}.example`).
                let mut shown = en.src();
                let mut below = vec![];
                let mut same = true;
                if let Ensure::Expr(e, _, _) = en {
                    expr::rules_asked(e, &mut asked);
                    let mut found = vec![];
                    expr::templates(e, &mut found);
                    for (text, x) in &found {
                        // (One over the result has no value yet: it is
                        // shown as it is written, to every item alike.)
                        let Ok(v) = self.eval(x) else { continue };
                        same &= self.same_for_items(x);
                        // As a text, quoted: a value that holds a quote
                        // or a line break stays one value, and cannot
                        // write lines of its own into the list of checks.
                        // (The two line breaks JSON leaves as they are, too.)
                        let (from, to) = (
                            format!("\"{text}\""),
                            Value::String(expr::text(&v))
                                .to_string()
                                .replace('\u{2028}', "\\u2028")
                                .replace('\u{2029}', "\\u2029"),
                        );
                        if shown.contains(&from) && expr::text(&v).len() <= 300 {
                            shown = shown.replace(&from, &to);
                        } else {
                            below.push(expr::one_line(&format!(
                                "{} is {}",
                                Value::String(text.clone()),
                                Value::String(expr::short(&v, 200))
                            )));
                        }
                    }
                }
                // The check's words may speak of the result, which is not
                // there yet: it is named, not shown as missing.
                let words = self.said_before(en, &t.out_name);
                same &= self.same_words(en, &t.out_name);
                let aim = self.aim(t, en, &mut same);
                if let (true, Some(said)) = (plain, words.strip_prefix(": ")) {
                    contract.push((format!("\n- {}{aim}", expr::one_line(said)), same));
                    continue;
                }
                let mut line = format!("\n- {}{aim}", expr::one_line(&format!("{shown}{words}")));
                for value in below {
                    line.push_str(&format!("\n  where {value}"));
                }
                contract.push((line, same));
            }
            // A rule's name says nothing to an agent: its condition does.
            for name in asked {
                if let Some(r) = self.file.rule(&name) {
                    contract.push((format!("\n  where {}", r.meaning()), true));
                }
            }
            if t.ensures
                .iter()
                .any(|en| en.src().contains(crate::types::WORKED_OUT))
            {
                contract.push((
                    format!(
                        "\n  where `{}` is everything your tools answered in this task: what a tool worked out for you counts as given",
                        crate::types::WORKED_OUT
                    ),
                    true,
                ));
            }
            // What a `should` says, from the start: it is met more often than
            // mended. That it refuses nothing is not said to the agent.
            for en in t.ensures.iter().filter(|e| e.soft()) {
                let Ensure::Should(_, src, _) = en else {
                    continue;
                };
                let words = self.said_before(en, &t.out_name);
                let mut same = self.same_words(en, &t.out_name);
                let aim = self.aim(t, en, &mut same);
                let said = match words.strip_prefix(": ") {
                    Some(said) if plain => said.to_string(),
                    _ => format!("{src}{words}"),
                };
                wished.push((format!("\n- {}{aim}", expr::one_line(&said)), same));
            }
            // What a type lists is part of the contract, and is said in
            // words where the model reasons: left in the shape alone, a
            // small model explains its choice before it has seen what it
            // may choose from (found for real: a router that reasoned
            // first sent every ticket to one team).
            let mut places = vec![];
            choice_places(self.file, &t.out_type, &t.out_name, 0, &mut places);
            for (place, mut choices) in places {
                if place.trim_end_matches("[]") == t.out_name {
                    choices.retain(|c| !left_out.contains(c));
                }
                contract.push((
                    format!(
                        "\n- `{place}` is one of these, written exactly: {}",
                        choices.join(", ")
                    ),
                    true,
                ));
            }
        }
        // Over Anthropic's and OpenAI's APIs (and servers of OpenAI's
        // shape), the checks follow the system text instead of closing the
        // message. They are the same for every item a task is played on,
        // and there they are kept with the rest of what does not change
        // (the provider caches it): measured on Claude Haiku 5.5 on the
        // fourth race, a third of what each message held was its checks and
        // the line before them. What changes stays in the message: the
        // task, what it reads, and every refusal so far. And so does a
        // check written with this item's values, which no other item would
        // read back: kept with the others, it would have every item write
        // the whole list anew, for a quarter more than sending it. A model
        // asked for one JSON object (`tool_calls: json`, and the models on
        // this machine) keeps its checks where it was taught to read them:
        // its system text ends with how to answer.
        let checks_apart = !says_checks
            && !t.exact
            && !plain
            && contract.iter().chain(&wished).any(|(_, same)| *same)
            && (agent.provider == "anthropic" || agent.provider == "openai")
            && agent.does.is_none()
            && agent.tool_calls.is_none()
            && !agent.answers_json();
        let told = |of: &[(String, bool)], same: Option<bool>| -> String {
            of.iter()
                .filter(|(_, s)| same.is_none_or(|same| *s == same))
                .map(|(line, _)| line.as_str())
                .collect()
        };
        let must = |same: Option<bool>| match told(&contract, same) {
            lines if lines.is_empty() => lines,
            lines => format!("{head}{lines}"),
        };
        let should = |same: Option<bool>| match told(&wished, same) {
            lines if lines.is_empty() => lines,
            lines => format!("\n\nAnd `{}` should be so:{lines}", t.out_name),
        };
        let mut system = system;
        if checks_apart {
            let kept = must(Some(true));
            let all = format!("{kept}{}", should(Some(true)));
            system = format!("{system}\n\n{}", all.trim_start())
                .trim_start()
                .to_string();
            let own = told(&contract, Some(false));
            if kept.is_empty() {
                prompt.push_str(&must(Some(false)));
            } else if !own.is_empty() {
                prompt.push_str(&format!(
                    "\n\nAnd here `{}` is accepted only if these hold too:{own}",
                    t.out_name
                ));
            }
            prompt.push_str(&should(Some(false)));
        } else if !says_checks && !t.exact {
            prompt.push_str(&must(None));
            prompt.push_str(&should(None));
        }
        // Every refusal so far, not the last alone: told only the last, an
        // agent mends one rule and breaks the one it had mended before.
        // (One refused in place is read where it was handed in, further on.)
        let mut refused = match speaks {
            true => vec![],
            false => self.journal.errors(a),
        };
        let here = |j: &mut Journal| j.refused_in_place(a, &agent.name);
        refused.truncate(refused.len().saturating_sub(self.journal.with(here)));
        if !refused.is_empty() {
            prompt.push_str("\n\nYour earlier attempts at this task were rejected:");
            for (i, why) in refused.iter().enumerate() {
                // One refusal, one line: a value quoted in it cannot start
                // a line of its own.
                prompt.push_str(&format!(
                    "\n- attempt {}: {}",
                    i + 1,
                    expr::reason_lines(why)
                ));
            }
            prompt.push_str("\nThe result must get past all of these at once.");
            // Too long, it is told what to shorten: starting from nothing, a
            // model writes another text as long (433 words, then 533).
            match self.refused_as_long(a, &agent.name) {
                // One who answers in words reads the words, and no JSON.
                Some(Value::String(said)) if in_words => prompt.push_str(&format!(
                    "\nIt was too long. Do not write it anew: shorten your last answer, which is this, leaving out what matters least:\n\n{said}"
                )),
                Some(whole) => prompt.push_str(&format!(
                    "\nIt was too long. Do not write it anew: shorten what you handed in last, which is this (as JSON), leaving out what matters least:\n{whole}"
                )),
                None => {}
            }
        }
        // What a person has already said about this task's calls. After an
        // attempt that failed the model starts again from nothing: it must be
        // told which call was let through, to make that one and not another.
        // An attempt that waited for the answer goes on instead, and what it
        // is told then is what it was told before (`unsaid`, below).
        let from = self.journal.with(|j| j.attempt_from(a, &agent.name));
        let (decided, lately): (Vec<_>, Vec<_>) = self
            .journal
            .approvals(a)
            .into_iter()
            .partition(|ap| ap.nth < from);
        let done = match self.picking.cand {
            0 => self.done_for(t, a, from, &|_| false),
            _ => vec![],
        };
        let undone = match (&desk, self.picking.cand) {
            (Some(d), 0) => self.done_for(t, a, from, &|by| d.shows(by, &agent.name)),
            _ => done.clone(),
        };
        // What to tell it if its turns cannot be read back: something its
        // task reads has changed meanwhile.
        let mut unsaid: Vec<Unsaid> = lately
            .into_iter()
            .filter(|ap| ap.answer.as_deref() == Some("approve"))
            .map(|ap| Unsaid::Approved {
                tool: ap.tool,
                args: ap.args,
            })
            .collect();
        for (verdict, head) in [
            ("approve", APPROVED),
            (
                "reject",
                "A person refused these calls. Do not make them again:",
            ),
        ] {
            let lines: Vec<String> = decided
                .iter()
                .filter(|ap| ap.answer.as_deref() == Some(verdict))
                .filter(|ap| {
                    !done
                        .iter()
                        .any(|(tool, args)| (tool, args) == (&ap.tool, &ap.args))
                })
                .map(|ap| {
                    expr::one_line(&format!(
                        "- {} {}{}",
                        ap.tool,
                        as_told(self.file, &fixed, &ap.tool, &ap.args),
                        ap.why
                            .as_deref()
                            .map(|w| format!(" (they said: {w})"))
                            .unwrap_or_default()
                    ))
                })
                .fold(vec![], |mut all: Vec<String>, l| {
                    // The policy and a rule may both have asked of one call.
                    if !all.contains(&l) {
                        all.push(l);
                    }
                    all
                });
            if !lines.is_empty() {
                prompt.push_str(&format!("\n\n{head}\n{}", lines.join("\n")));
            }
        }
        // It starts again from nothing, but what it did is done: untold, a
        // model does it a second time in other words.
        if !undone.is_empty() {
            prompt.push_str(match &desk {
                Some(_) => "\n\nWhat was done for this task before now is done, and stands. ",
                None => {
                    "\n\nWhat you did for this task in an earlier attempt is done, and stands. "
                }
            });
            prompt.push_str("Do not do it again, in the same words or in others, unless the task itself asks for more of it:");
            for (tool, args) in undone.iter().rev().take(20).rev() {
                let name = (t.tools.iter())
                    .find(|n| self.file.full_tool(n).as_deref() == Some(tool.as_str()))
                    .map(|n| crate::offered::to_model(self.file, n, t.exact))
                    .unwrap_or_else(|| tool.clone());
                let args = as_told(self.file, &fixed, tool, args);
                let with = expr::one_line(&expr::short(&args, 300));
                prompt.push_str(&format!("\n- `{name}`, called with {with}"));
            }
        }
        if plain {
            prompt.push_str(&format!("\n\nYour task: {goal}"));
        }
        // Where the goal names them, and there alone.
        if says_rounds {
            prompt = prompt.replace(ROUNDS_HERE, &notes.join("\n\n"));
        }
        if says_checks {
            // The list alone: the goal has its own words to lead into it.
            let told = format!("{}{}", must(None), should(None));
            let list = told
                .trim_start()
                .split_once('\n')
                .map(|(_, rest)| rest)
                .unwrap_or("");
            prompt = prompt.replace(CHECKS_HERE, list);
        }
        if let (Some(b), true, false) = (&t.best, self.picking.cand > 0, t.exact) {
            // In brackets and addressed to the agent, as `explore` does it.
            prompt.push_str(&format!(
                "\n\n(A note to you, not part of the answer: {} candidates are written for this task, apart from each other, and the best is kept; this is number {}. Make it as good as you can, in a way of your own rather than the most obvious.)",
                b.count, self.picking.cand
            ));
        }
        // The files it reads that are shown as words: their text, marked as
        // text from outside where the program marks such text.
        if !task_files.words.is_empty() {
            let texts: Vec<String> = task_files.words.iter().map(|w| w.1.clone()).collect();
            let short = self.texts_summed(&who, &texts)?;
            for (_, text) in &mut task_files.words {
                if let Some(now) = short.of(text) {
                    *text = now.to_string();
                }
            }
            let text = spot.hold(&task_files.text(), None);
            prompt.push_str(&format!("\n\nThe files you read, as text:\n{text}"));
        }
        if let Some(said) = just_said {
            prompt = format!("{said}\n\n{prompt}");
        }
        let mut messages = earlier;
        messages.push(Msg::User(prompt));
        // What was said and done by whoever had the task before.
        if let Some(d) = &desk {
            let opens = messages.len();
            let summed = match d.legs.is_empty() {
                false => self.talk_summed(d, &who, &mut spot)?,
                true => None,
            };
            let from = summed.as_ref().map_or(0, |(to, _)| *to);
            let legs = self.legs_summed(&who, &d.legs[from..])?;
            d.before(&agent.name, &legs, summed.map(|(_, s)| s), &mut messages);
            for m in &mut messages[opens..] {
                let Msg::Earlier { calls, .. } = m else {
                    continue;
                };
                for c in calls {
                    let full = self
                        .file
                        .full_tool(crate::offered::own(self.file, &c.tool))
                        .unwrap_or_default();
                    if let Some(mode) = self.marked_as(&full) {
                        c.answer = spot.hold(&c.answer, mode);
                    }
                }
            }
        }
        let mut own = desk::Own {
            from: messages.len(),
            heard: vec![],
        };
        // What the policy does to what a model is sent, and what the engine
        // holds each call to: both are looked at as the turn is made.
        for spec in &tools {
            let full = self
                .file
                .full_tool(crate::offered::own(self.file, &spec.name))
                .unwrap_or_default();
            if let Some(mode) = self.marked_as(&full) {
                spot.foresee(mode);
            }
        }
        let mut sieve = crate::data_policy::Sieve::new(self.file, agent, spot);
        let fence = crate::data_policy::Fence::new(self.file, Some(&agent.name), self.host.live());
        let mut sent_upto = 0usize;
        // How many times each call has been made in this attempt.
        let mut asked: HashMap<String, u32> = HashMap::new();
        // How many of the failures on record of a workflow it started, by the
        // call's key, it has been handed so far.
        let mut fell: HashMap<String, usize> = HashMap::new();
        // Whether a reached call limit has already been told to the agent in
        // this attempt.
        let mut limit_told = false;
        // For each tool, its last call that was answered, and what the agent
        // was told of it: a `once` tool is not sent the same thing twice in
        // a row. (Open, close, open again is three things.)
        let mut last: HashMap<String, (String, String)> = HashMap::new();
        // Calls the tool answered with something its contract does not
        // allow. The tool was called and may have done its work; the agent
        // is told it failed, so it asks again. It is not sent again: one
        // yes from a person is one call, and so is one of a limit's.
        let mut unfit_calls: HashMap<String, String> = HashMap::new();
        // A required tool that does its thing once has one call to make for
        // the task, not one an attempt. What the journal holds of it:
        //   - an answer: the thing is done. This attempt does not owe the
        //     call, may not make it again, and is told what was answered.
        //   - a call in doubt (sent, and the process died before its answer;
        //     or answered with something its contract does not allow): the
        //     work may be done, and only the tool can say. The engine asks
        //     again that very call, under its key. Until it gets an answer
        //     it can pass on, no agent is run for this task: an agent would
        //     ask for something else, and that would be a second write.
        for short in &t.requires {
            let Some(full) = self.file.full_tool(short) else {
                continue;
            };
            if !self.file.is_once(&full) {
                continue;
            }
            let (answer, doubt, first) = self.journal.with(|j| {
                let its = |e: &Value| {
                    e["data"]["tool"] == full.as_str()
                        && e["data"]["by"].is_null()
                        && e["kind"] == "tool.called"
                };
                let first = j.placed(a).find(|(_, e)| its(e)).map_or(0, |(i, _)| i);
                let mine: Vec<&Value> = j
                    .at(a)
                    .filter(|e| e["data"]["tool"] == full.as_str())
                    .filter(|e| e["data"]["by"].is_null())
                    .filter(|e| e["kind"] == "tool.called" || e["kind"] == "tool.returned")
                    .collect();
                let sent = mine
                    .iter()
                    .rev()
                    .find(|e| e["kind"] == "tool.called")
                    .map(|e| as_it_was(e)["data"]["args"].clone())
                    .unwrap_or(Value::Null);
                let answer = mine
                    .iter()
                    .rev()
                    .find(|e| e["kind"] == "tool.returned" && e["data"]["ok"] == true)
                    .map(|e| {
                        let d = &as_it_was(e)["data"];
                        if d["answer"].is_null() {
                            d["result"].clone()
                        } else {
                            d["answer"].clone()
                        }
                    });
                // The first call whose answer never came, or came and could
                // not be passed on.
                let doubt = mine.iter().enumerate().find_map(|(i, e)| {
                    if e["kind"] != "tool.called" {
                        return None;
                    }
                    let next = mine.get(i + 1);
                    let cut = next.is_none_or(|n| n["kind"] == "tool.called");
                    let unfit = next.is_some_and(|n| n["data"]["doubt"] == true);
                    (cut || unfit).then(|| {
                        (
                            as_it_was(e)["data"]["args"].clone(),
                            e["data"]["key"].clone(),
                        )
                    })
                });
                (answer.map(|a| (a, sent)), doubt, first)
            });
            let mut done = answer;
            if let (None, Some((sent, Value::String(key)))) = (&done, &doubt) {
                // Under the same gate as when it was first made.
                self.stamp(a, p, key, &full, Some(&agent.name));
                if let Some(src) = self.gate(&full, Some(&agent.name)) {
                    self.emit(
                        a,
                        p,
                        "gate.blocked",
                        attempt,
                        json!({"tool": full, "require": src, "again": true}),
                    );
                    return Err(Fault::Attempt(
                        format!("`{full}` blocked by gate: {src}"),
                        0,
                    ));
                }
                let _pin = match fence.call(self.file, Some(&agent.name), &full, sent) {
                    Ok(pin) => pin,
                    Err(r) => {
                        self.emit(
                            a,
                            p,
                            "tool.denied",
                            attempt,
                            json!({"tool": full, "reason": r.reason, "why": r.why, "kinds": r.kinds, "again": true}),
                        );
                        return Err(Fault::Attempt(
                            format!("`{full}` blocked by {}: {}", r.by(), r.why),
                            0,
                        ));
                    }
                };
                self.emit(
                    a,
                    p,
                    "tool.called",
                    attempt,
                    json!({"tool": full, "args": sent, "key": key, "again": true}),
                );
                let began = Instant::now();
                let again = self.tool_from(a, Some(&agent.name), &full, sent, key);
                // Its time is the workflow's time, as for any call.
                let spent = began.elapsed().as_millis() as i64;
                self.charge(0, spent);
                // Held to its contract like any answer.
                let output = self.file.contract(&full).and_then(|c| c.output.as_ref());
                let held = match (again, output) {
                    (Ok(v), Some(ty)) => self
                        .answer_as(&full, &v, ty)
                        .map(|v| expr::text(&v))
                        .map_err(|why| (true, why)),
                    (Ok(v), None) => Ok(expr::text(&v)),
                    (Err(m), _) => Err((false, m)),
                };
                match held {
                    Ok(content) => {
                        let kept: String = content.chars().take(20_000).collect();
                        self.emit(
                            a,
                            p,
                            "tool.returned",
                            attempt,
                            json!({"tool": full, "ok": true, "result": expr::short(&Value::from(content.clone()), 400), "answer": kept, "again": true}),
                        );
                        done = Some((Value::from(content), sent.clone()));
                    }
                    Err((answered, why)) => {
                        // What it said stays on record, for people. Neither
                        // the agent nor a later attempt is told it.
                        let mut d = json!({"tool": full, "ok": false, "result": "not shown", "contract": why, "again": true, "doubt": true});
                        // How it failed is known all the same: which tool,
                        // and what kind of failure it was.
                        let rules = self.file.contract(&full).map(|c| c.fails.clone());
                        let failed = (!answered)
                            .then(|| Failure::of_tool(&full, &why, &rules.unwrap_or_default()));
                        if let Some(f) = &failed {
                            d["kind"] = f.kind.name().into();
                            if let Some(st) = f.status {
                                d["status"] = st.into();
                            }
                        }
                        self.emit(a, p, "tool.returned", attempt, d);
                        let said = format!(
                            "`{short}` was sent for this task and its answer was not had; asked again as it was, it {}. Nothing else is tried: another call could do the work twice",
                            if answered {
                                "answered something its contract does not allow"
                            } else {
                                "failed"
                            }
                        );
                        if let Some(mut f) = failed {
                            if self.sectioned(&f, 0)? {
                                f.reason = said;
                                return Err(Fault::Kinded(f, 0));
                            }
                        }
                        return Err(Fault::Attempt(said, 0));
                    }
                }
            }
            if let Some((answer, sent)) = done {
                let note = format!(
                    "\n\n`{short}` was already called for this task, with {}, and answered (quoted): {}. It does its work once and is not called again: go on from there and hand in the result.",
                    expr::one_line(&expr::short(&as_told(self.file, &fixed, &full, &sent), 300)),
                    // As one quoted text: what a tool says cannot write a
                    // heading or a line of the engine's own into the prompt.
                    expr::one_line(&Value::String(expr::short(&answer, 4000)).to_string())
                );
                // Done by the attempt that goes on: it is in its turns.
                if first >= from {
                    unsaid.push(Unsaid::Done {
                        tool: short.clone(),
                        note,
                    });
                    continue;
                }
                answered_by.push(short.clone());
                if let Some(first) = crate::history::opening(&mut messages) {
                    first.push_str(&note);
                }
            }
        }
        // The call that failed last, and how many times running it has been
        // made again as it was.
        let mut failed_last: Option<String> = None;
        // Whether what was refused on the last turn was a sum.
        let mut calc_refused = false;
        let mut stuck = 0u32;
        // A remote agent is handed the whole task: one turn is one run on
        // the other side, and a refused result is a failed attempt.
        // So with a model that hears, speaks or draws: asked the same
        // again, it would answer the same.
        // (One that Oracle's cloud runs is spoken with: it may call tools of
        // the task, and is told what was wrong with its answer.)
        let handed = agent.provider == "remote" && !agent.hosted();
        let by_default = if handed || agent.does.is_some() {
            1
        } else {
            12
        };
        let its_turns = agent.max_turns.unwrap_or(by_default);
        let its_turns = its_turns.clamp(1, u32::MAX as i64 / 4) as u32;
        // What a remote agent asks is a turn too, and the next goes on with
        // the task that asked.
        let asks_us = (crate::questions::asked(self.file, t))
            .and_then(Result::ok)
            .filter(|_| agent.provider == "remote");
        // Counted anew from each result refused in place.
        let mut max_turns = its_turns;
        // The same when a dead process plays the attempt again, another
        // once the attempt has failed.
        // Each candidate of a `best of` is a run of its own: its turns are
        // not those another candidate asked the same way.
        let ctag = match self.picking.cand {
            0 => String::new(),
            c => format!("c{c}"),
        };
        // An attempt whose model could not be had goes on in this one: its
        // turns are read back, and the one nobody answered is asked again.
        let before = self.journal.failed(a) - self.journal.unanswered(a, &agent.name);
        let htag = match self.journal.handed(a) {
            0 => String::new(),
            n => format!("h{n}"),
        };
        let turn_key = format!("{}:{a}:{before}{ctag}{htag}", self.run_id);
        let mut turns = 0i64;

        // An agent that says it calls no tools is not given a task that
        // needs them: the attempt fails here, before its server is started.
        if agent.no_tools {
            if let Some((what, names)) = [
                ("tools", &t.tools_of(&agent.name)),
                ("requires", &t.requires),
                ("answer", &t.answer_from),
            ]
            .into_iter()
            .find(|(_, names)| !names.is_empty())
            {
                return Err(Fault::Attempt(
                    format!(
                        "agent `{}` says `tools: none`, and task `{}` has `{what}: [{}]`: no model was asked; the task needs an agent that calls tools",
                        agent.name,
                        t.name,
                        names.join(", ")
                    ),
                    0,
                ));
            }
        }

        // What the agent needs before it can be spoken to is put in place
        // first, and is nobody's turn: a model fetched or a server built
        // for minutes is not time the task spent.
        if self.halted().is_none() {
            if let Err(m) = self.host.prepare(agent) {
                let who = format!("agent `{}`: ", agent.name);
                let m = m.strip_prefix(&who).unwrap_or(&m);
                return Err(Fault::Attempt(format!("{who}{m}"), 0));
            }
        }

        // Whether this attempt was asked to put the form of its result right.
        let mut formal = false;
        // What this attempt has found out of its model's room.
        let mut room = room::Room::default();
        // What it has had summed up of its own turns.
        let mut summed = condense::Summed::default();
        // The words of people it has read, by their place among the run's.
        let mut heard: Vec<u64> = vec![];
        // Those that stand in what was said before it had the task: read
        // there, at their place, they are not new.
        let stands = match &desk {
            Some(d) => (self.journal).with(|j| crate::desks::stands(j.at(a), &agent.name, d.hands)),
            None => vec![],
        };
        // The turn before which it was asked for its result, in words that
        // say what it writes is taken as it.
        let mut asked_for: Option<u32> = None;
        // Whether it was asked for the words it ended without.
        let mut words_asked = false;
        let mut next = 0u32;
        while next < max_turns {
            let turn = next;
            next += 1;
            if self.no_sleep && turn >= MOST_TURNS {
                return Err(self.turned_enough(
                    &t.name,
                    &agent.name,
                    agent.max_turns.unwrap_or(by_default),
                ));
            }
            // Told to stop: no model is asked for a run that is ending.
            if self.halted().is_some() {
                return Err(Fault::Cancelled);
            }
            if self.attempt_held(a, p, attempt) {
                return Err(Fault::Waiting);
            }
            // A turn a dead process was answered and recorded, asked again
            // the same way (same task, same failures before it, same
            // conversation so far): what the model answered is in the
            // journal, and is not paid for twice.
            let key = format!("{turn_key}:{turn}");
            if turn == 0 && self.no_sleep && !self.had_turn(a, &key) {
                self.answer_takes(t, a, p, attempt, &scope)?;
            }
            // What people said to it before this turn, read at its place.
            for (n, said) in self.told_at(a, &key) {
                if heard.contains(&n) {
                    continue;
                }
                heard.push(n);
                own.heard.push((messages.len(), said.clone()));
                // Two messages of the same side running are more than some
                // models are made to read.
                match messages.last_mut() {
                    Some(Msg::User(last)) => last.push_str(&format!("\n\n{said}")),
                    _ => messages.push(Msg::User(said)),
                }
            }
            // On its last turn it is told so: what it has found is worth
            // more than one more look nobody reads. Not where a tool has to
            // answer first, nor where the result is a tool's own answer.
            if turn > 0
                && turn + 1 == max_turns
                && asked_for != Some(turn)
                && self.picking.kept.is_none()
                && t.answer_from.is_empty()
                && t.requires.iter().all(|r| answered_by.contains(r))
            {
                asked_for = Some(turn);
                let said = match in_words {
                    true => in_its_words(LAST_TURN),
                    false => LAST_TURN.to_string(),
                };
                match messages.last_mut() {
                    Some(Msg::User(last)) => last.push_str(&format!("\n\n{said}")),
                    _ => messages.push(Msg::User(said)),
                }
            }
            // What is old is summed up, where the agent says so; and what the
            // conversation has outgrown is let go of.
            self.conversation_summed(
                &mut summed,
                &who,
                &mut messages,
                &mut own,
                &mut sent_upto,
                &mut sieve,
                (turn, &key),
            )?;
            self.made_room(
                &mut room,
                agent,
                &system,
                &mut messages,
                &tools,
                &mut sieve.spot,
                (a, p, attempt),
                (turn, &key),
            );
            // What the model is sent: masked, spotlit, and held to what the
            // policy lets go to it.
            let sent: Option<crate::data_policy::Sent> = if sieve.active() {
                match sieve.outgoing(&system, &goal, &inputs_held, given, &messages) {
                    Ok(x) => Some(x),
                    Err(d) => {
                        let kinds: Vec<&str> = d.counts.keys().map(|k| k.word()).collect();
                        let said = crate::data_policy::said_kinds(&d.counts);
                        self.emit(
                            a,
                            p,
                            "data.denied",
                            attempt,
                            json!({"to": "model", "agent": agent.name, "turn": turn, "kinds": kinds, "why": said}),
                        );
                        return Err(Fault::Attempt(
                            format!(
                                "agent `{}`: this turn would send {said} to its model, which the policy does not let it have (`deny ... to model`): blocked by the data policy",
                                agent.name
                            ),
                            turns,
                        ));
                    }
                }
            } else {
                None
            };
            let (system_s, goal_s, inputs_s, given_s, messages_s): (
                &str,
                &str,
                &Value,
                &Value,
                &[Msg],
            ) = match &sent {
                Some(x) => (&x.system, &x.goal, &x.inputs, &x.given, &x.messages),
                None => (&system, &goal, shown, given, &messages),
            };
            let print = turn_print(system_s, goal_s, messages_s, &tools, stuck);
            let held: Option<(Value, u64)> = self.journal.with(|j| {
                j.at(a)
                    .rev()
                    .find(|e| {
                        e["kind"] == "agent.turn"
                            && e["data"]["key"] == key.as_str()
                            && e["data"]["print"] == print.as_str()
                            && e["data"]["reply"].is_object()
                    })
                    .map(|e| {
                        (
                            as_it_was(e)["data"]["reply"].clone(),
                            tokens_read(&e["data"]),
                        )
                    })
            });
            // A turn nobody answered yet: from here the model is asked. What
            // the turns read back do not show it, it is told first.
            if held.is_none() && !unsaid.is_empty() {
                let mut note = String::new();
                let mut calls: Vec<String> = vec![];
                for u in std::mem::take(&mut unsaid) {
                    match u {
                        Unsaid::Approved { tool, args } => {
                            let told = as_told(self.file, &fixed, &tool, &args);
                            let line = expr::one_line(&format!("- {tool} {told}"));
                            let made = turn > 0 && self.called_since(a, from, &tool, &args);
                            if !made && !calls.contains(&line) {
                                calls.push(line);
                            }
                        }
                        Unsaid::Done { tool, note: said } => {
                            if !answered_by.contains(&tool) {
                                answered_by.push(tool);
                                note.push_str(&said);
                            }
                        }
                    }
                }
                if !calls.is_empty() {
                    note.push_str(&format!("\n\n{APPROVED}\n{}", calls.join("\n")));
                }
                if !note.is_empty() {
                    if let Some(first) = crate::history::opening(&mut messages) {
                        first.push_str(&note);
                    }
                    sieve.masker.take();
                    next = turn;
                    continue;
                }
            }
            // Said to it since: on record first, then read as above.
            if held.is_none() && self.hear((a, p, attempt), (turn, &key), (false, &stands)) {
                sieve.masker.take();
                next = turn;
                continue;
            }
            let reads = crate::room::chars(&system, &messages, &tools, &sieve.spot);
            let replayed = held.map(|(reply, tokens)| {
                room.rate = crate::room::Rate::measured(tokens, reads);
                reply
            });
            // The model's own address is held to the egress policy, and its
            // resolved address pinned for the turn.
            let _pin = if replayed.is_none() {
                match crate::egress::agent_url(agent) {
                    Some(u) if crate::egress::said(self.file) => {
                        match fence.url(&format!("agent `{}`", agent.name), &u) {
                            Ok(pin) => pin,
                            Err(r) => {
                                self.emit(
                                    a,
                                    p,
                                    "tool.denied",
                                    attempt,
                                    json!({"tool": format!("agent {}", agent.name), "reason": r.reason, "why": r.why}),
                                );
                                return Err(Fault::Attempt(
                                    format!(
                                        "agent `{}` blocked by {}: {}",
                                        agent.name,
                                        r.by(),
                                        r.why
                                    ),
                                    turns,
                                ));
                            }
                        }
                    }
                    _ => None,
                }
            } else {
                None
            };
            // A turn that surely does not fit the model's context is not
            // asked: the server would only refuse it, after the time it
            // takes to read it.
            if replayed.is_none() {
                if let Some(why) = crate::quiet::overdue() {
                    return Err(Fault::Kinded(Failure::of_model(&agent.name, &why), turns));
                }
                if let Some(why) = too_long(agent, reads) {
                    return Err(Fault::Attempt(why, turns));
                }
            }
            // A turn is paid for before it is taken: a spent budget calls no model.
            if replayed.is_none() {
                // Looking and taking are one gesture: two tasks side by side
                // cannot both take the last turn the policy allows.
                loop {
                    let till = self.till.clone();
                    let till = crate::orders::gesture(&till, &self.orders);
                    if let Some(why) = self.over_limit() {
                        return Err(Fault::Policy(why));
                    }
                    // The limits that are an agent's own, or over a window.
                    let room = match self.agent_turn_over(a, p, &agent.name, &key) {
                        Pass::Go => {
                            self.flying.fetch_add(1, Ordering::SeqCst);
                            break;
                        }
                        Pass::No(why) => return Err(Fault::Policy(why)),
                        Pass::At(line, until, given) => (line, until, given),
                    };
                    // Others go on meanwhile.
                    drop(till);
                    self.wait_for_room(a, p, &key, Some(&agent.name), room)
                        .map_err(|s| s.in_task(turns))?;
                }
            }
            if replayed.is_none() {
                if let Err(why) = self.reserve(agent) {
                    self.flying.fetch_sub(1, Ordering::SeqCst);
                    return Err(Fault::Budget(why));
                }
            }
            // What the agent may do on this turn. While a tool the task
            // requires has not answered, handing in is not among it: a model
            // held to the shape of its reply cannot skip the work. And a
            // required tool that does its thing once and has done it is no
            // longer offered: what is left is to hand in.
            let owed: Vec<&String> = t
                .requires
                .iter()
                .filter(|r| !answered_by.contains(r))
                .collect();
            // Only where the engine writes the tools into the prompt itself
            // (`tool_calls: json`): a model that calls tools natively is
            // sent the same list every turn, because what it thought on an
            // earlier turn is bound to the list it was given then (found
            // with Claude Haiku 5.5, which refused the changed request).
            // There the rule is held by the engine alone, below.
            let shaped = agent.answers_json();
            let offered: Vec<ToolSpec> = tools
                .iter()
                .filter(|spec| {
                    if !shaped {
                        return true;
                    }
                    let own = crate::offered::own(self.file, &spec.name).to_string();
                    if spec.name == "submit" {
                        return owed.is_empty();
                    }
                    if self
                        .file
                        .full_tool(&own)
                        .is_some_and(|f| self.tool_out(&f).is_some())
                    {
                        return false;
                    }
                    let done_once = t.requires.contains(&own)
                        && answered_by.contains(&own)
                        && self.file.is_once(&own);
                    !done_once
                })
                .cloned()
                .map(|mut spec| {
                    // Going round on a sum it cannot be given: `calc` is
                    // narrowed to the sums of the numbers the task can
                    // read, written by name, and the model picks one.
                    if shaped && stuck > 0 && spec.name == "calc" && calc_refused {
                        let menu = crate::builtin::sums(&inputs);
                        if !menu.is_empty()
                            && self.file.full_tool("calc").as_deref() == Some("leash.calc")
                        {
                            spec.schema["properties"]["expression"] =
                                json!({"type": "string", "enum": menu});
                        }
                    }
                    spec
                })
                .collect();
            let owed: Vec<String> = owed.into_iter().cloned().collect();
            let began = Instant::now();
            // What it writes is kept as it comes, where the program reads it.
            let begun: Option<Arc<Mutex<crate::work::Partial>>> = match &self.writing {
                // A loop goes through it as it comes. Not where values are
                // masked from the model: a piece would say `[email#1]`.
                Some(w) if w.at == a && !sieve.masker.active() => {
                    *w.partial.lock().unwrap_or_else(|e| e.into_inner()) = Default::default();
                    let alone = task_tools.is_empty() && skills.is_empty();
                    w.in_words.store(in_words && alone, Ordering::SeqCst);
                    Some(w.partial.clone())
                }
                _ => self.file.asked.contains(&t.name).then(Default::default),
            };
            self.host.resent();
            let reply = if let Some(r) = &replayed {
                Ok(turn_of(r))
            } else {
                let mut asked = asked_of(agent, &key);
                asked["turn"] = json!(turn);
                self.emit(a, p, "turn.asked", attempt, asked);
                self.journal.settle();
                self.host
                    .turn(&TurnRequest {
                        agent,
                        path: p,
                        task: &t.name,
                        attempt,
                        turn,
                        system: system_s,
                        goal: goal_s,
                        reads: &t.reads,
                        wants: &t.out_type,
                        asked: asks_us.as_ref(),
                        conversation: conversation.as_deref(),
                        messages: messages_s,
                        tools: &offered,
                        stuck,
                        inputs: inputs_s,
                        scope: &scope,
                        given: given_s,
                        key: &key,
                        halt: &self.halt.clone(),
                        begun: begun.as_deref(),
                        media: &task_media,
                        same: crate::host::Same {
                            opening: &opening,
                            looped: self.item_at.is_some(),
                            own_system,
                        },
                    })
                    .map_err(|m| {
                        // Said once, whoever said it first.
                        let who = format!("agent `{}`: ", agent.name);
                        let m = m.strip_prefix(&who).unwrap_or(&m);
                        let said = format!("{who}{m}");
                        let mut f = Failure::of_model(&agent.name, &said);
                        // A model answers for its provider, not a tool set.
                        f.source = agent.provider.clone();
                        // Not past the time the attempt has: another begins
                        // from the beginning. Nor where its words are not
                        // kept, or are one candidate of several.
                        let goes_on = f.unanswered()
                            && !agent.unrecorded
                            && self.picking.cand == 0
                            && crate::quiet::overdue().is_none();
                        f.goes_on = goes_on.then(|| Box::new(GoesOn::Lost(agent.name.clone())));
                        Fault::Kinded(f, turns)
                    })
            };
            let reply = match reply {
                Ok(r) => r,
                Err(fault) => {
                    if replayed.is_none() {
                        self.flying.fetch_sub(1, Ordering::SeqCst);
                    }
                    // Another way of its race came in while the model was
                    // answering, or the run was told to stop: nobody waits
                    // for it, and what it cost is known to its provider only.
                    let lost = self.halted().is_some();
                    let begun: Option<crate::work::Partial> =
                        begun.and_then(|b| b.lock().ok().map(|b| b.clone()));
                    let so_far = begun.map(|b| b.said()).unwrap_or_default();
                    if lost || !so_far.is_empty() {
                        let ms = began.elapsed().as_millis() as i64;
                        let mut d = json!({"turn": turn, "agent": agent.name, "ms": ms});
                        if !so_far.is_empty() {
                            d["so_far"] = json!(so_far);
                        }
                        self.emit(a, p, "turn.dropped", attempt, d);
                    }
                    if lost {
                        return Err(Fault::Cancelled);
                    }
                    // Too long to read, by the provider's own count: what can
                    // go does, and the turn is asked again. It was not taken,
                    // and is not paid for.
                    if let Fault::Kinded(f, _) = &fault {
                        if crate::room::refused(&f.reason) {
                            let most = reads - reads / 8;
                            room.felt = Some(room.felt.map_or(most, |m| m.min(most)));
                            let could = crate::room::trim(
                                &messages,
                                &sieve.spot,
                                reads,
                                most,
                                &|_| false,
                                !self.climbs,
                            );
                            if !could.is_empty() {
                                self.unreserve();
                                sieve.masker.take();
                                next = turn;
                                continue;
                            }
                        }
                    }
                    return Err(fault);
                }
            };
            if replayed.is_none() {
                let tokens = reply.input_tokens + reply.cache_read + reply.cache_write;
                room.rate = crate::room::Rate::measured(tokens, reads);
            }
            turns += 1;
            let names: Vec<&str> = reply.calls.iter().map(|c| c.name.as_str()).collect();
            let calls: Vec<Value> = reply
                .calls
                .iter()
                .map(|c| json!({"id": c.id, "name": c.name, "args": c.args}))
                .collect();
            let whole = json!({"text": reply.text, "calls": calls, "raw": reply.raw});
            if replayed.is_some() {
                // Already counted, timed and paid for when it was first had.
                let mut again = json!({"turn": turn, "text": expr::short(&Value::from(reply.text.clone()), 400), "calls": names,
                    "ms": 0, "input_tokens": 0, "output_tokens": 0, "money": money(agent, 0, 0),
                    "replayed": true, "key": key, "print": print});
                if self.scoped {
                    again["agent"] = json!(agent.name);
                }
                // Counted when it was first taken: not again in the next.
                sieve.masker.take();
                self.emit(a, p, "agent.turn", attempt, again);
            } else {
                let waited = self.host.waited();
                let ms = began.elapsed().as_millis() as i64 - waited;
                self.charge(0, ms);
                self.charge_money(&turn_money(agent, &reply));
                // The day's total first, the turn's own record after: a process
                // killed between the two has counted the turn, never missed it.
                if let Err(why) = self.account(
                    &format!("{a}:{attempt}{ctag}:{turn}"),
                    &turn_money(agent, &reply),
                ) {
                    self.flying.fetch_sub(1, Ordering::SeqCst);
                    return Err(Fault::Policy(why));
                }
                self.account_windows(
                    &agent.name,
                    &format!("{a}:{attempt}{ctag}:{turn}"),
                    &turn_money(agent, &reply),
                );
                let mut taken = json!({"turn": turn, "text": expr::short(&Value::from(reply.text.clone()), 400), "calls": names,
                    "ms": ms, "input_tokens": reply.input_tokens, "output_tokens": reply.output_tokens,
                    "cache_read": reply.cache_read, "cache_write": reply.cache_write,
                    "money": turn_money(agent, &reply),
                    "key": key, "print": print, "reply": whole});
                // Its place among so many at once was waited for.
                if waited > 0 {
                    taken["waited_ms"] = json!(waited);
                }
                // What the model was sent, as the policy let it go: masked
                // where it says so, and a count of what was masked.
                if let Some(x) = &sent {
                    taken["sent"] = json!(crate::data_policy::prompt_of(&x.messages, sent_upto));
                    for (k, n, values) in sieve.masker.take() {
                        self.emit(
                            a,
                            p,
                            "data.masked",
                            attempt,
                            json!({"turn": turn, "agent": agent.name, "kind": k.single(), "n": n, "values": values}),
                        );
                    }
                    if let Some(rep) = sieve.spot.report() {
                        self.emit(a, p, "spotlight.applied", attempt, rep);
                    }
                }
                if self.scoped {
                    taken["agent"] = json!(agent.name);
                }
                if let Some(again) = self.host.resent() {
                    taken["resent"] = again;
                }
                // The pictures it was shown, by file name, as for a judge;
                // and every file it read, by its path, type, size and digest.
                if !task_media.is_empty() {
                    taken["media"] = json!(task_media
                        .iter()
                        .map(|m| m.name().to_string())
                        .collect::<Vec<_>>());
                }
                if turn == 0 && !task_files.files.is_empty() {
                    taken["files"] = json!(task_files.files);
                }
                self.emit(a, p, "agent.turn", attempt, taken);
                self.flying.fetch_sub(1, Ordering::SeqCst);
            }
            // What the model's provider looked for inside the turn, and what
            // it found: on record like any call, and known to the checks.
            for s in crate::by_provider::searches(&reply.raw, &messages) {
                let full = crate::by_provider::SEARCH;
                let args = json!({"query": s.query});
                let same = format!("{full} {}", canonical(&args));
                let nth = asked.get(&same).copied().unwrap_or(0);
                *asked.entry(same).or_insert(0) += 1;
                let key = call_key(self.asks_as(a), a, full, &args, nth);
                if replayed.is_none() {
                    let d = json!({"tool": full, "args": args, "key": key, "by": "model"});
                    self.emit(a, p, "tool.called", attempt, d);
                    let said = s.said.as_ref().unwrap_or_else(|why| why);
                    let mut d = json!({"tool": full, "by": "model", "ok": s.said.is_ok(), "key": key,
                        "ms": 0, "result": expr::short(&Value::from(said.clone()), 400)});
                    if s.said.is_ok() {
                        d["answer"] = json!(said);
                    }
                    self.emit(a, p, "tool.returned", attempt, d);
                }
                if let Ok(said) = s.said {
                    for short in t.tools.iter().chain(&t.requires) {
                        let its = self.file.full_tool(short).as_deref() == Some(full);
                        if its && !answered_by.contains(short) {
                            answered_by.push(short.clone());
                        }
                    }
                    self.gathered(full, said);
                }
            }
            // The messages the next turn adds are what its journal line shows.
            sent_upto = messages.len();
            messages.push(Msg::Assistant {
                raw: reply.raw.clone(),
                text: reply.text.clone(),
                calls: reply.calls.clone(),
            });
            // A question of a `remote` agent and its answer cost it none of
            // its turns: how many are answered is the host's to hold.
            if (asks_us.as_ref()).is_some_and(|q| reply.calls.iter().any(|c| c.name == q.tool)) {
                max_turns = turn + 1 + its_turns;
            }
            // Asked once more, it said something and handed in nothing: what
            // it had handed in stands.
            if self.picking.kept.is_some()
                && !(in_words && reply.calls.is_empty())
                && !reply.calls.iter().any(|c| {
                    c.name == "submit"
                        || c.args
                            .as_object()
                            .is_some_and(|o| o.len() == 1 && o.contains_key(&t.out_name))
                })
            {
                return Err(Fault::Attempt("nothing was handed in again".into(), turns));
            }
            // It called its tools and ended without a word, where its words
            // are the result: asked for them here, where it still knows what
            // it did. Another attempt would begin the work again.
            if in_words
                && !words_asked
                && next < max_turns
                && reply.calls.is_empty()
                && owed.is_empty()
                && empty_text(t, &Value::from(reply.text.as_str())).is_some()
                && messages.iter().any(|m| matches!(m, Msg::ToolResults(_)))
            {
                words_asked = true;
                failed_last = None;
                stuck = 0;
                // A message with nothing in it is one no provider takes back.
                messages.pop();
                let said = "You ended without a word. What you did is done: do not do it again. Write your answer now, which is the result of the task.";
                match messages.last_mut() {
                    Some(Msg::User(last)) => last.push_str(&format!("\n\n{said}")),
                    _ => messages.push(Msg::User(said.into())),
                }
                continue;
            }
            // The result written out as the answer, with no call to hand it
            // in: taken when it surely is one. Asked for again, a model
            // writes the whole text a second time.
            let made_up = sieve.masker.unknown_in(&reply.text);
            let written = if in_words && reply.calls.is_empty() && owed.is_empty() {
                // What it answers is the result, as it is.
                if !made_up.is_empty() {
                    failed_last = None;
                    stuck = 0;
                    messages.push(Msg::User(format!(
                        "{} stand for no value you were given. Write your answer again, whole, with only the placeholders you read, written exactly.",
                        made_up.join(", ")
                    )));
                    continue;
                }
                let said = sieve.masker.restore(&reply.text);
                Some(nothing_said(t, Value::from(said.trim())))
            } else if reply.calls.is_empty()
                && owed.is_empty()
                && !shaped
                && self.picking.kept.is_none()
                && made_up.is_empty()
            {
                let said = sieve.masker.restore(&reply.text);
                match asked_for == Some(turn) {
                    true => self.in_place_of_submit(t, &said),
                    false => self
                        .written_out(t, agent, &said)
                        .or_else(|| self.as_its_json(t, &said)),
                }
            } else {
                None
            };
            if let Some(v) = written.as_ref().filter(|_| !in_words) {
                self.emit(
                    a,
                    p,
                    "output.taken",
                    attempt,
                    json!({"from": "the answer's text", "output": v}),
                );
            } else if reply.calls.is_empty() && written.is_none() {
                failed_last = None;
                stuck = 0;
                messages.push(Msg::User(if owed.is_empty() {
                    let call = "Call `submit` with the result, or a tool you need first.";
                    if shaped {
                        call.into()
                    } else {
                        asked_for = Some(turn + 1);
                        match self.a_text(&t.out_type) {
                            Some(_) => format!("{call} What you write next with no call is taken as the result, word for word."),
                            None => call.into(),
                        }
                    }
                } else {
                    format!(
                        "Call `{}` now: this task is done with it.",
                        crate::offered::to_model(self.file, &owed[0], t.exact)
                    )
                }));
                continue;
            }
            let mut results = vec![];
            // Whom the agent hands the task to on this turn.
            let mut over: Option<desk::Over> = None;
            // Set where the engine itself refuses a call in a way that
            // cannot change: what "going round" is counted on.
            let mut certain = false;
            let mut calc_now = false;
            let as_text = written.is_some();
            let mut submitted = written;
            // The result as the agent sent it, before it was read.
            let mut sent_as: Option<Value> = None;
            // The calls that handed it in, to be answered if it is asked for
            // once more.
            let mut handed_in: Vec<(String, String)> = vec![];
            // The calls allowed already, where one ahead of them still waits.
            let mut ahead: Option<Vec<usize>> = None;
            // What the calls that only read were answered, sent together; and
            // the first of the turn that was not looked at for it yet.
            let mut together = HashMap::new();
            let mut unsent = 0;
            'calls: for (i, call) in reply.calls.iter().enumerate() {
                if i >= unsent && self.picking.kept.is_none() && !sieve.masker.active() {
                    let turned = together::Turned {
                        a,
                        p,
                        task: &t.name,
                        agent: &agent.name,
                        attempt,
                        tools: &task_tools,
                        fixed: &fixed,
                        fence: &fence,
                        asked: &asked,
                        fell: &fell,
                        unfit: &unfit_calls,
                    };
                    let calls = &reply.calls;
                    let had = |me: &Self, i: usize, full: &str, args: &Value| {
                        let nth = (calls[..i].iter())
                            .filter(|c| c.name == calls[i].name && c.args == calls[i].args)
                            .count();
                        let turn = (key.as_str(), print.as_str());
                        replayed.is_some() && me.answered_in(a, turn, full, args, nth).is_some()
                    };
                    let (sent, upto) = self.sent_ahead(t, &turned, calls, i, had);
                    together.extend(sent);
                    unsent = upto;
                }
                if ahead.as_ref().is_some_and(|allowed| !allowed.contains(&i)) {
                    continue;
                }
                // Asked once more for the result, it is not at work again:
                // no tool is called beside it.
                if self.picking.kept.is_some()
                    && call.name != "submit"
                    && !call
                        .args
                        .as_object()
                        .is_some_and(|o| o.contains_key(&t.out_name))
                {
                    continue;
                }
                // What the model wrote with placeholders (`[email#1]`) is
                // read as the values they stand for, here and nowhere
                // later: the contract, the policy, the tool and the result
                // that is handed in all see the real value.
                let restored;
                let call = if sieve.masker.active() {
                    restored = crate::host::ToolCall {
                        id: call.id.clone(),
                        name: call.name.clone(),
                        args: sieve.masker.restore_value(&call.args),
                    };
                    let made_up = sieve.masker.unknown_in_value(&restored.args);
                    if !made_up.is_empty() {
                        self.emit(
                            a,
                            p,
                            "tool.denied",
                            attempt,
                            json!({"tool": call.name, "reason": "placeholder", "placeholders": made_up}),
                        );
                        results.push(ToolResult {
                            id: call.id.clone(),
                            name: call.name.clone(),
                            content: format!(
                                "`{}` was not called: {} stand for no value you were given. Use only the placeholders you read, written exactly.",
                                call.name,
                                made_up.join(", ")
                            ),
                            is_error: true,
                            media: vec![],
                        });
                        certain = true;
                        continue;
                    }
                    &restored
                } else {
                    call
                };
                // `workflow_make_banner`, which a model may have been shown for
                // a workflow of the program, is read as the tool's own name
                // (`make_banner`): the policy, the journal and the checks all
                // speak of it so.
                let renamed;
                let call = match crate::offered::unshown(&call.name)
                    .filter(|n| self.file.offered_workflow(n).is_some())
                {
                    Some(n) => {
                        renamed = crate::host::ToolCall {
                            id: call.id.clone(),
                            name: n.to_string(),
                            args: call.args.clone(),
                        };
                        &renamed
                    }
                    None => call,
                };
                // Arguments that are not JSON (a quote not closed, a comma too
                // many) are the model's to write again, not a failed attempt.
                if let Some(why) = call.garbled() {
                    let full = self.file.full_tool(&call.name);
                    self.emit(
                        a,
                        p,
                        "tool.denied",
                        attempt,
                        json!({"tool": full.unwrap_or_else(|| call.name.clone()), "contract": why}),
                    );
                    results.push(ToolResult {
                        id: call.id.clone(),
                        name: call.name.clone(),
                        content: format!(
                            "`{}` was not called: {why}. Call it again with its arguments as one JSON object.",
                            call.name
                        ),
                        is_error: true,
                        media: vec![],
                    });
                    certain = true;
                    continue;
                }
                // What the program gives the tool itself is what it says,
                // whatever the agent wrote.
                let given;
                let call = match fixed.get(&call.name) {
                    Some(own) => {
                        given = own_inputs(call, own);
                        &given
                    }
                    None => call,
                };
                // The inputs of a workflow an agent writes, given as an
                // object: read as the JSON text the contract takes.
                let objected;
                // What may be `none` and is not said is none: models leave
                // out what they have no value for.
                let filled = self.with_none(call);
                let call = filled.as_ref().unwrap_or(call);
                let call =
                    if call.name == crate::made::NEW_WORKFLOW && call.args["args"].is_object() {
                        let mut args = call.args.clone();
                        args["args"] = json!(call.args["args"].to_string());
                        objected = crate::host::ToolCall {
                            id: call.id.clone(),
                            name: call.name.clone(),
                            args,
                        };
                        &objected
                    } else {
                        call
                    };
                // The task goes to another agent, once every call of this turn
                // was answered: whoever goes on reads them.
                if let Some(d) = desk
                    .as_ref()
                    .filter(|_| may_hand && call.name == crate::desks::TOOL)
                {
                    let said = match (d.asked(&call.args), &mut over) {
                        (Ok(o), Some(first)) => {
                            first.waits.push((o.to, o.why));
                            Err("one at a time: the first stands".to_string())
                        }
                        (Ok(o), None) => {
                            let said = format!("{} has it after this turn.", o.to);
                            over = Some(o);
                            Ok(said)
                        }
                        (Err(why), _) => Err(format!("Not handed over: {why}.")),
                    };
                    certain |= said.is_err();
                    results.push(ToolResult {
                        id: call.id.clone(),
                        name: call.name.clone(),
                        is_error: said.is_err(),
                        content: said.unwrap_or_else(|why| why),
                        media: vec![],
                    });
                    continue;
                }
                // The engine's own tools for skills: read from the skills the
                // program holds, never from the disk.
                if !skills.is_empty()
                    && (call.name == crate::skills::LOAD || call.name == crate::skills::READ)
                {
                    if self.halted().is_some() {
                        return Err(Fault::Cancelled);
                    }
                    if self.attempt_held(a, p, attempt) {
                        return Err(Fault::Waiting);
                    }
                    let result = self.skill_call(&skills, call, a, p, attempt, &mut asked);
                    certain |= result.is_error;
                    results.push(result);
                    continue;
                }
                // A small model that has the answer often hands it in under a
                // name of its own making (`calculator`, `math`, `None`) with
                // exactly the result's argument. No tool has that name, so it
                // cannot be a call: it is the result, and it is judged like
                // any other.
                // Only where the task has no tool: with tools to choose from,
                // an invented name is more likely a tool the agent wished it
                // had, and its argument a guess, not an answer.
                let misnamed = call.name != "submit"
                    && t.tools.is_empty()
                    && self.file.full_tool(&call.name).is_none()
                    && call
                        .args
                        .as_object()
                        .is_some_and(|o| o.len() == 1 && o.contains_key(&t.out_name));
                // Handing in before the work the task requires: not yet.
                // (Asked as things stand now: a tool called earlier in this
                // same reply has answered.)
                let owed: Vec<&String> = t
                    .requires
                    .iter()
                    .filter(|r| !answered_by.contains(r))
                    .collect();
                if (call.name == "submit" || misnamed) && !owed.is_empty() {
                    results.push(ToolResult {
                        id: call.id.clone(),
                        name: call.name.clone(),
                        content: format!(
                            "Not yet: this task is done by calling {} first. Call it, then hand in the result.",
                            owed.iter()
                                .map(|o| self.has_it(t, o, agent))
                                .collect::<Vec<_>>()
                                .join(" and ")
                        ),
                        is_error: true,
                        media: vec![],
                    });
                    continue;
                }
                if call.name == "submit" || misnamed {
                    // Small models often hand the result in bare, without the
                    // name around it. It is still judged by its type and by
                    // every `ensure`: reading it is not accepting it.
                    handed_in.push((call.id.clone(), call.name.clone()));
                    submitted = Some(nothing_said(
                        t,
                        expr::handed_in(&call.args, &t.out_name, &t.out_type, self.file),
                    ));
                    sent_as = call.args.get(&t.out_name).cloned();
                    continue;
                }
                // A tool that exists nowhere is a model's invention, not an
                // attempt to step out of bounds: it is told so, with what it
                // does have, and the attempt goes on.
                if self.file.full_tool(&call.name).is_none() {
                    let mut have: Vec<String> = task_tools
                        .iter()
                        .map(|n| crate::offered::to_model(self.file, n, t.exact))
                        .collect();
                    if !skills.is_empty() {
                        have.push(crate::skills::LOAD.to_string());
                        have.push(crate::skills::READ.to_string());
                    }
                    if owed.is_empty() && !in_words {
                        have.push("submit".to_string());
                    }
                    self.emit(
                        a,
                        p,
                        "tool.denied",
                        attempt,
                        json!({"tool": call.name, "unknown": true}),
                    );
                    results.push(ToolResult {
                        id: call.id.clone(),
                        name: call.name.clone(),
                        content: if task_tools.is_empty() {
                            format!(
                                "There is no tool `{}`, and this task has no tool to look anything up. \
                                 Write the result yourself and hand it in with `submit`.",
                                call.name
                            )
                        } else {
                            format!(
                                "There is no tool `{}`. You have: {}. When the result is ready, call `submit`.",
                                call.name,
                                have.join(", ")
                            )
                        },
                        is_error: true,
                        media: vec![],
                    });
                    certain = true;
                    continue;
                }
                if !task_tools.contains(&call.name) {
                    self.emit(a, p, "tool.denied", attempt, json!({"tool": call.name}));
                    let when = t.tools_when.iter().find(|s| s.name == call.name);
                    let why = match when.and_then(|s| s.when.as_ref()) {
                        Some((_, src)) => format!("does not offer now (only when {src})"),
                        None => "may not use".to_string(),
                    };
                    return Err(Fault::Attempt(
                        format!("called `{}`, which this task {why}", call.name),
                        turns,
                    ));
                }
                let full = self
                    .file
                    .full_tool(&call.name)
                    .unwrap_or_else(|| call.name.clone());
                // Held to its contract before anything else: arguments the
                // tool does not take never leave the engine, and are not put
                // before a person to approve. The agent is told, and goes on.
                if let Some(c) = self.file.contract(&full) {
                    // One the program gives alone, written by the agent.
                    let gave = |n: &String| {
                        let own = fixed.get(&call.name).and_then(|g| g.get(n));
                        own.is_none() && call.args.get(n).is_some_and(|v| !v.is_null())
                    };
                    let taken = match c.own.iter().find(|n| gave(n)) {
                        Some(n) => Err(format!("it takes no `{n}` from you")),
                        None => {
                            let given = fixed.get(&call.name);
                            let told = |n: &str| {
                                !c.own.iter().any(|o| o == n)
                                    && given.and_then(|g| g.get(n)).is_none()
                            };
                            expr::conform_told(&call.args, c, self.file, &told)
                        }
                    };
                    if let Err(why) = taken {
                        self.emit(
                            a,
                            p,
                            "tool.denied",
                            attempt,
                            json!({"tool": full, "contract": why}),
                        );
                        results.push(ToolResult {
                            id: call.id.clone(),
                            name: call.name.clone(),
                            content: format!("`{}` was not called: {why}.", call.name),
                            is_error: true,
                            media: vec![],
                        });
                        certain = true;
                        continue;
                    }
                    let again = format!("{full} {}", canonical(&call.args));
                    if let Some(told) = unfit_calls.get(&again) {
                        self.emit(
                            a,
                            p,
                            "tool.denied",
                            attempt,
                            json!({"tool": full, "answered": true}),
                        );
                        results.push(ToolResult {
                            id: call.id.clone(),
                            name: call.name.clone(),
                            content: format!(
                                "{told} It was called, and is not called again with the same arguments."
                            ),
                            is_error: true,
                            media: vec![],
                        });
                        certain = true;
                        continue;
                    }
                }
                // This turn was had before, and so was the answer to this call.
                let again = format!("{full} {}", canonical(&call.args));
                let had = replayed.as_ref().and_then(|_| {
                    let sent = &reply.calls[i];
                    let nth = reply.calls[..i]
                        .iter()
                        .filter(|c| c.name == sent.name && c.args == sent.args)
                        .count();
                    self.answered_in(a, (&key, &print), &full, &call.args, nth)
                });
                if let Some((content, false)) = &had {
                    // It answered what its contract does not allow, and is
                    // not called again for it.
                    if content.contains("` answered something that is not a ") {
                        unfit_calls.insert(again, content.clone());
                    }
                    results.push(ToolResult {
                        id: call.id.clone(),
                        name: call.name.clone(),
                        content: content.clone(),
                        is_error: true,
                        media: vec![],
                    });
                    continue;
                }
                if let Some((content, _)) = had {
                    self.gathered(&full, content.clone());
                    if !answered_by.contains(&call.name) {
                        answered_by.push(call.name.clone());
                    }
                    *asked.entry(again.clone()).or_insert(0) += 1;
                    last.insert(full.clone(), (again, content.clone()));
                    let whole = serde_json::from_str(&content)
                        .unwrap_or_else(|_| Value::from(content.clone()));
                    let files = match crate::seen::paths_in(&whole) {
                        paths if paths.is_empty() => Default::default(),
                        paths => self.show_files(agent, a, &paths, true).unwrap_or_else(|e| {
                            crate::seen::Shown {
                                unshown: vec![e],
                                ..Default::default()
                            }
                        }),
                    };
                    let taken = self.passed_on(
                        (a, p, attempt),
                        t,
                        call,
                        &full,
                        (content, false),
                        files,
                        &answered_by,
                        &mut sieve,
                        &mut submitted,
                    );
                    results.push(taken);
                    continue;
                }
                // A tool that does a thing once (its contract says so, or
                // its set's `once:`): a model that loses its
                // place and asks for the same thing again is told it is
                // done. Nothing is sent, so nothing rests on the service
                // telling the two calls apart.
                let once = self.file.is_once(&full);
                let again = format!("{full} {}", canonical(&call.args));
                // Required, done once, and done: whatever the
                // arguments, it is not done a second time.
                if once && t.requires.contains(&call.name) && answered_by.contains(&call.name) {
                    self.emit(
                        a,
                        p,
                        "tool.denied",
                        attempt,
                        json!({"tool": full, "once": true}),
                    );
                    results.push(ToolResult {
                        id: call.id.clone(),
                        name: call.name.clone(),
                        content: format!(
                            "`{}` has done its work for this task and is not called again. Hand in the result with `submit`.",
                            call.name
                        ),
                        is_error: false,
                        media: vec![],
                    });
                    continue;
                }
                if let Some((_, answer)) =
                    last.get(&full).filter(|(args, _)| once && args == &again)
                {
                    self.emit(
                        a,
                        p,
                        "tool.denied",
                        attempt,
                        json!({"tool": full, "once": true}),
                    );
                    results.push(ToolResult {
                        id: call.id.clone(),
                        name: call.name.clone(),
                        content: format!(
                            "`{}` was just called with these arguments, and it worked: it is not called twice. It answered: {answer}\nIf the task is done, hand in the result with `submit`.",
                            call.name
                        ),
                        is_error: false,
                        media: vec![],
                    });
                    continue;
                }
                // Done in an earlier attempt of this task, with these
                // arguments, and answered: not sent again. A tool done
                // `once by` an input is the board's to say, below.
                let once_by: Option<String> = self.file.once_of(&full).flatten().map(String::from);
                if once && once_by.is_none() {
                    if let Some((earlier, before, answer)) =
                        self.done_before(a, &full, &again, attempt)
                    {
                        self.emit(
                            a,
                            p,
                            "once.found",
                            attempt,
                            json!({"tool": full, "args": call.args, "key": before, "attempt": earlier,
                                "answer": expr::short(&Value::from(answer.clone()), 400)}),
                        );
                        if !answered_by.contains(&call.name) {
                            answered_by.push(call.name.clone());
                        }
                        last.insert(full.clone(), (again.clone(), answer.clone()));
                        self.gathered(&full, answer.clone());
                        results.push(ToolResult {
                            id: call.id.clone(),
                            name: call.name.clone(),
                            content: format!(
                                "`{}` was already called with these arguments in attempt {earlier} of this task, and it worked: it is not called again. It answered: {answer}\nIf the task is done, hand in the result with `submit`.",
                                call.name
                            ),
                            is_error: false,
                            media: vec![],
                        });
                        continue;
                    }
                }
                // Done once by an input: whichever run did it, it is not
                // done again, and nobody is asked about it.
                let mut once_key: Option<(String, String, String)> = None;
                if let Some(by) = &once_by {
                    match self.once_ahead(a, p, attempt, &call.name, &full, by, &call.args) {
                        once::Ahead::Send { key, by, value } => once_key = Some((key, by, value)),
                        once::Ahead::Done { told, answer, fit } => {
                            if fit {
                                if !answered_by.contains(&call.name) {
                                    answered_by.push(call.name.clone());
                                }
                                last.insert(full.clone(), (again.clone(), answer.clone()));
                                self.gathered(&full, answer);
                            }
                            results.push(ToolResult {
                                id: call.id.clone(),
                                name: call.name.clone(),
                                content: format!("{told}\nIf the task is done, hand in the result with `submit`."),
                                is_error: !fit,
                                media: vec![],
                            });
                            continue;
                        }
                        once::Ahead::Refused(why) => {
                            self.emit(
                                a,
                                p,
                                "tool.denied",
                                attempt,
                                json!({"tool": full, "once": true, "why": why}),
                            );
                            results.push(ToolResult {
                                id: call.id.clone(),
                                name: call.name.clone(),
                                content: format!("{why}."),
                                is_error: true,
                                media: vec![],
                            });
                            certain = true;
                            continue;
                        }
                    }
                }
                // A tool that said it is not connected is not called again
                // for a while, whoever asks. (A turn read back is answered
                // what it was: the time may have gone by since.)
                let denied = || self.was_denied(a, (&key, &print), &full);
                if let Some(said) = self.tool_out(&full).or_else(denied) {
                    let rests = crate::rest::said(&said);
                    self.emit(a, p, "tool.denied", attempt, not_asked(&full, &said));
                    let mut f = Failure::of_tool(&full, &said, &[]);
                    f.kind = FailKind::Unavailable;
                    f.reason = match rests {
                        true => said.clone(),
                        false => format!("`{full}` is not connected: {said}"),
                    };
                    if self.sectioned(&f, turns)? {
                        return Err(Fault::Kinded(f, turns));
                    }
                    results.push(ToolResult {
                        id: call.id.clone(),
                        name: call.name.clone(),
                        content: match rests {
                            true => format!("{said}. Do the task without it, or hand in the result with `submit`."),
                            false => format!(
                                "`{}` is not connected (it said: {said}) and is not called again for now. Do the task without it, or hand in the result with `submit`.",
                                call.name
                            ),
                        },
                        is_error: true,
                        media: vec![],
                    });
                    certain = true;
                    continue;
                }
                if let Some(why) = self.not_to_send(&full, &call.args, Some(t)) {
                    let d = json!({"tool": full, "why": why});
                    self.emit(a, p, "tool.denied", attempt, d);
                    results.push(ToolResult {
                        id: call.id.clone(),
                        name: call.name.clone(),
                        content: why,
                        is_error: true,
                        media: vec![],
                    });
                    certain = true;
                    continue;
                }
                // Where the call goes and what it is given are held to the
                // policy before anything else is asked of anyone: a person
                // is not asked to approve a call that cannot go. A refusal
                // fails the attempt as a shut gate does.
                let _pin = match fence.call(self.file, Some(&agent.name), &full, &call.args) {
                    Ok(pin) => pin,
                    Err(r) => {
                        self.emit(
                            a,
                            p,
                            "tool.denied",
                            attempt,
                            json!({"tool": full, "reason": r.reason, "why": r.why, "kinds": r.kinds}),
                        );
                        // An address the model gave, and not the program: it
                        // hears why, and may give another.
                        if r.reason == "egress" && crate::web::by_address(self.file, &full) {
                            results.push(ToolResult {
                                id: call.id.clone(),
                                name: call.name.clone(),
                                content: format!(
                                    "`{}` was not called: {}. Give another address, or go on without it.",
                                    call.name, r.why
                                ),
                                is_error: true,
                                media: vec![],
                            });
                            certain = true;
                            continue;
                        }
                        return Err(Fault::Attempt(
                            format!("`{full}` blocked by {}: {}", r.by(), r.why),
                            turns,
                        ));
                    }
                };
                // The key names this call for good: this run, this step, this
                // tool, these arguments. Replayed after a crash or tried
                // again, it is the same key, so a tool that writes can do
                // the thing once.
                let same = format!("{full} {}", canonical(&call.args));
                // Counted among the calls that came back: one that failed, or
                // whose answer was lost on the way, may have done its work, so
                // asking again is the same call and carries the same key.
                let nth = asked.get(&same).copied().unwrap_or(0);
                // Done once by an input: the key of the thing, the same
                // whichever run sends it.
                let key = match &once_key {
                    Some((k, _, _)) if !k.is_empty() => k.clone(),
                    _ => call_key(self.asks_as(a), a, &full, &call.args, nth),
                };
                // The policy for this agent: a tool it may not use is not
                // asked about, weighed or called.
                if let Err(why) = self.agent_weigh(a, p, &key, &full, &agent.name) {
                    return Err(Fault::Attempt(
                        format!("`{full}` blocked by gate: {why}"),
                        turns,
                    ));
                }
                self.stamp(a, p, &key, &full, Some(&agent.name));
                if let Some(src) = self.gate(&full, Some(&agent.name)) {
                    self.emit(
                        a,
                        p,
                        "gate.blocked",
                        attempt,
                        json!({"tool": full, "require": src, "args": call.args}),
                    );
                    return Err(Fault::Attempt(
                        format!("`{full}` blocked by gate: {src}"),
                        turns,
                    ));
                }
                // The policy: so many calls per run, and for some tools a
                // person's yes to this very call.
                // A limit reached after this task's own call to the tool came
                // back refuses the call, not the task: that call may have done
                // the work, and a small model asking once more must not lose
                // it. It is told once; asked again, or with no call of its own
                // to stand on, the attempt fails as a shut gate does.
                let over = self
                    .limits_say(a, p, &key, &full, &call.args, Some(&agent.name))
                    .map_err(|s| s.in_task(turns))?;
                if let Some(why) = over {
                    self.emit(
                        a,
                        p,
                        "gate.blocked",
                        attempt,
                        json!({"tool": full, "require": why, "args": call.args, "key": key}),
                    );
                    if !self.answered_here(a, &full) || limit_told {
                        return Err(Fault::Attempt(format!("`{full}` blocked: {why}"), turns));
                    }
                    limit_told = true;
                    results.push(ToolResult {
                        id: call.id.clone(),
                        name: call.name.clone(),
                        content: format!(
                            "`{}` was not called: {why}. If the task is done, hand in the result with `submit`.",
                            call.name
                        ),
                        is_error: true,
                        media: vec![],
                    });
                    continue;
                }
                // The first rule that speaks of this tool: its role, its limit;
                // and those of the policy for this agent. Each asks its own
                // question, and the call goes out only when every one is
                // answered yes.
                let needs = crate::policy_scope::needs(self.file, Some(&agent.name), &full);
                let policy_asked: Option<String> = needs
                    .first()
                    .filter(|n| n.tag.is_empty() && n.people == 1 && !n.not_starter)
                    .map(|n| n.roles[0].clone());
                // `queued`: the call is handed to a run of its own, which
                // asks every question about it and makes it on a yes; the
                // agent is told so and goes on. A rule that says `never`
                // still refuses it here.
                if needs.iter().any(|n| n.queued)
                    || queued::rule_may_queue(self.file, &full, Some(&agent.name))
                {
                    let d = self.rule_decision(
                        a,
                        p,
                        &key,
                        &full,
                        &call.args,
                        Some(&agent.name),
                        t.line,
                    );
                    let level = d
                        .as_ref()
                        .and_then(|d| d["level"].as_str())
                        .and_then(crate::ast::Level::parse);
                    let by_rule = d.as_ref().is_some_and(|d| d["queued"] == true)
                        && matches!(level, Some(crate::ast::Level::Ask(_)));
                    if level != Some(crate::ast::Level::Never)
                        && (needs.iter().any(|n| n.queued) || by_rule)
                    {
                        let rule = d.filter(|_| matches!(level, Some(crate::ast::Level::Ask(_))));
                        match self.queue_call(
                            a,
                            p,
                            &key,
                            &full,
                            &call.args,
                            &needs,
                            rule.as_ref(),
                            policy_asked.as_deref(),
                            Some(&agent.name),
                            &t.name,
                        ) {
                            Ok(q) => {
                                results.push(ToolResult {
                                    id: call.id.clone(),
                                    name: call.name.clone(),
                                    content: queued::told(&call.name, &q),
                                    is_error: false,
                                    media: vec![],
                                });
                                continue;
                            }
                            Err(m) => return Err(Fault::Attempt(m, turns)),
                        }
                    }
                }
                // The calls of this turn, each with what the program gives it.
                let whole = |calls: &[crate::host::ToolCall]| -> Vec<crate::host::ToolCall> {
                    let own = |c: &crate::host::ToolCall| match fixed.get(&c.name) {
                        Some(own) => own_inputs(c, own),
                        None => c.clone(),
                    };
                    calls.iter().map(own).collect()
                };
                let mut skipped: Option<String> = None;
                let mut refused: Option<(String, String)> = None;
                for need in &needs {
                    // The person sees what they are saying yes to.
                    // And whether it is the very call they already allowed:
                    // a model that has lost its place asks again, and a
                    // second yes is a second write.
                    let note = if nth > 0 {
                        format!(
                            " (The same call has already been made {nth} time(s) in this task, and was answered. This would make it again.)"
                        )
                    } else {
                        String::new()
                    };
                    let mut context = json!({"task": t.name});
                    // What an agent wrote is shown whole to whoever approves it.
                    if let Some(src) = crate::made::shown(&full, &call.args) {
                        context["show"] = json!(src);
                    }
                    match self.need_yes(a, p, &key, &full, &call.args, &context, &note, need) {
                        Ok(None) => {}
                        // Nobody answered in time, and the policy lets the
                        // call go: the agent goes on without it.
                        Ok(Some(why)) => {
                            skipped = Some(why);
                            break;
                        }
                        // A no ends the attempt: the model is not left to
                        // argue with it, turn after turn.
                        Err(Held::Shut(m)) | Err(Held::Refused(m)) => {
                            return Err(Fault::Attempt(m, turns))
                        }
                        // Unless the policy says it hears it and goes on.
                        Err(Held::Told(m, words)) => {
                            refused = Some((m, words));
                            break;
                        }
                        Err(Held::Stop(Stop::Cancelled)) => return Err(Fault::Cancelled),
                        Err(Held::Stop(_)) => {
                            let mut allowed = vec![];
                            if need.refused.is_some() && !sieve.masker.active() {
                                let all = whole(&reply.calls);
                                allowed = self.ask_ahead(
                                    t,
                                    agent,
                                    a,
                                    p,
                                    &all,
                                    i,
                                    &asked,
                                    attempt,
                                    &task_tools,
                                );
                            }
                            if ahead.is_some() || allowed.is_empty() {
                                return Err(Fault::Waiting);
                            }
                            ahead = Some(allowed);
                            continue 'calls;
                        }
                    }
                }
                if let Some((why, words)) = refused {
                    results.push(self.no_is_told(a, p, call, &full, &key, &why, &words));
                    continue;
                }
                if let Some(why) = skipped {
                    self.emit_new(
                        a,
                        p,
                        "approval.skipped",
                        key_of(&[&key]),
                        json!({"tool": full, "args": call.args, "key": key, "why": why}),
                    );
                    results.push(ToolResult {
                        id: call.id.clone(),
                        name: call.name.clone(),
                        content: format!(
                            "`{}` was not called: nobody approved it in time ({why}). Go on without it; if the task is done, hand in the result with `submit`.",
                            call.name
                        ),
                        is_error: true,
                        media: vec![],
                    });
                    continue;
                }
                // The rules of the policy: the strictest of them and of the
                // lines above holds.
                let mut context = json!({"task": t.name});
                // What an agent wrote is shown whole to whoever approves it.
                if let Some(src) = crate::made::shown(&full, &call.args) {
                    context["show"] = json!(src);
                }
                match self.rule_check(
                    a,
                    p,
                    &key,
                    &full,
                    &call.args,
                    context,
                    policy_asked.as_deref(),
                    Some(&agent.name),
                    t.line,
                ) {
                    Ok(None) => {}
                    // Nobody answered in time, and the rule's arm lets the
                    // call go: the agent goes on without it.
                    Ok(Some(why)) => {
                        self.emit_new(
                            a,
                            p,
                            "approval.skipped",
                            key_of(&[&key]),
                            json!({"tool": full, "args": call.args, "key": key, "why": why}),
                        );
                        results.push(ToolResult {
                            id: call.id.clone(),
                            name: call.name.clone(),
                            content: format!(
                                "`{}` was not called: nobody approved it in time ({why}). Go on without it; if the task is done, hand in the result with `submit`.",
                                call.name
                            ),
                            is_error: true,
                            media: vec![],
                        });
                        continue;
                    }
                    Err(Held::Shut(m)) | Err(Held::Refused(m)) => {
                        return Err(Fault::Attempt(m, turns))
                    }
                    Err(Held::Told(why, words)) => {
                        results.push(self.no_is_told(a, p, call, &full, &key, &why, &words));
                        continue;
                    }
                    Err(Held::Stop(Stop::Cancelled)) => return Err(Fault::Cancelled),
                    Err(Held::Stop(_)) => {
                        let who = Some(agent.name.as_str());
                        let d = self.rule_decision(a, p, &key, &full, &call.args, who, t.line);
                        let heard = d.is_some_and(|d| d["refused"].is_object());
                        let mut allowed = vec![];
                        if heard && !sieve.masker.active() {
                            let all = whole(&reply.calls);
                            allowed = self.ask_ahead(
                                t,
                                agent,
                                a,
                                p,
                                &all,
                                i,
                                &asked,
                                attempt,
                                &task_tools,
                            );
                        }
                        if ahead.is_some() || allowed.is_empty() {
                            return Err(Fault::Waiting);
                        }
                        ahead = Some(allowed);
                        continue;
                    }
                }
                // Told to stop: no tool is called for a run that is ending.
                if self.halted().is_some() {
                    return Err(Fault::Cancelled);
                }
                if self.attempt_held(a, p, attempt) {
                    return Err(Fault::Waiting);
                }
                {
                    // Counting and recording are one gesture: two tasks side
                    // by side cannot both make the last call allowed.
                    let till = self.till.clone();
                    let _till = crate::orders::gesture(&till, &self.orders);
                    // Checked again under the lock, told the same way: a task
                    // beside this one may have made the last call meanwhile.
                    if let Some(why) = self.over_calls(&full, &key, &call.args).or_else(|| {
                        self.counted_over_run(&full, &key, &call.args, Some(&agent.name))
                    }) {
                        self.emit(
                            a,
                            p,
                            "gate.blocked",
                            attempt,
                            json!({"tool": full, "require": why, "args": call.args, "key": key}),
                        );
                        if !self.answered_here(a, &full) || limit_told {
                            return Err(Fault::Attempt(format!("`{full}` blocked: {why}"), turns));
                        }
                        limit_told = true;
                        results.push(ToolResult {
                            id: call.id.clone(),
                            name: call.name.clone(),
                            content: format!(
                                "`{}` was not called: {why}. If the task is done, hand in the result with `submit`.",
                                call.name
                            ),
                            is_error: true,
                            media: vec![],
                        });
                        continue;
                    }
                    // Claimed for this run as it goes: a run beside this one
                    // may have done it meanwhile.
                    if let Some((k, by, value)) = &once_key {
                        match self
                            .once_take(a, p, attempt, &call.name, &full, by, value, k, &call.args)
                        {
                            once::Ahead::Send { .. } => {}
                            once::Ahead::Done { told, answer, fit } => {
                                if fit {
                                    if !answered_by.contains(&call.name) {
                                        answered_by.push(call.name.clone());
                                    }
                                    last.insert(full.clone(), (again.clone(), answer.clone()));
                                    self.gathered(&full, answer);
                                }
                                results.push(ToolResult {
                                    id: call.id.clone(),
                                    name: call.name.clone(),
                                    content: format!("{told}\nIf the task is done, hand in the result with `submit`."),
                                    is_error: !fit,
                                    media: vec![],
                                });
                                continue;
                            }
                            once::Ahead::Refused(why) => {
                                self.emit(
                                    a,
                                    p,
                                    "tool.denied",
                                    attempt,
                                    json!({"tool": full, "once": true, "why": why}),
                                );
                                results.push(ToolResult {
                                    id: call.id.clone(),
                                    name: call.name.clone(),
                                    content: format!("{why}."),
                                    is_error: true,
                                    media: vec![],
                                });
                                certain = true;
                                continue;
                            }
                        }
                    }
                    let mut called = json!({"tool": full, "args": call.args, "key": key});
                    // What the program gave and the agent does not know of:
                    // what is told of the call later leaves it out too.
                    let own = given_by_program(self.file, &fixed, &full, &call.args);
                    if !own.is_empty() {
                        called["own"] = json!(own);
                    }
                    if self.scoped {
                        called["agent"] = json!(agent.name);
                    }
                    let on_record = self.journal.with(|j| {
                        let its = |e: &&Value| {
                            e["kind"] == "tool.called" && e["data"]["key"] == key.as_str()
                        };
                        j.at(a).any(|e| its(&e))
                    });
                    // Of a turn read back from the record, one that was made
                    // before the process ended is no other call.
                    if replayed.is_some() && on_record {
                        called["replayed"] = json!(true);
                    }
                    // Not twice for a call a test has take its time.
                    let there = format!("{a}#answer.{key}");
                    let told =
                        on_record && (self.journal.recorded(&there, "wait.started", 0)).is_some();
                    if !told {
                        self.emit(a, p, "tool.called", attempt, called);
                    }
                }
                let began = Instant::now();
                // Its answer is here already, if it went out with the others.
                let (mut early, mut early_ms) = (None, None);
                if let Some(ahead) = together.remove(&key) {
                    match ahead.got {
                        together::Got::Said(said) => early = Some(said),
                        together::Got::Ended => {}
                        together::Got::Waits => return Err(Fault::Waiting),
                        together::Got::Stopped => return Err(Fault::Cancelled),
                    }
                    early_ms = Some(ahead.ms);
                }
                let own = if early.is_some() {
                    early
                } else {
                    let args = sum_for(&full, &call.args, &t.out_name);
                    self.own_tool(
                        (a, p),
                        Some(&agent.name),
                        &full,
                        &args,
                        &inputs,
                        (&key, attempt, replayed.is_some()),
                    )
                };
                let answered = match (own, self.file.offered_workflow(&full)) {
                    // A task or a workflow the agent made: compiled, then
                    // played here.
                    (None, _) if crate::made::is(&full) => {
                        match self.made_tool(
                            &full,
                            &call.args,
                            t,
                            &task_tools,
                            (a, p, &agent.name),
                            &key,
                            (attempt, fell.get(&key).copied().unwrap_or(0)),
                        ) {
                            Ok(v) => Ok(v),
                            Err(Stop::Failed(m)) => Err(m),
                            Err(Stop::Waiting) => return Err(Fault::Waiting),
                            Err(Stop::Cancelled) => return Err(Fault::Cancelled),
                        }
                    }
                    (Some(own), _) => own,
                    // A workflow offered as a tool is played here, not sent.
                    (None, Some(wf)) => {
                        match self.workflow_tool(
                            wf,
                            &full,
                            &call.args,
                            (a, p, &t.name, &agent.name),
                            &key,
                            (attempt, fell.get(&key).copied().unwrap_or(0)),
                        ) {
                            Ok(v) => Ok(v),
                            Err(Stop::Failed(m)) => Err(m),
                            Err(Stop::Waiting) => return Err(Fault::Waiting),
                            Err(Stop::Cancelled) => return Err(Fault::Cancelled),
                        }
                    }
                    (None, None) => {
                        // In a test, `tool look takes 5s returns ...`.
                        if self.no_sleep {
                            let ms = self.host.tool_takes(&full, &call.args);
                            let at = format!("{a}#answer.{key}");
                            let out = self.on_its_way(Some(&agent.name), &full, &call.args, &key);
                            let there = self.answer_after(&at, p, ms, None, out);
                            if let Err(Fault::Kinded(f, _)) = &there {
                                self.host.tool_was_late(&full, &call.args);
                                self.service_answered(a, &full, &key, Some(&f.reason));
                            }
                            there?;
                        }
                        self.tool_from(a, Some(&agent.name), &full, &call.args, &key)
                    }
                };
                // Of a workflow that failed, once more: a call past those on
                // record begins it afresh.
                if answered.is_err()
                    && (crate::made::is(&full) || self.file.offered_workflow(&full).is_some())
                {
                    let so_far = fell.entry(key.clone()).or_insert(0);
                    *so_far = self.fallen(a, &key).len().min(*so_far + 1);
                }
                // What the tool's own declaration says of its failures:
                // `fails 409 as ok` makes what the service said the answer.
                let rules: Vec<failure::FailRule> = self
                    .file
                    .contract(&full)
                    .map(|c| c.fails.clone())
                    .unwrap_or_default();
                let answered = match answered {
                    Err(m) if !full.starts_with("leash.") => {
                        match failure::taken_as_done(&m, &rules) {
                            Some(v) => Ok(v),
                            None => Err(m),
                        }
                    }
                    other => other,
                };
                let raw_err: Option<String> = answered.as_ref().err().cloned();
                // What it answered as a file: shown to the model with its
                // answer, where the model can be shown files.
                let handed_files: Vec<String> = match &answered {
                    Ok(v) => crate::seen::paths_in(v),
                    Err(_) => vec![],
                };
                // An answer that is not what the contract says is not shown
                // to the agent: it is the one thing here nobody wrote down.
                let output = self.file.contract(&full).and_then(|c| c.output.as_ref());
                // Why it did not fit quotes the answer: that goes on record for
                // the people who follow the run, not back to the agent.
                let mut unfit = None;
                let mut answered_unfit = false;
                let mut left = false;
                let (content, is_error) = match (answered, output) {
                    (Ok(v), Some(ty)) => match self.answer_as(&full, &v, ty) {
                        Ok(v) => (expr::text(&v), false),
                        Err(why) => {
                            unfit = Some(why);
                            answered_unfit = true;
                            (
                                format!(
                                    "`{}` answered something that is not {}, as its contract says. The answer is not shown.",
                                    call.name,
                                    expr::a_type(ty)
                                ),
                                true,
                            )
                        }
                    },
                    (Ok(v), None) => (expr::text(&v), false),
                    // What a failing tool says is the server's text too: for a
                    // tool held to an answer, it goes on record and not to
                    // the agent.
                    // The engine's own tools speak the engine's words: what
                    // they say went wrong is what the agent needs to hear.
                    (Err(m), Some(_)) if full.starts_with("leash.") => (
                        match m.ends_with(MEND) {
                            true => format!("`{}` could not do that: {m}", call.name),
                            false => format!("`{}` could not do that: {m}. Change the call; the same one would fail the same way.", call.name),
                        },
                        true,
                    ),
                    // A workflow of the program failed: why is the
                    // program's own words, and the agent may read them; but
                    // not those of a service it asked.
                    (Err(m), Some(_)) if self.file.offered_workflow(&full).is_some() => {
                        let said = match self.not_of_the_program(a, &key, &m) {
                            Some(whose) => {
                                unfit = Some(m);
                                format!("`{}` failed: {whose}. What was said is not shown; it is on record for the people who follow the run.", call.name)
                            }
                            None => format!("`{}` failed: {m}", call.name),
                        };
                        (said, true)
                    }
                    // Left behind when the step was stopped: nothing failed.
                    (Err(m), _) if m.contains(crate::quiet::LOST) => {
                        left = true;
                        (format!("`{}` was stopped before it answered.", call.name), true)
                    }
                    // It never left: what was wrong with what the agent gave
                    // is the engine's to say.
                    (Err(m), Some(_))
                        if failure::code_given(&m) == Some(failure::NOT_SENT) =>
                    {
                        let own = full.rsplit('.').next().unwrap_or("");
                        let why = m.strip_prefix(&format!("`{own}`: ")).unwrap_or(&m);
                        (format!("`{}` was not sent: {why}", call.name), true)
                    }
                    (Err(m), Some(_)) => {
                        let status = failure::status_of(&m).filter(|_| m.starts_with("HTTP "));
                        let status = status.map(|s| format!(" (HTTP {s})")).unwrap_or_default();
                        unfit = Some(m);
                        (
                            format!(
                                "`{}` failed{status}. What it said is not shown; it is on record for the people who follow the run.",
                                call.name
                            ),
                            true,
                        )
                    }
                    // An MCP server that did not take the call: what came with
                    // the status is no answer of the tool. Its own "it could
                    // not be done" (`isError`) is one, and is read as such.
                    (Err(m), None) if self.over_http(&full) && m.starts_with("HTTP ") => {
                        let status = failure::status_of(&m);
                        let status = status.map(|s| format!(" (HTTP {s})")).unwrap_or_default();
                        unfit = Some(m);
                        (
                            format!(
                                "`{}` failed{status}. What was said is not shown; it is on record for the people who follow the run.",
                                call.name
                            ),
                            true,
                        )
                    }
                    (Err(m), None) => (m, true),
                };
                // A call the agent was told had failed may have done its
                // work, whether the tool said so or its answer did not fit:
                // asked again, it is the same call, with the same key.
                // The engine's own tools fail the same way every time.
                if is_error && full.starts_with("leash.") {
                    certain = true;
                    calc_now |= full == "leash.calc";
                }
                // One the service refused did nothing.
                let refused = raw_err.as_deref().is_some_and(crate::failure::refused);
                let in_doubt = is_error
                    && !refused
                    && t.requires.contains(&call.name)
                    && self.file.is_once(&full);
                if !is_error {
                    self.gathered(&full, content.clone());
                    if !answered_by.contains(&call.name) {
                        answered_by.push(call.name.clone());
                    }
                    *asked.entry(same.clone()).or_insert(0) += 1;
                    last.insert(full.clone(), (same, content.clone()));
                } else if answered_unfit {
                    unfit_calls.insert(same, content.clone());
                }
                let ms = early_ms.unwrap_or_else(|| began.elapsed().as_millis() as i64);
                self.charge(0, ms);
                let failure: Option<Failure> = raw_err
                    .as_ref()
                    .filter(|_| !full.starts_with("leash."))
                    .and_then(|m| match full.starts_with("workflow.") {
                        false => Some(Failure::of_tool(&full, m, &rules)),
                        // It failed of a service it asked: that is what the
                        // sections of the one who called it are for. Of an
                        // answer of its own, the agent is told.
                        true => FailKind::parse(self.kind_of_failure(m))
                            .filter(|k| k.of_a_service())
                            .map(|kind| Failure::of_workflow(&full, kind, m)),
                    });
                let tool_files = if is_error || handed_files.is_empty() {
                    crate::seen::Shown::default()
                } else {
                    match self.show_files(agent, a, &handed_files, true) {
                        Ok(s) => s,
                        Err(e) => crate::seen::Shown {
                            unshown: vec![e],
                            ..Default::default()
                        },
                    }
                };
                let mut returned = match &unfit {
                    Some(why) => {
                        json!({"tool": full, "ok": false, "result": expr::short(&Value::from(content.clone()), 400), "contract": why, "ms": ms,
                            "doubt": in_doubt})
                    }
                    // What a tool that does its thing once answered is
                    // kept whole: no later attempt can ask it again.
                    None if !is_error && self.file.is_once(&full) => {
                        let kept: String = content.chars().take(20_000).collect();
                        json!({"tool": full, "ok": true, "result": expr::short(&Value::from(content.clone()), 400), "answer": kept, "ms": ms})
                    }
                    None if in_doubt => {
                        json!({"tool": full, "ok": false, "result": expr::short(&Value::from(content.clone()), 400), "ms": ms, "doubt": true})
                    }
                    None if !is_error => {
                        json!({"tool": full, "ok": true, "result": expr::short(&Value::from(content.clone()), 400), "ms": ms,
                            "whole": whole_answer(&Value::from(content.clone()))})
                    }
                    None => {
                        json!({"tool": full, "ok": false, "result": expr::short(&Value::from(content.clone()), 400), "ms": ms})
                    }
                };
                if !tool_files.files.is_empty() {
                    returned["files"] = json!(tool_files.files);
                }
                if left {
                    returned["stopped"] = json!(true);
                }
                if let Some(f) = &failure {
                    returned["kind"] = f.kind.name().into();
                    if let Some(st) = f.status {
                        returned["status"] = st.into();
                    }
                }
                on_the_network(&mut returned, &full);
                // Kept for every run after this one: done, with its answer,
                // or failed (and so sent again, under its key, when asked).
                if let Some((_, by, value)) = &once_key {
                    let said = if !is_error || answered_unfit {
                        self.once_settle(&full, value, Ok((&content, !answered_unfit)))
                    } else {
                        self.once_settle(&full, value, Err(raw_err.as_deref().unwrap_or(&content)))
                    };
                    returned["once"] = json!({"input": by, "value": value, "version": said});
                }
                self.emit(a, p, "tool.returned", attempt, returned);
                if let Some(mut f) = failure {
                    // Not connected: not asked again for a while.
                    if f.kind == FailKind::Unavailable && !full.starts_with("workflow.") {
                        self.tool_gone(a, p, &full, &f);
                    }
                    // A kind the policy has a section for ends the attempt:
                    // the section says what is done. Without one the agent
                    // is told what failed, and goes on, as it always did.
                    if self.sectioned(&f, turns)? {
                        // What a tool held to an answer says is not shown to
                        // the agent (the next attempt is told every refusal):
                        // it is on record under `tool.returned`.
                        f.reason = if output.is_some() {
                            format!(
                                "`{}` failed ({}{})",
                                call.name,
                                f.kind.name(),
                                f.status.map(|s| format!(", HTTP {s}")).unwrap_or_default()
                            )
                        } else {
                            format!("`{}` failed: {}", call.name, f.reason)
                        };
                        if f.kind == FailKind::Validation && !full.starts_with("workflow.") {
                            if let Some(c) = self.file.contract(&full) {
                                f.reason.push_str(&format!(
                                    ". The call must fit what the tool takes: {}",
                                    expr::described(c).replace('\n', " ")
                                ));
                            }
                        }
                        return Err(Fault::Kinded(f, turns));
                    }
                }
                // A required tool that does its thing once, and may have done
                // it: the attempt ends here. Another call in it, with other
                // arguments, could do the work a second time; the next attempt
                // asks this very call again, under its key, before any agent.
                if in_doubt {
                    return Err(Fault::Attempt(
                        format!(
                            "`{}` was sent and its answer cannot be passed on: it is asked again as it was before anything else",
                            call.name
                        ),
                        turns,
                    ));
                }
                // `answer: [calc]`: an answer that, handed in, would pass
                // every check of the task is handed in. Asked quietly: an
                // answer that would not is only an answer, as before.
                // Not before the tools the task requires have answered: a
                // taken answer is a hand-in, and waits for them like one.
                let taken = self.passed_on(
                    (a, p, attempt),
                    t,
                    call,
                    &full,
                    (content, is_error),
                    tool_files,
                    &answered_by,
                    &mut sieve,
                    &mut submitted,
                );
                results.push(taken);
            }
            if ahead.is_some() {
                return Err(Fault::Waiting);
            }
            // Said while it was writing its result: read before the result is
            // taken. Played again, the journal says whether it was so.
            if submitted.is_some() && self.picking.kept.is_none() && turn + 1 < max_turns {
                let after = format!("{turn_key}:{}", turn + 1);
                let (stood_back, went_on) = self.journal.with(|j| {
                    let next = |kind: &str| {
                        j.at(a)
                            .find(|e| e["kind"] == kind && e["data"]["key"] == after.as_str())
                            .cloned()
                    };
                    let told = next("task.told");
                    (
                        told.is_some_and(|e| e["data"]["handed"] == true),
                        next("agent.turn").is_some(),
                    )
                });
                if stood_back
                    || !went_on && self.hear((a, p, attempt), (turn + 1, &after), (true, &stands))
                {
                    for (id, name) in handed_in {
                        results.push(ToolResult {
                            id,
                            name,
                            content: "Not taken yet: read first what was said to you while you were writing it, then hand in the result again.".into(),
                            is_error: false,
                            media: vec![],
                        });
                    }
                    if !results.is_empty() {
                        messages.push(Msg::ToolResults(results));
                    }
                    continue;
                }
            }
            // Handed over, unless its result came with it.
            if let (None, Some(over)) = (&submitted, over) {
                let said = self.tale(&own, &messages, &results, &sieve);
                if let Some(d) = desk.as_mut() {
                    d.said = said;
                }
                return Err(Fault::Handed(over, turns));
            }
            if let (true, Some(_)) = (speaks, &submitted) {
                let said = self.tale(&own, &messages, &results, &sieve);
                if let Some(d) = desk.as_mut() {
                    d.said = said;
                }
            }
            if let Some(handed) = submitted {
                // Refused by an attempt before this one, which goes on from
                // there (`retry 2 in place`): it reads why, and mends it.
                let turn_at = format!("{turn_key}:{turn}");
                if let Some(why) = self.journal.with(|j| j.refused_at(a, &turn_at)) {
                    let mut said = refused_said(&t.out_name, &why);
                    if in_words {
                        said = in_its_words(&said);
                    }
                    if as_text || handed_in.is_empty() {
                        messages.push(Msg::User(said));
                    } else {
                        for (id, name) in handed_in {
                            results.push(ToolResult {
                                id,
                                name,
                                content: said.clone(),
                                is_error: true,
                                media: vec![],
                            });
                        }
                        messages.push(Msg::ToolResults(results));
                    }
                    (formal, words_asked) = (false, false);
                    max_turns = turn + 1 + its_turns;
                    continue;
                }
                // Where it could go on from, if this one is refused too. Not
                // where its words are not kept, nor one candidate of several,
                // nor a model that answers once whatever it is asked.
                let goes_on = !agent.unrecorded && self.picking.cand == 0 && its_turns > 1;
                let of_output = |m: &str| Failure {
                    goes_on: goes_on.then(|| Box::new(GoesOn::Refused(turn_at.clone()))),
                    ..Failure::of_output(m)
                };
                // A record sent as text (its JSON, or the parts of a tool
                // call) is that record, when it is one of the type. And of
                // one that is not, what is said is what is wrong with it, not
                // that a field with a default was left out.
                let handed = match expr::read_as(&handed, &t.out_type, self.file) {
                    Some(read) => read,
                    None => expr::whole(handed, &t.out_type, self.file),
                };
                if let Some(was) = sent_as.filter(|was| was.is_string() || !handed_in.is_empty()) {
                    if was != handed {
                        let whole = expr::whole(was.clone(), &t.out_type, self.file) == handed;
                        let by = match whole {
                            true => "the engine: read as its type says",
                            false => "the engine: a record sent as text",
                        };
                        self.emit(
                            a,
                            p,
                            "output.fixed",
                            attempt,
                            json!({"from": was, "to": handed, "by": by}),
                        );
                    }
                }
                let output = self.fixed(t, handed.clone(), a, p, attempt);
                // A field left out or a wrong shape says nothing of the work:
                // it is asked to be put right here, once an attempt, before
                // it costs one.
                if !formal
                    && self.picking.kept.is_none()
                    && !handed_in.is_empty()
                    && turn + 1 < max_turns
                {
                    if let Some(why) = self.misshapen(t, &output) {
                        formal = true;
                        self.emit(
                            a,
                            p,
                            "output.rejected",
                            attempt,
                            json!({"reason": why, "again": true}),
                        );
                        let said = self.form_said(t, a, &why, &handed);
                        for (id, name) in handed_in {
                            results.push(ToolResult {
                                id,
                                name,
                                content: said.clone(),
                                is_error: true,
                                media: vec![],
                            });
                        }
                        messages.push(Msg::ToolResults(results));
                        continue;
                    }
                }
                return match self.validate(t, Some(agent), &output, a, p, attempt) {
                    Ok(()) => {
                        let unmet = self.unmet(t, Some(agent), &output);
                        if let Some(k) = self.picking.kept.take() {
                            // The better of the two: what it falls short of,
                            // then by how much. (A model asked to shorten
                            // sometimes hands in a longer text.)
                            let off = |u: &[Unmet]| (u.len(), u.iter().map(|x| x.by).sum::<i64>());
                            if off(&k.unmet) < off(&unmet) {
                                return Ok((k.output, turns));
                            }
                        } else if unmet.iter().any(|u| !u.slight)
                            && (as_text || !handed_in.is_empty())
                            && turn + 1 < max_turns
                        {
                            self.emit(
                                a,
                                p,
                                "should.asked",
                                attempt,
                                json!({"unmet": unmet.iter().map(|u| json!({"should": u.src, "why": u.why})).collect::<Vec<_>>()}),
                            );
                            let mut said = again_said(&t.out_name, &unmet);
                            if in_words {
                                said = in_its_words(&said);
                            }
                            for (id, name) in handed_in {
                                results.push(ToolResult {
                                    id,
                                    name,
                                    content: said.clone(),
                                    is_error: false,
                                    media: vec![],
                                });
                            }
                            self.picking.kept = Some(Kept {
                                output,
                                turns,
                                unmet,
                            });
                            // Written out, it has no call to answer.
                            messages.push(if as_text {
                                Msg::User(said)
                            } else {
                                Msg::ToolResults(results)
                            });
                            continue;
                        }
                        // Words said on the way are held to nothing.
                        if !speaks {
                            self.find_holes(t, Some(agent), &output, &inputs, p);
                        }
                        Ok((output, turns))
                    }
                    // Refused for what it became, not for what was written:
                    // the agent is told which.
                    Err(m) if output != handed => Err(Fault::Kinded(
                        of_output(&format!(
                            "{m} (the task's `fix` had made `{}` into {})",
                            t.out_name,
                            expr::short(&output, 200)
                        )),
                        turns,
                    )),
                    Err(m) => Err(Fault::Kinded(of_output(&m), turns)),
                };
            }
            // The very calls that had just failed, made again as they were:
            // the model is going round. It is asked with more variety, and
            // after a few rounds the attempt ends there, with its turns left
            // for the next one, which is told what went wrong.
            // Only refusals of the engine's own count: a call that does not
            // fit a contract, a tool that does not exist, a sum that cannot
            // be worked out. These fail the same way every time. A tool
            // server that says "not ready yet" may be asked again.
            let now = certain.then(|| {
                reply
                    .calls
                    .iter()
                    .map(|c| format!("{} {}", c.name, canonical(&c.args)))
                    .collect::<Vec<_>>()
                    .join(" ")
            });
            stuck = match (&now, &failed_last) {
                (Some(a), Some(b)) if a == b => stuck + 1,
                _ => 0,
            };
            failed_last = now;
            calc_refused = calc_now;
            if stuck >= 3 {
                let said = results
                    .iter()
                    .find(|r| r.is_error)
                    .map(|r| expr::short(&Value::from(r.content.clone()), 200))
                    .unwrap_or_default();
                return Err(Fault::Kinded(
                    Failure::of_call(format!(
                        "made the same call {} times running although it had failed each time: {said}",
                        stuck + 1
                    )),
                    turns,
                ));
            }
            // Each answer under the name its call was made by.
            for r in &mut results {
                if in_words {
                    r.content = in_its_words(&r.content);
                }
                let shown = crate::offered::to_model(self.file, &r.name, t.exact);
                if shown != r.name {
                    r.content = r
                        .content
                        .replace(&format!("`{}`", r.name), &format!("`{shown}`"));
                    r.name = shown;
                }
            }
            // What is long is summed up before the agent reads it.
            self.answers_summed(
                &who,
                &mut results,
                &mut sieve,
                &format!("{turn_key}:{turn}"),
            )?;
            messages.push(Msg::ToolResults(results));
        }
        let never: Vec<String> = t
            .requires
            .iter()
            .filter(|r| !answered_by.contains(r))
            .map(|r| format!("`{r}`"))
            .collect();
        Err(Fault::Kinded(
            Failure::of_output(&if never.is_empty() {
                failure::coded(
                    failure::NO_RESULT,
                    format!("no result after {its_turns} turns"),
                )
            } else {
                format!(
                    "no result after {its_turns} turns: {} never answered, and the task requires it",
                    never.join(" and ")
                )
            }),
            turns,
        ))
    }

    /// A workflow offered as a tool, started by an agent's call (SPEC §4, *A
    /// workflow offered as a tool*). It is played inside this run, as `run`
    /// plays one, as the run's role, under a place of its own below the task
    /// (`workflow.called` says which). What it hands back is the answer;
    /// its failure is the tool's. A call that ended, with these arguments,
    /// in this attempt or an earlier one of the task, is read back from the
    /// journal and not begun again: a crash after the workflow finished
    /// does not start it twice. One that had begun and not ended (a person
    /// is asked, or the process died) goes on where it stands. One that
    /// failed is read back too, in an attempt played again: `fell` is how
    /// many of its failures this playing has been handed already.
    #[allow(clippy::too_many_arguments)]
    fn workflow_tool(
        &mut self,
        wf: &'a Workflow,
        full: &str,
        args: &Value,
        (a, p, task, agent): (&str, &str, &str, &str),
        key: &str,
        told: (u32, usize),
    ) -> R<Value> {
        // Its steps have their own times: the limit of the attempt that calls
        // it is looked at when it is back.
        let _own = crate::quiet::Due::of(Default::default());
        self.workflow_at(wf, full, args, (a, p, task, agent), key, told, None)
    }

    /// Why each playing of the workflow this call names failed, in the
    /// attempt under way: since the last one that was refused, whether or not
    /// it waited on a person or its process died in between.
    fn fallen(&self, a: &str, key: &str) -> Vec<String> {
        self.journal.with(|j| {
            let mut whys = vec![];
            for e in j.at(a) {
                let d = &e["data"];
                match e["kind"].as_str() {
                    _ if crate::journal::fell(e) => whys.clear(),
                    Some("workflow.returned") if d["key"] == key && d["ok"] == false => {
                        whys.push(d["reason"].as_str().unwrap_or("").to_string())
                    }
                    _ => {}
                }
            }
            whys
        })
    }

    /// Whether a tool is asked at an address.
    fn over_http(&self, full: &str) -> bool {
        let set = full.split('.').next().unwrap_or(full);
        let mut sets = self.file.tools.iter();
        sets.any(|e| e.name == set && (e.url.is_some() || e.url_var.is_some()))
    }

    /// Which tool failed, where the reason a workflow failed for, called with
    /// this key at `a`, holds what that tool said: words from outside.
    fn not_of_the_program(&self, a: &str, key: &str, why: &str) -> Option<String> {
        self.journal.with(|j| {
            let child = j
                .at(a)
                .rfind(|e| e["kind"] == "workflow.returned" && e["data"]["key"] == key)
                .and_then(|e| e["data"]["child"].as_str().map(|c| format!("{c}.")))?;
            j.of_kind("tool.returned")
                .rev()
                .filter(|e| e["data"]["ok"] == false)
                .filter(|e| e["addr"].as_str().is_some_and(|at| at.starts_with(&child)))
                .find(|e| {
                    // Kept short on the record (`short`).
                    let said = e["data"]["result"].as_str().unwrap_or("");
                    let said = said.trim_end_matches('…');
                    !said.trim().is_empty() && why.contains(said)
                })
                .map(|e| {
                    let d = &e["data"];
                    let status = d["status"].as_u64();
                    let status = status.map(|s| format!(" (HTTP {s})")).unwrap_or_default();
                    format!(
                        "`{}` failed{status}",
                        d["tool"].as_str().unwrap_or("a tool")
                    )
                })
        })
    }

    /// How the call of this key to a workflow stands: what it gave, or the
    /// place of the one begun and not ended; and how many were begun here.
    fn stands_at(&self, a: &str, key: &str, made: bool) -> (Option<Value>, Option<String>, usize) {
        self.journal.with(|j| {
            let mine = || j.at(a);
            let done = mine()
                .filter(|e| {
                    e["kind"] == "workflow.returned"
                        && e["data"]["key"] == key
                        && e["data"]["ok"] == true
                })
                .map(|e| as_it_was(e)["data"]["output"].clone())
                .next_back();
            let ended: Vec<&Value> = mine()
                .filter(|e| e["kind"] == "workflow.returned")
                .map(|e| &e["data"]["child"])
                .collect();
            let open = mine()
                .filter(|e| e["kind"] == "workflow.called" && e["data"]["key"] == key)
                .map(|e| &e["data"]["child"])
                .find(|c| !ended.contains(c))
                .and_then(|c| c.as_str().map(String::from));
            let slot = if made { "made" } else { "tool" };
            let count = mine()
                .filter(|e| e["kind"] == "workflow.called")
                .filter(|e| {
                    e["data"]["child"]
                        .as_str()
                        .and_then(|c| c.rsplit('.').next())
                        .is_some_and(|last| last.starts_with(slot))
                })
                .count();
            (done, open, count)
        })
    }

    /// Whether a workflow may be started as a tool from the task at `a`, or
    /// why not.
    fn may_begin(&self, wf: &Workflow, full: &str, a: &str, p: &str) -> Result<(), String> {
        // How deep workflows started as tools stand inside one another.
        let depth = a.matches(".tool").count();
        crate::deep::may(wf, p, &self.line())?;
        if depth >= crate::offered::DEPTH && wf.body.depth.is_none() {
            return Err(format!(
                "`{full}` is not started: {depth} workflows started as tools are open inside one another already, and {} is the most",
                crate::offered::DEPTH
            ));
        }
        // It runs as whoever started this run: its own `access` holds.
        if let Some(acc) = wf.body.access.as_ref().filter(|x| !x.run.is_empty()) {
            if !self.role.is_empty() && !acc.run.contains(&self.role) {
                return Err(format!(
                    "`{full}` is not started: this run is `{}`'s, and only {} may run `{}`",
                    self.role,
                    acc.run.join(", "),
                    wf.name
                ));
            }
        }
        Ok(())
    }

    /// The same, for a workflow offered as a tool (`made` is None) or one an
    /// agent made (`made` says what it made: its place is `made1`, not
    /// `tool1`, and `workflow.called` carries what is said there).
    #[allow(clippy::too_many_arguments)]
    fn workflow_at(
        &mut self,
        wf: &'a Workflow,
        full: &str,
        args: &Value,
        (a, p, task, agent): (&str, &str, &str, &str),
        key: &str,
        (attempt, fell): (u32, usize),
        made: Option<&Value>,
    ) -> R<Value> {
        let (done, open, count) = self.stands_at(a, key, made.is_some());
        if let Some(output) = done {
            return Ok(output);
        }
        // What it did before it failed is done: not once more because the
        // run was played again.
        if let Some(why) = self.fallen(a, key).into_iter().nth(fell) {
            return Err(Stop::Failed(why));
        }
        self.may_begin(wf, full, a, p).map_err(Stop::Failed)?;
        let slot = if made.is_some() { "made" } else { "tool" };
        let child = open.unwrap_or_else(|| format!("{a}.{slot}{}", count + 1));
        let cp = format!("{p}/{}", crate::offered::short(&wf.name));
        let mut said = json!({"workflow": wf.name, "tool": full, "key": key, "child": child, "args": args,
                   "task": task, "agent": agent});
        if let Some(Value::Object(m)) = made {
            for (k, v) in m {
                said[k] = v.clone();
            }
        }
        if !self.begun_ahead.iter().any(|k| k == key) {
            self.emit(a, p, "workflow.called", attempt, said);
        }
        // What it is given: the call's arguments, held to its inputs, and
        // the defaults of those the call leaves out, worked out in turn.
        let mut own = HashMap::new();
        if crate::attributes::hands_on(self.file) {
            own.insert(crate::attributes::AROUND.into(), self.trail_here());
        }
        self.goes_in(own);
        let around = self.item_at;
        self.item_at = around.map(|_| 0);
        let mut given: R<()> = Ok(());
        for param in &wf.params {
            let agent = crate::expr::holds_agent(&param.ty, self.file);
            let v = match (args.get(&param.name), &param.default) {
                (Some(v), _) if !agent => Ok(v.clone()),
                (_, Some(e)) if agent => self.agent_value(e, None).map_err(Stop::Failed),
                (_, Some(e)) => self.ev(e),
                _ => Ok(Value::Null),
            };
            let v = v.and_then(|mut v| {
                expr::fit(&mut v, &param.ty, self.file)
                    .map(|_| v)
                    .map_err(|m| Stop::Failed(format!("`{}`: {m}", param.name)))
            });
            match v {
                Ok(v) => {
                    self.scopes[0].insert(param.name.clone(), v);
                }
                Err(e) => {
                    given = Err(e);
                    break;
                }
            }
        }
        let scope = self.scopes[0].iter().map(|(k, v)| (k.clone(), v.clone()));
        let full = scope.collect();
        let given = given.and_then(|_| match self.not_met(wf, full)? {
            Some(m) => Err(Stop::Failed(m)),
            None => Ok(()),
        });
        // What the task being played gathered is its own: the workflow's
        // tasks gather theirs, and the task takes up where it was.
        let worked = std::mem::take(&mut self.worked);
        let worked_at = std::mem::take(&mut self.worked_at);
        let tool_files = std::mem::take(&mut self.tool_files);
        let early = std::mem::take(&mut self.early);
        let checks = std::mem::take(&mut self.checks);
        let levels = std::mem::take(&mut self.levels);
        let know = std::mem::take(&mut self.know);
        let rounds = std::mem::take(&mut self.rounds);
        let round_reads = std::mem::take(&mut self.round_reads);
        let round_measures = std::mem::take(&mut self.round_measures);
        let yields = std::mem::take(&mut self.yields);
        let judge_at = std::mem::take(&mut self.judge_at);
        let last_vote = self.last_vote.take();
        let picking = std::mem::take(&mut self.picking);
        let res = given.and_then(|_| self.workflow(wf, &child, &cp));
        self.worked = worked;
        self.worked_at = worked_at;
        self.tool_files = tool_files;
        self.early = early;
        self.checks = checks;
        self.levels = levels;
        self.know = know;
        self.rounds = rounds;
        self.round_reads = round_reads;
        self.round_measures = round_measures;
        self.yields = yields;
        self.judge_at = judge_at;
        self.last_vote = last_vote;
        self.picking = picking;
        self.comes_out();
        self.item_at = around;
        match &res {
            Ok(v) => {
                self.emit(
                    a,
                    p,
                    "workflow.returned",
                    attempt,
                    json!({"workflow": wf.name, "key": key, "child": child, "ok": true, "output": v}),
                );
            }
            Err(Stop::Failed(m)) => {
                // The agent hears of it, and goes on.
                if !self.spent_out() {
                    let its = crate::race::Places::at(&child);
                    self.out_of_hand(&its, (&child, &cp, 0), hands::Given::Failed(m))?;
                }
                self.emit(
                    a,
                    p,
                    "workflow.returned",
                    attempt,
                    json!({"workflow": wf.name, "key": key, "child": child, "ok": false, "reason": m}),
                );
            }
            // A person is asked inside it: the task waits with it, and
            // goes on as the same attempt once the answer is in.
            Err(Stop::Waiting) => {
                self.emit(
                    a,
                    p,
                    "workflow.waiting",
                    attempt,
                    json!({"workflow": wf.name, "key": key, "child": child}),
                );
            }
            Err(Stop::Cancelled) => {}
        }
        res
    }

    /// A call to `new_task` or `new_workflow` (SPEC §4, *Tasks and
    /// workflows an agent makes*): what the agent described or wrote is
    /// compiled as the program is, held to what the calling task may do,
    /// and played inside the run as a workflow offered as a tool is, under
    /// a place of its own below the task (`made1`). What the compiler
    /// refuses, and a limit reached, are the tool's error: the agent reads
    /// them and may call again.
    #[allow(clippy::too_many_arguments)]
    fn made_tool(
        &mut self,
        full: &str,
        args: &Value,
        t: &'a Task,
        task_tools: &[String],
        (a, p, agent): (&str, &str, &str),
        key: &str,
        (attempt, fell): (u32, usize),
    ) -> R<Value> {
        use crate::made;
        let task = full.strip_prefix("leash.").unwrap_or(full) == made::NEW_TASK;
        // Done before, with this very call: its answer is on record.
        let (done, made_before) = self.journal.with(|j| {
            let mine = || j.at(a);
            let done = mine()
                .filter(|e| {
                    e["kind"] == "workflow.returned"
                        && e["data"]["key"] == key
                        && e["data"]["ok"] == true
                })
                .map(|e| as_it_was(e)["data"]["output"].clone())
                .next_back();
            let mut keys: Vec<&Value> = mine()
                .filter(|e| matches!(e["kind"].as_str(), Some("task.made" | "workflow.made")))
                .map(|e| &e["data"]["key"])
                .filter(|k| *k != key)
                .collect();
            keys.dedup();
            (done, keys.len())
        });
        if let Some(output) = done {
            return Ok(output);
        }
        let what = if task { "task" } else { "workflow" };
        let depth = made::depth(a);
        if depth >= made::DEPTH {
            return Err(Stop::Failed(format!(
                "no {what} is made: this task was itself made by an agent, {depth} deep, and {} is the deepest what agents make may go. Do the work yourself",
                made::DEPTH
            )));
        }
        let most = t.makes.unwrap_or(made::MAKES);
        if made_before >= most {
            return Err(Stop::Failed(format!(
                "no {what} is made: this task's agent has made {made_before} already, and may make {most}. Do the rest yourself"
            )));
        }
        // What it may hand on: its own tools, the workflows it was offered,
        // its own agent and those it may delegate to. Making more only
        // while the depth allows.
        let deeper = depth + 1 < made::DEPTH;
        let tools: Vec<String> = task_tools
            .iter()
            .filter(|n| n.as_str() != "submit")
            // A tool the program gives inputs itself stays with the task it
            // gave them in: handed on, they would be the agent's to write.
            .filter(|n| t.fixed.iter().all(|x| x.tool != **n))
            .filter(|n| deeper || !made::NAMES.contains(&n.as_str()))
            .cloned()
            .collect();
        let workflows: Vec<String> = task_tools
            .iter()
            .filter(|n| t.fixed.iter().all(|x| x.tool != **n))
            .filter_map(|n| self.file.offered_workflow(n).map(|w| w.name.clone()))
            .collect();
        let mut agents = vec![agent.to_string()];
        agents.extend(t.delegates.iter().filter(|d| d.as_str() != agent).cloned());
        let untrusted = self
            .file
            .worked
            .spots
            .get_or_init(|| crate::taint::sources(self.file))
            .get(&t.line)
            .is_some_and(|s| !s.is_empty());
        let approved =
            !crate::policy_scope::needs(self.file, Some(agent), "leash.new_workflow").is_empty();
        let allowed = made::Allowed {
            tools,
            workflows,
            agents,
            agent: agent.to_string(),
            untrusted,
            approved,
            replayed: false,
        };
        // The source: written by the agent, or the task it described
        // written out as a person would.
        let mut said = json!({"made": what, "depth": depth + 1});
        let (source, described, inputs) = if task {
            let d = made::Described::of(args, agent).map_err(Stop::Failed)?;
            if let Some(x) = d
                .tools
                .iter()
                .find(|x| !allowed.tools.iter().any(|y| y == *x))
            {
                return Err(Stop::Failed(format!(
                    "`{x}` is not a tool you may hand on: a task you make uses tools among your own{}",
                    if allowed.tools.is_empty() {
                        String::new()
                    } else {
                        format!(" ({})", allowed.tools.join(", "))
                    }
                )));
            }
            if !allowed.agents.contains(&d.agent) {
                return Err(Stop::Failed(format!(
                    "agent `{}` is not one you may hand work to: you may name {}",
                    d.agent,
                    allowed.agents.join(", ")
                )));
            }
            said["goal"] = json!(d.goal);
            said["tools"] = json!(d.tools);
            said["checks"] = json!(d.checks);
            said["by"] = json!(d.agent);
            (d.source(), Some(d), json!({}))
        } else {
            let src = args["source"].as_str().unwrap_or("").to_string();
            let inputs = match &args["args"] {
                Value::Null => json!({}),
                Value::String(s) if s.trim().is_empty() => json!({}),
                Value::String(s) => match serde_json::from_str::<Value>(s) {
                    Ok(v @ Value::Object(_)) => v,
                    _ => {
                        return Err(Stop::Failed(
                            "`args` is not a JSON object of the workflow's inputs, like {\"theme\": \"autumn\"}".into(),
                        ))
                    }
                },
                v @ Value::Object(_) => v.clone(),
                _ => return Err(Stop::Failed("`args` is not an object of the workflow's inputs".into())),
            };
            (src, None, inputs)
        };
        let compiled = made::compile(self.file, &source, &allowed).and_then(|m| match &described {
            Some(d) if !d.holds(m.file, &m.name) => Err(vec![
                "a check holds more than one condition on `result`: write each as one condition"
                    .to_string(),
            ]),
            _ => Ok(m),
        });
        let m = match compiled {
            Ok(m) => m,
            Err(errs) => {
                let errs = match &described {
                    Some(d) => d.said(&errs),
                    None => errs,
                };
                self.emit(
                    a,
                    p,
                    "made.refused",
                    attempt,
                    json!({"made": what, "key": key, "source": source, "errors": errs}),
                );
                return Err(Stop::Failed(format!(
                    "the {what} was not made: the compiler refused it. {}{}",
                    errs.join("; "),
                    if task { "" } else { MEND }
                )));
            }
        };
        let made_file: &'a File = m.file;
        let Some(wf) = made_file.workflow(&m.name) else {
            return Err(Stop::Failed(format!("the {what} was not made")));
        };
        let on_record = self.journal.with(|j| {
            j.at(a)
                .any(|e| e["kind"] == format!("{what}.made").as_str() && e["data"]["key"] == key)
        });
        said["key"] = json!(key);
        said["workflow"] = json!(m.name);
        said["source"] = json!(source);
        said["task"] = json!(t.name);
        said["agent"] = json!(agent);
        if !on_record {
            self.emit(a, p, &format!("{what}.made"), attempt, said.clone());
        }
        // Played with the program it was compiled into: the program and
        // one more workflow. What the engine works out of a program for its
        // tasks goes with the program (`File::worked`).
        let saved = std::mem::replace(&mut self.file, made_file);
        let res = self.workflow_at(
            wf,
            full,
            &inputs,
            (a, p, &t.name, agent),
            key,
            (attempt, fell),
            Some(&json!({"made": what, "source": source, "untrusted": untrusted})),
        );
        self.file = saved;
        res
    }

    /// Whether what a tool answers is text from outside, to be marked where
    /// the program marks such text, and with which mark if it says one.
    fn marked_as(&self, full: &str) -> Option<Option<Spot>> {
        match self.file.contract(full) {
            Some(c) if c.untrusted => Some(c.labels.spot),
            // The program's own, or the engine's.
            Some(_) => None,
            None if full.is_empty() || full.starts_with("leash.") => None,
            // A tool its set says answers the program's own text.
            None if self.file.short_contract(full).is_some_and(|(_, u)| !u) => None,
            None => Some(None),
        }
    }

    /// What an agent is given of a call that came back: its answer, marked
    /// where someone outside wrote it, and the files it handed back. A tool
    /// the task may take its result from (`answer`) hands it in here.
    #[allow(clippy::too_many_arguments)]
    fn passed_on(
        &mut self,
        (a, p, attempt): (&str, &str, u32),
        t: &'a Task,
        call: &crate::host::ToolCall,
        full: &str,
        (content, is_error): (String, bool),
        tool_files: crate::seen::Shown,
        answered_by: &[String],
        sieve: &mut crate::data_policy::Sieve,
        submitted: &mut Option<Value>,
    ) -> ToolResult {
        if !is_error
            && submitted.is_none()
            && t.answer_from.contains(&call.name)
            && t.requires.iter().all(|r| answered_by.contains(r))
        {
            // Read as JSON where that is of the result's type; as the text it
            // is otherwise, a text that happens to be JSON included.
            let v = serde_json::from_str::<Value>(content.trim())
                .ok()
                .map(|v| expr::whole(v, &t.out_type, self.file))
                .filter(|v| conform(v, &t.out_type, self.file).is_ok())
                .unwrap_or_else(|| Value::from(content.trim()));
            if self.would_pass(t, &v) {
                self.emit(
                    a,
                    p,
                    "output.taken",
                    attempt,
                    json!({"from": call.name, "output": v}),
                );
                *submitted = Some(v);
            }
        }
        // What a tool answers that someone outside wrote is kept
        // back, to be marked as the next turn is sent.
        // The engine's tools answer the engine's text, but for the
        // web's (`fetch_page`, `web_search`), whose text is outside's.
        let content = match self.marked_as(full) {
            Some(mode) if !is_error => sieve.spot.hold(&content, mode),
            _ => content,
        };
        // What it handed back as files: those shown as words follow
        // its answer, marked as text from outside; why one is not
        // shown, said.
        let mut content = content;
        if !tool_files.words.is_empty() {
            content.push_str(&format!(
                "\n\nThe files it handed back, as text:\n{}",
                sieve.spot.hold(&tool_files.text(), None)
            ));
        }
        for why in &tool_files.unshown {
            content.push_str(&format!("\n\n(A file it handed back is not shown: {why}.)"));
        }
        ToolResult {
            id: call.id.clone(),
            name: call.name.clone(),
            content,
            is_error,
            media: tool_files.media,
        }
    }

    /// What a tool said when it was not connected, if it is still left alone.
    pub(crate) fn tool_out(&self, full: &str) -> Option<String> {
        let broken = self.journal.tool_broken(full, self.clock());
        broken.or_else(|| self.service_out(full))
    }

    /// Those of a task's tools that it does without: the ones left alone at
    /// this moment, and the ones that may be missing (`optional:`) and that
    /// their server does not list.
    fn goes_without(&mut self, tools: &[String]) -> Vec<String> {
        let mut out = vec![];
        for n in tools {
            let full = self.file.full_tool(n).unwrap_or_else(|| n.clone());
            let missing = self.file.may_lack(&full)
                && self.host.live()
                && !self.host.answers_for(&full)
                && self.host.lacks(&full);
            if missing || self.tool_out(&full).is_some() {
                out.push(n.clone());
            }
        }
        out
    }

    /// A tool said that it is not connected: it is left alone for a while,
    /// longer each time in a row, and then tried again. Said once for calls
    /// that find it so together.
    fn tool_gone(&mut self, a: &str, p: &str, full: &str, f: &Failure) {
        // Of a tool whose address comes with the call, one address is not
        // there: the others are.
        let now = self.clock();
        if self.journal.tool_broken(full, now).is_some()
            || crate::rest::said(&f.reason)
            || crate::web::by_address(self.file, full)
            || crate::hosts::many(self.file, full)
        {
            return;
        }
        let ms = (self.journal).with(|j| j.broken_for(full, f.status.is_some()));
        let mut d = json!({"tool": full, "source": f.source, "for": ms, "until": now + ms});
        d["reason"] = expr::short(&Value::from(f.reason.clone()), 300).into();
        let nth = crate::journal::key_of(&[full, &(now + ms).to_string()]);
        self.emit(a, p, "tool.broken", nth, d);
    }

    /// Whether a call of this turn, read back, was answered that the tool is
    /// not connected, and with what words.
    fn was_denied(&self, a: &str, (turn, print): (&str, &str), full: &str) -> Option<String> {
        self.journal.with(|j| {
            let mut its = false;
            let mut denied = false;
            let mut why = None;
            for e in j.at(a) {
                let d = &e["data"];
                match e["kind"].as_str() {
                    Some("agent.turn") => its = d["key"] == turn && d["print"] == print,
                    Some("tool.denied") if its && d["broken"] == true && d["tool"] == full => {
                        denied = true;
                        why = d["why"].as_str().map(String::from);
                    }
                    _ => {}
                }
            }
            if !denied || why.is_some() {
                return why;
            }
            let said = |e: &&Value| e["data"]["tool"] == full;
            let last = j.of_kind("tool.broken").rev().find(said);
            Some(last.map_or(String::new(), |e| {
                e["data"]["reason"].as_str().unwrap_or("").into()
            }))
        })
    }

    /// What a call of a turn that is read back was answered: in the attempt
    /// that waited on a person or was paused, or in the process that died. The
    /// call is not made again, so what it did is done once, and the next turn
    /// asks what it asked. `nth`: of those the turn makes that are the same.
    ///
    /// None: it was not answered, or what it was answered was too long to be
    /// kept. (Of a tool that acts, what was kept is given: it is not to act
    /// twice.) The engine's own tools, and workflows started as tools, are
    /// played again: they have their own ways to do so.
    fn answered_in(
        &self,
        a: &str,
        (turn, print): (&str, &str),
        full: &str,
        args: &Value,
        nth: usize,
    ) -> Option<(String, bool)> {
        if full.starts_with("leash.")
            || crate::made::is(full)
            || self.file.offered_workflow(full).is_some()
        {
            return None;
        }
        let args = canonical(args);
        let (answer, ok) = self.journal.with(|j| {
            let (mut its, mut same) = (false, false);
            let mine = j.at(a);
            mine.filter(|e| e["data"]["by"].is_null())
                .filter_map(|e| {
                    let whole = as_it_was(e);
                    let d = &whole["data"];
                    match e["kind"].as_str() {
                        // The turn as it was first had, and each time it
                        // was read back: the calls that follow are its.
                        Some("agent.turn") => {
                            its = d["key"] == turn && d["print"] == print;
                            same = false;
                        }
                        Some("tool.called") => {
                            same = its && d["tool"] == full && canonical(&d["args"]) == args
                        }
                        Some("tool.returned") if std::mem::take(&mut same) => {
                            let ok = d["ok"] == true;
                            let kept = [&d["answer"], &d["whole"], &d["result"]];
                            let mut kept = kept.iter().skip(if ok { 0 } else { 2 });
                            return Some((kept.find_map(|v| v.as_str())?.to_string(), ok));
                        }
                        _ => {}
                    }
                    None
                })
                .nth(nth)
        })?;
        let acts = match self.file.contract(full) {
            Some(c) => crate::taint::acts(c),
            None => self.file.short_contract(full).is_none_or(|(acts, _)| acts),
        };
        if !ok {
            // As `result` keeps it: whole, or cut.
            return (acts || answer.chars().count() < 400).then_some((answer, false));
        }
        (acts || answer.chars().count() < WHOLE_CHARS).then_some((answer, true))
    }

    /// Whether this call was made at this step since the event `from`.
    fn called_since(&self, a: &str, from: usize, full: &str, args: &Value) -> bool {
        let args = canonical(args);
        self.journal.with(|j| {
            j.events[from.min(j.events.len())..].iter().any(|e| {
                e["addr"] == a
                    && e["kind"] == "tool.called"
                    && e["data"]["tool"] == full
                    && canonical(&as_it_was(e)["data"]["args"]) == args
            })
        })
    }

    /// The call with what its tool says of the inputs it leaves out: their
    /// default, or `none` for one that may be none. A call that leaves none
    /// out is as it was: nothing.
    fn with_none(&self, call: &crate::host::ToolCall) -> Option<crate::host::ToolCall> {
        let full = self.file.full_tool(&call.name)?;
        let c = self.file.contract(&full)?;
        let given = call.args.as_object()?;
        let out = c.inputs.iter().filter(|(n, ty)| {
            matches!(ty, Type::Optional(_))
                && !given.contains_key(n)
                && !c.optional.contains(n)
                && !c.own.contains(n)
        });
        let mut args = given.clone();
        args.extend(out.map(|(n, _)| (n.clone(), Value::Null)));
        expr::with_defaults(&mut args, c, self.file);
        if args.len() == given.len() {
            return None;
        }
        Some(crate::host::ToolCall {
            id: call.id.clone(),
            name: call.name.clone(),
            args: Value::Object(args),
        })
    }

    /// A call to `load_skill` or `read_skill_file`. On record like any call
    /// (`tool.called`, `tool.returned`, marked `by: skill` so that no limit,
    /// gate or audit of the tools that act counts it), with the skill, the
    /// file and the hash of what was read. A call the journal already holds
    /// an answer to (the attempt played again after a crash, or a retry) is
    /// answered from the journal; otherwise from the skills the program holds.
    /// Nothing here reads a file.
    fn skill_call(
        &mut self,
        skills: &[&Skill],
        call: &crate::host::ToolCall,
        a: &str,
        p: &str,
        attempt: u32,
        asked: &mut HashMap<String, u32>,
    ) -> ToolResult {
        let full = format!("skill.{}", call.name);
        let same = format!("{full} {}", canonical(&call.args));
        let nth = asked.get(&same).copied().unwrap_or(0);
        let key = call_key(self.asks_as(a), a, &full, &call.args, nth);
        self.emit(
            a,
            p,
            "tool.called",
            attempt,
            json!({"tool": full, "args": call.args, "key": key, "by": "skill"}),
        );
        let began = Instant::now();
        let held: Option<Value> = self.journal.with(|j| {
            j.of_kind("tool.returned")
                .rev()
                .find(|e| {
                    e["data"]["by"] == "skill"
                        && e["data"]["key"] == key.as_str()
                        && e["data"]["ok"] == true
                        && e["data"]["answer"].is_string()
                })
                .map(|e| e["data"].clone())
        });
        let answered = match held {
            Some(d) => Ok(crate::skills::Read {
                skill: d["skill"].as_str().unwrap_or("").to_string(),
                file: d["file"].as_str().unwrap_or("").to_string(),
                sha: d["sha"].as_str().unwrap_or("").to_string(),
                bytes: d["bytes"].as_u64().unwrap_or(0) as usize,
                content: d["answer"].as_str().unwrap_or("").to_string(),
            }),
            None => crate::skills::answer(skills, &call.name, &call.args),
        };
        let ms = began.elapsed().as_millis() as i64;
        let (content, is_error) = match answered {
            Ok(read) => {
                *asked.entry(same).or_insert(0) += 1;
                self.emit(
                    a,
                    p,
                    "tool.returned",
                    attempt,
                    json!({"tool": full, "by": "skill", "ok": true, "key": key, "ms": ms,
                        "skill": read.skill, "file": read.file, "sha": read.sha, "bytes": read.bytes,
                        "result": expr::short(&Value::from(read.content.clone()), 400),
                        "answer": read.content}),
                );
                (read.content, false)
            }
            Err(m) => {
                self.emit(
                    a,
                    p,
                    "tool.returned",
                    attempt,
                    json!({"tool": full, "by": "skill", "ok": false, "key": key, "ms": ms,
                        "result": expr::short(&Value::from(m.clone()), 400)}),
                );
                (m, true)
            }
        };
        ToolResult {
            id: call.id.clone(),
            name: call.name.clone(),
            content,
            is_error,
            media: vec![],
        }
    }

    fn daily_limits(&self) -> bool {
        self.file
            .policy
            .iter()
            .any(|r| matches!(r, Policy::LimitMoney(_, _, _, true, _)))
    }

    /// What every run of the program has spent today in a currency, in
    /// millionths: kept on the board, where every run adds its own.
    fn spent_today(&self, currency: &str) -> i64 {
        let name = crate::board::spent_key(currency);
        self.board
            .as_ref()
            .and_then(|b| b.read().ok())
            .and_then(|m| m.get(&name).and_then(|v| v.as_i64()))
            .unwrap_or(0)
    }

    /// Adds what a model turn cost to the day's total, once: `turn` names it.
    fn account(&self, turn: &str, cost: &Value) -> Result<(), String> {
        if !self.daily_limits() {
            return Ok(());
        }
        let (Some(currency), Some(micros), Some(board)) = (
            cost["currency"].as_str(),
            cost["micros"].as_i64(),
            self.board.as_ref(),
        ) else {
            return Ok(());
        };
        board
            .post(
                &format!("{}:{turn}", self.run_id),
                &crate::board::spent_key(currency),
                true,
                &Value::from(micros),
                &Value::from(0),
            )
            .map(|_| ())
            .map_err(|m| format!("the day's spending could not be written down: {m}"))
    }

    /// Whether this step has a call of its own to `full` that came back,
    /// in any attempt: read from the journal, so a retry or a resume still
    /// knows the work may be done.
    fn answered_here(&self, a: &str, full: &str) -> bool {
        self.journal.with(|j| {
            j.at(a).any(|e| {
                e["kind"] == "tool.returned"
                    && e["data"]["tool"] == full
                    && e["data"]["by"].is_null()
                    && e["data"]["ok"] == true
            })
        })
    }

    /// Whether one more call to a tool would pass a `limit tool_call`.
    fn over_calls(&self, full: &str, key: &str, args: &Value) -> Option<String> {
        self.file.policy.iter().find_map(|rule| match rule {
            Policy::LimitTotal(tool, input, most, _, money) if tool == full => {
                use crate::policy_scope::{adds_up, amount};
                let now = adds_up(&args[input.as_str()], money);
                let so_far = self.journal.total_of(full, input, key, money);
                (now != 0 || money.is_none())
                    .then_some(())
                    .filter(|_| so_far.saturating_add(now) > *most)
                    .map(|_| {
                        format!(
                            "the policy allows {} in all for `{input}` of {tool} per run: {} is spent, and this call asks {}",
                            amount(*most, money),
                            amount(so_far, money),
                            amount(now, money)
                        )
                    })
            }
            Policy::LimitCalls(pattern, most, _)
                if tool_matches(pattern, full) && self.journal.calls_to(pattern, key) >= *most =>
            {
                Some(format!(
                    "the policy allows {most} call(s) to {pattern} per run"
                ))
            }
            _ => None,
        })
    }

    /// How many rounds a `repeat` may take, and what to say of them in
    /// " of N": what its `up to` says; with none, the policy's `limit
    /// rounds`; with none of that, a ceiling for what the loop does. A loop
    /// that reaches a model, a tool or a person spends something each round:
    /// it gets a thousand. One that only computes gets a hundred thousand:
    /// each round is on record, and a loop that never ends must not fill the
    /// memory of a server before it is stopped.
    fn round_ceiling(&mut self, r: &'a Repeat) -> R<(usize, String)> {
        let asked = match &r.max {
            _ if r.unbounded => None,
            Width::Fixed(n) => return Ok(((*n).max(0) as usize, format!(" of {n}"))),
            Width::Of(e, src) => match self.ev(e)?.as_i64() {
                Some(n) if n >= 1 => Some((n as usize, src)),
                got => {
                    return Err(nap::not_taken(format!(
                        "`repeat up to {src}`: it is a count of rounds, 1 or more, not {}",
                        got.map_or("this".to_string(), |n| n.to_string())
                    )))
                }
            },
        };
        let n = match (&asked, self.unlimited()) {
            (Some(_), true) => usize::MAX,
            _ => self.most_rounds(spends(&r.steps)),
        };
        // A number a caller may have given is no way around the ceiling of
        // a loop that says none.
        match asked {
            Some((most, src)) if most > n => Err(Stop::Failed(format!(
                "`repeat up to {src}`: {most} rounds are more than the {n} a loop may take here (`limit rounds {most}` in a `policy` allows them)"
            ))),
            Some((most, _)) => Ok((most, format!(" of {most}"))),
            None => Ok((n, String::new())),
        }
    }

    /// `limit rounds unlimited`.
    fn unlimited(&self) -> bool {
        self.file.run_limit(RunLimit::Rounds) == Some(None)
    }

    /// The rounds of a loop that says no number itself. A test does not play
    /// one for ever, whatever the policy says of a run.
    fn most_rounds(&self, spends: bool) -> usize {
        match self.file.run_limit(RunLimit::Rounds) {
            Some(Some(n)) => n.max(1) as usize,
            Some(None) if !self.no_sleep => usize::MAX,
            Some(None) if spends => MOST_ROUNDS,
            None if spends => ROUNDS_SPENDING,
            _ => ROUNDS_COMPUTING,
        }
    }

    /// Why a loop the policy sets no limit to ends in a test all the same.
    fn went_enough(&self, step: &str, of: usize, what: &str) -> Option<Stop> {
        (self.no_sleep && self.unlimited()).then(|| {
            self.test_over(format!(
                "played {of} {what} of `{step}` and it is not over: under `limit rounds unlimited` a run would go on with it. If a test is to play more, the policy says how many (`limit rounds {}`)",
                of * 10
            ))
        })
    }

    /// Why a loop with no ceiling of its own stopped: which limit it hit,
    /// and how to say another.
    fn rounds_spent(&self, r: &Repeat, ceiling: usize) -> String {
        let (default, what) = if spends(&r.steps) {
            (ROUNDS_SPENDING, "calls a model, a tool or a person")
        } else {
            (ROUNDS_COMPUTING, "only computes")
        };
        let said = if self.file.run_limit(RunLimit::Rounds).is_some() {
            "the policy's `limit rounds`".to_string()
        } else {
            format!("the default `limit rounds` for a loop that {what}")
        };
        format!(
            "`repeat until {}` went {ceiling} rounds and still did not hold: that is {said} (the default is {default}; `limit rounds N` in the policy raises it, `limit rounds unlimited` lifts it)",
            r.src
        )
    }

    /// The policy's limits on a whole run, looked at before each model turn.
    /// A turn already begun is not cut: the run stops before the next one.
    fn over_limit(&self) -> Option<String> {
        // A program with a loop that has no ceiling and spends on each round
        // is held to a count of model turns where the policy sets none:
        // what it may spend is bounded by something, always.
        if self.default_turns
            && self.journal.spent("").0 + self.flying.load(Ordering::SeqCst) >= TURNS_DEFAULT
        {
            return Some(format!(
                "the program has a `repeat until` with no `up to` that calls a model, and its policy sets no `limit turns`: the default is {TURNS_DEFAULT} model turns per run (`limit turns N` raises it)"
            ));
        }
        for rule in &self.file.policy {
            match rule {
                Policy::LimitTurns(most, _)
                    if self.journal.spent("").0 + self.flying.load(Ordering::SeqCst) >= *most =>
                {
                    return Some(format!("the policy allows {most} model turn(s) per run"));
                }
                Policy::LimitTokens(side, most, _) => {
                    let (read, wrote) = self.journal.tokens();
                    let used = match side {
                        TokenSide::Input => read,
                        TokenSide::Output => wrote,
                        TokenSide::Both => read + wrote,
                    };
                    if used >= *most {
                        return Some(format!(
                            "the policy allows {most} {} token(s) per run, and {used} are spent",
                            side.word()
                        ));
                    }
                }
                Policy::LimitMoney(most, currency, text, false, _)
                    if self.journal.spent(currency).1 >= *most =>
                {
                    return Some(format!("the policy allows {text} {currency} per run"));
                }
                Policy::LimitMoney(most, currency, text, true, _)
                    if self.spent_today(currency) >= *most =>
                {
                    return Some(format!(
                        "the policy allows {text} {currency} per day, for every run of the program together"
                    ));
                }
                _ => {}
            }
        }
        None
    }

    /// What the rules of the policy say of this call, decided once: the
    /// setting is read on the board as the call is weighed, and what was
    /// used goes on the journal (`rule.applied`). Weighed again, after a
    /// crash or in a run played again, the journal answers: the board is
    /// not read. `line` is the task or the step the call is made from:
    /// where the compiler let untrusted text reach the tool on the word of
    /// a rule, the line says so, and who set the level it went out at.
    #[allow(clippy::too_many_arguments)]
    fn rule_decision(
        &mut self,
        a: &str,
        p: &str,
        key: &str,
        full: &str,
        args: &Value,
        agent: Option<&str>,
        line: usize,
    ) -> Option<Value> {
        if crate::autonomy::rules_for_agent(self.file, full, agent).is_empty() {
            return None;
        }
        let n = key_of(&[key, "rule"]);
        let anew = key_of(&[key, "rule", "again"]);
        let on_record = |n| self.journal.recorded(a, "rule.applied", n);
        if let Some(ev) = on_record(anew).or_else(|| on_record(n)) {
            let d = ev["data"].clone();
            // Nobody was asked yet: the process ended first. What was said of
            // another call `from now on` since then holds for this one too.
            let asks = |d: &Value| d["level"].as_str().is_some_and(|l| l.starts_with("ask"));
            if !asks(&d) || self.was_asked(a, key) {
                return Some(d);
            }
            let now = self.rule_weighed(key, full, args, agent, line);
            return match now.filter(|now| now["level"] != d["level"]) {
                Some(now) => {
                    self.emit(a, p, "rule.applied", anew, now.clone());
                    Some(now)
                }
                None => Some(d),
            };
        }
        let data = self.rule_weighed(key, full, args, agent, line)?;
        self.emit(a, p, "rule.applied", n, data.clone());
        Some(data)
    }

    /// Whether somebody was asked about the call of this key.
    fn was_asked(&self, a: &str, key: &str) -> bool {
        let id = format!("{a}!{}", &key[..8.min(key.len())]);
        let its = |e: &Value| {
            let of = e["data"]["id"].as_str().and_then(|i| i.strip_prefix(&id));
            e["kind"] == "ask.waiting"
                && of.is_some_and(|r| r.is_empty() || r.starts_with(['~', '#']))
        };
        self.journal.with(|j| j.at(a).any(its))
    }

    /// The same, as it stands now, with nothing written down.
    fn rule_weighed(
        &mut self,
        key: &str,
        full: &str,
        args: &Value,
        agent: Option<&str>,
        line: usize,
    ) -> Option<Value> {
        let mut stored = match &self.board {
            Some(b) => crate::autonomy::stored(&**b),
            None => json!({}),
        };
        // What was answered for the rest of this run is on its journal.
        self.journal
            .with(|j| crate::autonomy::said_here(j, &mut stored));
        let workflow = self.flows.last().cloned();
        let at = crate::autonomy::At {
            agent,
            workflow: workflow.as_deref(),
        };
        let d = crate::autonomy::decide_all_at(self.file, full, args, &stored, at)?;
        let mut data = d.json(full);
        if let Some(who) = agent {
            data["agent"] = json!(who);
        }
        if let Some(w) = &workflow {
            data["workflow"] = json!(w);
        }
        let untrusted = self
            .file
            .worked
            .relied
            .get_or_init(|| crate::taint::relied(self.file))
            .contains(&(line, full.to_string()));
        if untrusted {
            // Text from outside may be in this call: a person's yes, or the
            // setting that stands for it, is what lets it out.
            data["untrusted"] = json!(true);
        }
        if let Some(i) = d.arm_at {
            let arm = &crate::autonomy::rule(self.file, &d.rule).ok()?.arms[i];
            if let Some((to, after)) = &arm.backup {
                data["backup"] = json!({"to": to, "after": after});
            }
            if let Some(t) = &arm.timeout {
                data["timeout"] = json!(t);
            }
            if let Some(why) = &arm.skip {
                data["skip"] = json!(why);
            }
            if let Some(words) = &arm.refused {
                data["refused"] = json!({"skip": words});
            }
            if arm.queued {
                data["queued"] = json!(true);
                if arm.as_asked {
                    data["as_asked"] = json!(true);
                }
            }
        }
        data["key"] = json!(key);
        Some(data)
    }

    /// What an agent hears of a person's no where the policy says `refused
    /// skip`: that the call was not made, why, and that it may go on. On
    /// record as a call let go of.
    #[allow(clippy::too_many_arguments)]
    fn no_is_told(
        &mut self,
        a: &str,
        p: &str,
        call: &crate::host::ToolCall,
        full: &str,
        key: &str,
        why: &str,
        words: &str,
    ) -> ToolResult {
        self.emit_new(
            a,
            p,
            "approval.skipped",
            key_of(&[key]),
            json!({"tool": full, "args": call.args, "key": key, "why": why, "refused": true}),
        );
        let end = |t: &str| match t.ends_with(['.', '!', '?']) {
            true => t.to_string(),
            false => format!("{t}."),
        };
        let words = match words.trim() {
            "" => String::new(),
            w => format!(" {}", end(w)),
        };
        ToolResult {
            id: call.id.clone(),
            name: call.name.clone(),
            content: format!(
                "`{}` was not called: {}{words} Do not make this very call again. Go on without it, or make another one that answers what was said; if the task is done, hand in the result with `submit`.",
                call.name,
                end(why)
            ),
            is_error: true,
            media: vec![],
        }
    }

    /// The rules of the policy over a call: `auto` lets it go, `notify` lets
    /// it go and tells those who decide, `ask role` waits for that person's
    /// yes as `approve` does (with the arm's backup and timeout), `never`
    /// refuses it as a shut gate does. `asked` is the role the policy's
    /// `approve` already asked of this very call. `Ok(Some(why))`: nobody
    /// answered in time, and the arm lets the call be skipped.
    #[allow(clippy::too_many_arguments)]
    fn rule_check(
        &mut self,
        a: &str,
        p: &str,
        key: &str,
        full: &str,
        args: &Value,
        context: Value,
        asked: Option<&str>,
        agent: Option<&str>,
        line: usize,
    ) -> Result<Option<String>, Held> {
        let Some(d) = self.rule_decision(a, p, key, full, args, agent, line) else {
            return Ok(None);
        };
        let rule = d["rule"].as_str().unwrap_or("").to_string();
        let level = d["level"]
            .as_str()
            .and_then(crate::ast::Level::parse)
            .unwrap_or(crate::ast::Level::Never);
        match level {
            crate::ast::Level::Auto => Ok(None),
            crate::ast::Level::Notify => {
                let message = format!(
                    "{full} {} goes out: rule `{rule}` lets it go alone, and tells you",
                    expr::short(args, 200)
                );
                let mut to = self.decide.last().cloned().unwrap_or_default();
                if to.is_empty() {
                    // Nobody decides here: those who may change the rule are told.
                    if let Ok(r) = crate::autonomy::rule(self.file, &rule) {
                        to = r.bounds.iter().map(|b| b.role.clone()).collect();
                        to.dedup();
                    }
                }
                for role in to {
                    self.note(a, p, &role, &message);
                }
                Ok(None)
            }
            crate::ast::Level::Never => {
                // Set by a person, where the code would ask one: their no to
                // calls like this one, said ahead.
                let set = d["set_by"].as_str().filter(|_| d["code"] != "never");
                let why = match (set, scope::said(d["set_why"].as_str())) {
                    (Some(by), w) if !w.is_empty() => {
                        format!("rule `{rule}` does not allow this call (set by {by}{w})")
                    }
                    _ => format!("rule `{rule}` does not allow this call"),
                };
                self.emit(
                    a,
                    p,
                    "gate.blocked",
                    key_of(&[key, "rule.never"]),
                    json!({"tool": full, "require": why, "rule": rule, "args": args, "key": key}),
                );
                // `refused skip`: an agent is told, as of the no it stands
                // for. The program's own step is answered by no agent.
                let words = agent.and(d["refused"]["skip"].as_str());
                if let (Some(_), Some(words)) = (set, words) {
                    let why = format!(
                        "a person refuses calls like this one to {full}{}",
                        scope::said(d["set_why"].as_str())
                    );
                    return Err(Held::Told(why, words.to_string()));
                }
                Err(Held::Shut(format!("`{full}` blocked by gate: {why}")))
            }
            crate::ast::Level::Ask(role) => {
                if asked == Some(role.as_str()) {
                    return Ok(None);
                }
                let ctx = rule_asks(&d, context);
                let need = rule_need(&d, role);
                self.need_yes(a, p, key, full, args, &ctx, "", &need)
            }
        }
    }

    fn gate(&mut self, full: &str, agent: Option<&str>) -> Option<String> {
        self.gate_for(full, agent)
    }

    /// `: at most five words`: what a check means in the program's own
    /// words, with the values it speaks of written in.
    fn said(&mut self, en: &Ensure) -> String {
        let words = self.words_of(en);
        words.map_or(String::new(), |w| format!(": {w}"))
    }

    /// The program's own words for a check that does not hold, with what its
    /// tool answered where they say `answered`.
    fn words_of(&mut self, en: &Ensure) -> Option<String> {
        let parts = en.words()?;
        let answered = self.check_said_in(en);
        let mut text = String::new();
        for part in parts {
            let its = match (part, &answered) {
                (Part::Expr(e), Some(v)) if reads_answered(e) => v,
                _ => {
                    text.push_str(&self.render(std::slice::from_ref(part)));
                    continue;
                }
            };
            let Some(v) = its else {
                text.push('…');
                continue;
            };
            let own = (crate::types::ANSWERED.to_string(), v.clone());
            self.scopes.push(HashMap::from([own]));
            let said = self.render(std::slice::from_ref(part));
            self.scopes.pop();
            text.push_str(&expr::quoted(&said));
        }
        Some(text)
    }

    /// That a check does not hold since the tool it asks was not there: the
    /// result may be right. The service's own words are in the journal.
    fn not_there(&self, en: &Ensure, why: &str) -> String {
        let (Ensure::Expr(e, ..) | Ensure::Should(e, ..)) = en else {
            return String::new();
        };
        let its = matches!(&self.check_said, Some(Err(m)) if m == why);
        if !its || !expr::has_check(e) {
            return String::new();
        }
        let f = Failure::of_tool("", why, &[]);
        let said = match f.status {
            _ if !f.unanswered() => return String::new(),
            _ if crate::rest::said(why) => "is left alone for now, as its service is down".into(),
            Some(s) => format!("did not answer, HTTP {s}"),
            None => "did not answer".to_string(),
        };
        format!(" (not known: the tool it asks {said})")
    }

    /// What `answered` stands for in the words of this check: None where they
    /// do not say it, or the program has a value of that name; Some(None)
    /// where the tool has not been asked, or did not answer as it should.
    fn check_said_in(&self, en: &Ensure) -> Option<Option<Value>> {
        let Ensure::Expr(e, _, Some(parts)) = en else {
            return None;
        };
        let said = |p: &Part| matches!(p, Part::Expr(e) if reads_answered(e));
        let its = crate::types::ANSWERED;
        if !parts.iter().any(said) || self.scopes.iter().any(|s| s.contains_key(its)) {
            return None;
        }
        let tool = *expr::checks_in(e).first()?;
        let full = self.file.full_tool(tool);
        let contract = self.file.contract(full.as_deref().unwrap_or(tool));
        let ty = contract.and_then(|c| c.output.as_ref());
        Some(match (&self.check_said, ty) {
            (Some(Ok(v)), Some(ty)) => expr::conform_answer(v, ty, self.file).ok(),
            (Some(Ok(v)), None) => Some(v.clone()),
            // A command that ends badly says why, and what it printed.
            (Some(Err(why)), Some(Type::Text) | None) => Some(Value::from(why.as_str())),
            _ => None,
        })
    }

    /// The same, before there is a result: where the words name the result
    /// they say its name, and where they measure it they say nothing, since
    /// there is nothing to measure yet.
    fn said_before(&mut self, en: &Ensure, out: &str) -> String {
        let Some(parts) = en.words() else {
            return String::new();
        };
        let mut text = String::from(": ");
        for part in parts {
            match part {
                Part::Lit(t) => text.push_str(t),
                Part::Expr(Expr::Var(v)) if v == out => text.push_str(&format!("`{out}`")),
                Part::Expr(e) => {
                    let mut read = vec![];
                    expr::reads(e, &mut vec![], &mut read);
                    let later = |r: &String| r == out || r == crate::types::ANSWERED;
                    if read.iter().any(later) {
                        text.push('…');
                    } else {
                        let one = [Part::Expr(e.clone())];
                        text.push_str(&self.render(&one));
                    }
                }
            }
        }
        expr::one_line(&text)
    }

    /// The shape of a task's result, with what its checks say of it that a
    /// shape can say: a text that may not be empty, a length it may not
    /// pass, the bounds of a number. A server that writes under this shape
    /// cannot hand in what these checks would refuse; the checks are made
    /// all the same.
    fn result_schema(&self, t: &Task, shaped: bool) -> Value {
        let mut schema = expr::schema(&t.out_type, self.file);
        let left_out = self.left_out(t).unwrap_or_default();
        crate::narrow::prune(&mut schema, &t.out_type, &left_out);
        // A fix stands between what is written and what is checked: what the
        // checks say then is about the fixed result, not about the reply.
        if !t.fixes.is_empty() {
            return schema;
        }
        let is_text = *self.file.under(&t.out_type) == Type::Text;
        if is_text && !t.allow_empty {
            schema["minLength"] = json!(1);
        }
        fn bounds(e: &Expr, out: &str, text: bool, int: bool, schema: &mut Value) {
            let Expr::Binary(l, op, r) = e else { return };
            if *op == "&&" {
                bounds(l, out, text, int, schema);
                bounds(r, out, text, int, schema);
                return;
            }
            let Expr::Lit(Value::Number(n)) = &**r else {
                return;
            };
            let Some(n) = n.as_i64() else { return };
            let is_out = |x: &Expr| matches!(x, Expr::Var(v) if v == out);
            let narrow = |schema: &mut Value, key: &str, v: i64, keep_low: bool| {
                let now = schema[key].as_i64();
                let better = match now {
                    Some(old) if keep_low => v.min(old),
                    Some(old) => v.max(old),
                    None => v,
                };
                schema[key] = json!(better);
            };
            match (&**l, *op) {
                // `out.len <= 300`
                (Expr::Field(o, f), "<=") if text && f == "len" && is_out(o) => {
                    narrow(schema, "maxLength", n.max(0), true)
                }
                (Expr::Field(o, f), "<") if text && f == "len" && is_out(o) => {
                    narrow(schema, "maxLength", (n - 1).max(0), true)
                }
                // `out >= 1`, `out < 2026`
                (x, ">=") if int && is_out(x) => narrow(schema, "minimum", n, false),
                (x, ">") if int && is_out(x) => {
                    narrow(schema, "minimum", n.saturating_add(1), false)
                }
                (x, "<=") if int && is_out(x) => narrow(schema, "maximum", n, true),
                (x, "<") if int && is_out(x) => {
                    narrow(schema, "maximum", n.saturating_sub(1), true)
                }
                _ => {}
            }
        }
        // `order.quantity >= 1`: the bounds of a record's whole numbers.
        if let Type::Named(name) = &t.out_type {
            let whole: Vec<String> = self
                .file
                .type_decl(name)
                .map(|d| {
                    d.fields
                        .iter()
                        .filter(|(_, ty)| *self.file.under(ty) == Type::Int)
                        .map(|(f, _)| f.clone())
                        .collect()
                })
                .unwrap_or_default();
            for en in &t.ensures {
                let Ensure::Expr(e, _, _) = en else { continue };
                let mut parts = vec![e];
                while let Some(x) = parts.pop() {
                    let Expr::Binary(l, op, r) = x else { continue };
                    if *op == "&&" {
                        parts.push(l);
                        parts.push(r);
                        continue;
                    }
                    let (Expr::Field(o, f), Expr::Lit(Value::Number(n))) = (&**l, &**r) else {
                        continue;
                    };
                    let (true, Some(n)) = (
                        whole.contains(f) && matches!(&**o, Expr::Var(v) if v == &t.out_name),
                        n.as_i64(),
                    ) else {
                        continue;
                    };
                    let field = &mut schema["properties"][f.as_str()];
                    let keep = |field: &mut Value, key: &str, v: i64, low: bool| {
                        let v = match field[key].as_i64() {
                            Some(old) if low => v.min(old),
                            Some(old) => v.max(old),
                            None => v,
                        };
                        field[key] = json!(v);
                    };
                    match *op {
                        ">=" => keep(field, "minimum", n, false),
                        ">" => keep(field, "minimum", n.saturating_add(1), false),
                        "<=" => keep(field, "maximum", n, true),
                        "<" => keep(field, "maximum", n.saturating_sub(1), true),
                        _ => {}
                    }
                }
            }
        }
        // `tags.len == 3`: a list of exactly, at least or at most so many.
        if matches!(t.out_type, Type::List(_)) {
            for en in &t.ensures {
                let Ensure::Expr(e, _, _) = en else { continue };
                let mut parts = vec![e];
                while let Some(x) = parts.pop() {
                    let Expr::Binary(l, op, r) = x else { continue };
                    if *op == "&&" {
                        parts.push(l);
                        parts.push(r);
                        continue;
                    }
                    let (Expr::Field(o, f), Expr::Lit(Value::Number(n))) = (&**l, &**r) else {
                        continue;
                    };
                    let (true, Some(n)) = (
                        f == "len" && matches!(&**o, Expr::Var(v) if v == &t.out_name),
                        n.as_i64().filter(|n| *n >= 0),
                    ) else {
                        continue;
                    };
                    match *op {
                        "==" => {
                            schema["minItems"] = json!(n);
                            schema["maxItems"] = json!(n);
                        }
                        "<=" => schema["maxItems"] = json!(n),
                        "<" => schema["maxItems"] = json!((n - 1).max(0)),
                        ">=" => schema["minItems"] = json!(n),
                        ">" => schema["minItems"] = json!(n + 1),
                        _ => {}
                    }
                }
            }
        }
        let is_int = *self.file.under(&t.out_type) == Type::Int;
        if is_text || is_int {
            for en in &t.ensures {
                if let Ensure::Expr(e, _, _) = en {
                    bounds(e, &t.out_name, is_text, is_int, &mut schema);
                }
            }
        }
        // A short range of whole numbers is also said as the numbers
        // themselves: some servers that write under a shape hold a reply to
        // a list of values and not to a least and a most (llama-cpp-python,
        // found by asking for a year and being given 2031).
        fn listed(schema: &mut Value) {
            if let (Some(lo), Some(hi)) = (schema["minimum"].as_i64(), schema["maximum"].as_i64()) {
                if lo > hi {
                    // No number is both: the checks will say so; the shape
                    // says nothing, so that the request is not refused.
                    if let Some(m) = schema.as_object_mut() {
                        m.remove("minimum");
                        m.remove("maximum");
                    }
                } else if hi - lo < 400 {
                    schema["enum"] = json!((lo..=hi).collect::<Vec<i64>>());
                }
            }
            // (Asked for, not indexed: indexing would write a `properties`
            // of nothing into every schema that has none.)
            if let Some(props) = schema.get_mut("properties").and_then(Value::as_object_mut) {
                props.values_mut().for_each(listed);
            }
        }
        // Only for a server that writes under the shape: a model that
        // calls tools natively gains nothing from four hundred numbers.
        fn sane(schema: &mut Value) {
            if let (Some(lo), Some(hi)) = (schema["minimum"].as_i64(), schema["maximum"].as_i64()) {
                if lo > hi {
                    if let Some(m) = schema.as_object_mut() {
                        m.remove("minimum");
                        m.remove("maximum");
                    }
                }
            }
            if let Some(props) = schema.get_mut("properties").and_then(Value::as_object_mut) {
                props.values_mut().for_each(sane);
            }
        }
        sane(&mut schema);
        if shaped {
            listed(&mut schema);
            // `tags.all(t => t.words == 1)`: each text of the list in so
            // many words at most, said as a pattern the server writes under.
            // Not for a text on its own: held to a pattern, a small model
            // glues its words together rather than say less.
            if matches!(&t.out_type, Type::List(inner) if **inner == Type::Text) {
                for en in &t.ensures {
                    let Ensure::Expr(e, _, _) = en else { continue };
                    if let Some(n) = item_words(e, &t.out_name) {
                        // No space, quote or backslash in a word: a pattern
                        // a grammar can hold, and that keeps the JSON whole.
                        let w = r#"[^ "\\]+"#;
                        let pattern = if n <= 1 {
                            format!("^{w}$")
                        } else {
                            format!("^{w}( {w}){{0,{}}}$", n - 1)
                        };
                        schema["items"]["pattern"] = json!(pattern);
                    }
                }
            }
        }
        schema
    }

    /// `ensure check fetch_page(url: u).contains("{founded}")`: what the
    /// result must be found in is known before it is written. For a server
    /// that writes under a shape, a whole number (or a text) held to that is
    /// offered as the numbers (or the sentences) the answer holds: a small
    /// model then picks the year on the page rather than one it remembers.
    /// The check is made all the same; its answer is the same call's.
    fn drawn_from(&mut self, t: &Task, tools: &mut [ToolSpec]) {
        let out = t.out_name.clone();
        for en in &t.ensures {
            let Ensure::Expr(Expr::Call(src, m, args), _, _) = en else {
                continue;
            };
            if m != "contains" || !matches!(&**src, Expr::Check(..)) {
                continue;
            }
            let [Arg::Expr(x)] = args.as_slice() else {
                continue;
            };
            let target = match x {
                Expr::Str(parts) if parts.len() == 1 => match &parts[0] {
                    Part::Expr(e) => e,
                    _ => continue,
                },
                e => e,
            };
            let field = match target {
                Expr::Var(v) if *v == out => None,
                Expr::Field(o, f) if matches!(&**o, Expr::Var(v) if *v == out) => Some(f.clone()),
                _ => continue,
            };
            let mut read = vec![];
            expr::reads(src, &mut vec![], &mut read);
            if read.contains(&out) {
                continue;
            }
            // Through the gates, on the record and against the budget, like
            // the check it stands for; refused, the shape says nothing more.
            let Ok(Value::String(text)) = self.eval_guarded(src, true) else {
                continue;
            };
            let Some(submit) = tools.iter_mut().find(|s| s.name == "submit") else {
                return;
            };
            let mut slot = &mut submit.schema["properties"][out.as_str()];
            if let Some(f) = &field {
                slot = &mut slot["properties"][f.as_str()];
            }
            let choices: Vec<Value> = match slot["type"].as_str() {
                Some("integer") => {
                    let lo = slot["minimum"].as_i64().unwrap_or(i64::MIN);
                    let hi = slot["maximum"].as_i64().unwrap_or(i64::MAX);
                    let allowed = slot["enum"].as_array().cloned();
                    let mut seen = vec![];
                    for n in numbers(&text) {
                        let fits = n >= lo
                            && n <= hi
                            && allowed.as_ref().is_none_or(|a| a.contains(&Value::from(n)));
                        if fits && !seen.contains(&n) {
                            seen.push(n);
                        }
                    }
                    seen.into_iter().map(Value::from).collect()
                }
                // A type's choices are its own: the page does not replace them.
                Some("string") if slot.get("enum").is_some() => continue,
                Some("string") => {
                    let least = slot["minLength"].as_u64().unwrap_or(0) as usize;
                    let most = slot["maxLength"].as_u64().unwrap_or(u64::MAX) as usize;
                    let mut seen: Vec<String> = vec![];
                    for piece in sentences(&text) {
                        let len = piece.chars().count();
                        if len >= least.max(1) && len <= most && !seen.contains(&piece) {
                            seen.push(piece);
                        }
                    }
                    if seen.len() > 200 {
                        continue;
                    }
                    seen.into_iter().map(Value::from).collect()
                }
                _ => continue,
            };
            // Nothing on the page fits: the shape says nothing more, and the
            // check will say why.
            if !choices.is_empty() {
                slot["enum"] = Value::Array(choices);
            }
        }
    }

    /// The task's `fix` lines, applied to a result of the right type before
    /// it is checked. A fix that cannot be worked out, or that gives
    /// something of another type, changes nothing: the result is judged as
    /// it was handed in.
    fn fixed(&mut self, t: &'a Task, v: Value, a: &str, p: &str, n: u32) -> Value {
        let now = self.fix_quietly(t, v.clone());
        if now != v {
            // On record: what the agent handed in is not what went on.
            self.emit(a, p, "output.fixed", n, json!({"from": v, "to": now}));
        }
        now
    }

    /// What the task's `fix` makes of `v`, with nothing written down.
    fn fix_quietly(&mut self, t: &'a Task, v: Value) -> Value {
        // One of a few texts handed in as " Bug " is a text a fix can make
        // into one of them: it is fixed first and held to its choices after.
        let chosen = matches!(&t.out_type, Type::Named(n)
            if self.file.type_decl(n).is_some_and(|d| !d.choices.is_empty()))
            && v.is_string();
        if t.fixes.is_empty() || (!chosen && conform(&v, &t.out_type, self.file).is_err()) {
            return v;
        }
        let mut now = v.clone();
        for (fix, _) in &t.fixes {
            self.scopes
                .push(HashMap::from([(t.out_name.clone(), now.clone())]));
            let next = self.eval(fix);
            self.scopes.pop();
            if let Ok(next) = next {
                if conform(&next, &t.out_type, self.file).is_ok() || (chosen && next.is_string()) {
                    now = next;
                }
            }
        }
        now
    }

    fn validate(
        &mut self,
        t: &'a Task,
        agent: Option<&AgentDecl>,
        v: &Value,
        a: &str,
        p: &str,
        n: u32,
    ) -> Result<(), String> {
        if let Some(m) = self.misshapen(t, v) {
            self.emit(a, p, "output.rejected", n, json!({"reason": m}));
            return Err(m);
        }
        if let Some(m) = self.not_its_file(t, v) {
            self.emit(a, p, "output.rejected", n, json!({"reason": m}));
            return Err(m);
        }
        // The task said again is not its result: a model that hands in its
        // own instructions has done nothing, whatever the checks then read.
        let mut worded = vec![];
        match self.own_words(t, agent, v) {
            Some(Own::Refused(m)) => {
                self.emit(a, p, "output.rejected", n, json!({"reason": m}));
                return Err(m);
            }
            // Said beside what a check refuses, and refusing nothing alone.
            Some(Own::Wording(w)) => worded = w,
            None => {}
        }
        self.scopes.push(HashMap::from([
            (
                crate::types::WORKED_OUT.to_string(),
                Value::String(self.worked.join("\n")),
            ),
            (t.out_name.clone(), v.clone()),
        ]));
        // All that fails is said at once. After a first failure, what costs a
        // tool call or a model turn is no longer asked: it would be paid for
        // on a result already refused.
        let mut failed: Vec<String> = vec![];
        // What refused it, for a task that learns from refusals.
        let mut refusals: Vec<(&'static str, String)> = vec![];
        self.picking.step = (t.name.clone(), t.def);
        self.picking.path = p.to_string();
        for en in &t.ensures {
            // A task that makes candidates asks its computed checks of each,
            // and its judges of the one that was picked.
            match (self.picking.asked, en) {
                (Asked::Computed | Asked::Again, Ensure::Judge(..)) => continue,
                (Asked::Again, Ensure::Expr(_, src, _))
                    if src.contains(crate::types::WORKED_OUT) =>
                {
                    continue
                }
                (Asked::Judges, Ensure::Expr(..)) => continue,
                _ => {}
            }
            let costly = match en {
                // Looked at once every `ensure` has passed (`unmet`).
                Ensure::Should(..) => continue,
                Ensure::Judge(..) => true,
                Ensure::Expr(e, _, _) => expr::has_check(e),
            };
            if costly && !failed.is_empty() {
                continue;
            }
            self.judge_at = (a.to_string(), n);
            self.last_vote = None;
            if matches!(en, Ensure::Judge(..)) {
                self.judge_inputs = self.task_given(t);
            }
            let (ok, why) = self.verdict(en, agent, &t.name, v);
            self.judge_at = (String::new(), 0);
            self.judge_inputs = Value::Null;
            self.flush_checks(a, p, n);
            for (i, turn) in std::mem::take(&mut self.judge_turns)
                .into_iter()
                .enumerate()
            {
                if let Err(why) = self.account(
                    &format!("{a}:{n}:judge{i}:{}", en.src().len()),
                    &turn["money"],
                ) {
                    failed.push(why);
                }
                self.emit(a, p, "agent.turn", n, turn);
            }
            if let Some(vote) = self.last_vote.take() {
                let mut vote = vote;
                vote["ensure"] = json!(en.src());
                self.emit(a, p, "judge.voted", n, vote);
            }
            let kind = if ok { "ensure.passed" } else { "ensure.failed" };
            let paid = std::mem::take(&mut self.judged);
            let mut line = json!({"ensure": en.src(), "why": why, "credits": paid});
            if !ok {
                // What was refused, so that what comes back again can be
                // read from the journals (`leash learn`, `leash judges`).
                line["output"] = match v {
                    Value::String(s) => Value::String(s.chars().take(2000).collect()),
                    other => Value::String(expr::short(other, 2000)),
                };
                // Refused as too long: kept whole, for the next attempt to
                // shorten rather than write anew.
                if self.bounds_above(t, en) && v.to_string().len() <= 40_000 {
                    line["whole"] = v.clone();
                }
            }
            // Passed because this run was not picked to be judged: said so.
            if std::mem::take(&mut self.picking.skipped) {
                line["sampled"] = json!("skipped");
            }
            self.emit(a, p, kind, n, line);
            if !ok {
                let was = match en {
                    Ensure::Expr(e, _, _) if !expr::has_check(e) => self.measured(e),
                    // A check is not measured again, but its texts can be said.
                    Ensure::Expr(e, _, _) => match self.spelled_out(e) {
                        _ if !self.not_there(en, &why).is_empty() => self.not_there(en, &why),
                        said if said.is_empty() => String::new(),
                        said => format!(" ({})", said.join(", ")),
                    },
                    // What the judges said is wrong, for the agent to put right.
                    Ensure::Judge(..) if !why.is_empty() => format!(" ({why})"),
                    _ => String::new(),
                };
                let words = self.said(en);
                if t.kept.learns.is_some() {
                    let source = if matches!(en, Ensure::Judge(..)) {
                        "judge"
                    } else {
                        "ensure"
                    };
                    let reason = match en {
                        Ensure::Judge(..) if !why.is_empty() => why.clone(),
                        _ => format!("{}{was}{words}", en.src()),
                    };
                    refusals.push((source, reason));
                }
                failed.push(format!("ensure failed: {}{was}{words}", en.src()));
            }
        }
        self.scopes.pop();
        if !refusals.is_empty() {
            self.learn_refused(t, a, p, n, v, &refusals);
        }
        if failed.is_empty() {
            Ok(())
        } else {
            failed.extend(
                worded
                    .iter()
                    .map(|w| format!("and it had better be so: {}{}", w.src, w.why)),
            );
            Err(failed.join("; "))
        }
    }

    /// Whether a tool of the task is offered as things stand: what its
    /// `when` says, and every other tool always.
    fn offered_now(&self, t: &Task, tool: &str) -> Result<bool, String> {
        let Some(s) = t.tools_when.iter().find(|s| s.name == tool) else {
            return Ok(true);
        };
        self.holds_now(t, "tools", s)
    }

    /// The forms of its result a task leaves out as things stand.
    fn left_out(&self, t: &Task) -> Result<Vec<String>, String> {
        let mut out = vec![];
        for s in &t.without {
            if self.holds_now(t, "without", s)? {
                out.push(s.name.clone());
            }
        }
        let forms = crate::narrow::forms(&t.out_type, self.file).unwrap_or_default();
        if !out.is_empty() && forms.iter().all(|n| out.contains(n)) {
            return Err(format!(
                "`without` leaves nothing for `{}` to be: {} are all left out",
                t.out_name,
                out.join(", ")
            ));
        }
        Ok(out)
    }

    fn holds_now(&self, t: &Task, what: &str, s: &crate::ast::Sometimes) -> Result<bool, String> {
        let Some((e, src)) = &s.when else {
            return Ok(true);
        };
        let said = |m| {
            format!(
                "`{what}: [{} when {src}]` of task `{}`: {m}",
                s.name, t.name
            )
        };
        let env = Env {
            file: self.file,
            globals: &self.globals,
            scopes: &self.scopes,
            agents: &self.bound_values,
        };
        match expr::eval(e, &env, &[], &mut crate::host::NoHost).map_err(said)? {
            Value::Bool(yes) => Ok(yes),
            other => Err(said(format!("gave {other}, not true or false"))),
        }
    }

    /// Why a result of the right type is refused for its form: the task
    /// leaves that one out.
    fn is_left_out(&self, t: &Task, v: &Value) -> Option<String> {
        let out = self.left_out(t).ok()?;
        let given = crate::narrow::found(v, &out)?;
        let forms = crate::narrow::forms(&t.out_type, self.file)?;
        let left: Vec<String> = (forms.iter().filter(|n| !out.contains(n)))
            .map(|n| format!("`{n}`"))
            .collect();
        Some(format!(
            "`{}` may not be `{given}` here: it is {}",
            t.out_name,
            match &left[..] {
                [only] => only.clone(),
                all => format!("one of {}", all.join(", ")),
            }
        ))
    }

    /// Why a result does not have the form of the task's type: every field
    /// that is missing or of another type, or a text with nothing in it.
    fn misshapen(&self, t: &Task, v: &Value) -> Option<String> {
        let faults = expr::misfits(v, &t.out_type, self.file);
        if faults.is_empty() {
            return self.is_left_out(t, v).or_else(|| empty_text(t, v));
        }
        Some(format!(
            "`{}` is not {}: {}",
            t.out_name,
            expr::a_type(&t.out_type),
            faults.join("; ")
        ))
    }

    /// What the agent reads when its result does not have its form: what is
    /// wrong, what it handed in, and what it had handed in before, when that
    /// had it. (A model refused for a word in one field handed the rest in
    /// again without the field, and the run ended there.)
    fn form_said(&self, t: &Task, a: &str, why: &str, handed: &Value) -> String {
        let mut said = format!("{FORM} {}.", expr::one_line(why));
        let given = handed.to_string();
        if given.len() <= 8000 {
            said.push_str(&format!("\nYou handed in (as JSON): {given}"));
        }
        if let Some(before) = self.whole_before(t, a) {
            said.push_str(&format!(
                "\nAn earlier attempt of yours had the form (as JSON; it was refused for something else): {before}\nTake from it what is missing here."
            ));
        }
        said.push_str(&format!(
            "\nKeep what you have and put this right alone: hand `{}` in again, whole, with `submit`.",
            t.out_name
        ));
        said
    }

    /// The last result of an earlier attempt of this task that had the form
    /// of its type, as the agent wrote it.
    fn whole_before(&self, t: &Task, a: &str) -> Option<Value> {
        self.journal.with(|j| {
            j.at(a)
                .rev()
                .skip_while(|e| !crate::journal::fell(e))
                .filter(|e| e["kind"] == "agent.turn")
                .flat_map(
                    |e| match as_it_was(e)["data"]["reply"]["calls"].as_array() {
                        Some(calls) => calls.clone(),
                        None => vec![],
                    },
                )
                .filter(|c| c["name"] == "submit")
                .filter_map(|c| {
                    let v = expr::handed_in(&c["args"], &t.out_name, &t.out_type, self.file);
                    let v = nothing_said(t, v);
                    let v = expr::read_as(&v, &t.out_type, self.file).unwrap_or(v);
                    (conform(&v, &t.out_type, self.file).is_ok() && empty_text(t, &v).is_none())
                        .then_some(v)
                })
                .next()
                .filter(|v| v.to_string().len() <= 40_000)
        })
    }

    /// What this result does not meet and is not refused for: the `should`s
    /// of its task, and a text of it that says the task again.
    fn unmet(&mut self, t: &'a Task, agent: Option<&AgentDecl>, v: &Value) -> Vec<Unmet> {
        // What a person wrote is worded as they please.
        let mut out = match agent.and_then(|a| self.own_words(t, Some(a), v)) {
            Some(Own::Wording(w)) => w,
            _ => vec![],
        };
        if !t.ensures.iter().any(Ensure::soft) {
            return out;
        }
        self.scopes.push(HashMap::from([
            (
                crate::types::WORKED_OUT.to_string(),
                Value::String(self.worked.join("\n")),
            ),
            (t.out_name.clone(), v.clone()),
        ]));
        for en in &t.ensures {
            let Ensure::Should(e, src, _) = en else {
                continue;
            };
            let (ok, why) = self.verdict(en, None, "", v);
            if ok {
                continue;
            }
            let was = if why.is_empty() {
                self.measured(e)
            } else {
                format!(" ({why})")
            };
            out.push(Unmet {
                src: src.clone(),
                why: format!("{was}{}", self.said(en)),
                by: self.past(e),
                slight: self.nearly(t, e),
            });
        }
        self.scopes.pop();
        out
    }

    /// Whether a condition holds once each upper bound it sets on a length
    /// is moved by a tenth. A `should note.words <= 2000` met with 2,025 is
    /// not worth asking for again: the whole text is written once more, and
    /// output is the dearest thing a run pays for. (Found with a real model:
    /// a report of 2,025 words was written again to lose 25.)
    fn nearly(&mut self, t: &Task, e: &Expr) -> bool {
        match e {
            Expr::Binary(l, "&&", r) => self.nearly(t, l) && self.nearly(t, r),
            Expr::Binary(..) => {
                let mut ups = vec![];
                self.lengths(t, e, true, &mut ups);
                if let [(of, _, most, under)] = ups[..] {
                    let (Ok(of), Ok(most)) = (self.eval(of), self.eval(most)) else {
                        return false;
                    };
                    let (Some(is), Some(most)) = (of.as_i64(), most.as_i64()) else {
                        return false;
                    };
                    let most = if under { most.saturating_sub(1) } else { most };
                    return is <= most.saturating_add(most.max(0) / 10);
                }
                matches!(self.eval(e), Ok(Value::Bool(true)))
            }
            Expr::Call(o, m, args) if m == "all" => {
                let [Arg::Lambda(x, body)] = args.as_slice() else {
                    return false;
                };
                let Ok(Value::Array(items)) = self.eval(o) else {
                    return false;
                };
                items.into_iter().all(|item| {
                    self.scopes.push(HashMap::from([(x.clone(), item)]));
                    let ok = self.nearly(t, body);
                    self.scopes.pop();
                    ok
                })
            }
            _ => matches!(self.eval(e), Ok(Value::Bool(true))),
        }
    }

    /// By how much a result is past the bounds a condition sets, added up:
    /// 33 for `note.words <= 400` of a note of 433 words. 0 for a condition
    /// that measures nothing.
    fn past(&mut self, e: &Expr) -> i64 {
        match e {
            Expr::Binary(l, "&&", r) => self.past(l).saturating_add(self.past(r)),
            Expr::Binary(l, op, r) => {
                let (Ok(l), Ok(r)) = (self.eval(l), self.eval(r)) else {
                    return 0;
                };
                let (Some(l), Some(r)) = (l.as_i64(), r.as_i64()) else {
                    return 0;
                };
                match *op {
                    "<=" => l.saturating_sub(r).max(0),
                    "<" => l.saturating_sub(r).saturating_add(1).max(0),
                    ">=" => r.saturating_sub(l).max(0),
                    ">" => r.saturating_sub(l).saturating_add(1).max(0),
                    _ => 0,
                }
            }
            Expr::Call(o, m, args) if m == "all" => {
                let [Arg::Lambda(x, body)] = args.as_slice() else {
                    return 0;
                };
                let Ok(Value::Array(items)) = self.eval(o) else {
                    return 0;
                };
                let mut sum = 0i64;
                for item in items {
                    self.scopes.push(HashMap::from([(x.clone(), item)]));
                    sum = sum.saturating_add(self.past(body));
                    self.scopes.pop();
                }
                sum
            }
            _ => 0,
        }
    }

    /// The upper bounds a check sets on the length of a text: what is
    /// measured (`note.words`), its unit, the bound, and whether that is
    /// `<`. The length of a list (`tags.len <= 5`) is not one.
    fn lengths<'e>(
        &self,
        t: &Task,
        e: &'e Expr,
        ups: bool,
        out: &mut Vec<(&'e Expr, &'static str, &'e Expr, bool)>,
    ) {
        match e {
            Expr::Binary(l, "&&", r) => {
                self.lengths(t, l, ups, out);
                self.lengths(t, r, ups, out);
            }
            Expr::Binary(l, op, r)
                if (ups && matches!(*op, "<=" | "<")) || (!ups && matches!(*op, ">=" | ">")) =>
            {
                let Expr::Field(of, f) = &**l else { return };
                let unit = match f.as_str() {
                    "words" => "words",
                    "len" if self.is_text(t, of) => "characters",
                    _ => return,
                };
                out.push((l, unit, r, matches!(*op, "<" | ">")));
            }
            Expr::Call(_, m, args) if m == "all" => {
                if let [Arg::Lambda(_, body)] = args.as_slice() {
                    self.lengths(t, body, ups, out);
                }
            }
            _ => {}
        }
    }

    /// Whether this is a text of the task's result: the result, or a field
    /// of it whose type says so.
    fn is_text(&self, t: &Task, e: &Expr) -> bool {
        fn of(file: &File, t: &Task, e: &Expr) -> Option<Type> {
            match e {
                Expr::Var(v) if *v == t.out_name => Some(t.out_type.clone()),
                Expr::Field(o, f) => match of(file, t, o)? {
                    Type::Named(n) => file
                        .type_decl(&n)?
                        .fields
                        .iter()
                        .find(|(name, _)| name == f)
                        .map(|(_, ty)| ty.clone()),
                    _ => None,
                },
                _ => None,
            }
        }
        of(self.file, t, e).is_some_and(|t| *self.file.under(&t) == Type::Text)
    }

    /// Whether what a failed check says is that a text is too long.
    fn bounds_above(&self, t: &Task, en: &Ensure) -> bool {
        let Ensure::Expr(e, _, _) = en else {
            return false;
        };
        let mut ups = vec![];
        self.lengths(t, e, true, &mut ups);
        !ups.is_empty()
    }

    /// ` (write about 320 words)`: the length to write for a bound of 400. A
    /// model does not count as it writes: told the bound alone it lands on
    /// both sides of it. Nothing for a bound too short to miss by counting.
    /// `same` is made false by a bound that is the item's own.
    fn aim(&mut self, t: &Task, en: &Ensure, same: &mut bool) -> String {
        let (Ensure::Expr(e, _, _) | Ensure::Should(e, _, _)) = en else {
            return String::new();
        };
        let mut ups = vec![];
        self.lengths(t, e, true, &mut ups);
        let mut said: Vec<String> = vec![];
        for (of, unit, most, under) in ups {
            let Ok(Some(n)) = self.eval(most).map(|v| v.as_i64()) else {
                continue;
            };
            let n = if under { n - 1 } else { n };
            if n < if unit == "words" { 30 } else { 100 } {
                continue;
            }
            // A least length of the same text: the aim stays above it.
            let mut lows = vec![];
            for other in &t.ensures {
                if let Ensure::Expr(x, _, _) | Ensure::Should(x, _, _) = other {
                    self.lengths(t, x, false, &mut lows);
                }
            }
            let key = format!("{of:?}");
            let least = lows
                .iter()
                .filter(|(o, ..)| format!("{o:?}") == key)
                .filter_map(|(_, _, r, _)| self.eval(r).ok()?.as_i64())
                .max()
                .unwrap_or(0);
            // A bound that large is there to stop a text that runs away: said
            // as a length to write, it would be written up to.
            let cap = if unit == "words" { 1_000 } else { 6_000 };
            if least >= n || (least == 0 && n > cap) {
                continue;
            }
            let mut goal = (n * 4 / 5).max((least + n) / 2);
            if goal >= 50 && goal / 10 * 10 > least {
                goal = goal / 10 * 10;
            }
            // (A least length it was worked out with is part of it.)
            let bounds = lows
                .iter()
                .filter(|(o, ..)| format!("{o:?}") == key)
                .map(|(_, _, r, _)| *r)
                .chain([most]);
            for b in bounds {
                *same &= matches!(b, Expr::Lit(_)) || self.same_for_items(b);
            }
            let one = format!("write about {goal} {unit}");
            if !said.contains(&one) {
                said.push(one);
            }
        }
        if said.is_empty() {
            String::new()
        } else {
            format!(" ({})", said.join(", "))
        }
    }

    /// What the last failed attempt handed in, when it was refused as too
    /// long: kept with its refusal, so an attempt played again reads the same.
    fn refused_as_long(&self, a: &str, agent: &str) -> Option<Value> {
        self.journal.with(|j| {
            let ended = |e: &Value| crate::journal::ended(e, agent);
            j.at(a)
                .rev()
                .skip_while(|e| !ended(e))
                .skip(1)
                .take_while(|e| !ended(e))
                .find(|e| e["kind"] == "ensure.failed" && !e["data"]["whole"].is_null())
                .map(|e| as_it_was(e)["data"]["whole"].clone())
        })
    }

    /// What of a result is the task itself said again: a text of it is the
    /// goal, a check, what the agent is told, the place the engine left for
    /// it (`<text>`), or its own name. Seen with models under a billion
    /// weights, and with larger ones on a bad day, so no program has to
    /// write a check for it.
    ///
    /// Two of these are refused wherever they stand, for what would go out
    /// with them: a place left to fill in, and what the agent is told. The
    /// others are refused when they are all there is. In one text beside
    /// others that are a result ("I read the whole pipeline with one ...",
    /// in a side note), or before an answer, they are a matter of wording:
    /// asked about once more, as a `should` is, and kept.
    fn own_words(&mut self, t: &'a Task, agent: Option<&AgentDecl>, v: &Value) -> Option<Own> {
        // Sent the program's words and nothing else (`prompt:`), it may well
        // be asked to say one of them: what it answers is the result.
        if t.exact && v.is_string() {
            return None;
        }
        let mut found = vec![];
        expr::texts(v, &t.out_type, self.file, &mut vec![], &mut found);
        if found.is_empty() {
            return None;
        }
        let mut own: Vec<(String, &str)> = vec![];
        // A goal that is only a value (`goal: "{text}"`) is what the task
        // reads, and a task may have to give that back.
        // A goal kept in a file (`goal: brief(ticket)`) is worded by the
        // file: the words are the program's all the same.
        let said: &[Part] = match t.goal.as_slice() {
            [Part::Expr(Expr::Rule(name, _))] => {
                match self.file.fns.iter().find(|f| &f.name == name) {
                    Some(f) if f.body.lets.is_empty() => match &f.body.value {
                        Expr::Str(parts) => parts,
                        _ => &t.goal,
                    },
                    _ => &t.goal,
                }
            }
            _ => &t.goal,
        };
        let worded = said
            .iter()
            .any(|p| matches!(p, Part::Lit(l) if l.chars().any(char::is_alphabetic)));
        // Word for word, and of some length: `goal: "Welcome {name}"` is
        // an order, and "Welcome, Ana!" its result.
        let close = |s: &str| {
            s.trim()
                .trim_matches(['"', '\'', '`'])
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase()
        };
        let goal = if worded {
            self.goal_words(t)
        } else {
            String::new()
        };
        let in_goal: std::collections::HashSet<String> =
            expr::bare(&goal).split(' ').map(str::to_string).collect();
        let goal = close(&goal);
        let goal = Some(goal).filter(|g| g.split(' ').count() >= 4);
        // A model that says its task again begins as the task begins: the
        // first six words the program wrote there, found in a result, are
        // the task and not its answer. (Seen for real: "One sentence on
        // what is left to do in these programs: ['main.leash']", which a
        // judge of the same size then called a summary.)
        let opening = match said.first() {
            Some(Part::Lit(l)) => {
                let words: Vec<String> = expr::bare(l).split(' ').map(str::to_string).collect();
                Some(words)
                    .filter(|w| w.len() >= 6)
                    .map(|w| format!(" {} ", w[..6].join(" ")))
            }
            _ => None,
        };
        for en in &t.ensures {
            own.push((expr::bare(&en.src()), "one of its checks"));
            let words = self.said_before(en, &t.out_name);
            own.push((expr::bare(&words), "one of its checks"));
        }
        let checks = own.len();
        for told in agent.iter().flat_map(|a| a.system.iter()) {
            own.push((expr::bare(told), "what its agent is told"));
        }
        if let Some(told) = &t.system {
            let told = self.render(told);
            own.push((expr::bare(&told), "what its agent is told"));
        }
        own.push(("what you can read".into(), "the engine's own words"));
        // Nothing but texts, and each of them the task said again: there is
        // no result here.
        let mut whole_said: Option<String> = None;
        let mut only = leaves(v) == found.len();
        let mut wording: Vec<Unmet> = vec![];
        for (at, text) in found {
            if text.trim().is_empty() {
                continue;
            }
            let name = match at.last() {
                Some(last) if last.parse::<usize>().is_err() => last.clone(),
                _ => t.out_name.clone(),
            };
            let shown = std::iter::once(t.out_name.clone())
                .chain(at.iter().cloned())
                .collect::<Vec<_>>()
                .join(".");
            if goal.as_ref().is_some_and(|g| *g == close(&text)) {
                whole_said.get_or_insert(format!(
                    "`{shown}` is its goal said again, not a result: write the result itself"
                ));
                wording.push(echo(&shown, "its goal", &text));
                continue;
            }
            let said = expr::bare(&text);
            if let Some(o) = opening
                .as_ref()
                .filter(|o| format!(" {said} ").contains(*o))
            {
                if said.split(' ').all(|w| in_goal.contains(w)) {
                    whole_said.get_or_insert(format!(
                        "`{shown}` says its goal again (\"{}...\"), not a result: write the result itself",
                        o.trim()
                    ));
                } else {
                    only = false;
                }
                wording.push(echo(&shown, "its goal", o.trim()));
                continue;
            }
            // One word may be a result and a check at once (`"yes"`): a
            // text of several is not there by chance.
            let several = said.contains(' ');
            if let Some(k) = own.iter().position(|(o, _)| several && *o == said) {
                let what = own[k].1;
                let m = format!(
                    "`{shown}` is {what} said again, not a result: write the result itself"
                );
                // What an agent is told does not go out as its work.
                if k >= checks {
                    return Some(Own::Refused(m));
                }
                whole_said.get_or_insert(m);
                wording.push(echo(&shown, what, &text));
                continue;
            }
            let whole = text.trim();
            let inside = whole
                .strip_prefix('<')
                .and_then(|x| x.strip_suffix('>'))
                .filter(|x| !x.contains(['<', '>']));
            if let Some(inside) = inside {
                let inside = expr::bare(inside);
                let places = ["text", "value", "number", "whole number", "true or false"];
                let names = [expr::bare(&name), expr::bare(&t.out_name)];
                if places.contains(&inside.as_str())
                    || inside.split(' ').any(|w| names.iter().any(|n| n == w))
                {
                    return Some(Own::Refused(format!(
                        "`{shown}` is a place left to fill in (`{whole}`), not a result: write the result itself"
                    )));
                }
            }
            // One word may be the answer (`approved`, answered "Approved."):
            // the name is said where it stands as the program writes it.
            let its = said.contains(' ') || text.trim().trim_matches(['"', '`']) == name;
            if said == expr::bare(&name) && !said.is_empty() && its {
                whole_said.get_or_insert(format!(
                    "`{shown}` is its own name (\"{}\"), not a result: write the result itself",
                    text.trim()
                ));
                // One of many of a list may well be the name of its kind
                // (the criterion "name"): not asked about again.
                if at.iter().all(|x| x.parse::<usize>().is_err()) {
                    wording.push(echo(&shown, "its own name", &text));
                }
                continue;
            }
            only = false;
        }
        match whole_said {
            Some(m) if only => Some(Own::Refused(m)),
            _ if wording.is_empty() => None,
            _ => Some(Own::Wording(wording)),
        }
    }

    /// In a test, once a task's result has passed: wrong results made from
    /// it, each played against the task's checks. One that passes is a
    /// hole in the checks, and the test's report says so. What a model does
    /// wrong most often can be made without one: it gives back what it
    /// read, answers beside the point, stops after a word, or never stops.
    fn find_holes(
        &mut self,
        t: &'a Task,
        agent: Option<&AgentDecl>,
        v: &Value,
        inputs: &Value,
        p: &str,
    ) {
        let Some(holes) = self.holes.clone() else {
            return;
        };
        // A model that hears, speaks or draws does not answer beside the
        // point: what it gets wrong is not made up this way.
        if agent.is_some_and(|a| a.does.is_some()) {
            return;
        }
        let mut found = vec![];
        expr::texts(v, &t.out_type, self.file, &mut vec![], &mut found);
        // What the task read, text by text, by the name it has there.
        let mut read: Vec<(String, String)> = vec![];
        fn gather(v: &Value, at: &str, out: &mut Vec<(String, String)>) {
            match v {
                Value::String(s) if !s.trim().is_empty() => out.push((at.to_string(), s.clone())),
                Value::Array(items) => {
                    for (i, it) in items.iter().enumerate() {
                        gather(it, &format!("{at}[{i}]"), out);
                    }
                }
                Value::Object(m) => {
                    for (k, x) in m {
                        let at = if at.is_empty() {
                            k.clone()
                        } else {
                            format!("{at}.{k}")
                        };
                        gather(x, &at, out);
                    }
                }
                _ => {}
            }
        }
        gather(inputs, "", &mut read);
        let judged = t.ensures.iter().any(|en| match en {
            Ensure::Judge(..) => true,
            Ensure::Expr(e, _, _) => expr::has_check(e),
            Ensure::Should(..) => false,
        });
        // One place for every item of a list and every round of a loop:
        // `outline.parts[].title`, `main/read[]`.
        let p = &{
            let mut said = String::new();
            let mut inside = false;
            for c in p.chars() {
                match c {
                    '[' => {
                        inside = true;
                        said.push_str("[]");
                    }
                    ']' => inside = false,
                    c if !inside => said.push(c),
                    _ => {}
                }
            }
            said
        };
        for (at, text) in found {
            let mut shown = t.out_name.clone();
            for step in &at {
                if step.parse::<usize>().is_ok() {
                    shown.push_str("[]");
                } else {
                    shown.push('.');
                    shown.push_str(step);
                }
            }
            let was = expr::bare(&text);
            let mut wrong: Vec<(&'static str, String, String)> = vec![];
            for (name, given) in &read {
                if expr::bare(given) != was && given.len() <= 4000 {
                    wrong.push((
                        "given back",
                        format!("its input `{name}` given back"),
                        given.clone(),
                    ));
                }
            }
            wrong.push((
                "beside",
                "an answer beside the point".into(),
                "I'm sorry, I can't help with that.".into(),
            ));
            let words: Vec<&str> = text.split_whitespace().collect();
            if words.len() >= 4 {
                wrong.push((
                    "one word",
                    "its first word alone".into(),
                    words[0].to_string(),
                ));
            }
            // Long past any length a check could mean: a thousand words.
            let times = (1000 / words.len().max(1)).max(20);
            wrong.push((
                "twenty",
                "the same said over and over, a thousand words long".into(),
                vec![text.trim(); times].join(" "),
            ));
            for (kind, what, put) in wrong {
                // One hole a kind: the first input that gets through says
                // it for the others, and the first test for the next.
                let known = |all: &[Hole]| {
                    all.iter()
                        .any(|h| h.path == *p && h.text == shown && h.kind == kind)
                };
                if known(&holes.lock().unwrap()) {
                    continue;
                }
                let made = expr::with_text(v, &at, &put);
                // A `fix` that cuts a text to its length has bounded it.
                if kind == "twenty" {
                    let cut = self.fix_quietly(t, made.clone());
                    if cut.to_string().len() * 2 < made.to_string().len() {
                        continue;
                    }
                }
                if self.would_slip(t, agent, &made) {
                    // What its judges would be asked about it: for
                    // `leash test --holes ask`, which asks them for real.
                    let made = self.fix_quietly(t, made);
                    self.scopes
                        .push(HashMap::from([(t.out_name.clone(), made.clone())]));
                    let mut judges: Vec<String> = vec![];
                    let mut judge_by: Vec<(Vec<AgentDecl>, usize)> = vec![];
                    for en in &t.ensures {
                        let Ensure::Judge(parts, _, by, _) = en else {
                            continue;
                        };
                        // A rubric is one question for each criterion.
                        let asked: Vec<String> = match by.as_ref().and_then(|b| b.rubric.as_ref()) {
                            Some(r) => self
                                .file
                                .rubric(r)
                                .map(|r| r.criteria.iter().map(|c| c.text.clone()).collect())
                                .unwrap_or_default(),
                            None => vec![self.render(parts)],
                        };
                        let named: Vec<AgentDecl> = match by {
                            Some(b) if !b.agents.is_empty() => b
                                .agents
                                .iter()
                                .filter_map(|r| self.bind_agent(r).ok().map(|x| x.agent.clone()))
                                .collect(),
                            _ => agent.cloned().into_iter().collect(),
                        };
                        let need = by
                            .as_ref()
                            .filter(|b| !b.agents.is_empty())
                            .map(|b| b.needed())
                            .unwrap_or(1);
                        for q in asked {
                            judges.push(q);
                            judge_by.push((named.clone(), need));
                        }
                    }
                    self.scopes.pop();
                    let checked = t
                        .ensures
                        .iter()
                        .any(|en| matches!(en, Ensure::Expr(e, _, _) if expr::has_check(e)));
                    holes.lock().unwrap().push(Hole {
                        path: p.clone(),
                        text: shown.clone(),
                        kind,
                        what,
                        shown: expr::short(&Value::String(put), 48),
                        judged,
                        task: t.name.clone(),
                        agent: agent.cloned(),
                        judges,
                        judge_by,
                        checked,
                        made,
                        good: v.clone(),
                    });
                }
            }
        }
    }

    /// The texts of a result that no check of its task read: each would
    /// have been taken as well had it been an answer beside the point, and
    /// as well a thousand words long. Played with no model, on the result
    /// a real run accepted. A task with a `judge` or a `check` had a model
    /// or a tool read its result; one a person wrote was written by them;
    /// one that says `unchecked: ok` means it.
    fn unchecked(&mut self, t: &'a Task, agent: Option<&AgentDecl>, v: &Value) -> Vec<String> {
        let Some(agent) = agent else {
            return vec![];
        };
        if t.unchecked_ok || agent.does.is_some() {
            return vec![];
        }
        if t.ensures.iter().any(|en| match en {
            Ensure::Judge(..) => true,
            Ensure::Expr(e, _, _) => expr::has_check(e),
            Ensure::Should(..) => false,
        }) {
            return vec![];
        }
        let mut found = vec![];
        expr::texts(v, &t.out_type, self.file, &mut vec![], &mut found);
        let mut out: Vec<String> = vec![];
        for (at, text) in found {
            let mut shown = t.out_name.clone();
            for step in &at {
                if step.parse::<usize>().is_ok() {
                    shown.push_str("[]");
                } else {
                    shown.push('.');
                    shown.push_str(step);
                }
            }
            // One item of a list says it for the others.
            if out.contains(&shown) {
                continue;
            }
            let beside = expr::with_text(v, &at, "I'm sorry, I can't help with that.");
            if !self.would_slip(t, Some(agent), &beside) {
                continue;
            }
            let words = text.split_whitespace().count().max(1);
            let times = if words > 2000 {
                3
            } else {
                (1000 / words).max(20)
            };
            let long = expr::with_text(v, &at, &vec![text.trim(); times].join(" "));
            // A `fix` that cuts a text to its length has bounded it.
            let cut = self.fix_quietly(t, long.clone());
            if cut.to_string().len() * 2 < long.to_string().len() {
                continue;
            }
            if self.would_slip(t, Some(agent), &long) {
                out.push(shown);
            }
        }
        out
    }

    /// Whether a made-up result gets past everything that can be played
    /// with no model and no tool: its type, the engine's own refusals, the
    /// task's `fix` and every check that is a computation. A `should` counts:
    /// what it does not hold for is asked about again and said, not passed
    /// over.
    fn would_slip(&mut self, t: &'a Task, agent: Option<&AgentDecl>, v: &Value) -> bool {
        let v = &self.fix_quietly(t, v.clone());
        if conform(v, &t.out_type, self.file).is_err() {
            return false;
        }
        if !t.allow_empty && v.as_str().is_some_and(|s| s.trim().is_empty()) {
            return false;
        }
        if self.own_words(t, agent, v).is_some() {
            return false;
        }
        self.scopes
            .push(HashMap::from([(t.out_name.clone(), v.clone())]));
        let ok = t.ensures.iter().all(|en| match en {
            Ensure::Expr(e, _, _) | Ensure::Should(e, _, _) if !expr::has_check(e) => {
                matches!(self.eval(e), Ok(Value::Bool(true)))
            }
            _ => true,
        });
        self.scopes.pop();
        ok
    }

    /// The result a model wrote out as its answer, without calling `submit`:
    /// for a task whose result is a text, or a record of one text. Looked at
    /// quietly, and taken only where nothing speaks against it, since a
    /// remark on the work must not become the result: the text is long and
    /// is not framed as something said to the engine (`finished_text`), the
    /// task said again is nowhere in it, and every `ensure` holds. A check
    /// that only a model can answer is not asked here: were its answer no,
    /// an attempt would be lost for what may never have been handed in.
    fn written_out(&mut self, t: &'a Task, agent: &AgentDecl, said: &str) -> Option<Value> {
        let field = self.a_text(&t.out_type)?;
        let text = finished_text(said, &t.out_name)?;
        let v = match field {
            Some(f) => json!({f: text}),
            None => Value::from(text),
        };
        // Judged as it would be handed in: after the task's `fix`.
        let fixed = self.fix_quietly(t, v.clone());
        if conform(&fixed, &t.out_type, self.file).is_err()
            || self.own_words(t, Some(agent), &fixed).is_some()
        {
            return None;
        }
        self.scopes.push(HashMap::from([
            (
                crate::types::WORKED_OUT.to_string(),
                Value::String(self.worked.join("\n")),
            ),
            (t.out_name.clone(), fixed),
        ]));
        let ok = t.ensures.iter().all(|en| match en {
            // Refuses nothing: asked about once more, as of any result.
            Ensure::Should(..) => true,
            Ensure::Expr(e, _, _) if !expr::has_check(e) => {
                matches!(self.eval(e), Ok(Value::Bool(true)))
            }
            _ => false,
        });
        self.scopes.pop();
        ok.then_some(v)
    }

    /// Whether a type is a text (`Some(None)`), or a record of one text and
    /// the name of its field.
    fn a_text(&self, t: &Type) -> Option<Option<String>> {
        match self.file.under(t) {
            Type::Text => Some(None),
            Type::Named(n) => match self.file.type_decl(n)?.fields.as_slice() {
                [(name, Type::Text)] => Some(Some(name.clone())),
                _ => None,
            },
            _ => None,
        }
    }

    /// An answer that is, whole, the JSON of the task's record or list, with
    /// no call to hand it in: nobody writes one of the very type by accident.
    fn as_its_json(&self, t: &Task, said: &str) -> Option<Value> {
        let v = whole_json(said).filter(|v| v.is_object() || v.is_array())?;
        let full = |v: Value| expr::whole(v, &t.out_type, self.file);
        let fits = |v: &Value| conform(&full(v.clone()), &t.out_type, self.file).is_ok();
        // Under its name, or bare. What fits anything says nothing of what
        // it is, and nor does an empty one.
        if holds_anything(&t.out_type) {
            return None;
        }
        let named = v.as_object().filter(|o| o.len() == 1);
        let named = named.and_then(|o| o.get(&t.out_name)).cloned();
        let empty = |v: &Value| *v == json!({}) || *v == json!([]);
        named
            .into_iter()
            .chain([v])
            .find(|v| (v.is_object() || v.is_array()) && !empty(v) && fits(v))
            .map(full)
    }

    /// What an agent wrote where it had been told that it hands its result
    /// in so: the result, if it is of the type at all. Held to every check
    /// then, as one handed in with `submit`.
    fn in_place_of_submit(&self, t: &Task, said: &str) -> Option<Value> {
        let text = said.trim();
        // A call written out in words, or one that is only announced.
        if text.is_empty()
            || ["<invoke", "<parameter", "`submit`"]
                .iter()
                .any(|x| text.contains(x))
        {
            return None;
        }
        let json = whole_json(text);
        let named = json
            .as_ref()
            .and_then(Value::as_object)
            .filter(|o| o.len() == 1)
            .and_then(|o| o.get(&t.out_name))
            .cloned();
        let as_text = match self.a_text(&t.out_type) {
            Some(Some(field)) => json!({field: text}),
            _ => Value::from(text),
        };
        [named, json, Some(as_text)]
            .into_iter()
            .flatten()
            .map(|v| expr::whole(v, &t.out_type, self.file))
            .find(|v| conform(v, &t.out_type, self.file).is_ok())
    }

    /// Whether `v`, handed in, would be the task's result: its type, and
    /// every check, which for a task that takes its answer from a tool cost
    /// nothing (the compiler sees to it). Nothing is written down.
    fn would_pass(&mut self, t: &'a Task, v: &Value) -> bool {
        // Judged as it would be handed in: with the defaults of its type,
        // and after the task's `fix`.
        let v = &self.fix_quietly(t, expr::whole(v.clone(), &t.out_type, self.file));
        if conform(v, &t.out_type, self.file).is_err() {
            return false;
        }
        if !t.allow_empty && v.as_str().is_some_and(|s| s.trim().is_empty()) {
            return false;
        }
        self.scopes
            .push(HashMap::from([(t.out_name.clone(), v.clone())]));
        let ok = t.ensures.iter().all(|en| match en {
            Ensure::Expr(e, _, _) | Ensure::Should(e, _, _) if !expr::has_check(e) => {
                matches!(self.eval(e), Ok(Value::Bool(true)))
            }
            _ => false,
        });
        self.scopes.pop();
        ok
    }

    #[allow(clippy::too_many_arguments)]
    fn finish(
        &mut self,
        t: &'a Task,
        a: &str,
        p: &str,
        v: Value,
        attempt: u32,
        cost: i64,
        by: &str,
        agent: Option<&AgentDecl>,
        level: Autonomy,
    ) -> R<()> {
        // What no check of the task read is written with its result: the
        // run says it at its end.
        let unread = self.unchecked(t, agent, &v);
        // What it was kept without: said on the record, one line for each.
        let unmet = self.unmet(t, agent, &v);
        for u in &unmet {
            self.emit(
                a,
                p,
                "should.unmet",
                attempt,
                if u.slight {
                    // Why it was not asked for again.
                    json!({"should": u.src, "why": u.why, "slight": true})
                } else {
                    json!({"should": u.src, "why": u.why})
                },
            );
        }
        // What the task proposes to write to memory, worked out now from
        // its result, and written once its line is on the record.
        let remembers = match self.kept_proposals(t, a, &v, by) {
            Ok(r) => r,
            Err(m) => return self.task_failed(a, p, &m),
        };
        // The task got there: what was said about its trouble is settled,
        // and says nothing of a failure that may come later. (A review found
        // that after an answered failure question, a later failure of
        // something else was told to nobody.)
        self.told.store(false, Ordering::SeqCst);
        let mut done = if unread.is_empty() {
            json!({"output": v, "attempt": attempt, "by": by, "cost": cost, "def": t.def})
        } else {
            json!({"output": v, "attempt": attempt, "by": by, "cost": cost, "def": t.def, "unchecked": unread})
        };
        if !unmet.is_empty() {
            done["unmet"] = json!(unmet.iter().map(|u| u.src.clone()).collect::<Vec<_>>());
        }
        if !remembers.is_empty() {
            done["remembers"] = Value::Array(remembers.clone());
        }
        if self.emit_new(a, p, "task.done", attempt, done) {
            self.count_task(a, p, true);
        }
        self.bind(&t.out_name, v);
        self.kept_apply(a, p, &remembers)?;
        self.task_over(t, a, p, level);
        Ok(())
    }

    /// What is done once the result of a task is written, and what it
    /// proposed to write.
    fn task_over(&mut self, t: &'a Task, a: &str, p: &str, level: Autonomy) {
        self.around(false, Target::Task, a, p);
        if level == Autonomy::Notify {
            let label = t.label.clone().unwrap_or_else(|| t.name.clone());
            self.note_deciders(a, p, &format!("\"{label}\" is done"));
        }
    }

    /// The same, for a task that this run finds done.
    fn after_task(&mut self, t: &'a Task, a: &str, p: &str) {
        let Some(e) = self.journal.done_event(a) else {
            return;
        };
        let level = t.autonomy.unwrap_or(*self.autonomy.last().unwrap());
        match e["data"]["skipped"].is_null() {
            true => self.task_over(t, a, p, level),
            false => self.around(false, Target::Task, a, p),
        }
    }

    /// Whether the policy in force for the task being played has a section
    /// for this failure.
    fn sectioned(&mut self, f: &Failure, turns: i64) -> Result<bool, Fault> {
        let levels = self.levels.clone();
        let mut data = f.data();
        data["reason"] = json!(f.reason);
        match self.in_charge(&levels, &data) {
            Ok(c) => Ok(c.is_some()),
            Err(Stop::Failed(why)) => Err(Fault::Attempt(why, turns)),
            Err(_) => Err(Fault::Cancelled),
        }
    }

    /// What is written for a failure: the section of the nearest level that
    /// takes it, unless a nearer level has a plain `on fail`, which then
    /// does. None when the plain policy plays.
    fn in_charge<'l>(&mut self, levels: &[Level<'l>], f: &Value) -> R<Option<Charge<'l>>> {
        let kind = f["kind"].as_str().and_then(FailKind::parse);
        let kind = kind.unwrap_or(FailKind::Other);
        for (nth, l) in levels.iter().enumerate() {
            let reason = f["reason"].as_str().unwrap_or("");
            let kind = match f["resting"] == true {
                true => kind,
                false => failure::read_as(l.acts, kind, reason),
            };
            for (i, sect) in failure::candidates(l.acts, kind) {
                if let Some(w) = sect.when {
                    if !self.applies(w, f)? {
                        continue;
                    }
                }
                return Ok(Some(Charge {
                    acts: sect.acts,
                    agent_owned: l.agent_owned,
                    kind,
                    at: (nth, i),
                    chosen: sect.when.is_some(),
                }));
            }
            if plain_level(Some(l.acts)).is_some() {
                return Ok(None);
            }
        }
        Ok(None)
    }

    /// Whether the condition of a section holds for a failure.
    fn applies(&mut self, w: &crate::ast::Only, f: &Value) -> R<bool> {
        let said = failure_values(f, f["reason"].as_str().unwrap_or(""));
        let said = said.into_iter().map(|(n, v)| (n.to_string(), v)).collect();
        // Under the program's own names, which win.
        self.scopes.insert(0, said);
        let held = self.eval(&w.cond);
        self.scopes.remove(0);
        match held {
            Ok(v) => Ok(v == Value::Bool(true)),
            Err(why) => Err(Stop::Failed(format!("`on fail ... when {}`: {why}", w.src))),
        }
    }

    /// How a section's retries read for this failure, with the times worked
    /// out that are not written out.
    fn retries(&mut self, sect: &[Action], f: &Value) -> R<failure::Retries> {
        if sect.iter().all(|a| a.pauses().is_empty()) {
            return Ok(failure::retries(sect));
        }
        let said = failure_values(f, f["reason"].as_str().unwrap_or(""));
        let said = said.into_iter().map(|(n, v)| (n.to_string(), v)).collect();
        self.scopes.insert(0, said);
        let takes = "a try is waited for up to 10 years (3650d)";
        let long = |p: &crate::ast::Pause| {
            let most = crate::ast::PARKED_MS as u64;
            let (ms, _) = self.lasts(&p.how, &p.said, "on fail", most, takes)?;
            Ok(Some(ms))
        };
        let r = failure::retries_by(sect, long);
        self.scopes.remove(0);
        r
    }

    /// `on fail { ... skip }`: the run goes on without the task, and what it
    /// would have made is `none`.
    fn task_skipped(&mut self, t: &'a Task, a: &str, p: &str, tries: u32, why: &str) -> R<()> {
        let done = json!({"output": Value::Null, "attempt": tries, "by": "nobody", "cost": 0,
            "def": t.def, "skipped": why});
        if self.emit_new(a, p, "task.done", tries, done) {
            self.count_task(a, p, false);
        }
        self.bind(&t.out_name, Value::Null);
        self.around(false, Target::Task, a, p);
        Ok(())
    }

    fn task_failed_as(&mut self, a: &str, p: &str, reason: &str, kind: FailKind) -> R<()> {
        let d = json!({"reason": reason, "kind": kind.name()});
        if self.emit_new(a, p, "task.failed", 0, d) {
            self.count_task(a, p, false);
        }
        Err(Stop::Failed(format!("{p}: {reason}")))
    }

    fn task_failed(&mut self, a: &str, p: &str, reason: &str) -> R<()> {
        if self.emit_new(a, p, "task.failed", 0, json!({"reason": reason})) {
            self.count_task(a, p, false);
        }
        Err(Stop::Failed(format!("{p}: {reason}")))
    }

    /// `emit`, and what a `watch` does for each item: tells the signal to
    /// whoever may take it. It is kept in the inbox for the runs that wait
    /// for it (under an id made from this step, so a step played again leaves
    /// it once); each workflow that listens begins a run of its own, as the
    /// role it listens as, unless its `skip` says this signal is not worth
    /// one, or it gathers signals (its runs are begun later, from the inbox).
    fn send_signal(
        &mut self,
        a: &str,
        p: &str,
        name: &str,
        (v, given, about): Spoken,
        def: Option<u32>,
    ) -> R<()> {
        if self.journal.recorded(a, "signal.emitted", 0).is_some() {
            return Ok(());
        }
        let v = self.sayable(name, v)?;
        let place: String = a
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        // Which run each finds alive is settled with its arrival.
        let turns = match self.folder() {
            Some(dir) => self
                .engines(crate::others::turns_of(self.file, name, &v, &dir))
                .map_err(|m| Stop::Failed(format!("`emit {name}`: {m}")))?,
            None => vec![],
        };
        let own = format!("{}-{place}", self.run_id);
        let id = given.clone().unwrap_or(own);
        let mut sig =
            crate::inbox::signal_for(self.file, name, &v, &id, &self.run_id, self.clock())
                .map_err(|m| Stop::Failed(format!("`emit {name}`: {m}")))?;
        sig.about = about;
        if crate::attributes::hands_on(self.file) {
            let its = sig.about.id.as_deref().unwrap_or(&id);
            sig.about.trail = self.trail_of(name, its);
        }
        let mut data = json!({"signal": name, "value": v, "def": def});
        sig.about.write(&mut data);
        if let Some(id) = &given {
            data["id"] = json!(id);
        }
        // Whoever sends it on reads it in the record: told once it is there,
        // or once the step has failed.
        let mut _told = None;
        if let Some(inbox) = self.inbox.clone() {
            self.journal.settle();
            let put = inbox.put(&sig).inspect_err(|m| self.journal.cut_off(m));
            let fresh = put.map_err(|m| Stop::Failed(format!("`emit {name}`: {m}")))?;
            // Another run said it already, by the id it has here: it is one
            // event, and what it began or woke is as it was.
            let said = |s: crate::inbox::Signal| s.by != self.run_id;
            if !fresh && given.is_some() && inbox.kept(&id).is_some_and(said) {
                data["duplicate"] = json!(true);
                for k in ["begun", "skipped", "gathered"] {
                    data[k] = json!([]);
                }
                self.emit(a, p, "signal.emitted", 0, data);
                return Ok(());
            }
            if fresh {
                _told = self.on_signal.clone().map(|f| Tells(f, sig.clone()));
            }
        }
        // One that is past already is for nobody.
        let late = sig.gone(self.clock());
        let (mut begun, mut skipped, mut gathered) = (vec![], vec![], vec![]);
        let (mut lives, mut ready, mut refused) = (vec![], vec![], vec![]);
        // A workflow that cannot take this signal keeps no other from it.
        let mut refuse = |w: &Workflow, why: String| {
            eprintln!("leash: signal `{name}`: `{}` does not begin: {why}", w.name);
            refused.push(json!({"workflow": w.name, "why": why}));
        };
        for (w, listen) in self.file.listeners(name) {
            if late {
                break;
            }
            if let Some((bound, cond, src)) = &listen.skip {
                match crate::events::skips(self.file, bound, cond, src, &sig) {
                    Ok(false) => {}
                    Ok(true) => {
                        skipped.push(w.name.clone());
                        continue;
                    }
                    Err(m) => {
                        refuse(w, m);
                        continue;
                    }
                }
            }
            if listen.gathers() {
                // The last of several that are heard together: their run
                // begins now, and not at the next look.
                let Some(dir) = self.folder().filter(|_| !listen.and.is_empty()) else {
                    gathered.push(w.name.clone());
                    continue;
                };
                match crate::events::join(self.file, &dir, w, listen, self.clock()) {
                    Ok(due) if due.is_empty() => gathered.push(w.name.clone()),
                    Ok(due) => ready.extend(due),
                    Err(m) => refuse(w, m),
                }
                continue;
            }
            let wname: String = w
                .name
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                .collect();
            // How many of it began one another already, by signals or not.
            let (line, stands) = (self.line(), p.rsplit_once('/').map_or("", |x| x.0));
            if let Err(m) = crate::deep::may(w, stands, &line) {
                refuse(w, m);
                continue;
            }
            let mut origin = json!({"run": self.run_id, "step": a, "signal": name,
                "signals": [sig.brief()]});
            if let Some(line) = crate::deep::line(self.file, stands, &line) {
                origin["line"] = line;
            }
            // One event begins one run of each, whichever run says it.
            let run = match &given {
                Some(id) => crate::run_of_signal(name, id, &w.name),
                None => format!("{}-{place}-{wname}", self.run_id),
            };
            let req = Spawn {
                id: run,
                workflow: w.name.clone(),
                inputs: json!({w.params[0].name.clone(): v}),
                context: self.context_given(),
                role: listen.role.clone(),
                origin,
            };
            // One that lives for it hears the signal itself.
            match self.engines(self.one_of(w, &req.inputs, &req.id)) {
                Ok(others::Of::Lives(run)) => {
                    lives.push(json!({"workflow": req.workflow, "run": run}));
                }
                Ok(_) => ready.push(req),
                Err(m) => refuse(w, m),
            }
        }
        // Whoever begins one may play it here and now: nothing is held then.
        drop(turns);
        for req in ready {
            let res = match &self.spawner {
                Some(begin) => begin(&req),
                None => Err("nothing here can begin the runs that listen".to_string()),
            };
            if let Err(m) = self.engines(res) {
                return Err(Stop::Failed(format!("`emit {name}`: {m}")));
            }
            begun.push(json!({"workflow": req.workflow, "run": req.id}));
        }
        // The other members of the workspace: the same signal, under an id
        // made from this step, so that a step played again begins nobody twice.
        let mut elsewhere = vec![];
        if let Some(out) = self.beyond.clone().filter(|_| !late) {
            elsewhere = out(&sig).map_err(|m| Stop::Failed(format!("`emit {name}`: {m}")))?;
        }
        data["begun"] = Value::Array(begun);
        data["skipped"] = json!(skipped);
        data["gathered"] = json!(gathered);
        if !elsewhere.is_empty() {
            data["to"] = Value::Array(elsewhere);
        }
        if !lives.is_empty() {
            data["lives"] = Value::Array(lives);
        }
        if !refused.is_empty() {
            data["refused"] = Value::Array(refused);
        }
        self.emit(a, p, "signal.emitted", 0, data);
        Ok(())
    }

    /// What is said, held to the type of the signal.
    fn sayable(&self, name: &str, mut v: Value) -> R<Value> {
        let signal = self.file.signal(name).expect("checked at compile time");
        match expr::fit(&mut v, &signal.ty, self.file) {
            Ok(()) => Ok(v),
            Err(m) => Err(Stop::Failed(format!("`emit {name}`: {m}"))),
        }
    }

    /// The same in a `together` that is only gathered: it is said once all
    /// of the block is kept.
    fn would_say(&mut self, name: &str, (v, _, _): &Spoken) -> R<()> {
        self.sayable(name, v.clone())?;
        if let Some(w) = &mut self.whole {
            w.says += 1;
        }
        Ok(())
    }

    /// What an `emit` says, worked out where it stands.
    fn spoken(&mut self, em: &Emit) -> R<Spoken> {
        let v = self.ev(&em.value)?;
        let (now, zone) = (self.clock(), self.zone_of_day());
        let (id, about) = em
            .about(now, zone.as_deref(), &mut |e| self.eval(e))
            .map_err(|m| Stop::Failed(format!("`emit {}`: {m}", em.signal)))?;
        Ok((v, id, about))
    }

    /// What a wait for a signal may be told about the signals that are its
    /// own without playing the run: the fields its `where` says equal a value
    /// the run has (`reply.thread == tid`), as texts. Anything else is left to
    /// the `where` itself.
    /// `binds`: the name of the signal, and those of others it is to come
    /// with, which nobody knows yet.
    fn hints(&mut self, cond: Option<&Expr>, binds: &[&str]) -> Value {
        let bind = binds[0];
        fn conjuncts<'e>(e: &'e Expr, out: &mut Vec<&'e Expr>) {
            match e {
                Expr::Binary(l, "&&", r) => {
                    conjuncts(l, out);
                    conjuncts(r, out);
                }
                other => out.push(other),
            }
        }
        let mut hints = serde_json::Map::new();
        let Some(cond) = cond else {
            return Value::Object(hints);
        };
        let mut list = vec![];
        conjuncts(cond, &mut list);
        for c in list {
            let Expr::Binary(l, "==", r) = c else {
                continue;
            };
            let side = |x: &Expr| match x {
                Expr::Field(o, f) if matches!(&**o, Expr::Var(v) if v == bind) => Some(f.clone()),
                _ => None,
            };
            let (field, other) = match (side(l), side(r)) {
                (Some(f), None) => (f, &**r),
                (None, Some(f)) => (f, &**l),
                _ => continue,
            };
            let mut names = vec![];
            expr::reads(other, &mut vec![], &mut names);
            if names.iter().any(|n| binds.contains(&n.as_str())) {
                continue;
            }
            if let Some(t) = self
                .eval(other)
                .ok()
                .as_ref()
                .and_then(crate::inbox::key_text)
            {
                hints.insert(field, Value::String(t));
            }
        }
        Value::Object(hints)
    }

    /// Waits for a signal of the run's own, or for a time. The wait is on the
    /// journal as it begins (`signal.waiting`: what for, what the engine may
    /// match without playing the run, until when) and as it ends
    /// (`signal.received`, with the signal whole, or `signal.timeout`). It
    /// answers the value, and what came with it (`received(reply)`). A run
    /// that is played again reads the end back from its journal, whatever the
    /// inbox holds now. Parked, no process holds it: whoever plays it next
    /// looks in the inbox again.
    fn await_signal(
        &mut self,
        a: &str,
        p: &str,
        round: u32,
        w: &SigWait,
    ) -> R<Option<(Value, Value)>> {
        if let Some(got) = self.journal.recorded(a, "signal.received", round) {
            let d = &got["data"];
            let name = d["signal"].as_str().unwrap_or("");
            let with = crate::attributes::record(self.file, name, d, false);
            return Ok(Some((d["value"].clone(), with)));
        }
        if self.journal.recorded(a, "signal.timeout", round).is_some() {
            return Ok(None);
        }
        self.stop_here()?;
        let hints = match w.signal {
            Some(_) => self.hints(w.cond, &[w.bind]),
            None => Value::Null,
        };
        let mut begins = json!({"signal": w.signal, "match": hints, "for": w.for_text, "round": round,
                                "until": self.clock() + w.within_ms, "follow": w.follow,
                                "def": w.def});
        if w.fresh {
            begins["from"] = json!(crate::inbox::moment_now(self.clock()));
        }
        if !w.again {
            self.emit(a, p, "signal.waiting", round, begins);
        }
        let waiting = self
            .journal
            .recorded(a, "signal.waiting", round)
            .map(|e| e["data"].clone())
            .unwrap_or(Value::Null);
        let until = waiting["until"].as_u64().unwrap_or(0);
        {
            let _one_at_a_time = crate::orders::gesture(&CLAIM, &self.orders);
            if let Some((s, with)) = self.there_for(w, &waiting)? {
                return Ok(Some((self.takes(a, p, round, w.def, s), with)));
            }
        }
        if self.clock() >= until {
            self.emit(
                a,
                p,
                "signal.timeout",
                round,
                json!({"after": w.for_text, "round": round, "def": w.def}),
            );
            return Ok(None);
        }
        Err(Stop::Waiting)
    }

    /// The first signal in the inbox that is this wait's (`waiting`: what it
    /// wrote down as it began), and what came with it. Nothing is taken.
    fn there_for(
        &mut self,
        w: &SigWait,
        waiting: &Value,
    ) -> R<Option<(crate::inbox::Signal, Value)>> {
        let (Some(name), Some(inbox)) = (w.signal, self.inbox.clone()) else {
            return Ok(None);
        };
        let until = waiting["until"].as_u64().unwrap_or(0);
        let since = self.journal.with(|j| crate::inbox::began(&j.events));
        let taken = self.journal.with(|j| j.taken());
        let mut found: R<Option<(crate::inbox::Signal, Value)>> = Ok(None);
        let now = self.clock();
        let read = inbox.look(name, since, until, &taken, &mut |s| {
            let fits = s.fits(&waiting["match"]) && s.since(&waiting["from"]);
            if !fits || s.gone(now) {
                return true;
            }
            let with = crate::attributes::record(self.file, name, &s.brief(), false);
            match self.is_awaited(w, name, s, &with) {
                Ok(false) => return true,
                Ok(true) => found = Ok(Some((s.clone(), with))),
                Err(e) => found = Err(e),
            }
            false
        });
        (self.engines(read)).map_err(|m| Stop::Failed(format!("`wait for signal {name}`: {m}")))?;
        found
    }

    /// Makes a signal this run's. The line is the commit: from here the
    /// journal answers, not the inbox.
    fn takes(&mut self, a: &str, p: &str, round: u32, def: u32, s: crate::inbox::Signal) -> Value {
        self.emit(a, p, "signal.received", round, received(&s, round, def));
        s.value
    }

    /// Whether a signal is one that the `where` of the wait holds for.
    fn is_awaited(
        &mut self,
        w: &SigWait,
        name: &str,
        s: &crate::inbox::Signal,
        with: &Value,
    ) -> R<bool> {
        let Some(cond) = w.cond else {
            return Ok(true);
        };
        self.scopes.push(HashMap::from([
            (w.bind.to_string(), s.value.clone()),
            (crate::attributes::key(w.bind), with.clone()),
        ]));
        let r = self.eval(cond);
        self.scopes.pop();
        match r {
            Ok(Value::Bool(yes)) => Ok(yes),
            Ok(v) => Err(Stop::Failed(format!(
                "`where` of a wait for `{name}` is {v}, not true or false"
            ))),
            Err(m) => Err(Stop::Failed(format!("`where` of a wait for `{name}`: {m}"))),
        }
    }

    /// `follow`: looks with a tool, and looks again after each interval (or
    /// at once, when a signal that fits comes), until the condition holds or
    /// the time is up. Each look is a `call`, so it is recorded and played
    /// back like one.
    fn follow(&mut self, f: &'a Follow, addr: &str, path: &str, idx: &str) -> R<()> {
        let a = format!("{addr}.{}{idx}", f.num);
        let at = format!("{addr}{idx}");
        let p = format!("{path}/follow{idx}");
        let Some(Step::Call(look)) = f.look.first() else {
            return Err(Stop::Failed("a `follow` looks with a call".into()));
        };
        if let Some(done) = self.journal.recorded(&a, "follow.done", 0) {
            self.bind(&look.out_name, done["data"]["value"].clone());
            return Ok(());
        }
        if self.journal.recorded(&a, "follow.started", 0).is_none() {
            self.stop_here()?;
        }
        let every = expr::duration_ms(&f.every).unwrap_or(0) as u64;
        let within = expr::duration_ms(&f.within).unwrap_or(0) as u64;
        self.emit(
            &a,
            &p,
            "follow.started",
            0,
            json!({"tool": look.tool, "every": f.every, "for": f.within, "until": f.until_src,
                   "wake": f.wake.as_ref().map(|w| w.signal.clone()),
                   "deadline": self.clock() + within, "def": f.def}),
        );
        let deadline = self
            .journal
            .recorded(&a, "follow.started", 0)
            .and_then(|e| e["data"]["deadline"].as_u64())
            .unwrap_or(0);
        let mut round: u32 = 0;
        let (reason, value) = loop {
            // (A run told to stop does not look again: that is a call. What
            // is under way in a round that had begun is walked to.)
            let ridx = format!("{idx}[{round}]");
            self.steps(&f.look, addr, path, &ridx)?;
            let value = self
                .scopes
                .iter()
                .rev()
                .find_map(|s| s.get(&look.out_name).cloned())
                .unwrap_or(Value::Null);
            let held = match self.journal.recorded(&at, "follow.looked", round) {
                Some(ev) => ev["data"]["held"] == true,
                None => match self.ev(&f.until)? {
                    Value::Bool(b) => b,
                    v => {
                        return Err(Stop::Failed(format!(
                            "`until {}` is {v}, not true or false",
                            f.until_src
                        )))
                    }
                },
            };
            let past = self.clock() >= deadline;
            let body = !held && !past;
            self.emit(
                &at,
                &p,
                "follow.looked",
                round,
                json!({"seq": f.num, "round": round + 1, "held": held, "body": body,
                       "value": value, "def": f.def}),
            );
            if held || past {
                break (if held { "until" } else { "deadline" }, value);
            }
            if !f.steps.is_empty() {
                self.scopes.push(HashMap::new());
                let r = self.steps(&f.steps, addr, path, &ridx);
                self.scopes.pop();
                r?;
            }
            // The pause: until the next look, or the signal that fits.
            let left = deadline.saturating_sub(self.clock());
            let wake = f.wake.as_ref();
            self.await_signal(
                &a,
                &p,
                round,
                &SigWait {
                    again: false,
                    signal: wake.map(|w| w.signal.as_str()),
                    bind: wake.map(|w| w.bind.as_str()).unwrap_or(""),
                    cond: wake.and_then(|w| w.cond.as_ref()),
                    within_ms: every.min(left),
                    for_text: &f.every,
                    def: f.def,
                    follow: true,
                    fresh: false,
                },
            )?;
            round += 1;
        };
        self.emit(
            &a,
            &p,
            "follow.done",
            0,
            json!({"reason": reason, "looks": round + 1, "value": value, "def": f.def}),
        );
        self.bind(&look.out_name, value);
        Ok(())
    }

    /// What a top-level `watch` plays on its schedule: look with the tool,
    /// compare the items by key with those the engine has seen, emit a signal
    /// for each new one. What is to be told, and what is seen after it, is
    /// written on the journal before anything is emitted or kept, so that a
    /// run that dies half way tells each item once, and keeps what it saw.
    fn watch(&mut self, w: &'a Watch, addr: &str, path: &str, idx: &str) -> R<()> {
        let a = format!("{addr}.{}{idx}", w.num);
        let p = format!("{path}/watch{idx}");
        if let Some(done) = self.journal.recorded(&a, "watch.done", 0) {
            self.bind("sent", done["data"]["sent"].clone());
            return Ok(());
        }
        self.steps(&w.look, addr, path, idx)?;
        let items = match self
            .scopes
            .iter()
            .rev()
            .find_map(|s| s.get("seen_now").cloned())
        {
            Some(Value::Array(v)) => v,
            _ => vec![],
        };
        let store = self.seen.clone().ok_or_else(|| {
            Stop::Failed("nothing here keeps what a `watch` has seen".to_string())
        })?;
        let looked = match self.journal.recorded(&a, "watch.looked", 0) {
            Some(ev) => ev["data"].clone(),
            None => {
                self.stop_here()?;
                let known = store
                    .get(&w.name)
                    .map_err(|m| Stop::Failed(format!("`watch`: {m}")))?;
                let first = known.is_none();
                let known = known.unwrap_or_default();
                let mut delta = serde_json::Map::new();
                let mut told = vec![];
                for item in &items {
                    self.scopes
                        .push(HashMap::from([(w.item.clone(), item.clone())]));
                    let key = self.eval(&w.key);
                    self.scopes.pop();
                    let key = key
                        .map_err(|m| Stop::Failed(format!("`by {}`: {m}", w.key_src)))
                        .and_then(|k| {
                            crate::inbox::key_text(&k).ok_or_else(|| {
                                Stop::Failed(format!(
                                    "`by {}` is {k}, which is not a text or a number",
                                    w.key_src
                                ))
                            })
                        })?;
                    if delta.contains_key(&key) {
                        continue;
                    }
                    let hash = crate::events::hash_of(item);
                    let why = match known.get(&key) {
                        None => "new",
                        Some(h) if *h != hash && w.changed => "changed",
                        Some(_) => continue,
                    };
                    delta.insert(key.clone(), json!(hash));
                    if !first || w.from_start {
                        told.push(json!({"key": key, "why": why, "item": item}));
                    }
                }
                self.emit(
                    &a,
                    &p,
                    "watch.looked",
                    0,
                    json!({"first": first, "items": items.len(), "told": told, "delta": delta,
                           "def": w.def}),
                );
                self.journal
                    .recorded(&a, "watch.looked", 0)
                    .map(|e| e["data"].clone())
                    .unwrap_or(Value::Null)
            }
        };
        // What was seen is kept from the journal, so that it is the same
        // whenever this is played, and only ever added to.
        let mut known = store
            .get(&w.name)
            .map_err(|m| Stop::Failed(format!("`watch`: {m}")))?
            .unwrap_or_default();
        if let Some(delta) = looked["delta"].as_object() {
            for (k, h) in delta {
                known.insert(k.clone(), h.as_str().unwrap_or("").to_string());
            }
        }
        store
            .put(&w.name, &known)
            .map_err(|m| Stop::Failed(format!("`watch`: {m}")))?;
        let told = looked["told"].as_array().cloned().unwrap_or_default();
        for (i, t) in told.iter().enumerate() {
            let ai = format!("{a}[{i}]");
            if self.journal.recorded(&ai, "signal.emitted", 0).is_some() {
                continue;
            }
            self.stop_here()?;
            self.scopes
                .push(HashMap::from([(w.item.clone(), t["item"].clone())]));
            let v = self.ev(&w.value);
            self.scopes.pop();
            let said = (v?, None, Default::default());
            self.send_signal(&ai, &format!("{p}[{i}]"), &w.signal, said, Some(w.def))?;
        }
        self.emit(
            &a,
            &p,
            "watch.done",
            0,
            json!({"sent": told.len(), "def": w.def}),
        );
        self.bind("sent", json!(told.len()));
        Ok(())
    }

    /// A step a human performs: it has its place in the order like any other.
    /// The questions of a workflow that are put as it begins (`early: yes`),
    /// for whoever wants to answer them before their turn.
    fn ask_early(&mut self, steps: &'a [Step], addr: &str, path: &str) -> R<()> {
        for s in steps {
            let Step::Ask(s) = s else { continue };
            if !s.early {
                continue;
            }
            let a = format!("{addr}.{}", s.num);
            let p = format!("{path}/{}", s.out_name);
            if self.journal.answer(&a, 0).is_some() {
                continue;
            }
            let context = self.question(s, &a, &p)?;
            match self.put(s, &a, &p, 0, context) {
                Ok(_) | Err(Stop::Waiting) => {}
                Err(stop) => return Err(stop),
            }
            self.stands_in(&a);
        }
        Ok(())
    }

    fn put(&mut self, s: &AskStep, a: &str, p: &str, n: u32, context: Value) -> R<Value> {
        let label = s.label.as_ref().unwrap_or(&s.out_name);
        let choices: &[&str] = match s.out_type == Type::Approval {
            true => &["approve", "reject"],
            false => &["provide"],
        };
        let after = s.timeout.as_ref().map(|(after, _)| after.as_str());
        let of: Vec<String> = s.asked().map(|(r, _)| r.to_string()).collect();
        self.ask(a, a, p, n, &of, label, choices, context, after)
    }

    /// Who may do what with the question of this name: its own workflow says
    /// so, or the one that plays that one.
    fn rights_on(&self, question: &str, context: &mut Value) {
        let all = self.accesses.iter().rev();
        let who = |right: &str| all.clone().find_map(|a| a.of_question(right, question));
        if let Some(who) = who("pass") {
            context["pass"] = json!(who);
        }
        for right in ["answer", "release", "suspend", "offered", "taken"] {
            if let Some(who) = who(right) {
                context["rights"][right] = json!(who);
            }
        }
    }

    /// What goes with a question: what it shows, whom it is for, what time
    /// does to it, and what an answer may be.
    fn question(&mut self, s: &'a AskStep, a: &str, p: &str) -> R<Value> {
        let show = match &s.show {
            Some(e) => self.ev(e)?,
            None => Value::Null,
        };
        let approval = s.out_type == Type::Approval;
        let mut context = json!({"show": show});
        if let Some(e) = &s.draft {
            let draft = self.ev(e)?;
            if !draft.is_null() {
                self.starts_from(&mut context, draft, &s.out_type);
            }
        }
        if s.early {
            context["early"] = json!(true);
        }
        if s.at_once {
            context["at_once"] = json!(true);
        }
        self.rights_on(&s.out_name, &mut context);
        if let Some((to, after)) = &s.backup {
            context["backup"] = json!({"to": to, "after": after});
        }
        let whom = |m: String| Stop::Failed(format!("{p}: {m}"));
        let around = |role: &str| self.whom.iter().any(|(r, _)| r == role);
        if s.asked()
            .any(|(role, people)| !people.is_empty() || around(role))
        {
            context["people"] = self.asked_all(s).map_err(whom)?;
        }
        for m in &s.moves {
            let whose = self.asked_of(&m.role, &m.people).map_err(whom)?;
            let mut one = json!({"to": m.role, "after": m.after, "only": whose["only"]});
            if m.fresh {
                one["fresh"] = json!(true);
            }
            match context["moves"].as_array_mut() {
                Some(all) => all.push(one),
                None => context["moves"] = json!([one]),
            }
        }
        // One that none of the program's people can answer, and that goes to
        // nobody else in time, is not put.
        let goes_on = s.backup.is_some() || !s.moves.is_empty();
        let put = self.journal.recorded(a, "ask.waiting", key_of(&[a]));
        if !goes_on && put.is_none() && self.halted().is_none() {
            let roles: Vec<&str> = s.asked().map(|(r, _)| r).collect();
            crate::staff::somebody(self.file, &roles, &context["people"]).map_err(whom)?;
        }
        if let Some(l) = &s.release {
            context["release"] = json!(l.after);
            if l.fresh {
                context["release_fresh"] = json!(true);
            }
        }
        if let Some(long) = &s.suspend {
            context["suspend"] = json!(long);
        }
        if !s.press.is_empty() {
            for (k, v) in self.pressing(&s.press)? {
                context[k] = v;
            }
        }
        // What a `provide` answer may be, for a host that draws the question (nooticr-server's
        // Inbox): one of a type's texts, or any text. Other types are said by neither.
        let (plain, optional) = match &s.out_type {
            Type::Optional(t) => (&**t, true),
            t => (t, false),
        };
        match self.file.under(plain) {
            Type::Named(n) => {
                if let Some(d) = self.file.type_decl(n).filter(|d| !d.choices.is_empty()) {
                    context["options"] = json!(d.choices);
                }
            }
            Type::Text => context["text"] = json!(true),
            _ => {}
        }
        // The type every `provide` answer is held to, said for all of them: a host can tell a
        // question of another type (a number, a file) from one asked before these hints.
        if !approval {
            context["wants"] = json!(expr::type_name(&s.out_type));
            // And a person may decline it (`reject`, see `record_answer_as`).
            context["declines"] = json!(true);
            // Where the run goes on without the answer when they do.
            if optional {
                context["optional"] = json!(true);
            }
        }
        // What an answer must be, in the program's words, for whoever gives it.
        let must: Vec<String> = (s.ensures.iter())
            .map(|(en, _)| self.said_before(en, &s.out_name))
            .map(|w| w.trim_start_matches(": ").to_string())
            .filter(|w| !w.is_empty() && !w.contains('…'))
            .collect();
        if !must.is_empty() {
            context["must"] = json!(must);
        }
        if self.counts_people() {
            let first = key_of(&[a]);
            let counted = match self.journal.recorded(a, "ask.waiting", first) {
                Some(put) => put["data"]["context"]["counted"].clone(),
                None if self.halted().is_some() => Value::Null,
                None => {
                    let ask = json!({"data": {"context": context}});
                    let who = crate::staff::whose(&ask);
                    let op = crate::staff::Sop::Asked { who };
                    let made = self.count_people(&format!("{a}:asked"), op);
                    made.map_err(whom)?["n"].clone()
                }
            };
            if !counted.is_null() {
                context["counted"] = counted;
            }
        }
        Ok(context)
    }

    /// A question starts from this draft: a record field by field.
    fn starts_from(&self, context: &mut Value, draft: Value, wants: &Type) {
        context["draft"] = draft;
        let mut names = vec![];
        self.its_fields(wants, "", &mut vec![], &mut names);
        if !names.is_empty() {
            context["in_parts"] = json!(names);
        }
    }

    /// The names of what a value of this type has, where it is a record, and
    /// of what a record inside it has: `address`, `address.zip`. One that
    /// holds itself is a field like any other the second time.
    fn its_fields(&self, t: &Type, at: &str, of: &mut Vec<&'a str>, names: &mut Vec<String>) {
        let plain = match t {
            Type::Optional(t) => t,
            t => t,
        };
        let Type::Named(n) = self.file.under(plain) else {
            return;
        };
        let Some(d) = self.file.type_decl(n) else {
            return;
        };
        if !d.choices.is_empty() || !d.variants.is_empty() || of.contains(&d.name.as_str()) {
            return;
        }
        of.push(&d.name);
        for (name, t) in &d.fields {
            names.push(format!("{at}{name}"));
            self.its_fields(t, &format!("{at}{name}."), of, names);
        }
        of.pop();
    }

    fn ask_step(&mut self, s: &'a AskStep, addr: &str, path: &str, idx: &str) -> R<()> {
        let a = format!("{addr}.{}{idx}", s.num);
        let p = format!("{path}/{}{idx}", s.out_name);
        // Put as the workflow began, and nobody has answered it yet.
        if s.early && self.journal.answer(&a, 0).is_none() {
            self.stop_here()?;
            // From here on the run waits for it.
            self.emit(&a, &p, "ask.reached", 0, json!({}));
            return Err(Stop::Waiting);
        }
        let approval = s.out_type == Type::Approval;
        let mut context = self.question(s, &a, &p)?;
        // What they were given to say yes or no to, or to change.
        let show = crate::people::looked_at(&context).clone();
        let optional = matches!(s.out_type, Type::Optional(_));
        let mut asked = 0;
        loop {
            let ans = self.put(s, &a, &p, asked, context.clone());
            self.escalate_asks(&a);
            // Still unanswered after its `timeout`: what the step says to do
            // then happens once, whenever the run is next looked at.
            if let (Err(Stop::Waiting), Some((after, acts))) = (&ans, &s.timeout) {
                let limit = expr::duration_ms(after).unwrap_or(i64::MAX) as u64;
                let ends = |x: &Action| matches!(x, Action::Abort | Action::Skip);
                // On record as over, and this process died before it went on.
                let said = self.journal.recorded(&a, "ask.timeout", key_of(&[&a]));
                let over = said.is_some_and(|e| e["data"]["over"] == true);
                if over || self.open_so_long(&a, limit) {
                    self.emit(
                        &a,
                        &p,
                        "ask.timeout",
                        key_of(&[&a]),
                        match acts.iter().any(ends) {
                            // Nobody answers it any more, wherever the run goes on.
                            true => json!({"after": after, "over": true}),
                            false => json!({"after": after}),
                        },
                    );
                    self.actions(acts, &a, &p, "timeout", &Value::Null, None);
                    if acts.iter().any(|x| matches!(x, Action::Abort)) {
                        let why = format!("{p}: no answer after {after}");
                        return Err(Stop::Failed(failure::coded(failure::TIMED_OUT, why)));
                    }
                    // `timeout 2d then skip`: there is no answer, and the run
                    // goes on.
                    if acts.iter().any(|x| matches!(x, Action::Skip)) {
                        let done = json!({"def": s.def, "unanswered": after});
                        self.emit(&a, &p, "ask.done", 0, done);
                        self.bind(&s.out_name, Value::Null);
                        return Ok(());
                    }
                }
            }
            let ans = ans?;
            asked += 1;
            let over = self.journal.recorded(&a, "ask.done", 0).is_some()
                || self.journal.recorded(&a, "ask.rejected", 0).is_some();
            if let (Some(n), false) = (context["counted"].as_u64(), over) {
                let who = crate::people::Person::of(&ans).who.to_string();
                let of = path.rsplit('/').next().unwrap_or(path);
                let of = of.split('[').next().unwrap_or(of);
                let step = format!("{of}.{}", s.out_name);
                let ok = approval || ans["answer"] != "reject";
                let op = crate::staff::Sop::Ended { n, who, step, ok };
                self.count_people(&format!("{a}:ended"), op)
                    .map_err(|m| Stop::Failed(format!("{p}: {m}")))?;
            }
            let value = if approval {
                if ans["answer"] != "approve" {
                    // What the owner refused is an example for the task
                    // that wrote it, when the question says it `teaches`.
                    if let Some((task, _)) = &s.teaches {
                        self.learn_owner(
                            task,
                            &a,
                            &p,
                            asked,
                            &show,
                            &format!(
                                "the owner rejected it{}",
                                scope::said(crate::journal::why_not(&ans))
                            ),
                            None,
                        );
                    }
                    let why = scope::said(crate::journal::why_not(&ans));
                    let by = said_no(s, &ans);
                    self.emit(
                        &a,
                        &p,
                        "ask.rejected",
                        0,
                        json!({"reason": format!("rejected by {by}{why}")}),
                    );
                    // The person who said no knows.
                    self.heard();
                    self.said_by_person(s, &a, &p, &show, &ans)?;
                    let why = format!("{p}: rejected by {by}{why}");
                    return Err(Stop::Failed(failure::coded(failure::REJECTED, why)));
                }
                Value::Bool(true)
            } else if ans["answer"] == "reject" && optional {
                // Declined, where the plan says there may be no answer: there
                // is none, and the run goes on.
                self.heard();
                Value::Null
            } else if ans["answer"] == "reject" {
                // Declined by a person: the step ends, as a refused approval does. A run that
                // would go on without the answer says so with an `on timeout` or a backup.
                let why = scope::said(crate::journal::why_not(&ans));
                let by = said_no(s, &ans);
                self.emit(
                    &a,
                    &p,
                    "ask.rejected",
                    0,
                    json!({"reason": format!("declined by {by}{why}")}),
                );
                self.heard();
                self.said_by_person(s, &a, &p, &show, &ans)?;
                let why = format!("{p}: declined by {by}{why}");
                return Err(Stop::Failed(failure::coded(failure::REJECTED, why)));
            } else {
                expr::whole(ans["value"].clone(), &s.out_type, self.file)
            };
            let declined = ans["answer"] == "reject";
            if let (Some((task, _)), false) = (&s.teaches, approval || declined) {
                if expr::text(&value).trim() != expr::text(&show).trim() && !show.is_null() {
                    self.learn_owner(
                        task,
                        &a,
                        &p,
                        asked,
                        &show,
                        "the owner changed it",
                        Some(&value),
                    );
                }
            }
            let fits = conform(&value, &s.out_type, self.file)
                .and_then(|()| self.answer_holds(s, &a, &p, asked, &value));
            match fits {
                Ok(()) => {
                    let mut done = json!({"def": s.def});
                    if declined {
                        done["declined"] = json!(true);
                    }
                    self.emit(&a, &p, "ask.done", 0, done);
                    self.said_by_person(s, &a, &p, &show, &ans)?;
                    self.bind(&s.out_name, value);
                    return Ok(());
                }
                // Asked again, and the journal says why. They go on from what
                // they wrote.
                Err(m) => {
                    context["not_taken"] = json!(m);
                    let its = conform(&value, &s.out_type, self.file).is_ok();
                    if its && s.draft.is_some() && !value.is_null() {
                        self.starts_from(&mut context, value.clone(), &s.out_type);
                    }
                    self.emit(&a, &p, "output.rejected", asked, json!({"reason": m}));
                }
            }
        }
    }

    /// Whether the program asks how much its people have open, or have done.
    fn counts_people(&self) -> bool {
        self.file.asked.contains(crate::staff::WORKED) && self.board.is_some()
    }

    pub(super) fn count_people(&self, step: &str, op: crate::staff::Sop) -> Result<Value, String> {
        let Some(board) = &self.board else {
            return Err(
                "how much each person has is kept between runs on a board, and there is none here"
                    .into(),
            );
        };
        let key = match self.run_id.as_str() {
            "" => String::new(),
            run => format!("{run}:{step}"),
        };
        let op = crate::keep::Op::Staff(op);
        self.kept(&**board, &key, &op, self.clock())
    }

    /// A task is over: one more its agent did, or failed, for a program that
    /// asks `worked` what its agents did.
    fn count_task(&self, a: &str, p: &str, ok: bool) {
        if !self.file.asked.contains(crate::staff::AGENTS_TOO) || self.board.is_none() {
            return;
        }
        let begun = self.journal.with(|j| {
            let mut all = j.at(a).filter(|e| e["kind"] == "task.started");
            let first = all.next()?;
            let from = first["ts"].as_u64()?;
            let last = all.next_back().unwrap_or(first);
            Some((last["data"]["agent"].as_str()?.to_string(), from))
        });
        let Some((agent, from)) = begun else { return };
        let mut names = p.rsplit('/').map(|n| n.split('[').next().unwrap_or(n));
        let (task, of) = (names.next().unwrap_or(p), names.next().unwrap_or(""));
        let op = crate::staff::Sop::Did {
            who: crate::staff::as_agent(&agent),
            step: format!("{of}.{task}"),
            ms: self.clock().saturating_sub(from),
            ok,
        };
        let _ = self.count_people(&format!("{a}:did"), op);
    }

    /// The questions of this run that nobody is to answer any more, though
    /// nobody did: they are off the hands of those they were asked of.
    pub(super) fn uncount_withdrawn(&self, over: bool) {
        if !self.counts_people() {
            return;
        }
        let all: Vec<u64> = self.journal.with(|j| {
            let asked = j.of_kind("ask.waiting");
            let n = |e: &Value| e["data"]["context"]["counted"].as_u64();
            let mut all: Vec<u64> = asked.filter_map(n).collect();
            let left = [
                "race.won",
                "block.left",
                "branch.stopped",
                "loop.enough",
                "ask.timeout",
            ];
            if !over && left.iter().all(|k| j.of_kind(k).next().is_none()) {
                return vec![];
            }
            let open: Vec<u64> = j.pending().iter().filter_map(n).collect();
            all.retain(|n| over || !open.contains(n));
            all
        });
        if !all.is_empty() {
            let _ = self.count_people("", crate::staff::Sop::Gone { all });
        }
    }

    /// The value of a `not`, without those it reads of an answer nobody
    /// gave: `work(first).who`, `[work(a).who, work(b).who]`. An empty text
    /// that comes from elsewhere is a mistake, and stays.
    fn but_nobody(&mut self, e: &Expr, v: Value) -> Result<Value, String> {
        let mut of_an_answer = |e: &Expr| -> Result<bool, String> {
            let Expr::Field(of, name) = e else {
                return Ok(false);
            };
            Ok(name == "who" && self.eval(of)?["asked"].is_number())
        };
        match (e, v) {
            (e, Value::String(s)) if s.is_empty() && of_an_answer(e)? => Ok(Value::Null),
            (Expr::List(each), Value::Array(all)) if each.len() == all.len() => {
                let mut kept = vec![];
                for (e, v) in each.iter().zip(all) {
                    if v != json!("") || !of_an_answer(e)? {
                        kept.push(v);
                    }
                }
                Ok(Value::Array(kept))
            }
            (_, v) => Ok(v),
        }
    }

    /// The people it names of that role, or whom `person:` of a workflow
    /// around says.
    fn asked_as(&mut self, role: &str, people: &'a [crate::ast::AskedOf]) -> Result<Value, String> {
        let around = self.whom.iter().rev().find(|(r, _)| r == role);
        match around.filter(|_| people.is_empty()) {
            Some((_, who)) => Ok(who.clone()),
            None => self.asked_of(role, people),
        }
    }

    /// The people of every role it is put to. Where one names its people and
    /// another does not, all of that other may answer: `any`.
    fn asked_all(&mut self, s: &'a AskStep) -> Result<Value, String> {
        let mut all = self.asked_as(&s.role, &s.people)?;
        if s.also.is_empty() {
            return Ok(all);
        }
        let none = |v: &Value| v.as_array().is_none_or(Vec::is_empty);
        let mut any: Vec<&str> = none(&all["only"]).then_some(&*s.role).into_iter().collect();
        for (role, people) in &s.also {
            let one = self.asked_as(role, people)?;
            if none(&one["only"]) {
                any.push(role);
            }
            for k in ["only", "not"] {
                let more = one[k].as_array().into_iter().flatten();
                let more: Vec<Value> = more.cloned().collect();
                all[k]
                    .as_array_mut()
                    .into_iter()
                    .for_each(|a| a.extend(more.clone()));
            }
        }
        if !none(&all["only"]) && !any.is_empty() {
            all["any"] = json!(any);
        }
        Ok(all)
    }

    /// The people a question is for, by name: `{"only": ["ana"], "not":
    /// [{"by": role, "who": name, "why": ...}]}`.
    fn asked_of(&mut self, of: &str, people: &'a [crate::ast::AskedOf]) -> Result<Value, String> {
        let began = self.journal.with(|j| j.began());
        // Without a name the person is the role, which is any of its people.
        let role = |n: &str| self.file.roles.iter().any(|r| r == n);
        let (mut only, mut not) = (vec![], vec![]);
        let mut anyone = false;
        for p in people {
            let Some(e) = &p.who else {
                let first = crate::people::Person::of(&began);
                match p.not {
                    true => {
                        let mut one = json!({"by": began["by"], "why": "began this run"});
                        if !first.who.is_empty() {
                            one["who"] = json!(first.who);
                        }
                        // One that a schedule or a signal began is nobody's.
                        if began["own"] == true || !first.who.is_empty() {
                            not.push(one);
                        }
                    }
                    false if first.who.is_empty() => anyone = true,
                    false => only.push(json!(first.who)),
                }
                continue;
            };
            let v = self.eval(e).map_err(|m| format!("`{}`: {m}", p.src))?;
            // `not work(first).who`, where nobody answered `first` nor had
            // it in hand: there is nobody to leave out.
            let v = match p.not {
                true => self.but_nobody(e, v)?,
                false => v,
            };
            let named = crate::people::names(&v).map_err(|m| format!("`{}`: {m}", p.src))?;
            if named.as_ref().is_none_or(Vec::is_empty) && !p.not {
                let what = if named.is_none() {
                    "none"
                } else {
                    "an empty list"
                };
                return Err(format!(
                    "`{}` is {what}: it names nobody to ask (the role itself, given as the name, is anyone of it: `\"{of}\"`)",
                    p.src
                ));
            }
            for n in named.iter().flatten() {
                match (p.not, role(n)) {
                    (true, true) => {
                        not.push(json!({"by": n, "why": format!("is named in `{}`", p.src)}))
                    }
                    (true, false) => not.push(
                        json!({"by": "", "who": n, "why": format!("is named in `{}`", p.src)}),
                    ),
                    (false, true) if n == of => anyone = true,
                    (false, true) => {
                        return Err(format!(
                            "`{}`: `{n}` is a role, and this question is asked of `{of}`: one for that role says so, `ask {n}`",
                            p.src
                        ))
                    }
                    (false, false) => {
                        let n = crate::staff::known(self.file, of, n)
                            .map_err(|m| format!("`{}`: {m}", p.src))?;
                        only.push(json!(n))
                    }
                }
            }
        }
        if anyone {
            only.clear();
        }
        Ok(json!({"only": only, "not": not}))
    }

    /// Whether what a person answered is what the question says an answer
    /// must be (`ensure n <= 90 else "at most 90"`), and why not, for them.
    fn answer_holds(
        &mut self,
        s: &'a AskStep,
        addr: &str,
        path: &str,
        asked: u32,
        value: &Value,
    ) -> Result<(), String> {
        // One that is declined is none, which nothing is asked of.
        if s.ensures.is_empty() || value.is_null() {
            return Ok(());
        }
        // Weighed once: played again, the journal says what came of it. An
        // answer that was not taken comes before the one that was.
        if let Some(e) = self.journal.recorded(addr, "output.rejected", asked) {
            return Err(e["data"]["reason"].as_str().unwrap_or("").to_string());
        }
        if self.journal.recorded(addr, "ask.done", 0).is_some() {
            return Ok(());
        }
        self.scopes
            .push(HashMap::from([(s.out_name.clone(), value.clone())]));
        // A question may be open for days: its answer is held to the notes
        // as they are when it comes.
        let wrong = self.on_live_notes(|now| {
            for (en, _) in &s.ensures {
                let (ok, why) = now.verdict(en, None, "", value);
                now.flush_checks(addr, path, asked);
                if !ok {
                    let said = match now.words_of(en) {
                        Some(said) => said,
                        None => format!("it must hold that {}", en.src()),
                    };
                    return Some(match why.is_empty() {
                        true => said,
                        false => format!("{said} ({why})"),
                    });
                }
            }
            None
        });
        self.scopes.pop();
        wrong?.0.map_or(Ok(()), Err)
    }
}

/// The types whose value is a text.
fn is_text(t: &Type) -> bool {
    matches!(
        t,
        Type::Text
            | Type::Url
            | Type::Audio
            | Type::Image
            | Type::Video
            | Type::Document
            | Type::Model3D
            | Type::File
    )
}

fn blank(v: &Value) -> bool {
    v.as_str().is_some_and(|s| s.trim().is_empty())
}

/// Why a text with nothing in it is not a result, where the task's is one:
/// the task is tried again there, where the agent can be told, and not found
/// empty three steps on by a check that can only fail the run.
fn empty_text(t: &Task, v: &Value) -> Option<String> {
    (!t.allow_empty && is_text(&t.out_type) && blank(v)).then(|| {
        format!(
            "`{}` is empty: hand in the text itself, not an empty one",
            t.out_name
        )
    })
}

/// An empty text handed in where there may be none is none: the program has
/// one way of there being nothing to look for.
fn nothing_said(t: &Task, v: Value) -> Value {
    match &t.out_type {
        Type::Optional(inner) if !t.allow_empty && is_text(inner) && blank(&v) => Value::Null,
        _ => v,
    }
}

/// What an agent is told as its last turn begins.
const LAST_TURN: &str = "This is your last turn: hand in the result with `submit` now, from what you have, and call no other tool. What you could not find out, say so in it: make nothing up.";

/// A text that is the JSON of one value and nothing else, in a code block or
/// not.
fn whole_json(said: &str) -> Option<Value> {
    let text = said.trim();
    let inside = text
        .strip_prefix("```json")
        .or_else(|| text.strip_prefix("```"))
        .and_then(|x| x.strip_suffix("```"));
    serde_json::from_str(inside.unwrap_or(text).trim()).ok()
}

/// Whether every JSON value is of the type.
fn holds_anything(t: &Type) -> bool {
    match t {
        Type::Json => true,
        Type::Optional(inner) | Type::List(inner) => holds_anything(inner),
        _ => false,
    }
}

/// The fewest words an answer has to be taken as the result it was meant to
/// hand in. Below it, writing it again costs next to nothing, and a remark
/// ("I have what I need, I'll now submit it") looks the same as a result.
const WRITTEN_OUT: usize = 100;

/// An answer that is a finished text and nothing else: long, with no word to
/// whoever reads it before or after. In doubt it is none, and the model is
/// asked to hand its result in, as it always was: that costs a turn, and a
/// wrong result costs the run.
fn finished_text<'t>(said: &'t str, out: &str) -> Option<&'t str> {
    let text = said.trim();
    if text.split_whitespace().count() < WRITTEN_OUT {
        return None;
    }
    // A call written out in words, a result in a wrapping of its own, or a
    // place left for it.
    if text.starts_with(['{', '[', '<', '`'])
        || ["<invoke", "<parameter", "</"]
            .iter()
            .any(|x| text.contains(x))
        || text.contains(&format!("<{out}>"))
    {
        return None;
    }
    // Left unfinished, or a question to a person.
    if text.ends_with([':', '?', ',']) {
        return None;
    }
    let blocks: Vec<&str> = text
        .split("\n\n")
        .map(str::trim)
        .filter(|b| !b.is_empty())
        .collect();
    let (first, last) = (*blocks.first()?, *blocks.last()?);
    let title = first.starts_with('#');
    // "Here is the report:", in any language.
    let line = first.lines().next().unwrap_or(first).trim();
    if !title && (first.ends_with(':') || line.ends_with(':')) {
        return None;
    }
    // A line drawn between the text and what is said about it.
    let ruled = |b: &str| matches!(b.trim(), "---" | "***" | "___");
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let (_, second) = (lines.next(), lines.next());
    let (_, before_last) = (lines.next_back(), lines.next_back());
    if (!title && second.is_some_and(ruled)) || before_last.is_some_and(ruled) {
        return None;
    }
    // Where it opens or closes, it speaks of handing in, or of itself.
    let named = format!("`{out}`");
    if [first, last]
        .iter()
        .any(|b| b.to_lowercase().contains("submit") || b.contains(&named))
    {
        return None;
    }
    let opens = [
        "here is",
        "here's",
        "here are",
        "let me",
        "now let me",
        "i'll",
        "i will",
        "i now have",
        "i have everything",
        "i have all",
        "i have enough",
        "i've got",
        "now i",
        "okay",
        "ok,",
        "sure",
        "certainly",
        "great",
        "perfect",
    ];
    let closes = [
        "let me know",
        "shall i",
        "would you",
        "i'll now",
        "i will now",
        "let me ",
    ];
    let begins = |b: &str, with: &[&str]| {
        let b = b.replace('\u{2019}', "'").to_lowercase();
        with.iter().any(|w| b.starts_with(w))
    };
    if begins(first, &opens) || begins(last, &closes) {
        return None;
    }
    Some(text)
}

/// What the engine tells an agent of handing in, to one whose answer is the
/// result: it has no `submit` to call.
fn in_its_words(said: &str) -> String {
    said.replace("hand in the result with `submit`", "answer with the result")
        .replace("Hand in the result with `submit`", "Answer with the result")
        .replace("hand it in with `submit`", "answer with it")
        .replace("call `submit`", "answer with it")
        .replace(
            "Then hand it in again, whole, with `submit`.",
            "Then write it again, whole, and nothing else.",
        )
        .replace(
            "Call no other tool: hand it in again, whole, with `submit`.",
            "Call no tool: write it again, whole, and nothing else.",
        )
}

/// What the agent reads when it is asked once more: what its result falls
/// short of, and that the one to mend is the one it has just handed in.
fn again_said(out: &str, unmet: &[Unmet]) -> String {
    let mut said = format!("{AGAIN} `{out}` should be so and is not:");
    for u in unmet {
        said.push_str(&format!(
            "\n- {}",
            expr::one_line(&format!("{}{}", u.src, u.why))
        ));
    }
    said.push_str("\nMend the result you have just handed in, do not write another: where it is too long, leave out what matters least. Call no other tool: hand it in again, whole, with `submit`.");
    said
}

/// What the agent reads where a result it handed in was refused, and it goes
/// on from there.
fn refused_said(out: &str, why: &str) -> String {
    format!(
        "`{out}` was refused: {}\nMend what you handed in: keep what is right in it, and put this right. What your tools answered still stands: call one again only for what you do not know yet. Then hand it in again, whole, with `submit`.",
        expr::reason_lines(why)
    )
}

/// `calc` asked for `total = quantity * unit` or `total == ...`, where
/// `total` is the result the task hands in: a small model writing down what
/// it wants. What is wanted is the sum on the right, and that is what is
/// worked out. Any other expression goes as it was.
fn sum_for(tool: &str, args: &Value, result: &str) -> Value {
    let Some(e) = args.get("expression").and_then(Value::as_str) else {
        return args.clone();
    };
    if tool != "leash.calc" {
        return args.clone();
    }
    let t = e.trim_start();
    let Some(rest) = t.strip_prefix(result) else {
        return args.clone();
    };
    let rest = rest.trim_start();
    let right = rest
        .strip_prefix("==")
        .or_else(|| rest.strip_prefix('=').filter(|r| !r.starts_with('=')));
    match right {
        Some(r) if !r.trim().is_empty() => {
            let mut a = args.clone();
            a["expression"] = Value::from(r.trim());
            a
        }
        _ => args.clone(),
    }
}

/// `out.all(t => t.words == 1)` or `<= n` (`&&` with other checks): the most
/// words each text of the result may have.
fn item_words(e: &Expr, out: &str) -> Option<i64> {
    match e {
        Expr::Binary(l, "&&", r) => item_words(l, out).or_else(|| item_words(r, out)),
        Expr::Call(o, m, args) if m == "all" && matches!(&**o, Expr::Var(v) if v == out) => {
            let [Arg::Lambda(x, body)] = args.as_slice() else {
                return None;
            };
            let Expr::Binary(l, op, r) = body else {
                return None;
            };
            let (Expr::Field(w, f), Expr::Lit(Value::Number(n))) = (&**l, &**r) else {
                return None;
            };
            if f != "words" || !matches!(&**w, Expr::Var(v) if v == x) {
                return None;
            }
            let n = n.as_i64()?;
            let most = match *op {
                "==" | "<=" => n,
                "<" => n - 1,
                _ => return None,
            };
            (most >= 1).then_some(most)
        }
        _ => None,
    }
}

/// The whole numbers written in a text, a minus sign before one included.
/// One written with a separator (`1,999`) is not read as one.
fn numbers(text: &str) -> Vec<i64> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = vec![];
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_ascii_digit() {
            let start = i;
            while i < chars.len() && chars[i].is_ascii_digit() {
                i += 1;
            }
            let run: String = chars[start..i].iter().collect();
            let glued = |c: Option<&char>| matches!(c, Some(',' | '.'));
            let joined_before =
                start >= 2 && glued(chars.get(start - 1)) && chars[start - 2].is_ascii_digit();
            let joined_after =
                glued(chars.get(i)) && chars.get(i + 1).is_some_and(|c| c.is_ascii_digit());
            if !joined_before && !joined_after {
                let minus = start >= 1
                    && chars[start - 1] == '-'
                    && (start == 1 || !chars[start - 2].is_alphanumeric());
                if let Ok(n) = run.parse::<i64>() {
                    out.push(if minus { -n } else { n });
                }
            }
        } else {
            i += 1;
        }
    }
    out
}

/// A text's sentences: cut after `.`, `!` or `?` followed by a space, and at
/// a line's end, so `3.5` and `J. Smith`-like words stay whole where they can.
fn sentences(text: &str) -> Vec<String> {
    let mut out = vec![];
    let mut now = String::new();
    let chars: Vec<char> = text.chars().collect();
    for (i, c) in chars.iter().enumerate() {
        if *c == '\n' {
            out.push(std::mem::take(&mut now));
            continue;
        }
        let ends =
            matches!(c, '.' | '!' | '?') && chars.get(i + 1).is_none_or(|n| n.is_whitespace());
        if !ends {
            now.push(*c);
            continue;
        }
        out.push(std::mem::take(&mut now));
    }
    out.push(now);
    out.into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

/// The values a task reads, as JSON: a value to a line, and a list or a
/// record that holds only plain values on the line it begins. A list of
/// forty numbers is one line, not forty-two: the same is read, and the line
/// breaks and spaces of a layout made for a screen are not paid for.
fn laid_out(v: &Value, depth: usize) -> String {
    let plain = |x: &Value| !x.is_array() && !x.is_object();
    let word = |x: &str| Value::from(x).to_string();
    let (pad, end) = ("  ".repeat(depth + 1), "  ".repeat(depth));
    match v {
        Value::Array(items) if items.iter().all(plain) => {
            let all: Vec<String> = items.iter().map(Value::to_string).collect();
            format!("[{}]", all.join(", "))
        }
        Value::Object(m) if depth > 0 && m.values().all(plain) => {
            let all: Vec<String> = m.iter().map(|(k, x)| format!("{}: {x}", word(k))).collect();
            format!("{{{}}}", all.join(", "))
        }
        Value::Array(items) => {
            let all: Vec<String> = items
                .iter()
                .map(|x| format!("{pad}{}", laid_out(x, depth + 1)))
                .collect();
            format!("[\n{}\n{end}]", all.join(",\n"))
        }
        Value::Object(m) if !m.is_empty() => {
            let all: Vec<String> = m
                .iter()
                .map(|(k, x)| format!("{pad}{}: {}", word(k), laid_out(x, depth + 1)))
                .collect();
            format!("{{\n{}\n{end}}}", all.join(",\n"))
        }
        other => other.to_string(),
    }
}

/// Whom a turn is asked of, as the journal says it when it is.
fn asked_of(agent: &AgentDecl, key: &str) -> Value {
    let mut of =
        json!({"agent": agent.name, "model": agent.model, "provider": agent.provider, "key": key});
    // One of the hub is called by its file: what it is, its repository says.
    if let Some((repo, _)) = &agent.source {
        of["repo"] = json!(repo);
    }
    of
}

/// What one turn asks the model, as a fingerprint: the same task asking the
/// same thing again has the same one.
fn turn_print(
    system: &str,
    goal: &str,
    messages: &[Msg],
    tools: &[ToolSpec],
    stuck: u32,
) -> String {
    use sha2::{Digest, Sha256};
    let names: Vec<&str> = tools.iter().map(|t| t.name.as_str()).collect();
    let h = Sha256::digest(format!(
        "{system}\u{0}{goal}\u{0}{messages:?}\u{0}{names:?}\u{0}{stuck}"
    ));
    h.iter().take(12).map(|b| format!("{b:02x}")).collect()
}

/// Said and done since the attempt under way began: in the turns it reads
/// back, and told to the model only where those can no longer be.
enum Unsaid {
    /// A person's yes to a call.
    Approved { tool: String, args: Value },
    /// A tool the task `requires`, that does its work once and did.
    Done { tool: String, note: String },
}

const APPROVED: &str = "A person approved these calls. Make them exactly as written:";

/// The tools a task's agent is offered: those the task names, and `calc`.
/// A model writes figures it was not given (a total, a difference, a date
/// some days on); with `calc` at hand, and `worked_out` holding what it
/// answered, a check can tell a figure worked out from one made up. Small
/// models on the machine itself (`local`, or `tool_calls: json`) are put a
/// task with no tool as plainly as can be, and get `calc` only when the
/// task names it; a remote agent works with its own tools; and a `prompt:`
/// is sent with the tools the task names and no other.
fn offered_tools(t: &Task, agent: &AgentDecl) -> Vec<String> {
    let mut out = t.tools_of(&agent.name);
    let small = agent.provider == "local" || agent.answers_json();
    if !small && !t.exact && agent.provider != "remote" && !out.iter().any(|n| n == "calc") {
        out.push("calc".into());
    }
    out
}

/// A call as it is made: with the inputs the program gives the tool itself
/// in the place of whatever the agent wrote for them.
/// The inputs of a call that are the program's own: what the task gives its
/// tool (`tools: [refund(customer: order.customer)]`), and what the tool is
/// given by the program alone. The agent is not told of them.
fn given_by_program(
    file: &File,
    fixed: &std::collections::BTreeMap<String, Value>,
    full: &str,
    args: &Value,
) -> Vec<String> {
    let task = fixed
        .iter()
        .filter(|(short, _)| file.full_tool(short).as_deref() == Some(full))
        .filter_map(|(_, given)| given.as_object())
        .flat_map(|given| given.keys());
    let tool = file.contract(full).into_iter().flat_map(|c| &c.own);
    let mut own: Vec<String> = task.chain(tool).cloned().collect();
    own.retain(|n| args.get(n).is_some());
    own.sort();
    own.dedup();
    own
}

/// The arguments of a call as its agent knows them.
fn as_told(
    file: &File,
    fixed: &std::collections::BTreeMap<String, Value>,
    full: &str,
    args: &Value,
) -> Value {
    let mut args = args.clone();
    let own = given_by_program(file, fixed, full, &args);
    crate::work::without(&mut args, own.iter().map(String::as_str));
    args
}

fn own_inputs(call: &crate::host::ToolCall, own: &Value) -> crate::host::ToolCall {
    let mut args = match &call.args {
        Value::Object(m) => m.clone(),
        // Nothing at all, or something no tool takes: the contract says so.
        Value::Null => serde_json::Map::new(),
        _ => return call.clone(),
    };
    for (n, v) in own.as_object().into_iter().flatten() {
        args.insert(n.clone(), v.clone());
    }
    crate::host::ToolCall {
        id: call.id.clone(),
        name: call.name.clone(),
        args: Value::Object(args),
    }
}

/// The tokens of a turn on the journal that its model read.
fn tokens_read(turn: &Value) -> u64 {
    ["input_tokens", "cache_read", "cache_write"]
        .iter()
        .filter_map(|k| turn[*k].as_u64())
        .sum()
}

/// Whether what a turn reads surely does not fit in the model's context,
/// and why. The size is an estimate at four characters a token, which is
/// at or under what text really takes: a turn it refuses cannot fit.
fn too_long(agent: &AgentDecl, chars: usize) -> Option<String> {
    let room = agent.holds()?;
    let reading = (chars / 4) as i64;
    let writing = agent.max_tokens.unwrap_or(0);
    if reading + writing <= room {
        return None;
    }
    Some(format!(
        "agent `{}` holds {room} tokens, and this turn is some {reading} to read{}: no model was asked. Give the task less to read, or let it go to an agent with more room (`escalate to`)",
        agent.name,
        if writing > 0 {
            format!(" and up to {writing} to write")
        } else {
            String::new()
        }
    ))
}

/// The scope a round or an item begins with: what the one before left, each
/// under the name `previous(name)` reads.
/// The model turns a run may take when its program has a `repeat until` with
/// no `up to` that spends, and its policy has no `limit turns` of its own.
const TURNS_DEFAULT: i64 = 1_000;

/// Whether a program holds a loop with no ceiling that spends each round.
fn endless_spending(file: &File) -> bool {
    fn within(steps: &[Step]) -> bool {
        steps.iter().any(|s| match s {
            Step::Repeat(r) if r.unbounded && spends(&r.steps) => true,
            Step::Stages(g) if g.most.is_none() && g.circles() => {
                g.list.iter().any(|s| spends(&s.steps))
            }
            Step::Workflow(w) => within(&w.body.steps),
            other => other.blocks().iter().any(|b| within(b)),
        })
    }
    file.workflows.iter().any(|w| within(&w.body.steps))
}

/// The rounds a `repeat until` with no `up to` may take when the policy does
/// not say: a loop that reaches a model, a tool or a person, and a loop that
/// only computes.
const ROUNDS_SPENDING: usize = 1_000;
const ROUNDS_COMPUTING: usize = 100_000;

/// Whether a loop's steps spend something outside the run each time round:
/// a task (a model), a workflow run, a tool call, a question to a person,
/// a signal.
fn spends(steps: &[Step]) -> bool {
    steps.iter().any(|s| match s {
        Step::Task(_) | Step::Workflow(_) | Step::Run(_) | Step::Ask(_) | Step::Call(_) => true,
        Step::Emit(_) => true,
        other => other.blocks().iter().any(|b| spends(b)),
    })
}

/// The breaker of an `isolated` loop: what has ended so far, and whether the
/// failures are now taken for the loop's own. A service that is down fails
/// every item in turn; set aside one by one, the run would end `done` with
/// every item lost and the owner told a count. Tripped, the loop begins no
/// more items and fails, as a loop that is not isolated does.
struct Breaker {
    trips: Vec<Trips>,
    /// How many items the loop has.
    count: usize,
    ended: usize,
    lost: usize,
    in_a_row: usize,
    /// The reason of the last failure.
    last: Option<String>,
    open: bool,
    /// The one of them that it tripped at, and whether that is one `over`.
    at: Option<(TripAt, bool)>,
}

/// One of the things a loop trips at, its number worked out.
#[derive(Clone)]
pub(crate) struct Trips {
    at: TripAt,
    /// It takes more than that.
    over: bool,
    n: f64,
    said: String,
}

impl Trips {
    /// How many failures it takes, at the least: how far past the first item
    /// not counted yet the others may begin.
    fn at_least(&self, count: usize) -> usize {
        let of_all = self.n * count as f64 / 100.0;
        match (self.at, self.over) {
            (TripAt::InARow | TripAt::InAll, over) => self.n as usize + usize::from(over),
            (TripAt::Share, _) => TRIP_SHARE_AFTER,
            (TripAt::ShareOfAll, false) => of_all.ceil() as usize,
            (TripAt::ShareOfAll, true) => of_all.floor() as usize + 1,
        }
    }
}

/// How many 2 ms reads of the front a waiting worker makes between two
/// questions of whether the run was told to stop (about every 60 ms).
const HALT_EVERY: u32 = 30;

/// Tells a parallel loop's other workers to stop when the one holding it
/// panics.
struct LetGoOnPanic<'a>(&'a AtomicBool);

impl Drop for LetGoOnPanic<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.0.store(true, Ordering::SeqCst);
        }
    }
}

impl Breaker {
    fn new(trips: Vec<Trips>, count: usize) -> Breaker {
        Breaker {
            trips,
            count,
            ended: 0,
            lost: 0,
            in_a_row: 0,
            last: None,
            open: false,
            at: None,
        }
    }

    /// The first of what the loop trips at that has come. The share of those
    /// that ended is read once so many have, which one that passed may be the
    /// last of.
    fn too_many(&self) -> Option<(TripAt, bool)> {
        let lost = self.lost as f64;
        let come = |t: &&Trips| {
            let (has, most) = match t.at {
                TripAt::InARow => (self.in_a_row as f64, t.n),
                TripAt::InAll => (lost, t.n),
                TripAt::Share if self.ended < TRIP_SHARE_AFTER => return false,
                TripAt::Share => (lost * 100.0, t.n * self.ended as f64),
                TripAt::ShareOfAll => (lost * 100.0, t.n * self.count as f64),
            };
            has > most || has == most && !t.over
        };
        self.trips.iter().find(come).map(|t| (t.at, t.over))
    }

    /// An item passed: whether the breaker is open now. Once open it is
    /// frozen: what it says of the trip (how many ended, how many in a row)
    /// is what it was at that item, whatever ends after. With `as_before`,
    /// the item passed in a run of a version that looked at the share only
    /// when an item failed: that run went on.
    fn passed(&mut self, as_before: impl FnOnce() -> bool) -> bool {
        if self.open {
            return true;
        }
        self.ended += 1;
        self.in_a_row = 0;
        // After it, one that passes only lowers the share.
        if self.ended == TRIP_SHARE_AFTER {
            self.at = self.too_many().filter(|_| !as_before());
            self.open = self.at.is_some();
        }
        self.open
    }

    /// An item waits on a person: neither a pass nor a failure, but the
    /// failures either side of it are not in a row.
    fn waited(&mut self) {
        if !self.open {
            self.in_a_row = 0;
        }
    }

    /// An item failed: whether the breaker is open now.
    fn failed(&mut self, why: &str) -> bool {
        if self.open {
            return true;
        }
        self.ended += 1;
        self.lost += 1;
        self.in_a_row += 1;
        self.last = Some(why.to_string());
        self.at = self.too_many();
        self.open = self.at.is_some();
        self.open
    }

    fn rule(&self) -> String {
        let each: Vec<&str> = self.trips.iter().map(|t| t.said.as_str()).collect();
        format!("trip {}", each.join(" or "))
    }

    /// Why the loop fails, if the breaker is open.
    fn tripped(&self, f: &For, not_begun: usize) -> Option<String> {
        let (at, over) = self.at?;
        let cause = "which is taken for a cause every item would meet, not one item's";
        let enough = match over {
            false => "and at so many the loop stops",
            true => "more than the loop puts up with",
        };
        let how = match at {
            TripAt::InARow if self.in_a_row == 1 => format!("1 item failed, {cause}"),
            TripAt::InARow => format!("{} items failed in a row, {cause}", self.in_a_row),
            TripAt::Share => format!(
                "{} of the {} items that ended failed, {cause}",
                self.lost, self.ended
            ),
            TripAt::InAll if self.lost == 1 => format!("1 item failed, {enough}"),
            TripAt::InAll => format!("{} items failed, {enough}", self.lost),
            TripAt::ShareOfAll => {
                format!("{} of all {} items failed, {enough}", self.lost, self.count)
            }
        };
        let count = self.count;
        let why = format!(
            "`for {}` (line {}) stopped by its breaker (`{}`): {how}; {} of {count} items were not begun. The last said: {}",
            f.var,
            f.line,
            self.rule(),
            not_begun,
            crate::expr::short(&Value::from(self.last.clone().unwrap_or_default()), 300)
        );
        Some(crate::failure::coded(crate::failure::TRIPPED, why))
    }
}

fn carry(left: &HashMap<String, Value>) -> HashMap<String, Value> {
    left.iter()
        .filter(|(k, _)| !k.starts_with('\u{0}'))
        .map(|(k, v)| (crate::expr::previous_key(k), v.clone()))
        .collect()
}

/// A turn as the journal holds it, whole.
fn turn_of(v: &Value) -> crate::host::Turn {
    crate::host::Turn {
        text: v["text"].as_str().unwrap_or("").to_string(),
        calls: v["calls"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|c| crate::host::ToolCall {
                id: c["id"].as_str().unwrap_or("").to_string(),
                name: c["name"].as_str().unwrap_or("").to_string(),
                args: c["args"].clone(),
            })
            .collect(),
        raw: v["raw"].clone(),
        ..Default::default()
    }
}

/// What a model is told of a large value only a task's checks read: what
/// it is and how large, not the value. `None` when it is small enough to
/// be given whole.
fn checked_only(v: &Value) -> Option<String> {
    const WHOLE: usize = 1200;
    let size = serde_json::to_string(v).map(|t| t.len()).unwrap_or(0);
    if size <= WHOLE {
        return None;
    }
    Some(match v {
        Value::Array(items) => format!(
            "(a list of {} items, which the checks below look in: not shown here)",
            items.len()
        ),
        Value::String(t) => format!(
            "(a text of {} words, which the checks below read: not shown here)",
            t.split_whitespace().count()
        ),
        _ => "(a value the checks below read: not shown here)".to_string(),
    })
}

/// The hosts the code of a call spoke to, on its record.
fn on_the_network(returned: &mut Value, full: &str) {
    if full.starts_with("leash.run_") {
        let hosts = crate::code::reached();
        if !hosts.is_empty() {
            returned["hosts"] = json!(hosts);
        }
    }
}

/// What a tool answered, whole up to [`WHOLE_CHARS`], as `tool.returned` keeps it in `whole`:
/// a host draws a call's card from it, where `result` is cut to a line.
fn whole_answer(v: &Value) -> String {
    let text = match v {
        Value::String(t) => t.clone(),
        other => other.to_string(),
    };
    text.chars().take(WHOLE_CHARS).collect()
}

/// The longest answer `whole` keeps: as much as a once-tool's `answer`.
pub(crate) const WHOLE_CHARS: usize = 20_000;

/// What the question of an `ask` arm says beside the call: the rule, and the
/// arm of it that asks. `d` is what the rules decided.
fn rule_asks(d: &Value, mut context: Value) -> Value {
    context["rule"] = d["rule"].clone();
    context["arm"] = d["arm"].clone();
    context
}

/// Whom an `ask` arm asks, and what becomes of a question nobody answers.
fn rule_need(d: &Value, role: String) -> crate::policy_scope::Need {
    let rule = d["rule"].as_str().unwrap_or("").to_string();
    crate::policy_scope::Need {
        tag: rule.clone(),
        roles: vec![role],
        people: 1,
        not_starter: false,
        timeout: d["timeout"].as_str().map(String::from),
        backup: d["backup"]["to"]
            .as_str()
            .zip(d["backup"]["after"].as_str())
            .map(|(t, a)| (t.to_string(), a.to_string())),
        skip: d["skip"].as_str().map(String::from),
        refused: d["refused"]["skip"].as_str().map(String::from),
        queued: false,
        as_asked: false,
        rule: Some(rule),
        line: 0,
    }
}

/// The role of whoever said no: of several that were asked, or whom it was
/// passed on to, the one that did.
fn said_no<'s>(s: &'s AskStep, answer: &'s Value) -> &'s str {
    let by = answer["by"].as_str().filter(|by| !by.is_empty());
    by.unwrap_or(&s.role)
}

/// Whether an expression in the words of a check says `answered`.
fn reads_answered(e: &Expr) -> bool {
    let mut read = vec![];
    expr::reads(e, &mut vec![], &mut read);
    read.iter().any(|n| n == crate::types::ANSWERED)
}
