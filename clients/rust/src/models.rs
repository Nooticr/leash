//! What the server takes and answers, as it writes it (`src/serve.rs` and
//! `leash::status`). Every type keeps what it does not name in `extra`, so a
//! newer server that says more is still read.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::fmt;

/// The id of a run, as the server made it (`r…`, `sig-…`, `ready-…`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RunId(pub String);

impl RunId {
    /// The id as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for RunId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl AsRef<str> for RunId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl From<String> for RunId {
    fn from(s: String) -> Self {
        RunId(s)
    }
}

impl From<&str> for RunId {
    fn from(s: &str) -> Self {
        RunId(s.to_string())
    }
}

impl From<RunId> for String {
    fn from(r: RunId) -> Self {
        r.0
    }
}

/// Where a run stands.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum RunState {
    /// Accepted a moment ago: its journal has no line yet.
    #[default]
    Starting,
    /// Being played.
    Running,
    /// Waiting on a person (`pending`), a signal or a time (`wakes_at`).
    Waiting,
    /// Held back by the host: a locked tool changed (`reason` says which).
    Held,
    /// Paused by a person (`paused` says by whom and why): it goes on from
    /// where it was once it is resumed.
    Paused,
    /// Ended with its output.
    Done,
    /// Ended in failure (`reason` says why).
    Failed,
    /// Stopped (`cancelled` says by whom and why).
    Cancelled,
    /// A state this client does not know.
    Other(String),
}

impl RunState {
    /// The state as the server writes it.
    pub fn as_str(&self) -> &str {
        match self {
            RunState::Starting => "starting",
            RunState::Running => "running",
            RunState::Waiting => "waiting",
            RunState::Held => "held",
            RunState::Paused => "paused",
            RunState::Done => "done",
            RunState::Failed => "failed",
            RunState::Cancelled => "cancelled",
            RunState::Other(s) => s,
        }
    }

    /// Done, failed or cancelled: nothing more will happen to the run.
    pub fn is_ended(&self) -> bool {
        matches!(
            self,
            RunState::Done | RunState::Failed | RunState::Cancelled
        )
    }

    /// Ended, or waiting for something from outside (a person, a signal, a
    /// time), held or paused: the run will not move on its own right now.
    pub fn is_settled(&self) -> bool {
        self.is_ended() || matches!(self, RunState::Waiting | RunState::Held | RunState::Paused)
    }
}

impl From<String> for RunState {
    fn from(s: String) -> Self {
        match s.as_str() {
            "starting" => RunState::Starting,
            "running" => RunState::Running,
            "waiting" => RunState::Waiting,
            "held" => RunState::Held,
            "paused" => RunState::Paused,
            "done" => RunState::Done,
            "failed" => RunState::Failed,
            "cancelled" => RunState::Cancelled,
            _ => RunState::Other(s),
        }
    }
}

impl From<RunState> for String {
    fn from(s: RunState) -> Self {
        s.as_str().to_string()
    }
}

impl fmt::Display for RunState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

// ---- GET /health, GET /ready ----

/// `GET /health`: the process answers.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Health {
    /// `"ok"`.
    #[serde(default)]
    pub status: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// `GET /ready`: 200 once the program is loaded, the transport (if any) is
/// connected and the migration pass is done; 503 until then.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Readiness {
    /// Whether the server said 200.
    #[serde(skip)]
    pub ready: bool,
    /// `"ready"` or `"starting"`.
    #[serde(default)]
    pub status: String,
    /// What it still waits for (`"program: migration pass"`, `"care: transport"`).
    #[serde(default)]
    pub waiting_for: Vec<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

// ---- GET /workflows ----

/// `GET /workflows`: what the program can start, and its version.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Workflows {
    /// The fingerprint of the program the server holds.
    #[serde(default)]
    pub plan: String,
    #[serde(default)]
    pub workflows: Vec<WorkflowInfo>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// One workflow of the program.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WorkflowInfo {
    pub name: String,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub inputs: Vec<InputInfo>,
    /// The type of its result, as Leash writes it (`Text`, `Reply`, `[Text]`).
    #[serde(default)]
    pub output: String,
    /// Who may run, watch and decide in it; `None`: anyone.
    #[serde(default)]
    pub access: Option<Access>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// One input of a workflow.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct InputInfo {
    pub name: String,
    #[serde(rename = "type", default)]
    pub ty: String,
    /// It has no default: a run must be given it.
    #[serde(default)]
    pub required: bool,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// A workflow's `access { run: [...]  watch: [...]  decide: [...] }`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Access {
    #[serde(default)]
    pub run: Vec<String>,
    #[serde(default)]
    pub watch: Vec<String>,
    #[serde(default)]
    pub decide: Vec<String>,
}

