//! The host is everything Leash reaches outside itself: the model behind an
//! agent, the tools, the application's handlers. The runtime drives the
//! agent's loop itself, one model turn at a time, so every tool call passes
//! through it before it happens. A host only answers single questions.

use crate::ast::AgentDecl;
use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// A run was told to stop: by whom, and what they said of it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Stopped {
    pub by: String,
    pub reason: String,
    /// It ends because another goes on in its place (`leash fork --instead`).
    pub next: Option<Next>,
    /// The step of a run that stopped it, as `RUN STEP` (`cancel order(id)`):
    /// a process that died before it had that on record finds it here.
    pub from: Option<String>,
}

/// The run that goes on in the place of one, from a point of it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Next {
    /// The new run, by its journal's name.
    pub run: String,
    /// How many events of the old one it keeps.
    pub at: usize,
    /// How many it had when it was told to stop: what is written after them
    /// is of its stopping.
    pub of: usize,
    /// The new run's own id: what it holds, it holds under this name.
    pub id: String,
    /// Each `undo` that stood ready there, by its address: what it is for
    /// stays done, and is the new run's to put right.
    pub keeps: Vec<String>,
    /// What it had taken from queues by then, as (queue, key), and the steps
    /// under which it held locks: the new run's, with nobody in between.
    pub items: Vec<(String, String)>,
    pub holds: Vec<String>,
}

impl Next {
    /// All of it, for the word left beside the journal.
    pub(crate) fn write(&self, to: &mut serde_json::Value) {
        to["keeps"] = serde_json::json!(self.keeps);
        to["items"] = serde_json::json!(self.items);
        to["holds"] = serde_json::json!(self.holds);
    }

    fn read(v: &serde_json::Value) -> Option<Next> {
        let texts = |k: &str| -> Vec<String> {
            let all = v[k].as_array().into_iter().flatten();
            all.filter_map(|k| k.as_str().map(String::from)).collect()
        };
        let items = v["items"].as_array().into_iter().flatten();
        Some(Next {
            run: v["goes_on"].as_str()?.to_string(),
            at: v["kept"].as_u64().unwrap_or(0) as usize,
            of: v["of"].as_u64().unwrap_or(0) as usize,
            id: v["id"].as_str().unwrap_or("").to_string(),
            keeps: texts("keeps"),
            items: items
                .filter_map(|i| Some((i[0].as_str()?.into(), i[1].as_str()?.into())))
                .collect(),
            holds: texts("holds"),
        })
    }
}

impl Stopped {
    /// What the journal says of it.
    pub(crate) fn data(&self) -> serde_json::Value {
        let mut d = serde_json::json!({"by": self.by, "reason": self.reason});
        if let Some(from) = &self.from {
            d["from"] = from.as_str().into();
        }
        if let Some(n) = &self.next {
            d["goes_on"] = n.run.as_str().into();
            d["kept"] = n.at.into();
            d["of"] = n.of.into();
            d["id"] = n.id.as_str().into();
        }
        d
    }

    /// As it was written down: beside the journal, or in it.
    pub(crate) fn read(v: &serde_json::Value) -> Stopped {
        let text = |k: &str| v[k].as_str().unwrap_or("").to_string();
        Stopped {
            by: text("by"),
            reason: text("reason"),
            next: Next::read(v),
            from: v["from"].as_str().map(String::from),
        }
    }

    /// `cancelled by client: no longer needed`.
    pub fn told(&self) -> String {
        let by = if self.by.is_empty() {
            String::new()
        } else {
            format!(" by {}", self.by)
        };
        if self.reason.is_empty() {
            format!("cancelled{by}")
        } else {
            format!("cancelled{by}: {}", self.reason)
        }
    }
}

/// Whether the run has been told to stop. The engine asks before each step,
/// each attempt, each model turn and each tool call; a host that waits long
/// on something outside (a run it began on another server) asks while it
/// waits, and lets go of what it waits for.
#[derive(Clone, Default)]
pub struct Halt {
    asked: Option<Arc<dyn Fn() -> Option<Stopped> + Send + Sync>>,
    /// Up once a `race` this is part of was won by another of its ways.
    lost: Vec<Arc<AtomicBool>>,
}

