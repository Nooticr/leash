//! The host is everything Spina reaches outside itself: the model behind an
//! agent, the tools, the application's handlers. The runtime drives the
//! agent's loop itself, one model turn at a time, so every tool call passes
//! through it before it happens. A host only answers single questions.

use crate::ast::AgentDecl;
use serde_json::Value;

#[derive(Debug, Clone)]
pub struct ToolCall {
    pub id: String,
    /// The short name, as the task's `tools:` list writes it.
    pub name: String,
    pub args: Value,
}

#[derive(Debug, Clone)]
pub struct ToolResult {
    pub id: String,
    pub name: String,
    pub content: String,
    pub is_error: bool,
}

/// The conversation of one attempt, in a shape no provider owns.
#[derive(Debug, Clone)]
pub enum Msg {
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

/// One model turn: what the agent is told, what it has seen, what it may call.
pub struct TurnRequest<'c> {
    pub agent: &'c AgentDecl,
    pub path: &'c str,
    pub task: &'c str,
    pub attempt: u32,
    pub turn: u32,
    pub system: &'c str,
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
}

#[derive(Debug, Clone, Default)]
pub struct Turn {
    pub text: String,
    pub calls: Vec<ToolCall>,
    pub raw: Value,
    /// What the turn cost, as the provider counts it. 0 when it does not say.
    pub input_tokens: u64,
    pub output_tokens: u64,
}

/// What a handler receives when a hook says `call name`.
#[derive(Debug, Clone)]
pub struct Call {
    pub handler: String,
    /// `on error`, `on finalize`, `before`, `after`, `on event task.done`...
    pub hook: String,
    pub addr: String,
    pub path: String,
    /// `done` or `failed` in `on error` and `on finalize`; `running` elsewhere.
    pub status: String,
    pub reason: Option<String>,
    pub output: Option<Value>,
    /// Every value visible where the hook fired.
    pub scope: Value,
}

/// A host can be handed to another thread, and can make a second self for
/// work done at the same time.
pub trait Host: Send {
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
    /// One turn of an agent's model.
    fn turn(&mut self, req: &TurnRequest) -> Result<Turn, String>;
    /// How a tool is described to a model. `full` is `set.tool`.
    fn tool_spec(&mut self, full: &str) -> ToolSpec;
    fn tool(&mut self, full: &str, args: &Value) -> Result<Value, String>;
    /// A tool called for an agent, with the key that names this very call:
    /// the same step of the same run asking the same thing. A tool that writes
    /// can use it to do the thing once, however often it is asked.
    fn tool_keyed(&mut self, full: &str, args: &Value, _key: &str) -> Result<Value, String> {
        self.tool(full, args)
    }
    /// A model's verdict for `ensure judge "..."`. None: no judge answered.
    fn judge(
        &mut self,
        agent: &AgentDecl,
        task: &str,
        prompt: &str,
        output: &Value,
    ) -> Option<bool>;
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