// ---- POST /runs ----

/// `POST /runs`: a run to begin. Built with [`StartRun::new`] and its
/// setters; the role is the client's ([`crate::Client::as_role`]) unless
/// [`StartRun::as_role`] says another.
#[derive(Debug, Clone, Default)]
pub struct StartRun {
    /// The workflow; `None`: the program's only (or `main`) workflow.
    pub workflow: Option<String>,
    /// Its inputs, by name.
    pub inputs: Value,
    /// The run's context (`use context`), if the workflow reads one.
    pub context: Value,
    /// The role it is begun as; `None`: the client's.
    pub role: Option<String>,
    /// The person who started it, by name: on the run's first line.
    pub who: Option<String>,
    /// The tenant it is for; `None`: the client's (or the default tenant).
    pub tenant: Option<String>,
    /// An idempotency key: sent again under the same key (a retry after a
    /// lost answer), the start gives back the run it began the first time.
    pub key: Option<String>,
}

impl StartRun {
    /// A run of this workflow, with no inputs yet.
    pub fn new(workflow: impl Into<String>) -> Self {
        StartRun {
            workflow: Some(workflow.into()),
            ..Default::default()
        }
    }

    /// A run of the program's default workflow.
    pub fn default_workflow() -> Self {
        StartRun::default()
    }

    /// Its inputs: any value that serializes to a JSON object.
    pub fn inputs(mut self, inputs: impl Serialize) -> Self {
        self.inputs = serde_json::to_value(inputs).unwrap_or(Value::Null);
        self
    }

    /// Its context.
    pub fn context(mut self, context: impl Serialize) -> Self {
        self.context = serde_json::to_value(context).unwrap_or(Value::Null);
        self
    }

    /// The role it is begun as, for this run only.
    pub fn as_role(mut self, role: impl Into<String>) -> Self {
        self.role = Some(role.into());
        self
    }

    /// Who started it, by name.
    pub fn who(mut self, who: impl Into<String>) -> Self {
        self.who = Some(who.into());
        self
    }

    /// The tenant it is for.
    pub fn tenant(mut self, tenant: impl Into<String>) -> Self {
        self.tenant = Some(tenant.into());
        self
    }

    /// Its idempotency key (`Idempotency-Key`): with one, the start is safe
    /// to send again, and the client does when the server cannot be reached.
    pub fn key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }
}

/// What `POST /runs` answers (201; 200 when a key already began it).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Started {
    pub id: RunId,
    #[serde(default)]
    pub workflow: String,
    /// The version of the program the run is on.
    #[serde(default)]
    pub plan: String,
    /// `false` when an idempotency key had already begun this run.
    #[serde(default = "yes")]
    pub new: bool,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

fn yes() -> bool {
    true
}

// ---- GET /runs/{id} ----

