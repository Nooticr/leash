//! The syntax tree. One file holds imports from the host (tools, roles,
//! context), type declarations and top-level workflows.

use serde_json::Value;

#[derive(Debug, Clone, PartialEq)]
pub enum Type {
    Text,
    Int,
    Bool,
    Url,
    /// The answer to an `ask` step: approved or rejected by a human.
    Approval,
    List(Box<Type>),
    Named(String),
}

#[derive(Debug, Clone)]
pub enum Expr {
    Lit(Value),
    Str(Vec<Part>),
    Var(String),
    Field(Box<Expr>, String),
    Call(Box<Expr>, String, Vec<Arg>),
    Not(Box<Expr>),
    Neg(Box<Expr>),
    Binary(Box<Expr>, &'static str, Box<Expr>),
    Struct(String, Vec<StructItem>),
    List(Vec<Expr>),
    /// `check tool(args)`: the runtime itself calls a tool to verify a result.
    Check(String, Vec<Expr>),
}

#[derive(Debug, Clone)]
pub enum Arg {
    Expr(Expr),
    Lambda(String, Expr),
}

#[derive(Debug, Clone)]
pub enum Part {
    Lit(String),
    Expr(Expr),
}

#[derive(Debug, Clone)]
pub enum StructItem {
    Spread(Expr),
    Field(String, Expr),
}

#[derive(Debug, Clone)]
pub enum Ensure {
    /// A pure expression over the output, with its source text for the journal.
    Expr(Expr, String),
    /// A model's verdict. The weakest check: a task cannot rest on it alone.
    Judge(Vec<Part>, String),
}

impl Ensure {
    pub fn src(&self) -> String {
        match self {
            Ensure::Expr(_, s) => s.clone(),
            Ensure::Judge(_, s) => format!("judge \"{s}\""),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Autonomy {
    Auto,
    Notify,
    Ask,
}

impl Autonomy {
    pub fn name(self) -> &'static str {
        match self {
            Autonomy::Auto => "auto",
            Autonomy::Notify => "notify",
            Autonomy::Ask => "ask",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Choice {
    Retry,
    Provide,
    Abort,
}

impl Choice {
    pub fn name(&self) -> &'static str {
        match self {
            Choice::Retry => "retry",
            Choice::Provide => "provide",
            Choice::Abort => "abort",
        }
    }
}

#[derive(Debug, Clone)]
pub enum Action {
    Log(String),
    Notify(String, Vec<Part>),
    Retry(u32),
    Ask(String, Vec<Part>, Vec<Choice>),
    Abort,
    /// Hands control to a Rust closure the host registered under this name.
    Call(String),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Target {
    Task,
    Workflow,
}

#[derive(Debug, Clone)]
pub enum Hook {
    Before(Target, Vec<Action>),
    After(Target, Vec<Action>),
    OnFail(Vec<Action>, usize),
    OnEvent(String, Vec<Action>),
    /// The workflow that declares it ended `failed`.
    OnError(Vec<Action>),
    /// The workflow that declares it ended, `done` or `failed`. Never while it waits.
    OnFinalize(Vec<Action>),
    /// Pattern over the full tool name, the condition, its source text.
    Gate(String, Expr, String),
}

#[derive(Debug, Clone, Default)]
pub struct Budget {
    pub credits: Option<i64>,
    pub time: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Access {
    pub run: Vec<String>,
    pub watch: Vec<String>,
    pub decide: Vec<String>,
    pub line: usize,
}

#[derive(Debug, Clone, Default)]
pub struct Body {
    pub label: Option<String>,
    /// The system prompt every task below receives, outermost first.
    pub system: Option<Vec<Part>>,
    pub budget: Option<Budget>,
    pub access: Option<Access>,
    pub autonomy: Option<Autonomy>,
    pub hooks: Vec<Hook>,
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone)]
pub struct Param {
    pub name: String,
    pub ty: Type,
    pub default: Option<Expr>,
}

#[derive(Debug, Clone)]
pub struct Workflow {
    pub name: String,
    pub params: Vec<Param>,
    pub out_name: Option<String>,
    pub out_type: Type,
    pub body: Body,
    pub line: usize,
    /// Position among its parent's steps; the plan address is built from it.
    pub num: usize,
}

#[derive(Debug, Clone)]
pub struct Task {
    pub name: String,
    pub out_name: String,
    pub out_type: Type,
    pub label: Option<String>,
    pub system: Option<Vec<Part>>,
    pub goal: Vec<Part>,
    pub tools: Vec<String>,
    pub autonomy: Option<Autonomy>,
    pub ensures: Vec<Ensure>,
    pub on_fail: Option<Vec<Action>>,
    pub line: usize,
    pub num: usize,
}

#[derive(Debug, Clone)]
pub struct Run {
    pub target: String,
    pub args: Vec<Expr>,
    pub out_name: String,
    pub line: usize,
    pub num: usize,
}

#[derive(Debug, Clone)]
pub struct AskStep {
    pub role: String,
    pub out_name: String,
    pub out_type: Type,
    pub label: Option<String>,
    pub show: Option<Expr>,
    pub timeout: Option<(String, Vec<Action>)>,
    pub line: usize,
    pub num: usize,
}

#[derive(Debug, Clone)]
pub struct For {
    pub bind: Option<String>,
    pub var: String,
    pub iter: Expr,
    pub parallel: Option<i64>,
    pub steps: Vec<Step>,
    pub line: usize,
}

#[derive(Debug, Clone)]
pub enum Step {
    Task(Task),
    Workflow(Workflow),
    Run(Run),
    Ask(AskStep),
    For(For),
    Ensure(Ensure, usize),
    Return(Expr, usize),
    Yield(Expr, usize),
}

#[derive(Debug, Clone)]
pub struct TypeDecl {
    pub name: String,
    pub fields: Vec<(String, Type)>,
    pub line: usize,
}

#[derive(Debug, Clone, Default)]
pub struct File {
    /// (namespace, tool names): `use tools linkedin { search_people }`.
    pub tools: Vec<(String, Vec<String>)>,
    pub roles: Vec<String>,
    pub context: Vec<String>,
    /// Names of Rust closures a `call` may reach: `use handlers { ... }`.
    pub handlers: Vec<String>,
    pub types: Vec<TypeDecl>,
    pub workflows: Vec<Workflow>,
}

impl File {
    pub fn workflow(&self, name: &str) -> Option<&Workflow> {
        self.workflows.iter().find(|w| w.name == name)
    }
    pub fn type_decl(&self, name: &str) -> Option<&TypeDecl> {
        self.types.iter().find(|t| t.name == name)
    }
    /// `search_people` -> `linkedin.search_people`.
    pub fn full_tool(&self, short: &str) -> Option<String> {
        self.tools
            .iter()
            .find(|(_, names)| names.iter().any(|n| n == short))
            .map(|(ns, _)| format!("{ns}.{short}"))
    }
}
