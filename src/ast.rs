//! The syntax tree. One file holds imports from the host (tools, roles,
//! context), type declarations and top-level workflows.

use serde_json::Value;

#[derive(Debug, Clone, PartialEq)]
pub enum Type {
    Text,
    Int,
    /// A number that need not be whole, worked out in decimal.
    Number,
    Bool,
    Url,
    /// An amount of money with its currency (`18.50 EUR`): exact, and
    /// never put together with an amount in another one (see `money`).
    Money,
    /// How long something lasts (`90s`, `1h30m`), held as the text that
    /// writes it (see `span`).
    Duration,
    /// A key or a token that the run is given, held as a name that says
    /// nothing of it (see `secrets`).
    Secret,
    /// Any JSON value, for what the program writes no type for (see `json`).
    Json,
    /// A recording, by the path of its file: what a model that reads a
    /// text aloud hands in, and what one that writes down speech is given.
    Audio,
    /// A picture, by the path of its file.
    Image,
    /// A video, by the path of its file (`.mp4`, `.mov`, `.webm`...).
    Video,
    /// A document, by the path of its file: a PDF, an office file, or a
    /// file of text (`.pdf`, `.docx`, `.md`, `.csv`, `.json`...).
    Document,
    /// A 3D model, by the path of its file (`.gltf`, `.glb`, `.obj`,
    /// `.stl`, `.ply`, `.usdz`).
    Model3D,
    /// Any file, by its path.
    File,
    /// The answer to an `ask` step: approved or rejected by a human.
    Approval,
    /// An agent as a value: which one, and what it was given. Handed to a
    /// workflow, kept in a list or a record, chosen by a task or a person,
    /// and named where an agent works (`agent:`, `by:`, `escalate to`).
    Agent,
    List(Box<Type>),
    /// `Map<Text, T>`: values of one type, each under a text of its own,
    /// in the order the keys came. Held as a JSON object.
    Map(Box<Type>),
    /// `Text?`: a value of that type, or none.
    Optional(Box<Type>),
    /// A declared type by its name. One made from a type that takes types
    /// (`Page<Lead>`) is a type of its own, named as it is written.
    Named(String),
    /// `(Int, Text)`: a few values side by side, each of its own type.
    Tuple(Vec<Type>),
    /// `T`, inside the declaration that takes it: whatever type it is
    /// given where the declaration is used.
    Param(String),
}

impl Type {
    /// What `none` is before anything says what it could have been.
    pub fn nothing() -> Type {
        Type::Optional(Box::new(Type::Named(String::new())))
    }
    /// A part of a type nothing has said yet: the `E` of `Ok(3)`.
    pub fn hole() -> Type {
        Type::Named(String::new())
    }
    pub fn is_hole(&self) -> bool {
        matches!(self, Type::Named(n) if n.is_empty())
    }
    /// The type with every `T` it mentions put for what it stands for. A
    /// type made from one that takes types is named again with them
    /// (`Page<T>` becomes `Page<Lead>`) and put on the list of those made.
    pub fn with(&self, given: &[(String, Type)], made: &mut Applied) -> Type {
        match self {
            Type::Param(p) => given
                .iter()
                .find(|(n, _)| n == p)
                .map(|(_, t)| t.clone())
                .unwrap_or_else(|| self.clone()),
            Type::List(i) => Type::List(Box::new(i.with(given, made))),
            Type::Map(i) => Type::Map(Box::new(i.with(given, made))),
            // `T?` where `T` is itself a `Text?`: still one `?`.
            Type::Optional(i) => match i.with(given, made) {
                inner @ Type::Optional(_) => inner,
                inner => Type::Optional(Box::new(inner)),
            },
            Type::Tuple(parts) => Type::Tuple(parts.iter().map(|t| t.with(given, made)).collect()),
            Type::Named(n) => match made.get(n).cloned() {
                Some((base, args)) => {
                    let args: Vec<Type> = args.iter().map(|t| t.with(given, made)).collect();
                    apply(&base, args, made)
                }
                None => self.clone(),
            },
            other => other.clone(),
        }
    }
    /// Whether a `T` is still somewhere in it.
    pub fn open(&self, made: &Applied) -> bool {
        match self {
            Type::Param(_) => true,
            Type::List(i) | Type::Map(i) | Type::Optional(i) => i.open(made),
            Type::Tuple(parts) => parts.iter().any(|t| t.open(made)),
            Type::Named(n) => made
                .get(n)
                .is_some_and(|(_, args)| args.iter().any(|t| t.open(made))),
            _ => false,
        }
    }
    pub fn is_nothing(&self) -> bool {
        matches!(self, Type::Optional(inner) if matches!(&**inner, Type::Named(n) if n.is_empty()))
    }
    /// The type with its `?` taken off, if it has one.
    pub fn solid(&self) -> &Type {
        match self {
            Type::Optional(inner) => inner,
            other => other,
        }
    }
}

/// The types made from a type that takes types, by the name each is
/// written under: which type, given what.
pub type Applied = std::collections::BTreeMap<String, (String, Vec<Type>)>;

/// `Page` given `Lead`: the type `Page<Lead>`, put on the list of those made.
pub fn apply(base: &str, args: Vec<Type>, made: &mut Applied) -> Type {
    let name = format!(
        "{base}<{}>",
        args.iter()
            .map(crate::expr::type_name)
            .collect::<Vec<_>>()
            .join(", ")
    );
    made.entry(name.clone())
        .or_insert_with(|| (base.to_string(), args));
    Type::Named(name)
}

/// `{ let half = n / 2  half + 1 }`: names given along the way, then the
/// value. What an `fn`, a branch of an `if` and an arm of a `match` hold.
#[derive(Debug, Clone)]
pub struct Block {
    pub lets: Vec<(String, Expr)>,
    pub value: Expr,
}

/// What an arm of a `match` takes.
#[derive(Debug, Clone, PartialEq)]
pub enum Pattern {
    /// `_`: anything.
    Wild,
    /// `other`: anything, under that name.
    Bind(String),
    /// `"billing"`, `3`, `true`, `none`.
    Lit(Value),
    /// `Sent(to, at: _)`, `Skipped`: one shape of an `enum`, and what its
    /// parts must be in turn, in order or by name.
    Variant(String, Vec<(Option<String>, Pattern)>),
    /// `(0, name)`: a few values side by side, each taken in turn.
    Tuple(Vec<Pattern>),
}

impl Pattern {
    /// Every name the pattern gives a value to.
    pub fn binds(&self, out: &mut Vec<String>) {
        match self {
            Pattern::Bind(n) => out.push(n.clone()),
            Pattern::Variant(_, parts) => parts.iter().for_each(|(_, p)| p.binds(out)),
            Pattern::Tuple(parts) => parts.iter().for_each(|p| p.binds(out)),
            Pattern::Wild | Pattern::Lit(_) => {}
        }
    }
    /// Takes whatever it is shown.
    pub fn takes_all(&self) -> bool {
        match self {
            Pattern::Wild | Pattern::Bind(_) => true,
            Pattern::Tuple(parts) => parts.iter().all(Pattern::takes_all),
            _ => false,
        }
    }
}

/// `"bug" | "question" if urgent => 2`
#[derive(Debug, Clone)]
pub struct Arm {
    pub pats: Vec<Pattern>,
    pub guard: Option<Expr>,
    pub body: Block,
    pub line: usize,
    /// The line of the `match` the arm is of, when it is a value (0 for
    /// the arms the parser writes itself): what is said of the whole
    /// `match` is said there.
    pub head: usize,
}

impl Arm {
    pub fn binds(&self) -> Vec<String> {
        let mut out = vec![];
        if let Some(p) = self.pats.first() {
            p.binds(&mut out);
        }
        out
    }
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
    /// `(lead, 3)`: a few values side by side.
    Tuple(Vec<Expr>),
    /// `check tool(name: value)`: the runtime itself calls a tool to verify a result.
    Check(String, Vec<(String, Expr)>),
    /// `name(a, b)`: a `rule` of the file, asked about these values.
    Rule(String, Vec<Expr>),
    /// `senior(company, effort: "high")`: an agent, given a value by name.
    /// The value it makes is that agent with what it is given. An `fn`
    /// or a shape of an `enum` given a value by name is read as this too,
    /// and told apart by its name.
    Agent(AgentRef),
    /// `if n > 10 { "many" } else { "few" }`: one value or the other.
    If(Box<Expr>, Box<Block>, Box<Block>),
    /// `match kind { "bug" => 2  _ => 1 }`: the value of the first arm
    /// that takes it. With a number, the engine wrote it for a `match`
    /// among the steps of a workflow: that many arms, the first ones, are
    /// already ruled out, and nothing is asked of the rest but their value.
    Match(Box<Expr>, Vec<Arm>, Option<usize>),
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

/// Who judges, when not the agent that did the task: `by expert`, or
/// `by [expert, critic, checker] quorum 2`, or `by [haiku, sonnet] cascade`.
#[derive(Debug, Clone)]
pub struct JudgeBy {
    pub agents: Vec<AgentRef>,
    /// How many must say yes. Left out, all of them.
    pub quorum: Option<u32>,
    /// Written as a list (`[a, b]`), even a list of one.
    pub listed: bool,
    /// `rubric brand_voice`: each criterion of the named rubric is judged,
    /// instead of one question. With no `by`, `agents` is empty and the
    /// agent that wrote the result judges.
    pub rubric: Option<String>,
    pub line: usize,
    /// `cascade`: the cheap judge first, the next only when it says no or is
    /// unsure; the last one asked decides. Not with a `quorum`.
    pub cascade: bool,
    /// `with [frame1, frame2]`: what the judge is shown besides the result,
    /// as the expression and its source text.
    pub with: Option<(Expr, String)>,
    /// `sample 10%`, `sample every 10`: once the step has a trusted record,
    /// only a share of its runs are judged.
    pub sample: Option<Sample>,
}

/// How much of a judged step is judged once it has a record: a share of
/// the runs (`sample 10%`) or one run in so many (`sample every 10`), after
/// `after` judged runs in a row that passed, and for `window` runs back at
/// every run once a judge has said no.
#[derive(Debug, Clone, PartialEq)]
pub struct Sample {
    pub share: SampleShare,
    pub after: u32,
    pub window: u32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SampleShare {
    /// A percentage, 1 to 99.
    Percent(u32),
    /// One run in this many, 2 or more.
    Every(u32),
}

pub const SAMPLE_AFTER: u32 = 10;
pub const SAMPLE_WINDOW: u32 = 20;

impl Sample {
    pub fn spelled(&self) -> String {
        let share = match self.share {
            SampleShare::Percent(p) => format!("{p}%"),
            SampleShare::Every(n) => format!("every {n}"),
        };
        let mut out = format!("sample {share}");
        if self.after != SAMPLE_AFTER {
            out.push_str(&format!(" after {}", self.after));
        }
        if self.window != SAMPLE_WINDOW {
            out.push_str(&format!(" back {}", self.window));
        }
        out
    }
}

impl JudgeBy {
    pub fn needed(&self) -> usize {
        self.quorum.map(|q| q as usize).unwrap_or(self.agents.len())
    }
    pub fn spelled(&self) -> String {
        let names: Vec<String> = self.agents.iter().map(|a| a.spelled()).collect();
        let who = if self.listed {
            format!("[{}]", names.join(", "))
        } else {
            names.join(", ")
        };
        let who = match (self.quorum, self.cascade) {
            (Some(q), _) => format!("{who} quorum {q}"),
            (None, true) => format!("{who} cascade"),
            (None, false) => who,
        };
        match (&self.rubric, self.agents.is_empty()) {
            (Some(r), true) => format!("rubric {r}"),
            (Some(r), false) => format!("{who} rubric {r}"),
            (None, _) => who,
        }
    }
    /// What is written after the criterion: `with [...]`, `sample ...`.
    pub fn tail(&self) -> String {
        let mut out = String::new();
        if let Some((_, src)) = &self.with {
            out.push_str(&format!(" with {src}"));
        }
        if let Some(s) = &self.sample {
            out.push_str(&format!(" {}", s.spelled()));
        }
        out
    }
}

/// `best of 3 by expert "the strongest first line"`: a task that makes
/// several candidates and has an agent pick the best, instead of a yes or a
/// no. The candidates must pass the task's computed checks first.
#[derive(Debug, Clone)]
pub struct BestOf {
    pub count: u32,
    pub by: AgentRef,
    pub prompt: Vec<Part>,
    pub text: String,
    pub line: usize,
}

#[derive(Debug, Clone)]
pub enum Ensure {
    /// A pure expression over the output, with its source text for the
    /// journal, and what it means in plain words when the program says so
    /// (`ensure line.words <= 5 else "at most five words"`).
    Expr(Expr, String, Option<Vec<Part>>),
    /// A model's verdict. The weakest check: a task cannot rest on it alone.
    /// `ensure judge by expert "the reply is polite" else "be gentler"`: the
    /// criterion with its source text, the agent that judges (the task's own
    /// when none is named: an agent of the program or a value that holds
    /// one), and what the producing agent is told besides the judge's reason.
    Judge(Vec<Part>, String, Option<JudgeBy>, Option<Vec<Part>>),
    /// `should note.words <= 400 else "at most 400 words"`: a wish, not a
    /// condition. The agent is told it with the checks; a result that passes
    /// every `ensure` and not this is asked for once more, in the same
    /// conversation, and then taken as it is, which the journal says
    /// (`should.unmet`). It refuses nothing and spends no attempt.
    Should(Expr, String, Option<Vec<Part>>),
}

impl Ensure {
    /// A `should`: what refuses nothing.
    pub fn soft(&self) -> bool {
        matches!(self, Ensure::Should(..))
    }
    /// What the check means in the program's own words, when it says so.
    pub fn words(&self) -> Option<&[Part]> {
        match self {
            Ensure::Expr(_, _, Some(words))
            | Ensure::Judge(_, _, _, Some(words))
            | Ensure::Should(_, _, Some(words)) => Some(words),
            _ => None,
        }
    }
    pub fn src(&self) -> String {
        match self {
            Ensure::Expr(_, s, _) => s.clone(),
            Ensure::Should(_, s, _) => format!("should {s}"),
            Ensure::Judge(_, s, None, _) => format!("judge \"{s}\""),
            Ensure::Judge(_, _, Some(by), _) if by.rubric.is_some() && by.agents.is_empty() => {
                format!("judge {}", by.spelled())
            }
            Ensure::Judge(_, _, Some(by), _) if by.rubric.is_some() => {
                format!("judge by {}", by.spelled())
            }
            Ensure::Judge(_, s, Some(by), _) => {
                format!("judge by {} \"{s}\"{}", by.spelled(), by.tail())
            }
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

/// `retry unlimited`: more attempts than waits of a second would see the end of
/// in a week, and never without a wait between them.
pub const UNLIMITED: u32 = 1_000_001;

#[derive(Debug, Clone)]
pub enum Action {
    Log(String),
    Notify(String, Vec<Part>),
    /// How many more attempts; `retry unlimited` is `UNLIMITED` of them.
    Retry(u32),
    /// `escalate to senior`, or `escalate to senior(company, "high")`: once
    /// an agent is out of attempts, the task is given to this one, with all
    /// that was refused. If that agent has an `on fail` of its own, it is
    /// played from there.
    Escalate(AgentRef),
    Ask(String, Vec<Part>, Vec<Choice>),
    /// `on error { emit invalid(order) }`: a hook says a signal.
    Emit(Emit),
    Abort,
    /// Hands control to a Rust closure the host registered under this name.
    Call(String),
    /// In an `on fail` list: from here to the next marker, the actions are for
    /// these failure kinds alone (`on fail auth { ... }`). The plain actions
    /// come before the first marker. With no kind named, for all of them;
    /// with a condition (`on fail transient when failure_status == "503"`),
    /// for the failures it holds for.
    Kind(Vec<crate::failure::FailKind>, usize, Option<Only>),
    /// `wait 1h` in an `on fail <kind>`: held that long before each retry.
    /// With no duration, as long as the service asked, or a minute.
    Wait(Option<Pause>),
    /// `retry 3 backoff 2s`: what is waited before each retry.
    Backoff(Box<Backoff>),
    /// `retry 2 in place`: a task whose result was refused is tried again in
    /// the conversation it stood in: the agent reads why, with all it said and
    /// all its tools answered before it, and mends what it handed in.
    InPlace,
    /// `retry for 10m backoff 2s`: no try begins once so long has gone by
    /// since the first wait began.
    For(Pause),
    /// `skip`: the run goes on without it, its value `none`.
    Skip,
}

/// The longest a run may be parked, for a moment, a question or a signal: ten
/// years, in milliseconds. A record of it is all there is to keep.
pub const PARKED_MS: i64 = 3_650 * 86_400_000;

/// `backoff 2s by 3 up to 1m jitter`: the first wait, how many times longer
/// each is than the one before it (twice, where nothing is said), the
/// longest one, and whether each is cut by up to half, differently for each
/// step.
#[derive(Debug, Clone)]
pub struct Backoff {
    pub first: Pause,
    /// In hundredths: `by 1.5` is 150.
    pub by: Option<u32>,
    /// `plus 5s`: each is so much longer than the one before it.
    pub plus: Option<Pause>,
    pub most: Option<Pause>,
    pub jitter: Jitter,
}

/// A time that the tries of a policy take: as it is written, and how it is
/// worked out where it is not one duration (`backoff n * 1s`).
#[derive(Clone)]
pub struct Pause {
    pub said: String,
    pub how: Lasts,
}

/// One written out is spelled as its text: a program's fingerprint does not
/// move with how the compiler holds it.
impl std::fmt::Debug for Pause {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.how {
            Lasts::Fixed => write!(f, "{:?}", self.said),
            how => write!(f, "{:?}{how:?}", self.said),
        }
    }
}

impl std::fmt::Display for Pause {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.said)
    }
}

impl Action {
    /// The times it says that are worked out as they are needed.
    pub fn pauses_mut(&mut self) -> Vec<&mut Pause> {
        let mut all = match self {
            Action::Wait(p) => p.iter_mut().collect(),
            Action::For(p) => vec![p],
            Action::Backoff(b) => {
                let mut all = vec![&mut b.first];
                all.extend(b.plus.iter_mut().chain(b.most.iter_mut()));
                if let Jitter::Between(least, most) = &mut b.jitter {
                    all.extend([&mut **least, &mut **most]);
                }
                all
            }
            _ => vec![],
        };
        all.retain(|p| !matches!(p.how, Lasts::Fixed));
        all
    }

    pub fn pauses(&self) -> Vec<&Pause> {
        let mut all = match self {
            Action::Wait(p) => p.iter().collect(),
            Action::For(p) => vec![p],
            Action::Backoff(b) => {
                let mut all = vec![&b.first];
                all.extend(b.plus.iter().chain(b.most.iter()));
                if let Jitter::Between(least, most) = &b.jitter {
                    all.extend([&**least, &**most]);
                }
                all
            }
            _ => vec![],
        };
        all.retain(|p| !matches!(p.how, Lasts::Fixed));
        all
    }
}

/// What tells apart the waits of runs that failed together.
#[derive(Debug, Clone, Default)]
pub enum Jitter {
    #[default]
    None,
    /// `jitter`: up to half off each wait.
    Half,
    /// `jitter full`: anything from no wait at all to the whole of it.
    Full,
    /// `jitter decorrelated`: anything from the first wait to `by` times the
    /// one before it.
    Loose,
    /// `jitter 1s to 5s`: so much more, at the least and at the most.
    Between(Box<Pause>, Box<Pause>),
}

impl Backoff {
    /// `backoff 2s by 1.5 up to 1m jitter`, as it is written.
    pub fn written(&self) -> String {
        let mut out = format!("backoff {}", self.first);
        if let Some(by) = self.by {
            let part = format!("{}.{:02}", by / 100, by % 100);
            let part = part.trim_end_matches('0').trim_end_matches('.');
            out.push_str(&format!(" by {part}"));
        }
        if let Some(plus) = &self.plus {
            out.push_str(&format!(" plus {plus}"));
        }
        if let Some(most) = &self.most {
            out.push_str(&format!(" up to {most}"));
        }
        match &self.jitter {
            Jitter::None => {}
            Jitter::Half => out.push_str(" jitter"),
            Jitter::Full => out.push_str(" jitter full"),
            Jitter::Loose => out.push_str(" jitter decorrelated"),
            Jitter::Between(a, b) => out.push_str(&format!(" jitter {a} to {b}")),
        }
        out
    }
}

/// A policy with a name. Where it is used, it is written in at once: what
/// reads the program finds its sections there as if they stood there.
#[derive(Debug, Clone)]
pub struct NamedFailures {
    pub name: String,
    pub acts: Vec<Action>,
    pub line: usize,
}

/// `when failure_reason.contains("deadlock")`: the failures a section of an
/// `on fail` is for, and the condition as written.
#[derive(Debug, Clone)]
pub struct Only {
    pub cond: Expr,
    pub src: String,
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
    /// The workflow that declares it was under way when its run was told
    /// to stop.
    OnCancel(Vec<Action>),
    /// The workflow that declares it ended, `done` or `failed`. Never while it waits.
    OnFinalize(Vec<Action>),
    /// Pattern over the full tool name, the condition, its source text.
    Gate(String, Expr, String),
}

impl Hook {
    /// The signals it says.
    pub fn says(&self) -> impl Iterator<Item = &Emit> {
        let acts: &[Action] = match self {
            Hook::Before(_, acts)
            | Hook::After(_, acts)
            | Hook::OnFail(acts, _)
            | Hook::OnEvent(_, acts)
            | Hook::OnError(acts)
            | Hook::OnCancel(acts)
            | Hook::OnFinalize(acts) => acts,
            Hook::Gate(..) => &[],
        };
        acts.iter().filter_map(|a| match a {
            Action::Emit(e) => Some(e),
            _ => None,
        })
    }
}

#[derive(Debug, Clone, Default)]
pub struct Budget {
    pub credits: Option<i64>,
    pub time: Option<String>,
    pub cost: Option<Cost>,
}

/// `cost: 0.50 USD`, `cost: order.margin`: the most a workflow may spend on
/// models (`spending.rs`).
#[derive(Debug, Clone)]
pub struct Cost {
    pub most: Most,
    pub src: String,
    pub line: usize,
}

/// An amount written out may be finer than the smallest coin of its currency
/// (`0.005 USD`, in millionths here): a run of a small model costs less than
/// a cent. One worked out is a `Money`, from the inputs of the workflow.
#[derive(Debug, Clone)]
pub enum Most {
    Fixed { micros: i64, currency: String },
    Of(Expr),
}

impl Budget {
    /// What its `cost` is worked out from, if it is.
    pub fn worked_out(&self) -> Option<(&Expr, &Cost)> {
        let c = self.cost.as_ref()?;
        match &c.most {
            Most::Of(e) => Some((e, c)),
            Most::Fixed { .. } => None,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Access {
    pub run: Vec<String>,
    pub watch: Vec<String>,
    pub decide: Vec<String>,
    /// One of `Access::OWN`, where it is said by itself: `cancel: [manager]`;
    /// with the question it is said of, `answer finalise`.
    pub own: Vec<(String, Vec<String>)>,
    pub line: usize,
}

impl Access {
    /// What a workflow may leave to some roles by itself. Unsaid, stopping a
    /// run, holding it, going back in it and speaking to its agents are for
    /// those who run it or decide in it.
    pub const OWN: [&'static str; 10] = [
        "cancel", "pause", "tell", "fork", "answer", "pass", "release", "suspend", "offered",
        "taken",
    ];

    /// Those that are of a question, and may be said of one alone:
    /// `answer finalise: [director]`.
    pub const OF_A_QUESTION: [&'static str; 6] =
        ["answer", "pass", "release", "suspend", "offered", "taken"];

    pub fn own(&self, what: &str) -> Option<&[String]> {
        let said = self.own.iter().find(|(w, _)| w == what);
        said.map(|(_, roles)| roles.as_slice())
    }

    /// Who may do so with this question: as said of it, or of all.
    pub fn of_question(&self, what: &str, question: &str) -> Option<&[String]> {
        self.own(&format!("{what} {question}"))
            .or_else(|| self.own(what))
    }

    /// The questions a line of it is said of, each with what is said.
    pub fn questions(&self) -> impl Iterator<Item = (&str, &str)> {
        self.own.iter().filter_map(|(k, _)| k.split_once(' '))
    }

    /// The roles that may `cancel`, `pause`, `tell` or `fork`, each once:
    /// none where anyone may.
    pub fn who(&self, what: &str) -> Vec<&String> {
        let mut out: Vec<&String> = vec![];
        let all: Vec<&String> = match (self.own(what), what) {
            (Some(own), _) => own.iter().collect(),
            (None, "tell") if !self.decide.is_empty() => self.decide.iter().collect(),
            (None, "tell") => self.run.iter().collect(),
            _ => self.run.iter().chain(&self.decide).collect(),
        };
        for r in all {
            if !out.contains(&r) {
                out.push(r);
            }
        }
        out
    }
}

/// `writer`, or `writer(company, "warm")`: an agent, and what it is given.
/// Written with nothing, it is the agent as a workflow above gave it its
/// inputs, or else the agent with the defaults it declares.
#[derive(Clone, Default)]
pub struct AgentRef {
    pub name: String,
    pub args: Vec<Expr>,
    /// As written, the name each value was given under, if any
    /// (`writer(tone: "warm")`). Once the program is whole the values are
    /// in the agent's own order and this is empty.
    pub names: Vec<Option<String>>,
    /// The name is not an agent of the program but a value that holds one
    /// (an input, a `let`, the variable of a loop): the agent is whichever
    /// that is, with what it was given where it was made.
    pub handed: bool,
    /// `by: desk.worker`: the fields read from that value to reach the agent.
    pub path: Vec<String>,
    pub line: usize,
}

impl AgentRef {
    /// `desk.worker`, as written.
    pub fn spelled(&self) -> String {
        let mut s = self.name.clone();
        for f in &self.path {
            s.push('.');
            s.push_str(f);
        }
        s
    }
}

/// Spelled as what it says, wherever it was written: a program's
/// fingerprint does not move with its lines.
impl std::fmt::Debug for AgentRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if !self.path.is_empty() {
            write!(f, "{:?}", self.spelled())
        } else if self.args.is_empty() {
            write!(f, "{:?}", self.name)
        } else {
            write!(f, "{:?}{:?}", self.name, self.args)
        }
    }
}

/// The expressions of a text with values written into it.
pub fn parts_mut<'a>(parts: &'a mut [Part], out: &mut Vec<&'a mut Expr>) {
    for p in parts {
        if let Part::Expr(e) = p {
            out.push(e);
        }
    }
}

/// The expressions of a hook's actions: what they tell people, and what
/// they give whoever a task is handed up to.
pub fn actions_mut<'a>(acts: &'a mut [Action], out: &mut Vec<&'a mut Expr>) {
    for a in acts {
        match a {
            Action::Notify(_, msg) | Action::Ask(_, msg, _) => parts_mut(msg, out),
            Action::Escalate(r) => out.extend(r.args.iter_mut()),
            Action::Emit(e) => out.extend(e.exprs_mut()),
            Action::Kind(_, _, Some(when)) => out.push(&mut when.cond),
            Action::Wait(_) | Action::For(_) | Action::Backoff(_) => {
                for p in a.pauses_mut() {
                    if let Lasts::Times(e, _) | Lasts::Until(e) = &mut p.how {
                        out.push(e);
                    }
                }
            }
            _ => {}
        }
    }
}

impl Ensure {
    pub fn exprs_mut<'a>(&'a mut self, out: &mut Vec<&'a mut Expr>) {
        match self {
            Ensure::Expr(e, _, words) | Ensure::Should(e, _, words) => {
                out.push(e);
                if let Some(w) = words {
                    parts_mut(w, out);
                }
            }
            Ensure::Judge(parts, _, by, words) => {
                parts_mut(parts, out);
                if let Some(by) = by {
                    for r in &mut by.agents {
                        out.extend(r.args.iter_mut());
                    }
                    if let Some((e, _)) = &mut by.with {
                        out.push(e);
                    }
                }
                if let Some(w) = words {
                    parts_mut(w, out);
                }
            }
        }
    }
}

impl Body {
    /// Every expression written in the body itself, its steps aside.
    pub fn exprs_mut(&mut self) -> Vec<&mut Expr> {
        let mut out = vec![];
        for r in &mut self.agents {
            out.extend(r.args.iter_mut());
        }
        if let Some(parts) = &mut self.system {
            parts_mut(parts, &mut out);
        }
        for h in &mut self.hooks {
            match h {
                Hook::Before(_, acts)
                | Hook::After(_, acts)
                | Hook::OnFail(acts, _)
                | Hook::OnEvent(_, acts)
                | Hook::OnError(acts)
                | Hook::OnCancel(acts)
                | Hook::OnFinalize(acts) => actions_mut(acts, &mut out),
                Hook::Gate(_, e, _) => out.push(e),
            }
        }
        out.extend(self.one_per.iter_mut().map(|o| &mut o.on));
        for r in &mut self.requires {
            out.extend([&mut r.on, &mut r.says]);
        }
        let cost = self.budget.as_mut().and_then(|b| b.cost.as_mut());
        if let Some(Most::Of(e)) = cost.map(|c| &mut c.most) {
            out.push(e);
        }
        for l in &mut self.listens {
            let on = l.skip.iter_mut().chain(l.urgent.iter_mut());
            out.extend(on.map(|(_, cond, _)| cond));
            out.extend(l.joins.iter_mut().map(|(cond, _)| cond));
            out.extend(l.enough.iter_mut().map(|(cond, _)| cond));
        }
        for l in &mut self.ready_listens {
            out.extend(l.skip.iter_mut().map(|(_, cond, _)| cond));
        }
        for l in &mut self.when_listens {
            out.push(&mut l.on);
            out.extend(l.looks.iter_mut().filter_map(|q| q.key.as_mut()));
        }
        out
    }
}

impl Task {
    /// Whether the run may go on without it, its value `none` then.
    pub fn may_be_left(&self) -> bool {
        !self.unless.is_empty() || self.on_fail.as_deref().is_some_and(crate::failure::skips)
    }

    /// Whether this agent is offered this tool of the task: one of the
    /// task's own, or one that the agent brings.
    pub fn offers(&self, tool: &str, agent: &str) -> bool {
        let its = self.theirs.iter().find(|(n, _)| n == tool);
        its.is_none_or(|(_, who)| who.iter().any(|w| w == agent))
    }

    /// The tools this agent is offered when it does the task.
    pub fn tools_of(&self, agent: &str) -> Vec<String> {
        let its = |n: &&String| self.offers(n, agent);
        self.tools.iter().filter(its).cloned().collect()
    }

    /// The tools the task names itself, whoever does it.
    pub fn tools_named(&self) -> Vec<String> {
        let own = |n: &&String| !self.theirs.iter().any(|(x, _)| x == *n);
        self.tools.iter().filter(own).cloned().collect()
    }
}

impl Step {
    /// Every expression written in the step itself: not those of the steps
    /// it holds, nor of a workflow nested in it.
    pub fn exprs_mut(&mut self) -> Vec<&mut Expr> {
        let mut out = vec![];
        match self {
            Step::Task(t) => {
                if let Some(by) = &mut t.by {
                    out.extend(by.args.iter_mut());
                }
                if let Some(h) = &mut t.hands {
                    out.extend(h.to.iter_mut().flat_map(|r| &mut r.args));
                    let people = h.people.iter_mut().chain(&mut h.leader);
                    let people = people.flat_map(|(_, p)| p);
                    out.extend(people.filter_map(|p| p.who.as_mut()));
                }
                if let Some(parts) = &mut t.system {
                    parts_mut(parts, &mut out);
                }
                parts_mut(&mut t.goal, &mut out);
                out.extend(t.unless.iter_mut().map(|u| &mut u.on));
                out.extend(t.history.iter_mut().map(|(e, _)| e));
                out.extend(t.conversation.iter_mut().map(|(e, _)| e));
                out.extend(t.fixes.iter_mut().map(|(e, _)| e));
                let limits = t.within.iter_mut().chain(&mut t.quiet);
                out.extend(limits.filter_map(|w| w.how.value_mut()));
                out.extend(t.example.iter_mut().map(|(e, _)| e));
                out.extend(t.kept.exprs_mut());
                for f in &mut t.fixed {
                    out.extend(f.args.iter_mut().map(|(_, e)| e));
                }
                let sometimes = t.tools_when.iter_mut().chain(&mut t.without);
                out.extend(sometimes.filter_map(|s| s.when.as_mut().map(|(e, _)| e)));
                for e in &mut t.ensures {
                    e.exprs_mut(&mut out);
                }
                if let Some(b) = &mut t.best {
                    out.extend(b.by.args.iter_mut());
                    parts_mut(&mut b.prompt, &mut out);
                }
                if let Some(acts) = &mut t.on_fail {
                    actions_mut(acts, &mut out);
                }
            }
            Step::Workflow(w) => out.extend(w.params.iter_mut().filter_map(|p| p.default.as_mut())),
            Step::Run(r) => {
                out.extend(r.args.iter_mut());
                let whom = r.whom.iter_mut().flat_map(|(_, p)| p);
                out.extend(whom.filter_map(|p| p.who.as_mut()));
            }
            Step::Ask(a) => {
                let later = a.moves.iter_mut().flat_map(|m| &mut m.people);
                let also = a.also.iter_mut().flat_map(|(_, p)| p);
                let named = a.people.iter_mut().chain(also).chain(later);
                out.extend(named.filter_map(|p| p.who.as_mut()));
                out.extend(a.show.iter_mut());
                out.extend(a.draft.iter_mut());
                out.extend(a.press.exprs_mut());
                for (e, _) in &mut a.ensures {
                    e.exprs_mut(&mut out);
                }
                if let Some((_, acts)) = &mut a.timeout {
                    actions_mut(acts, &mut out);
                }
            }
            Step::For(f) => {
                out.push(&mut f.iter);
                out.extend(f.first.iter_mut());
                let trips = f.trip.iter_mut().map(|t| &mut t.n);
                for n in f.parallel.iter_mut().chain(trips) {
                    if let Width::Of(e, _) = n {
                        out.push(e);
                    }
                }
                for m in f.more.iter_mut() {
                    out.extend(m.cond.iter_mut());
                    if let Some(MoreUntil::Holds(e, _)) = &mut m.until {
                        out.push(e);
                    }
                }
                if let Some(a) = &mut f.again {
                    actions_mut(&mut a.acts, &mut out);
                }
            }
            Step::If(i) => out.push(&mut i.cond),
            Step::Repeat(r) => {
                if let Width::Of(e, _) = &mut r.max {
                    out.push(e);
                }
                out.push(&mut r.until);
            }
            Step::Listen(l) => {
                out.extend(l.until.iter_mut().map(|(e, _)| e));
                let times = l.timeout.iter_mut().chain(&mut l.quiet);
                out.extend(times.filter_map(|(t, _)| t.value_mut()));
            }
            Step::Stages(g) => {
                out.extend(g.args.iter_mut().map(|(_, e)| e));
                out.extend(g.most.iter_mut().map(|(e, _)| e));
                let inputs = g.list.iter_mut().flat_map(|s| &mut s.params);
                out.extend(inputs.filter_map(|p| p.default.as_mut()));
            }
            Step::Go(g) => out.extend(g.args.iter_mut().map(|(_, e)| e)),
            Step::Ensure(e, ..) => e.exprs_mut(&mut out),
            Step::Return(e, _) | Step::Yield(e, _) | Step::Let(_, e, _, _) => out.push(e),
            Step::Call(c) => {
                out.extend(c.args.iter_mut().map(|(_, e)| e));
                let limits = c.within.iter_mut().chain(&mut c.quiet);
                out.extend(limits.filter_map(|w| w.how.value_mut()));
                if let Some(acts) = &mut c.on_fail {
                    actions_mut(acts, &mut out);
                }
            }
            Step::Say(s) => parts_mut(&mut s.text, &mut out),
            Step::Fail(f) => match &mut f.why {
                Why::Words(parts, _, named) => {
                    parts_mut(parts, &mut out);
                    for said in named.code.iter_mut().chain(&mut named.title) {
                        parts_mut(said, &mut out);
                    }
                }
                Why::Failure(e) => out.push(e),
            },
            Step::Emit(e) => out.extend(e.exprs_mut()),
            Step::WaitSignal(w) => {
                out.extend(w.long.value_mut());
                out.extend(w.cond.iter_mut());
            }
            Step::WaitHeld(w) => {
                out.extend(w.long.value_mut());
                out.push(&mut w.cond);
                out.extend(w.looks.iter_mut().filter_map(|l| l.key.as_mut()));
                if let Some(why) = w.connect.as_mut().and_then(|c| c.why.as_mut()) {
                    parts_mut(why, &mut out);
                }
            }
            Step::Follow(f) => {
                out.push(&mut f.until);
                if let Some(w) = &mut f.wake {
                    out.extend(w.cond.iter_mut());
                }
            }
            Step::Watch(w) => {
                out.push(&mut w.key);
                out.push(&mut w.value);
            }
            Step::Post(p) => out.push(&mut p.value),
            Step::Keep(k) => match &mut k.op {
                KeepOp::Note { value, .. } => out.push(value),
                KeepOp::Put {
                    item,
                    until,
                    reason,
                    work,
                    ..
                } => {
                    out.push(item);
                    match until {
                        Some(Until::At(e)) => out.push(e),
                        Some(Until::Rule(_, args)) => out.extend(args.iter_mut()),
                        _ => {}
                    }
                    out.extend(reason.iter_mut());
                    out.extend(work.exprs_mut());
                }
                KeepOp::Close {
                    item, reason, work, ..
                } => {
                    out.push(item);
                    out.extend(reason.iter_mut());
                    out.extend(work.exprs_mut());
                }
                KeepOp::Mark { item, work, .. } => {
                    out.push(item);
                    out.extend(work.exprs_mut());
                }
                KeepOp::Hand {
                    item,
                    late,
                    reason,
                    work,
                    ..
                } => {
                    out.push(item);
                    out.extend(late.iter_mut().flat_map(|l| l.exprs_mut()));
                    out.extend(reason.iter_mut());
                    out.extend(work.exprs_mut());
                }
                KeepOp::Refuse { item, reason, .. } => {
                    out.push(item);
                    out.push(reason);
                }
                KeepOp::Propose { because, .. } => out.push(because),
                KeepOp::Look { key, .. } | KeepOp::Forget { key, .. } => out.push(key),
                KeepOp::Recall { read, .. } => {
                    out.push(&mut read.key);
                    out.extend(read.filter.iter_mut().map(|(e, _)| e));
                }
                KeepOp::Remember { write } => {
                    out.push(&mut write.key);
                    out.extend(write.fields.iter_mut().map(|(_, e, _)| e));
                }
                KeepOp::Show { value } => out.push(value),
                KeepOp::Stand { which, .. } => out.push(which),
                KeepOp::Stop { which, reason, .. } => {
                    out.push(which);
                    out.extend(reason.iter_mut());
                }
                KeepOp::StopEvery { reason, .. } => out.extend(reason.iter_mut()),
                KeepOp::Move(m) => out.extend(m.exprs_mut()),
                KeepOp::Tell { which, text, .. } => out.extend([which, text]),
                KeepOp::Take { fit, limit, .. } => {
                    out.extend(fit.iter_mut().map(|f| &mut f.cond));
                    if let Some(Width::Of(e, _)) = limit {
                        out.push(e);
                    }
                }
                KeepOp::Count { .. } => {}
            },
            Step::Hold(h) => {
                out.extend(h.on.iter_mut().flat_map(|o| o.args.iter_mut()));
                out.extend(h.within.iter_mut().flat_map(|w| w.how.value_mut()));
            }
            Step::Wait(w) => out.extend(w.how.value_mut()),
            Step::Made(u) => out.extend(u.args.iter_mut()),
            Step::Branches(b) => {
                for one in &mut b.list {
                    out.extend(one.cond.iter_mut().map(|(e, _)| e));
                    if let After::Some { n, .. } | After::Items { n, .. } = &mut one.after {
                        out.push(n);
                    }
                }
            }
            Step::Parallel(..)
            | Step::Race(_)
            | Step::Undo(_)
            | Step::Seq(_)
            | Step::Break(_)
            | Step::Continue(_)
            | Step::Noted(_)
            | Step::Stop(_) => {}
        }
        out
    }

    /// The same number, to change it; of the steps an `around` may hold.
    pub fn num_mut(&mut self) -> Option<&mut usize> {
        match self {
            Step::Run(r) => Some(&mut r.num),
            Step::Call(c) => Some(&mut c.num),
            Step::Say(s) => Some(&mut s.num),
            Step::Wait(w) => Some(&mut w.num),
            Step::Emit(e) => Some(&mut e.num),
            Step::Post(p) => Some(&mut p.num),
            Step::Keep(k) => Some(&mut k.num),
            Step::Made(m) => Some(&mut m.num),
            _ => None,
        }
    }

    /// Its number among the blocks of its workflow.
    pub fn seq_mut(&mut self) -> Option<&mut usize> {
        match self {
            Step::For(f) => Some(&mut f.seq),
            Step::If(i) => Some(&mut i.seq),
            Step::Repeat(r) => Some(&mut r.seq),
            Step::Race(r) => Some(&mut r.seq),
            Step::Listen(l) => Some(&mut l.seq),
            Step::Stages(g) => Some(&mut g.seq),
            Step::Branches(b) => Some(&mut b.seq),
            Step::Ensure(_, _, seq, _) => Some(seq),
            _ => None,
        }
    }

    /// The lists of steps this step holds in its own workflow.
    pub fn blocks_mut(&mut self) -> Vec<&mut Vec<Step>> {
        match self {
            Step::For(f) => vec![&mut f.steps],
            Step::If(i) => vec![&mut i.then, &mut i.els],
            Step::Repeat(r) => vec![&mut r.steps],
            Step::Follow(f) => vec![&mut f.look, &mut f.steps],
            Step::Watch(w) => vec![&mut w.look],
            Step::Parallel(steps, _) | Step::Seq(steps) => vec![steps],
            Step::Branches(b) => b.list.iter_mut().map(|b| &mut b.steps).collect(),
            Step::Race(r) => r.ways.iter_mut().collect(),
            Step::Listen(l) => l.ears.iter_mut().map(|e| &mut e.steps).collect(),
            Step::Stages(g) => g.list.iter_mut().map(|s| &mut s.steps).collect(),
            Step::Hold(h) => std::iter::once(&mut h.steps).chain(&mut h.els).collect(),
            Step::Undo(u) => vec![&mut u.steps],
            Step::Task(t) if !t.needs.is_empty() => vec![&mut t.needs],
            _ => vec![],
        }
    }
}

impl Expr {
    /// The expressions written directly inside this one. A lambda's body
    /// comes with the name it gives each item.
    pub fn inner_mut(&mut self) -> Vec<(&mut Expr, Vec<String>)> {
        fn block<'e>(
            b: &'e mut Block,
            mut bound: Vec<String>,
            out: &mut Vec<(&'e mut Expr, Vec<String>)>,
        ) {
            for (name, e) in &mut b.lets {
                out.push((e, bound.clone()));
                bound.push(name.clone());
            }
            out.push((&mut b.value, bound));
        }
        match self {
            Expr::Lit(_) | Expr::Var(_) => vec![],
            Expr::Str(parts) => parts
                .iter_mut()
                .filter_map(|p| match p {
                    Part::Expr(e) => Some((e, vec![])),
                    Part::Lit(_) => None,
                })
                .collect(),
            Expr::Field(o, _) | Expr::Not(o) | Expr::Neg(o) => vec![(o.as_mut(), vec![])],
            Expr::Call(o, _, args) => {
                let mut out = vec![(o.as_mut(), vec![])];
                for a in args {
                    match a {
                        Arg::Expr(e) => out.push((e, vec![])),
                        Arg::Lambda(name, e) => out.push((e, vec![name.clone()])),
                    }
                }
                out
            }
            Expr::Binary(l, _, r) => vec![(l.as_mut(), vec![]), (r.as_mut(), vec![])],
            Expr::Struct(_, items) => items
                .iter_mut()
                .map(|it| match it {
                    StructItem::Spread(e) | StructItem::Field(_, e) => (e, vec![]),
                })
                .collect(),
            Expr::List(items) | Expr::Tuple(items) | Expr::Rule(_, items) => {
                items.iter_mut().map(|e| (e, vec![])).collect()
            }
            Expr::Check(_, args) => args.iter_mut().map(|(_, e)| (e, vec![])).collect(),
            Expr::Agent(r) => r.args.iter_mut().map(|e| (e, vec![])).collect(),
            Expr::If(c, a, b) => {
                let mut out = vec![(c.as_mut(), vec![])];
                block(a, vec![], &mut out);
                block(b, vec![], &mut out);
                out
            }
            Expr::Match(of, arms, _) => {
                let mut out = vec![(of.as_mut(), vec![])];
                for arm in arms {
                    let bound = arm.binds();
                    if let Some(g) = &mut arm.guard {
                        out.push((g, bound.clone()));
                    }
                    block(&mut arm.body, bound, &mut out);
                }
                out
            }
        }
    }

    /// Writes a value in place of each read of a name, except where an item
    /// name of a lambda or a pattern covers it.
    pub fn substitute(&mut self, with: &[(String, Expr)]) {
        fn go(e: &mut Expr, with: &[(String, Expr)], covered: &[String]) {
            if let Expr::Var(n) = e {
                if !covered.contains(n) {
                    if let Some((_, value)) = with.iter().find(|(k, _)| k == n) {
                        *e = value.clone();
                    }
                }
                return;
            }
            for (inner, bound) in e.inner_mut() {
                let mut now = covered.to_vec();
                now.extend(bound);
                go(inner, with, &now);
            }
        }
        go(self, with, &[]);
    }

    /// The same, to read: each expression written directly inside this
    /// one, with the names it is given that the one around does not have.
    pub fn inner(&self) -> Vec<(&Expr, Vec<String>)> {
        fn block<'e>(b: &'e Block, mut bound: Vec<String>, out: &mut Vec<(&'e Expr, Vec<String>)>) {
            for (name, e) in &b.lets {
                out.push((e, bound.clone()));
                bound.push(name.clone());
            }
            out.push((&b.value, bound));
        }
        match self {
            Expr::Lit(_) | Expr::Var(_) => vec![],
            Expr::Str(parts) => parts
                .iter()
                .filter_map(|p| match p {
                    Part::Expr(e) => Some((e, vec![])),
                    Part::Lit(_) => None,
                })
                .collect(),
            Expr::Field(o, _) | Expr::Not(o) | Expr::Neg(o) => vec![(o.as_ref(), vec![])],
            Expr::Call(o, _, args) => {
                let mut out = vec![(o.as_ref(), vec![])];
                for a in args {
                    match a {
                        Arg::Expr(e) => out.push((e, vec![])),
                        Arg::Lambda(name, e) => out.push((e, vec![name.clone()])),
                    }
                }
                out
            }
            Expr::Binary(l, _, r) => vec![(l.as_ref(), vec![]), (r.as_ref(), vec![])],
            Expr::Struct(_, items) => items
                .iter()
                .map(|it| match it {
                    StructItem::Spread(e) | StructItem::Field(_, e) => (e, vec![]),
                })
                .collect(),
            Expr::List(items) | Expr::Tuple(items) | Expr::Rule(_, items) => {
                items.iter().map(|e| (e, vec![])).collect()
            }
            Expr::Check(_, args) => args.iter().map(|(_, e)| (e, vec![])).collect(),
            Expr::Agent(r) => r.args.iter().map(|e| (e, vec![])).collect(),
            Expr::If(c, a, b) => {
                let mut out = vec![(c.as_ref(), vec![])];
                block(a, vec![], &mut out);
                block(b, vec![], &mut out);
                out
            }
            Expr::Match(of, arms, _) => {
                let mut out = vec![(of.as_ref(), vec![])];
                for arm in arms {
                    let bound = arm.binds();
                    if let Some(g) = &arm.guard {
                        out.push((g, bound.clone()));
                    }
                    block(&arm.body, bound, &mut out);
                }
                out
            }
        }
    }

    /// The agent an expression names, where one is wanted: `senior`, or
    /// `senior(company, "high")`.
    pub fn as_agent(&self, line: usize) -> Option<AgentRef> {
        match self {
            Expr::Var(name) => Some(AgentRef {
                name: name.clone(),
                line,
                ..Default::default()
            }),
            Expr::Rule(name, args) => Some(AgentRef {
                name: name.clone(),
                args: args.clone(),
                line,
                ..Default::default()
            }),
            Expr::Agent(r) => Some(AgentRef { line, ..r.clone() }),
            _ => None,
        }
    }
}

/// What a program, a workflow or a task says of itself for whoever looks
/// after it (`crate::marks`). It changes nothing of a run.
#[derive(Debug, Clone, Default)]
pub struct Marks {
    /// `version: "1.4.0"`
    pub version: Option<String>,
    /// `tags: ["orders", "eu"]`
    pub tags: Vec<String>,
    /// `metadata: { team: "payments", desk: 12 }`
    pub metadata: Vec<(String, serde_json::Value)>,
}

/// What a step says of itself for its place in a trace: boxed, for few do.
pub type Facts = Option<Box<serde_json::Map<String, serde_json::Value>>>;

/// `program shop.orders { version: "1.4.0"  title: "Orders"  ... }`
#[derive(Debug, Clone, Default)]
pub struct ProgramDecl {
    pub name: String,
    pub title: Option<String>,
    pub summary: Option<String>,
    /// `leash: "2.9"`: the earliest version of Leash that plays it.
    pub leash: Option<String>,
    pub marks: Marks,
    pub line: usize,
}

#[derive(Debug, Clone, Default)]
pub struct Body {
    pub label: Option<String>,
    pub marks: Marks,
    /// The agents that work in this workflow, each with what it is given:
    /// `agent: writer(company)`, or `agents: [small(company), senior]`. The
    /// first performs the tasks below, unless a task names another (`by:`).
    pub agents: Vec<AgentRef>,
    /// The workflow names no agent: the one above is the program's only
    /// agent, put there because no other could do its tasks.
    pub agent_unsaid: bool,
    /// The system prompt every task below receives, outermost first.
    pub system: Option<Vec<Part>>,
    pub budget: Option<Budget>,
    pub access: Option<Access>,
    pub autonomy: Option<Autonomy>,
    pub hooks: Vec<Hook>,
    pub arounds: Vec<Around>,
    /// When the workflow begins on its own, with nobody starting it.
    pub schedules: Vec<Schedule>,
    /// The signals that begin it.
    pub listens: Vec<Listen>,
    /// Where it is reached from outside: `expose "/sdr" as visitor { ... }`.
    pub exposes: Vec<Expose>,
    /// `route get "/orders/{id}" as visitor { ... }`.
    pub routes: Vec<Route>,
    /// `notes { last_run: Text = "" }`: what the workflow keeps from one run
    /// to the next.
    pub notes: Vec<NoteDecl>,
    /// The notes declared at the top of the file (`notes care { ... }`) that
    /// this workflow reads or writes: worked out once the program is read.
    pub shared: Vec<String>,
    /// `on ready fixes as ops`: a run begins when work carried in that queue
    /// is ready.
    pub ready_listens: Vec<ReadyListen>,
    pub when_listens: Vec<WhenListen>,
    /// `one per user`: one run at a time lives for each value of it.
    pub one_per: Option<OnePer>,
    /// `conversation: chat`: what its steps say is one conversation, which
    /// each task is given (`crate::talk`). Written into its steps, and gone
    /// from here, before the program is checked.
    pub conversation: Option<Conversation>,
    /// `require n > 0 else "..."`: what its inputs must meet for a run to
    /// begin.
    pub requires: Vec<Require>,
    /// `depth: 4`: it runs itself, and so many of it may stand inside one
    /// another. With the line.
    pub depth: Option<(usize, usize)>,
    /// `calls { ... }`: what its calls do that do not say so themselves.
    /// They have it already; this is where it was said.
    pub calls: Option<Calls>,
    /// `shows State`: the type of what its runs `show`, and the line.
    pub shows: Option<(Type, usize)>,
    pub steps: Vec<Step>,
    /// A fingerprint of everything in the body that is not a step: its
    /// settings and its hooks.
    pub frame: u32,
}

/// `conversation: chat(ticket.id)`, in a workflow's head.
#[derive(Debug, Clone)]
pub struct Conversation {
    /// The `session` that keeps it.
    pub session: String,
    /// What it is of, and as written. Without one it is the run's own.
    pub key: Option<(Expr, String)>,
    /// Why what is said in it may be followed (`.vouch("...")`).
    pub vouched: Option<String>,
    pub line: usize,
}

/// What a task is of the conversation its workflow shares.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Talks {
    /// It stands apart, or there is none.
    #[default]
    No,
    /// One of several candidates: it is given what was said, and adds nothing.
    Reads,
    /// What it was asked and what it answered are of it.
    Yes,
    /// It picks one of the list of this name: the one picked is.
    Picks(String),
}

/// `explore: 3 at least 1`: an open task goes on with the candidates that
/// passed. What each of the two tasks it is written out as is of it.
#[derive(Debug, Clone)]
pub enum Open {
    /// One of several: out of attempts, it is one less, and nobody is told.
    Candidate,
    /// The pick among those that passed.
    Pick(Box<Enough>),
}

#[derive(Debug, Clone)]
pub struct Enough {
    /// Those that passed, and the place and reason of each that did not.
    pub kept: Expr,
    pub dropped: Expr,
    pub least: i64,
    pub of: i64,
}

impl Enough {
    /// `at least 2 of 3`
    pub fn said(&self) -> String {
        format!("at least {} of {}", self.least, self.of)
    }

    /// Why no pick is asked: too few passed.
    pub fn few(&self, kept: usize, dropped: &Value) -> Option<String> {
        if kept as i64 >= self.least {
            return None;
        }
        let each: Vec<String> = dropped
            .as_array()
            .into_iter()
            .flatten()
            .map(|d| {
                let why = d[1].as_str().unwrap_or("");
                // `main/draft[0]: ...`: its number says which it was.
                let at = format!("[{}]: ", d[0].as_i64().unwrap_or(0) - 1);
                let why = match why.split_once(&at) {
                    Some((path, rest)) if !path.contains(' ') => rest,
                    _ => why,
                };
                format!("candidate {}: {}", d[0], crate::expr::one_line(why))
            })
            .collect();
        let of = self.of;
        let passed = match (kept, self.least) {
            (0, _) => format!("none of the {of} candidates passed the task's checks"),
            (1, m) => format!("one of the {of} candidates passed the task's checks, and {m} must"),
            (n, m) => format!("{n} of the {of} candidates passed the task's checks, and {m} must"),
        };
        Some(format!("{passed} ({})", each.join("; ")))
    }
}

/// `one per user`, in a workflow: what its runs are of, worked out of its
/// inputs. While one lives, no other begins for the same.
#[derive(Debug, Clone)]
pub struct OnePer {
    pub on: Expr,
    pub src: String,
    pub line: usize,
}

/// `require lines.any else skip`, in a task: with this not so, the run goes on
/// without it, and what it would have made is `none`.
#[derive(Debug, Clone)]
pub struct Unless {
    pub on: Expr,
    pub src: String,
    /// How many of the task's `needs` stand before it.
    pub after: usize,
    pub line: usize,
}

/// `require n > 0 else "it is {n}"`, in a workflow: a condition over its
/// inputs, and what is said when they do not meet it.
#[derive(Debug, Clone)]
pub struct Require {
    pub on: Expr,
    pub src: String,
    pub says: Expr,
    pub line: usize,
}

/// What a page says of itself (`page: yes { ... }`, `page: chat { ... }`).
/// Of a chat, what it shows before the first message: words of its own, a few
/// messages to begin with, and what stands in the empty box. Of one that
/// people sign in to (`signed_in`), how the place they sign in at knows it
/// (`src/page_sign_in.rs`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Opens {
    pub hello: Option<String>,
    pub ideas: Vec<String>,
    pub placeholder: Option<String>,
    /// The page's name there: that of `signed_in ... for`, if it says none.
    pub client: Option<Told>,
    /// The variable that holds its secret there. None: a client that has none.
    pub secret: Option<String>,
    /// What is asked of the place besides who they are and how they are
    /// called.
    pub scopes: Vec<String>,
    /// How long they stay signed in on the page.
    pub lasts: Option<String>,
}

impl Opens {
    /// Whether it says anything of signing in.
    pub fn signs_in(&self) -> bool {
        self.client.is_some()
            || self.secret.is_some()
            || !self.scopes.is_empty()
            || self.lasts.is_some()
    }
}

/// `expose "/sdr" as visitor { key: SDR_KEY  limit: 60 per minute }`, in a
/// workflow: the server answers at that path, over HTTP and over a socket,
/// and each request begins a run of the workflow as that role.
#[derive(Debug, Clone, Default)]
pub struct Expose {
    /// `/sdr`: where the endpoint lives on the server.
    pub path: String,
    /// The role a caller acts as: what it may run, and which questions of
    /// the run are its to answer.
    pub role: String,
    /// What it does, in a sentence, for whoever reads its card.
    pub describe: Option<String>,
    /// The NAME of a variable on the server that holds the token callers
    /// present. Never the token.
    pub key: Option<String>,
    /// `open: yes`: anyone who can reach the server may call it.
    pub open: bool,
    /// `signed_in: "https://login.example.com" for "desk"`: those who signed
    /// in there may call it, each known by what they signed in with.
    pub signed_in: Option<SignedIn>,
    /// A page of the program that has scripts of its own (`scripts: [...]`)
    /// may call it: they ask the server they came from.
    pub from_pages: bool,
    /// `limit: 60 per minute`: requests one caller may make, and in what
    /// time (`minute`, `hour` or `day`).
    pub limit: Option<(i64, String)>,
    /// `origins: ["https://app.example.com"]`: the pages a browser may call
    /// it from. `*` is any page.
    pub origins: Vec<String>,
    /// `wait: 30s`: how long a caller that asks to wait is kept waiting.
    pub wait: Option<String>,
    /// `a2a: yes`: it is an agent to others too, which find its card and
    /// speak Agent2Agent to it.
    pub a2a: bool,
    /// `ag_ui: yes`: a page written for the Agent User Interaction protocol
    /// (CopilotKit and others) talks to it, at its own path.
    pub ag_ui: bool,
    /// `mcp: yes`: it is a tool to assistants, which call it over the Model
    /// Context Protocol at the server's `/mcp`.
    pub mcp: bool,
    /// `page: yes`: a browser sent to its path is given a page to use it on:
    /// a form for its inputs, what the run says and asks, and its result.
    pub page: bool,
    /// `page: chat`: that page is a conversation, each message a run.
    pub chat: bool,
    /// `page: chat { hello: "…"  try: ["…"]  placeholder: "…" }`: what the
    /// page says before anything was said.
    pub opens: Opens,
    /// `files: ["reports"]`: folders of the program whose files its runs may
    /// hand their caller, beside those the engine made.
    pub files: Vec<String>,
    /// `streams: [answer, helper.note]`: the tasks whose words its caller is
    /// sent while they are written, before their checks have read them.
    pub streams: Vec<String>,
    /// What stands before its path at the server that is asked: that of a
    /// member (`/members/desk`) or of a tenant. The program does not say it.
    pub under: String,
    /// Who asks, once what they signed in with is checked. The program does
    /// not say it.
    pub who: Option<std::sync::Arc<crate::signed::Person>>,
    /// The one run its caller came with a pass to (`pass.rs`).
    pub pass: Option<String>,
    pub line: usize,
}

/// `signed_in: "https://login.example.com" for "desk" tenant "org_id"
/// claims: { person: "sub" }`: where the callers of an endpoint sign in, and
/// what is read from the token they come with (`src/signed.rs`).
#[derive(Debug, Clone, Default)]
pub struct SignedIn {
    /// The place that signs their tokens: its address, or the variable that
    /// holds it.
    pub issuer: Told,
    /// The program, as that place knows it (`aud`).
    pub audience: Told,
    /// The claim that says of which tenant of the server a person is.
    pub tenant: Option<String>,
    /// The inputs that are read from the token, each from which claim: they
    /// are known, and no caller's to give. `SignedIn::BEARER` in the place of
    /// a claim is the token itself (`claims: { token: bearer }`).
    pub claims: Vec<(String, String)>,
    /// `introspect: { client: DESK_CLIENT  secret: DESK_SECRET }`: the place
    /// is asked whether a token is good (`src/signed/asked.rs`).
    pub introspect: Option<Introspect>,
    pub line: usize,
}

impl SignedIn {
    pub const BEARER: &'static str = "\u{0}bearer";
}

/// How a door asks the place its callers sign in at about their token.
#[derive(Debug, Clone, Default)]
pub struct Introspect {
    /// This program's name there, and the variable that holds its secret.
    pub client: Told,
    pub secret: String,
    /// Where it is asked, if the place does not say it itself.
    pub at: Option<Told>,
    /// How long an answer holds: 30 s, if it does not say.
    pub keep: Option<String>,
    pub line: usize,
}

impl Introspect {
    /// The variables it names.
    pub fn vars(&self) -> Vec<&str> {
        let told = [Some(&self.client), self.at.as_ref()];
        let told = told.into_iter().flatten().filter_map(Told::var);
        told.chain([self.secret.as_str()]).collect()
    }

    /// With the values in hand: none where one of them is not set.
    pub fn now(&self) -> Option<crate::signed::asked::Asking> {
        let keep = self.keep.as_deref().and_then(crate::expr::duration_ms);
        Some(crate::signed::asked::Asking {
            client: self.client.now()?,
            secret: Told::Var(self.secret.clone()).now()?,
            at: match &self.at {
                Some(at) => Some(at.now()?),
                None => None,
            },
            keep: std::time::Duration::from_millis(keep.unwrap_or(30_000) as u64),
        })
    }
}

/// A text written in the program, or the NAME of the variable that holds it.
#[derive(Debug, Clone, PartialEq)]
pub enum Told {
    Text(String),
    Var(String),
    /// `SIGN_IN_URL per tenant`: what each tenant says of its own. Here, what
    /// the variable holds is that of the program itself.
    Own(String),
}

impl Default for Told {
    fn default() -> Told {
        Told::Text(String::new())
    }
}

impl Told {
    pub fn var(&self) -> Option<&str> {
        match self {
            Told::Var(v) | Told::Own(v) => Some(v),
            Told::Text(_) => None,
        }
    }

    /// The text, or what the variable holds now: none where it is not set.
    pub fn now(&self) -> Option<String> {
        match self {
            Told::Text(t) => Some(t.clone()).filter(|t| !t.is_empty()),
            Told::Var(v) | Told::Own(v) => std::env::var(v)
                .ok()
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty()),
        }
    }
}

impl Expose {
    /// Whether an input is read from what the caller signed in with.
    pub fn knows(&self, input: &str) -> bool {
        self.signed_in
            .iter()
            .any(|s| s.claims.iter().any(|(name, _)| name == input))
    }

    /// Where its callers find it on their server.
    pub fn at(&self) -> String {
        format!("{}{}", self.under, self.path)
    }

    /// The same, as it was asked for.
    pub fn found_under(&self, under: &str) -> Expose {
        Expose {
            under: under.to_string(),
            ..self.clone()
        }
    }

    /// The endpoint's name: its path without the first stroke, `sdr`, or
    /// `sales_sdr` for `/sales/sdr`.
    pub fn name(&self) -> String {
        self.path.trim_matches('/').replace(['/', '-'], "_")
    }
}

/// How a route answers: with the result as JSON, as a page, or as plain text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Reply {
    #[default]
    Json,
    Html,
    Text,
}

/// `route post "/orders/{id}" as visitor { open: yes  body: order }`, in a
/// workflow: a plain address of the web. A request begins a run, and what the
/// run returns is the answer itself.
#[derive(Debug, Clone, Default)]
pub struct Route {
    /// Who may ask, how often, from which pages, and for how long it is
    /// waited: as an endpoint says it. Its `path` is the method and the path,
    /// `POST /orders/{id}`: two methods at one path are two doors.
    pub door: Expose,
    /// `get`, `post`, `put`, `patch` or `delete`.
    pub method: String,
    /// `/orders/{id}`: a part in braces is an input of the workflow.
    pub path: String,
    pub reply: Reply,
    /// `body: order`: the input that is the whole body of the request.
    pub body: Option<String>,
    /// `headers: { browser: "User-Agent" }`: an input, and the header of the
    /// request it is read from.
    pub headers: Vec<(String, String)>,
    /// `scripts: [chat]`: the imported texts that run in its page. No other
    /// script does, whatever the page holds.
    pub scripts: Vec<String>,
}

impl Route {
    /// The parts of its path, and whether each is an input.
    pub fn parts(&self) -> impl Iterator<Item = (&str, bool)> {
        self.path.split('/').filter(|s| !s.is_empty()).map(|s| {
            match s.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
                Some(name) => (name, true),
                None => (s, false),
            }
        })
    }
}

/// `events shop { url: ...  source: "..."  send order_placed as "..." }`: where
/// the signals of this program go besides, as CloudEvents.
#[derive(Debug, Clone)]
pub struct EventsDecl {
    pub name: String,
    pub url: Option<String>,
    /// The NAME of the variable that holds the address.
    pub url_var: Option<String>,
    /// The NAME of the variable that holds the key.
    pub key: Option<String>,
    /// `header: "aeg-sas-key"`: where the key goes; unsaid, it is
    /// `Authorization: Bearer`.
    pub header: Option<String>,
    /// `oauth { ... }`, `basic { ... }`, `digest { ... }`, or one of these by
    /// its name (`oauth: erp`), in place of a key. It is held as an `api`
    /// holds its own, under the name of the block, and so it is checked,
    /// asked for, kept and renewed the same way.
    pub door: Option<Box<Endpoint>>,
    /// What an event says it is from, unless its signal says so itself.
    pub source: String,
    pub form: Form,
    /// `asyncapi: "shop.yaml"`: what the broker's own document says of it.
    pub document: Option<crate::asyncapi::Document>,
    /// `ids: own`: an event has the id its signal was given, as it is, with
    /// nothing before it; unsaid (`whole`), `order_placed/A-17`.
    pub own_ids: bool,
    /// `trail: shared`: an event says where its signal has been, and one that
    /// comes goes on from what it says of that.
    pub trail: bool,
    /// `group: "desks"`: what several servers hear a broker under, each
    /// message going to one of them.
    pub group: Option<String>,
    /// `subscribe: r"..."`: what is said first on a WebSocket that is heard.
    pub subscribe: Vec<String>,
    /// `data: avro`: what its values go as, and what a message is read as
    /// that does not say what it holds. Unsaid, JSON.
    pub data: Option<crate::coded::Sort>,
    /// `registry: SCHEMAS_URL`: the schema registry its values are numbered
    /// by, and the NAME of the variable that holds its address.
    pub registry: Option<String>,
    pub registry_var: Option<String>,
    pub sends: Vec<Sends>,
    /// What it hears (`hear "parcels/#" as carrier { ... }`) stands among the
    /// webhooks of the program, each with its `heard`: here, how many.
    pub hears: usize,
    pub line: usize,
}

/// `send order_placed o as "com.example.order.placed" to "orders/{o.id}"`.
#[derive(Debug, Clone)]
pub struct Sends {
    pub signal: String,
    /// What the value is called in the place it goes to.
    pub bind: Option<String>,
    /// The `type` its events have: the signal's name when unsaid.
    pub kind: Option<String>,
    /// The topic, the queue or the subject, on a message broker.
    pub to: Option<Expr>,
    /// `headers { "x-order": o.id }`: those it has besides.
    pub headers: Vec<(String, Expr)>,
    pub line: usize,
}

/// How an event is put in a message: `form:` of an `events` block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Form {
    /// All of it in the body.
    #[default]
    Whole,
    /// Its attributes as headers, and its value as the body.
    Headers,
    /// Its value alone: no event to who hears it, only a message.
    Plain,
}

impl EventsDecl {
    /// How the events of a signal go, if they do.
    pub fn sends(&self, signal: &str) -> Option<&Sends> {
        self.sends.iter().find(|s| s.signal == signal)
    }

    /// The `type` of the events of a signal, if it is sent.
    pub fn kind_of(&self, signal: &str) -> Option<&str> {
        let s = self.sends(signal)?;
        Some(s.kind.as_deref().unwrap_or(&s.signal))
    }
}

/// `webhook "/github" from github key GITHUB_SECRET as robot { ... }`: where
/// another service says that something happened. The server checks that the
/// call is signed with the key, and the line that hears it says a signal.
#[derive(Debug, Clone)]
pub struct Webhook {
    /// `/github`: where the service sends its calls.
    pub path: String,
    /// Whose way of signing it is: one of `webhook::SENDERS`; `header`
    /// for a service that signs the body under a header of its own; `token`
    /// for one that signs nothing, and sends the key itself in a header.
    pub from: String,
    /// `from header "X-Acme-Signature"`, `from token "X-Gitlab-Token"`: where
    /// the signature is, or the key.
    pub header: String,
    /// `event: "X-Acme-Event"`, of a `from header`: the header that names
    /// what happened. Unsaid, it is the `type` of the body.
    pub event: Option<String>,
    /// `id: "X-Acme-Delivery"`, of a `from header`: the header that names
    /// the delivery, the same when it is sent again.
    pub id: Option<String>,
    /// The NAME of the variable that holds the key. Never the key.
    pub key: String,
    /// The role the signals are said as.
    pub role: String,
    /// `verify: WHATSAPP_VERIFY`: the variable that holds the word a service
    /// says when it first looks at the address (`GET ?hub.challenge=...`).
    pub verify: Option<String>,
    /// Of an `events` block: what it hears at a message broker. No address of
    /// the server is this one's then, and no key.
    pub heard: Option<Hears>,
    /// `trail: shared`: what comes goes on from where it says it has been.
    pub trail: bool,
    pub lines: Vec<Heard>,
    pub line: usize,
}

/// `hear "parcels/#", "letters/#" as carrier { ... }`, in `events shop`.
#[derive(Debug, Clone)]
pub struct Hears {
    pub block: String,
    pub topics: Vec<String>,
}

impl Webhook {
    /// Whether it is what this `events` block hears.
    pub fn of(&self, block: &str) -> bool {
        self.heard.as_ref().is_some_and(|h| h.block == block)
    }

    /// What it is, for whoever reads of it: `webhook "/github"`, or `events
    /// shop, hear "parcels/#"`.
    pub fn what(&self) -> String {
        match &self.heard {
            None => format!("webhook \"{}\"", self.path),
            Some(_) => format!("events {}", self.path),
        }
    }
}

/// `on "pull_request" p: PullEvent where p.action == "opened" emit
/// pr_opened(p.pull_request)`, in a `webhook`.
#[derive(Debug, Clone)]
pub struct Heard {
    /// The events it hears, by the names the service gives them; none for
    /// `on any`.
    pub events: Vec<String>,
    pub bind: String,
    pub ty: Type,
    /// With its text.
    pub cond: Option<(Expr, String)>,
    pub signal: String,
    pub value: Expr,
    /// `{ id: p.id }`: what the signal says beside its value.
    pub said: Option<Box<crate::attributes::Said>>,
    pub line: usize,
}

impl Heard {
    /// Whether it hears events of this name.
    pub fn names(&self, event: &str) -> bool {
        self.events.is_empty() || self.events.iter().any(|e| e == event)
    }
}

/// `signal signup_spike: Spike`: something that happened, with what is known
/// about it. A workflow emits it; others begin because of it.
#[derive(Debug, Clone)]
pub struct SignalDecl {
    pub name: String,
    pub ty: Type,
    /// `signal site_down: Alert priority urgent`: what `received.priority`
    /// reads for a signal of this name (`normal` if not said).
    pub priority: Option<String>,
    /// `kept 30d`: how long one that nobody has taken is kept (else 7 days).
    pub kept: Option<String>,
    pub line: usize,
}

impl SignalDecl {
    /// How long one is kept, in ms.
    pub fn kept_ms(&self) -> u64 {
        let said = self.kept.as_deref().and_then(crate::expr::duration_ms);
        said.map_or(crate::inbox::KEPT_MS, |ms| ms as u64)
    }
}

/// `on signal signup_spike as owner`, in a workflow: it begins, as that role,
/// each time the signal is emitted, with the signal as its first input.
#[derive(Debug, Clone)]
pub struct Listen {
    pub signal: String,
    /// `on signal order_placed and order_paid`: the others there must be, one
    /// of each, for one run to begin. It is given each, in this order.
    pub and: Vec<String>,
    /// `where p.order == o.id`: which of them belong together, read of the
    /// inputs they are given as, and its text.
    pub joins: Option<(Expr, String)>,
    /// `within 3d`: how far apart the first and the last of them may come. As
    /// long as they are kept if unset.
    pub within: Option<String>,
    pub role: String,
    /// `gather 2m`: the signals that arrive within this window of the first
    /// one begin one run, which is given the list. As written.
    pub gather: Option<String>,
    /// `gather 1d until orders.len >= 100`: those gathered begin their run as
    /// soon as this holds for them, read of the input they are given as; and
    /// its text.
    pub enough: Option<(Expr, String)>,
    /// `at most 6 per hour`: runs this listener may begin in an hour; what
    /// arrives over it is gathered into the next.
    pub cap: Option<i64>,
    /// `skip r when r.stars >= 4`: signals it does not begin a run for, read
    /// before any model is asked: the name the signal has there, the
    /// condition, and its text.
    pub skip: Option<(String, Expr, String)>,
    /// `urgent e when e.kind == "site.down"`: a signal it holds for begins
    /// a run at once, alone, without waiting for the window, and is not
    /// counted by `at most`. As `skip`: the name, the condition, its text.
    pub urgent: Option<(String, Expr, String)>,
    pub line: usize,
}

impl Listen {
    /// The signals it hears, in the order of the inputs they are given as.
    pub fn signals(&self) -> impl Iterator<Item = &str> {
        std::iter::once(&self.signal)
            .chain(&self.and)
            .map(String::as_str)
    }

    /// Whether what comes is kept until there is enough for a run: a run is
    /// not begun by each.
    pub fn gathers(&self) -> bool {
        self.gather.is_some() || !self.and.is_empty()
    }

    /// The input of the workflow that this signal is given as.
    pub fn input<'w>(&self, w: &'w Workflow, signal: &str) -> Option<&'w Param> {
        w.params.get(self.signals().position(|s| s == signal)?)
    }

    /// As it is written, after `on signal`.
    pub fn said(&self) -> String {
        let joins = self.joins.as_ref();
        let joins = joins.map_or(String::new(), |(_, src)| format!(" where {src}"));
        let within = self.within.as_ref();
        let within = within.map_or(String::new(), |d| format!(" within {d}"));
        let all: Vec<&str> = self.signals().collect();
        format!("{}{joins}{within}", all.join(" and "))
    }
}

/// The `team` block: what every workflow of the program works towards, and
/// the figures they all read and move.
#[derive(Debug, Clone, Default)]
pub struct Team {
    pub goal: Option<String>,
    pub metrics: Vec<Metric>,
    /// A condition on the metrics that says the goal is met, and its text.
    pub targets: Vec<(Expr, String, usize)>,
    pub line: usize,
}

#[derive(Debug, Clone)]
pub struct Metric {
    pub name: String,
    pub ty: Type,
    /// What it is before anyone has posted it.
    pub start: Value,
    pub line: usize,
}

/// A tool called by the engine, with no model in between: what it is given
/// is written in the program, and what it answers is held to a type.
#[derive(Debug, Clone)]
pub struct CallStep {
    pub tool: String,
    pub args: Vec<(String, Expr)>,
    pub out_name: String,
    pub out_type: Type,
    /// `{ on fail transient { retry 3 backoff 2s } }`, of the call itself: a
    /// workflow's `on fail` is for its tasks.
    pub on_fail: Option<Vec<Action>>,
    pub within: Option<Within>,
    pub quiet: Option<Within>,
    /// The line of the `calls { ... }` whose `on fail` it has, when it says
    /// none of its own.
    pub shared: Option<usize>,
    /// `metadata: { desk: "refunds" }`: said with what it did.
    pub metadata: Facts,
    pub line: usize,
    pub num: usize,
    pub def: u32,
}

impl CallStep {
    /// `call shop.tell(...)`, with no `-> name: Type`: what it answers is not
    /// read, whatever it is.
    pub fn unread(&self) -> bool {
        self.out_name.contains('\u{b7}')
    }

    /// The name of the step where a person reads it.
    pub fn shown(&self) -> &str {
        self.out_name.split('\u{b7}').next().unwrap_or("")
    }

    /// `called`, with what the step says of itself.
    pub fn on_record(&self, mut called: serde_json::Value) -> serde_json::Value {
        if let Some(facts) = &self.metadata {
            called["metadata"] = serde_json::Value::Object((**facts).clone());
        }
        called
    }
}

/// `calls { within: 20s  on fail transient { retry 3 } }`, in a workflow: what
/// every `call` of it has that does not say so itself.
#[derive(Debug, Clone)]
pub struct Calls {
    pub on_fail: Option<Vec<Action>>,
    pub within: Option<Within>,
    pub quiet: Option<Within>,
    pub line: usize,
}

impl Calls {
    /// Gives it to the calls below, and says whether there is one.
    pub fn give(&self, steps: &mut [Step]) -> bool {
        let mut any = false;
        for s in steps {
            match s {
                Step::Call(c) => {
                    any = true;
                    match (&mut c.on_fail, &self.on_fail) {
                        (own @ None, Some(all)) => {
                            *own = Some(all.clone());
                            c.shared = Some(self.line);
                        }
                        // One that says how it ends (`skip`) and nothing of
                        // trying again is tried again as the others are.
                        (Some(own), Some(all)) => crate::failure::tries_of(own, all),
                        _ => {}
                    }
                    if c.within.is_none() {
                        c.within = self.within.clone();
                    }
                    if c.quiet.is_none() {
                        c.quiet = self.quiet.clone();
                    }
                }
                Step::Workflow(w) => any |= self.give(&mut w.body.steps),
                s => {
                    for b in s.blocks_mut() {
                        any |= self.give(b);
                    }
                }
            }
        }
        any
    }
}

#[derive(Debug, Clone)]
pub struct Say {
    /// `notify owner "..."`: the role it is for. A `say` is for whoever
    /// follows the run.
    pub to: Option<String>,
    /// `say plan: value`: the name a value is told under, for a program that
    /// follows the run.
    pub name: Option<String>,
    pub text: Vec<Part>,
    /// It is said in the conversation its workflow shares.
    pub talks: bool,
    pub line: usize,
    pub num: usize,
    pub def: u32,
}

impl Say {
    /// The value told under a name.
    pub fn value(&self) -> Option<(&str, &Expr)> {
        match (&self.name, self.text.as_slice()) {
            (Some(name), [Part::Expr(e)]) => Some((name, e)),
            _ => None,
        }
    }

    /// The word it is written with.
    pub fn word(&self) -> &'static str {
        match self.to {
            Some(_) => "notify",
            None => "say",
        }
    }

    /// What it leaves on the journal.
    pub fn event(&self) -> &'static str {
        match self.to {
            Some(_) => "notify.sent",
            None => "said",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Wait {
    /// As written: `30s`, `n * 30s`, `until day`.
    pub time: String,
    pub how: Lasts,
    /// No step of the program: the time that a `try within 10m` has.
    pub limit: bool,
    pub line: usize,
    pub num: usize,
    pub def: u32,
}

/// `undo { call cancel(id: booking.id) }`: how what was done is put right.
/// Its steps are played only if the workflow fails or is told to stop after
/// it, the last one written down first.
#[derive(Debug, Clone)]
pub struct Undo {
    pub steps: Vec<Step>,
    /// `undo` alone: the steps, by their numbers, whose doing the engine
    /// itself puts back as it was, for it is the one that keeps it: a note, a
    /// memory, an item of a queue. `steps` holds nothing then.
    pub back: Vec<usize>,
    /// Every word of it that may be a name it reads: the values these have
    /// where it stands are written down with it.
    pub words: Vec<String>,
    pub line: usize,
    pub num: usize,
    pub def: u32,
}

/// How long a `wait` is.
#[derive(Debug, Clone)]
pub enum Lasts {
    /// `wait 30s`: `Wait.time` says it.
    Fixed,
    /// `wait n * 30s`: that many times the duration, worked out as the wait
    /// begins.
    Times(Expr, String),
    /// `wait until day`: up to a date or a moment. One gone by is no wait.
    Until(Expr),
}

impl Lasts {
    /// The value it is worked out from, if it is.
    pub fn value(&self) -> Option<&Expr> {
        match self {
            Lasts::Fixed => None,
            Lasts::Times(e, _) | Lasts::Until(e) => Some(e),
        }
    }

    pub fn value_mut(&mut self) -> Option<&mut Expr> {
        match self {
            Lasts::Fixed => None,
            Lasts::Times(e, _) | Lasts::Until(e) => Some(e),
        }
    }
}

/// `within: 2m`, `within: item.seconds * 1s`: how long one attempt of a task,
/// or one try of a call, may take; `quiet: 20s`: how long nothing at all may
/// come of it.
#[derive(Debug, Clone)]
pub struct Within {
    /// As written.
    pub time: String,
    pub how: Lasts,
}

/// `wait for signal customer_replied where reply.thread == tid timeout 3d ->
/// reply`: the run waits, parked on its journal, for a signal that is its
/// own, and goes on with the value (or none, when the time ran out).
#[derive(Debug, Clone)]
pub struct WaitSignal {
    pub signal: String,
    /// What makes a signal this run's: read with the signal's value named as
    /// the step names its result (`reply`), and the run's own values.
    pub cond: Option<Expr>,
    pub cond_src: String,
    /// As written: `3d`. A wait for a signal always has an end: in a way of
    /// a `race` it may leave it to the other ways, and in a branch to one
    /// that stops it (`open`); it then fails when the longest wait there is
    /// has gone by.
    pub timeout: String,
    /// `timeout days * 1d`: worked out as the wait begins.
    pub long: Lasts,
    pub open: bool,
    /// `from now`: one said before the wait began is not heard.
    pub fresh: bool,
    /// The name given the value: the signal's type with `?`, none when the
    /// time ran out.
    pub out_name: String,
    /// `wait for signal order and payment where p.order == o.id ... -> o, p`:
    /// the others there must be, each with its name. They come together, or
    /// none of them does.
    pub and: Vec<(String, String)>,
    pub line: usize,
    pub num: usize,
    pub def: u32,
}

impl WaitSignal {
    /// Each signal it waits for, with the name it is given.
    pub fn each(&self) -> impl Iterator<Item = (&str, &str)> {
        let others = self.and.iter().map(|(s, n)| (s.as_str(), n.as_str()));
        std::iter::once((self.signal.as_str(), self.out_name.as_str())).chain(others)
    }

    /// Its signals, as they are written: `order and payment`.
    pub fn signals(&self) -> String {
        let all: Vec<&str> = self.each().map(|(s, _)| s).collect();
        all.join(" and ")
    }

    /// Its names, as they are written: `o, p`.
    pub fn names(&self) -> String {
        let all: Vec<&str> = self.each().map(|(_, n)| n).collect();
        all.join(", ")
    }

    /// Its name in a plan: what the program calls what comes, or else the
    /// signal itself (`listen` hears some it gives no name to).
    pub fn called(&self) -> &str {
        match self.out_name.starts_with('\u{b7}') {
            true => &self.signal,
            false => &self.out_name,
        }
    }
}

/// `fixes.status(id)`, or `fixes.figures()` (no key), or `loans(id)`, or
/// `archive.status(run)`, inside the condition of a `wait until`: how it
/// stands each time the condition is asked, under the name put in its place.
#[derive(Debug, Clone)]
pub struct QueueRead {
    /// The queue, the memory, or the workflow one of whose runs it is.
    pub queue: String,
    pub key: Option<Expr>,
    pub bind: String,
}

/// `wait until desk.free > 0 timeout 3d -> held`: until what the program
/// keeps (its notes, its queues, the team's figures) is as the condition says.
#[derive(Debug, Clone)]
pub struct WaitHeld {
    pub cond: Expr,
    pub cond_src: String,
    /// `connect calendar for user "To put it in your calendar." timeout 2d ->
    /// done` waits so too: until that person is signed in at the service. What
    /// it `looks` at is one connection, by the set and whose it is.
    pub connect: Option<Connect>,
    /// What the condition reads of a queue or of a memory: each stands in
    /// `cond` as a name.
    pub looks: Vec<QueueRead>,
    /// As for a signal: how long at the most, and whether it may leave that
    /// to the other ways of a `race`.
    pub timeout: String,
    pub long: Lasts,
    pub open: bool,
    /// Whether it held in time. With no name, one that did not fails.
    pub out_name: Option<String>,
    pub line: usize,
    pub num: usize,
    pub def: u32,
}

impl WaitHeld {
    /// As a message names it.
    pub fn shown(&self) -> String {
        match self.connect {
            Some(_) => self.cond_src.clone(),
            None => format!("wait until {}", self.cond_src),
        }
    }

    /// The same beside the word `wait`, as a plan has it.
    pub fn awaited(&self) -> String {
        match self.connect {
            Some(_) => format!("to {}", self.cond_src),
            None => format!("until {}", self.cond_src),
        }
    }
}

/// What a `connect` says beside whom it asks.
#[derive(Debug, Clone)]
pub struct Connect {
    /// The tool set whose calls act on the account.
    pub set: String,
    /// What it is for, as the person reads it.
    pub why: Option<Vec<Part>>,
}

/// `follow get_pr(id: pr.id) -> now: Pr every 30m for 2d until now.checks ==
/// "green" wake on pr_updated as u where u.id == pr.id { ... }`: look at
/// something with a tool, and look again, until a condition holds or the time
/// is up.
#[derive(Debug, Clone)]
pub struct Follow {
    /// The look: one `call`, a tool the engine calls itself.
    pub look: Vec<Step>,
    pub every: String,
    /// How long it is followed, from the first look.
    pub within: String,
    pub until: Expr,
    pub until_src: String,
    pub wake: Option<FollowWake>,
    /// Steps played after each look that did not end the follow.
    pub steps: Vec<Step>,
    pub line: usize,
    pub num: usize,
    pub def: u32,
}

/// `wake on pr_updated as u where u.id == pr.id`: a signal that brings the
/// next look forward.
#[derive(Debug, Clone)]
pub struct FollowWake {
    pub signal: String,
    pub bind: String,
    pub cond: Option<Expr>,
    pub cond_src: String,
}

/// `watch r in list_reviews() by r.id from now emit review_received(r)`, as
/// the step of the workflow a top-level `watch` stands for: the engine calls
/// the tool, compares the items by key with the keys it has seen, and
/// emits a signal for each new one.
#[derive(Debug, Clone)]
pub struct Watch {
    pub name: String,
    pub item: String,
    /// One `call`, binding the list of items under `item`'s plural.
    pub look: Vec<Step>,
    pub key: Expr,
    pub key_src: String,
    /// Items seen again with other content are told too.
    pub changed: bool,
    /// The first look tells every item, not only those that come after.
    pub from_start: bool,
    pub signal: String,
    pub value: Expr,
    pub line: usize,
    pub num: usize,
    pub def: u32,
}

/// `emit signup_spike(value)`
#[derive(Debug, Clone)]
pub struct Emit {
    pub signal: String,
    pub value: Expr,
    /// `{ id: order.id  expires: 30m }`: what it says beside its value.
    pub said: Option<Box<crate::attributes::Said>>,
    /// `sent within 10s`: the step is done once the `events` blocks that send
    /// the signal have handed it over, and fails when one could not in time.
    pub sent: Option<Box<Within>>,
    pub line: usize,
    pub num: usize,
    pub def: u32,
}

/// `post signups = value` or `post signups += value`
#[derive(Debug, Clone)]
pub struct Post {
    pub metric: String,
    pub add: bool,
    pub value: Expr,
    pub line: usize,
    pub num: usize,
    pub def: u32,
}

/// One note a workflow keeps between runs: `last_run: Text = ""`, in its
/// `notes { ... }`.
#[derive(Debug, Clone)]
pub struct NoteDecl {
    pub name: String,
    pub ty: Type,
    /// What it is before any run has written it.
    pub default: Expr,
    /// `Text untrusted`: what is kept was written by someone outside.
    pub untrusted: bool,
    pub line: usize,
}

/// `notes care { last_run: Text = "" }`, at the top of a file: notes kept
/// under a name, which every workflow that begins a run may read
/// (`care.last_run`) and write (`note care.last_run = today`).
#[derive(Debug, Clone)]
pub struct SharedNotes {
    pub name: String,
    pub notes: Vec<NoteDecl>,
    /// `notes claim per run { … }`: the data of one case. Each run begins
    /// with its own, the workflows it plays read and write the same, and
    /// they are on its journal, not on the board.
    pub per_run: bool,
    pub line: usize,
}

impl SharedNotes {
    /// The type of the value its name reads as: a record of its notes.
    pub fn type_name(&self) -> String {
        format!("{}.notes", self.name)
    }
}

/// `queue fixes: Fix by store`: work that outlives a run. Each item is a
/// `Fix`; `store` names it, so that the same work is one item, not two.
#[derive(Debug, Clone)]
pub struct QueueDecl {
    pub name: String,
    pub ty: Type,
    pub by: String,
    /// `owned by reviews`: only the workflows this agent works in take or
    /// close its items; any workflow may hand work over (`add`, `defer`).
    pub owner: Option<String>,
    /// `helped by care, social`: agents whose workflows may add evidence
    /// and comments to its items (`mark q f evidence ...`) and hand items
    /// in, but not take, close, refuse or otherwise mark them.
    pub helpers: Vec<String>,
    /// `at most 3 taken`: how many of its items may be held by runs at once.
    pub wip: Option<i64>,
    /// `at most 5 attempts`: how many runs may fail on an item before it is
    /// set aside (`keep::TRIES` when the queue does not say).
    pub tries: Option<i64>,
    /// `evidence Receipt`: what an item is closed with, when it is not text.
    pub evidence: Option<Type>,
    /// `for clerk, manager`: the people who may take, pass on, note on and
    /// close its items themselves.
    pub people: Vec<String>,
    /// `seen by manager`: beside those, who may look at its items. Nobody
    /// else may, where it says so.
    pub seen: Vec<String>,
    /// `begin at once`: whoever takes an item is at it from then on.
    pub at_once: bool,
    /// `release after 2h`: whoever has had an item in hand for so long has
    /// it no more.
    pub release: Option<Lapse>,
    /// `expires in 30m to dead`: how long an item that says nothing else is
    /// for anybody, and the queue it goes to then.
    pub expires: Option<(String, Option<String>)>,
    pub line: usize,
}

impl QueueDecl {
    /// The type of an item taken from the queue: the fields of the type,
    /// and what the queue knows of the item.
    pub fn item_type(&self) -> String {
        format!("{}.item", self.name)
    }
}

/// What `q.status(key)` answers: the type, and the choice of its state.
pub const ITEM_STATUS: &str = "Carried";
pub const ITEM_STATE: &str = "CarriedState";
/// The states an item can be in, `none` for an item the queue never had.
pub const ITEM_STATES: [&str; 6] = ["none", "ready", "deferred", "taken", "done", "blocked"];

/// What an item is as work, said where it is carried, marked or closed:
/// `priority high due in 2d assign "ana" stage "..." next "..." evidence e
/// comment "..."`. Each is optional; what is not said is left as it was.
#[derive(Debug, Clone, Default)]
pub struct Work {
    pub priority: Option<Expr>,
    pub due: Option<Due>,
    pub assign: Option<Expr>,
    pub stage: Option<Expr>,
    pub next: Option<Expr>,
    pub evidence: Option<Expr>,
    pub comment: Option<Expr>,
    /// What happens once `due` has passed.
    pub late: Option<Late>,
    /// `expires in 30m`: nobody takes it after that; and what happens then.
    pub expires: Option<Due>,
    pub gone: Option<Late>,
    /// `assign ops`: written as a word, the name of an agent or a role.
    pub assign_word: bool,
    /// `then emit fixed(f)`: the signal said once it is closed, by whoever.
    pub then: Option<(String, Expr)>,
}

/// `else notify owner "..." emit late(f)`: what happens, once, when a time
/// that stands on an item passes. At least one of the two.
#[derive(Debug, Clone, Default)]
pub struct Late {
    pub notify: Option<(String, Expr)>,
    pub emit: Option<(String, Expr)>,
}

impl Late {
    pub fn exprs_mut(&mut self) -> impl Iterator<Item = &mut Expr> {
        let both = [&mut self.notify, &mut self.emit];
        both.into_iter().flatten().map(|(_, e)| e)
    }
}

impl Work {
    pub fn is_empty(&self) -> bool {
        self.priority.is_none()
            && self.due.is_none()
            && self.assign.is_none()
            && self.stage.is_none()
            && self.next.is_none()
            && self.evidence.is_none()
            && self.comment.is_none()
            && self.late.is_none()
            && self.expires.is_none()
            && self.then.is_none()
    }
    /// Whether it says only what a helper may add: evidence and comments.
    pub fn helps_only(&self) -> bool {
        self.priority.is_none()
            && self.due.is_none()
            && self.assign.is_none()
            && self.stage.is_none()
            && self.next.is_none()
            && self.late.is_none()
            && self.expires.is_none()
            && self.then.is_none()
    }
    pub fn exprs_mut(&mut self) -> Vec<&mut Expr> {
        let mut out: Vec<&mut Expr> = vec![];
        out.extend(self.priority.iter_mut());
        let times = [&mut self.due, &mut self.expires].into_iter().flatten();
        out.extend(times.filter_map(Due::value_mut));
        out.extend(self.assign.iter_mut());
        out.extend(self.stage.iter_mut());
        out.extend(self.next.iter_mut());
        out.extend(self.evidence.iter_mut());
        out.extend(self.comment.iter_mut());
        let times = [&mut self.late, &mut self.gone];
        out.extend(times.into_iter().flatten().flat_map(|l| l.exprs_mut()));
        out.extend(self.then.iter_mut().map(|(_, e)| e));
        out
    }
    pub fn exprs(&self) -> Vec<&Expr> {
        let mut out: Vec<&Expr> = vec![];
        out.extend(self.priority.iter());
        let times = [&self.due, &self.expires].into_iter().flatten();
        out.extend(times.filter_map(Due::value));
        out.extend(self.assign.iter());
        out.extend(self.stage.iter());
        out.extend(self.next.iter());
        out.extend(self.evidence.iter());
        out.extend(self.comment.iter());
        out
    }
}

/// `due 2026-12-20` (or any text that is a date or a moment), `due in 2d`.
#[derive(Debug, Clone)]
pub enum Due {
    At(Expr),
    In(String),
    /// `due in n * 1h`: that many times the duration, from when it is said.
    Times(Expr, String),
}

impl Due {
    /// What it is worked out from.
    pub fn value(&self) -> Option<&Expr> {
        match self {
            Due::At(e) | Due::Times(e, _) => Some(e),
            Due::In(_) => None,
        }
    }

    pub fn value_mut(&mut self) -> Option<&mut Expr> {
        match self {
            Due::At(e) | Due::Times(e, _) => Some(e),
            Due::In(_) => None,
        }
    }
}

/// The priorities of an item, the most pressing first: what `.ready`
/// takes first. `normal` if none is said.
pub const PRIORITIES: [&str; 4] = ["urgent", "high", "normal", "low"];
/// The type of an item's priority, and of a signal's.
pub const PRIORITY: &str = "Priority";
/// What `q.figures()` answers.
pub const FIGURES: &str = "CarriedFigures";
/// What `received` holds of each signal that began a run.
pub const RECEIVED: &str = "Received";

/// `on ready fixes as ops`, in a workflow.
#[derive(Debug, Clone)]
pub struct ReadyListen {
    pub queue: String,
    pub role: String,
    /// `skip j when j.kind != "letter"`: such an item begins no run.
    pub skip: Option<(String, Expr, String)>,
    /// `ahead`: somebody waits for what is in the queue. Its runs are not
    /// refused by a window of the quota shorter than a day, and go before
    /// the tenant's others.
    pub ahead: bool,
    pub line: usize,
}

/// Which of the items that are ready a loop takes: its own name for one, the
/// condition, and the condition as written.
#[derive(Debug, Clone)]
pub struct Fit {
    pub name: String,
    pub cond: Expr,
    pub src: String,
}

/// `when desk.free < 3 as owner`, `on change desk.free as owner`, in a
/// workflow: a run of it begins each time this comes to hold, or changes
/// (`src/when.rs`).
#[derive(Debug, Clone)]
pub struct WhenListen {
    /// `when`: a condition. Otherwise a value, or the name of a memory.
    pub holds: bool,
    pub on: Expr,
    pub src: String,
    /// What it reads of a queue: each stands in `on` as a name.
    pub looks: Vec<QueueRead>,
    pub role: String,
    pub line: usize,
}

impl WhenListen {
    pub fn word(&self) -> &'static str {
        match self.holds {
            true => "when",
            false => "on change",
        }
    }
    /// `on change customers`: the memory, each record of which tells.
    pub fn memory<'f>(&self, file: &'f File) -> Option<&'f MemoryDecl> {
        match &self.on {
            Expr::Var(n) if !self.holds => file.memory(n),
            _ => None,
        }
    }
}

/// When a deferred item is ready again.
#[derive(Debug, Clone)]
pub enum Until {
    /// `until 2027-01-04`, `until "2027-01-04T09:00:00Z"`, `until due`: a
    /// date or a moment, as a text.
    At(Expr),
    /// `for 1d`: this long after the step.
    After(String),
    /// `until connected(store)`: when the rule holds, asked of the item each
    /// time a run looks for what is ready.
    Rule(String, Vec<Expr>),
}

/// What a step does with what is kept.
#[derive(Debug, Clone)]
pub enum KeepOp {
    /// `note last_run = today`, `note themes += "x"`; `note care.last_run =
    /// today` writes a note of the shared notes `care` (`set`).
    Note {
        set: Option<String>,
        name: String,
        add: bool,
        /// `anyway`: the write does not mind that another run wrote first.
        anyway: bool,
        value: Expr,
    },
    /// `add fixes fix`, `defer fixes fix until ...`, `defer fixes f for 1d`,
    /// with what the item is as work (`priority high due in 2d ...`).
    Put {
        queue: String,
        item: Expr,
        until: Option<Until>,
        reason: Option<Expr>,
        work: Box<Work>,
        /// `add fixes fix replacing`: found again while it is open, the item
        /// is this one, not what it was.
        replacing: bool,
    },
    /// `close fixes f done`, `close fixes f blocked "why"`, `close fixes f
    /// done evidence receipt`.
    Close {
        queue: String,
        item: Expr,
        done: bool,
        reason: Option<Expr>,
        work: Box<Work>,
        /// `anyway`: though somebody has it in hand.
        anyway: bool,
    },
    /// `release fine "the case has changed"`, `pass fixes f to "ben"`: the
    /// program moves work that people have.
    Move(Box<Moves>),
    /// `mark fixes f stage "waiting for approval" next "ask finance"`: what
    /// an open item is as work changes, and it is not taken.
    Mark {
        queue: String,
        item: Expr,
        work: Box<Work>,
    },
    /// `hand fixes f to pricing within 1d done within 3d else notify owner
    /// "..."`: the item is carried in another employee's queue, with a time
    /// to take it and a time to finish it; the item of `from`, if said, is
    /// closed there as handed.
    Hand {
        from: Option<String>,
        queue: String,
        item: Expr,
        accept: Option<String>,
        finish: Option<String>,
        /// `else notify owner "..." emit late(f)`: when a time passes.
        late: Option<Late>,
        reason: Option<Expr>,
        work: Box<Work>,
    },
    /// `refuse pricing p "not a price question"`: an item handed in is
    /// not taken on; it goes back to the queue it came from, if any.
    Refuse {
        queue: String,
        item: Expr,
        reason: Expr,
    },
    /// `let w = fixes.figures()`: the queue's work figures, from its history.
    Count { queue: String, bind: String },
    /// `for f in fixes.ready`: takes what is ready and binds the list.
    Take {
        queue: String,
        bind: String,
        /// `limit 20`, `limit most`.
        limit: Option<Width>,
        /// `where j.kind == "letter"`: the others stay as they are.
        fit: Option<Fit>,
    },
    /// `let s = reviews.status(key)`: what state the item of that key is
    /// in, and which workflow holds or closed it, without taking it.
    Look {
        queue: String,
        key: Expr,
        bind: String,
    },
    /// `show State { ... }`: what this run says of itself, for whoever asks
    /// how it stands. The last one said counts.
    Show { value: Expr },
    /// `let a = account.status(user)`: how the run of that workflow stands,
    /// by its id, or by what it is `one per` of.
    Stand {
        workflow: String,
        which: Expr,
        bind: String,
    },
    /// `cancel account(user) "asked to leave" -> stopped`: that run is told
    /// to stop.
    Stop {
        workflow: String,
        which: Expr,
        reason: Option<Expr>,
        bind: Option<String>,
    },
    /// `cancel every claim "the office is closed" -> stopped`: each run of
    /// the workflow that has not ended is told to stop; how many were.
    StopEvery {
        workflow: String,
        reason: Option<Expr>,
        bind: Option<String>,
    },
    /// `tell account(user) "Look in France only" -> heard`: a word to the
    /// agents at work in that run.
    Tell {
        workflow: String,
        which: Expr,
        text: Expr,
        bind: Option<String>,
    },
    /// `recall users(id) -> found`, `recall docs similar(q) top 3 -> near`:
    /// what is remembered now, read by the step itself.
    Recall { read: KeptRef, bind: String },
    /// `remember users(id) { name: name }`: these fields of what is
    /// remembered, or one more turn of a session.
    Remember { write: Remembers },
    /// `forget users(id)`: nothing is remembered of it from here on.
    Forget {
        name: String,
        key: Expr,
        src: String,
    },
    /// `propose rule refunds auto when cents <= 5000 because "..."`: the
    /// run asks the roles that may change the rule; only a yes sets it.
    Propose {
        /// `propose_refunds`: what a test answers it by.
        name: String,
        rule: String,
        level: Level,
        when: Option<String>,
        because: Expr,
    },
}

/// What the program does with work that is in somebody's hands, or is put to
/// them: a question that is open beside the step, or an item of a queue.
#[derive(Debug, Clone)]
pub struct Moves {
    pub how: Moving,
    pub of: Moved,
    pub to: Option<MoveTo>,
    /// As it was at first: with no draft of whoever had it.
    pub fresh: bool,
    pub reason: Option<Expr>,
    /// Whether it was there to be moved.
    pub bind: Option<String>,
    /// The questions it may be, by the number of their step, and how many
    /// loops each shares with this one (`moves::aim`).
    pub aims: Vec<(usize, usize)>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Moving {
    /// Back to all it is for.
    Release,
    /// To somebody else.
    Pass,
    /// Whoever has it begins it again, from the start.
    Restart,
}

impl Moving {
    pub const ALL: [(&'static str, Moving); 3] = [
        ("release", Moving::Release),
        ("pass", Moving::Pass),
        ("restart", Moving::Restart),
    ];
    pub fn word(self) -> &'static str {
        let own = Moving::ALL.iter().find(|(_, m)| *m == self);
        own.expect("each has its word").0
    }
}

#[derive(Debug, Clone)]
pub enum Moved {
    /// The question that gives this name.
    Ask(String),
    Item {
        queue: String,
        item: Expr,
    },
}

#[derive(Debug, Clone)]
pub enum MoveTo {
    /// Somebody of whom it is for; or, where it is a word and the program
    /// has a role called so, that role.
    One(Expr),
    /// `manager(case.lead)`.
    Role(String, Vec<AskedOf>),
}

impl MoveTo {
    /// The role it goes to, and who of it: none where it goes to a person.
    pub fn role<'a>(&'a self, roles: &[String]) -> Option<(&'a str, &'a [AskedOf])> {
        match self {
            MoveTo::Role(role, people) => Some((role, people)),
            MoveTo::One(Expr::Var(w)) if roles.contains(w) => Some((w, &[])),
            MoveTo::One(_) => None,
        }
    }
}

impl Moves {
    pub fn exprs(&self) -> Vec<&Expr> {
        let mut out: Vec<&Expr> = vec![];
        if let Moved::Item { item, .. } = &self.of {
            out.push(item);
        }
        match &self.to {
            Some(MoveTo::One(e)) => out.push(e),
            Some(MoveTo::Role(_, people)) => {
                out.extend(people.iter().filter_map(|p| p.who.as_ref()))
            }
            None => {}
        }
        out.extend(&self.reason);
        out
    }
    pub fn exprs_mut(&mut self) -> Vec<&mut Expr> {
        let mut out: Vec<&mut Expr> = vec![];
        if let Moved::Item { item, .. } = &mut self.of {
            out.push(item);
        }
        match &mut self.to {
            Some(MoveTo::One(e)) => out.push(e),
            Some(MoveTo::Role(_, people)) => {
                out.extend(people.iter_mut().filter_map(|p| p.who.as_mut()))
            }
            None => {}
        }
        out.extend(&mut self.reason);
        out
    }
    /// The queue, where it is an item of one.
    pub fn queue(&self) -> Option<&String> {
        match &self.of {
            Moved::Item { queue, .. } => Some(queue),
            Moved::Ask(_) => None,
        }
    }
    /// `release fine`, `pass fixes`.
    pub fn said(&self) -> String {
        let of = match &self.of {
            Moved::Item { queue, .. } => queue,
            Moved::Ask(name) => name,
        };
        format!("{} {of}", self.how.word())
    }
}

#[derive(Debug, Clone)]
pub struct Keep {
    pub op: KeepOp,
    /// An `undo` alone stands under it: what it writes over is written down.
    pub was: bool,
    pub line: usize,
    pub num: usize,
    pub def: u32,
}

impl Keep {
    /// What the step says of the item as work, if it says anything.
    pub fn work(&self) -> Option<&Work> {
        match &self.op {
            KeepOp::Put { work, .. }
            | KeepOp::Close { work, .. }
            | KeepOp::Mark { work, .. }
            | KeepOp::Hand { work, .. } => Some(work),
            _ => None,
        }
    }
    /// The expressions of what it says of the item as work.
    pub fn op_work_exprs(&self) -> Vec<&Expr> {
        self.work().map(|w| w.exprs()).unwrap_or_default()
    }
    /// What happens when a time it puts on an item passes.
    pub fn lates(&self) -> impl Iterator<Item = &Late> {
        let handed = match &self.op {
            KeepOp::Hand { late, .. } => late.as_ref(),
            _ => None,
        };
        handed
            .into_iter()
            .chain(self.work().and_then(|w| w.late.as_ref()))
            .chain(self.work().and_then(|w| w.gone.as_ref()))
    }
    /// The signals said for it later: when a time passes, and when its item
    /// is closed.
    pub fn later_signals(&self) -> impl Iterator<Item = &(String, Expr)> {
        let late = self.lates().filter_map(|l| l.emit.as_ref());
        late.chain(self.work().and_then(|w| w.then.as_ref()))
    }
    /// Whether it speaks of runs, and needs no board to do so.
    pub fn of_runs(&self) -> bool {
        if let KeepOp::Move(m) = &self.op {
            return matches!(m.of, Moved::Ask(_));
        }
        matches!(
            self.op,
            KeepOp::Show { .. }
                | KeepOp::Stand { .. }
                | KeepOp::Stop { .. }
                | KeepOp::StopEvery { .. }
                | KeepOp::Tell { .. }
        )
    }
    /// The event the journal holds when the step has been played.
    pub fn event(&self) -> &'static str {
        match self.op {
            KeepOp::Note { .. } => "note.written",
            KeepOp::Put { .. } => "queue.put",
            KeepOp::Close { .. } => "queue.closed",
            KeepOp::Take { .. } => "queue.taken",
            KeepOp::Look { .. } => "queue.looked",
            KeepOp::Recall { ref read, .. } if read.similar.is_some() => "memory.recalled",
            KeepOp::Recall { .. } => "memory.read",
            KeepOp::Remember { .. } => "memory.written",
            KeepOp::Forget { .. } => "memory.forgotten",
            KeepOp::Mark { .. } => "queue.marked",
            KeepOp::Hand { .. } => "queue.handed",
            KeepOp::Refuse { .. } => "queue.refused",
            KeepOp::Count { .. } => "queue.counted",
            KeepOp::Propose { .. } => "rule.proposed",
            KeepOp::Show { .. } => "run.shown",
            KeepOp::Stand { .. } => "run.looked",
            KeepOp::Stop { .. } => "run.stopped",
            KeepOp::StopEvery { .. } => "runs.stopped",
            KeepOp::Move(_) => "work.moved",
            KeepOp::Tell { .. } => "run.spoken",
        }
    }
    /// The name it gives what it read, or did.
    pub fn name_mut(&mut self) -> Option<&mut String> {
        match &mut self.op {
            KeepOp::Count { bind, .. }
            | KeepOp::Take { bind, .. }
            | KeepOp::Look { bind, .. }
            | KeepOp::Stand { bind, .. }
            | KeepOp::Recall { bind, .. } => Some(bind),
            KeepOp::Stop { bind, .. }
            | KeepOp::StopEvery { bind, .. }
            | KeepOp::Tell { bind, .. } => bind.as_mut(),
            _ => None,
        }
    }
    /// What the step is called in a plan and in the journal's addresses.
    pub fn label(&self) -> String {
        match &self.op {
            KeepOp::Note {
                set: Some(set),
                name,
                ..
            } => format!("note {set}.{name}"),
            KeepOp::Note { name, .. } => format!("note {name}"),
            KeepOp::Put { queue, until, .. } => match until {
                Some(_) => format!("defer {queue}"),
                None => format!("add {queue}"),
            },
            KeepOp::Close { queue, .. } => format!("close {queue}"),
            KeepOp::Take { queue, .. } => format!("take {queue}"),
            KeepOp::Look { queue, .. } => format!("look {queue}"),
            KeepOp::Recall { read, .. } => format!("recall {}", read.name),
            KeepOp::Remember { write } => format!("remember {}", write.name),
            KeepOp::Forget { name, .. } => format!("forget {name}"),
            KeepOp::Mark { queue, .. } => format!("mark {queue}"),
            KeepOp::Hand { queue, .. } => format!("hand {queue}"),
            KeepOp::Refuse { queue, .. } => format!("refuse {queue}"),
            KeepOp::Count { queue, .. } => format!("count {queue}"),
            KeepOp::Propose { rule, .. } => format!("propose {rule}"),
            KeepOp::Show { .. } => "show".into(),
            KeepOp::Stand { workflow, .. } => format!("status {workflow}"),
            KeepOp::Stop { workflow, .. } => format!("cancel {workflow}"),
            KeepOp::StopEvery { workflow, .. } => format!("cancel every {workflow}"),
            KeepOp::Move(m) => m.said(),
            KeepOp::Tell { workflow, .. } => format!("tell {workflow}"),
        }
    }
    pub fn says(&self) -> &'static str {
        match self.op {
            KeepOp::Note { .. } => "writes a note kept for the next run",
            KeepOp::Put { until: Some(_), .. } => "carries an item to a later run",
            KeepOp::Put { .. } => "carries an item, ready now",
            KeepOp::Close { .. } => "closes an item, done or blocked",
            KeepOp::Take { .. } => "takes the items that are ready",
            KeepOp::Look { .. } => "reads the state of an item, without taking it",
            KeepOp::Recall { .. } => "reads what is remembered",
            KeepOp::Remember { .. } => "writes what is remembered, for the runs to come",
            KeepOp::Forget { .. } => "forgets what was remembered",
            KeepOp::Mark { .. } => "says what an open item is as work",
            KeepOp::Hand { .. } => {
                "hands an item to another queue, with times to take and finish it"
            }
            KeepOp::Refuse { .. } => "refuses an item handed in, back to where it came from",
            KeepOp::Count { .. } => "reads a queue's work figures, from its history",
            KeepOp::Propose { .. } => "proposes a change to a rule; a person decides",
            KeepOp::Show { .. } => "says how the run stands, for whoever asks",
            KeepOp::Stand { .. } => "reads how another run stands",
            KeepOp::Stop { .. } => "tells another run to stop",
            KeepOp::StopEvery { .. } => "tells every run of a workflow to stop",
            KeepOp::Move(_) => "moves work that people have in hand, or are asked for",
            KeepOp::Tell { .. } => "says something to the agents of another run",
        }
    }
}

/// One line of the program's `policy`: what holds for every run, in every
/// workflow, whatever the tasks say.
#[derive(Debug, Clone)]
pub enum Policy {
    /// `approve tool_call mail.* by owner timeout 24h`: a person says yes to
    /// each call; with a timeout, no answer in that time is a no.
    Approve(String, String, Option<String>, usize),
    /// `limit tool_call mail.* to 20`: calls per run.
    LimitCalls(String, i64, usize),
    /// `limit total shop.refund.cents to 100000`: what one input of a tool
    /// adds up to over the calls of a run: the tool, the input, the most,
    /// and the currency of an input that is an amount of money (the most is
    /// then in its smallest unit).
    LimitTotal(String, String, i64, usize, Option<String>),
    /// `limit turns 300`: model turns per run.
    LimitTurns(i64, usize),
    /// `limit tokens input 200000`, `limit tokens output 20000`, `limit
    /// tokens 220000`: tokens the models of a run read, write, or both.
    LimitTokens(TokenSide, i64, usize),
    /// `limit money "2.00" USD`: millionths of the currency, per run; or,
    /// with `per day`, for every run of the program together, each day.
    LimitMoney(i64, String, String, bool, usize),
    /// `limit steps 50000000`, `limit depth 200000`, `limit rounds 5000`
    /// (or `unlimited`): how far a computation may go before the run says
    /// it will not end. `None` lifts the limit.
    LimitRun(RunLimit, Option<i64>, usize),
    /// `tools verified only`: every tool the program lets in has a contract,
    /// a test that calls it and, on an MCP server, an entry in `tools.lock`.
    VerifiedOnly(usize),
    /// `retries idempotent only`: a task that can be tried again (by an
    /// `on fail`, or played again after a crash) is offered no tool that
    /// acts unless the tool is `once`.
    IdempotentRetries(usize),
    /// `keep journals 90d`: a finished run's journal is deleted this long
    /// after the run last wrote to it (`leash prune`, and the server).
    KeepJournals(String, usize),
    /// `keep journals last 100`: of each workflow, so many finished runs at
    /// most; an older one is deleted.
    KeepLast(usize, usize),
    /// `keep notes 180d`, `keep carried 30d`: how long what workflows keep
    /// between runs is kept (`notes`: since last written; `carried`: closed
    /// items, since they were closed).
    KeepState(String, String, usize),
    /// `redact emails, cards after 7d`: a finished run's journal no longer
    /// holds these kinds of personal data once it is this old.
    Redact(Vec<String>, String, usize),
    /// `migrate waiting runs auto`, `... ask`, `... never`, optionally `for
    /// refund, intake`: what happens to the runs that wait when a new version
    /// of the program is deployed (§11). The mode (`auto`, `ask`, `never`)
    /// and the workflows it is for (all, when empty). Not part of what a
    /// run is carried over on: it says how the move is decided, not what a
    /// run does.
    Migrate(String, Vec<String>, usize),
    /// `sign journals with JOURNAL_KEY`: every line of a run's journal is
    /// signed with the Ed25519 key in that variable. The name of the
    /// variable, never the key, is in the file.
    SignJournals(String, usize),
    /// `limit tool_call mail.send to 40 per hour`, `... per customer(to)`,
    /// `limit money "300.00" USD per month for support`, `limit turns 200
    /// per hour`: a limit over a window of time, over a key of the call, or
    /// for one agent. Counted on the board, decided once on the journal.
    Counted(Box<Counted>),
    /// `approve tool_call X by finance, not starter, quorum 2 of [a, b]`:
    /// what separates the people who say yes from the run's own, beside the
    /// `Approve` line of the same pattern.
    Duty(Box<Duty>),
}

/// How long the window of a limit is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Window {
    Hour,
    Day,
    Week,
    Month,
    /// `30d`, `12h`: as written.
    Span(String),
    /// `per sliding hour`, `per sliding 30m`: the time just before each
    /// call, as long as `hour`, `day`, `week` or the duration written (as
    /// written). A burst across a boundary of fixed slices can be twice the
    /// limit; over this window it cannot.
    Sliding(String),
}

/// What a counted limit counts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Counting {
    /// Calls to the tools a pattern speaks of.
    Calls(String),
    /// What one input of one tool adds up to: tool, input, and the currency
    /// of an input that is an amount of money.
    Total(String, String, Option<String>),
    /// Model turns.
    Turns,
    /// Money in a currency, in millionths: currency, the amount as written.
    Money(String, String),
}

/// A limit over a window and/or a key and/or one agent.
#[derive(Debug, Clone)]
pub struct Counted {
    pub what: Counting,
    /// A number of calls or turns, the sum of an input, or millionths.
    pub most: i64,
    /// `per hour`: none is the run.
    pub window: Option<Window>,
    /// `per customer(to)`: what the counts are kept for, with the name it is
    /// given, the expression over the call's inputs, and its source.
    pub key: Option<(String, Expr, String)>,
    /// `for support`, or the agent of the `policy for` block it is in.
    pub agent: Option<String>,
    /// `else wait`: what does not fit waits until it does, where a limit
    /// refuses it otherwise.
    pub wait: bool,
    pub line: usize,
}

/// The extra conditions of an `approve` line.
#[derive(Debug, Clone)]
pub struct Duty {
    pub pattern: String,
    /// `not starter`: the person who started the run may not say yes.
    pub not_starter: bool,
    /// `quorum 2 of [finance, owner]`: this many different people, each of
    /// one of these roles.
    pub quorum: Option<(usize, Vec<String>)>,
    /// `else admin after 4h`: a question nobody of the role answered in
    /// that time is put to this role as well, on record, once.
    pub backup: Option<(String, String)>,
    /// `timeout 24h skip "nobody was there"`: past the timeout the call is
    /// not made and the agent goes on without it, told why; without `skip`
    /// a timeout is a no.
    pub skip: Option<String>,
    /// `refused skip`, with words for the agent or none: a no does not fail
    /// the task. The call is not made, and the agent hears why and goes on.
    pub refused: Option<String>,
    /// `queued`: the call is not awaited. It is handed to a run of its own
    /// that asks the person and makes the call on a yes; this run goes on.
    pub queued: bool,
    /// `queued as asked`: whoever approves the call may not change its inputs.
    pub as_asked: bool,
    pub line: usize,
}

/// `policy for support { ... }`: what holds for one agent (and for those
/// that start from it), on top of the program's own policy. It can only
/// tighten.
#[derive(Debug, Clone, Default)]
pub struct AgentPolicy {
    pub agent: String,
    pub line: usize,
    /// `allow tools [a, b.*]`: with one, every tool it does not name is
    /// `never` for the agent. Several lines each hold.
    pub allow: Vec<(Vec<String>, usize)>,
    /// `deny tools a, b.*`.
    pub deny: Vec<(Vec<String>, usize)>,
    /// `approve`, `limit` lines, as the program's own are.
    pub lines: Vec<Policy>,
    /// `gate tool_call ... { require ... }`, with the line.
    pub gates: Vec<(Hook, usize)>,
}

/// How far an agent may go alone with one call, strictest last: `auto`
/// (alone), `notify` (alone, and those who decide are told), `ask role`
/// (a person of that role says yes first), `never` (refused).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Level {
    Auto,
    Notify,
    Ask(String),
    Never,
}

impl Level {
    /// How strict: the higher, the stricter.
    pub fn rank(&self) -> u8 {
        match self {
            Level::Auto => 0,
            Level::Notify => 1,
            Level::Ask(_) => 2,
            Level::Never => 3,
        }
    }
    /// `auto`, `notify`, `ask owner`, `never`.
    pub fn word(&self) -> String {
        match self {
            Level::Auto => "auto".into(),
            Level::Notify => "notify".into(),
            Level::Ask(r) => format!("ask {r}"),
            Level::Never => "never".into(),
        }
    }
    /// Read back from its words.
    pub fn parse(text: &str) -> Option<Level> {
        let mut w = text.split_whitespace();
        let l = match (w.next()?, w.next()) {
            ("auto", None) => Level::Auto,
            ("notify", None) => Level::Notify,
            ("never", None) => Level::Never,
            ("ask", Some(r)) => Level::Ask(r.to_string()),
            _ => return None,
        };
        w.next().is_none().then_some(l)
    }
    /// The stricter of two; the first when they are as strict.
    pub fn stricter(self, other: Level) -> Level {
        if other.rank() > self.rank() {
            other
        } else {
            self
        }
    }
}

/// `rule refunds for shop.refund { ... }` in the policy: for each call to
/// the tools it names, the first arm whose condition holds says how far the
/// agent goes alone; the `may change` lines say who may move that, and how
/// far, while the program runs. `rule actions for every action { ... }`
/// speaks of every tool that acts, of every set (or of the sets it names
/// after `in`); `for [a.x, b.*]` of a list.
#[derive(Debug, Clone)]
pub struct AutoRule {
    pub name: String,
    /// What the rule speaks of, as written: `shop.refund`, `mail.*`,
    /// `every action`, `[a.x, b.y]`.
    pub target: String,
    /// The tools it names: patterns, as `approve` matches them.
    pub tools: Vec<String>,
    /// `every action`: of the tools named, only those that act.
    pub actions: bool,
    pub arms: Vec<RuleArm>,
    pub bounds: Vec<RuleBound>,
    pub line: usize,
    /// The agent whose `policy for` block holds it: the rule speaks of the
    /// calls that agent makes, and nobody else's.
    pub agent: Option<String>,
}

impl AutoRule {
    /// Whether the rule speaks of calls to this tool.
    pub fn covers(&self, file: &File, full: &str) -> bool {
        self.tools.iter().any(|p| tool_matches(p, full)) && (!self.actions || tool_acts(file, full))
    }
    /// The arms that can decide a call to this tool, in order: those for
    /// it, up to the first that holds for every call to it.
    pub fn arms_for(&self, full: &str) -> Vec<&RuleArm> {
        let mut out = vec![];
        for a in self.arms.iter().filter(|a| a.applies(full)) {
            out.push(a);
            if a.when.is_none() {
                break;
            }
        }
        out
    }
    /// The one tool the rule names, when it names one.
    pub fn single(&self) -> Option<&str> {
        match self.tools.as_slice() {
            [one] if !self.actions && !one.ends_with('*') => Some(one),
            _ => None,
        }
    }
    /// Every declared tool the rule speaks of.
    pub fn covered(&self, file: &File) -> Vec<String> {
        file.tools
            .iter()
            .flat_map(|e| e.names.iter().map(move |n| format!("{}.{n}", e.name)))
            .filter(|full| self.covers(file, full))
            .collect()
    }
}

/// Whether a tool changes something outside the program, by what the
/// program says of it: its contract (`acts`, `once`, an api tool that is
/// not a `get`, unless it `reads`), its set's `reads:` and `once:` lists. A
/// tool nothing describes may do anything: it acts.
pub fn tool_acts(file: &File, full: &str) -> bool {
    match file.contract(full) {
        Some(c) => crate::taint::acts(c),
        None => file.short_contract(full).map(|(a, _)| a).unwrap_or(true),
    }
}

/// `auto when cents <= 2000`, or `never otherwise` (no condition); `always
/// ask owner for shop.refund when cents > 5000, else admin after 4h`.
#[derive(Debug, Clone)]
pub struct RuleArm {
    pub level: Level,
    pub when: Option<(Expr, String)>,
    /// `for shop.refund`: the arm speaks only of calls to these tools.
    pub tools: Vec<String>,
    /// `always`: no setting loosens the calls this arm decides.
    pub always: bool,
    /// `else admin after 4h`: who is asked as well, and when (an `ask` arm).
    pub backup: Option<(String, String)>,
    /// `timeout 24h`: a question nobody answered in that time is a no.
    pub timeout: Option<String>,
    /// `timeout 24h skip "why"`: past the timeout the call is let go.
    pub skip: Option<String>,
    /// `refused skip`: a no is told to the agent, which goes on without it.
    pub refused: Option<String>,
    /// `queued`: the question is not awaited; a run of its own asks it and
    /// makes the call on a yes.
    pub queued: bool,
    /// `queued as asked`: whoever approves the call may not change its inputs.
    pub as_asked: bool,
    /// `auto otherwise even untrusted`: the calls this arm lets go without a
    /// person may be asked for by an agent that reads text from outside.
    pub untrusted: bool,
    pub line: usize,
}

impl RuleArm {
    /// What names the arm in the store: its condition as written, with the
    /// tools it is for.
    pub fn src(&self) -> String {
        let tools = match self.tools.as_slice() {
            [] => String::new(),
            [one] => format!("for {one}"),
            many => format!("for [{}]", many.join(", ")),
        };
        match (&self.when, tools.is_empty()) {
            (Some(w), true) => w.1.clone(),
            (Some(w), false) => format!("{tools} when {}", w.1),
            (None, true) => "otherwise".into(),
            (None, false) => tools,
        }
    }
    /// Whether the arm speaks of calls to this tool.
    pub fn applies(&self, full: &str) -> bool {
        self.tools.is_empty() || self.tools.iter().any(|p| tool_matches(p, full))
    }
}

/// `owner may change it up to auto when cents <= 10000`: the loosest the
/// role may set, for the calls the condition holds for (all, without one),
/// of the tools it names (all the rule's, without `for`). `even untrusted`:
/// the role's choice holds for calls that carry text from outside, which
/// the compiler otherwise only lets through with a person's yes.
#[derive(Debug, Clone)]
pub struct RuleBound {
    pub role: String,
    pub up_to: Level,
    pub when: Option<(Expr, String)>,
    pub tools: Vec<String>,
    pub untrusted: bool,
    /// `in one run`: what that role loosens holds for the run whose question
    /// it answers, and is never the program's setting.
    pub one_run: bool,
    pub line: usize,
}

impl RuleBound {
    pub fn applies(&self, full: &str) -> bool {
        self.tools.is_empty() || self.tools.iter().any(|p| tool_matches(p, full))
    }
    /// As written, after the role: `up to auto for shop.refund when cents <= 100`.
    pub fn said(&self) -> String {
        let mut s = format!("up to {}", self.up_to.word());
        if self.one_run {
            s.push_str(" in one run");
        }
        match self.tools.as_slice() {
            [] => {}
            [one] => s.push_str(&format!(" for {one}")),
            many => s.push_str(&format!(" for [{}]", many.join(", "))),
        }
        if let Some(w) = &self.when {
            s.push_str(&format!(" when {}", w.1));
        }
        if self.untrusted {
            s.push_str(" even untrusted");
        }
        s
    }
}

/// What a program may raise, or lift, to let a computation go on: the steps
/// of one evaluation, the calls of an `fn` open at once, the rounds of a
/// loop with no `up to`.
/// What `limit tokens` counts: what the models read, what they write, or both.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenSide {
    Input,
    Output,
    Both,
}

impl TokenSide {
    pub fn word(self) -> &'static str {
        match self {
            TokenSide::Input => "input",
            TokenSide::Output => "output",
            TokenSide::Both => "input and output",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunLimit {
    Steps,
    Depth,
    Rounds,
}

impl RunLimit {
    pub fn word(self) -> &'static str {
        match self {
            RunLimit::Steps => "steps",
            RunLimit::Depth => "depth",
            RunLimit::Rounds => "rounds",
        }
    }
}

/// `sandbox { root: "work"  timeout: 60s }`: the code a model writes
/// (`run_python`, `run_shell`, `run_js`) works on the files of a folder of
/// the program's, and has this long.
#[derive(Debug, Clone, Default)]
pub struct Sandbox {
    /// A folder inside the program's directory, as written. None: the code
    /// runs in a folder of its own, removed afterwards.
    pub root: Option<String>,
    /// How long one piece of code may run, as written (`60s`). 15 seconds
    /// if unset.
    pub timeout: Option<String>,
    /// The memory a piece of code may take, and what one file it writes may
    /// weigh, in bytes: 2 GB and 16 MB if unset.
    pub memory: Option<u64>,
    pub file: Option<u64>,
    /// `network: ["pypi.org"]`: the hosts the code may speak to, and through
    /// the engine alone (`way_out.rs`). None if unset.
    pub network: Vec<String>,
    /// `network: [...] untrusted`: anyone may write what the code reads there.
    pub untrusted: bool,
    /// The policy's `egress` for whoever runs the code, put there for a call.
    pub egress: crate::egress::Rules,
    pub line: usize,
}

/// Whether a tool's full name (`set.tool`) is one a pattern speaks of.
pub fn tool_matches(pattern: &str, full: &str) -> bool {
    match pattern.strip_suffix('*') {
        Some(prefix) => full.starts_with(prefix),
        None => pattern == full,
    }
}

/// `rule short(t: Text) = t.words <= 40`: a condition with a name, written
/// once and asked wherever a condition goes.
#[derive(Debug, Clone)]
pub struct RuleDecl {
    pub name: String,
    pub params: Vec<Param>,
    pub body: Expr,
    /// The condition as written, for the people and the agents it is shown to.
    pub src: String,
    pub line: usize,
}

impl RuleDecl {
    /// `short(t) means: t.words <= 40`
    pub fn meaning(&self) -> String {
        let names: Vec<&str> = self.params.iter().map(|p| p.name.as_str()).collect();
        format!("{}({}) means: {}", self.name, names.join(", "), self.src)
    }
}

/// `schedule cron "0 9 * * 1-5" zone "Europe/Paris" as owner`
#[derive(Debug, Clone)]
pub struct Schedule {
    pub when: When,
    /// An IANA time zone; UTC if unset.
    pub zone: Option<String>,
    /// The role the run is started as.
    pub role: String,
    /// Whether a new run may begin while the last one this schedule began
    /// has not ended. By default it may not: the moment is skipped.
    pub overlap: bool,
    /// `with (segment: "SMEs", n: 5)`: what the run it begins is given,
    /// and those words as written.
    pub inputs: Vec<(String, Expr)>,
    pub inputs_src: String,
    /// `when tenant.hired.contains("care")`: whether the moment begins a run
    /// at all, asked before anything is made. A moment it says no to leaves
    /// no journal: a client who has not hired an employee pays nothing for
    /// its schedules, however many clients the server has.
    pub cond: Option<Expr>,
    pub cond_src: String,
    /// `spread 20m`: each tenant's moment is put off by a share of this
    /// that is its own and never changes, so that a hundred thousand
    /// tenants do not all begin at nine o'clock sharp.
    pub spread: Option<String>,
    /// `late 12h`: how long after its moment a run may still begin, when no
    /// server was there at that moment. A quarter of an hour if unset.
    pub late: Option<String>,
    /// `schedule shift pricing ...` or `... in shift pricing`: the shift it
    /// belongs to, whose hours a tenant may set (`shift.rs`).
    pub shift: Option<String>,
    /// `schedule shift pricing`: it begins at the shift's own moments (`when`
    /// holds them once the program is verified). False for one written with
    /// moments of its own, which moves with its shift.
    pub at_shift: bool,
    pub line: usize,
}

/// `shift pricing cron "30 7 * * *"`: the hours a part of the program works,
/// as the program writes them. A tenant may set others for itself.
#[derive(Debug, Clone)]
pub struct ShiftDecl {
    pub name: String,
    pub when: When,
    pub zone: Option<String>,
    pub line: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub enum When {
    /// Five fields: minute, hour, day of month, month, day of week.
    Cron(String),
    /// A duration, counted from the hour: `every 15m` is :00, :15, :30, :45.
    Every(String),
    /// That long after the last run it began has ended; the first, when a
    /// server starts and it never began one.
    After(String),
    /// Once, at a date and time.
    At(String),
    /// Each time a server starts with the program.
    Start,
}

impl When {
    pub fn src(&self) -> String {
        match self {
            When::Cron(c) => format!("cron \"{c}\""),
            When::Every(d) => format!("every {d}"),
            When::After(d) => format!("after {d}"),
            When::At(t) => format!("at \"{t}\""),
            When::Start => "at start".into(),
        }
    }
}

impl Schedule {
    pub fn src(&self) -> String {
        let when = match (&self.shift, self.at_shift) {
            (Some(name), true) => format!("shift {name}"),
            (Some(name), false) => format!("{} in shift {name}", self.when.src()),
            (None, _) => self.when.src(),
        };
        let zone = self
            .zone
            .as_ref()
            .map(|z| format!(" zone \"{z}\""))
            .unwrap_or_default();
        let with = if self.inputs.is_empty() {
            String::new()
        } else {
            format!(" with {}", self.inputs_src)
        };
        let spread = self
            .spread
            .as_ref()
            .map(|d| format!(" spread {d}"))
            .unwrap_or_default();
        let cond = if self.cond.is_some() {
            format!(" when {}", self.cond_src)
        } else {
            String::new()
        };
        let late = self
            .late
            .as_ref()
            .map(|d| format!(" late {d}"))
            .unwrap_or_default();
        format!("{when}{zone} as {}{with}{spread}{late}{cond}", self.role)
    }
}

#[derive(Debug, Clone)]
pub struct Param {
    pub name: String,
    pub ty: Type,
    pub default: Option<Expr>,
    /// `email: Text untrusted`: what comes in is text someone outside wrote
    /// (a customer, a web page), and is held to that wherever it goes.
    pub untrusted: bool,
    /// `email: Text pii(email)`, `token: Text secret`, `note: Text untrusted
    /// spotlight datamark`: what else the program says of what comes in.
    pub labels: Labels,
    /// What a `///` comment says of it, before it or after it on its line:
    /// shown to whoever gives it (a form, a model, a caller's schema).
    pub doc: Option<String>,
}

/// How untrusted text is marked in what a model reads (SPEC §3,
/// *Spotlighting*): every word joined by a mark (`datamark`), or the text
/// between two lines the run chose (`delimit`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spot {
    Datamark,
    Delimit,
}

impl Spot {
    pub fn word(self) -> &'static str {
        match self {
            Spot::Datamark => "datamark",
            Spot::Delimit => "delimit",
        }
    }
    pub fn of(word: &str) -> Option<Spot> {
        match word {
            "datamark" => Some(Spot::Datamark),
            "delimit" => Some(Spot::Delimit),
            _ => None,
        }
    }
}

/// What a program says of a value besides `untrusted`, written after its
/// type: the kinds of personal data it holds (`pii`, `pii(email, iban)`),
/// that it is a secret (`secret`), and how it is spotlit (`spotlight
/// datamark`). The compiler follows them through the program as it follows
/// `untrusted`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Labels {
    /// The kinds of personal data, by their word in a policy (`emails`).
    pub pii: Vec<String>,
    pub secret: bool,
    pub spot: Option<Spot>,
}

impl Labels {
    pub fn is_empty(&self) -> bool {
        self.pii.is_empty() && !self.secret && self.spot.is_none()
    }
    /// Whether it says the value is private: personal data or a secret.
    pub fn private(&self) -> bool {
        !self.pii.is_empty() || self.secret
    }
}

/// `mask emails before model`, `deny cards to model *`, `allow ibans to tool
/// bank.*`: one line of a program's data policy (SPEC §8, *Data in flight*),
/// in the `policy` or in a `policy for <agent>`.
#[derive(Debug, Clone)]
pub struct DataLine {
    pub verb: DataVerb,
    /// Kinds of personal data, by their word (`emails`); `secrets` is the
    /// values of the machine's keys.
    pub kinds: Vec<String>,
    pub to: DataTo,
    /// The `policy for` it was written in.
    pub agent: Option<String>,
    pub line: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataVerb {
    Mask,
    Deny,
    Allow,
}

/// Where data goes: to a model (every, those of one agent, or those that
/// run on this machine), or to a tool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DataTo {
    Model(Door),
    Tool(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Door {
    All,
    Local,
    Agent(String),
}

/// `egress allow [api.crm.example, "*.shop.example"]` or `egress deny
/// private`: where the engine may speak to (SPEC §3, *Where the engine may
/// go*), in the `policy` or in a `policy for <agent>`.
#[derive(Debug, Clone, Default)]
pub struct EgressLine {
    /// The hosts allowed: `api.crm.example`, `*.shop.example`. Empty with
    /// `deny_private`.
    pub allow: Vec<String>,
    /// `egress deny private`: no loopback, link-local or private address.
    pub deny_private: bool,
    pub agent: Option<String>,
    pub line: usize,
}

#[derive(Debug, Clone)]
pub struct Workflow {
    /// One written among the steps of another, with an `undo` right after it.
    pub undone: bool,
    pub name: String,
    pub params: Vec<Param>,
    pub out_name: Option<String>,
    pub out_type: Type,
    pub body: Body,
    pub line: usize,
    /// Position among its parent's steps; the plan address is built from it.
    pub num: usize,
    /// A fingerprint of the whole workflow as written.
    pub def: u32,
    /// A fingerprint of what surrounds its steps: its header, settings and hooks.
    pub frame: u32,
    /// Written as a `task` of its own (`task welcome(name: Text) -> note:
    /// Text { ... }`): its agent and failure policy come from where it is run.
    pub from_task: bool,
    /// What `///` lines just above its declaration say it does: the words an
    /// agent is told of it when it is offered as a tool.
    pub doc: Option<String>,
    /// For such a task: the agent it names with `by:` has an `on fail` of
    /// its own. Set once the whole program is read.
    pub by_has_policy: bool,
    /// Its inputs that hold agents whose own `on fail` some task rests on,
    /// here or in a workflow the value goes on to: a task they perform says
    /// nothing of failures, and neither does any workflow around it. An
    /// agent that comes in from outside under one of these names has an
    /// `on fail`. Set once the whole program is read.
    pub leans: Vec<String>,
    /// The names of this workflow, inputs or not, whose agent some task of
    /// it rests on in that way.
    pub rests: Vec<String>,
}

/// What a task offers only sometimes: a tool (`refund when verified`), or a
/// form of its result it may not hand in (`Handoff when last`).
#[derive(Debug, Clone)]
pub struct Sometimes {
    pub name: String,
    /// The condition, and its words. Always, when nothing is said.
    pub when: Option<(Expr, String)>,
    pub line: usize,
}

/// `handoffs: [billing, tech] up to 4`: whom the agent at work may hand the
/// task to, who goes on in the same conversation. `speakers: [critic, writer]
/// up to 10`: whom the task's agent, which leads, may give the floor to.
#[derive(Debug, Clone)]
pub struct Hands {
    pub to: Vec<AgentRef>,
    /// `handoffs: [triage -> billing, billing -> tech]`: who may hand it to
    /// whom. None said: each to every other.
    pub links: Vec<Link>,
    /// `speakers: [critic, manager(case.lead)]`: the roles among those who may
    /// be given the floor, each with the people of it that are named.
    pub people: Whom,
    /// `led by manager`: a person says who speaks next, and when the talk is
    /// over; then the task's agent does it.
    pub leader: Option<(String, Vec<AskedOf>)>,
    /// `timeout 1d`: how long a person who has the floor, or who gives it,
    /// is waited for. The talk goes on without them.
    pub timeout: Option<String>,
    /// How many times it changes hands at most.
    pub most: u32,
    /// Only the task's own agent says who goes on, and hands in: whoever it
    /// names speaks once, and the floor is its own again.
    pub led: bool,
    pub line: usize,
    /// The task as whoever is given the floor has it, made when first asked.
    pub floor: std::sync::OnceLock<Box<Task>>,
}

/// `triage -> billing` among the `handoffs` of a task.
#[derive(Debug, Clone)]
pub struct Link {
    /// Who hands it over; None: whoever has it (a name with no arrow).
    pub from: Option<AgentRef>,
    /// To whom: its place in `Hands::to`.
    pub to: usize,
}

impl Task {
    /// People take part in it: it may wait for one of them.
    pub fn people(&self) -> Option<&Hands> {
        self.hands.as_ref().filter(|h| h.asked().next().is_some())
    }
}

impl Hands {
    /// The roles whose people take part, and who of each.
    pub fn asked(&self) -> impl Iterator<Item = (&str, &[AskedOf])> {
        let all = self.people.iter().chain(&self.leader);
        all.map(|(role, people)| (role.as_str(), people.as_slice()))
    }

    /// Everyone of them that is named, and as which role.
    pub fn named(&self) -> impl Iterator<Item = (&str, &AskedOf)> {
        named_in(&self.people).chain(
            self.leader
                .iter()
                .flat_map(|(role, people)| people.iter().map(move |p| (role.as_str(), p))),
        )
    }
}

/// A tool of a task with some of its inputs given by the program.
#[derive(Debug, Clone)]
pub struct Fixed {
    pub tool: String,
    pub args: Vec<(String, Expr)>,
    pub line: usize,
}

#[derive(Debug, Clone)]
pub struct Task {
    /// `require note != none else "..."`, `else skip`, `else wait timeout 3d`:
    /// what holds before it begins. Those that fail are an `ensure` here, and
    /// those that wait a `wait until`; those that leave the task out stand in
    /// `unless`, each with how many of these it comes after.
    pub needs: Vec<Step>,
    pub unless: Vec<Unless>,
    pub name: String,
    pub out_name: String,
    pub out_type: Type,
    pub label: Option<String>,
    /// `by: name`, or `by: name(value)`: the agent for this task.
    pub by: Option<AgentRef>,
    pub system: Option<Vec<Part>>,
    pub goal: Vec<Part>,
    /// `prompt: "..."` in place of `goal:`: the model is sent these words as
    /// they are, with nothing of the engine's beside them (what it can read,
    /// the checks, how to hand in, `calc`), and what it answers in words is
    /// the result where the result is a text.
    pub exact: bool,
    /// `history: chat`: what was said before, sent as the messages they
    /// were, and the value as written (`crate::history`).
    pub history: Option<(Expr, String)>,
    /// `conversation: chat.id`: the conversation a `remote` agent goes on in,
    /// by the name that agent gave it, and the value as written.
    pub conversation: Option<(Expr, String)>,
    /// What it is of the conversation its workflow shares.
    pub talks: Talks,
    /// `tools: [refund when verified]`: the tools of the task that are
    /// offered under a condition.
    pub tools_when: Vec<Sometimes>,
    /// `questions: reply`: the workflow of the program that answers what a
    /// `remote` agent asks while it is at the task. It is one of `tools`.
    pub questions: Option<String>,
    /// `without: [Handoff when last]`: the shapes, or the choices, of its
    /// result that the agent may not hand in (`crate::narrow`).
    pub without: Vec<Sometimes>,
    pub tools: Vec<String>,
    /// Of these, the ones an agent brings with it (`agent billing { tools:
    /// [refund] }`), each with the agents that do: nobody else who does the
    /// task is offered them.
    pub theirs: Vec<(String, Vec<String>)>,
    /// The task's own that agents bring too: who is only given the floor has
    /// these, and none of the task's others.
    pub both: Vec<(String, Vec<String>)>,
    /// Whom the task may be handed to while it is done.
    pub hands: Option<Hands>,
    /// `tools: [refund(customer: order.customer)]`: what the program gives
    /// a tool itself. The agent is not told of these inputs, and what it
    /// calls the tool with cannot change them.
    pub fixed: Vec<Fixed>,
    /// Values the agent is given besides those its text mentions.
    pub reads: Vec<String>,
    /// `requires: [add_note]`: tools the agent must have called, and been
    /// answered by, before it may hand in. Until then there is no `submit`
    /// to call.
    pub requires: Vec<String>,
    /// `answer: [calc]`: tools whose answer may be the result. When one of
    /// them answers with a value that, handed in, would pass every check,
    /// it is handed in. A small model that works the sum out and then loses
    /// its place does not have to write it down again; nothing is accepted
    /// that the task's checks would refuse.
    pub answer_from: Vec<String>,
    /// `delegates: [writer, researcher]`: the agents a task its agent makes
    /// (`new_task`, `new_workflow`) may be given to, besides its own.
    pub delegates: Vec<String>,
    /// `makes: 4`: how many tasks and workflows its agent may make, over
    /// all its attempts (`crate::made::MAKES` when it says nothing).
    pub makes: Option<usize>,
    pub autonomy: Option<Autonomy>,
    /// `fix: line.first_words(5)`: what the engine does to the result before
    /// it is checked, each in turn. For what a program does exactly and an
    /// agent does not: trimming, cutting to a length, lower case.
    pub fixes: Vec<(Expr, String)>,
    /// `within: 2m`: how long one attempt may take.
    pub within: Option<Within>,
    /// `quiet: 20s`: how long its model, or a tool of it, may say nothing.
    pub quiet: Option<Within>,
    /// `example: "Tools that last!"`: one result of the right form, shown
    /// to the agent. A small model follows one example better than a
    /// paragraph of rules.
    pub example: Option<(Expr, String)>,
    /// `empty: ok`: a text with nothing in it is a result this task may
    /// hand in. Without it, it is not.
    pub allow_empty: bool,
    /// `trace: no`: nothing of it is in the run's trace, which goes to a
    /// service of somebody else's. The journal has it.
    pub untraced: bool,
    /// `metadata: { desk: "refunds" }`: said with what it did.
    pub metadata: Vec<(String, serde_json::Value)>,
    /// `unchecked: ok`: what this task hands in is meant to be taken as it
    /// comes. Without it, a run says at its end which texts no check read.
    pub unchecked_ok: bool,
    /// `reuse: 30d`: the result is given again, to any run, for as long,
    /// when the task, its agent and all it reads are the same (`reuse.rs`).
    pub reuse: Option<String>,
    /// `reuse: 30d at most 200`: how many results are kept, the last ones.
    pub reuse_most: Option<usize>,
    pub ensures: Vec<Ensure>,
    /// `best of 3 by expert "..."`: several candidates, one picked.
    pub best: Option<BestOf>,
    pub on_fail: Option<Vec<Action>>,
    /// The house rules of its agent are among `ensures` and `fixes` (or it
    /// has none to hold to): settled by the compiler where the agent is
    /// named, by the runtime where it is handed over as a value.
    pub house: bool,
    /// `explore: 3 at least 1`: which of the tasks it is written out as.
    pub open: Option<Open>,
    /// What the task reads of the memory, the knowledge and the sessions
    /// the program declares, and what it proposes to write to them.
    pub kept: TaskKept,
    pub line: usize,
    pub num: usize,
    /// A fingerprint of the task as written, blind to layout: a run records
    /// it, and a changed program can tell which played steps it still agrees with.
    pub def: u32,
}

/// What a task says of the long-term memory, the knowledge sources and the
/// conversation sessions of the program (`reads: [customer(c.id)]`,
/// `remembers: customer(c.id) { language }`, `knows: [policies top 4]`).
#[derive(Debug, Clone, Default)]
pub struct TaskKept {
    /// `reads: [customer(c.id)]`: a memory or a session, read for one key as
    /// the task begins.
    pub reads: Vec<KeptRef>,
    /// `remembers: customer(c.id) { language, last_issue: r.summary }`.
    pub remembers: Vec<Remembers>,
    /// `knows: [policies top 4]`.
    pub knows: Vec<Knows>,
    /// `learns: copy_lessons`: its entry in `reads` is made by the parser.
    pub learns: Option<Learns>,
}

impl Task {
    /// Whether the words this agent answers in are the result: a `prompt:`
    /// whose task hands in a text. Not of a model that is shown its tools in
    /// words and answers in JSON, once there is one to show.
    pub fn in_words(&self, agent: &AgentDecl) -> bool {
        let text = match &self.out_type {
            Type::Optional(inner) => **inner == Type::Text,
            t => *t == Type::Text,
        };
        let shaped = agent.provider == "local" || agent.answers_json();
        self.exact
            && text
            && agent.does.is_none()
            && agent.provider != "remote"
            && !(shaped
                && !(self.tools_of(&agent.name).is_empty()
                    && self.hands.is_none()
                    && agent.skills.is_empty()))
    }
}

impl TaskKept {
    pub fn is_empty(&self) -> bool {
        self.reads.is_empty() && self.remembers.is_empty() && self.knows.is_empty()
    }
    /// Every expression written in it: the keys, the values, the queries.
    pub fn exprs_mut(&mut self) -> Vec<&mut Expr> {
        let mut out = vec![];
        for r in &mut self.reads {
            out.push(&mut r.key);
            out.extend(r.when.iter_mut());
            out.extend(r.filter.iter_mut().map(|(e, _)| e));
        }
        for r in &mut self.remembers {
            out.push(&mut r.key);
            out.extend(r.fields.iter_mut().map(|(_, e, _)| e));
        }
        for k in &mut self.knows {
            if let Some((e, _)) = &mut k.about {
                out.push(e);
            }
        }
        out
    }
}

/// One memory or session read for one key: `customer(c.id)`; or the
/// subjects of a memory nearest in meaning to a text: `customer similar(q)
/// top 3`.
#[derive(Debug, Clone)]
pub struct KeptRef {
    pub name: String,
    /// The key, or for `similar`, the text the subjects are compared with.
    pub key: Expr,
    /// The key as written.
    pub src: String,
    /// `similar(q) top N`: the N subjects nearest `q`, as a list.
    pub similar: Option<usize>,
    /// `chat(t) leaving`: the turns that left a `summarized` session's
    /// window and wait for this task to summarize them.
    pub leaving: bool,
    /// `chat(t) when forked`: where it does not hold, the task is given
    /// what it would be if nothing were kept.
    pub when: Option<Expr>,
    /// `chat(t).vouch("why")`: why what is kept may be read beside tools
    /// that act.
    pub vouched: Option<String>,
    /// `docs where docs.owner == user`: only the subjects of which it holds,
    /// each read by the memory's name, and as written.
    pub filter: Option<(Expr, String)>,
    /// Several subjects, nearest to no text: the last written first.
    pub any: bool,
    pub line: usize,
}

impl KeptRef {
    /// As it was written, but for `when`.
    pub fn shown(&self) -> String {
        let mut out = match self.similar {
            None => format!("{}({})", self.name, self.src),
            Some(_) if self.any => self.name.clone(),
            Some(_) => format!("{} similar({})", self.name, self.src),
        };
        if let Some((_, src)) = &self.filter {
            out.push_str(&format!(" where {src}"));
        }
        out
    }
}

/// `remembers: customer(c.id) { language, last_issue: r.summary }`: what the
/// task proposes to write to a memory, or to append to a session
/// (`{ user: m.text, assistant: r.reply }`). Each field is its name and the
/// value it takes, and the value as written; `language` alone stands for
/// the same field of the task's result.
#[derive(Debug, Clone)]
pub struct Remembers {
    pub name: String,
    pub key: Expr,
    pub src: String,
    pub fields: Vec<(String, Expr, String)>,
    pub line: usize,
}

/// `knows: [policies top 4 about ticket.body]`: the passages of a knowledge
/// source the engine finds before the model is asked. With no `about`, the
/// query is the task's goal.
#[derive(Debug, Clone)]
pub struct Knows {
    pub source: String,
    pub top: usize,
    pub about: Option<(Expr, String)>,
    /// The agent that brings it (`agent billing { knows: [tariffs] }`): it is
    /// looked up when that agent does the task, and for it alone.
    pub of: Option<String>,
    pub line: usize,
}

/// `memory customer: Profile by customer_id { keep 365d  redact emails after
/// 30d  erase on request }`: what the program remembers of each subject,
/// from one run to another. A record of the type, named by the field after
/// `by`.
#[derive(Debug, Clone)]
pub struct MemoryDecl {
    pub name: String,
    pub ty: Type,
    pub by: String,
    /// `keep 365d`: a subject nobody has written for this long is dropped.
    pub keep: Option<String>,
    /// `redact emails after 30d`.
    pub redact: Vec<(Vec<String>, String)>,
    /// `erase on request`: `leash memory ... erase` may forget a subject.
    pub erasable: bool,
    /// `recall by embedder`: subjects may be recalled by what they mean
    /// (`reads: [customer similar(q) top 3]`), compared by this agent.
    pub recall: Option<String>,
    /// `recall by embedder of problem, title`: the fields that are compared.
    /// None written, the whole record is.
    pub recall_of: Vec<String>,
    pub line: usize,
}

/// `tenant Shop { name: Text  voice: Text  refund_limit_cents: Int = 5000 }`:
/// the typed profile of each client business (tenant) the program serves,
/// read as `tenant.name` in workflows. The values come from the operator.
#[derive(Debug, Clone)]
pub struct TenantDecl {
    /// The name of the profile's type.
    pub name: String,
    /// The fields, with their defaults.
    pub fields: Vec<Param>,
    /// `from tool crm.client`: a tool of the application answers with the
    /// profile of a tenant (called with `{"tenant": id}`) instead of a file
    /// `tenants/<id>.json`.
    pub tool: Option<String>,
    pub line: usize,
}

/// `quota { runs 60 per hour  runs 500 per day  concurrent 3  weight 2 }`:
/// what each tenant may use of a server, and its share of the server's
/// attention (a fair queue weighted by `weight`).
#[derive(Debug, Clone, Default)]
pub struct QuotaDecl {
    /// Runs a tenant may begin in a window.
    pub runs: Vec<(Window, i64)>,
    /// Runs of a tenant playing at the same time.
    pub concurrent: Option<i64>,
    /// The tenant's share among the ready runs of all tenants (1 by default).
    pub weight: i64,
    /// `weight tenant.share`: a field of the tenant's own profile.
    pub weight_of: Option<String>,
    pub line: usize,
}

/// `rubric brand_voice { "speaks as 'we'"  should "one emoji at most" }`:
/// a named set of criteria, declared once and judged one by one by
/// `ensure judge by expert rubric brand_voice`.
#[derive(Debug, Clone)]
pub struct RubricDecl {
    pub name: String,
    pub criteria: Vec<Criterion>,
    pub line: usize,
}

/// One line of a rubric. A `must` (the default) has to hold; a `should` is
/// judged and reported, and does not refuse the result by itself.
#[derive(Debug, Clone)]
pub struct Criterion {
    pub text: String,
    pub must: bool,
}

/// `learns: copy_lessons last 3`: the task is shown what was refused before
/// it (by a judge or a check, or corrected by the owner), kept in a
/// `lessons` store.
#[derive(Debug, Clone)]
pub struct Learns {
    pub store: String,
    /// Show at most this many of the kept examples (the store's window,
    /// when left out).
    pub last: Option<usize>,
    pub line: usize,
}

/// `session chat by ticket { window 20 turns  keep 30d }`: the turns of one
/// conversation, kept by its key, a bounded number of them.
#[derive(Debug, Clone)]
pub struct SessionDecl {
    pub name: String,
    pub by: String,
    pub window: usize,
    pub keep: Option<String>,
    pub redact: Vec<(Vec<String>, String)>,
    pub erasable: bool,
    /// `summarized`: the turns that leave the window are kept, beside it,
    /// until a task that reads them (`chat(t) leaving`) has passed its
    /// checks, instead of being let go.
    pub summarized: bool,
    /// `calls`: a turn holds beside what was said the calls that its agent
    /// made, and what they answered.
    pub calls: bool,
    /// `names`: a turn says who spoke (`from`) and which agent answered
    /// (`by`), and another agent is told both.
    pub names: bool,
    /// Declared as `lessons NAME { ... }`: its turns are examples of what
    /// was refused, kept by the engine for the task that learns from them,
    /// keyed by the task's name.
    pub lessons: bool,
    pub line: usize,
}

impl SessionDecl {
    /// The type of a turn of the session: `chat` has `ChatTurn`.
    pub fn turn_type(&self) -> String {
        let mut s: String = self
            .name
            .split('_')
            .map(|w| {
                let mut c = w.chars();
                c.next()
                    .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                    .unwrap_or_default()
            })
            .collect();
        s.push_str("Turn");
        s
    }
}

/// `knowledge policies { from: "kb/policies/*.md"  index: bm25  lock }`:
/// text the program holds, found by the engine before a task's model is
/// asked.
#[derive(Debug, Clone, Default)]
pub struct KnowledgeDecl {
    pub name: String,
    /// `from: "kb/policies/*.md"`: files of the program (a glob, or a path).
    pub from: Vec<String>,
    /// `from tool crm.search_articles`: asked for passages, and untrusted.
    pub tool: Option<String>,
    /// `index: bm25`, or `index: meaning by embedder`.
    pub index: String,
    /// `index: meaning by embedder`: the agent (`does: embedding`) that turns
    /// each passage and each question into numbers to compare.
    pub embedder: Option<String>,
    /// `lock`: a `knowledge.lock` pins every file by its hash.
    pub lock: bool,
    /// The files it was read from, as the program holds them.
    pub files: Vec<KnowFile>,
    pub line: usize,
}

/// One file of a knowledge source: its path from the program's folder, the
/// hash of its bytes, and its text.
#[derive(Debug, Clone, Default)]
pub struct KnowFile {
    pub path: String,
    pub sha: String,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct Run {
    pub target: String,
    pub args: Vec<Expr>,
    /// As written, the name each value was given under, if any
    /// (`run welcome(company: c)`). Once the program is whole the values
    /// are in the order of the workflow's inputs and this is empty.
    pub names: Vec<Option<String>>,
    /// For each value, the agent it names outright (`senior`,
    /// `senior(company)`) when the input it goes to is an `Agent`. Filled
    /// once the program is whole.
    pub agents: Vec<Option<AgentRef>>,
    pub out_name: String,
    pub line: usize,
    pub num: usize,
    /// `spawn`: a run of its own, begun and not waited for. The name it
    /// gives is that run's id.
    pub background: bool,
    /// `begin again(state: s)`: this run ends here, and a new one of the same
    /// workflow goes on in its place. `background` is true as well: what
    /// begins is a run of its own. It gives no name.
    pub again: bool,
    /// It goes back to a workflow it may stand in (`depth`): what is drawn
    /// of the program stops there. Filled once the program is whole.
    pub deeper: bool,
    /// An `undo` stands right after it: what puts right all that it did, once
    /// it has come to its end.
    pub undone: bool,
    /// `person: clerk(handler)` of the workflow it stands in: whom a question
    /// to that role is for in what it plays, where that says nothing itself.
    pub whom: Whom,
    /// `metadata: { desk: "refunds" }`: said with what it did.
    pub metadata: Facts,
}

/// `around call when step.name != "clock.now" { ... proceed ... }`: steps
/// played before and after each step of a kind (`crate::around`). They are
/// written into the workflow before it is checked, and none is left then.
#[derive(Debug, Clone)]
pub struct Around {
    /// `call`, `task`; `step` for any.
    pub kinds: Vec<String>,
    pub when: Option<(Expr, String)>,
    /// What stands before `proceed`, and after it.
    pub before: Vec<Step>,
    pub after: Vec<Step>,
    pub line: usize,
}

impl Around {
    pub fn called(&self) -> String {
        format!("around {}", self.kinds.join(", "))
    }
}

/// Roles, and who of each: `clerk(handler)`.
pub type Whom = Vec<(String, Vec<AskedOf>)>;

#[derive(Debug, Clone)]
pub struct AskStep {
    pub role: String,
    /// `ask clerk(case.handler, not starter)`: which people of the role.
    pub people: Vec<AskedOf>,
    /// `ask clerk(case.handler), manager`: the other roles it is put to from
    /// the start, each with the people of it that are named.
    pub also: Whom,
    pub out_name: String,
    pub out_type: Type,
    pub label: Option<String>,
    pub show: Option<Expr>,
    /// `draft: before`: what the answer starts as. The person changes what is
    /// wrong in it, and what they leave out stays as it is there.
    pub draft: Option<Expr>,
    pub timeout: Option<(String, Vec<Action>)>,
    /// `else admin after 4h`: unanswered that long, the question is put to
    /// this role as well, on record, once.
    pub backup: Option<(String, String)>,
    /// `pass to manager after 1d`: unanswered that long, it is these people's
    /// to answer and nobody else's, in whoever's hands it was. In the order
    /// of time.
    pub moves: Vec<AskMove>,
    /// `release after 2h`: whoever took it and has not answered so long after
    /// has it no more.
    pub release: Option<Lapse>,
    /// `suspend up to 5d`: whoever has it may have its time stand still, for
    /// no longer than that in all.
    pub suspend: Option<String>,
    /// `begin at once`: whoever has it is at it, and one that names a single
    /// person is theirs from when it is put.
    pub at_once: bool,
    /// `early: yes`: put as its workflow begins, and answered from then on,
    /// though the run comes to it later.
    pub early: bool,
    /// `priority high`, `due in 2d`: where it stands on a worklist.
    pub press: Work,
    /// `teaches: describe`: what the person says of `show` is kept as an
    /// example for the task of that name (its `learns` store).
    pub teaches: Option<(String, usize)>,
    /// The question and its answer are said in the conversation its workflow
    /// shares, unless it says `conversation: none`.
    pub talks: bool,
    pub apart: Option<usize>,
    /// `ensure n >= 1 && n <= 90 else "Between 1 and 90"`: what an answer
    /// must be, beyond its type. One that is not is asked for again.
    pub ensures: Vec<(Ensure, usize)>,
    pub line: usize,
    pub num: usize,
    pub def: u32,
}

/// Everyone that is named, and as which role.
pub fn named_in(whom: &Whom) -> impl Iterator<Item = (&str, &AskedOf)> {
    whom.iter()
        .flat_map(|(role, people)| people.iter().map(move |p| (role.as_str(), p)))
}

/// `release after 2h`, `release fresh after 2h`: how long somebody may have
/// work in hand, and whether what they wrote goes with it.
#[derive(Debug, Clone)]
pub struct Lapse {
    pub after: String,
    pub fresh: bool,
}

/// `pass to manager(case.lead) after 1d`, in a question.
#[derive(Debug, Clone)]
pub struct AskMove {
    pub role: String,
    pub people: Vec<AskedOf>,
    pub after: String,
    /// `pass to manager fresh after 1d`: with no draft of whoever had it.
    pub fresh: bool,
}

impl AskStep {
    /// Everyone it names, whenever it is theirs.
    pub fn named(&self) -> impl Iterator<Item = (&str, &AskedOf)> {
        self.groups()
            .flat_map(|(role, people)| people.iter().map(move |p| (role, p)))
    }

    /// What the person is given to look at.
    pub fn seen(&self) -> impl Iterator<Item = &Expr> {
        self.show.iter().chain(&self.draft)
    }

    /// The roles it is put to from the start, and who of each.
    pub fn asked(&self) -> impl Iterator<Item = (&str, &[AskedOf])> {
        let also = self.also.iter().map(|(r, p)| (r.as_str(), p.as_slice()));
        std::iter::once((self.role.as_str(), self.people.as_slice())).chain(also)
    }

    /// Those, and the roles it goes to in time.
    pub fn groups(&self) -> impl Iterator<Item = (&str, &[AskedOf])> {
        let later = self.moves.iter();
        self.asked()
            .chain(later.map(|m| (m.role.as_str(), m.people.as_slice())))
    }

    /// `clerk, manager`.
    pub fn roles(&self) -> String {
        let all: Vec<&str> = self.asked().map(|(r, _)| r).collect();
        all.join(", ")
    }
}

/// What a person does with an item of a queue, in a test.
#[derive(Debug, Clone)]
pub struct ItemHand {
    pub queue: String,
    /// One of `people::ON_ITEM`.
    pub what: String,
    pub id: Expr,
    /// Who it is passed on to, why it is closed, or what is noted.
    pub said: Option<Expr>,
    pub blocked: bool,
    pub evidence: Option<Expr>,
    pub by: By,
    /// Written above the first `run` of its test: done before it begins.
    pub early: bool,
    pub line: usize,
}

impl ItemHand {
    pub fn exprs(&self) -> impl Iterator<Item = &Expr> {
        let more = self.said.iter().chain(&self.evidence);
        std::iter::once(&self.id).chain(more)
    }
    pub fn exprs_mut(&mut self) -> impl Iterator<Item = &mut Expr> {
        let more = self.said.iter_mut().chain(&mut self.evidence);
        std::iter::once(&mut self.id).chain(more)
    }
}

/// `given calendar for "u-7" not connected` and `connect calendar for "u-7"`,
/// in a test.
#[derive(Debug, Clone)]
pub struct SignsLine {
    pub set: String,
    /// None: whoever is not named by another line.
    pub who: Option<String>,
    /// Whether they are signed in from now on.
    pub is: bool,
    pub line: usize,
}

/// `away "ana" until "2027-01-05" cover "ben"`, `away "ana" for 3d`, `back
/// "ana"`, in a test.
#[derive(Debug, Clone)]
pub struct AwayLine {
    pub who: String,
    pub until: Option<String>,
    pub long: Option<String>,
    pub cover: Option<String>,
    pub fresh: bool,
    pub back: bool,
    /// Who says so.
    pub by: Option<By>,
    /// Written above the first `run` of its test: so before it begins.
    pub early: bool,
    pub line: usize,
}

/// One of the people a question names: `case.handler`, `starter`, `not
/// work(first).who`.
#[derive(Debug, Clone)]
pub struct AskedOf {
    pub not: bool,
    /// None: whoever began the run.
    pub who: Option<Expr>,
    /// As it was written.
    pub src: String,
}

/// How many items of a loop are played side by side, or how many rounds it
/// may take.
#[derive(Debug, Clone)]
pub enum Width {
    Fixed(i64),
    /// Worked out as the loop begins, and as it was written.
    Of(Expr, String),
}

/// The most items of a loop that are played at once.
pub const SIDE_BY_SIDE: i64 = 1000;

impl Width {
    pub fn fixed(&self) -> Option<i64> {
        match self {
            Width::Fixed(n) => Some(*n),
            Width::Of(..) => None,
        }
    }
}

impl std::fmt::Display for Width {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Width::Fixed(n) => write!(f, "{n}"),
            Width::Of(_, src) => write!(f, "{src}"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct For {
    pub bind: Option<String>,
    pub var: String,
    pub iter: Expr,
    /// `parallel 5`, or `parallel window`: how many items are played side by
    /// side. Absent, one after the other.
    pub parallel: Option<Width>,
    /// `isolated as name`: an item that fails is set aside instead of
    /// failing the loop; `name` is given the list of (position, reason).
    pub isolated: Option<String>,
    /// What each item set aside carries.
    pub isolated_with: Lost,
    /// It is no loop: its steps are one piece of work, played again as this
    /// says when they fail.
    pub again: Option<Again>,
    /// When an `isolated` loop stops setting failures aside and fails
    /// itself (`trip 5`, `trip n in all or 50%`): at the first of these. With
    /// none (or `trip never`), never.
    pub trip: Vec<Trip>,
    /// `first 3`: the loop ends once so many of its items have yielded
    /// something, and those still under way are stopped.
    pub first: Option<Expr>,
    pub first_src: String,
    /// `as it comes`: what it goes through is read from an answer that is
    /// still being written (`crate::runtime`, `coming.rs`).
    pub coming: bool,
    /// `and each signal claim where claim.case == id`: every such signal is
    /// one more item, for as long as an item of the loop is under way.
    pub more: Option<More>,
    /// `} once 3 as early { ... }` follows it: which items came in, and in
    /// what order, is asked by the branch beside it.
    pub counted: bool,
    /// A `stop` in an item of a loop side by side names a step of the others.
    pub deep: bool,
    pub steps: Vec<Step>,
    pub line: usize,
    pub seq: usize,
    /// A fingerprint of what it loops over.
    pub def: u32,
}

/// What `isolated as lost` tells of each item it set aside.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lost {
    /// (position, reason)
    Why,
    /// `with kind`: (position, reason, kind)
    Kind,
    /// `with failure`: (position, failure), a `Failure`.
    Failure,
}

/// `run review(x) -> r { on fail { ... } }`, `r = try { ... } on fail { ... }`:
/// what is done when a piece of work of several steps fails. What it had
/// done is put right by its own `undo`s, then all of it is played again, or
/// the run goes on without it, or ends. It is a `For` that counts its tries.
#[derive(Debug, Clone)]
pub struct Again {
    pub acts: Vec<Action>,
    /// What stands for `work(r)`: a name no program can write.
    pub work: Option<String>,
}

/// The name `work(r)` is kept under, for the result `r` of such a piece.
pub fn work_name(out: &str) -> String {
    format!("_{out}_work")
}

impl Again {
    /// Whether the run may go on without it, its value `none`.
    pub fn skips(&self) -> bool {
        crate::failure::skips(&self.acts)
    }
}

impl For {
    /// The workflow it runs, where it stands for `run review(x) -> r { on
    /// fail { ... } }`; none for a `try`.
    pub fn held_run(&self) -> Option<&Run> {
        match (self.steps.first(), &self.again) {
            (Some(Step::Run(r)), Some(_)) if r.out_name.starts_with('_') => Some(r),
            _ => None,
        }
    }

    /// Whether a failure of its steps is dealt with here, and does not end
    /// the workflow by itself.
    pub fn apart(&self) -> bool {
        self.isolated.is_some() || self.again.is_some()
    }

    /// How a message names it: `run review`, `try`, `for lead`.
    pub fn called(&self) -> String {
        match (&self.again, self.held_run()) {
            (_, Some(r)) => format!("run {}", r.target),
            (Some(_), None) => "try".into(),
            (None, _) => format!("for {}", self.var),
        }
    }
}

/// `and each signal claim where claim.case == id`, after what a loop goes
/// through. The item is under the loop's own name in the condition.
#[derive(Debug, Clone)]
pub struct More {
    pub signal: String,
    pub cond: Option<Expr>,
    pub cond_src: String,
    pub until: Option<MoreUntil>,
    pub line: usize,
    pub num: usize,
    pub def: u32,
}

/// When a loop that takes in items as they come takes no more of them.
#[derive(Debug, Clone)]
pub enum MoreUntil {
    /// `until once`: as soon as the `once` that follows the loop has what it
    /// asks for.
    Once,
    /// `until yard.closed`: as soon as this holds, of the notes as they stand
    /// when the next would be taken.
    Holds(Expr, String),
}

/// `parallel` with branches that say when they begin, or whether they do.
#[derive(Debug, Clone)]
pub struct Branches {
    pub list: Vec<Branch>,
    pub line: usize,
    /// Which block of its workflow this is, as for an `if`.
    pub seq: usize,
    pub def: u32,
    /// One step, wherever it stands, that a `stop` elsewhere names: nothing
    /// goes on beside it, and the program has no block there.
    pub lone: bool,
    /// A `stop` in one of its branches names a step, or a branch, inside
    /// another of them.
    pub deep: bool,
}

/// `report after news, prices if long { ... }`.
#[derive(Debug, Clone)]
pub struct Branch {
    pub name: Option<String>,
    pub after: After,
    /// `while news, prices`: it goes on until all of these have ended, and is
    /// then stopped.
    pub during: Vec<usize>,
    /// `if long`: asked as the branch would begin.
    pub cond: Option<(Expr, String)>,
    pub steps: Vec<Step>,
    pub line: usize,
    /// Its head as it is written: when it begins, and whether.
    pub def: u32,
    /// The branches whose results it reads, those it is after and those they
    /// were after in turn; and whether each is sure to have been played.
    pub sees: Vec<(usize, bool)>,
    /// It may come to be left out, or stopped, and what it makes is then
    /// `none`.
    pub maybe: bool,
    /// Another branch may `stop` it, or it goes on `while` others do.
    pub stopped: bool,
    /// Only a `stop` outside of its block does.
    pub afar: bool,
}

/// `stop news, size`: branches of a `parallel` around this step that go no
/// further, or steps of another line of work. The others go on, and so does
/// whoever said it.
#[derive(Debug, Clone)]
pub struct StopStep {
    pub names: Vec<(String, StopAt)>,
    pub line: usize,
    pub num: usize,
    pub def: u32,
}

/// What a `stop` names.
#[derive(Debug, Clone, PartialEq)]
pub enum StopAt {
    /// Nothing that goes on beside the step has that name.
    Unknown,
    /// The step stands in it itself.
    Own,
    /// The block by its number in the workflow, and the branch of it.
    Branch { seq: usize, lane: usize },
    /// Steps, or branches of blocks, in what goes on beside this step in the
    /// block `seq` around it: other branches of a `parallel`, other ways of a
    /// `race`, the other items of a `for ... parallel`.
    Deep { seq: usize, of: Vec<Deep> },
}

/// One place that a `stop` reaches from another branch.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Deep {
    /// The branch, or the way, around it, of the block that the `stop` is in
    /// too. (The items of a loop share their steps: it is any but its own.)
    pub within: usize,
    /// Its own block, and which branch of it.
    pub seq: usize,
    pub lane: usize,
}

impl StopStep {
    pub fn said(&self) -> String {
        let names: Vec<&str> = self.names.iter().map(|(n, _)| n.as_str()).collect();
        format!("stop {}", names.join(", "))
    }

    /// The places it reaches that are no branches of a block around it.
    pub fn deep(&self) -> impl Iterator<Item = &Deep> {
        self.names.iter().flat_map(|(_, to)| match to {
            StopAt::Deep { of, .. } => of.as_slice(),
            _ => &[],
        })
    }
}

/// What a branch waits for before it begins.
#[derive(Debug, Clone)]
pub enum After {
    /// Nothing: it begins with the block.
    Start,
    /// `after a, b`: these branches have ended, or were left out.
    All(Vec<usize>),
    /// `after 2 of a, b, c`: so many of them have ended.
    Some {
        of: Vec<usize>,
        n: Expr,
        src: String,
    },
    /// `for ... { ... } once 2 as early { ... }`: so many items of the loop,
    /// which is the branch before it, have come in. What they yielded is
    /// under the name. `once early.sum >= 100 as early`: as soon as what has
    /// come in is such (`when`).
    Items {
        n: Expr,
        src: String,
        name: Option<String>,
        when: bool,
    },
}

impl Branch {
    /// `early.sum >= 100` of a branch that begins once the items of the loop
    /// before it are such.
    pub fn items_src(&self) -> &str {
        match &self.after {
            After::Items { src, .. } => src,
            _ => "",
        }
    }

    /// Whether it waits, before it begins, for the branch of number `other`;
    /// it is itself number `at`.
    pub fn waits_for(&self, at: usize, other: usize) -> bool {
        match &self.after {
            After::Start => false,
            After::All(of) | After::Some { of, .. } => of.contains(&other),
            After::Items { .. } => at == other + 1,
        }
    }

    /// Whether it begins later than the block, or perhaps not at all.
    pub fn waits(&self) -> bool {
        !matches!(self.after, After::Start) || self.cond.is_some()
    }

    /// `report after news, prices if long`, as it is written.
    pub fn head(&self, all: &[Branch]) -> String {
        let names = |l: &[usize]| -> String {
            let of = l.iter().map(|i| all[*i].name.clone().unwrap_or_default());
            of.collect::<Vec<_>>().join(", ")
        };
        let mut said: Vec<String> = self.name.iter().cloned().collect();
        match &self.after {
            After::Start => {}
            After::All(of) => said.push(format!("after {}", names(of))),
            After::Some { of, src, .. } => said.push(format!("after {src} of {}", names(of))),
            After::Items { src, .. } => said.push(format!("once {src}")),
        }
        if !self.during.is_empty() {
            said.push(format!("while {}", names(&self.during)));
        }
        if let Some((_, src)) = &self.cond {
            said.push(format!("if {src}"));
        }
        said.join(" ")
    }
}

/// `race { ... } or { ... }`: each way begins at the same moment. The first
/// to come to its end is the one that counts; the others are told to stop,
/// and what they were waiting for is waited for no more.
#[derive(Debug, Clone)]
pub struct Race {
    pub bind: Option<String>,
    pub ways: Vec<Vec<Step>>,
    /// Where each way is written: the line of its brace.
    pub lines: Vec<usize>,
    /// `isolated as lost`: a way that fails is set aside, as an item of a
    /// loop is, and the race goes on with the others.
    pub isolated: Option<String>,
    pub isolated_with: Lost,
    /// `try within 10m { ... }`: the steps of the `try` against a wait that
    /// ends in a failure. How long it is, as written.
    pub limit: Option<String>,
    /// A `stop` in one of its ways names a step, or a branch, inside another.
    pub deep: bool,
    pub line: usize,
    /// Which block of its workflow this is, as for an `if`.
    pub seq: usize,
    pub def: u32,
}

/// `listen timeout 7d { on order -> o { ... } }`: takes the signals that come, one
/// after the other in the order they came, and plays for each the steps
/// written for its kind, until one that `ends` it has come, a condition
/// holds, or the time is over.
#[derive(Debug, Clone)]
pub struct Hearing {
    /// The list of what its steps yielded, in that order.
    pub bind: Option<String>,
    pub ears: Vec<Ear>,
    /// `until heard.len >= 3`: asked after each has been dealt with.
    pub until: Option<(Expr, String)>,
    /// `timeout 7d`: how long in all, and as written.
    pub timeout: Option<(Lasts, String)>,
    /// `quiet 1h`: how long nothing may come.
    pub quiet: Option<(Lasts, String)>,
    /// `from now`: what came before it began is not for it.
    pub fresh: bool,
    pub line: usize,
    /// Which block of its workflow this is, as for an `if`.
    pub seq: usize,
    /// Its head alone: what is done with the next may change while it waits.
    pub def: u32,
}

/// One kind of signal a `listen` hears.
#[derive(Debug, Clone)]
pub struct Ear {
    /// The wait for it, and what is done with each.
    pub steps: Vec<Step>,
    /// `until signal closed -> c`: with this one the listening is over.
    pub ends: bool,
}

impl Ear {
    /// The wait its steps begin with.
    pub fn wait(&self) -> Option<&WaitSignal> {
        match self.steps.first() {
            Some(Step::WaitSignal(w)) => Some(w),
            _ => None,
        }
    }

    /// The word its line begins with.
    pub fn word(&self) -> &'static str {
        match self.ends {
            true => "until signal",
            false => "on",
        }
    }

    /// What is done with each: all but the wait.
    pub fn does(&self) -> &[Step] {
        self.steps.get(1..).unwrap_or(&[])
    }
}

impl Hearing {
    /// `listen for order, refund`.
    pub fn called(&self) -> String {
        let all = self.ears.iter().filter(|e| !e.ends);
        let names: Vec<String> = all.filter_map(|e| Some(e.wait()?.signals())).collect();
        format!("listen for {}", names.join(", "))
    }

    /// What ends it, as written: `until signal closed, until heard.len >= 3,
    /// timeout 7d`.
    pub fn ends_on(&self) -> String {
        let ends = self.ears.iter().filter(|e| e.ends);
        let mut all: Vec<String> = ends
            .filter_map(|e| Some(format!("until signal {}", e.wait()?.signals())))
            .collect();
        all.extend(self.until.iter().map(|(_, src)| format!("until {src}")));
        all.extend(self.timeout.iter().map(|(_, t)| format!("timeout {t}")));
        all.extend(self.quiet.iter().map(|(_, t)| format!("quiet {t}")));
        all.join(", ")
    }
}

/// When an `isolated` loop takes its failures for something every item will
/// meet (a service that is down, a key revoked) rather than one item's: it
/// stops beginning items and fails, instead of ending `done` with each item
/// set aside in turn.
///
/// A loop that says nothing trips at none, as before the breaker. Programs already rely on a failure every item meets being set
/// aside item by item: the SDR leaves a reply it could not read with the
/// owner, defers each suppression the mail service refused to a retry, and
/// leaves each close another run holds to that run. A breaker there would
/// fail the run and skip those fallbacks, so a loop asks for one by name.
#[derive(Debug, Clone)]
pub struct Trip {
    pub at: TripAt,
    /// `trip over 20% of all`: so many may fail, and one more stops it.
    pub over: bool,
    /// Written, or worked out as the loop begins.
    pub n: Width,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TripAt {
    /// `trip N`: N items that failed one after the other.
    InARow,
    /// `trip N in all`: N items that failed, whatever passed between them.
    InAll,
    /// `trip P%`: once at least `TRIP_SHARE_AFTER` items have ended, P in a
    /// hundred of them failed.
    Share,
    /// `trip P% of all`: P in a hundred of the items there are failed.
    ShareOfAll,
}

impl TripAt {
    pub fn is_share(self) -> bool {
        matches!(self, TripAt::Share | TripAt::ShareOfAll)
    }

    /// As it is written, with its number.
    pub fn said(self, n: &dyn std::fmt::Display) -> String {
        match self {
            TripAt::InARow => format!("{n}"),
            TripAt::InAll => format!("{n} in all"),
            TripAt::Share => format!("{n}%"),
            TripAt::ShareOfAll => format!("{n}% of all"),
        }
    }
}

impl Trip {
    /// As it is written, with this for its number.
    pub fn said(&self, n: &dyn std::fmt::Display) -> String {
        let over = if self.over { "over " } else { "" };
        format!("{over}{}", self.at.said(n))
    }
}

/// `trip 5 or 40%`, as the loop says it.
pub fn trip_said(all: &[Trip]) -> String {
    let each: Vec<String> = all.iter().map(|t| t.said(&t.n)).collect();
    format!("trip {}", each.join(" or "))
}

/// How many items of a loop must have ended before `trip P%` is weighed.
pub const TRIP_SHARE_AFTER: usize = 5;

/// `if condition { ... } else { ... }`. Both branches are in the plan; the
/// one not taken is recorded as such, with the condition that decided.
#[derive(Debug, Clone)]
pub struct IfStep {
    pub bind: Option<String>,
    pub cond: Expr,
    pub src: String,
    pub then: Vec<Step>,
    pub els: Vec<Step>,
    pub line: usize,
    /// Which block of its workflow this is, counted as written. A block has
    /// no address of its own: this number is its identity in the journal.
    pub seq: usize,
    /// A fingerprint of its condition.
    pub def: u32,
    /// Fingerprints of the condition with each branch.
    pub def_then: u32,
    pub def_else: u32,
    /// Where its `else` is written (0 when none is): what `leash test
    /// --coverage` points at when the branch was never taken.
    pub else_line: usize,
    /// An arm of a `match` among the steps, read as this `if`.
    pub arm: bool,
    /// For the arm before the last: the last arm, as written (`x is _`),
    /// which is its `else`.
    pub last_arm: Option<String>,
}

/// `repeat up to N until condition { ... }`: a loop with a ceiling written
/// in it; `repeat until condition { ... }` has none of its own, and the
/// policy's `limit rounds` stands over it.
#[derive(Debug, Clone)]
pub struct Repeat {
    pub bind: Option<String>,
    /// The rounds `up to` allows: 0 when the loop says none (`unbounded`).
    pub max: Width,
    pub unbounded: bool,
    pub until: Expr,
    pub src: String,
    /// `repeat until done untold { ... }`: its tasks are told nothing of the
    /// loop, neither what it goes on until nor what its rounds gave.
    pub untold: bool,
    pub steps: Vec<Step>,
    pub line: usize,
    pub seq: usize,
    pub def: u32,
}

/// `lock account(id: Text)`, `lock deploy`, `lock gpu at most 2`: what a run
/// holds alone, or a few at a time, while it plays some steps (`lock.rs`).
#[derive(Debug, Clone)]
pub struct LockDecl {
    pub name: String,
    /// What says which one is held: one lock for each account.
    pub params: Vec<(String, Type)>,
    /// `at most 2`: how many runs may hold it at once.
    pub most: Option<i64>,
    /// `guards balances`: what a step may only read or write while the run
    /// holds it (`guards.rs`).
    pub guards: Vec<String>,
    /// `public lock`: the other members of the workspace may hold it too.
    pub public: bool,
    /// Whose it is, when it is the workspace's: a `public lock` of a member,
    /// in the program of that member and in those that `use` it.
    pub of: Option<LockOf>,
    pub line: usize,
}

/// The member that declares a lock of the workspace, and its place among the
/// locks that member declares: the order every program takes them in.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct LockOf {
    pub member: String,
    pub place: usize,
}

impl LockDecl {
    /// Its name where it is held: `deploy`, and `finance::account` for one
    /// every member of a workspace may hold.
    pub fn named(&self) -> String {
        match &self.of {
            Some(of) => format!("{}::{}", of.member, self.name),
            None => self.name.clone(),
        }
    }

    /// As it is declared, after the word: `account(id: Text)`, `gpu at most 2`.
    pub fn shown(&self) -> String {
        let key: Vec<String> = self
            .params
            .iter()
            .map(|(n, t)| format!("{n}: {}", crate::expr::type_name(t)))
            .collect();
        let key = match key.is_empty() {
            true => String::new(),
            false => format!("({})", key.join(", ")),
        };
        let most = self.most.map(|n| format!(" at most {n}"));
        let guards = match self.guards.is_empty() {
            true => String::new(),
            false => format!(" guards {}", self.guards.join(", ")),
        };
        format!("{}{key}{}{guards}", self.name, most.unwrap_or_default())
    }
}

/// `hold account(from), prices shared within 10m { ... } else { ... }`: the
/// steps are played while the run holds every lock named. When it cannot have
/// them in time, the `else` is played, or the step fails.
#[derive(Debug, Clone)]
pub struct Hold {
    /// `said = hold deploy { ... yield x }`: named for what it hands out.
    pub bind: Option<String>,
    /// `together { ... }`: it holds no lock, and what its steps keep and say
    /// is kept and said as one.
    pub whole: bool,
    pub on: Vec<HoldOn>,
    /// `within 10m`: how long to wait for them (an hour, unsaid).
    pub within: Option<Within>,
    /// `hold desk(one of team) -> who { ... }`: which of them it was.
    pub who: Option<String>,
    pub steps: Vec<Step>,
    pub els: Option<Vec<Step>>,
    pub line: usize,
    /// Where its `else` is written (0 when none is).
    pub else_line: usize,
    pub num: usize,
    pub def: u32,
}

/// One lock a `hold` asks for: `shared` with whoever else only reads.
#[derive(Debug, Clone)]
pub struct HoldOn {
    pub lock: String,
    pub args: Vec<Expr>,
    /// `desk(one of team)`: which of `args` is a list, any one of which will
    /// do.
    pub one: Option<usize>,
    pub shared: bool,
}

impl Hold {
    /// How long it waits for them, as written.
    pub fn patience(&self) -> &str {
        let said = self.within.as_ref().map(|w| w.time.as_str());
        said.unwrap_or(crate::lock::PATIENCE)
    }

    /// How a message names it: `hold account`, `together`.
    pub fn called(&self) -> String {
        match self.whole {
            true => "together".into(),
            false => format!("hold {}", self.names()),
        }
    }

    /// The locks by their names, `shared` said: `account, prices shared`.
    pub fn names(&self) -> String {
        let each: Vec<String> = self
            .on
            .iter()
            .map(|o| {
                let one = if o.one.is_some() { "(one of ...)" } else { "" };
                format!("{}{one}{}", o.lock, if o.shared { " shared" } else { "" })
            })
            .collect();
        each.join(", ")
    }
}

/// The name of a variable of the machine, by its looks: `BANK_MODEL`.
pub fn is_variable(name: &str) -> bool {
    let fits = |c: char| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_';
    name.starts_with(|c: char| c.is_ascii_uppercase()) && name.chars().all(fits)
}

/// What the engine makes for a run, once: a run played again reads it back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Making {
    /// `uuid()`: a name nothing else has.
    Id,
    /// `now()`: the moment the step is reached.
    Moment,
    /// `events()`: how much the run has on its record so far.
    Length,
    /// `random(1, 6)`: a whole number drawn between two, both included; or
    /// `random(team)`: one of a list.
    Chance,
    /// `random(1, 100, seed: customer)`: the same for the same seed. The seed
    /// is the first thing it is given.
    Seeded,
    /// `in_turn(team)`: one of a list, the one this step gave longest ago,
    /// all runs together.
    Turn,
    /// `least_busy(team)`: one of a list, the one who has the least open now.
    Least,
    /// `worked(team)`: how much each of a list has open, and has done.
    Worked,
    /// `present(team)`: those of a list who are not away.
    Present,
    /// `run_id()`: the name the run goes by, as in `/runs/ID`.
    Run,
    /// `run_version()`: the plan of the program the run is of.
    Version,
    /// `this_run()`: what a run knows of itself (`crate::marks::THIS`).
    This,
    /// `env("CLAIMS_BUCKET", "claims")`: a setting of the machine it runs on.
    Setting,
    /// `seal(text, key: BOX_KEY)`: the text, for who holds the key.
    Seal,
    /// `unseal(sealed, key: BOX_KEY)`: the text again, or none.
    Unseal,
    /// `sign(text, key: BOX_KEY)`: a mark only who holds the key can make.
    Sign,
    /// `signed(text, mark, key: BOX_KEY)`: whether it is that mark.
    Signed,
    /// The key of the conversation a workflow shares (`crate::talk`): it is
    /// given the session, and what the conversation is of where that is said.
    Talk,
}

/// Those a step makes with a key (`crate::seals`).
pub const WITH_A_KEY: [Making; 4] = [Making::Seal, Making::Unseal, Making::Sign, Making::Signed];

impl Making {
    pub fn word(self) -> &'static str {
        match self {
            Making::Id => "uuid",
            Making::Moment => "now",
            Making::Length => "events",
            Making::Chance | Making::Seeded => "random",
            Making::Turn => "in_turn",
            Making::Least => "least_busy",
            Making::Worked => "worked",
            Making::Present => "present",
            Making::Run => "run_id",
            Making::Version => "run_version",
            Making::This => "this_run",
            Making::Setting => "env",
            Making::Seal => "seal",
            Making::Unseal => "unseal",
            Making::Sign => "sign",
            Making::Signed => "signed",
            Making::Talk => "conversation",
        }
    }

    pub fn event(self) -> &'static str {
        match self {
            Making::Id => "uuid.made",
            Making::Moment => "now.read",
            Making::Length => "events.counted",
            Making::Chance | Making::Seeded => "random.drawn",
            Making::Turn => "turn.given",
            Making::Least => "least.given",
            Making::Worked => "worked.counted",
            Making::Present => "present.read",
            Making::Run => "run.named",
            Making::Version => "version.read",
            Making::This => "run.described",
            Making::Setting => "env.read",
            Making::Seal => "text.sealed",
            Making::Unseal => "text.unsealed",
            Making::Sign => "text.signed",
            Making::Signed => "mark.checked",
            Making::Talk => "conversation.joined",
        }
    }

    pub fn ty(self) -> Type {
        match self {
            Making::Length | Making::Chance | Making::Seeded => Type::Int,
            Making::Unseal => Type::Optional(Box::new(Type::Text)),
            Making::Signed => Type::Bool,
            Making::Worked => {
                let one = Type::Named(crate::staff::WORKED.to_string());
                Type::List(Box::new(one))
            }
            Making::This => Type::Named(crate::marks::THIS.to_string()),
            _ => Type::Text,
        }
    }
}

/// `let id = uuid()`, `let at = now()`, `let n = random(1, 6)`.
#[derive(Debug, Clone)]
pub struct Made {
    pub name: String,
    pub what: Making,
    /// What it is given: the two ends of a `random`; the variable an `env`
    /// reads, and what stands for it where it is not set.
    pub args: Vec<Expr>,
    /// The variables whose keys it is made with: more than one while a key is
    /// being changed for another.
    pub keys: Vec<KeyVar>,
    pub line: usize,
    pub num: usize,
    pub def: u32,
}

impl Made {
    /// The list it gives some of (`present`).
    pub fn some_of(&self) -> Option<&Expr> {
        self.args.first().filter(|_| self.what == Making::Present)
    }

    /// The list it gives one of.
    pub fn of_list(&self) -> Option<&Expr> {
        match self.what {
            Making::Chance | Making::Turn | Making::Least if self.args.len() == 1 => {
                self.args.first()
            }
            Making::Seeded if self.args.len() == 2 => self.args.get(1),
            _ => None,
        }
    }

    /// `seed: customer`: what a draw is made of.
    pub fn seed(&self) -> Option<&Expr> {
        self.args.first().filter(|_| self.what == Making::Seeded)
    }

    /// The type of what is made; None: that of its list, or of the items of it.
    pub fn ty(&self) -> Option<Type> {
        match self.what {
            _ if self.of_list().is_some() || self.some_of().is_some() => None,
            what => Some(what.ty()),
        }
    }
}

#[derive(Debug, Clone)]
// A step is made once, when the program is read, and walked many times: boxing
// the large variants would cost a pointer chase on every walk for no saving.
#[allow(clippy::large_enum_variant)]
pub enum Step {
    Task(Task),
    Workflow(Workflow),
    Run(Run),
    Ask(AskStep),
    For(For),
    If(IfStep),
    Repeat(Repeat),
    /// `parallel { ... }`: different steps side by side. None reads what
    /// another produces; all of it is there once the block ends.
    Parallel(Vec<Step>, usize),
    /// `parallel news { ... } and report after news if long { ... }`: the
    /// same, where a branch waits for others, is played only if something
    /// holds, or leaves the workflow with a `return`.
    Branches(Branches),
    /// `race { ... } or { ... }`.
    Race(Race),
    /// `stop news, size`.
    Stop(StopStep),
    /// The check, its line, its number among the blocks of its workflow, and
    /// its fingerprint.
    Ensure(Ensure, usize, usize, u32),
    Return(Expr, usize),
    Yield(Expr, usize),
    /// `break`: the loop around (the innermost `for` or `repeat`) ends here.
    /// What it yielded so far is its result; no later item or round begins.
    Break(usize),
    /// `continue`: the item or round under way ends here, its yields so far
    /// kept, and the loop goes on with the next.
    Continue(usize),
    /// `call tool(name: value) -> out: Type`: the engine calls a tool itself.
    Call(CallStep),
    /// `let name = value`: a name for a value, worked out without an agent.
    /// `let name: Kind = value` holds the value to a type when the run gets
    /// there: the way a text becomes one of a few.
    Let(String, Expr, usize, Option<Type>),
    /// `say "..."`: a line for whoever follows the run.
    Say(Say),
    /// `wait 30s`: nothing happens for that long.
    Wait(Wait),
    /// `fail "..."`: the workflow stops here, failed, for this reason.
    Fail(Fail),
    /// `emit signal(value)`: tells whoever listens that something happened.
    Emit(Emit),
    /// `wait for signal name where ... timeout 3d -> reply`
    WaitSignal(WaitSignal),
    WaitHeld(Box<WaitHeld>),
    /// `listen timeout 7d { on order -> o { ... } until signal closed }`
    Listen(Box<Hearing>),
    /// `stages at most 12 { draft { ... go to review(text: text) } ... }`
    Stages(Box<Stages>),
    /// `go to review(text: text)`: the stage around ends here, and the run
    /// goes on at another.
    Go(Go),
    /// `follow tool(...) -> now: T every 30m for 2d until ... { ... }`
    Follow(Follow),
    /// What a top-level `watch` plays, on its schedule.
    Watch(Watch),
    /// `post metric = value`: moves one of the team's figures.
    Post(Post),
    /// A note written, an item carried, deferred, closed or taken.
    Keep(Keep),
    /// `hold account(id) { ... }`: steps played while no other run holds the
    /// same locks.
    Hold(Hold),
    /// `undo { ... }`
    Undo(Undo),
    /// `let id = uuid()`, `let at = now()`: made once by the engine.
    Made(Made),
    /// `with metadata { desk: "refunds" } wait 2d`: what the step after it
    /// says of itself, where that step does not carry it.
    Noted(Box<crate::noted::Noted>),
    /// Steps in order, in the scope around them: what runs between a `start`
    /// and its `await`, as one branch of a `Parallel`.
    Seq(Vec<Step>),
}

/// `essay = stages at most 12 { draft(notes: Text = "") { ... go to
/// review(text: text) }  review(text: Text) { ... } }`: steps under names, of
/// which one is played at a time. Each says where the run goes on (`go to`),
/// forwards or back, and with what; one that comes to its end is the last.
#[derive(Debug, Clone)]
pub struct Stages {
    /// What the last one yielded.
    pub bind: Option<String>,
    pub list: Vec<Stage>,
    /// Where it begins, and what that one is given: `stages from review(text:
    /// given)`. The first written, where nothing is said.
    pub from: Option<String>,
    pub args: Vec<(String, Expr)>,
    /// `at most 12`: how many stages are played in all.
    pub most: Option<(Expr, String)>,
    pub line: usize,
    /// Which block of its workflow this is, as for an `if`.
    pub seq: usize,
    /// Its head alone: a stage may change while another is played.
    pub def: u32,
}

/// `review(text: Text) { ... }`
#[derive(Debug, Clone)]
pub struct Stage {
    pub name: String,
    pub params: Vec<Param>,
    pub steps: Vec<Step>,
    pub line: usize,
}

/// `go to review(text: text)`: this stage is over, and that one begins.
#[derive(Debug, Clone)]
pub struct Go {
    pub to: String,
    pub args: Vec<(String, Expr)>,
    pub line: usize,
}

impl Stages {
    /// The place of a stage among the others.
    pub fn at(&self, name: &str) -> Option<usize> {
        self.list.iter().position(|s| s.name == name)
    }

    /// Whether a run may come back to a stage it was in.
    pub fn circles(&self) -> bool {
        (0..self.list.len()).any(|k| {
            let (mut seen, mut next) = (vec![], vec![k]);
            while let Some(i) = next.pop() {
                let to = goes(&self.list[i].steps);
                for j in to.iter().filter_map(|go| self.at(&go.to)) {
                    if j == k {
                        return true;
                    }
                    if !seen.contains(&j) {
                        seen.push(j);
                        next.push(j);
                    }
                }
            }
            false
        })
    }

    /// Where it begins.
    pub fn first(&self) -> usize {
        let from = self.from.as_deref().and_then(|n| self.at(n));
        from.unwrap_or(0)
    }

    /// `stages draft, review, ship`.
    pub fn called(&self) -> String {
        let names: Vec<&str> = self.list.iter().map(|s| s.name.as_str()).collect();
        format!("stages {}", names.join(", "))
    }
}

/// Every `go to` among these steps that is one of the stages they stand in,
/// not of others written inside.
pub fn goes(steps: &[Step]) -> Vec<&Go> {
    let mut out = vec![];
    for s in steps {
        match s {
            Step::Go(g) => out.push(g),
            Step::Stages(_) => {}
            _ => out.extend(s.blocks().into_iter().flat_map(goes)),
        }
    }
    out
}

impl Step {
    /// The lists of steps this step holds in its own workflow (a nested
    /// workflow is a world of its own and is not one of them).
    pub fn blocks(&self) -> Vec<&[Step]> {
        match self {
            Step::For(f) => vec![&f.steps],
            Step::If(i) => vec![&i.then, &i.els],
            Step::Repeat(r) => vec![&r.steps],
            Step::Follow(f) => vec![&f.look, &f.steps],
            Step::Watch(w) => vec![&w.look],
            Step::Parallel(steps, _) | Step::Seq(steps) => vec![steps],
            Step::Branches(b) => b.list.iter().map(|b| b.steps.as_slice()).collect(),
            Step::Race(r) => r.ways.iter().map(Vec::as_slice).collect(),
            Step::Listen(l) => l.ears.iter().map(|e| e.steps.as_slice()).collect(),
            Step::Stages(g) => g.list.iter().map(|s| s.steps.as_slice()).collect(),
            Step::Undo(u) => vec![&u.steps],
            Step::Task(t) if !t.needs.is_empty() => vec![&t.needs],
            Step::Hold(h) => std::iter::once(&h.steps)
                .chain(&h.els)
                .map(Vec::as_slice)
                .collect(),
            _ => vec![],
        }
    }

    /// The first wait among its steps that ends only when what it waits for
    /// comes: its line, and how it is written with an end. A `race` has
    /// another way that ends it, and a branch perhaps another that stops it.
    pub fn waits_open(&self) -> Option<(usize, String)> {
        self.waits_open_but(&[])
    }

    /// The same, but for the branches told apart by their block and their
    /// place in it: somebody ends those.
    pub fn waits_open_but(&self, ended: &[(usize, usize)]) -> Option<(usize, String)> {
        let open = |s: &Step| s.waits_open_but(ended);
        match self {
            Step::WaitSignal(w) if w.open => Some((
                w.line,
                format!(
                    "wait for signal {} timeout 3d -> {}",
                    w.signals(),
                    w.names()
                ),
            )),
            Step::WaitHeld(w) if w.open => Some((w.line, format!("{} timeout 3d", w.shown()))),
            Step::Race(_) => None,
            Step::Listen(l) if l.timeout.is_none() && l.quiet.is_none() => {
                Some((l.line, "listen timeout 3d { ... }".to_string()))
            }
            Step::Listen(l) => {
                let does = l.ears.iter().flat_map(Ear::does);
                does.into_iter().find_map(open)
            }
            // Nor does a branch wait for ever that another may stop.
            Step::Branches(b) => {
                let mut ended = ended.to_vec();
                for one in b.list.iter().filter(|_| b.deep) {
                    ended.extend(stops_deep(&one.steps));
                }
                let goes_on = |(i, one): &(usize, &Branch)| match one.afar {
                    true => !ended.contains(&(b.seq, *i)),
                    false => !one.stopped,
                };
                let all = b.list.iter().enumerate().filter(goes_on);
                all.flat_map(|(_, b)| &b.steps)
                    .find_map(|s| s.waits_open_but(&ended))
            }
            Step::Workflow(w) => w.body.steps.iter().find_map(Step::waits_open),
            s => s.blocks().into_iter().flatten().find_map(open),
        }
    }

    /// The name a `stop` in another branch reaches it by: a task has its own,
    /// another step that of what it gives. None: it takes no time, or goes on
    /// by itself (`spawn`, `start`).
    pub fn stops_as(&self) -> Option<&str> {
        let name = match self {
            Step::Task(t) => Some(&t.name),
            Step::Run(r) if !r.background && !r.again => Some(&r.out_name),
            Step::Ask(a) => Some(&a.out_name),
            Step::Call(c) if !c.unread() => Some(&c.out_name),
            Step::WaitSignal(w) => Some(&w.out_name),
            Step::WaitHeld(w) => w.out_name.as_ref(),
            Step::For(f) => f.bind.as_ref(),
            Step::Repeat(r) => r.bind.as_ref(),
            Step::If(i) => i.bind.as_ref(),
            Step::Race(r) => r.bind.as_ref(),
            Step::Hold(h) if !h.whole => h.bind.as_ref(),
            Step::Listen(l) => l.bind.as_ref(),
            Step::Stages(g) => g.bind.as_ref(),
            // A loop, and what its `once` begins, are one statement.
            Step::Branches(b) => match b.list.as_slice() {
                [first, Branch {
                    after: After::Items { .. },
                    ..
                }] => counted_loop(&first.steps).and_then(|(f, _)| f.bind.as_ref()),
                _ => None,
            },
            _ => None,
        };
        name.map(String::as_str)
            .filter(|n| !n.is_empty() && !n.contains(['(', '\u{b7}']))
    }

    /// Whether its steps are played in branches, side by side.
    pub fn parts(&self) -> bool {
        match self {
            Step::Parallel(..) | Step::Branches(_) | Step::Race(_) => true,
            Step::For(f) => f.parallel.is_some(),
            _ => false,
        }
    }

    /// The number of the step in its workflow: what its address ends on.
    /// Blocks and values have none.
    pub fn num(&self) -> Option<usize> {
        match self {
            Step::Task(t) => Some(t.num),
            Step::Workflow(w) => Some(w.num),
            Step::Run(r) => Some(r.num),
            Step::Ask(a) => Some(a.num),
            Step::Call(c) => Some(c.num),
            Step::Say(s) => Some(s.num),
            Step::Wait(w) => Some(w.num),
            Step::Emit(e) => Some(e.num),
            Step::WaitSignal(w) => Some(w.num),
            Step::WaitHeld(w) => Some(w.num),
            Step::Follow(f) => Some(f.num),
            Step::Watch(w) => Some(w.num),
            Step::Post(p) => Some(p.num),
            Step::Stop(s) => Some(s.num),
            Step::Keep(k) => Some(k.num),
            Step::Hold(h) => Some(h.num),
            Step::Undo(u) => Some(u.num),
            Step::Made(u) => Some(u.num),
            Step::For(_)
            | Step::If(_)
            | Step::Repeat(_)
            | Step::Parallel(..)
            | Step::Branches(_)
            | Step::Race(_)
            | Step::Listen(_)
            | Step::Stages(_)
            | Step::Go(_)
            | Step::Ensure(..)
            | Step::Return(..)
            | Step::Yield(..)
            | Step::Break(_)
            | Step::Continue(_)
            | Step::Let(..)
            | Step::Fail(..)
            | Step::Noted(_)
            | Step::Seq(_) => None,
        }
    }

    /// The line the step is written at (its file times `FILE_SPAN`); for
    /// steps in order with no line of their own, the first one's.
    pub fn line(&self) -> usize {
        match self {
            Step::Task(t) => t.line,
            Step::Workflow(w) => w.line,
            Step::Run(r) => r.line,
            Step::Ask(a) => a.line,
            Step::For(f) => f.line,
            Step::If(i) => i.line,
            Step::Repeat(r) => r.line,
            Step::Race(r) => r.line,
            Step::Listen(l) => l.line,
            Step::Stages(g) => g.line,
            Step::Go(g) => g.line,
            Step::Branches(b) => b.line,
            Step::Parallel(_, l)
            | Step::Ensure(_, l, _, _)
            | Step::Return(_, l)
            | Step::Yield(_, l)
            | Step::Break(l)
            | Step::Continue(l)
            | Step::Let(_, _, l, _) => *l,
            Step::Fail(f) => f.line,
            Step::Call(c) => c.line,
            Step::Say(s) => s.line,
            Step::Wait(w) => w.line,
            Step::Emit(e) => e.line,
            Step::WaitSignal(w) => w.line,
            Step::WaitHeld(w) => w.line,
            Step::Follow(f) => f.line,
            Step::Watch(w) => w.line,
            Step::Post(p) => p.line,
            Step::Stop(s) => s.line,
            Step::Keep(k) => k.line,
            Step::Hold(h) => h.line,
            Step::Undo(u) => u.line,
            Step::Made(u) => u.line,
            Step::Noted(x) => x.line,
            Step::Seq(steps) => steps.first().map(Step::line).unwrap_or(0),
        }
    }

    /// The step in a few words, as a debugger names it: `task draft`,
    /// `ask owner -> ok`, `for lead`.
    pub fn label(&self) -> String {
        match self {
            Step::Task(t) => format!("task {}", t.name),
            Step::Workflow(w) => format!("workflow {}", w.name),
            Step::Run(r) if r.again => "begin again".into(),
            Step::Run(r) if r.background => format!("spawn {}", r.target),
            Step::Run(r) => format!("run {}", r.target),
            Step::Ask(a) => format!("ask {} -> {}", a.roles(), a.out_name),
            Step::For(f) => f.called(),
            Step::If(i) if i.arm => format!("match arm {}", i.src),
            Step::If(i) => format!("if {}", i.src),
            Step::Repeat(r) => format!("repeat until {}", r.src),
            Step::Branches(b) if b.lone => b.list[0].steps[0].label(),
            Step::Parallel(..) | Step::Branches(_) => "parallel".into(),
            Step::Race(_) => "race".into(),
            Step::Listen(l) => l.called(),
            Step::Stages(g) => g.called(),
            Step::Go(g) => format!("go to {}", g.to),
            Step::Ensure(e, ..) => format!("ensure {}", e.src()),
            Step::Return(..) => "return".into(),
            Step::Yield(..) => "yield".into(),
            Step::Break(_) => "break".into(),
            Step::Continue(_) => "continue".into(),
            Step::Let(name, ..) => format!("let {name}"),
            Step::Fail(..) => "fail".into(),
            Step::Call(c) if c.unread() => format!("call {}", c.tool),
            Step::Call(c) => format!("call {} -> {}", c.tool, c.out_name),
            Step::Say(s) => s.word().into(),
            Step::Wait(w) => format!("wait {}", w.time),
            Step::Emit(e) => format!("emit {}", e.signal),
            Step::WaitSignal(w) => format!("wait for signal {}", w.signals()),
            Step::WaitHeld(w) => w.shown(),
            Step::Follow(_) => "follow".into(),
            Step::Watch(w) => format!("watch {}", w.signal),
            Step::Post(p) => format!("post {}", p.metric),
            Step::Stop(s) => s.said(),
            Step::Keep(k) => k.label(),
            Step::Hold(h) => h.called(),
            Step::Undo(_) => "undo".into(),
            Step::Made(u) => format!("let {}", u.name),
            Step::Noted(_) => "with metadata".into(),
            Step::Seq(_) => "steps".into(),
        }
    }
}

/// The loop whose items a `once` after these steps counts, and how many blocks
/// of one step (`Branches::lone`) it stands in: a `stop` elsewhere may name it.
pub fn counted_loop(steps: &[Step]) -> Option<(&For, usize)> {
    steps.iter().find_map(|s| match s {
        Step::For(f) => Some((f, 0)),
        Step::Branches(b) if b.lone => {
            counted_loop(&b.list.first()?.steps).map(|(f, deep)| (f, deep + 1))
        }
        _ => None,
    })
}

/// The workflows that these steps may end with, by their numbers: the last
/// step, where it is one, or that of the way an `if` takes.
pub fn ends_with(steps: &[Step]) -> Vec<usize> {
    let mut steps = steps.iter().rev();
    match steps.find(|s| !matches!(s, Step::Undo(_))) {
        Some(Step::Run(r)) if !r.background => vec![r.num],
        Some(Step::Workflow(w)) => vec![w.num],
        Some(Step::If(i)) => [ends_with(&i.then), ends_with(&i.els)].concat(),
        _ => vec![],
    }
}

impl Step {
    /// An `if`, a `race` or a `hold` with no name of its own: what its steps
    /// yield is handed on to the block around it.
    pub fn hands_on(&self) -> bool {
        match self {
            Step::If(i) => i.bind.is_none(),
            Step::Race(r) => r.bind.is_none(),
            Step::Hold(h) => h.bind.is_none(),
            Step::For(f) => f.again.is_some() && f.bind.is_none(),
            _ => false,
        }
    }
}

/// `fail ...`: why the workflow stops where it stands.
#[derive(Debug, Clone)]
pub struct Fail {
    pub why: Why,
    pub line: usize,
}

/// How the failure of a time limit begins, as the parser writes it.
pub const NOT_WITHIN: &str = "it was not done within ";

impl Fail {
    /// The end of a `within` that ran out: the program wrote no `fail`.
    pub fn of_a_limit(&self) -> bool {
        matches!(&self.why, Why::Words(w, _, named)
            if named.code.is_some()
                && matches!(w.first(), Some(Part::Lit(l)) if l == NOT_WITHIN))
    }
}

/// What a program calls a failure of its own: `code "out-of-stock"`, for who
/// deals with it; `title "Out of stock"`, for who is shown it.
#[derive(Debug, Clone, Default)]
pub struct Named {
    pub code: Option<Vec<Part>>,
    pub title: Option<Vec<Part>>,
}

impl Named {
    pub fn all(&self) -> impl Iterator<Item = &Vec<Part>> {
        self.code.iter().chain(&self.title)
    }
}

#[derive(Debug, Clone)]
pub enum Why {
    /// `fail "no stock of {sku}" as validation code "out-of-stock"`: the
    /// words, the kind of failure it is, and the program's own name for it.
    Words(Vec<Part>, Option<crate::failure::FailKind>, Named),
    /// `fail work(paid).failure`, `fail out_of_stock(sku)`: a `Failure`, as
    /// it was caught or made.
    Failure(Expr),
}

/// Whether steps hand a value out of the block they stand in: a `yield` of
/// their own, or of an `if`, a `race` or a `hold` among them with no name,
/// which hands on what its steps do.
/// `always`: whichever way the `if` or the `hold` goes, whoever wins the race.
/// A side that goes no further (`else { fail "..." }`) owes no value.
pub fn yields(steps: &[Step], always: bool) -> bool {
    steps.iter().any(|s| match s {
        Step::Yield(..) => true,
        Step::Return(..) | Step::Fail(..) | Step::Break(_) | Step::Continue(_) => always,
        Step::Go(_) => always,
        Step::Run(r) if r.again => always,
        // A `match`: what it looks at, and the `if`s it stands for.
        Step::Seq(list) => yields(list, always),
        s if !s.hands_on() => false,
        // One that is gone on without gave nothing.
        Step::For(f) if always && f.again.as_ref().is_some_and(Again::skips) => false,
        s if always => s.blocks().into_iter().all(|b| yields(b, true)),
        s => s.blocks().into_iter().any(|b| yields(b, false)),
    })
}

/// Whether these steps never come to their end: whatever is true, they
/// return, or fail, or go on at another stage.
pub fn ends(steps: &[Step]) -> bool {
    match steps.last() {
        Some(Step::Return(..) | Step::Fail(..) | Step::Go(_)) => true,
        // A stage that comes to its end is the last.
        Some(Step::Stages(g)) => g.list.iter().all(|s| ends(&s.steps)),
        Some(Step::Run(r)) => r.again,
        Some(Step::If(i)) => ends(&i.then) && ends(&i.els),
        Some(Step::Hold(h)) => ends(&h.steps) && h.els.as_ref().is_none_or(|e| ends(e)),
        // A `match`: what it looks at, and the `if`s it stands for.
        Some(Step::Seq(list)) => ends(list),
        // Whoever wins a race leaves; of branches, one that is always played.
        Some(Step::Race(r)) => r.ways.iter().all(|w| ends(w)),
        Some(Step::Branches(b)) => b.list.iter().any(|b| !b.maybe && ends(&b.steps)),
        Some(Step::For(f)) => f.again.as_ref().is_some_and(|a| !a.skips()) && ends(&f.steps),
        _ => false,
    }
}

/// What the `stop`s among these steps reach in other branches: the block of
/// each, and which branch of it.
pub fn stops_deep(steps: &[Step]) -> Vec<(usize, usize)> {
    let mut out = vec![];
    for s in steps {
        match s {
            Step::Stop(x) => out.extend(x.deep().map(|d| (d.seq, d.lane))),
            _ => out.extend(s.blocks().into_iter().flat_map(stops_deep)),
        }
    }
    out
}

/// The first `begin again` among these steps, in whatever block it stands
/// (not in a workflow written inside): its line.
pub fn begins_again(steps: &[Step]) -> Option<usize> {
    steps.iter().find_map(|s| match s {
        Step::Run(r) if r.again => Some(r.line),
        _ => s.blocks().into_iter().find_map(begins_again),
    })
}

/// Whether a workflow of these steps returns somewhere: at its end, or in a
/// block it leaves early (an `undo` is no way out).
pub fn returns(steps: &[Step]) -> bool {
    steps.iter().any(|s| match s {
        Step::Return(..) => true,
        Step::Run(r) => r.again,
        Step::Undo(_) => false,
        _ => s.blocks().into_iter().any(returns),
    })
}

/// The same of a `return` alone.
pub fn leaves(steps: &[Step]) -> bool {
    steps.iter().any(|s| match s {
        Step::Return(..) => true,
        Step::Undo(_) => false,
        _ => s.blocks().into_iter().any(leaves),
    })
}

/// The same, where an `if` that yields on one side only is not enough and a
/// `hold` that does is.
pub fn yields_each_round(steps: &[Step]) -> bool {
    steps.iter().any(|s| match s {
        Step::Yield(..) => true,
        Step::Seq(list) => yields_each_round(list),
        s if !s.hands_on() => false,
        Step::Hold(_) => s.blocks().into_iter().any(yields_each_round),
        s => s.blocks().into_iter().all(yields_each_round),
    })
}

/// What a type is held to beside its fields.
#[derive(Debug, Clone, Default)]
pub struct Held {
    /// `type Percent = Int { require it >= 0 && it <= 100 else "..." }`: the
    /// type every value of it is of.
    pub is: Option<Type>,
    /// The schema it is read from, where that is one of JSON Schema.
    pub whole: Option<std::sync::Arc<crate::schema::Schema>>,
    /// Its fields that may be none and must be there all the same, as `null`.
    pub must: Vec<String>,
    /// `gift: Bool = false`: what a field is where nothing says it, as it is
    /// written.
    pub defaults: Vec<(String, Expr)>,
    /// The same, worked out (`crate::usual`).
    pub usual: Vec<(String, serde_json::Value)>,
    /// `type Status = "open" | "closed" | Text`: the words that a text of it is
    /// expected to be, where any other may come. (It `is` a `Text`.)
    pub known: Vec<String>,
}

impl Held {
    /// What the conditions of such a type call the value.
    pub const IT: &'static str = "it";

    /// What this field is where nothing says it.
    pub fn usually(&self, field: &str) -> Option<&serde_json::Value> {
        let its = self.usual.iter().find(|(f, _)| f == field);
        its.map(|(_, v)| v)
    }
}

impl TypeDecl {
    /// Whether a value of its form may still be refused.
    pub fn asks(&self) -> bool {
        !self.guards.is_empty() || self.held.whole.is_some()
    }

    /// Whether a value of it says this field, of this type, or is none: it
    /// may be none, or has a default.
    pub fn may_leave(&self, field: &str, ty: &Type) -> bool {
        matches!(ty, Type::Optional(_)) || self.held.defaults.iter().any(|(f, _)| f == field)
    }
}

#[derive(Debug, Clone)]
pub struct TypeDecl {
    pub name: String,
    /// `type Page<T> { ... }`: the types it takes, by the name each has
    /// inside it. Such a declaration is no type yet: `Page<Lead>` is.
    pub params: Vec<String>,
    /// For a type made from one that takes types: which, given what.
    pub origin: Option<(String, Vec<Type>)>,
    pub fields: Vec<(String, Type)>,
    /// What `///` comments say of fields, as Rust writes them: before a
    /// field, or after it on its line. Sent with the shape a model fills in.
    pub docs: Vec<(String, String)>,
    /// `type Kind = "bug" | "question"`: the type is one of these texts and
    /// has no fields. Empty for a record.
    pub choices: Vec<String>,
    /// The fields marked `untrusted` (`body: Text untrusted`): text that
    /// someone outside the program wrote, whatever put it in a value.
    pub untrusted: Vec<String>,
    /// What else the program says of fields (`email: Text pii(email)`,
    /// `note: Text untrusted spotlight delimit`), by field.
    pub labels: Vec<(String, Labels)>,
    /// `enum Outcome { Sent(to: Text)  Skipped }`: the type is one of these
    /// shapes, each with what it carries. Empty for anything else.
    pub variants: Vec<Variant>,
    /// `require age >= 0 else "an age is no less than zero"`: what the fields
    /// of a value must hold to, beside being of their types. Each is a `rule`
    /// that takes the fields.
    pub guards: Vec<Guard>,
    /// What it is besides: another type, or one that a schema holds.
    pub held: Held,
    /// `type Pet from "schemas/pet.json"`: the file it is read from. A program
    /// read from its folder has the type written out here instead.
    pub from: Option<String>,
    pub line: usize,
}

/// One shape of an `enum`, and what a value of that shape carries.
#[derive(Debug, Clone)]
pub struct Variant {
    pub name: String,
    pub fields: Vec<(String, Type)>,
    pub line: usize,
}

impl Variant {
    /// What a value says it is, in `"is"`: the name as written, without
    /// the path of the module that declares it.
    pub fn tag(&self) -> &str {
        self.name.rsplit("::").next().unwrap_or(&self.name)
    }
}

/// `fn total(count: Int, price: Int = 7) -> Int { count * price }`: a
/// value worked out from what it is given and nothing else.
#[derive(Debug, Clone)]
pub struct FnDecl {
    pub name: String,
    /// `fn first<T>(...)`, `fn show<T: Describe>(...)`: the types it takes,
    /// and what each must be able to do.
    pub generics: Vec<TypeParam>,
    /// For a method (`impl Lead { fn label(self) ... }`): the type it is
    /// of, the name it is called by, and the trait it answers to if any.
    pub method: Option<Method>,
    pub params: Vec<Param>,
    pub out: Type,
    pub body: Block,
    pub line: usize,
}

/// `T`, or `T: Describe + Ranked`: a type a declaration takes.
#[derive(Debug, Clone, PartialEq)]
pub struct TypeParam {
    pub name: String,
    pub bounds: Vec<String>,
}

/// What makes an `fn` a method: `lead.label()` calls the `label` of `Lead`.
#[derive(Debug, Clone, PartialEq)]
pub struct Method {
    /// The type it is declared for, without what that type is given.
    pub of: String,
    pub name: String,
    pub by_trait: Option<String>,
}

/// `trait Describe { fn describe(self) -> Text }`: what a type must be
/// able to do to be called one. A method written out in full is the one a
/// type that says nothing of it gets.
#[derive(Debug, Clone)]
pub struct TraitDecl {
    pub name: String,
    pub methods: Vec<FnDecl>,
    /// Which of them are only said, not written out.
    pub required: Vec<String>,
    pub line: usize,
}

/// `impl Describe for Lead { ... }`, `impl Lead { ... }`.
#[derive(Debug, Clone)]
pub struct ImplDecl {
    /// The declared type the methods are looked up under.
    pub of: String,
    /// The type as the `impl` writes it: what `self` is.
    pub target: Type,
    pub generics: Vec<TypeParam>,
    pub by_trait: Option<String>,
    /// The methods it writes, by the name each is called by.
    pub methods: Vec<String>,
    pub line: usize,
    /// Another member's `impl`, taken: the member that writes it. Its
    /// methods go by names of their own (`scoped_name`), so that they never
    /// stand in for a method of the same name the program has from
    /// elsewhere: a call reaches one only through `File::scoping`.
    pub from: Option<String>,
}

/// The name an `fn` that is a method goes by: `Lead.label`.
pub fn method_name(of: &str, name: &str) -> String {
    format!("{of}.{name}")
}

/// The name a method of an `impl` goes by: `Lead.label` for the program's
/// own, `Lead.label@money` for one the member `money` writes.
pub fn scoped_name(of: &str, name: &str, from: Option<&str>) -> String {
    match from {
        Some(m) => format!("{of}.{name}@{m}"),
        None => method_name(of, name),
    }
}

/// Where a method called by its key (`Text.shout`) goes, for the code of
/// one member: the `fn` it is, or why the one it would be was left out.
#[derive(Debug, Clone, PartialEq)]
pub enum Reach {
    Fn(String),
    /// The member that writes it, and why it did not come.
    Left(String, String),
}

/// Which method a call reaches, by the member that wrote the code: each
/// member's code calls the methods its own program would give it, so that a
/// method another member writes, of the same type and name, never takes the
/// place of the one the code was written against. Empty for a program that
/// takes nothing from another member.
#[derive(Debug, Clone, Default)]
pub struct Scoping {
    /// The member each `fn` and rule that crossed was written by. The rest
    /// is the program's own.
    pub origin: std::collections::HashMap<String, String>,
    /// The member each trait that crossed was declared by.
    pub traits: std::collections::HashMap<String, String>,
    /// The methods any code reaches: those that come with their type or
    /// their trait, by the member that declares it.
    pub common: std::collections::HashMap<String, Reach>,
    /// The methods each member's code reaches before those: its own (`""`:
    /// the program's).
    pub own: std::collections::HashMap<String, std::collections::HashMap<String, Reach>>,
    /// A method a trait writes out, put in an `impl` that leaves it to the
    /// trait: the trait, the type, and the member whose `impl` it is.
    pub defaults: std::collections::HashMap<String, (String, String, Option<String>)>,
}

impl Scoping {
    pub fn is_empty(&self) -> bool {
        self.own.is_empty() && self.common.is_empty()
    }
}

/// `.label#7`: a method called on a value whose type says which `label`
/// it is, written this way until the types are worked out. The number
/// tells one such call from another.
pub fn site(name: &str) -> Option<(&str, usize)> {
    let (called, n) = name.rsplit_once('#')?;
    Some((called, n.parse().ok()?))
}

/// Each value a call gives, with the input it is for: in order, then by
/// name. What fits nowhere is left out: the checker says so.
pub fn paired<'a>(
    params: &'a [Param],
    args: &'a [Expr],
    names: &[Option<String>],
) -> Vec<(&'a Param, &'a Expr)> {
    args.iter()
        .enumerate()
        .filter_map(|(i, a)| {
            let p = match names.get(i).cloned().flatten() {
                Some(n) => params.iter().find(|p| p.name == n),
                None => params.get(i),
            };
            p.map(|p| (p, a))
        })
        .collect()
}

impl Variant {
    /// What it carries, as the inputs of a call.
    pub fn params(&self) -> Vec<Param> {
        self.fields
            .iter()
            .map(|(name, ty)| Param {
                name: name.clone(),
                ty: ty.clone(),
                default: None,
                untrusted: false,
                labels: Default::default(),
                doc: None,
            })
            .collect()
    }
}

/// `import "other.leash"` brings in declarations; `import "voice.md" as
/// voice` brings in the file's text under a name.
#[derive(Debug, Clone)]
pub struct Import {
    pub path: String,
    pub alias: Option<String>,
    pub ty: Option<Type>,
    pub line: usize,
}

/// `use finance { invoice_paid, Invoice }`, in a program that is a member of
/// a workspace: what it takes from another member's public interface.
#[derive(Debug, Clone)]
pub struct UseMember {
    pub member: String,
    pub names: Vec<String>,
    pub line: usize,
}

/// `package support from "https://github.com/acme/leash-support" at "v1.2.0"`,
/// or `package lib from "../shared/lib"`: another program's folder whose
/// `public` declarations this one reaches as `support::tasks::classify`.
#[derive(Debug, Clone, PartialEq)]
pub struct PackageDecl {
    pub name: String,
    /// A git address, or a folder from the folder of the file that declares it.
    pub source: String,
    /// The tag, branch or full commit of a git package.
    pub at: Option<String>,
    /// What it brings besides its code, where the program lets it.
    pub brings: Option<Brings>,
    pub line: usize,
}

/// A set of tools a package brings: its name, those of its tools that the
/// program calls otherwise, as (the package's name, the program's), and the
/// line that says so.
pub type BroughtSet = (String, Vec<(String, String)>, usize);

/// `{ tools: [store]  agents: [care]  hosts: [...]  env: [...]  programs:
/// [...]  folders: [...] }` after a package: the sets of tools and the agents of its own that
/// it brings, by their paths in the package, and all that they may reach
/// (`src/brings.rs`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Brings {
    pub tools: Vec<BroughtSet>,
    pub agents: Vec<(String, usize)>,
    pub hosts: Vec<String>,
    pub env: Vec<String>,
    /// Programs of this machine, and images of containers.
    pub programs: Vec<String>,
    /// Folders and database files of the program's own folder.
    pub folders: Vec<String>,
}

/// A package as the program was read with it: where its files were, and the
/// commit they are (none for a package read from a folder).
#[derive(Debug, Clone, Default)]
pub struct PackageUsed {
    pub name: String,
    pub source: String,
    pub at: Option<String>,
    pub commit: Option<String>,
    pub dir: std::path::PathBuf,
    pub brings: Option<Brings>,
    /// Where its own `policy` stands, which is not read with the program.
    pub policy: Option<String>,
    /// The line of the program that declares it, or 0 where another package
    /// does.
    pub line: usize,
}

/// `workspace shop { goal: "..." members: ["employees/care"] outside: [paid] }`:
/// the file at the root of an organization of programs.
#[derive(Debug, Clone, Default)]
pub struct WorkspaceDecl {
    pub name: String,
    pub goal: Option<String>,
    /// The folders of the members, relative to the workspace, as written,
    /// each with its line.
    pub members: Vec<(String, usize)>,
    /// Signals that come from outside the organization (a webhook, `leash
    /// emit`), not from one of its members.
    pub outside: Vec<(String, usize)>,
    pub line: usize,
}

/// A declaration a program holds because it `use`d it from another member:
/// the name, the member it came from, and whether it is a signal or a type.
#[derive(Debug, Clone, PartialEq)]
pub struct Borrowed {
    pub name: String,
    pub member: String,
    pub signal: bool,
}

/// An `impl` another member writes that a program does not take, and why.
#[derive(Debug, Clone)]
pub struct LeftOut {
    pub of: String,
    pub methods: Vec<String>,
    pub member: String,
    pub why: String,
}

#[derive(Debug, Clone)]
pub struct TextFile {
    pub name: String,
    pub content: String,
    /// `import "staff.json" as staff: List<Staff>`: a value of this type, and
    /// not its words.
    pub ty: Option<Type>,
    pub value: serde_json::Value,
    pub line: usize,
}

impl TextFile {
    pub fn ty(&self) -> Type {
        self.ty.clone().unwrap_or(Type::Text)
    }
}

/// `people: staff`: who the people of a program are, by name, and the roles
/// of each.
#[derive(Debug, Clone, Default)]
pub struct People {
    /// An imported list, or a function that takes nothing and gives one
    /// (`staff()`).
    pub from: String,
    pub call: bool,
    pub all: Vec<(String, Vec<String>)>,
    /// Whom each answers to, by name (their `under`), where the list says it.
    pub under: Vec<(String, Vec<String>)>,
    pub line: usize,
}

/// `skill refunds from "skills/refunds"`: a folder in the format of Agent
/// Skills (a `SKILL.md` and the files beside it), read with the program and
/// part of it. The parser fills what is written; the files are read when the
/// program's files are put together.
#[derive(Debug, Clone, Default)]
pub struct Skill {
    /// The name the program gives it (`skills: [refunds]`).
    pub name: String,
    /// The folder as written, from the folder of the file that declares it.
    pub dir: String,
    /// The folder from the program's folder, with `/`.
    pub path: String,
    /// The package it comes with, when it is a package's: its folder is
    /// then the package's.
    pub package: Option<String>,
    /// The `name` of its SKILL.md: what an agent calls it by.
    pub title: String,
    /// The `description` of its SKILL.md, on one line.
    pub description: String,
    /// The instructions: SKILL.md after its front matter.
    pub body: String,
    /// Every file of the folder, by path inside it, sorted. SKILL.md too.
    pub files: Vec<SkillFile>,
    pub line: usize,
}

/// One file of a skill's folder, as the program holds it.
#[derive(Debug, Clone, Default)]
pub struct SkillFile {
    pub path: String,
    /// SHA-256 of its bytes.
    pub sha: String,
    pub size: usize,
    /// What an agent may read: text, not over the limit. None for the rest.
    pub text: Option<String>,
}

impl Skill {
    pub fn file(&self, path: &str) -> Option<&SkillFile> {
        self.files.iter().find(|f| f.path == path)
    }
}

/// An agent, described entirely in the file: which model, how it is reached,
/// what it is told and how hard it thinks.
#[derive(Debug, Clone, Default)]
pub struct AgentDecl {
    pub name: String,
    /// `temperature: 0.2`, `top_p: 0.9`, in thousandths; `seed: 7`;
    /// `stop: ["END"]`: what is sent to a provider that takes them.
    pub temperature: Option<i64>,
    pub top_p: Option<i64>,
    pub seed: Option<i64>,
    pub stop: Vec<String>,
    /// `parameters: { frequency_penalty: 0.3 }`: what else its provider
    /// takes, sent as it is written.
    pub parameters: Vec<(String, serde_json::Value)>,
    /// `metadata: { team: "care" }`: said of the agent, and never sent.
    pub metadata: Vec<(String, serde_json::Value)>,
    /// The settings written with `+=`: beside what the agent it starts from
    /// says, and not in its place.
    pub adds: Vec<String>,
    /// The house rules its own block wrote, those of the agent it starts
    /// from first.
    pub own_house: crate::house::HouseRules,
    /// `rules: [maison, rgpd]`: the sets attached, the base's first.
    pub rule_sets: Vec<(String, usize)>,
    /// Everything that holds for its tasks: its own lines, its base's and
    /// every attached set. Settled with the program.
    pub house: crate::house::HouseRules,
    /// `agent writer(company: Text, tone: Text = "warm")`: what the agent is
    /// given by the workflow or the task that names it. Read in its `system`
    /// text, in what its `on fail` tells people, and by the settings below
    /// that are written as the name of an input.
    pub params: Vec<Param>,
    /// `system: "You write for {company}"`: the text, when values are
    /// written into it. `system` then holds it once the agent has been given
    /// its inputs.
    pub system_parts: Option<Vec<Part>>,
    /// The settings given by an input (`model: model`), as (setting, input):
    /// `model`, `url`, `thinking`, `max_tokens` or `max_turns`.
    pub given: Vec<(String, String)>,
    /// `url: MODEL_URL`: the NAME of a variable that holds the address, as
    /// for a key: what changes from one machine to the next (a laptop, a
    /// container) stays out of the file.
    pub url_var: Option<String>,
    /// `on fail { retry 2  notify owner "..."  abort }`: what happens when a
    /// task this agent performs is out of attempts, unless the task says so
    /// itself. With the line it is written on.
    pub on_fail: Option<(Vec<Action>, usize)>,
    /// `anthropic`, `openai` (any compatible endpoint), `local` (a model the
    /// engine serves), `http` (any agent behind a URL that speaks Leash's
    /// turn contract) or `remote` (a workflow another engine exposes: the
    /// whole task is handed to it).
    pub provider: String,
    pub model: String,
    pub url: Option<String>,
    /// The NAME of an environment variable on the server, never a secret.
    pub key: Option<String>,
    /// `oauth: vertex`, `aws { ... }`: signed in to, instead of a `key`. A
    /// set with the agent's name, and nothing of one but how it is entered.
    pub door: Option<Box<Endpoint>>,
    pub system: Option<String>,
    /// `system: name`, where the name is an imported text.
    pub system_ref: Option<String>,
    /// `off`, `low`, `medium`, `high`, `xhigh` or `max`.
    pub thinking: Option<String>,
    /// What its tokens cost, per million, as (input, output) in millionths
    /// of the currency, and the currency: `price { input: "4.00" … }`.
    pub price: Option<(i64, i64, String)>,
    /// What an input token the provider read back from its cache costs, per
    /// million, in the same currency: `price { … cached: "0.025" }`. Unsaid,
    /// a Claude model's own share of the input price, and the whole input
    /// price for any other model.
    pub cached_price: Option<i64>,
    /// What a thousand web searches made by the provider cost, in the same
    /// currency: `price { … searches: "10.00" }`. Unsaid, $10.
    pub search_price: Option<i64>,
    /// `choices { model: ["claude-a", "claude-b"]  thinking: [low, high] }`:
    /// what a tenant may choose for this agent in place of its own
    /// (`choice.rs`), and the line it is written on.
    pub choices: Option<(crate::choice::Offered, usize)>,
    /// How the model asks for a tool: `native` (the provider's own tool
    /// calls) or `json` (one JSON object in its answer, read by the engine),
    /// for small models and servers that have no tool calls of their own.
    pub tool_calls: Option<String>,
    /// Which of OpenAI's two interfaces the agent is asked over: `chat`
    /// (chat completions), as unsaid, or `responses` (`live/responses.rs`);
    /// or `oci`, Oracle's own (`live/oracle.rs`), of a model or of a
    /// `remote` agent that its cloud runs (`live/hosted.rs`).
    pub interface: Option<String>,
    pub max_tokens: Option<i64>,
    /// Model turns allowed for one attempt at a task.
    pub max_turns: Option<i64>,
    /// `long_messages: digest over 8000 characters`: a longer text that the
    /// task gives it, or that was said before, is summed up by that workflow
    /// before the agent reads it.
    pub long_messages: Option<crate::condense::Condense>,
    /// `long_answers: digest over 8000 characters`: so is a longer answer of a
    /// tool.
    pub long_answers: Option<crate::condense::Condense>,
    /// `long_conversation: digest over 60000 characters keep 3 turns`: so is
    /// what was said and answered before the last turns.
    pub long_conversation: Option<crate::condense::Condense>,
    /// `tries: 1`: how many times one request is sent at most while the
    /// provider is busy or briefly down.
    pub tries: Option<u64>,
    /// `can: ["French", "contracts"]`: what it is good for. Read by the
    /// program (`who.can`), and by a model that chooses among the agents.
    pub can: Vec<String>,
    /// `context: 8192`: how many tokens the model holds, what it is read and
    /// what it writes together. A local model served by the engine is
    /// started with it (`--ctx-size`); a turn that surely cannot fit is
    /// refused before any model is asked.
    pub context: Option<i64>,
    /// `tools: none`: a model that cannot call tools (its tasks may name
    /// none, and what a task needs of tools goes to an agent that can).
    pub no_tools: bool,
    /// `tools: [refund, invoices]`: what it is offered in every task it does,
    /// beside the task's own.
    pub tools: Vec<String>,
    /// `knows: [tariffs top 3]`: the same of what it looks things up in.
    pub knows: Vec<Knows>,
    /// `model: huggingface("owner/name", "q4_k_m")`: a model fetched from
    /// the hub, for `provider: local`.
    pub source: Option<(String, String)>,
    /// `model: qwen`: a model the program names at its top
    /// (`let qwen = await huggingface::download(...)`).
    pub model_ref: Option<String>,
    /// `model: BANK_MODEL`: the variable of the machine that names it.
    pub model_var: Option<String>,
    /// How a local model is served: a command, with `{model}` and `{port}`.
    pub serve: Option<String>,
    /// `port: 8091`: the port a local model is served on, for something
    /// outside the engine that must know it ahead (a firewall, a probe).
    /// Unsaid, the engine picks a free one and, should another program take
    /// it first, another: a fixed port cannot dodge, so it is only for that.
    /// Not inherited: two agents on one port would collide.
    pub port: Option<u16>,
    /// What its model does, when that is not answering in words: hearing,
    /// speaking, drawing (`does: text_to_image`, or said by the model's
    /// place in the catalogue, `hub::text_to_image::sdxs`).
    pub does: Option<crate::catalogue::Kind>,
    /// A second file the model needs beside the first, as a pattern of the
    /// same repository: `{with}` in `serve`.
    pub with: Option<String>,
    /// How the catalogue says this model is served, when the agent does not.
    pub served: Option<String>,
    /// `voice: "alloy"`: whose voice reads, for a model that speaks.
    pub voice: Option<String>,
    /// `size: "512x512"`: how large a picture is, for a model that draws.
    pub size: Option<String>,
    /// `language: "fr"`: what is spoken, for a model that hears.
    pub language: Option<String>,
    /// `takes: [image, pdf]`: what the model behind the agent is sent as
    /// the file itself (`image`, `pdf`, `audio`, `video`). Unsaid, what its
    /// provider is known to take (`seen::takes`).
    pub takes: Option<Vec<String>>,
    /// `hears: ear`: the agent (a model that hears) that writes down a
    /// recording this one is given and cannot be sent itself.
    pub hears: Option<String>,
    /// `max_file: "20 MB"`: the most one file shown to the model may weigh,
    /// in bytes.
    pub max_file: Option<u64>,
    /// `headers { "X-Team": "growth" }`: what every request to its model, or
    /// to a remote agent, says beside.
    pub headers: Vec<Header>,
    /// `max_turn_files: "32 MB"`: the most the files shown in one turn may
    /// weigh together, in bytes.
    pub max_turn_files: Option<u64>,
    /// The most one whole answer of its model may take, as written (`3m`).
    /// For a `remote` agent: how long a task waits for the run it began on
    /// the other side, ten minutes if unset.
    pub timeout: Option<String>,
    /// `quiet: 30s`: a turn of its model from which nothing comes for that
    /// long is given up.
    pub quiet: Option<String>,
    /// `poll: 10s`: how long a `remote` agent is left alone between two looks
    /// at the task it was given.
    pub poll: Option<String>,
    /// `concurrent: 4`: the requests to its model under way at once, over
    /// every run of this process. One more waits its turn.
    pub concurrent: Option<u64>,
    /// `rest: 10m after 5 failures`: left alone for a while when its service
    /// does not work, whichever run finds out.
    pub rest: Option<crate::rest::Rest>,
    /// `agent qwen35 from small { ... }`: the agent whose settings this one
    /// starts from, and the line it is named on. Settled when the files of
    /// a program are put together: afterwards every setting is the agent's own.
    pub base: Option<(String, usize)>,
    /// The settings this agent wrote itself, by key (`model`, `price`,
    /// `on`...): those it does not write are its base's.
    pub set: Vec<String>,
    /// How many of its inputs (the first ones) are its base's.
    pub inherited: usize,
    /// `skills: [refunds, shipping]`: the skills it is given, by the names the
    /// program declares them under. An agent that starts from another has its
    /// base's first, then its own.
    pub skills: Vec<String>,
    /// How many of them (the first ones) are its base's.
    pub skills_inherited: usize,
    /// `skills: none`: the skills of its base are not its own.
    pub skills_none: bool,
    /// `quarantined`: the agent reads untrusted text and can do nothing with
    /// it but answer in the program's own words (SPEC §3, *A quarantined
    /// agent*). The compiler holds it to that.
    pub quarantined: bool,
    /// `record: result`: of its work, what it was asked, what it said and
    /// what its tools answered are not written in the journal; what it hands
    /// in is.
    pub unrecorded: bool,
    /// `spotlight: datamark`: how untrusted text is marked in what this
    /// agent reads, where the text itself says nothing.
    pub spotlight: Option<Spot>,
    pub line: usize,
}

/// What stands for the name of a variable where the key comes with the run
/// (`key: per run`): no variable has a blank in its name.
pub const PER_RUN: &str = "per run";

/// The NAME of a variable that holds a key, each tenant's own when
/// `per tenant`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct KeyVar {
    pub var: String,
    pub per_tenant: bool,
}

/// `oauth { token: "https://…/token"  client: ID  secret: SECRET }`: how the
/// engine signs in to a set's service, for a token it sends as a key
/// (`src/oauth.rs`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OAuth {
    /// The sign-in address, written out or in a variable of the machine:
    /// where the secret is sent is the program's to say, never the service's.
    /// Empty with an `issuer`.
    pub token: Told,
    /// The place where one signs in, which says itself where its sign-in
    /// address is (OpenID Connect Discovery, RFC 8414).
    pub issuer: Option<Told>,
    /// `issuer: discover`: the server of the set says itself who signs people
    /// in to it (RFC 9728). Until it has, there is no `issuer`.
    pub discovers: bool,
    pub client: KeyVar,
    /// None: a client that keeps none, given a refresh token.
    pub secret: Option<KeyVar>,
    pub secret_in: SecretIn,
    /// The private key that the client signs who it is with, in place of a
    /// secret (`private_key_jwt`), and the name it has there.
    pub signs: Option<KeyVar>,
    pub kid: Option<String>,
    /// `assertion: PARTNER_JWT`: a statement that somebody else has signed,
    /// sent as it is, in place of one that it `signs`.
    pub given: Option<KeyVar>,
    pub refresh: Option<KeyVar>,
    /// In somebody's name, with their password.
    pub user: Option<KeyVar>,
    pub password: Option<KeyVar>,
    /// A token of somebody's, exchanged for one for this service (RFC 8693),
    /// with the kind it is; and whose hands it is in.
    pub subject: Option<(KeyVar, String)>,
    pub actor: Option<(KeyVar, String)>,
    /// `grant: assertion`: the signed statement is what is asked with
    /// (RFC 7523, as the accounts of a service do).
    pub assertion: bool,
    pub scopes: Vec<String>,
    pub audience: Vec<String>,
    pub resource: Option<String>,
    /// `body: json`: what is asked goes as JSON, not as a form.
    pub json: bool,
    /// `issued_by: ["https://..."]`: whose tokens are taken (`iss`).
    pub issued_by: Vec<String>,
    /// `account: per person`: each call acts on the account of the person it
    /// is made for, who signs in once (`accounts.rs`).
    pub each: bool,
    /// Where people sign in, where no `issuer` says it; and where a token is
    /// taken back once somebody leaves (RFC 7009).
    pub authorize: Option<Told>,
    /// `pkce: required`: only where the `issuer` says that it checks the
    /// proof which goes with a person's sign-in.
    pub pkce: bool,
    pub revoke: Option<Told>,
    /// `client: register`: the program asks the sign-in for a name (RFC 7591),
    /// at the `register` address where no `issuer` says it.
    pub registers: bool,
    pub register: Option<Told>,
    /// `renew: "https://..."`: where a refresh token is given for another
    /// token, where that is not where the first one was asked for.
    pub renew: Option<Told>,
    /// `redirect: "/oauth/callback"`: where at the server a person comes back
    /// to, for a service that was told of another place than `/connected`.
    pub redirect: Option<String>,
    /// `credentials: GOOGLE_CREDENTIALS`: the file that Google gives with an
    /// account says who asks and where, or the path of it.
    pub file: Option<KeyVar>,
    /// `identity: google`, `identity: azure`: the one that the cloud gives
    /// the machine this runs on (`src/identity.rs`).
    pub identity: Option<&'static str>,
    pub line: usize,
}

/// How a client's secret goes to the sign-in address.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum SecretIn {
    /// In a header, and in the form where that is refused.
    #[default]
    Any,
    Header,
    Form,
    /// It is not sent: a statement is signed with it (`client_secret_jwt`).
    Signature,
}

impl OAuth {
    /// The variables that hold what it signs in with.
    pub fn vars(&self) -> Vec<&KeyVar> {
        [
            Some(&self.client).filter(|c| !c.var.is_empty()),
            self.secret.as_ref(),
            self.signs.as_ref(),
            self.given.as_ref(),
            self.refresh.as_ref(),
            self.user.as_ref(),
            self.password.as_ref(),
            self.subject.as_ref().map(|(k, _)| k),
            self.actor.as_ref().map(|(k, _)| k),
            self.file.as_ref(),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    /// Whether a cloud says where one signs in, and the program does not.
    pub fn of_a_cloud(&self) -> bool {
        self.file.is_some() || self.identity.is_some()
    }

    /// The address that is said, of the sign-in or of who says where it is.
    pub fn at(&self) -> &Told {
        self.issuer.as_ref().unwrap_or(&self.token)
    }

    /// The same as it is now: empty where its variable is not set.
    pub fn place(&self) -> String {
        self.at().now().unwrap_or_default()
    }

    /// Where a person comes back to, at the address of the server.
    pub fn back(&self) -> &str {
        self.redirect.as_deref().unwrap_or(crate::accounts::BACK)
    }

    /// The addresses that are said.
    pub fn addresses(&self) -> impl Iterator<Item = &Told> {
        let all = [self.at()].into_iter();
        all.chain(self.authorize.as_ref())
            .chain(self.revoke.as_ref())
            .chain(self.register.as_ref())
            .chain(self.renew.as_ref())
    }

    /// The variables that hold them.
    pub fn address_vars(&self) -> Vec<&str> {
        self.addresses().filter_map(Told::var).collect()
    }

    /// The same, but for those that each tenant has its own of.
    pub fn shared_vars(&self) -> impl Iterator<Item = &String> {
        self.addresses().filter_map(|t| match t {
            Told::Var(v) => Some(v),
            _ => None,
        })
    }

    /// The addresses that a call may fill in some of, as they are written
    /// (`https://{shop}.example/token`): where it signs in, and what for.
    pub fn written(&self) -> impl Iterator<Item = &str> {
        let told = [Some(&self.token), self.issuer.as_ref(), self.renew.as_ref()];
        let told = told.into_iter().flatten().filter_map(|t| match t {
            Told::Text(t) => Some(t.as_str()),
            _ => None,
        });
        told.chain(self.resource.as_deref())
    }
}

/// `oauth erp { ... }`, `basic legacy { ... }`, `digest old { ... }` at the
/// top of a file: a sign-in said once, for the sets that say `oauth: erp`
/// (`src/signs.rs`).
#[derive(Debug, Clone)]
pub struct SignIn {
    pub name: String,
    pub how: How,
    /// `documents: ["schemas.example.com"]`: the hosts whose documents
    /// `leash fetch` reads signed in this way (`src/documents.rs`).
    pub documents: Vec<String>,
    pub line: usize,
}

impl SignIn {
    /// As a set that signs in this way has it, under its own name.
    pub fn door(&self) -> Endpoint {
        let mut e = Endpoint {
            name: format!("{} {}", self.how.word(), self.name),
            line: self.line,
            ..Default::default()
        };
        match &self.how {
            How::OAuth(o) => e.oauth = Some(*o.clone()),
            How::Login(l) => e.login = Some(l.clone()),
            How::Signed(s) => e.signed = Some(s.clone()),
        }
        e
    }
}

#[derive(Debug, Clone)]
pub enum How {
    OAuth(Box<OAuth>),
    Login(Login),
    Signed(Signed),
}

impl How {
    /// The word it is written with.
    pub fn word(&self) -> &'static str {
        match self {
            How::OAuth(_) => "oauth",
            How::Login(l) if l.digest => "digest",
            How::Login(_) => "basic",
            How::Signed(s) => s.word,
        }
    }
}

/// `aws { id: AWS_ACCESS_KEY_ID  secret: AWS_SECRET_ACCESS_KEY }`, `oci { ...
/// }`: each request is signed as it leaves (`src/clouds.rs`, which says what
/// each of the two holds).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Signed {
    pub word: &'static str,
    /// What it is said with, each under its setting.
    pub says: Vec<(&'static str, Written)>,
    pub line: usize,
}

/// A setting that is written, or that a variable holds.
#[derive(Debug, Clone, PartialEq)]
pub enum Written {
    Text(String),
    Var(KeyVar),
}

impl Signed {
    /// The variables it reads, each with its setting.
    pub fn told(&self) -> impl Iterator<Item = (&'static str, &KeyVar)> {
        self.says.iter().filter_map(|(k, s)| match s {
            Written::Var(v) => Some((*k, v)),
            Written::Text(_) => None,
        })
    }

    pub fn vars(&self) -> impl Iterator<Item = &KeyVar> {
        self.told().map(|(_, v)| v)
    }
}

/// `oauth: erp` in a set: which one, and the word it was asked for with.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SignedBy {
    pub word: String,
    pub name: String,
    pub line: usize,
}

/// `basic { user: SHOP_USER  password: SHOP_PASSWORD }`, `digest { ... }`: a
/// service that is asked with a name and a password (`src/login.rs`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Login {
    pub digest: bool,
    /// The name: a variable, or as it is written.
    pub user: KeyVar,
    pub name: Option<String>,
    pub password: KeyVar,
    pub line: usize,
}

/// `mandate { key: KEY  kid: "buyer-1"  shop: "https://shop.example/.well-known/ucp"
/// payee: "Shop Ltd" }`: purchases from a shop are signed for, on a
/// person's yes (`src/ap2.rs`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Mandate {
    pub key: KeyVar,
    /// The name of the key in the buyer's profile.
    pub kid: String,
    /// The shop's profile, which lists the keys it signs with.
    pub shop: String,
    pub payee: String,
    pub line: usize,
}

/// `x402 { wallet: KEY  network: "eip155:8453"  asset: "0x…"  currency: USD }`:
/// how the engine pays a service by the call (`src/x402.rs`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct X402 {
    pub wallet: KeyVar,
    /// The one network and the one token it pays with.
    pub network: String,
    pub asset: String,
    /// Of the token's smallest unit. 6 if unset.
    pub decimals: u32,
    /// The currency one of the token is counted as.
    pub currency: String,
    pub line: usize,
}

/// A header that every request to a service carries: its text, or the NAME of
/// the variable of the machine that holds it.
#[derive(Debug, Clone, Default)]
pub struct Header {
    pub name: String,
    pub text: Option<String>,
    pub var: Option<String>,
}

impl Header {
    /// What it holds here: its text, or what its variable is set to.
    pub fn value(&self) -> Option<String> {
        self.text
            .clone()
            .or_else(|| std::env::var(self.var.as_deref()?).ok())
    }
}

/// What stands for every tool of a set whose server says which they are
/// (`use: all`), among the names of the set.
pub const EVERY: &str = "*";

/// The set of `notion.*`, every tool of it, where a task offers it.
/// Whether a list of a set's tools (`reads: [search]`, `reads: all`) holds one.
pub fn speaks_of(list: &[String], name: &str) -> bool {
    list.iter().any(|n| n == name || n == EVERY)
}

pub fn set_of_every(name: &str) -> Option<&str> {
    name.strip_suffix(EVERY)?.strip_suffix('.')
}

/// The file in which a service that speaks gRPC says what it does.
#[derive(Debug, Clone, Default)]
pub struct Proto {
    /// As the program writes it: from the folder of the file it stands in.
    pub path: String,
    /// What it says, for a program that was read from its folder.
    pub read: Option<crate::proto::Read>,
    pub line: usize,
}

/// The OpenAPI document of a service whose operations a program's tools name.
#[derive(Debug, Clone, Default)]
pub struct Document {
    /// As the program writes it: from the folder of the file it stands in.
    pub path: String,
    /// What it says, for a program that was read from its folder.
    pub read: Option<crate::openapi::called::Read>,
    pub line: usize,
}

/// `operation "getPetById"`: the request that the document describes under
/// that name.
#[derive(Debug, Clone, Default)]
pub struct Operation {
    pub id: String,
    /// The operation as a tool, and the types it needs, as the document has
    /// them.
    pub made: Option<std::sync::Arc<File>>,
    /// Which input of the program's is which of the operation's.
    pub pairs: Vec<(String, String)>,
    /// Why the two do not go together, whatever their types.
    pub wrong: Vec<String>,
}

impl Operation {
    /// The word a tool says it with; its method, until the document is read.
    pub const WORD: &'static str = "operation";
}

/// A named set of tools or handlers and where they live.
#[derive(Debug, Clone, Default)]
pub struct Endpoint {
    pub name: String,
    /// `metadata: { owner: "warehouse" }`: said of the set, and never sent.
    pub metadata: Vec<(String, serde_json::Value)>,
    pub url: Option<String>,
    /// `url: PLATFORM_URL`: the NAME of a variable that holds the address.
    pub url_var: Option<String>,
    /// `hosts: ["*.partner.example"]`, in an `api` whose addresses come with
    /// the calls: where they may be, and so where its key may go.
    pub hosts: Vec<String>,
    pub key: Option<String>,
    /// `key: NOOTICR_TOKEN per tenant`: each tenant calls the set with its
    /// own key (`tenant::key`), never with the variable's: the service then
    /// answers for that tenant alone. A tenant with none of its own gets an
    /// error, not the shared key.
    pub key_per_tenant: bool,
    /// `oauth { ... }`: signed in to, instead of a `key`.
    pub oauth: Option<OAuth>,
    /// `basic { ... }`, `digest { ... }`: a name and a password, instead of a
    /// `key`.
    pub login: Option<Login>,
    /// `aws { ... }`, `oci { ... }`: each request signed, instead of a `key`.
    pub signed: Option<Signed>,
    /// `oauth: erp`: one of those above, said once for several sets.
    pub signed_by: Option<SignedBy>,
    /// `x402 { ... }`: paid by the call.
    pub x402: Option<X402>,
    /// `mandate { ... }`: in a shop (`ucp`), what is bought is signed for.
    pub mandate: Option<Mandate>,
    /// `openapi: "pets.yaml"`: the document that says what its tools that name
    /// an `operation` ask for.
    pub document: Option<Document>,
    /// `a2a: yes`: it is an agent that speaks Agent2Agent, and each of its
    /// tools is a call of that protocol.
    pub a2a: Option<crate::a2a::calls::Speaks>,
    /// `proto: "protos/orders.proto"`: it speaks gRPC, and that file says
    /// which calls it has. Each of its tools is one of them.
    pub proto: Option<Proto>,
    pub names: Vec<String>,
    /// `use: all`: whatever its server lists when a run begins. Until then
    /// they are one tool of the set that nothing describes, `EVERY`.
    pub all: bool,
    /// How long one call may take, as written (`30s`). 60 seconds if unset.
    pub timeout: Option<String>,
    /// `quiet: 20s`: a call from which nothing comes for that long is given
    /// up, however long one may take.
    pub quiet: Option<String>,
    /// `poll: 10s`, of an api that is an agent: the time between two looks at
    /// a task that a tool waits for.
    pub poll: Option<String>,
    /// For an `api`: how many times the engine sends one call at most, while
    /// the service is busy or briefly down. Six if unset.
    pub tries: Option<u64>,
    /// `rest: 10m after 5 failures`: left alone for so long once its service
    /// failed that often in a row, over all the runs.
    pub rest: Option<crate::rest::Rest>,
    /// For an `api`: the header the key goes in, when it is not
    /// `Authorization: Bearer`.
    pub header: Option<String>,
    /// For an `api`: the name the key goes under in the address
    /// (`query: "api_key"` for `...?api_key=K`), for a service that takes it
    /// in no header.
    pub query: Option<String>,
    /// For an `api`: the cookie that is the key (`cookie: "session"`).
    pub cookie: Option<String>,
    /// `headers { "Notion-Version": "2022-06-28" }`: what every request to
    /// the service says beside, the same each time.
    pub headers: Vec<Header>,
    /// For an `api`: its tools, each one request. Empty for an MCP server,
    /// which describes its own.
    pub apis: Vec<ApiTool>,
    /// For an MCP server: the tools the program holds to a contract, written
    /// as `tool name { describe: "..." input { ... } output: Type }`. Their
    /// `method` is empty: the server makes the request, not the engine.
    pub contracts: Vec<ApiTool>,
    /// `db stats { url: STATS_DB per tenant  tool x(...) -> T sql "select ..." }`:
    /// tools that are read-only queries on a Postgres, MySQL or SQLite
    /// database. Each tool of `apis` has `sql` as its method and its query as
    /// its path. The connection string is `url` (written out) or the variable
    /// named by `key` (`url: VAR`), each tenant's own when `key_per_tenant`.
    pub db: bool,
    /// `tenant: none` in a `db`: its data is no tenant's (reference data), so
    /// its queries need not name `{tenant}` though its database is shared.
    pub no_tenant: bool,
    /// `kind: postgres` (`mysql`, `sqlite`) in a `db` whose connection string
    /// is in a variable: which database it is, so that its queries are read
    /// as that one reads them, and a connection string to another refused.
    pub db_kind: Option<String>,
    /// The engine's own tools (`use tools { calc }`): no server behind them.
    pub builtin: bool,
    /// `allow: [grep, ls]`: programs of this machine, run directly.
    pub cli: bool,
    /// Where those programs run, from the program's directory. `.` if unset.
    pub root: Option<String>,
    /// `image: "python:3.13"`: they run in a container of that image, which
    /// sees `root`, and no other folder it is not given.
    pub image: Option<crate::contained::Image>,
    /// `huggingface::download(...)`: models fetched from the hub.
    pub hub: bool,
    /// `use: ["notion-fetch" as notion_fetch]`: the tools its server knows
    /// by another name than the program does, as (the program's name, the
    /// server's). The program's name is the one used everywhere else; the
    /// server's is the one sent in `tools/call` and read in `tools/list`.
    pub remote: Vec<(String, String)>,
    /// `reads: [a, b]`: the tools of the set, without a contract, that only
    /// read; the others act. Written (even empty), it describes every tool
    /// of the set for the rules on untrusted text, as a short contract.
    pub reads: Option<Vec<String>>,
    /// `untrusted: [a]`: the tools of the set, without a contract, whose
    /// answer is text someone outside wrote.
    pub untrusted: Vec<String>,
    /// `once: [refund, send_reply by thread]`: the tools of the set, without
    /// a contract, that do a thing once (as `once` says in a contract), each
    /// with the input that names the thing, when `by` gives one.
    pub once: Vec<(String, Option<String>)>,
    /// `pending: [send_reply by thread]`: while a call to the tool waits for
    /// its approval (`queued`), another call with the same value of that
    /// input joins it instead of being queued too. Unlike `once by`, nothing
    /// is kept once the call is decided: a later call is a call of its own.
    pub pending: Vec<(String, String)>,
    /// `optional: all`, `optional: [open_issue]`: the tools of the set that
    /// its server may not have for this tenant. One it does not list is left
    /// out of what an agent is offered, where the task would fail.
    pub optional: Vec<String>,
    /// The set the compiler makes of the workflows offered to agents as
    /// tools (`tools: [workflows::design::make_banner]`), named `workflow`:
    /// one contract for each, built from its inputs and its result. `remote`
    /// holds, for each, the tool's name and the workflow's full path.
    pub workflows: bool,
    /// `ucp: "https://me.example/profile.json"`: the set is a shop that
    /// speaks the Universal Commerce Protocol, and this is the address of
    /// the profile that says who buys (`src/ucp.rs`).
    pub ucp: Option<String>,
    /// `command: "uvx"`: an MCP server that is a program of this machine,
    /// started by the engine and spoken to over its standard input and
    /// output, with these `args`, in `root`.
    pub command: Option<String>,
    pub args: Vec<String>,
    /// `env: [GITHUB_TOKEN]`: the variables of the machine it is given, past
    /// the few every program needs. It sees no other. The same for the
    /// programs of an `allow`.
    pub env: Vec<String>,
    /// `env: { PLACE: "attic", TOKEN: SHOP_TOKEN }`: variables it is given
    /// under a name of the program's choice, each a text or a variable of
    /// the machine.
    pub env_set: Vec<Header>,
    /// `paths: any`: the arguments of its programs are not read for paths
    /// that lead out of `root`: what they are given is no path (a query, a
    /// text), or may be any.
    pub any_path: bool,
    /// `client: { name: "acme-desk"  version: "3.1" }`, `protocol:
    /// "2025-06-18"`: whom an MCP server is told that it speaks with, and in
    /// which version of the protocol.
    pub speaks: crate::mcp::Speaks,
    pub line: usize,
}

impl Endpoint {
    /// The name that the accounts people have there are kept under
    /// (`account: per person`): sets that share a sign-in share them, but for
    /// an MCP server, whose token is good at that server alone.
    pub fn account(&self) -> &str {
        let one = |o: &OAuth| !self.apis.is_empty() || o.resource.is_some();
        match (&self.signed_by, &self.oauth) {
            (Some(by), Some(o)) if one(o) => &by.name,
            _ => &self.name,
        }
    }

    /// Whether it is asked with a key that comes with the run.
    pub fn per_run(&self) -> bool {
        let its = |k: &KeyVar| k.var == PER_RUN;
        self.key.as_deref() == Some(PER_RUN) || self.signs_in_with().any(its)
    }

    /// The variables of how it is signed in to: `oauth`, `basic`, `digest`,
    /// `aws`, `oci`.
    pub fn signs_in_with(&self) -> impl Iterator<Item = &KeyVar> {
        let o = self.oauth.iter().flat_map(OAuth::vars);
        let l = self.login.iter().flat_map(|l| [&l.user, &l.password]);
        o.chain(l).chain(self.signed.iter().flat_map(Signed::vars))
    }

    /// The word of how it is signed in to, and its line.
    pub fn way_in(&self) -> Option<(&'static str, usize)> {
        let o = self.oauth.as_ref().map(|o| ("oauth", o.line));
        let l = self.login.as_ref().map(|l| match l.digest {
            true => ("digest", l.line),
            false => ("basic", l.line),
        });
        o.or(l).or(self.signed.as_ref().map(|s| (s.word, s.line)))
    }

    /// Whether it is signed in to as this machine, or as its tools do: at
    /// which cloud, and by which profile of its tools.
    pub fn as_the_machine(&self) -> Option<(&'static str, Option<String>)> {
        let signed = self
            .signed
            .as_ref()
            .filter(|s| crate::clouds::of_machine(s));
        match (self.oauth.as_ref().and_then(|o| o.identity), signed) {
            (Some(cloud), _) => Some((cloud, None)),
            (None, Some(s)) => Some((s.word, crate::clouds::said(s, "profile"))),
            _ => None,
        }
    }

    /// Whether each request to it is signed by itself, over what it says.
    pub fn each_signed(&self) -> bool {
        self.signed.is_some() || self.login.as_ref().is_some_and(|l| l.digest)
    }

    /// Whether a variable of how it is signed in to holds nothing that opens
    /// something: a region, a tenancy.
    pub fn is_plain(&self, var: &str) -> bool {
        let mut told = self.signed.iter().flat_map(Signed::told);
        told.any(|(setting, k)| k.var == var && !crate::clouds::hides(setting))
    }

    /// The variable it can do without: `session`, of keys that last.
    pub fn may_lack(&self, var: &str) -> bool {
        let mut told = self.signed.iter().flat_map(Signed::told);
        told.any(|(setting, k)| k.var == var && !crate::clouds::must(setting))
    }

    /// The names of the variables that hold the set's keys.
    pub fn keys(&self) -> Vec<&str> {
        let o = (self.signs_in_with().map(|k| k.var.as_str())).filter(|v| !v.is_empty());
        let key = self.key.as_deref();
        let wallet = self.x402.iter().map(|x| x.wallet.var.as_str());
        let signs = self.mandate.iter().map(|m| m.key.var.as_str());
        let all = key.into_iter().chain(o).chain(wallet).chain(signs);
        all.filter(|v| *v != PER_RUN).collect()
    }

    /// The variables whose values open it, and which none of its answers has
    /// a reason to say: not the name of an account (`user`, `client`), which
    /// may well be in one.
    pub fn secrets(&self) -> Vec<&str> {
        let named = self.oauth.iter().map(|o| &o.client.var);
        let named = named.chain(
            self.oauth
                .iter()
                .filter_map(|o| o.user.as_ref())
                .map(|u| &u.var),
        );
        let named = named.chain(self.login.iter().map(|l| &l.user.var));
        let said = self.signed.iter().flat_map(Signed::told);
        let said = said.filter(|(setting, _)| !crate::clouds::hides(setting));
        let named = named.chain(said.map(|(_, k)| &k.var));
        let named: Vec<&str> = named.map(String::as_str).collect();
        let lined = self.headers.iter();
        let named_so = |h: &&Header| h.var.as_deref().is_some_and(crate::net::names_a_secret);
        let lined =
            lined.filter(|h| crate::net::carries_a_key(&[(&h.name, String::new())]) || named_so(h));
        let env = self.env_set.iter().filter_map(|h| h.var.as_ref());
        let env = env
            .chain(&self.env)
            .filter(|v| crate::net::names_a_secret(v));
        let beside = lined.filter_map(|h| h.var.as_ref()).chain(env);
        let all = self.keys().into_iter().chain(beside.map(String::as_str));
        all.filter(|v| !named.contains(v)).collect()
    }

    /// The name the set's server knows a tool by: the program's own, unless
    /// `use:` gives it another with `as`.
    pub fn remote_name<'a>(&'a self, name: &'a str) -> &'a str {
        self.remote
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, r)| r.as_str())
            .unwrap_or(name)
    }

    /// The program of a tool of an `allow`; none for the one an image starts
    /// by itself.
    pub fn program<'a>(&'a self, name: &'a str) -> Option<&'a str> {
        let itself = self.image.as_ref().is_some_and(|i| i.itself);
        (!itself).then(|| self.remote_name(name))
    }

    /// The programs of the machine an `allow` lists, by their own names.
    pub fn programs(&self) -> Vec<&str> {
        self.names.iter().map(|n| self.remote_name(n)).collect()
    }

    /// The name the program knows a tool of the server by, if it lets it in
    /// at all: the inverse of `remote_name`.
    pub fn program_name<'a>(&'a self, remote: &'a str) -> Option<&'a str> {
        if let Some((n, _)) = self.remote.iter().find(|(_, r)| r == remote) {
            return Some(n);
        }
        // A name the program gives another tool is not this one's.
        if self.remote.iter().any(|(n, _)| n == remote) {
            return None;
        }
        Some(remote)
    }

    /// What the set's short contract (`reads:`, `untrusted:`) says of one of
    /// its tools that has no contract of its own: whether it acts, whether
    /// it answers untrusted text. `None` when the set has no `reads:`.
    pub fn short_contract(&self, name: &str) -> Option<(bool, bool)> {
        if !self.names.iter().any(|n| n == name) || self.contracts.iter().any(|c| c.name == name) {
            return None;
        }
        // `notion.*` is what any of them is.
        if name == EVERY {
            let any = |f: fn(&ApiTool) -> bool| self.contracts.iter().any(f);
            let acts = !self.once.is_empty() || any(crate::taint::acts);
            let untrusted = !self.untrusted.is_empty() || any(|t| t.untrusted);
            return match &self.reads {
                None if !self.once.iter().any(|(n, _)| n == EVERY) => None,
                None => Some((true, untrusted)),
                Some(reads) => Some((acts || !reads.iter().any(|n| n == EVERY), untrusted)),
            };
        }
        // A tool done once acts, whatever else the set says or does not.
        if self.once_by(name).is_some() {
            return Some((true, self.is_untrusted(name)));
        }
        let reads = self.reads.as_ref()?;
        Some((!speaks_of(reads, name), self.is_untrusted(name)))
    }

    /// Whether its `untrusted:` names a tool, or is `all` of them.
    pub fn is_untrusted(&self, name: &str) -> bool {
        speaks_of(&self.untrusted, name) && self.names.iter().any(|n| n == name)
    }

    /// Whether its `once:` names a tool, and by which input. Of `once: all`,
    /// every tool but those its `reads:` names.
    pub fn once_by(&self, name: &str) -> Option<Option<&str>> {
        let named = self.once.iter().find(|(n, _)| n == name);
        let reads = |n: &str| self.reads.iter().flatten().any(|r| r == n);
        let one = named.or_else(|| {
            let all = self.once.iter().find(|(n, _)| n == EVERY)?;
            (self.names.iter().any(|n| n == name) && !reads(name)).then_some(all)
        })?;
        Some(one.1.as_deref())
    }
}

/// One `require` of a tool's contract, or of a type: a condition on the
/// arguments of a call, or on the fields of a value, and what is said when
/// they do not meet it. The condition itself is a `rule` of the file, made
/// from it, that takes the tool's inputs, or the type's fields.
#[derive(Debug, Clone)]
pub struct Guard {
    /// The rule that holds the condition.
    pub rule: String,
    /// The condition as written.
    pub src: String,
    /// What is told of a call that does not meet it.
    pub says: String,
    /// The condition, until the rule is made from it.
    pub expr: Option<Expr>,
    pub line: usize,
}

/// What of a request is worked out from the inputs of its tool: its body, or
/// one header. Like a condition, it is a `rule` of the file that takes them.
#[derive(Debug, Clone)]
pub struct WorkedOut {
    /// The name of the header; none is the body.
    pub header: Option<String>,
    /// The rule that holds the expression.
    pub rule: String,
    /// The expression as written.
    pub src: String,
    /// The names it reads.
    pub reads: Vec<String>,
    /// The expression, until the rule is made from it.
    pub expr: Option<Expr>,
    pub line: usize,
}

impl Guard {
    /// `require no other field`: a value has the fields of its type and none
    /// beside. It is no condition over them.
    pub const NO_OTHER: &'static str = "no other field";

    pub fn no_other(&self) -> bool {
        self.rule.is_empty() && self.src == Guard::NO_OTHER
    }
}

/// How a list is written in a form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Repeats {
    /// `as form`: its name once for each item, `tag=a&tag=b`.
    Name,
    /// `as form[]`: with brackets, `tag[]=a&tag[]=b`.
    Brackets,
}

/// Where an input goes in the request, when it says so itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// `as "page[size]"`: where it would go anyway, under that name.
    Own,
    /// `as query "dry_run"`: in the address, whatever the method.
    Query,
    /// `as header "If-Match"`: a header of this request.
    Header,
    /// `as cookie "session"`: a cookie of this request.
    Cookie,
    /// `as query`: a map (or a JSON object) of them, each under its key.
    Queries,
    /// `as headers`: a map of headers, each under its key.
    Headers,
}

impl Place {
    /// As it is written after `as`, with what the service calls the input.
    pub fn said(self, called: &str) -> String {
        match self {
            Place::Own => format!("{called:?}"),
            Place::Query => format!("query {called:?}"),
            Place::Header => format!("header {called:?}"),
            Place::Cookie => format!("cookie {called:?}"),
            Place::Queries => "query".into(),
            Place::Headers => "headers".into(),
        }
    }
}

/// One tool of an `api`: a request to make, and what it takes.
#[derive(Debug, Clone, Default)]
pub struct ApiTool {
    pub name: String,
    /// `get`, `post`, `put`, `patch` or `delete`, or any other
    /// (`method "PROPFIND"` is `propfind`); `rpc` for a call of a
    /// service that speaks gRPC, whose path is the call's
    /// (`shop.v1.Orders/GetOrder`); `sql` in a `db`; in the
    /// set of an MCP server, `resource` for what is read there by its
    /// address, or nothing for a tool, whose request is the server's.
    /// `{verb}` is one that an input says: see `method_in`.
    pub method: String,
    /// `method "{verb}"`: the input that says it, with each call.
    pub method_in: Option<String>,
    /// The path after the api's `url`, with `{input}` where one goes in. Of
    /// a `resource`, its address: `docs://{name}`, or `docs://{+path}` for an
    /// input that is a path and keeps its slashes.
    pub path: String,
    /// `post "/hook" body payload`: the input that is the whole body of its
    /// request, as it is; the others go in the query.
    pub whole: Option<String>,
    /// `post "/orders/{id}/cancel" body none`: its request has no body, not
    /// even an empty `{}`; what it is given goes in the address.
    pub empty: bool,
    /// What its request asks to be answered with (`Accept`), where the
    /// document of an `operation` says that it is not JSON.
    pub accept: Option<String>,
    /// `post "/charges" as form`: its body is the fields of a form
    /// (`application/x-www-form-urlencoded`), not JSON.
    pub form: Option<Repeats>,
    /// `post "/upload" as parts`: its body is a form in parts
    /// (`multipart/form-data`) even when no file is among them.
    pub parts: bool,
    /// `delete "/files/{path}" as json`: its inputs are the fields of a JSON
    /// it sends, as those of a `post` are.
    pub json: bool,
    /// `post "/orders" as xml "order"`: its body is XML, one element of that
    /// name with what it is given inside.
    pub xml: Option<String>,
    /// `post "/orders" body text as "application/xml"`: the media type its
    /// body is said to be.
    pub media: Option<String>,
    pub describe: String,
    pub inputs: Vec<(String, Type)>,
    /// `input { ... }` was written, even empty: the tool's arguments are
    /// these and no other.
    pub has_input: bool,
    /// `output: Type`: what the tool's answer is held to.
    pub output: Option<Type>,
    /// `once`: in one attempt of a task, the same call is made one time.
    /// Asked again, the agent is told it was done; the tool is not called.
    pub once: bool,
    /// `once by order`: the input whose value names the thing done. The
    /// program makes the call once for each value of it, whichever run
    /// asks: what was answered is kept on the board, and given back.
    pub once_by: Option<String>,
    /// `untrusted`: what the tool answers is text someone outside the
    /// program wrote (a web page, a mailbox): data, never orders.
    pub untrusted: bool,
    /// `pii` or `secret`, and `spotlight datamark|delimit`, in a contract:
    /// what the tool answers holds personal data or a secret; how its answer
    /// is marked when it is untrusted.
    pub labels: Labels,
    /// `acts`: the tool changes something outside the program. So does any
    /// tool that is `once`, or an api tool that is not a `get`, unless it
    /// says `reads`.
    pub acts: bool,
    /// `reads`: the tool changes nothing, though its request is a `post`.
    pub reads: bool,
    /// A `call` of it somewhere has an `undo` beside it. Whatever its
    /// contract leaves unsaid, it does something: such a call is let finish,
    /// and is not forgotten. Set once the whole program is read.
    pub undone: bool,
    /// What each input is for: the `///` comments on the inputs of a
    /// workflow offered as a tool.
    pub about: Vec<(String, String)>,
    /// Inputs a call may leave out: those of a workflow offered as a tool
    /// that have a default. Every other input is required.
    pub optional: Vec<String>,
    /// `max_results: Int = 5`: what an input is where a call leaves it out.
    /// Its name is among the optional ones.
    pub defaults: Vec<(String, Expr)>,
    /// Those of them the program alone gives: an agent is not told of them,
    /// and one it writes itself is refused.
    pub own: Vec<String>,
    /// `size: Int as "page[size]"`: what the service calls an input, and
    /// where it reads it, when that is not what the program says.
    pub sent_as: Vec<(String, Place, String)>,
    /// `require amount <= 500 else "a refund is at most 500"`: what the
    /// arguments of a call must satisfy, whoever makes it.
    pub guards: Vec<Guard>,
    /// `body { query: "...", variables: { id: id } }`, `headers { "X-Run":
    /// "run-{id}" }`: what of its request is worked out from its inputs.
    pub made: Vec<WorkedOut>,
    /// `fails 409 as ok`, `fails "quota exceeded" as quota`: how this tool's
    /// failures are classed when the engine's own reading is not right.
    pub fails: Vec<crate::failure::FailRule>,
    /// `operation "getPetById"`, in an api with a document (`openapi`):
    /// where the method, the path and the rest were read.
    pub operation: Option<Box<Operation>>,
    pub line: usize,
}

impl ApiTool {
    /// The body that the program writes out, when it does.
    pub fn shaped(&self) -> Option<&WorkedOut> {
        self.made.iter().find(|m| m.header.is_none())
    }

    /// Whether its method, or what is worked out of its inputs, reads this
    /// one: it goes there, and nowhere by itself.
    pub fn told(&self, name: &str) -> bool {
        self.method_in.as_deref() == Some(name)
            || self.made.iter().any(|m| m.reads.iter().any(|r| r == name))
    }

    /// The same tool as if the program had written this method.
    pub fn with_method(&self, word: &str) -> ApiTool {
        ApiTool {
            method: word.to_ascii_lowercase(),
            ..self.clone()
        }
    }

    /// How its body is written, in the program's words, when it says so.
    pub fn body_as(&self) -> Option<String> {
        Some(match (&self.form, &self.xml, &self.media) {
            (Some(Repeats::Name), _, _) => "as form".into(),
            (Some(Repeats::Brackets), _, _) => "as form[]".into(),
            (_, Some(root), _) => format!("as xml {root:?}"),
            (_, _, Some(media)) => format!("as {media:?}"),
            _ if self.parts => "as parts".into(),
            _ if self.json => "as json".into(),
            _ => return None,
        })
    }

    /// Whether its request has no body: what it is given goes in the address.
    pub fn bodiless(&self) -> bool {
        let said = self.whole.is_some() || self.shaped().is_some() || self.body_as().is_some();
        match self.method.as_str() {
            _ if self.empty => true,
            "get" | "head" | "options" => true,
            "delete" => !said,
            "post" | "put" | "patch" | "rpc" | "sql" | "" => false,
            // Of any other, only when something is left to put in one.
            _ => {
                let in_path = self.holes().unwrap_or_default();
                let left = |n: &str| {
                    !in_path.iter().any(|h| h.name == n)
                        && !self.told(n)
                        && matches!(self.sent(n), None | Some((Place::Own, _)))
                };
                !said && !self.inputs.iter().any(|(n, _)| left(n))
            }
        }
    }

    /// Whether its request changes nothing, by its method alone.
    pub fn only_asks(&self) -> bool {
        matches!(self.method.as_str(), "get" | "head" | "options")
    }

    /// Its method as the program writes it: `get`, or `method "PROPFIND"`.
    pub fn verb(&self) -> String {
        match self.method.as_str() {
            "get" | "post" | "put" | "patch" | "delete" | "head" | "options" | "rpc" | "sql"
            | "resource" | "prompt" | "list" | "operation" => self.method.clone(),
            by if self.method_in.is_some() => format!("method {by:?}"),
            other => format!("method {:?}", other.to_uppercase()),
        }
    }

    /// Whether it reads a resource of its MCP server, by its address.
    pub fn is_resource(&self) -> bool {
        self.method == "resource"
    }

    /// Whether it asks its MCP server for what is no tool of the server's: a
    /// resource, a prompt, or a list of what it has. The program says which,
    /// and nothing the server says of it reaches an agent.
    pub fn is_asked(&self) -> bool {
        matches!(self.method.as_str(), "resource" | "prompt" | "list")
    }

    /// `post "{to}"`: the input that is the whole address of its request,
    /// when that comes with each call and not with the api.
    pub fn addressed_by(&self) -> Option<&str> {
        let name = crate::uri_template::alone(&self.path, crate::uri_template::Op::Plain)?;
        (!self.is_asked()).then_some(name)
    }

    /// `resource "{+uri}"`: the input that is the whole address of what is
    /// read, as the server lists it.
    pub fn whole_address(&self) -> Option<&str> {
        let name = crate::uri_template::alone(&self.path, crate::uri_template::Op::Whole)?;
        self.is_resource().then_some(name)
    }

    /// Where an input goes and what the service calls it, if it says so.
    pub fn sent(&self, name: &str) -> Option<(Place, &str)> {
        let said = self.sent_as.iter().find(|(n, ..)| n == name)?;
        Some((said.1, &said.2))
    }

    /// What its path leaves open, in order. None when it cannot be read.
    pub fn holes(&self) -> Option<Vec<crate::uri_template::Hole<'_>>> {
        let all = crate::uri_template::read(&self.path).ok()?;
        let holes = all.into_iter().filter_map(|p| match p {
            crate::uri_template::Piece::Holes(h) => Some(h),
            crate::uri_template::Piece::Text(_) => None,
        });
        Some(holes.flatten().collect())
    }
}

/// One scripted attempt of an agent in a test.
#[derive(Debug, Clone, Default)]
pub struct ScriptAttempt {
    pub calls: Vec<(String, Vec<(String, Expr)>)>,
    /// `takes 20m`: when its answer comes. The run waits for it, as for a
    /// `wait` of that long: `later` moves the time.
    pub takes: Option<String>,
    /// `costs 0.10 USD`: what the turn of its model costs, in millionths; the
    /// first, where this part of the line takes several.
    pub costs: Option<(i64, String)>,
    /// `so_far "Once upon a"`: what the model has written when that time has
    /// not gone by yet, for a task that is stopped.
    pub so_far: Option<Expr>,
    pub returns: Option<Expr>,
    /// `fails "529 overloaded"`: the model itself does not answer, and why.
    pub fails: Option<Expr>,
    /// `hands over to billing "a refund"`: whom it hands the task to, or
    /// gives the floor to, and why.
    pub hands: Option<(String, Expr)>,
    /// `says "too long"`: what it says on the floor it was given.
    pub says: Option<Expr>,
}

impl ScriptAttempt {
    /// Whether it says what the agent calls, and not how the attempt ends:
    /// what comes after its `then` is the next turn, where there is one.
    pub fn goes_on(&self) -> bool {
        !self.calls.is_empty() && !self.ends()
    }

    /// Whether it says how the attempt ends.
    pub fn ends(&self) -> bool {
        self.returns.is_some()
            || self.fails.is_some()
            || self.hands.is_some()
            || self.says.is_some()
    }

    /// The values its line holds, beside what its calls are given.
    pub fn values(&self) -> impl Iterator<Item = &Expr> {
        let why = self.hands.as_ref().map(|(_, e)| e);
        let ends = [&self.returns, &self.fails, &self.says, &self.so_far];
        ends.into_iter().flatten().chain(why)
    }

    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut Expr> {
        let why = self.hands.as_mut().map(|(_, e)| e);
        let ends = [
            &mut self.returns,
            &mut self.fails,
            &mut self.says,
            &mut self.so_far,
        ];
        ends.into_iter().flatten().chain(why)
    }
}

/// What a tool a test stands in for does on one call.
#[derive(Debug, Clone)]
pub enum ToolSays {
    Returns(Expr),
    /// The call fails, with these words, read as a live tool's are: "503 ..."
    /// passes, "401 ..." is a credential.
    Fails(Expr),
    /// `takes 5s returns ...`: the answer is there once so much time has gone
    /// by.
    Takes(String, Box<ToolSays>),
}

impl ToolSays {
    pub fn expr(&self) -> &Expr {
        match self {
            ToolSays::Returns(e) | ToolSays::Fails(e) => e,
            ToolSays::Takes(_, said) => said.expr(),
        }
    }
    pub fn expr_mut(&mut self) -> &mut Expr {
        match self {
            ToolSays::Returns(e) | ToolSays::Fails(e) => e,
            ToolSays::Takes(_, said) => said.expr_mut(),
        }
    }
    /// The words it fails with, if it does.
    pub fn fails(&self) -> Option<&Expr> {
        match self {
            ToolSays::Returns(_) => None,
            ToolSays::Fails(e) => Some(e),
            ToolSays::Takes(_, said) => said.fails(),
        }
    }
    /// How long the answer takes, as it is written.
    pub fn takes(&self) -> Option<&str> {
        match self {
            ToolSays::Takes(d, _) => Some(d),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub enum Expectation {
    /// `done`, `failed`, `waiting`, `cancelled` or `refused`.
    Outcome(String),
    /// `expect failed "no bank answers"`: it failed, and why holds this text.
    EndedFor(String, String),
    /// `expect said "sent to Ana"`: a `say` of the run holds this text.
    Said(String),
    Expr(Expr, String),
    /// `expect called archive_run`: a function of the application was. And a
    /// tool: `expect called cancel_hotel(id: "h1")`, `expect called cancel_flight
    /// then cancel_hotel` (in that order), `expect called charge 1 time`,
    /// `expect !called charge`.
    Called(Vec<CallSeen>),
    CalledTimes(CallSeen, usize),
    NotCalled(CallSeen),
    /// An event of this kind, optionally `in` a step of this name.
    Event(String, Option<String>),
    /// A workflow begun by a `spawn` or by a signal.
    Begun(CallSeen),
    /// `expect emitted order_placed`: the run said this signal (whoever
    /// listens, in this program or in another member of its workspace);
    /// `expect emitted order_placed(id: "A-1")`, with this in it.
    Emitted(CallSeen),
    /// `expect notified owner "not charged"`: a `notify` to this role holds
    /// this text (any, without one).
    Notified(String, Option<String>),
    /// `expect event lock.waiting 2 times`, `expect !emitted order_paid`: so
    /// many of an event, a signal, a run begun or a notice, and no other
    /// number.
    Count(Box<Expectation>, usize),
    /// `expect rule refunds auto`: the last call this rule of the policy
    /// weighed was let through at this level.
    Rule(String, String),
    /// `expect asked claude in answer`: an attempt of a task (this one, when
    /// it is named) was this agent's, or it was asked as a judge.
    Asked(String, Option<String>),
    /// `expect loaded refunds`: the run loaded this skill, by its program name.
    Loaded(String),
    /// `expect read refunds "references/windows.md"`: the run read this file
    /// of the skill.
    ReadSkill(String, String),
    /// `expect told describe "refused before"`: what a task's agent was
    /// sent, as its first message, holds this text.
    Told(String, String),
    /// `expect cancelled account("ana")`, `expect told account("ana") "..."`:
    /// what the run said to another. `None`: to one of that workflow.
    Reached {
        workflow: String,
        which: Option<Expr>,
        text: Option<String>,
        /// It was told to stop, and not only told.
        stopped: bool,
    },
    /// `expect snapshot`, `expect snapshot "name" of result.summary`: the
    /// value, as the run left it, is the one a file of `snapshots/` holds.
    /// The expression is `result` when none is written.
    Snapshot {
        name: Option<String>,
        of: Expr,
        src: String,
    },
    /// `expect db shop "select id, state from orders" == [{ id: 7, state:
    /// "paid" }]`: the rows a database of the test gives once the run is over.
    Rows {
        db: String,
        sql: String,
        are: Expr,
        src: String,
    },
}

/// What a database of a test holds.
#[derive(Debug, Clone)]
pub struct GivenDb {
    pub db: String,
    /// The statements that make its tables and put rows in them.
    pub text: Expr,
    /// The variable with the connection string of a server for tests; none
    /// for SQLite, in a file of the test's own.
    pub on: Option<String>,
    pub line: usize,
}

/// A call a test looks for: a tool, and the arguments it was given (those
/// written; any, for the rest).
#[derive(Debug, Clone)]
pub struct CallSeen {
    pub tool: String,
    pub args: Vec<(String, Expr)>,
}

impl Expectation {
    /// The calls it looks for.
    pub fn seen(&self) -> &[CallSeen] {
        match self {
            Expectation::Called(all) => all,
            Expectation::CalledTimes(one, _)
            | Expectation::NotCalled(one)
            | Expectation::Emitted(one)
            | Expectation::Begun(one) => std::slice::from_ref(one),
            Expectation::Count(of, _) => of.seen(),
            _ => &[],
        }
    }

    pub fn seen_mut(&mut self) -> &mut [CallSeen] {
        match self {
            Expectation::Called(all) => all,
            Expectation::CalledTimes(one, _)
            | Expectation::NotCalled(one)
            | Expectation::Emitted(one)
            | Expectation::Begun(one) => std::slice::from_mut(one),
            Expectation::Count(of, _) => of.seen_mut(),
            _ => &mut [],
        }
    }
}

/// `given account("ana") done returns State { ... }`, in a test.
#[derive(Debug, Clone)]
pub struct GivenRun {
    pub workflow: String,
    pub which: Expr,
    /// `running`, `waiting`, `done`, `failed` or `cancelled`.
    pub state: String,
    /// `after 10m`: until then it runs.
    pub after: Option<String>,
    pub shows: Option<Expr>,
    pub returns: Option<Expr>,
    pub why: Option<Expr>,
    pub line: usize,
}

/// Who gives an answer in a test: a role, and the name of a person of it (the
/// role's own, unsaid).
#[derive(Debug, Clone, Default)]
pub struct By {
    pub role: Option<String>,
    pub who: String,
    /// `refused "began this run"`: the answer is not taken, for a reason with
    /// these words (any, when they are empty).
    pub refused: Option<String>,
    /// `pass "bo" fresh`: with no draft of whoever had it.
    pub fresh: bool,
}

#[derive(Debug, Clone)]
pub enum TestStep {
    /// A line that says nothing of the run being played: one of another run
    /// of the same test.
    Elsewhere,
    /// `fork before write with plan = "another"`: the run is the one above
    /// it, gone back in, with what is changed. The first line of its run.
    Fork(ForkTest),
    Given(String, Expr),
    /// `given customer("42") = Profile { ... }`: what a memory (or, as a
    /// list of turns, a session) held of one subject before the run.
    GivenKept(String, Expr, Expr),
    /// `tool fetch_page when url.contains("acme") returns "..."`: what the
    /// tool answers, when the call's arguments, read by name, make the
    /// condition hold (always, without one). `fails "503" then returns "..."`:
    /// what each call made with the same arguments gets in turn, the last one
    /// again and again.
    Tool(String, Vec<ToolSays>, Option<Expr>),
    /// `judge write by critic returns false "too long"`: what a judge says
    /// of a task's result (the judge `by` an agent, or any), with its
    /// reason. Several lines for one judge are its answers in turn, the last
    /// one again and again.
    Judge(String, Option<String>, bool, Option<String>, bool),
    /// `judge hook by expert picks 2 "the second is the most specific"`: what
    /// the agent that picks the best of a task's candidates (`best of`)
    /// says: the number of the candidate, counted from 1, and why. Several
    /// lines are its picks in turn.
    Pick(String, Option<String>, usize, Option<String>),
    /// `trusted describe`, `trusted describe since 3`: the judged step of
    /// this task has its record already, before the run: every `sample` of
    /// it holds, and `since` runs have gone by without being judged.
    Trusted(String, i64),
    /// `task write when lead.name == "Ana" returns "..."`: what the task
    /// does, when what stands where it runs makes the condition hold.
    Task(String, Vec<ScriptAttempt>, Option<Expr>),
    /// `answer ok when name == "bo" with approve`: step name, choice, value
    /// for `provide`, and which of its questions, read where they are asked:
    /// with a `when`, each it holds for; without one, the next in turn. The
    /// last says who answers (`as finance who dana`): the first role that
    /// may, unsaid.
    Answer(String, String, Option<Expr>, Option<Expr>, Option<By>),
    /// `answer queued mail.send with approve`: the question of the run a
    /// queued call to that tool (its full or short name) was handed to.
    /// `with approve edits (body: "...")`: let through with these inputs
    /// changed.
    AnswerQueued(String, String, Vec<(String, Expr)>, usize),
    /// `tenant acme`, or `tenant acme = Shop { name: "Acme" }`: the client
    /// business the run is for, with its profile from `tenants/acme.json` or
    /// as written here.
    Tenant(String, Option<Expr>, usize),
    /// `later 49h`: when nobody answers, this much time goes by; written
    /// after the run has ended, time goes by after it (and a handoff whose
    /// time passes escalates).
    Later(String),
    /// `given queue fixes has [Fix { ... }, { store: "b", priority: "high",
    /// state: "taken" }]`: what a queue holds before the run. A record's
    /// fields beside those of the queue's type are what the queue knows of
    /// the item (`state`, `priority`, `due`, `assignee`, `stage`, `next`,
    /// `evidence`, `reopened`, `attempts`, `reason`, `until`, `handoff`).
    GivenQueue(String, Expr, usize),
    /// `given db shop holds schema`, `given db shop holds schema on TEST_DB`:
    /// what a database holds before the run, so that its tools play their own
    /// queries on it.
    GivenDb(GivenDb),
    /// `events shop fails "503" then sends`: what becomes of each signal that
    /// a step waits to see sent (`emit x(v) sent within 10s`), in turn: why it
    /// is not, or none where it is.
    Sends(String, Vec<Option<Expr>>, usize),
    /// `given account("A-17") held`, `given prices held shared for 5m`: a
    /// lock another run holds before the run, for ever or for a time.
    GivenHeld(HoldOn, Option<String>, usize),
    /// `given account("ana") running shows State { ... }`: how a run of
    /// another workflow stands.
    GivenRun(Box<GivenRun>),
    /// `signal customer_replied(Reply { ... })`: while the run waits, this
    /// signal arrives from outside.
    Signal(Emit),
    /// `close fixes "A-17" done "mended" as clerk who ana`: while the run
    /// waits, or once it has ended, a person works an item of a queue.
    ItemHand(Box<ItemHand>),
    /// `away "ana" cover "ben"`: while the run waits, or before it, somebody
    /// is away from now on.
    Away(Box<AwayLine>),
    /// `given calendar for "u-7" not connected`, how things stand before the
    /// run, and `connect calendar for "u-7"`, a person signing in meanwhile.
    Signs(Box<SignsLine>),
    /// `webhook "/stripe" "invoice.paid" { ... }`: while the run waits, this
    /// call of another service arrives.
    Webhook(HookCall),
    /// `cancel as owner "no longer needed"`: while the run waits, this role
    /// tells it to stop.
    Cancel(String, String),
    Expect(Expectation, usize),
    /// `rule refunds set auto [for SCOPE] [as owner] [when cents <= 5000]`,
    /// or `rule refunds reset [for SCOPE]`: a person changes a rule of the policy, held to its
    /// bounds as on the command line. Before the run if written before any
    /// answer; else while it waits.
    RuleSet {
        rule: String,
        level: Option<String>,
        role: Option<String>,
        when: Option<String>,
        /// `for send_reply`, `for agent support`: what the setting speaks
        /// of, as written (read as `leash rules ... for` reads it).
        scope: Vec<String>,
        line: usize,
    },
    /// `answer t with approve always [when cents <= 5000]`: yes to this
    /// call, and from now on to calls like it (`reject always`: never). The
    /// yes or no after the choice: `always this run`, for that run alone.
    Always(String, String, bool, Option<String>, usize),
    /// `trial shorter_letters takes shorter`: the agent this trial gives the
    /// run (the program's own, unsaid).
    Trial(String, String, usize),
    /// `clock "2026-03-02T10:00:00Z"`: the moment the run's clock stands at
    /// when it begins, for a policy that reads the time of day.
    Clock(String, usize),
}

/// `trial shorter_letters { agent: writer  tries: shorter 20%  by: customer }`:
/// a share of the real runs have another agent in the place of one
/// (`trial.rs`).
#[derive(Debug, Clone)]
pub struct Trial {
    pub name: String,
    /// The agent that does the work today.
    pub agent: String,
    /// Those tried in its place, each with its share of the runs in percent.
    pub tries: Vec<(String, f64)>,
    /// What tells runs apart: the same one, always the same agent. Unsaid,
    /// each run draws for itself.
    pub by: Option<Expr>,
    pub by_src: Option<String>,
    pub line: usize,
}

/// A whole run played inside the language: scripted agents, scripted humans,
/// and what must be true at the end.
#[derive(Debug, Clone)]
pub struct TestDecl {
    pub name: String,
    pub workflow: String,
    /// Whether it is one of its own, or one the test has already.
    pub which: WhichRun,
    pub args: Vec<(String, Expr)>,
    pub role: String,
    /// `run main() as clerk who ana`: the person who starts the run.
    pub who: Option<String>,
    /// `run greet from webhook "/github" "issues" { ... }`: the call of another
    /// service that begins it, in the place of its inputs.
    pub hook: Option<HookCall>,
    /// `run ship from signal order_placed(Order { ... }) { source: "..." }`:
    /// the signal that begins it, in the place of its inputs.
    pub said: Option<Emit>,
    /// `... and order_paid(Payment { ... })`: the others, where one run begins
    /// with several.
    pub also: Vec<Emit>,
    pub steps: Vec<TestStep>,
    /// Which of the steps stand under its own `run`, where those of the runs
    /// beside it are there too: they answer before the others.
    pub own: std::ops::Range<usize>,
    pub line: usize,
    /// The runs that come after this one, each a `run` line with what is said
    /// of it: they find what the ones before them left.
    pub then: Vec<TestDecl>,
}

/// Which run a `run` line of a test speaks of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WhichRun {
    /// `run order(id: "o-1") as clerk`: one that the line begins.
    #[default]
    New,
    /// `run begun ship(order: "o-1")`: one that a run above it began (a
    /// `spawn`, a signal, a condition). What it gives tells which.
    Begun,
    /// `run above order`: one that waited, and went on beside those after it.
    Above,
}

/// `webhook "/github" "issues" { action: "opened" }`, in a test: what another
/// service sends to an address of the program.
#[derive(Debug, Clone)]
pub struct HookCall {
    pub path: String,
    /// `events shop "parcels/7" ...`: of a broker, the block that hears it;
    /// the topic is the `path`.
    pub block: Option<String>,
    /// What the service says happened, where it says so in a header.
    pub event: String,
    pub body: HookBody,
    pub line: usize,
}

#[derive(Debug, Clone)]
pub enum HookBody {
    Said(Expr),
    /// `"calls/issue.json"`: a call as it was sent, in a file beside the
    /// program.
    File(String),
}

impl HookCall {
    /// What is sent, when the test says it.
    pub fn said(&self) -> Option<&Expr> {
        match &self.body {
            HookBody::Said(e) => Some(e),
            HookBody::File(_) => None,
        }
    }

    pub fn said_mut(&mut self) -> Option<&mut Expr> {
        match &mut self.body {
            HookBody::Said(e) => Some(e),
            HookBody::File(_) => None,
        }
    }
}

/// Where a test's `fork` goes back to, and what it changes there.
#[derive(Debug, Clone)]
pub struct ForkTest {
    /// `fork failed`: from what failed in the run above.
    pub failed: bool,
    pub before: Option<String>,
    pub set: Vec<(String, Expr)>,
    pub line: usize,
}

impl TestStep {
    /// Whether it says how things stand before a run.
    pub fn is_given(&self) -> bool {
        matches!(
            self,
            TestStep::Given(..)
                | TestStep::GivenKept(..)
                | TestStep::GivenQueue(..)
                | TestStep::GivenDb(..)
                | TestStep::GivenHeld(..)
                | TestStep::GivenRun(..)
        ) || matches!(self, TestStep::Signs(s) if !s.is)
    }

    /// Whether it is something that happens as the test goes on, in the order
    /// written.
    pub fn is_moment(&self) -> bool {
        matches!(self, TestStep::Signs(s) if s.is)
            || matches!(
                self,
                TestStep::Answer(..)
                    | TestStep::AnswerQueued(..)
                    | TestStep::Always(..)
                    | TestStep::Later(..)
                    | TestStep::Signal(..)
                    | TestStep::ItemHand(..)
                    | TestStep::Away(..)
                    | TestStep::Webhook(..)
                    | TestStep::Cancel(..)
            )
    }

    /// The task, tool or judge it answers for, and whether it always does.
    pub fn stands_for(&self) -> Option<(&'static str, &str, bool)> {
        match self {
            TestStep::Task(n, _, when) => Some(("task", n, when.is_none())),
            TestStep::Tool(n, _, when) => Some(("tool", n, when.is_none())),
            TestStep::Judge(n, ..) => Some(("judge", n, true)),
            TestStep::Pick(n, ..) => Some(("pick", n, true)),
            _ => None,
        }
    }
}

impl TestDecl {
    /// The runs of the test, in order: this one, and those after it.
    pub fn plays(&self) -> impl Iterator<Item = &TestDecl> {
        std::iter::once(self).chain(&self.then)
    }

    /// Where the run goes back in the one above it, if it is a `fork`.
    pub fn fork(&self) -> Option<&ForkTest> {
        self.steps.iter().find_map(|s| match s {
            TestStep::Fork(f) => Some(f),
            _ => None,
        })
    }

    pub fn plays_mut(&mut self, each: &mut dyn FnMut(&mut TestDecl)) {
        each(self);
        for t in &mut self.then {
            t.plays_mut(each);
        }
    }
}

/// `eval "name" { ... }`: a workflow played on the real models, once or more
/// for each case, and scored. Where a test says the program does what it is
/// written to do, an eval measures how often the models get it right.
#[derive(Debug, Clone)]
pub struct EvalDecl {
    pub name: String,
    pub workflow: String,
    /// What each run is given, written with `case`.
    pub args: Vec<(String, Expr)>,
    /// `against brain: [care, qwen35, lfm3]`: the workflow's input `brain`
    /// takes each of these agents in turn, and the report sets them side by
    /// side.
    pub against: Option<Against>,
    pub role: String,
    pub cases: EvalCases,
    /// How many times each case is played.
    pub times: u32,
    /// What a person answers, as in a test (`answer review with approve`).
    pub answers: Vec<(String, String, Option<Expr>)>,
    /// `run closeness(answer: result, want: case.want) -> close`: a workflow of
    /// the program that says something of each run that ended done, which the
    /// scores read.
    pub measures: Vec<Measure>,
    /// Each score: its name, the condition read on `case` and `result`, its
    /// source, and what it must come to, if the eval sets that.
    pub scores: Vec<Score>,
    /// `eval "on Haiku" = desk(care)`: this eval is a template played with
    /// these values. Settled when the files of a program are put together,
    /// where it is replaced by the eval it stands for.
    pub made_of: Option<EvalUse>,
    /// In a template: `cases from emails` and `times rounds`, where the
    /// value is one of the template's inputs, given when it is played.
    pub cases_input: Option<String>,
    pub times_input: Option<String>,
    pub line: usize,
}

/// `desk(care, "evals/fresh.json")`: what an eval template is given, in
/// order or by name, as an agent is.
#[derive(Debug, Clone)]
pub struct EvalUse {
    pub template: String,
    pub args: Vec<Expr>,
    pub names: Vec<Option<String>>,
}

/// `eval desk(brain: Agent, emails: Text = "evals/threads.json") { ... }`: an
/// eval written once, with inputs, for the evals that are made of it.
#[derive(Debug, Clone)]
pub struct EvalTemplate {
    pub name: String,
    pub params: Vec<Param>,
    pub body: EvalDecl,
    pub line: usize,
}

/// `against brain: [care, qwen35]`: the input that takes an agent, and the
/// agents it takes.
#[derive(Debug, Clone)]
pub struct Against {
    pub input: String,
    pub agents: Vec<String>,
}

/// `eval live "tone" sample 10% { ... }`: a share of the runs that finish is
/// read by a judge, one criterion at a time, from their journals. Where an
/// `eval` plays the program on cases the owner chose, this scores what the
/// program really did.
#[derive(Debug, Clone)]
pub struct LiveEval {
    pub name: String,
    /// Whose runs are read: one workflow, or (empty) every run.
    pub workflow: String,
    /// The share of finished runs read, in percent: which ones is settled by
    /// the run's id and the eval's name alone.
    pub sample: f64,
    /// The agent that judges: the only model this eval calls.
    pub judge: String,
    pub criteria: Vec<LiveScore>,
    pub line: usize,
}

/// One thing a judge says yes or no to, of a run: its name, the words it is
/// asked, and the share of runs it must hold on, if the eval sets one.
#[derive(Debug, Clone)]
pub struct LiveScore {
    pub name: String,
    pub criterion: String,
    pub at_least: Option<f64>,
}

#[derive(Debug, Clone)]
pub enum EvalCases {
    /// `cases from "evals/cases.json"`: a JSON list, or one JSON value a line.
    File(String),
    /// `cases [ { ... }, { ... } ]`: written in place.
    List(Expr),
    /// `cases from run labelled(kind: "refund")`: the list a workflow of the
    /// program gives, played once before the runs.
    Run(Measure),
}

/// A workflow played on what a run gave, and the name its answer has.
#[derive(Debug, Clone)]
pub struct Measure {
    pub name: String,
    pub workflow: String,
    pub args: Vec<(String, Expr)>,
    /// Whom it is run as, where that is not whom the eval's runs are.
    pub role: Option<String>,
    pub line: usize,
}

#[derive(Debug, Clone)]
pub struct Score {
    pub name: String,
    pub cond: Expr,
    pub src: String,
    /// `at least 90%`: short of that, `leash eval` says so and exits with 1.
    pub bar: Option<Bar>,
    /// `because close.reason`: why it came to that, in words, for the report.
    pub because: Option<Expr>,
    pub line: usize,
}

/// What a score must come to: `at least 90%`, the share of the runs it holds
/// on; `at least 0.8`, what it comes to on average, where it is a number.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bar {
    pub most: bool,
    pub share: bool,
    pub n: f64,
}

impl Bar {
    pub fn met(&self, by: f64) -> bool {
        match self.most {
            true => by <= self.n + 1e-9,
            false => by + 1e-9 >= self.n,
        }
    }

    /// As it is written.
    pub fn written(&self) -> String {
        let (side, of) = (["least", "most"][usize::from(self.most)], ["", "%"]);
        format!("at {side} {}{}", self.n, of[usize::from(self.share)])
    }
}

/// How many types may stand for one another in a row.
pub const NARROWED: usize = 20;

#[derive(Debug, Clone, Default)]
pub struct File {
    /// The files it was read from, by the numbers its lines carry, as they
    /// stand from its folder.
    pub places: Vec<String>,
    /// Where the file says something of itself that is no part of its plan
    /// (`crate::marks::left_out`).
    pub aside: Vec<(usize, String, usize)>,
    /// Where a type read from a schema is looser than the schema, by the line
    /// that reads it.
    pub looser: Vec<(usize, String)>,
    /// How the values of a type go as bytes, for each that is read from an
    /// Avro schema or a `.proto`.
    pub wires: std::collections::HashMap<String, std::sync::Arc<crate::coded::Wire>>,
    /// For each task (`name@line`), the names its `reads:` lists that are
    /// files or hold some, as the types pass found them: what its model is
    /// shown.
    pub files_read: std::collections::HashMap<String, Vec<(String, Type)>>,
    /// The type of what each `let` of a workflow gives (`name@line`), as the
    /// types pass found it: what a fork that gives it another value holds
    /// that value to.
    pub lets: std::collections::HashMap<String, Type>,
    /// The agents no step names outright: values a run chooses among, as the
    /// types pass found them. A run asks for the key of the one it takes.
    pub agents_chosen: std::collections::BTreeSet<String>,
    /// The tasks whose work the program reads: `work(triage)`.
    ///
    /// And `PersonWork`, where it asks how much each person has done.
    pub asked: std::collections::BTreeSet<String>,
    /// `import "other.leash"`, relative to the importing file.
    pub imports: Vec<Import>,
    /// `use finance { invoice_paid }`: what this program, a member of a
    /// workspace, takes from another member's public interface.
    pub uses: Vec<UseMember>,
    /// What those `use`s brought in, once the workspace has been read.
    pub borrowed: Vec<Borrowed>,
    /// The `impl`s of other members found only by a call's name (in a ring of
    /// members, or of a member that does not check) and left out, since they
    /// could not cross: said where this program calls one of their methods.
    pub left_out: Vec<LeftOut>,
    /// Which method each member's code reaches (see `Scoping`).
    pub scoping: Scoping,
    /// `package support from "..." at "v1.2.0"`: as the file declares them.
    pub packages: Vec<PackageDecl>,
    /// Every package the program was read with, its own and theirs.
    pub packages_used: Vec<PackageUsed>,
    /// `let qwen = await huggingface::download("owner/name", "q4_k_m")`, at
    /// the top of a file: a model, named for the agents that run it.
    pub models: Vec<ModelDecl>,
    /// The names this file declares `public`: reachable by their path from
    /// anywhere. The rest is seen only by its own module and those below it.
    pub public: Vec<String>,
    /// Text files brought in by `import "x.md" as name`: a value like any other.
    pub texts: Vec<TextFile>,
    pub agents: Vec<AgentDecl>,
    /// `skill refunds from "skills/refunds"`.
    pub skills: Vec<Skill>,
    pub tools: Vec<Endpoint>,
    pub handler_sets: Vec<Endpoint>,
    /// Every handler name a `call` may reach, from all `handlers` blocks.
    pub handlers: Vec<String>,
    pub roles: Vec<String>,
    /// The same roles in the order the program writes them (`roles` is
    /// sorted): the first is who a run started with no `--as` is.
    pub roles_written: Vec<String>,
    pub context: Vec<String>,
    /// `use context { quota: Int }`: the types of those that have one.
    pub context_types: Vec<(String, Type, usize)>,
    pub types: Vec<TypeDecl>,
    /// The types made from a type that takes types, as they are written.
    pub applied: Applied,
    pub traits: Vec<TraitDecl>,
    pub impls: Vec<ImplDecl>,
    pub rules: Vec<RuleDecl>,
    /// `rules maison { … }`: house rules with a name, attached to agents.
    pub rule_sets: Vec<crate::house::RuleSet>,
    /// `rubric brand_voice { … }`: criteria with a name, judged one by one.
    pub rubrics: Vec<RubricDecl>,
    /// `failures patient { on fail transient { ... } }`: what is done about a
    /// failure, said once and used by name (`on fail as patient`).
    pub failures: Vec<NamedFailures>,
    /// `around call { ... }` at the top of the program: of every workflow.
    pub arounds: Vec<Around>,
    /// Those that something uses.
    pub used_failures: std::collections::BTreeSet<String>,
    /// `oauth erp { ... }`: a sign-in with a name.
    pub sign_ins: Vec<SignIn>,
    /// `tls bank { hosts: [...] cert: … key: … ca: … }` (`src/tls.rs`).
    pub tls: Vec<crate::tls::TlsDecl>,
    /// `moderation { … }`, `injection_scan { … }`: where those tools answer.
    pub screens: Vec<crate::house::Screen>,
    pub fns: Vec<FnDecl>,
    pub policy: Vec<Policy>,
    pub signals: Vec<SignalDecl>,
    /// `webhook "/github" from github key GITHUB_SECRET as robot { ... }`.
    pub webhooks: Vec<Webhook>,
    /// `events shop { url: ... send order_placed }`.
    pub events: Vec<EventsDecl>,
    /// `queue fixes: Fix by store`: work carried from one run to a later one.
    pub queues: Vec<QueueDecl>,
    /// `lock account(id: Text)`: what one run does at a time.
    pub locks: Vec<LockDecl>,
    /// `notes care { ... }`: notes kept under a name, for every workflow.
    pub shared_notes: Vec<SharedNotes>,
    /// `shift pricing cron "30 7 * * *"`: the hours a tenant may move.
    pub shifts: Vec<ShiftDecl>,
    /// `tenant Shop { name: Text  refund_limit_cents: Int = 5000 }`: what the
    /// program must know of each client business it serves.
    pub tenant: Option<TenantDecl>,
    /// `zone "Europe/Paris"`, at the top of a file: the time zone a run reads
    /// its day (`today`) in, unless its tenant's profile names one; UTC if
    /// unsaid. With the line it is written on.
    pub zone: Option<(String, usize)>,
    /// `people: staff`
    pub people: Option<People>,
    /// `program shop.orders { version: "1.4.0" ... }`: what the program says
    /// it is.
    pub program: Option<ProgramDecl>,
    /// `quota { runs 60 per hour  concurrent 3  weight 2 }`: what one tenant
    /// may use of the server, and its share among them.
    pub quota: Option<QuotaDecl>,
    /// `sandbox { root: "work"  timeout: 60s }`: where the code a model
    /// writes runs, and for how long.
    pub sandbox: Option<Sandbox>,
    /// `memory customer: Profile by customer_id { ... }`.
    pub memories: Vec<MemoryDecl>,
    /// `knowledge policies { from: "kb/*.md" }`.
    pub knowledge: Vec<KnowledgeDecl>,
    /// `session chat by ticket { window 20 turns }`.
    pub sessions: Vec<SessionDecl>,
    pub team: Option<Team>,
    /// The `rule name for set.tool { ... }` lines of the policy: how far an
    /// agent may act alone on each call, and how far the owner may move it.
    pub autonomy_rules: Vec<AutoRule>,
    /// The `policy for <agent> { ... }` blocks: what holds for one agent.
    pub agent_policies: Vec<AgentPolicy>,
    /// `mask`, `deny` and `allow` lines of the data policy, the program's
    /// and each agent's.
    pub data_lines: Vec<DataLine>,
    /// `egress allow` and `egress deny private`, the program's and each
    /// agent's.
    pub egress: Vec<EgressLine>,
    /// The `gate` lines of the policy: gates every workflow is under.
    pub policy_gates: Vec<Hook>,
    /// Where each of those gates was written.
    pub policy_gate_lines: Vec<usize>,
    pub workflows: Vec<Workflow>,
    pub tests: Vec<TestDecl>,
    pub evals: Vec<EvalDecl>,
    pub eval_templates: Vec<EvalTemplate>,
    /// The `eval live` blocks: scoring of runs after they finish.
    pub live_evals: Vec<LiveEval>,
    pub trials: Vec<Trial>,
    /// `tools.lock`, read from beside the program: for each MCP tool that was
    /// locked, the fingerprint of what its server said of it that day. None:
    /// the program has no lock file.
    pub lock: Option<std::collections::BTreeMap<String, String>>,
    /// The lock is being written: `tools verified only` does not ask for it.
    pub locking: bool,
    /// The directory the program was read from, where its lock lives: a
    /// server that has been running for a week reads the lock as it is now.
    pub root: Option<std::path::PathBuf>,
    /// Where `tools.lock` and `models.lock` are read from when that is not
    /// `root`: a program read back from the versions the engine keeps holds
    /// the locks it had, while `root` stays the directory it works in.
    pub pins: Option<std::path::PathBuf>,
    /// A fingerprint of everything declared outside workflows: agents, tools,
    /// handlers, roles, context, types and imported texts.
    pub decl: u32,
    /// The program as it was read, before the compiler's passes, kept when
    /// a task may make workflows (`new_task`, `new_workflow`): what an
    /// agent writes is compiled with it, as one more workflow of it.
    pub made_base: Option<std::sync::Arc<File>>,
    /// What the engine works out of the whole program to play it.
    pub worked: Worked,
}

/// What the engine works out of the whole program, the first time a run asks,
/// for every run of it: following text through a large program takes seconds
/// and tens of megabytes, too much for each run to do again. A copy of a
/// program starts with none of it: it may be about to be changed.
#[derive(Debug, Default)]
pub struct Worked {
    /// What each task of the program reads that came in from outside, for
    /// the engine to spotlight.
    pub spots: std::sync::OnceLock<crate::hardening::Sources>,
    /// The lines of the `isolated` loops whose losses nothing reads.
    pub unread: std::sync::OnceLock<std::collections::HashSet<usize>>,
    /// Where the compiler let untrusted text reach a tool that acts on the
    /// word of a rule: the task or step, and the tool.
    pub relied: std::sync::OnceLock<std::collections::HashSet<(usize, String)>>,
}

impl Clone for Worked {
    fn clone(&self) -> Worked {
        Worked::default()
    }
}

impl File {
    /// How the program signs in where it is no set of tools: where an
    /// `events` block sends to, and to the model of an agent.
    pub fn doors(&self) -> impl Iterator<Item = &Endpoint> + Clone {
        let events = self.events.iter().filter_map(|d| d.door.as_deref());
        events.chain(self.agents.iter().filter_map(|a| a.door.as_deref()))
    }

    pub fn doors_mut(&mut self) -> impl Iterator<Item = &mut Endpoint> {
        let events = self.events.iter_mut().filter_map(|d| d.door.as_deref_mut());
        events.chain(self.agents.iter_mut().filter_map(|a| a.door.as_deref_mut()))
    }

    /// Where a line of the program stands: `main.leash:12`.
    pub fn place(&self, line: usize) -> String {
        if line == 0 {
            return String::new();
        }
        let file = self.places.get(line / crate::FILE_SPAN);
        let file = file.or(self.places.first()).map(String::as_str);
        format!(
            "{}:{}",
            file.unwrap_or("main.leash"),
            line % crate::FILE_SPAN
        )
    }

    /// The directory the locks are read from.
    pub fn pin_root(&self) -> Option<&std::path::Path> {
        self.pins.as_deref().or(self.root.as_deref())
    }

    /// The workflow of that name, or, for a path that names a file whose
    /// workflow has the file's own name, that workflow: `workflows::desk` is
    /// `workflows::desk::desk`, on the command line and over HTTP as in a `run`.
    pub fn workflow(&self, name: &str) -> Option<&Workflow> {
        self.workflows.iter().find(|w| w.name == name).or_else(|| {
            let (_, last) = name.rsplit_once("::")?;
            let longer = format!("{name}::{last}");
            self.workflows.iter().find(|w| w.name == longer)
        })
    }
    pub fn skill(&self, name: &str) -> Option<&Skill> {
        self.skills.iter().find(|s| s.name == name)
    }
    pub fn queue(&self, name: &str) -> Option<&QueueDecl> {
        self.queues.iter().find(|q| q.name == name)
    }
    pub fn lock(&self, name: &str) -> Option<&LockDecl> {
        self.locks.iter().find(|l| l.name == name)
    }
    pub fn memory(&self, name: &str) -> Option<&MemoryDecl> {
        self.memories.iter().find(|m| m.name == name)
    }
    pub fn session(&self, name: &str) -> Option<&SessionDecl> {
        self.sessions.iter().find(|m| m.name == name)
    }
    pub fn knowledge_of(&self, name: &str) -> Option<&KnowledgeDecl> {
        self.knowledge.iter().find(|m| m.name == name)
    }
    /// Whether any workflow keeps notes or the program carries work or
    /// remembers: the run needs the board's store.
    pub fn keeps(&self) -> bool {
        !self.queues.is_empty()
            || !self.memories.is_empty()
            || !self.sessions.is_empty()
            || !self.shared_notes.is_empty()
            || self.workflows.iter().any(|w| !w.body.notes.is_empty())
    }
    /// The shared notes of that name.
    /// The type a value of the run's context is declared with.
    pub fn context_type(&self, name: &str) -> Option<&Type> {
        let one = self.context_types.iter().find(|(n, ..)| n == name);
        one.map(|(_, t, _)| t)
    }
    pub fn shared(&self, name: &str) -> Option<&SharedNotes> {
        self.shared_notes.iter().find(|s| s.name == name)
    }
    /// Whether each run has its own of this set.
    pub fn per_run(&self, set: &str) -> bool {
        self.shared(set).is_some_and(|s| s.per_run)
    }
    /// The declaration of a note a step of workflow `wf` writes: one of its
    /// own, or, with `set`, one of the shared notes of that name.
    pub fn note_decl(&self, wf: &str, set: Option<&str>, name: &str) -> Option<&NoteDecl> {
        match set {
            Some(s) => self.shared(s)?.notes.iter().find(|n| n.name == name),
            None => self
                .workflow(wf)?
                .body
                .notes
                .iter()
                .find(|n| n.name == name),
        }
    }
    pub fn signal(&self, name: &str) -> Option<&SignalDecl> {
        self.signals.iter().find(|s| s.name == name)
    }

    pub fn metric(&self, name: &str) -> Option<&Metric> {
        self.team.as_ref()?.metrics.iter().find(|m| m.name == name)
    }

    /// The workflows a signal begins, with the role each begins as.
    pub fn listeners(&self, signal: &str) -> Vec<(&Workflow, &Listen)> {
        self.workflows
            .iter()
            .flat_map(|w| w.body.listens.iter().map(move |l| (w, l)))
            .filter(|(_, l)| l.signals().any(|s| s == signal))
            .collect()
    }

    pub fn rubric(&self, name: &str) -> Option<&RubricDecl> {
        self.rubrics.iter().find(|r| r.name == name)
    }

    /// The rules that no program wrote as such: a `require` of a tool or a
    /// type, and what a request is made of.
    pub fn inner_rules(&self) -> std::collections::HashSet<&str> {
        (self.tools.iter())
            .flat_map(|e| e.apis.iter().chain(&e.contracts))
            .flat_map(|t| &t.guards)
            .chain(self.types.iter().flat_map(|t| &t.guards))
            .map(|g| g.rule.as_str())
            .chain(self.made().map(|(_, m)| m.rule.as_str()))
            .collect()
    }

    /// What each tool works out of its inputs for its request.
    pub fn made(&self) -> impl Iterator<Item = (&ApiTool, &WorkedOut)> {
        (self.tools.iter())
            .flat_map(|e| e.apis.iter().chain(&e.contracts))
            .flat_map(|t| t.made.iter().map(move |m| (t, m)))
    }

    pub fn rule(&self, name: &str) -> Option<&RuleDecl> {
        self.rules.iter().find(|r| r.name == name)
    }

    pub fn type_decl(&self, name: &str) -> Option<&TypeDecl> {
        self.types.iter().find(|t| t.name == name)
    }

    /// Whether a value of this type, or one of those in its list, map or
    /// tuple, is held to what a type of another says (`type Percent = Int { ... }`).
    pub fn narrows(&self, ty: &Type) -> bool {
        match ty {
            Type::Named(n) => self.type_decl(n).is_some_and(|d| d.held.is.is_some()),
            Type::List(i) | Type::Map(i) | Type::Optional(i) => self.narrows(i),
            Type::Tuple(parts) => parts.iter().any(|t| self.narrows(t)),
            _ => false,
        }
    }

    /// The type that a type is, where it is another held to more: `Int` for
    /// a `Percent`. What stands inside it is as it is written.
    pub fn under<'a>(&'a self, t: &'a Type) -> &'a Type {
        let mut t = t;
        for _ in 0..NARROWED {
            let Type::Named(n) = t else { return t };
            match self.type_decl(n).and_then(|d| d.held.is.as_ref()) {
                Some(is) => t = is,
                None => return t,
            }
        }
        t
    }

    /// A type as `Type::solid` gives it, seen through what narrows it.
    pub fn solid<'a>(&'a self, t: &'a Type) -> &'a Type {
        let one = self.under(t.solid());
        self.under(one.solid())
    }

    /// The same all the way in: `List<Int>` for a `List<Percent>`.
    pub fn bare(&self, t: &Type) -> Type {
        self.bare_to(t, NARROWED)
    }

    /// (One that stands for itself, which `check` refuses, has no end.)
    fn bare_to(&self, t: &Type, left: usize) -> Type {
        let Some(less) = left.checked_sub(1) else {
            return Type::Json;
        };
        let inner = |t: &Type| Box::new(self.bare_to(t, less));
        match self.under(t) {
            Type::List(i) => Type::List(inner(i)),
            Type::Map(i) => Type::Map(inner(i)),
            Type::Optional(i) => match self.bare_to(i, less) {
                one @ Type::Optional(_) => one,
                one => Type::Optional(Box::new(one)),
            },
            Type::Tuple(parts) => {
                Type::Tuple(parts.iter().map(|t| self.bare_to(t, less)).collect())
            }
            other => other.clone(),
        }
    }
    pub fn func(&self, name: &str) -> Option<&FnDecl> {
        self.fns.iter().find(|x| x.name == name)
    }
    pub fn trait_decl(&self, name: &str) -> Option<&TraitDecl> {
        self.traits.iter().find(|t| t.name == name)
    }
    /// The methods of this name, whatever type each is of.
    pub fn methods(&self, name: &str) -> Vec<&FnDecl> {
        self.fns
            .iter()
            .filter(|x| x.method.as_ref().is_some_and(|m| m.name == name))
            .collect()
    }
    /// The type a method is looked up under: the declared type a value's
    /// type was made from, or the type's own name.
    pub fn method_key(&self, t: &Type) -> Option<String> {
        match t {
            Type::Named(n) if n.is_empty() => None,
            Type::Named(n) => Some(match self.applied.get(n) {
                Some((base, _)) => base.clone(),
                None => n.clone(),
            }),
            Type::Text
            | Type::Int
            | Type::Number
            | Type::Bool
            | Type::Url
            | Type::Money
            | Type::Duration
            | Type::Secret
            | Type::Json
            | Type::Audio
            | Type::Image
            | Type::Video
            | Type::Document
            | Type::Model3D
            | Type::File => Some(crate::expr::type_name(t)),
            _ => None,
        }
    }
    /// Whether a type answers to a trait: some `impl Trait for Type`.
    pub fn answers(&self, of: &str, by_trait: &str) -> bool {
        self.impls
            .iter()
            .any(|i| i.of == of && i.by_trait.as_deref() == Some(by_trait))
    }
    /// Whether a type of the program says what a field of it is where nothing
    /// says it.
    pub fn has_defaults(&self) -> bool {
        self.types.iter().any(|t| !t.held.usual.is_empty())
    }
    /// The `enum` that has a shape of this name, and the shape.
    pub fn variant(&self, name: &str) -> Option<(&TypeDecl, &Variant)> {
        self.types
            .iter()
            .find_map(|t| t.variants.iter().find(|v| v.name == name).map(|v| (t, v)))
            // `Outcome::Sent`: the shape said with its enum before it.
            .or_else(|| {
                let (of, shape) = name.rsplit_once("::")?;
                let t = self.types.iter().find(|t| t.name == of)?;
                t.variants.iter().find(|v| v.tag() == shape).map(|v| (t, v))
            })
    }
    /// The shape a value of an `enum` says it is.
    pub fn variant_of<'f>(&'f self, decl: &'f TypeDecl, v: &Value) -> Option<&'f Variant> {
        let tag = v.get("is")?.as_str()?;
        decl.variants.iter().find(|x| x.tag() == tag)
    }
    pub fn agent(&self, name: &str) -> Option<&AgentDecl> {
        self.agents.iter().find(|a| a.name == name)
    }
    /// What a failed task does when it says nothing itself and its agent
    /// does: the agent's own `on fail`.
    pub fn agent_policy(&self, name: &str) -> Option<&[Action]> {
        self.agent(name)?
            .on_fail
            .as_ref()
            .map(|(acts, _)| acts.as_slice())
    }
    /// `search_people` -> `linkedin.search_people`.
    /// What the program says of a tool, by its short or full name: an api's
    /// tool, or an MCP tool held to a contract.
    pub fn contract(&self, name: &str) -> Option<&ApiTool> {
        let short = name.rsplit('.').next().unwrap_or(name);
        self.tools
            .iter()
            .flat_map(|e| e.apis.iter().chain(&e.contracts))
            .find(|t| t.name == short)
            // Every model task can work a figure out: `calc` is the
            // engine's, named or not.
            .or_else(|| {
                (name == "calc" || name == "leash.calc").then(crate::builtin::calc_contract)
            })
    }
    /// What the policy says of a limit on computing: `Some(Some(n))` a
    /// limit of its own, `Some(None)` no limit, `None` it says nothing and
    /// the engine's default stands.
    pub fn run_limit(&self, which: RunLimit) -> Option<Option<i64>> {
        self.policy.iter().rev().find_map(|r| match r {
            Policy::LimitRun(w, n, _) if *w == which => Some(*n),
            _ => None,
        })
    }
    /// The variable that holds the key journals are signed with, if the
    /// policy says `sign journals with`.
    pub fn signing_var(&self) -> Option<&str> {
        self.policy.iter().find_map(|r| match r {
            Policy::SignJournals(var, _) => Some(var.as_str()),
            _ => None,
        })
    }
    pub fn verified_only(&self) -> bool {
        self.policy
            .iter()
            .any(|r| matches!(r, Policy::VerifiedOnly(_)))
    }
    /// Whether what a tool answers is text someone outside wrote.
    pub fn answers_from_outside(&self, full: &str) -> bool {
        let short = full.rsplit('.').next().unwrap_or(full);
        self.contract(full).is_some_and(|c| c.untrusted)
            || self.tools.iter().any(|e| e.is_untrusted(short))
    }
    pub fn full_tool(&self, short: &str) -> Option<String> {
        // `notion.*`: every tool of the set.
        if let Some(set) = set_of_every(short) {
            let known = self.tools.iter().any(|e| e.name == set);
            return known.then(|| short.to_string());
        }
        self.tools
            .iter()
            .find(|e| e.names.iter().any(|n| n == short))
            .map(|e| format!("{}.{short}", e.name))
            .or_else(|| (short == "calc").then(|| "leash.calc".to_string()))
    }
    /// Whether the server of this tool may not have it (`optional:` in its
    /// set).
    pub fn may_lack(&self, full: &str) -> bool {
        let (set, name) = full.split_once('.').unwrap_or(("", full));
        let its = self.tools.iter().filter(|e| e.name == set);
        its.flat_map(|e| &e.optional)
            .any(|n| n == name || n == EVERY)
    }
    /// Whether a tool does a thing once, by its full or short name: `once`
    /// in its contract, or named in its set's `once:`. `Some(by)` when it
    /// does, with the input that names the thing when `by` says one.
    /// The input that names a waiting call of this tool (`pending: [tool by
    /// input]` in its set), by its full or short name.
    pub fn pending_of(&self, name: &str) -> Option<&str> {
        let short = name.rsplit('.').next().unwrap_or(name);
        let set = name.rsplit_once('.').map(|(s, _)| s);
        self.tools
            .iter()
            .filter(|e| set.is_none_or(|s| s == e.name))
            .find_map(|e| e.pending.iter().find(|(n, _)| n == short))
            .map(|(_, by)| by.as_str())
    }
    pub fn once_of(&self, name: &str) -> Option<Option<&str>> {
        if let Some(c) = self.contract(name) {
            return c.once.then_some(c.once_by.as_deref());
        }
        let short = name.rsplit('.').next().unwrap_or(name);
        let set = name.rsplit_once('.').map(|(s, _)| s);
        self.tools
            .iter()
            .filter(|e| set.is_none_or(|s| s == e.name))
            .find_map(|e| e.once_by(short))
    }
    /// The workflow a tool of the compiler's `workflow` set starts, by the
    /// tool's full name (`workflow.make_banner`) or its own.
    pub fn offered_workflow(&self, name: &str) -> Option<&Workflow> {
        let short = match name.split_once('.') {
            Some((set, short)) if set == crate::offered::SET => short,
            Some(_) => return None,
            None => name,
        };
        let e = self.tools.iter().find(|e| e.workflows)?;
        let (_, full) = e.remote.iter().find(|(n, _)| n == short)?;
        self.workflow(full)
    }
    /// Whether a call to a tool begins a program in a container: one of a set
    /// with an `image`, or `start_process`, that may start one.
    pub fn in_a_container(&self, full: &str) -> bool {
        let set = full.split('.').next().unwrap_or("");
        let boxed = |e: &&Endpoint| e.image.is_some();
        let mut sets = self.tools.iter().filter(boxed);
        match full == "leash.start_process" {
            true => sets.next().is_some(),
            false => sets.any(|e| e.name == set),
        }
    }

    pub fn is_once(&self, name: &str) -> bool {
        self.once_of(name).is_some()
    }
    /// What a set's `reads:` and `untrusted:` say of a tool with no
    /// contract, by its full or short name: (acts, untrusted).
    pub fn short_contract(&self, name: &str) -> Option<(bool, bool)> {
        let short = name.rsplit('.').next().unwrap_or(name);
        let set = name.rsplit_once('.').map(|(s, _)| s);
        self.tools
            .iter()
            .filter(|e| set.is_none_or(|s| s == e.name))
            .find_map(|e| e.short_contract(short))
    }
}

/// A model fetched from the hub, named at the top of a file.
#[derive(Debug, Clone)]
pub struct ModelDecl {
    pub name: String,
    pub repo: String,
    pub file: String,
    /// What the model does: `hub::text::...`, `hub::text_to_image(...)`.
    pub kind: crate::catalogue::Kind,
    /// A second file it needs, and how the catalogue says it is served.
    pub with: Option<String>,
    pub serve: Option<String>,
    pub line: usize,
}

impl Workflow {
    /// Why this workflow cannot be the first of a run: a task written on its
    /// own takes its agent and failure policy from the workflow that runs it,
    /// and as the first of a run (from the command line, a test, `spawn`)
    /// none does.
    pub fn not_startable(&self) -> Option<String> {
        if !self.from_task {
            return None;
        }
        let Some(Step::Task(t)) = self.body.steps.first() else {
            return None;
        };
        if t.by.is_some() && (t.on_fail.is_some() || self.by_has_policy) {
            return None;
        }
        Some(format!(
            "`{}` is a task written on its own: a workflow runs it (`run {}(...) -> x`) and gives it its agent and failure policy; to start it by itself, give it `by:` and `on fail`",
            self.name, self.name
        ))
    }
}

impl AgentDecl {
    /// An agent that Oracle's cloud runs, spoken with at its endpoint.
    pub fn hosted(&self) -> bool {
        self.provider == "remote" && self.interface.as_deref() == Some("oci")
    }

    /// Why no silence of it can be told from work, if none can: its answer
    /// does not come in pieces. (Of a `remote` agent it is each request to it,
    /// that hands the work over or asks how it stands.)
    pub fn answers_whole(&self) -> Option<String> {
        let kind = self.does?;
        Some(format!("it {}, and answers whole", kind.says()))
    }

    /// The tokens its model holds, when that is known: what the agent says
    /// (`context:`), else, for a model the engine serves, what the server is
    /// started with.
    pub fn holds(&self) -> Option<i64> {
        self.context.or_else(|| {
            if self.provider == "local" && self.does.is_none() {
                crate::serve_local::context_of(&crate::serve_local::command(self))
            } else {
                None
            }
        })
    }

    /// The model it is on here: what the variable of `model: BANK_MODEL`
    /// holds, or that name where it is not set.
    pub fn model_here(&self) -> String {
        let var = self.model_var.as_deref();
        let held = var.and_then(|v| std::env::var(v).ok());
        let held = held.filter(|m| !m.trim().is_empty());
        held.map_or_else(|| self.model.clone(), |m| m.trim().to_string())
    }

    /// This agent as it is on this machine, for one that is asked with no
    /// task of its own (it makes vectors, it writes down speech): the model
    /// and the address its variables hold.
    pub fn here(&self) -> AgentDecl {
        let mut a = self.clone();
        a.model = self.model_here();
        if let Some(var) = &self.url_var {
            a.url = std::env::var(var).ok().filter(|v| !v.trim().is_empty());
        }
        a
    }

    /// Whether it is still as it is written: one asked by something that is
    /// no run (a score, `--holes ask`), whose variables nobody has read.
    pub fn as_written(&self) -> bool {
        let model = self.model_var.as_deref();
        (self.url_var.is_some() && self.url.is_none()) || model == Some(self.model.as_str())
    }

    /// Whether the model is asked for one JSON object in words: it calls no
    /// tools its own way (`tool_calls: json`), or none at all (`tools: none`,
    /// which a variant may say of its base's model).
    pub fn answers_json(&self) -> bool {
        match self.tool_calls.as_deref() {
            Some(how) => how == "json",
            None => self.no_tools && self.provider == "openai",
        }
    }

    /// The variable that holds its key: the one it names, or else its
    /// maker's (`ANTHROPIC_API_KEY`, `OPENAI_API_KEY`), which is for the
    /// maker's own address. One that is asked anywhere else (`url:`) names
    /// its key: no other host is given one the program did not write there.
    pub fn key_var(&self) -> Option<&str> {
        let (var, home) = match self.provider.as_str() {
            "anthropic" => ("ANTHROPIC_API_KEY", "anthropic.com"),
            "openai" => ("OPENAI_API_KEY", "openai.com"),
            _ => return self.key.as_deref(),
        };
        if self.key.is_some() || self.door.is_some() {
            return self.key.as_deref();
        }
        let url = match &self.url_var {
            Some(of) => std::env::var(of).ok().or_else(|| Some(String::new())),
            // One the run says (`url: at`) is not known before.
            None => (self.url.clone()).or_else(|| {
                let said = self.given.iter().any(|(k, _)| k == "url");
                said.then(String::new)
            }),
        };
        let own = url.is_none_or(|u| {
            url::Url::parse(u.trim()).is_ok_and(|u| {
                let host = u.host_str().unwrap_or("");
                u.scheme() == "https" && (host == home || host.ends_with(&format!(".{home}")))
            })
        });
        own.then_some(var)
    }

    /// `system += "Be exact."`, `tools += [solver]`: what this one says comes
    /// after what its base does.
    fn add_to(&mut self, base: &AgentDecl) {
        let text = |a: &AgentDecl| -> Vec<Part> {
            match (&a.system_parts, &a.system_ref, &a.system) {
                (Some(p), ..) => p.clone(),
                (_, Some(n), _) => vec![Part::Expr(Expr::Var(n.clone()))],
                (_, _, Some(s)) => vec![Part::Lit(s.clone())],
                _ => vec![],
            }
        };
        fn before<T: Clone>(base: &[T], own: &mut Vec<T>, name: fn(&T) -> &str) {
            let said = |t: &T| base.iter().any(|b| name(b) == name(t));
            let more = own.drain(..).filter(|t| !said(t));
            let more: Vec<T> = more.collect();
            own.extend_from_slice(base);
            own.extend(more);
        }
        for key in std::mem::take(&mut self.adds) {
            match key.as_str() {
                "tools" => before(&base.tools, &mut self.tools, |t| t),
                "can" => before(&base.can, &mut self.can, |t| t),
                "knows" => before(&base.knows, &mut self.knows, |k| &k.source),
                _ => {
                    let (theirs, own) = (text(base), text(self));
                    if theirs.is_empty() {
                        continue;
                    }
                    let mut all = theirs;
                    all.push(Part::Lit("\n\n".into()));
                    all.extend(own);
                    (self.system, self.system_ref) = (None, None);
                    let words = all.iter().map(|p| match p {
                        Part::Lit(l) => Some(l.as_str()),
                        _ => None,
                    });
                    match words.collect::<Option<String>>() {
                        Some(all) => (self.system, self.system_parts) = (Some(all), None),
                        None => self.system_parts = Some(all),
                    }
                }
            }
        }
    }

    /// `agent qwen35 from small { model: ... }`: every setting this agent did
    /// not write is its base's. What a group of keys stands for goes
    /// together (a model's file, its source, the hub's word for what it
    /// does), so a new `model:` never keeps half of the old one.
    pub fn inherit(&mut self, base: &AgentDecl) {
        self.add_to(base);
        let writes = |s: &AgentDecl, k: &str| s.set.iter().any(|w| w == k);
        let (model, does, url, system) = (
            writes(self, "model"),
            writes(self, "does"),
            writes(self, "url"),
            writes(self, "system"),
        );
        if !writes(self, "provider") {
            self.provider = base.provider.clone();
        }
        if !model {
            self.model = base.model.clone();
            self.source = base.source.clone();
            self.model_ref = base.model_ref.clone();
            self.model_var = base.model_var.clone();
            self.with = base.with.clone();
            self.served = base.served.clone();
        }
        if !does && !model {
            self.does = base.does;
        }
        if !writes(self, "serve") {
            self.serve = base.serve.clone();
        }
        if !url {
            self.url = base.url.clone();
            self.url_var = base.url_var.clone();
        }
        // How it is let in, in whichever of the ways.
        let ways = ["key", "oauth", "basic", "digest", "aws", "oci"];
        if !ways.iter().any(|w| writes(self, w)) {
            self.key = base.key.clone();
            self.door = base.door.clone();
            if let Some(d) = &mut self.door {
                d.name = format!("agent {}", self.name);
            }
        }
        if !system {
            self.system = base.system.clone();
            self.system_parts = base.system_parts.clone();
            self.system_ref = base.system_ref.clone();
        }
        if !writes(self, "thinking") {
            self.thinking = base.thinking.clone();
        }
        if !writes(self, "tool_calls") {
            self.tool_calls = base.tool_calls.clone();
        }
        if !writes(self, "interface") {
            self.interface = base.interface.clone();
        }
        if !writes(self, "context") {
            self.context = base.context;
        }
        if !writes(self, "tools") {
            self.no_tools = base.no_tools;
            self.tools = base.tools.clone();
        }
        if !writes(self, "knows") {
            self.knows = base.knows.clone();
        }
        if !writes(self, "max_tokens") {
            self.max_tokens = base.max_tokens;
        }
        if !writes(self, "max_turns") {
            self.max_turns = base.max_turns;
        }
        if !writes(self, "long_messages") {
            self.long_messages = base.long_messages.clone();
        }
        if !writes(self, "long_answers") {
            self.long_answers = base.long_answers.clone();
        }
        if !writes(self, "long_conversation") {
            self.long_conversation = base.long_conversation.clone();
        }
        if !writes(self, "tries") {
            self.tries = base.tries;
        }
        if !writes(self, "can") {
            self.can = base.can.clone();
        }
        if !writes(self, "timeout") {
            self.timeout = base.timeout.clone();
        }
        if !writes(self, "quiet") {
            self.quiet = base.quiet.clone();
        }
        if !writes(self, "poll") {
            self.poll = base.poll.clone();
        }
        if !writes(self, "concurrent") {
            self.concurrent = base.concurrent;
        }
        if !writes(self, "rest") {
            self.rest = base.rest.clone();
        }
        if !writes(self, "voice") {
            self.voice = base.voice.clone();
        }
        if !writes(self, "size") {
            self.size = base.size.clone();
        }
        if !writes(self, "language") {
            self.language = base.language.clone();
        }
        if !writes(self, "takes") {
            self.takes = base.takes.clone();
        }
        if !writes(self, "hears") {
            self.hears = base.hears.clone();
        }
        if !writes(self, "max_file") {
            self.max_file = base.max_file;
        }
        if !writes(self, "max_turn_files") {
            self.max_turn_files = base.max_turn_files;
        }
        for k in ["temperature", "top_p", "seed", "stop"] {
            if !writes(self, k) {
                match k {
                    "temperature" => self.temperature = base.temperature,
                    "top_p" => self.top_p = base.top_p,
                    "seed" => self.seed = base.seed,
                    _ => self.stop = base.stop.clone(),
                }
            }
        }
        let ours = |all: &[(String, serde_json::Value)], k: &str| all.iter().any(|(n, _)| n == k);
        for (from, to) in [
            (&base.parameters, &mut self.parameters),
            (&base.metadata, &mut self.metadata),
        ] {
            let more = from.iter().filter(|(k, _)| !ours(to, k)).cloned();
            let more: Vec<_> = more.collect();
            to.splice(0..0, more);
        }
        for h in &base.headers {
            let same = |o: &Header| o.name.eq_ignore_ascii_case(&h.name);
            if !self.headers.iter().any(same) {
                self.headers.push(h.clone());
            }
        }
        // House rules only add: what the base holds, this agent holds too.
        let mut own = base.own_house.clone();
        own.extend(&self.own_house);
        self.own_house = own;
        let mut sets = base.rule_sets.clone();
        for s in std::mem::take(&mut self.rule_sets) {
            if !sets.iter().any(|(n, _)| n == &s.0) {
                sets.push(s);
            }
        }
        self.rule_sets = sets;
        if !writes(self, "price") {
            self.price = base.price.clone();
            self.cached_price = base.cached_price;
            self.search_price = base.search_price;
        }
        if !writes(self, "choices") {
            self.choices = base.choices.clone();
        }
        if !writes(self, "on") {
            self.on_fail = base.on_fail.clone();
        }
        // Quarantine is not lifted by starting from a quarantined agent.
        self.quarantined |= base.quarantined;
        if !writes(self, "record") {
            self.unrecorded = base.unrecorded;
        }
        if !writes(self, "spotlight") {
            self.spotlight = base.spotlight;
        }
        // Skills add up: the base's, then this agent's own. `skills: none`
        // leaves the base's behind.
        if !self.skills_none {
            let mut all = base.skills.clone();
            self.skills_inherited = all.len();
            all.extend(std::mem::take(&mut self.skills));
            self.skills = all;
        }
        // A setting given by an input is the base's when this agent wrote
        // that setting no other way.
        for (key, input) in &base.given {
            if !writes(self, key) {
                self.given.retain(|(k, _)| k != key);
                self.given.push((key.clone(), input.clone()));
            }
        }
        // The base's inputs come first, then this agent's own.
        let mut params = base.params.clone();
        self.inherited = params.len();
        params.extend(std::mem::take(&mut self.params));
        self.params = params;
        // A name written where a model, a text or a thinking level goes is
        // read as one of the base's inputs when it is one.
        let input = |name: &Option<String>| {
            name.clone()
                .filter(|n| self.params.iter().any(|p| &p.name == n))
        };
        if let Some(n) = input(&self.model_ref) {
            self.model_ref = None;
            self.given.retain(|(k, _)| k != "model");
            self.given.push(("model".into(), n));
        }
        if let Some(n) = input(&self.thinking) {
            self.thinking = None;
            self.given.retain(|(k, _)| k != "thinking");
            self.given.push(("thinking".into(), n));
        }
        if let Some(n) = input(&self.system_ref) {
            self.system_ref = None;
            self.system_parts = Some(vec![Part::Expr(Expr::Var(n))]);
        }
    }

    /// The inputs a reference must give: those with no default.
    pub fn required(&self) -> usize {
        self.params.iter().filter(|p| p.default.is_none()).count()
    }
    /// `writer(company: Text, tone: Text = "warm")`, for an error.
    pub fn signature(&self) -> String {
        let inputs: Vec<String> = self
            .params
            .iter()
            .map(|p| {
                format!(
                    "{}: {}{}",
                    p.name,
                    crate::expr::type_name(&p.ty),
                    if p.default.is_some() { " = ..." } else { "" }
                )
            })
            .collect();
        format!("{}({})", self.name, inputs.join(", "))
    }
}