/// `GET /runs/{id}`: where a run stands, every step, what it waits for, what
/// it cost. Also the answer of a cancel.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RunStatus {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub state: RunState,
    #[serde(default)]
    pub workflow: Option<String>,
    /// The version of the program the run is on.
    #[serde(default)]
    pub plan: Option<String>,
    /// Whether that version is the newest the server holds.
    #[serde(default)]
    pub newest: bool,
    #[serde(default)]
    pub newest_plan: Option<String>,
    /// Whether the version of the program it is on is kept beside the runs.
    #[serde(default)]
    pub kept: bool,
    /// How many events its journal holds.
    #[serde(default)]
    pub events: u64,
    #[serde(default)]
    pub cost: Cost,
    #[serde(default)]
    pub steps: Vec<Step>,
    /// What began it: a signal, a schedule, a queue (`null` for a call).
    #[serde(default)]
    pub origin: Value,
    /// Lines of the journal that are not events (what a crash cut).
    #[serde(default)]
    pub unread_lines: u64,
    /// The open questions put to people.
    #[serde(default)]
    pub pending: Vec<Question>,
    /// When a parked `wait` (or a wait for a signal) goes on, in ms since the epoch.
    #[serde(default)]
    pub wakes_at: Option<u64>,
    /// The signals it waits for.
    #[serde(default)]
    pub waits_for: Vec<Value>,
    /// The `follow`s under way.
    #[serde(default)]
    pub follows: Vec<Value>,
    /// The workflow's result, when done.
    #[serde(default)]
    pub output: Value,
    /// Why it failed, was held or was stopped.
    #[serde(default)]
    pub reason: Value,
    /// By whom and why it was stopped.
    #[serde(default)]
    pub cancelled: Option<Cancelled>,
    /// Told to stop, and whoever plays it has not got there yet.
    #[serde(default)]
    pub cancelling: bool,
    /// What holds it, if a person paused it, its workflow or the program.
    #[serde(default)]
    pub paused: Option<Paused>,
    /// The tasks an agent is at: those that can be told something.
    #[serde(default)]
    pub at_work: Vec<AtWork>,
    /// What people said to its agents, and who read it.
    #[serde(default)]
    pub told: Vec<Told>,
    /// What the run took, as it was handed in, that no check read.
    #[serde(default)]
    pub unchecked: Value,
    /// The workflows its agents started as tools.
    #[serde(default)]
    pub calls: Vec<Value>,
    /// After a cancel with `spawned`: the runs it began that were told too.
    #[serde(default)]
    pub spawned: Option<Vec<String>>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl RunStatus {
    /// The result, read as `T`, when the run is done.
    pub fn output_as<T: serde::de::DeserializeOwned>(&self) -> Option<T> {
        if self.state != RunState::Done {
            return None;
        }
        serde_json::from_value(self.output.clone()).ok()
    }

    /// Why it failed, was held or stopped, as text.
    pub fn reason_text(&self) -> Option<String> {
        match &self.reason {
            Value::Null => None,
            Value::String(s) => Some(s.clone()),
            v => Some(v.to_string()),
        }
    }

    /// The open questions a role may answer.
    pub fn questions_for<'a>(&'a self, role: &'a str) -> impl Iterator<Item = &'a Question> + 'a {
        self.pending
            .iter()
            .filter(move |q| q.roles.iter().any(|r| r == role))
    }
}

/// What a run cost so far, counted from its own record.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Cost {
    /// Money, by currency, as a decimal text (`"0.012300"`).
    #[serde(default)]
    pub money: BTreeMap<String, String>,
    #[serde(default)]
    pub model_turns: u64,
    #[serde(default)]
    pub input_tokens: u64,
    #[serde(default)]
    pub output_tokens: u64,
    #[serde(default)]
    pub cache_read: u64,
    #[serde(default)]
    pub cache_write: u64,
    #[serde(default)]
    pub tool_calls: u64,
    #[serde(default)]
    pub attempts_refused: u64,
    /// Refused attempts by kind of failure.
    #[serde(default)]
    pub failures: BTreeMap<String, u64>,
    #[serde(default)]
    pub tools_broken: Vec<Value>,
    #[serde(default)]
    pub busy_ms: u64,
    #[serde(default)]
    pub model_ms: u64,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// One step of a run.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Step {
    /// Its address in the run (`1.2`).
    #[serde(default)]
    pub addr: String,
    /// Its path by name (`reply/write`).
    #[serde(default)]
    pub path: String,
    /// `running`, `retrying`, `waiting`, `done`, `failed`, `cancelled`.
    #[serde(default)]
    pub state: String,
    /// Its last failure, when retrying or failed.
    #[serde(default)]
    pub failure: Option<Failure>,
    /// When it is a workflow an agent started as a tool.
    #[serde(default)]
    pub call: Option<Value>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// The last failure of a step.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Failure {
    /// The kind (`auth`, `output`, `timeout`, ...).
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub reason: Value,
}

/// Who stopped a run, and why.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Cancelled {
    #[serde(default)]
    pub by: Value,
    #[serde(default)]
    pub reason: Value,
}

/// A task an agent is at.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AtWork {
    #[serde(default)]
    pub addr: String,
    #[serde(default)]
    pub path: String,
    /// Its name.
    #[serde(default)]
    pub step: String,
}

/// What a person said to agents at work.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Told {
    #[serde(default)]
    pub by: Value,
    #[serde(default)]
    pub who: Value,
    #[serde(default)]
    pub text: String,
    /// When, in ms since the epoch.
    #[serde(default)]
    pub at: u64,
    /// The addresses of the tasks it was for.
    #[serde(default)]
    pub to: Vec<String>,
    /// Each task that read it: `step`, `addr`, `attempt`, `turn`.
    #[serde(default)]
    pub read: Vec<Value>,
}

/// Who paused what, and why.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Paused {
    #[serde(default)]
    pub by: Value,
    #[serde(default)]
    pub reason: Value,
    /// Since when, in ms since the epoch.
    #[serde(default)]
    pub at: Option<u64>,
    /// `run`, `workflow` or `program`.
    #[serde(default)]
    pub of: String,
    /// Which run or workflow.
    #[serde(default)]
    pub name: Option<String>,
}