impl Halt {
    pub fn when(asked: impl Fn() -> Option<Stopped> + Send + Sync + 'static) -> Halt {
        Halt {
            asked: Some(Arc::new(asked)),
            lost: vec![],
        }
    }
    pub fn asked(&self) -> Option<Stopped> {
        self.asked.as_ref().and_then(|f| f())
    }
    /// Whether what is asked is part of a `race`: another way may win it
    /// while the answer is waited for.
    pub fn races(&self) -> bool {
        !self.lost.is_empty()
    }
    /// Whether somebody may tell it to stop.
    pub fn may_be_asked(&self) -> bool {
        self.asked.is_some()
    }
    /// Another way has won. An answer still on its way is of no use to
    /// anyone: it is not waited for, as it is when a run is told to stop.
    pub fn lost(&self) -> bool {
        self.lost.iter().any(|l| l.load(Ordering::SeqCst))
    }
    /// Lets `ms` go by, or less if another way wins the race meanwhile: the
    /// winner is not kept waiting for a way that only sleeps.
    pub fn rest(&self, ms: u64) {
        let whole = std::time::Duration::from_millis(ms);
        if !self.races() {
            return std::thread::sleep(whole);
        }
        let until = std::time::Instant::now() + whole;
        while !self.lost() {
            let left = until.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                return;
            }
            std::thread::sleep(left.min(std::time::Duration::from_millis(5)));
        }
    }
    /// Either of two: a run stops when whoever embeds it says so, or when
    /// the word was left beside its journal.
    pub fn or(self, other: Halt) -> Halt {
        let mut lost = self.lost;
        lost.extend(other.lost);
        let mut either = match (self.asked, other.asked) {
            (Some(a), Some(b)) => Halt::when(move || a().or_else(|| b())),
            (a, b) => Halt {
                asked: a.or(b),
                lost: vec![],
            },
        };
        either.lost = lost;
        either
    }
}

impl std::fmt::Debug for Halt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Halt({:?})", self.asked())
    }
}

/// What whoever embeds the engine holds to stop a run it plays: `stop` from
/// any thread, and the run ends `cancelled` at its next step.
#[derive(Clone, Default)]
pub struct Stopper(Arc<Mutex<Option<Stopped>>>);

impl Stopper {
    pub fn new() -> Stopper {
        Stopper::default()
    }
    pub fn stop(&self, by: &str, reason: &str) {
        if let Ok(mut s) = self.0.lock() {
            s.get_or_insert(Stopped {
                by: by.to_string(),
                reason: reason.to_string(),
                next: None,
                from: None,
            });
        }
    }
    pub fn halt(&self) -> Halt {
        let held = self.0.clone();
        Halt::when(move || held.lock().ok().and_then(|s| s.clone()))
    }
}

/// Why the others are told to stop when one of those side by side fails.
pub(crate) const FELL: &str = "one beside it failed";
/// Why the other ways of a `race` are, when one has come in.
pub(crate) const RACE_OVER: &str = "the race is over";

/// How the ways of a `race` are told that it is over.
#[derive(Clone, Default)]
pub(crate) struct Finish(Stopper, Arc<AtomicBool>);

impl Finish {
    /// `why`: what ended it.
    pub fn over(&self, why: &str) {
        self.0.stop("race", why);
        self.1.store(true, Ordering::SeqCst);
    }
    /// The same, where one of those side by side has failed the whole.
    pub fn fell(&self) {
        self.0.stop("parallel", FELL);
        self.1.store(true, Ordering::SeqCst);
    }
    /// The same, said to one branch of a `parallel` (`stop news`).
    pub fn stopped(&self) {
        self.0.stop("stop", "another branch stopped it");
        self.1.store(true, Ordering::SeqCst);
    }
    pub fn halt(&self) -> Halt {
        let mut halt = self.0.halt();
        halt.lost.push(self.1.clone());
        halt
    }
}

#[derive(Debug, Clone)]
pub struct ToolCall {
    pub id: String,
    /// The short name, as the task's `tools:` list writes it.
    pub name: String,
    pub args: Value,
}

/// What stands in the place of arguments that are not JSON.
const NOT_JSON: &str = "_not_json";

/// The arguments of a call as a model wrote them. Text that is not JSON is
/// kept as it is, under a name no tool has, so that the call is not made and
/// the model is told (`ToolCall::garbled`).
pub fn arguments(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|_| serde_json::json!({NOT_JSON: text}))
}

impl ToolCall {
    /// Why the arguments cannot be read, when they are not JSON.
    pub fn garbled(&self) -> Option<String> {
        let args = self.args.as_object().filter(|o| o.len() == 1)?;
        let text = args.get(NOT_JSON)?.as_str()?;
        serde_json::from_str::<Value>(text)
            .err()
            .map(|e| format!("its arguments are not JSON ({e})"))
    }
}

#[derive(Debug, Clone)]
pub struct ToolResult {
    pub id: String,
    pub name: String,
    pub content: String,
    pub is_error: bool,
    /// The files the tool handed back, shown to the model with its answer:
    /// a picture it drew, a page it printed (`seen.rs`).
    pub media: Vec<Attachment>,
}

/// What a judge is shown beside the result, and asked besides yes or no.
#[derive(Debug, Clone, Default)]
pub struct JudgeKit {
    /// Pictures: `ensure judge by vision "..." with [frame1, frame2]`.
    pub media: Vec<Attachment>,
    /// The judge is also asked whether it is sure of its verdict.
    pub sure: bool,
    /// The values the task was given (those its goal names, and its
    /// `reads:`), masked as the question is. Sent only to a judge behind the
    /// `http` door, in the turn's `inputs`: a classifier that reads the
    /// customer's own words needs them, and is told nothing it could take
    /// for an instruction. A model's judge is not shown them.
    pub inputs: Value,
}

/// What a judge said: yes or no, why when it is a no, and whether it was
/// sure (None when it was not asked, or did not say: taken as sure).
#[derive(Debug, Clone)]
pub struct Said {
    pub pass: bool,
    pub why: String,
    pub sure: Option<bool>,
}

/// A file a model is shown as itself: a picture, a PDF, a recording, a
/// video (`seen.rs` says which provider takes which).
#[derive(Debug, Clone)]
pub enum Attachment {
    /// A file, with the bytes read when the model was asked, and its type.
    File {
        name: String,
        mime: String,
        bytes: Vec<u8>,
    },
    /// A picture (or, for Anthropic, a PDF) at an address, fetched by the
    /// provider.
    Url(String),
}

impl Attachment {
    pub fn name(&self) -> &str {
        match self {
            Attachment::File { name, .. } => name,
            Attachment::Url(u) => u,
        }
    }
}

/// A call an agent made in an earlier turn of a conversation, as the session
/// kept it.
#[derive(Debug, Clone, PartialEq)]
pub struct EarlierCall {
    /// In full, `house.look`.
    pub tool: String,
    pub args: Value,
    pub answer: String,
    pub failed: bool,
}

/// The conversation of one attempt, in a shape no provider owns.
#[derive(Debug, Clone)]
pub enum Msg {
    /// What was said before the task began (`history:`), by the person or
    /// by the agent: before the task's own message, and never after it.
    Earlier {
        agent: bool,
        text: String,
        /// What the agent called to answer what was said, and was answered
        /// (`calls` in a session). A provider's own form shows them as the
        /// calls they were; where it has none, `history::whole` says them.
        calls: Vec<EarlierCall>,
    },
    User(String),
    /// `raw` is the provider's own form of the turn, handed back to it
    /// untouched: some models refuse a turn whose reasoning was edited.
    Assistant {
        raw: Value,
        text: String,
        calls: Vec<ToolCall>,
    },
    ToolResults(Vec<ToolResult>),
}

#[derive(Debug, Clone)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub schema: Value,
}

/// What of a turn is the same from one item of a loop to the next, as far as
/// the program tells: a provider keeps the start of a prompt it has read and
/// reads it back for a fraction of the price. Nothing the model is told rests
/// on it. The default knows of nothing.
#[derive(Debug, Clone, Copy, Default)]
pub struct Same<'c> {
    /// How the first message begins, up to the first value that is this
    /// item's own.
    pub opening: &'c str,
    /// The task is played in a loop: what is the same is about to be read
    /// again.
    pub looped: bool,
    /// The system text holds a value of this item: no other will read it.
    pub own_system: bool,
}