/// A question a run put to people (`ask`), open until answered.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Question {
    /// What an answer names as `ask`.
    pub id: String,
    /// The how-manyeth time it was asked (a question asked again).
    #[serde(default)]
    pub n: u64,
    /// The roles that may answer it (a backup's among them once it went to it).
    #[serde(default)]
    pub roles: Vec<String>,
    #[serde(default)]
    pub message: String,
    /// The answers it takes (`approve`, `reject`, `retry`, `provide`, `abort`...).
    #[serde(default)]
    pub choices: Vec<String>,
    /// What the person is shown to decide on.
    #[serde(default)]
    pub context: Value,
    /// When it was asked, in ms since the epoch.
    #[serde(default)]
    pub at: Option<u64>,
    /// The role it went to after its time ran out (`else admin after 4h`).
    #[serde(default)]
    pub backup: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

// ---- GET /runs ----

/// Which runs `GET /runs` lists.
#[derive(Debug, Clone, Default)]
pub struct RunsFilter {
    /// Only the runs in this state.
    pub state: Option<RunState>,
    /// Only the runs in which an agent started this workflow as a tool,
    /// each with its calls.
    pub called: Option<String>,
}

impl RunsFilter {
    /// Every run the role may watch.
    pub fn all() -> Self {
        Self::default()
    }

    /// Only those in one state.
    pub fn state(mut self, state: RunState) -> Self {
        self.state = Some(state);
        self
    }

    /// Only those that called this workflow as a tool.
    pub fn called(mut self, workflow: impl Into<String>) -> Self {
        self.called = Some(workflow.into());
        self
    }
}

/// One run of `GET /runs`, the oldest first.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RunSummary {
    pub id: RunId,
    #[serde(default)]
    pub workflow: Option<String>,
    #[serde(default)]
    pub state: RunState,
    #[serde(default)]
    pub events: u64,
    #[serde(default)]
    pub plan: Option<String>,
    #[serde(default)]
    pub newest: bool,
    /// How many questions it waits on.
    #[serde(default)]
    pub waiting_on: u64,
    #[serde(default)]
    pub cost: Cost,
    /// With [`RunsFilter::called`]: the calls.
    #[serde(default)]
    pub calls: Option<Vec<Value>>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct RunsList {
    #[serde(default)]
    pub runs: Vec<RunSummary>,
}

// ---- POST /runs/{id}/answers ----

/// `POST /runs/{id}/answers`: an answer to a question of a run.
#[derive(Debug, Clone, Default)]
pub struct Answer {
    /// The question's id ([`Question::id`]).
    pub ask: String,
    /// One of its choices.
    pub answer: String,
    /// What goes with it (`provide`, a field to fill).
    pub value: Option<Value>,
    /// With `approve`, where the question takes them (its `context.edits`):
    /// the inputs of the call changed before it is let through.
    pub edits: Option<Value>,
    /// The role answering; `None`: the client's.
    pub role: Option<String>,
    /// The person answering, by name.
    pub who: Option<String>,
    /// Answer so from now on (an adjustable rule, §8).
    pub always: bool,
    /// With `always`: the condition it holds under.
    pub when: Option<String>,
}

impl Answer {
    /// This answer to that question.
    pub fn new(ask: impl Into<String>, answer: impl Into<String>) -> Self {
        Answer {
            ask: ask.into(),
            answer: answer.into(),
            ..Default::default()
        }
    }

    /// `approve`.
    pub fn approve(ask: impl Into<String>) -> Self {
        Self::new(ask, "approve")
    }

    /// `reject`.
    pub fn reject(ask: impl Into<String>) -> Self {
        Self::new(ask, "reject")
    }

    pub fn value(mut self, value: impl Serialize) -> Self {
        self.value = serde_json::to_value(value).ok();
        self
    }

    /// The call let through with these inputs changed (`null` drops one).
    pub fn edits(mut self, edits: impl Serialize) -> Self {
        self.edits = serde_json::to_value(edits).ok();
        self
    }

    pub fn as_role(mut self, role: impl Into<String>) -> Self {
        self.role = Some(role.into());
        self
    }

    pub fn who(mut self, who: impl Into<String>) -> Self {
        self.who = Some(who.into());
        self
    }

    pub fn always(mut self, when: Option<String>) -> Self {
        self.always = true;
        self.when = when;
        self
    }
}

// ---- POST /signals ----