/// One model turn: what the agent is told, what it has seen, what it may call.
pub struct TurnRequest<'c> {
    pub agent: &'c AgentDecl,
    pub path: &'c str,
    pub task: &'c str,
    pub attempt: u32,
    pub turn: u32,
    pub system: &'c str,
    /// The task's own words, with its values written in: what a model that
    /// speaks reads aloud, and what one that draws is asked to draw.
    pub goal: &'c str,
    /// The names the task's `reads:` lists; their values are in `inputs`.
    pub reads: &'c [String],
    /// The type of what the task hands in.
    pub wants: &'c crate::ast::Type,
    /// Who answers what a `remote` agent asks (`questions:`).
    pub asked: Option<&'c crate::questions::Asked>,
    /// The conversation a `remote` agent goes on in (`conversation:`).
    pub conversation: Option<&'c str>,
    pub messages: &'c [Msg],
    pub tools: &'c [ToolSpec],
    /// What the agent is given to read: the values its task mentions.
    pub inputs: &'c Value,
    /// Everything visible where the task stands. A scripted host answers
    /// from it; a model is not sent it.
    pub scope: &'c Value,
    /// How many times running the agent has just made the very call that
    /// had just failed. A model served locally is then asked with more
    /// variety, so that it does not say the same thing again.
    pub stuck: u32,
    /// What the agent was given where it was named: its inputs, by name.
    pub given: &'c Value,
    /// A name for this turn that is the same when a process that died plays
    /// it again: whoever is asked twice under it does the work once.
    pub key: &'c str,
    /// Whether the run was told to stop while this turn is waited for.
    pub halt: &'c Halt,
    /// Where a host that hears the answer as it is written keeps it, for a
    /// program that reads what a stopped agent had written (`work(task)`).
    pub begun: Option<&'c Mutex<crate::work::Partial>>,
    /// Pictures that go with the first message (a judge shown media).
    pub media: &'c [Attachment],
    /// What of it the next item of the loop will be sent again.
    pub same: Same<'c>,
}

impl TurnRequest<'_> {
    /// Keeps what a model had written, as a test says it.
    pub fn wrote(&self, text: &str) {
        if let Some(mut p) = self.begun.and_then(|b| b.lock().ok()) {
            p.text = text.to_string();
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Turn {
    pub text: String,
    pub calls: Vec<ToolCall>,
    pub raw: Value,
    /// What the turn cost, as the provider counts it. 0 when it does not say.
    pub input_tokens: u64,
    pub output_tokens: u64,
    /// Input read from the provider's cache, and input written to it, as
    /// the provider counts them; not in `input_tokens`.
    pub cache_read: u64,
    pub cache_write: u64,
    /// What the turn cost, where the host says so itself, in millionths of a
    /// currency: a test's `costs 0.10 USD`. The tokens say nothing then.
    pub paid: Option<(i64, String)>,
}

/// What a handler receives when a hook says `call name`.
#[derive(Debug, Clone)]
pub struct Call {
    pub handler: String,
    /// `on error`, `on finalize`, `on cancel`, `before`, `after`,
    /// `on event task.done`...
    pub hook: String,
    pub addr: String,
    pub path: String,
    /// `done`, `failed` or `cancelled` in `on error`, `on finalize` and
    /// `on cancel`; `running` elsewhere.
    pub status: String,
    pub reason: Option<String>,
    pub output: Option<Value>,
    /// Of an `on event`: the event's kind, its step and what it says.
    pub event: Option<Value>,
    /// Every value visible where the hook fired.
    pub scope: Value,
}

/// A host can be handed to another thread, and can make a second self for
/// work done at the same time.
/// A piece of a model's answer as it comes, before the turn is whole:
/// what `leash run --stream yes` prints and the server's feed sends as
/// `token` events. Nothing of it is the record: the journal keeps the turn
/// once it is whole, as it always has.
#[derive(Debug, Clone)]
pub struct Piece {
    pub path: String,
    pub task: String,
    pub attempt: u32,
    /// Which of the attempt's turns: a model that calls tools speaks in several.
    pub turn: u32,
    /// `text`, `thinking`, `tool` (the name of a tool the model began to call),
    /// or `part`: the JSON of a result that is no text, as it comes.
    pub kind: &'static str,
    pub text: String,
    /// Of an agent whose words are not kept (`record: result`).
    pub unrecorded: bool,
}

/// Where the pieces go.
pub type Sink = std::sync::Arc<dyn Fn(&Piece) + Send + Sync>;

/// Set while a streamed piece shown on the terminal has left its line open,
/// so that the next event printed starts on a line of its own.
pub static LINE_OPEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Ends the line a streamed piece left open.
pub fn end_line() {
    if LINE_OPEN.swap(false, std::sync::atomic::Ordering::SeqCst) {
        eprintln!();
    }
}

/// On whose account the next call is made (`src/accounts.rs`).
#[derive(Debug, Clone, PartialEq)]
pub struct Acting {
    pub set: String,
    pub whose: String,
    /// Where what they signed in with is kept. None in a test.
    pub runs: Option<std::path::PathBuf>,
}

pub trait Host: Send {
    /// Whether what a model writes is heard while it writes it
    /// (`TurnRequest::begun`): a loop `as it comes` begins then.
    fn hears_as_written(&self) -> bool {
        false
    }
    /// Another host of the same kind, to work side by side with this one.
    /// None: this host can only do one thing at a time, and loops marked
    /// `parallel` are then played one item after the other.
    fn fork(&self) -> Option<Box<dyn Host + '_>> {
        None
    }
    /// Asked once before a run is played or picked up again: is the outside
    /// world still the one the program was written against? An error here
    /// stops the run before anything is done.
    fn preflight(&mut self) -> Result<(), String> {
        Ok(())
    }
    /// What the server of a set says it has (`use: all`), asked as a run
    /// begins: the program's name for each tool, and the server's.
    fn every_tool(&mut self, set: &str) -> Result<Vec<crate::whole::Named>, String> {
        Err(format!("nothing answers for `{set}` here"))
    }
    /// Whether the database of a tool that writes `once` has the word that
    /// the call of this key was done. None: it is no such tool, or there is
    /// nobody to ask.
    fn in_database(&mut self, _full: &str, _key: &str) -> Option<bool> {
        None
    }
    /// The tools of such a set, for the run that is about to be played.
    fn knows(&mut self, _set: &str, _names: &[crate::whole::Named]) {}
    /// Asked before an agent's first turn at a task: whatever the agent
    /// needs in place before it can be spoken to (a model fetched, its
    /// server built and started). The time it takes is nobody's turn.
    fn prepare(&mut self, _agent: &AgentDecl) -> Result<(), String> {
        Ok(())
    }
    /// The tenant the run is for, and its folder, said before anything is
    /// called: a host whose tools take a key per tenant (`key: X per tenant`)
    /// reads that tenant's.
    fn act_for(&mut self, _tenant: &str, _folder: Option<&std::path::Path>) {}
    /// The run, step and agent the next tool call is made for, said just
    /// before it: a tool server that bills or audits its calls reads which
    /// run made one (`_meta.leash` on an MCP `tools/call`).
    fn called_from(&mut self, _run: &str, _addr: &str, _agent: Option<&str>) {}
    /// The next call to a program that runs in a container: whether it was
    /// begun before by an engine that died, and whether its run was played
    /// before.
    fn in_a_container(&mut self, _cut_off: bool, _resumed: bool) {}
    /// The run is over, and what it had for the whole of it in these sets.
    fn run_over(&mut self, _run: &str, _sets: &[String]) {}
    /// Whose account the next call acts on, said just before it, and taken
    /// back once it is made: a call it is not said of is made on nobody's.
    fn on_account(&mut self, _of: Option<&Acting>) {}
    /// A test says time instead of spending it: the engine's own waits
    /// between two tries of a busy service return at once.
    fn no_sleep(&mut self) {}
    /// Whether the program handles `quota` itself: a service that asks for a
    /// long wait is not waited for by the engine, the failure goes to the program.
    fn hold_long_waits(&mut self, _on: bool) {}
    /// One turn of an agent's model.
    fn turn(&mut self, req: &TurnRequest) -> Result<Turn, String>;
    /// How long the last turn waited before it was sent, in milliseconds, for
    /// an agent whose requests go so many at once (`concurrent: 4`).
    fn waited(&mut self) -> i64 {
        0
    }
    /// In a test: a person is asked `name` here, where `scope` stands: which
    /// `answer ... when` lines are for this question is read now.
    fn asks(&mut self, _name: &str, _id: &str, _scope: &Value) {}

    /// This attempt of a task ended before its agent was asked: in a test, the
    /// answer that is up is still up.
    fn not_asked(&mut self, _path: &str, _attempt: u32) {}
    /// Several steps are tried again (`try { ... } on fail { retry 2 }`), the
    /// tasks and workflows of these names under `path`, which stood at
    /// `from` and stand at `to` now: in a test, their lines go on.
    fn tried_anew(&mut self, _path: &str, _names: &[&str], _from: &str, _to: &str) {}
    /// In a test: how long this attempt of a task takes to be answered, in
    /// milliseconds (`task draft takes 20m returns ...`). `at` is the place in
    /// the run, and the task's name.
    fn takes(&mut self, _at: (&str, &str), _attempt: u32, _scope: &Value) -> u64 {
        0
    }
    /// In a test: what the model has written when that time has not gone by
    /// (`takes 20m so_far "Once upon a" returns ...`).
    fn so_far(&mut self, _at: (&str, &str), _attempt: u32, _scope: &Value) -> Option<String> {
        None
    }
    /// In a test: what `let id = uuid()` gives, or a `random` or a
    /// `run_id`, where the test says it (`given id = "t-1"`).
    fn id_given(&mut self, _name: &str) -> Option<Value> {
        None
    }
    /// In a test: whether an `events` block hands over what a step waits to
    /// see sent (`events shop fails "503" then sends`).
    fn hands_over(&mut self, _block: &str) -> Result<(), String> {
        Ok(())
    }
    /// The same of what is a list as a whole (`given all = [PersonWork
    /// {...}]`).
    fn given_whole(&mut self, _name: &str) -> Option<Value> {
        None
    }
    /// What a variable of the machine holds, for `let name = env("VAR")`,
    /// or what the program puts in its place. A test does not read the
    /// machine: what `given name = "..."` says, or the variable's own name.
    fn setting(&mut self, _name: &str, var: &str, other: Option<String>) -> Option<String> {
        let held = std::env::var(var).ok().filter(|v| !v.is_empty());
        held.or(other)
    }
    /// The key in a variable of the machine, or the tenant's own, for a step
    /// that seals or signs with it. It is given to no program, and written
    /// nowhere. A test reads none of the machine's: it has one of its own.
    fn key(&mut self, k: &crate::ast::KeyVar) -> Result<String, String> {
        let held = std::env::var(&k.var).ok().filter(|v| !v.trim().is_empty());
        held.ok_or_else(|| format!("{} is not set", k.var))
    }
    /// In a test: a call that was not waited for to its end was made all the
    /// same, and the next has the next answer of its line.
    fn tool_was_late(&mut self, _full: &str, _args: &Value) {}
    /// In a test: how long the next call of a tool made with these arguments
    /// takes to be answered (`tool fetch takes 5s returns ...`).
    fn tool_takes(&mut self, _full: &str, _args: &Value) -> u64 {
        0
    }
    /// What an agent that `does: embedding` makes of each text, in order: the
    /// vectors `index: meaning` and `recall` compare.
    fn embed(&mut self, agent: &AgentDecl, _texts: &[String]) -> Result<Vec<Vec<f32>>, String> {
        Err(format!(
            "agent `{}` cannot be asked what a text means here",
            agent.name
        ))
    }
    /// Ask the models for their answers as they come, and hand each piece to
    /// `sink`. A host that cannot stream ignores it: its turns come whole.
    fn stream_to(&mut self, _sink: Sink) {}
    /// How a tool is described to a model. `full` is `set.tool`.
    fn tool_spec(&mut self, full: &str) -> ToolSpec;
    /// Whether the server of this tool gave its list, and the tool is not on
    /// it. The list is asked for if it was not.
    fn lacks(&mut self, _full: &str) -> bool {
        false
    }

    /// Why a tool whose words are its server's cannot be offered now: the
    /// server lists no such tool, or did not say which it has.
    fn not_listed(&mut self, _full: &str) -> Option<String> {
        None
    }
    fn tool(&mut self, full: &str, args: &Value) -> Result<Value, String>;
    /// A tool called for an agent, with the key that names this very call:
    /// the same step of the same run asking the same thing. A tool that writes
    /// can use it to do the thing once, however often it is asked.
    fn tool_keyed(&mut self, full: &str, args: &Value, _key: &str) -> Result<Value, String> {
        self.tool(full, args)
    }
    /// What was paid for the tool call just made, if a service was paid by the
    /// call (`src/x402.rs`): asked once after each, for the journal.
    fn paid(&mut self) -> Option<Value> {
        None
    }
    /// How often what was just asked of a service was sent (a tool's call, a
    /// model's turn), when it was busy or briefly down and it was sent again,
    /// and why: asked once after each, for the journal.
    fn resent(&mut self) -> Option<Value> {
        None
    }
    /// Told, before a call, which people said yes to that very call, for a
    /// purchase that is signed for (`src/ap2.rs`). Empty: nobody did.
    fn agreed(&mut self, _yes: Value) {}
    /// What the last call signed for, for the journal.
    fn signed_for(&mut self) -> Option<Value> {
        None
    }
    /// A model's verdict for `ensure judge "..."`. None: no judge answered.
    fn judge(
        &mut self,
        agent: &AgentDecl,
        task: &str,
        prompt: &str,
        output: &Value,
    ) -> Option<bool>;
    /// The same, with the reason a "no" is given in a few words (empty when
    /// the judge gave none): what the agent that wrote the result is told.
    /// A host that cannot say why leaves this as it is.
    fn judge_why(
        &mut self,
        agent: &AgentDecl,
        task: &str,
        prompt: &str,
        output: &Value,
    ) -> Option<(bool, String)> {
        self.judge(agent, task, prompt, output)
            .map(|b| (b, String::new()))
    }
    /// A judge's turn with what `judge_why` has not: pictures to look at, and
    /// a verdict that says whether the judge is sure (`ensure judge by [a, b]
    /// cascade`). A host that knows neither answers as `judge_why` does, with
    /// no word on how sure; one that cannot show a picture answers None.
    fn judge_kit(
        &mut self,
        agent: &AgentDecl,
        task: &str,
        prompt: &str,
        output: &Value,
        kit: &JudgeKit,
    ) -> Option<Said> {
        if !kit.media.is_empty() {
            return None;
        }
        self.judge_why(agent, task, prompt, output)
            .map(|(pass, why)| Said {
                pass,
                why,
                sure: None,
            })
    }
    /// `best of N by expert "...": the picker reads the candidates and says
    /// which is best (counted from 1) and why, in a few words. None: no pick.
    fn pick_one(
        &mut self,
        _agent: &AgentDecl,
        _task: &str,
        _prompt: &str,
        _candidates: &[Value],
    ) -> Option<(usize, String)> {
        None
    }
    /// Why the judge just called did not answer at all, when it did not.
    fn judge_silent(&mut self) -> Option<String> {
        None
    }
    /// The tokens the judge just called took, as (input, output), when the
    /// host knows them.
    fn judge_tokens(&mut self) -> (u64, u64) {
        (0, 0)
    }
    /// The application's code behind a `call name`.
    fn handler(&mut self, call: &Call) -> Result<(), String>;
    /// Whether this host says itself what one of the engine's own tools
    /// answers: a test that writes `tool write_file returns ...`, so that a
    /// test touches no file.
    fn answers_for(&self, _full: &str) -> bool {
        false
    }
    /// Whether this host speaks to the network, so that the names a call
    /// goes to can be looked up and checked (`egress deny private`). Not a
    /// test's.
    fn live(&self) -> bool {
        false
    }
    /// Whether the engine's own tools may write the machine's files. Not in
    /// a test: what a test writes, it says.
    fn writes_files(&self) -> bool {
        true
    }
}

/// Evaluating an expression outside a run: no tool can be reached.
pub struct NoHost;

impl Host for NoHost {
    fn turn(&mut self, _: &TurnRequest) -> Result<Turn, String> {
        Err("no agent here".into())
    }
    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        open_spec(full)
    }
    fn tool(&mut self, full: &str, _: &Value) -> Result<Value, String> {
        Err(format!("`{full}` cannot be called here"))
    }
    fn judge(&mut self, _: &AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        None
    }
    fn handler(&mut self, _: &Call) -> Result<(), String> {
        Ok(())
    }
}

/// A tool nobody described: any arguments.
pub fn open_spec(full: &str) -> ToolSpec {
    ToolSpec {
        name: full.rsplit('.').next().unwrap_or(full).to_string(),
        description: String::new(),
        schema: serde_json::json!({"type": "object"}),
    }
}