/// `POST /signals`: something happened outside.
#[derive(Debug, Clone, Default)]
pub struct Signal {
    pub name: String,
    pub value: Value,
    /// The sender's own name for the event: sent again under the same id, it
    /// begins nothing again (`Idempotency-Key`).
    pub id: Option<String>,
    /// The role it is said as; `None`: the client's.
    pub role: Option<String>,
    /// The tenant it is for; `None`: the client's.
    pub tenant: Option<String>,
}

impl Signal {
    pub fn new(name: impl Into<String>, value: impl Serialize) -> Self {
        Signal {
            name: name.into(),
            value: serde_json::to_value(value).unwrap_or(Value::Null),
            ..Default::default()
        }
    }

    /// Its id: a retry under the same id is recognised.
    pub fn id(mut self, id: impl Into<String>) -> Self {
        self.id = Some(id.into());
        self
    }

    pub fn as_role(mut self, role: impl Into<String>) -> Self {
        self.role = Some(role.into());
        self
    }

    pub fn tenant(mut self, tenant: impl Into<String>) -> Self {
        self.tenant = Some(tenant.into());
        self
    }
}

/// What `POST /signals` answers: 201, or 200 for a signal already received.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SignalReceipt {
    #[serde(default)]
    pub signal: String,
    /// Its id, as given or as the server made it.
    #[serde(default)]
    pub id: String,
    /// When it was received (RFC 3339).
    #[serde(default)]
    pub at: Option<String>,
    /// Already received under this id: nothing was begun again.
    #[serde(default)]
    pub duplicate: bool,
    /// The runs it began.
    #[serde(default)]
    pub begun: Vec<BegunRun>,
    /// The runs that waited for it, played now.
    #[serde(default)]
    pub woke: Vec<String>,
    #[serde(default)]
    pub skipped: Vec<Value>,
    #[serde(default)]
    pub gathered: Vec<Value>,
    #[serde(default)]
    pub urgent: Vec<Value>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// A run a signal began.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BegunRun {
    pub workflow: String,
    pub id: RunId,
}

// ---- GET /tenants ----

/// A tenant: its profile, its runs by state, its quota used.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Tenant {
    pub id: String,
    #[serde(default)]
    pub folder: Option<String>,
    #[serde(default)]
    pub exists: bool,
    #[serde(default)]
    pub serving: bool,
    #[serde(default)]
    pub profile: Value,
    /// `{"total": n, "<state>": n, ...}`.
    #[serde(default)]
    pub runs: BTreeMap<String, u64>,
    #[serde(default)]
    pub quota: Vec<QuotaUse>,
    /// Set when the id itself is refused.
    #[serde(default)]
    pub error: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// One quota of a tenant, and how much of it is used.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct QuotaUse {
    #[serde(default)]
    pub runs_per: String,
    #[serde(default)]
    pub used: u64,
    #[serde(default)]
    pub most: u64,
}

#[derive(Debug, Deserialize)]
pub(crate) struct TenantsList {
    #[serde(default)]
    pub tenants: Vec<Tenant>,
}

// ---- GET /rules ----

/// A rule the owner can adjust (§8).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Rule {
    pub name: String,
    /// What it is for (a tool, a set of tools, ...).
    #[serde(rename = "for", default)]
    pub target: Value,
    #[serde(default)]
    pub tools: Value,
    /// The rule as the code says it.
    #[serde(default)]
    pub code: Vec<Value>,
    /// How far it may be changed.
    #[serde(default)]
    pub may_change: Vec<Value>,
    /// What is set now, entry by entry.
    #[serde(default)]
    pub set: Vec<Value>,
    #[serde(default)]
    pub now: Value,
    #[serde(default)]
    pub version: u64,
    #[serde(default)]
    pub history: Vec<Value>,
    #[serde(default)]
    pub scopes: Vec<Value>,
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct RulesList {
    #[serde(default)]
    pub rules: Vec<Rule>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_starting_run_reads() {
        let s: RunStatus = serde_json::from_value(json!({
            "state": "starting", "events": 0, "steps": [], "pending": [],
            "id": "r1", "newest": false, "newest_plan": "abc"
        }))
        .unwrap();
        assert_eq!(s.state, RunState::Starting);
        assert!(!s.state.is_settled());
    }

    #[test]
    fn an_unknown_state_and_unknown_fields_are_kept() {
        let s: RunStatus =
            serde_json::from_value(json!({"state": "pondering", "novel": 1})).unwrap();
        assert_eq!(s.state, RunState::Other("pondering".into()));
        assert_eq!(s.extra["novel"], 1);
        assert_eq!(serde_json::to_value(&s.state).unwrap(), "pondering");
    }
}
