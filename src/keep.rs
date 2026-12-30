//! What a program keeps from one run to the next: notes a workflow reads at
//! its start and writes by name, and work carried in queues.
//!
//! Both live on the board (`board::Board::keep`), in a section of its own,
//! under the same lock as the team's figures. Every change is one
//! transaction on that section and is named by the run and the step that
//! makes it: a step played again after a crash finds its answer already
//! there and changes nothing. A run's journal holds what each step answered,
//! so a run played again from its journal does not reach the store at all.
//!
//! The section:
//!
//! ```text
//! { "notes":   { workflow: { name: {value, version, at, by} } },
//!   "queues":  { queue: { "next": n, "items": { id: item } } },
//!   "results": [ [key, answer], ... ] }
//! ```
//!
//! An item: `{id, seq, value, state, until, attempts, reason, taken_by,
//! created, updated, history}`. `state` is `ready`, `deferred`, `taken`,
//! `done` or `blocked`.

use crate::ast::{File, QueueDecl, TypeDecl};
use crate::parts::{part, Part};
use crate::redact::{self, Kind};
use serde_json::{json, Map, Value};

/// The most a note may hold, written as JSON.
pub const NOTE_LIMIT: usize = 64 * 1024;
/// Lines of history an item keeps: the oldest go first.
const HISTORY: usize = 40;
/// How many runs may fail on an item before it is set aside, where its
/// queue does not say.
pub const TRIES: u64 = 3;
/// The longest an item waits after a run failed on it: six hours.
const RETRY_MOST_MS: u64 = 6 * 3_600_000;
/// How many answers the store remembers having given.
const RESULTS: usize = 20_000;

/// The type of an item taken from a queue: the fields of its type, and
/// what the queue knows of it (`attempts`, `reason`). Made once the whole
/// program is read, since the type may be written anywhere.
pub fn item_types(file: &mut File) {
    let mut made = vec![];
    for q in &file.queues {
        let crate::ast::Type::Named(base) = &q.ty else {
            continue;
        };
        let Some(t) = file.types.iter().find(|t| &t.name == base) else {
            continue;
        };
        if t.fields.is_empty() || !t.variants.is_empty() || !t.choices.is_empty() {
            continue;
        }
        made.push(item_of(q, t));
    }
    // What `q.status(key)` answers, where the program carries work.
    if !file.queues.is_empty() {
        made.extend(status_types());
    }
    // What `received` holds of each signal that began a run.
    let (named, trail) = (
        crate::attributes::is_named(file),
        crate::attributes::has_trail(file),
    );
    if named {
        made.push(crate::attributes::declared(trail));
    }
    let hop = crate::attributes::HOP;
    if trail && (named || file.asked.contains(hop)) && file.type_decl(hop).is_none() {
        made.push(crate::attributes::hop_declared(file));
    }
    // What the name of shared notes reads as: a record of its notes.
    for s in &file.shared_notes {
        made.push(TypeDecl {
            held: Default::default(),
            guards: vec![],
            from: None,
            name: s.type_name(),
            params: vec![],
            origin: None,
            fields: s
                .notes
                .iter()
                .map(|n| (n.name.clone(), n.ty.clone()))
                .collect(),
            docs: vec![],
            choices: vec![],
            untrusted: s
                .notes
                .iter()
                .filter(|n| n.untrusted)
                .map(|n| n.name.clone())
                .collect(),
            labels: vec![],
            variants: vec![],
            line: s.line,
        });
    }
    // A question may be more pressing than another, with no queue about.
    let pressing = |a: &&crate::ast::AskStep| a.press.priority.is_some();
    if made.iter().all(|t| t.name != crate::ast::PRIORITY)
        && crate::memory::asks(file).iter().any(pressing)
    {
        let own = status_types().into_iter();
        made.extend(own.filter(|t| t.name == crate::ast::PRIORITY));
    }
    // Read once whichever way the program came: a type already made is not
    // made again.
    made.retain(|t| file.type_decl(&t.name).is_none());
    file.types.extend(made);
    shared_uses(file);
}

/// `Carried { state: CarriedState, by: Text, reason: Text, attempts: Int }`
/// and `CarriedState = "none" | "ready" | ...`.
fn status_types() -> Vec<TypeDecl> {
    use crate::ast::Type;
    let blank = |name: &str| TypeDecl {
        held: Default::default(),
        guards: vec![],
        from: None,
        name: name.into(),
        params: vec![],
        origin: None,
        fields: vec![],
        docs: vec![],
        choices: vec![],
        untrusted: vec![],
        labels: vec![],
        variants: vec![],
        line: 0,
    };
    let mut state = blank(crate::ast::ITEM_STATE);
    state.choices = crate::ast::ITEM_STATES
        .iter()
        .map(|s| s.to_string())
        .collect();
    let mut priority = blank(crate::ast::PRIORITY);
    priority.choices = crate::ast::PRIORITIES
        .iter()
        .map(|s| s.to_string())
        .collect();
    let mut status = blank(crate::ast::ITEM_STATUS);
    status.fields = vec![
        ("state".into(), Type::Named(crate::ast::ITEM_STATE.into())),
        ("by".into(), Type::Text),
        ("owner".into(), Type::Text),
        ("reason".into(), Type::Text),
        ("attempts".into(), Type::Int),
        ("priority".into(), Type::Named(crate::ast::PRIORITY.into())),
        ("due".into(), Type::Text),
        ("overdue".into(), Type::Bool),
        ("expires".into(), Type::Text),
        ("assignee".into(), Type::Text),
        ("responsible".into(), Type::Text),
        ("stage".into(), Type::Text),
        ("next".into(), Type::Text),
        ("reopened".into(), Type::Int),
        ("aside".into(), Type::Bool),
        ("handed_by".into(), Type::Text),
        ("accepted".into(), Type::Bool),
        ("accept_by".into(), Type::Text),
        ("done_by".into(), Type::Text),
        ("escalated".into(), Type::Bool),
        ("refused".into(), Type::Bool),
    ];
    let mut figures = blank(crate::ast::FIGURES);
    figures.fields = FIGURE_FIELDS
        .iter()
        .map(|(n, _)| (n.to_string(), Type::Int))
        .collect();
    vec![state, priority, status, figures]
}

/// Which shared notes each workflow reads or writes: the sets whose name it
/// reads as a value, or whose notes it writes, in its own steps and in the
/// workflows nested in them. A run reads those as it begins.
fn shared_uses(file: &mut File) {
    use crate::ast::{Expr, KeepOp, Step};
    let names: Vec<String> = file.shared_notes.iter().map(|s| s.name.clone()).collect();
    if names.is_empty() {
        return;
    }
    fn expr(e: &Expr, names: &[String], out: &mut Vec<String>) {
        if let Expr::Var(v) = e {
            if names.contains(v) && !out.contains(v) {
                out.push(v.clone());
            }
        }
        for (inner, bound) in e.inner() {
            if let Expr::Var(v) = inner {
                if bound.contains(v) {
                    continue;
                }
            }
            expr(inner, names, out);
        }
    }
    fn steps(list: &mut [Step], names: &[String], out: &mut Vec<String>) {
        for s in list {
            if let Step::Keep(k) = s {
                if let KeepOp::Note { set: Some(set), .. } = &k.op {
                    if !out.contains(set) {
                        out.push(set.clone());
                    }
                }
            }
            for e in s.exprs_mut() {
                expr(e, names, out);
            }
            if let Step::Workflow(inner) = s {
                for e in inner.body.exprs_mut() {
                    expr(e, names, out);
                }
                steps(&mut inner.body.steps, names, out);
            }
            for b in s.blocks_mut() {
                steps(b, names, out);
            }
        }
    }
    for w in &mut file.workflows {
        let mut out = vec![];
        for e in w.body.exprs_mut() {
            expr(e, &names, &mut out);
        }
        steps(&mut w.body.steps, &names, &mut out);
        out.sort();
        w.body.shared = out;
    }
}

/// The fields the queue adds to an item, with their types.
pub fn engine_types(q: &QueueDecl) -> Vec<(&'static str, crate::ast::Type)> {
    use crate::ast::Type;
    vec![
        ("attempts", Type::Int),
        ("reason", Type::Text),
        ("priority", Type::Named(crate::ast::PRIORITY.into())),
        ("due", Type::Text),
        ("overdue", Type::Bool),
        ("expires", Type::Text),
        ("assignee", Type::Text),
        ("responsible", Type::Text),
        ("stage", Type::Text),
        ("next", Type::Text),
        (
            "evidence",
            Type::List(Box::new(q.evidence.clone().unwrap_or(Type::Text))),
        ),
        ("reopened", Type::Int),
    ]
}

/// The type of what an `expect` reads of a queue's item beside what a run is
/// given of it, or in the place of a field of its own (`own`). None for a
/// name that says nothing more; a type of none where it depends on the item.
pub fn told_in_a_test(
    name: &str,
    own: Option<&crate::ast::Type>,
) -> Option<Option<crate::ast::Type>> {
    use crate::ast::Type;
    let ty = match name {
        // It is a text there, whatever the field is.
        "id" => own.is_none_or(|t| *t == Type::Text).then_some(Type::Text),
        "state" | "handed_by" => Some(Type::Text),
        "accepted" | "escalated" | "refused" => Some(Type::Bool),
        "history" => Some(Type::List(Box::new(Type::Text))),
        "by" | "failed" | "aside" if own.is_some() => return None,
        "by" => Some(Type::Text),
        "failed" => Some(Type::Int),
        "aside" => Some(Type::Bool),
        _ => return None,
    };
    Some(ty)
}

fn item_of(q: &QueueDecl, t: &TypeDecl) -> TypeDecl {
    let mut fields = t.fields.clone();
    for (name, ty) in engine_types(q) {
        if !fields.iter().any(|(n, _)| n == name) {
            fields.push((name.to_string(), ty));
        }
    }
    TypeDecl {
        held: crate::ast::Held {
            defaults: t.held.defaults.clone(),
            ..Default::default()
        },
        guards: vec![],
        from: None,
        name: q.item_type(),
        params: vec![],
        origin: None,
        fields,
        docs: t.docs.clone(),
        choices: vec![],
        untrusted: t.untrusted.clone(),
        labels: t.labels.clone(),
        variants: vec![],
        line: q.line,
    }
}

/// What identifies an item: the field the queue says, as a text.
pub fn identity(item: &Value, by: &str) -> Result<String, String> {
    match item.get(by) {
        Some(Value::String(s)) if !s.is_empty() => Ok(s.clone()),
        Some(Value::Number(n)) => Ok(n.to_string()),
        Some(other) => Err(format!(
            "its `{by}` is {other}, which cannot name an item (a text or a number does)"
        )),
        None => Err(format!("it has no `{by}`, which names an item")),
    }
}

/// How a moment reads in a message.
pub fn show(ms: u64) -> String {
    use chrono::TimeZone;
    chrono::Utc
        .timestamp_millis_opt(ms as i64)
        .single()
        .map(|t| t.format("%Y-%m-%d %H:%M:%SZ").to_string())
        .unwrap_or_else(|| ms.to_string())
}

/// A date or a moment, written as a text, in milliseconds. One that says no
/// offset (a date is its first moment) is read in `zone`, the run's own, as
/// `today` is; UTC when it has none.
pub fn moment(text: &str, zone: Option<&str>) -> Option<u64> {
    use chrono::{LocalResult, NaiveDate, NaiveDateTime, TimeZone};
    let t = text.trim();
    let tz = zone
        .and_then(|z| z.parse::<chrono_tz::Tz>().ok())
        .unwrap_or(chrono_tz::Tz::UTC);
    let utc = |n: NaiveDateTime| match tz.from_local_datetime(&n) {
        LocalResult::Single(t) | LocalResult::Ambiguous(t, _) => t.timestamp_millis(),
        // The clocks jump over it: the moment they come out at.
        LocalResult::None => tz
            .from_local_datetime(&(n - chrono::Duration::hours(3)))
            .earliest()
            .map_or(0, |t| (t + chrono::Duration::hours(3)).timestamp_millis()),
    };
    let ms = if let Ok(d) = NaiveDate::parse_from_str(t, "%Y-%m-%d") {
        utc(d.and_hms_opt(0, 0, 0)?)
    } else if let Ok(d) = chrono::DateTime::parse_from_rfc3339(t) {
        d.timestamp_millis()
    } else if let Ok(d) = NaiveDateTime::parse_from_str(t, "%Y-%m-%dT%H:%M:%S") {
        utc(d)
    } else {
        return None;
    };
    // One before 1970 is long past, and nothing more.
    Some(u64::try_from(ms).unwrap_or(0))
}

/// One change to what is kept, or one question of it.
#[derive(Debug, Clone)]
pub enum Op {
    /// The notes of a workflow: `{name: {value, version}}`. Changes nothing.
    Notes {
        workflow: String,
    },
    /// The names notes are kept under, for a workflow that is `one per`
    /// something: one for each (`account("ana")`).
    Holders {
        workflow: String,
    },
    /// `note name = value` (or `+=`). `expect` is the version of the note
    /// the run last saw; `None` (`anyway`) writes over whatever is there.
    /// `start` is what the note is before anyone has written it.
    Write {
        workflow: String,
        name: String,
        value: Value,
        add: bool,
        expect: Option<u64>,
        start: Value,
        /// The answer says what stood there before (`was`).
        was: bool,
        run: String,
    },
    /// The items of a queue, in the order they were first carried.
    Items {
        queue: String,
    },
    /// `add` and `defer`. `until` is `null`, `{"at": ms}` or `{"rule":
    /// name, "args": [...]}`.
    Put {
        queue: String,
        id: String,
        value: Value,
        until: Value,
        reason: String,
        run: String,
        /// The workflow of the run, or `a person`: who the item was last
        /// handled by, which `q.status(key)` tells.
        by: String,
        /// What the item is as work, where the step says it: `{priority,
        /// due (ms), assignee, stage, next, evidence, comment}`.
        work: Value,
        /// `replacing`: found again while it is open, the item is what is
        /// said now, not what it was.
        replacing: bool,
    },
    /// What a run takes: these items, if they are still as the run saw
    /// them (`(id, until)`), the first `limit` of them.
    Take {
        queue: String,
        ids: Vec<(String, Value)>,
        limit: Option<usize>,
        /// `at most 3 taken`: how many may be held at once, all runs together.
        wip: Option<usize>,
        run: String,
        by: String,
        /// The queue's owner, responsible for an item nobody is assigned;
        /// and the fields the item's type declares itself.
        owner: String,
        own: Vec<String>,
    },
    Close {
        queue: String,
        id: String,
        done: bool,
        reason: String,
        run: String,
        by: String,
        work: Value,
        /// `anyway`: though somebody has it in hand.
        anyway: bool,
    },
    /// `mark q f ...`: what an item is as work, changed; it is not taken.
    Mark {
        queue: String,
        id: String,
        work: Value,
        run: String,
        by: String,
    },
    /// `hand [from] f to queue within ... done within ... else notify ...`.
    Hand {
        from: Option<String>,
        queue: String,
        id: String,
        value: Value,
        reason: String,
        run: String,
        by: String,
        /// `{"accept_by": ms|null, "done_by": ms|null, "notify": role|null,
        /// "message": text}`.
        terms: Value,
        work: Value,
    },
    /// `refuse q f "why"`: an item handed in goes back where it came from.
    Refuse {
        queue: String,
        id: String,
        reason: String,
        run: String,
        by: String,
    },
    /// The times of handoffs that have passed: each escalates, once.
    Escalate,
    /// When the next of those times comes, or none.
    Terms,
    /// The signals that times which passed are to say, and have not said.
    Unsaid,
    /// This one of them has been said.
    Said {
        queue: String,
        id: String,
        signal: String,
    },
    /// The work figures of a queue, from its items' history.
    Figures {
        queue: String,
    },
    /// What state the item of that id is in, without taking it: `{state,
    /// by, reason, attempts}`, `none` for an item the queue does not hold.
    Status {
        queue: String,
        id: String,
    },
    /// A run is over: what it still holds is let go. `idle`: it ended well
    /// and closed none of it, which is counted (`let_go`): a run that always
    /// ends so does not begin another without end.
    Release {
        run: String,
        why: String,
        idle: bool,
        /// Another run goes on in its place: what that one goes on with is
        /// its own from here, and was nobody's in between.
        to: Option<Box<crate::host::Next>>,
    },
    /// A run failed on these items, or on all it holds (`None`): each waits
    /// before it is ready again, longer each time (`wait` is the first), and
    /// is set aside once it has failed as often as its queue allows.
    Failed {
        run: String,
        items: Option<Vec<(String, String)>>,
        why: String,
        wait: u64,
        tries: Vec<(String, u64)>,
    },
    /// What a run took for steps that are given up on, while it goes on:
    /// ready again at once, where it still has it.
    HandBack {
        run: String,
        items: Vec<(String, String)>,
        why: String,
        /// Taken and not closed, though nothing failed (`let_go`).
        idle: bool,
    },
    /// What a person does with a note or an item (`leash notes`, `leash
    /// carried`, and the server's routes).
    NoteSet {
        workflow: String,
        name: String,
        value: Value,
    },
    /// A write of a run, put back (`undo`): what it added is taken out again;
    /// what it wrote over (`was`) stands there again, if nobody wrote it since.
    NoteBack {
        workflow: String,
        name: String,
        wrote: Value,
        add: bool,
        was: Value,
        run: String,
    },
    /// An item a run added is taken out of its queue again, if nobody has done
    /// anything with it since.
    ItemBack {
        queue: String,
        id: String,
        run: String,
        /// The run that added it, where this one goes on in its place.
        by: String,
    },
    NoteClear {
        workflow: String,
        name: Option<String>,
    },
    /// `who`: the name whoever does it gave, `a person` without one.
    ItemRelease {
        queue: String,
        id: String,
        who: String,
    },
    ItemReady {
        queue: String,
        id: String,
        who: String,
    },
    ItemClose {
        queue: String,
        id: String,
        done: bool,
        reason: String,
        who: String,
    },
    /// What one of the people a queue is `for` does with an item of it.
    Person(crate::people::OnItem),
    ItemDrop {
        queue: String,
        id: String,
    },
    /// An item as a test says an earlier run left it: put as it is.
    Load {
        queue: String,
        item: Value,
    },
    /// `keep notes`, `keep carried` and `redact`, carried out; and what each
    /// memory and session says of how long it is kept.
    Sweep {
        notes_after: Option<u64>,
        carried_after: Option<u64>,
        redact: Vec<(Vec<Kind>, u64)>,
        memory: Vec<crate::memory::Rule>,
    },
    /// `let who = in_turn(team)`: which of these the step `of` gave longest
    /// ago, or never; it is the last to be given again.
    Turn {
        of: String,
        among: Vec<String>,
    },
    /// What a program remembers of each subject (`memory.rs`).
    Memory(crate::memory::Mop),
    /// The locks runs hold (`lock.rs`).
    Lock(crate::lock::Lop),
    /// How much each person has open, and has done (`staff.rs`).
    Staff(crate::staff::Sop),
    /// Who is away, and who stands in for them (`away.rs`).
    Away(crate::away::Aop),
    /// The agents that are left alone for a while (`rest.rs`).
    Rest(crate::rest::Rop),
    /// `together { ... }`: all of them, or none. Answers what each did, by
    /// its key.
    Whole(Vec<One>),
    /// What was answered to the operation of this key; null if none was.
    Did {
        key: String,
    },
}

/// One of several operations that are carried out together.
#[derive(Debug, Clone)]
pub struct One {
    pub key: String,
    /// The step, as a message names it.
    pub label: String,
    pub op: Op,
}

/// How many of those a step gave in turn are remembered, at least.
const TURNS: usize = 5000;

impl Op {
    fn changes(&self) -> bool {
        match self {
            Op::Memory(m) => m.changes(),
            Op::Lock(l) => l.changes(),
            Op::Staff(s) => s.changes(),
            Op::Away(a) => !matches!(a, crate::away::Aop::All),
            Op::Rest(r) => r.changes(),
            Op::Notes { .. }
            | Op::Holders { .. }
            | Op::Items { .. }
            | Op::Terms
            | Op::Unsaid
            | Op::Did { .. }
            | Op::Status { .. }
            | Op::Figures { .. } => false,
            _ => true,
        }
    }
}

impl Op {
    /// Whether a run may stand parked until what this changes is as it says
    /// (`wait until`): the notes and the queues. What a server does of its
    /// own accord at each sweep, it looks at then.
    pub fn is_news(&self) -> bool {
        let swept = matches!(self, Op::Sweep { .. } | Op::Escalate | Op::Said { .. });
        self.changes()
            && !swept
            && !matches!(
                self,
                Op::Memory(_) | Op::Lock(_) | Op::Staff(_) | Op::Rest(_)
            )
    }

    /// What it answers and changes, where a look tells (`Board::keep_by`).
    pub fn glance(
        &self,
        doc: &Value,
        rows: &crate::rows::Rows,
        now: u64,
    ) -> Option<crate::board::Glance> {
        match self {
            Op::Lock(l) => crate::lock::glance(doc, rows, l, now),
            _ => None,
        }
    }

    /// What the operation reads and changes of the section as it stands, so
    /// that one subject among many thousands costs what one subject does
    /// (`Board::keep_at`); none for an operation on all of it.
    pub fn parts(&self, key: &str, doc: &Value) -> Option<Vec<Part>> {
        let item = |q: &str, id: &str| {
            // With the queue's count: a queue begun is one that has it.
            vec![
                part(&["queues", q, "next"]),
                part(&["queues", q, "items", id]),
            ]
        };
        // The items of every queue of which this holds.
        let such = |hold: &dyn Fn(&str, &Value) -> bool| -> Vec<Part> {
            let mut out = vec![];
            for (q, all) in doc["queues"].as_object().into_iter().flatten() {
                for (id, it) in all["items"].as_object().into_iter().flatten() {
                    if hold(q, it) {
                        out.extend(item(q, id));
                    }
                }
            }
            out
        };
        let held = |run: &str| such(&|_, it| it["state"] == "taken" && it["taken_by"] == run);
        let mut parts = match self {
            Op::Notes { workflow }
            | Op::Write { workflow, .. }
            | Op::NoteSet { workflow, .. }
            | Op::NoteBack { workflow, .. }
            | Op::NoteClear { workflow, .. } => vec![part(&["notes", workflow])],
            Op::Holders { workflow } => {
                let of = format!("{workflow}(");
                let all = doc["notes"].as_object().into_iter().flatten();
                all.filter(|(h, _)| h.starts_with(&of))
                    .map(|(h, _)| part(&["notes", h]))
                    .collect()
            }
            Op::Items { queue } | Op::Figures { queue } => vec![part(&["queues", queue])],
            Op::Put { queue, id, .. }
            | Op::Close { queue, id, .. }
            | Op::Mark { queue, id, .. }
            | Op::Status { queue, id }
            | Op::ItemRelease { queue, id, .. }
            | Op::ItemReady { queue, id, .. }
            | Op::ItemClose { queue, id, .. }
            | Op::ItemBack { queue, id, .. }
            | Op::ItemDrop { queue, id } => item(queue, id),
            Op::Load { queue, item: it } => item(queue, it["id"].as_str().unwrap_or("")),
            Op::Hand {
                from, queue, id, ..
            } => {
                let mut both = item(queue, id);
                both.extend(from.iter().flat_map(|q| item(q, id)));
                both
            }
            Op::Refuse { queue, id, .. } => {
                let mut both = item(queue, id);
                let it = &doc["queues"][queue]["items"][id];
                // Back where it came from.
                both.extend(
                    it["handoff"]["from"]
                        .as_str()
                        .iter()
                        .flat_map(|q| item(q, id)),
                );
                both
            }
            Op::Take {
                queue, ids, wip, ..
            } => {
                let mut all: Vec<Part> = ids.iter().flat_map(|(id, _)| item(queue, id)).collect();
                all.push(part(&["queues", queue, "next"]));
                if wip.is_some() {
                    all.extend(such(&|q, it| q == queue && it["state"] == "taken"));
                }
                all
            }
            Op::Person(p) => {
                let mut all = item(&p.queue, &p.id);
                all.push(part(&["people", "away"]));
                if p.wip.is_some() {
                    all.extend(such(&|q, it| *q == p.queue && it["state"] == "taken"));
                }
                if p.counted {
                    let who = p.who.trim().to_lowercase();
                    all.push(part(&["people", "by", &who]));
                }
                all
            }
            Op::Escalate | Op::Terms => {
                let lapses = |it: &Value| {
                    it["person"]["lasts"].is_u64() || it["expires"].is_u64() && !closed(it)
                };
                let mut all = such(&|_, it| {
                    it["handoff"].is_object() || it["late"].is_object() || lapses(it)
                });
                // The queue that takes what has expired in another.
                for q in doc["queues"]
                    .as_object()
                    .into_iter()
                    .flat_map(|q| q.values())
                {
                    for (id, it) in q["items"].as_object().into_iter().flatten() {
                        let to = it["gone"]["to"].as_str().filter(|_| !closed(it));
                        all.extend(to.into_iter().flat_map(|to| item(to, id)));
                    }
                }
                all
            }
            Op::Unsaid => such(&|_, it| it["unsaid"].is_array()),
            Op::Whole(all) => {
                let mut every = vec![];
                for one in all {
                    every.extend(one.op.parts("", doc)?);
                }
                every
            }
            Op::Did { key } => vec![part(&["results", key])],
            Op::Said { queue, id, .. } => item(queue, id),
            Op::Failed { run, .. } => held(run),
            Op::HandBack { items, .. } => items.iter().flat_map(|(q, id)| item(q, id)).collect(),
            Op::Release { run, to, .. } => {
                let mut all = held(run);
                // Most runs that end hold and wait for no lock.
                let goes_on = to.as_ref().is_some_and(|next| !next.holds.is_empty());
                if goes_on || crate::lock::has_some(&doc["locks"], run) {
                    all.push(part(&["locks"]));
                }
                all
            }
            Op::Memory(m) => m.parts(),
            Op::Turn { of, .. } => vec![part(&["turns", of])],
            Op::Lock(_) => vec![part(&["locks"])],
            Op::Away(_) => vec![part(&["people", "away"])],
            Op::Rest(r) => vec![part(&["rests", r.agent()])],
            Op::Staff(s) => {
                let below = |p: &Vec<String>| {
                    let p: Vec<&str> = p.iter().map(String::as_str).collect();
                    part(&p)
                };
                let mut all = match s.counts_items() {
                    true => such(&|_, it| it["state"] == "taken"),
                    false => vec![],
                };
                all.extend(crate::staff::parts(s).iter().map(below));
                all
            }
            Op::Sweep { .. } => return None,
        };
        if self.changes() && !key.is_empty() {
            parts.push(part(&["results", key]));
        }
        Some(parts)
    }

    /// Whether something was taken away for good, given what the operation
    /// answered: it is not to stay in what a board keeps of its changes.
    pub fn erases(&self, out: &Value) -> bool {
        match self {
            Op::NoteClear { .. } | Op::ItemDrop { .. } => true,
            Op::Memory(m) => matches!(m, crate::memory::Mop::Erase { .. }),
            Op::Sweep { .. } => out["dropped"] != 0 || out["scrubbed"] != 0,
            _ => false,
        }
    }

    /// The memory something was taken out of for good, or all of them
    /// (`Some(None)`).
    pub fn forgets(&self, out: &Value) -> Option<Option<&str>> {
        match self {
            Op::Memory(crate::memory::Mop::Erase { memory, .. }) => Some(Some(memory)),
            Op::Sweep { .. } if out["memories"] != 0 => Some(None),
            _ => None,
        }
    }
}

fn section(doc: &mut Value) -> &mut Map<String, Value> {
    if !doc.is_object() {
        *doc = json!({});
    }
    let m = doc.as_object_mut().unwrap();
    for k in ["notes", "queues", "memory"] {
        m.entry(k).or_insert_with(|| json!({}));
    }
    m.entry("results").or_insert_with(|| json!([]));
    m
}

/// Carries `op` out on the section. `key` names the step that asks: the same
/// key twice answers what it answered the first time and changes nothing.
pub fn apply(doc: &mut Value, key: &str, op: &Op, now: u64) -> Result<Value, String> {
    // What only asks leaves the section as it found it.
    if !op.changes() {
        let mut copy = match op.parts(key, doc) {
            Some(parts) => crate::parts::taken(doc, &parts),
            None => doc.clone(),
        };
        return run(section(&mut copy), op, now);
    }
    let m = section(doc);
    if !key.is_empty() {
        if let Some(done) = m["results"]
            .as_array()
            .and_then(|r| r.iter().find(|p| p[0] == key))
        {
            if done[1]["as_now"] == true {
                if let Op::Write { workflow, name, .. } = op {
                    let now = &m["notes"][workflow][name];
                    return Ok(json!({"value": now["value"], "version": now["version"]}));
                }
            }
            return Ok(done[1].clone());
        }
    }
    let out = run(m, op, now)?;
    if !key.is_empty() {
        // A list that is added to is not kept whole again for each addition:
        // whoever asks a second time is told how it stands then.
        let long = |v: &Value| v.as_array().is_some_and(|a| a.len() > 32);
        let grows = matches!(op, Op::Write { add: true, .. }) && long(&out["value"]);
        let answer = match grows {
            true => json!({"as_now": true}),
            false => out.clone(),
        };
        let r = m["results"].as_array_mut().unwrap();
        r.push(json!([key, answer]));
        if r.len() > RESULTS {
            let extra = r.len() - RESULTS;
            r.drain(..extra);
        }
    }
    Ok(out)
}

pub(crate) fn items<'a>(m: &'a mut Map<String, Value>, queue: &str) -> &'a mut Map<String, Value> {
    let q = m["queues"]
        .as_object_mut()
        .unwrap()
        .entry(queue)
        .or_insert_with(|| json!({"next": 1, "items": {}}));
    let q = q.as_object_mut().unwrap();
    let its = q.entry("items").or_insert_with(|| json!({}));
    its.as_object_mut().unwrap()
}

fn next_seq(m: &mut Map<String, Value>, queue: &str) -> u64 {
    let _ = items(m, queue);
    let q = &mut m["queues"][queue];
    let n = q["next"].as_u64().unwrap_or(1);
    q["next"] = json!(n + 1);
    n
}

pub(crate) fn log(item: &mut Value, now: u64, run: &str, event: &str, reason: &str) {
    if !reason.is_empty() {
        item["reason"] = json!(reason);
    }
    item["updated"] = json!(now);
    let h = item["history"].as_array_mut().unwrap();
    h.push(json!({"at": now, "run": run, "event": event, "reason": reason}));
    if h.len() > HISTORY {
        let extra = h.len() - HISTORY;
        h.drain(..extra);
    }
}

/// What the queue adds to an item, beside its own fields: how many times it
/// was taken and why last, and what it is as work.
pub const ENGINE_FIELDS: [&str; 12] = [
    "attempts",
    "reason",
    "priority",
    "due",
    "overdue",
    "expires",
    "assignee",
    "responsible",
    "stage",
    "next",
    "evidence",
    "reopened",
];

/// A moment to the millisecond: `2026-12-20T09:00:00.250Z`.
pub fn stamp_ms(ms: u64) -> String {
    use chrono::TimeZone;
    chrono::Utc
        .timestamp_millis_opt(ms as i64)
        .single()
        .map(|t| t.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string())
        .unwrap_or_default()
}

/// A moment as a program reads it: `2026-12-20T09:00:00Z`.
pub fn stamp(ms: u64) -> String {
    use chrono::TimeZone;
    chrono::Utc
        .timestamp_millis_opt(ms as i64)
        .single()
        .map(|t| t.format("%Y-%m-%dT%H:%M:%SZ").to_string())
        .unwrap_or_default()
}

/// Whether an item nobody holds is past the moment it was for anybody: it is
/// closed at the next look, and taken by nobody before.
pub(crate) fn expired(item: &Value, now: u64) -> bool {
    let free = matches!(item["state"].as_str(), Some("ready" | "deferred"));
    free && item["expires"].as_u64().is_some_and(|at| at <= now)
}

/// Whether an open item is past its due moment.
pub fn overdue(item: &Value, now: u64) -> bool {
    !closed(item) && item["due"].as_u64().is_some_and(|d| d <= now)
}

/// What a run is given of an item: its fields, and what the queue knows of
/// it (`own` are the fields its type declares itself, which the queue does
/// not write over). `owner` is the queue's owner, responsible when nobody is
/// assigned.
pub fn view_as(item: &Value, now: u64, owner: &str, own: &[String]) -> Value {
    let mut v = item["value"].clone();
    if let Some(o) = v.as_object_mut() {
        let assignee = item["assignee"].as_str().unwrap_or("").to_string();
        let fields = [
            ("attempts", item["attempts"].clone()),
            ("reason", item["reason"].clone()),
            (
                "priority",
                json!(item["priority"].as_str().unwrap_or("normal")),
            ),
            (
                "due",
                json!(item["due"].as_u64().map(stamp).unwrap_or_default()),
            ),
            ("overdue", json!(overdue(item, now))),
            (
                "expires",
                json!(item["expires"].as_u64().map(stamp).unwrap_or_default()),
            ),
            (
                "responsible",
                json!(if assignee.is_empty() {
                    owner.to_string()
                } else {
                    assignee.clone()
                }),
            ),
            ("assignee", json!(assignee)),
            ("stage", json!(item["stage"].as_str().unwrap_or(""))),
            ("next", json!(item["next"].as_str().unwrap_or(""))),
            (
                "evidence",
                item.get("evidence")
                    .filter(|e| e.is_array())
                    .cloned()
                    .unwrap_or_else(|| json!([])),
            ),
            ("reopened", json!(item["reopened"].as_u64().unwrap_or(0))),
        ];
        for (k, val) in fields {
            if !own.iter().any(|f| f == k) {
                o.insert(k.into(), val);
            }
        }
    }
    v
}

/// What a run is given of an item, where nothing else is known.
pub fn view(item: &Value) -> Value {
    view_as(item, 0, "", &[])
}

/// Whether an item is held by nobody but this run, which is to do something
/// with it: neither is it another's, nor was it taken from this one.
fn its_own(it: &Value, queue: &str, run: &str, what: &str) -> Result<(), String> {
    if it["state"] == "taken" && it["taken_by"] != run {
        return Err(format!(
            "item `{}` of `{queue}` is held by {}: it is not this run's to {what}",
            it["id"].as_str().unwrap_or(""),
            match it["person"].is_object() {
                true => it["taken_by"].as_str().unwrap_or("").to_string(),
                false => format!("another run ({})", it["taken_by"].as_str().unwrap_or("")),
            }
        ));
    }
    its_still(it, queue, run, what)
}

fn its_still(it: &Value, queue: &str, run: &str, what: &str) -> Result<(), String> {
    let mut gone = it["let_go_of"].as_array().into_iter().flatten();
    match gone.find(|x| x["run"] == run) {
        Some(x) => Err(format!(
            "item `{}` of `{queue}` was taken from this run ({}, {}): it is no longer its to {what}",
            it["id"].as_str().unwrap_or(""),
            x["who"].as_str().unwrap_or(""),
            x["at"].as_u64().map(stamp).unwrap_or_default(),
        )),
        None => Ok(()),
    }
}

/// Somebody takes an item from whoever holds it, who is not to go on with it.
pub(crate) fn taken_away(it: &mut Value, who: &str, now: u64) {
    let held = it["taken_by"].as_str().map(String::from);
    let person = it.as_object_mut().unwrap().remove("person");
    if let (Some(run), None) = (held, person) {
        if !it["let_go_of"].is_array() {
            it["let_go_of"] = json!([]);
        }
        let l = it["let_go_of"].as_array_mut().unwrap();
        l.push(json!({"run": run, "who": who, "at": now}));
    }
}

/// An item has been closed: the signal it was to say then is said.
pub(crate) fn now_closed(it: &mut Value, queue: &str, now: u64) {
    let o = it.as_object_mut().unwrap();
    o.remove("person");
    o.remove("not_before");
    o.remove("draft");
    if let Some(s) = o.remove("then").filter(Value::is_object) {
        say_later(it, queue, "closed", now, &s);
    }
}

/// Whether an item counts as in hand: taken, and not laid aside by whoever
/// has it.
pub(crate) fn at_work(i: &Value) -> bool {
    i["state"] == "taken" && !i["person"]["suspended"].is_u64()
}

/// A signal to say for an item, kept with it until a server has said it.
fn say_later(it: &mut Value, queue: &str, why: &str, at: u64, signal: &Value) {
    if !it["unsaid"].is_array() {
        it["unsaid"] = json!([]);
    }
    let key = json!([queue, it["id"], why, at]).to_string();
    let key = &crate::seen::sha256(key.as_bytes())[..16];
    let kind = if why == "closed" { why } else { "late" };
    let id = format!("{kind}-{key}");
    let mut unsaid =
        json!({"signal": signal["name"], "value": signal["value"], "id": id, kind: why});
    if let Some(t) = it["trail"].as_array() {
        let (name, item) = (signal["name"].as_str().unwrap_or(""), &it["id"]);
        let own = crate::attributes::hop(
            name,
            &id,
            "the engine",
            None,
            at,
            std::slice::from_ref(item),
        );
        unsaid["trail"] = json!(crate::attributes::on_to(t.clone(), own, &[]));
    }
    it["unsaid"].as_array_mut().unwrap().push(unsaid);
}

/// What the queue says of every item that is carried to it, whoever carries
/// it: how long it is for anybody, and where it goes then.
pub(crate) fn as_the_queue_says(q: &crate::ast::QueueDecl, work: &mut Value) {
    let Some((long, to)) = &q.expires else { return };
    if !work.is_object() {
        *work = json!({});
    }
    work["lasts"] = json!(crate::expr::duration_ms(long).unwrap_or(0).max(0));
    if let Some(to) = to {
        if !work["gone"].is_object() {
            work["gone"] = json!({});
        }
        work["gone"]["to"] = json!(to);
    }
}

/// Sets what a step says of an item as work; a comment and evidence are
/// added, the rest replaced.
pub(crate) fn set_work(item: &mut Value, work: &Value, now: u64, run: &str) {
    let Some(w) = work.as_object() else { return };
    // What its queue says of every item, where the step says nothing and none
    // stands on it.
    let of_queue = w.get("lasts").and_then(Value::as_u64);
    if let Some(ms) = of_queue.filter(|_| item["expires"].is_null() && !w.contains_key("expires")) {
        item["expires"] = json!(now.saturating_add(ms));
    }
    if let Some(gone) = w.get("gone") {
        item["gone"] = gone.clone();
    }
    for k in ["priority", "due", "expires", "assignee", "stage", "next"] {
        if let Some(v) = w.get(k) {
            item[k] = v.clone();
        }
    }
    // Another time to be done by: what is to happen when it passes stands
    // for that one, until something else is said.
    if let Some(late) = w.get("late") {
        item["late"] = late.clone();
    } else if w.contains_key("due") && item["late"].is_object() {
        item["late"]["said"] = json!(false);
    }
    if let Some(then) = w.get("then") {
        item["then"] = then.clone();
    }
    if let Some(t) = w.get("trail") {
        item["trail"] = t.clone();
    }
    if let Some(e) = w.get("evidence") {
        if !item["evidence"].is_array() {
            item["evidence"] = json!([]);
        }
        item["evidence"].as_array_mut().unwrap().push(e.clone());
        history(item, now, run, "evidence", &crate::expr::text(e));
    }
    if let Some(c) = w.get("comment").and_then(|c| c.as_str()) {
        history(item, now, run, "comment", c);
    }
}

/// A line of an item's history that does not change why it last moved.
pub(crate) fn history(item: &mut Value, now: u64, run: &str, event: &str, reason: &str) {
    if !item["history"].is_array() {
        item["history"] = json!([]);
    }
    let h = item["history"].as_array_mut().unwrap();
    h.push(json!({"at": now, "run": run, "event": event, "reason": reason}));
    if h.len() > HISTORY {
        let extra = h.len() - HISTORY;
        h.drain(..extra);
    }
}

/// Whether a time that stands on it has passed, and has said so.
pub fn has_escalated(item: &Value) -> bool {
    let handed = item["handoff"]["escalated"].as_array();
    handed.is_some_and(|e| !e.is_empty()) || item["late"]["said"] == true
}

/// Where a handoff stands, for the one who handed it: in `q.status`.
fn handoff_status(item: &Value) -> Value {
    let h = &item["handoff"];
    let at = |k: &str| h[k].as_u64().map(stamp).unwrap_or_default();
    json!({
        "handed_by": h["by"].as_str().unwrap_or(""),
        "accepted": h["accepted_at"].is_u64(),
        "accept_by": at("accept_by"),
        "done_by": at("done_by"),
        "escalated": has_escalated(item),
        "refused": h["refused"].is_object(),
    })
}

/// The work figures of a queue's items: how many in each state, overdue,
/// reopened, escalated, and the mean minutes to take, to close and to
/// accept a handoff, from their history.
pub fn figures(items: &[Value], now: u64) -> Value {
    let count = |st: &str| items.iter().filter(|i| i["state"] == st).count();
    let (ready, deferred, taken, done, blocked) = (
        count("ready"),
        count("deferred"),
        count("taken"),
        count("done"),
        count("blocked"),
    );
    let aside = items.iter().filter(|i| is_aside(i)).count();
    let of = |p: &str| {
        let is = |i: &&Value| i["priority"].as_str().unwrap_or("normal") == p;
        let ready = items.iter().filter(|i| i["state"] == "ready");
        ready.filter(is).count()
    };
    let (mut take, mut close, mut accept) = (vec![], vec![], vec![]);
    let (mut reopened, mut escalated, mut handed) = (0u64, 0u64, 0u64);
    for it in items {
        reopened += it["reopened"].as_u64().unwrap_or(0);
        escalated += u64::from(it["late"]["said"] == true);
        if let Some(h) = it["handoff"].as_object() {
            handed += 1;
            escalated += h
                .get("escalated")
                .and_then(|e| e.as_array())
                .map_or(0, |e| e.len() as u64);
            if let (Some(a), Some(b)) = (
                h.get("at").and_then(|v| v.as_u64()),
                h.get("accepted_at").and_then(|v| v.as_u64()),
            ) {
                accept.push(b.saturating_sub(a));
            }
        }
        let mut opened: Option<u64> = None;
        let mut counted = false;
        for e in it["history"].as_array().into_iter().flatten() {
            let at = e["at"].as_u64().unwrap_or(0);
            match e["event"].as_str().unwrap_or("") {
                "added" | "deferred" | "reopened" | "handed in" => {
                    if opened.is_none() || e["event"] == "reopened" {
                        opened = Some(at);
                        counted = false;
                    }
                }
                "taken" => {
                    if let (Some(o), false) = (opened, counted) {
                        take.push(at.saturating_sub(o));
                        counted = true;
                    }
                }
                "done" | "blocked" | "refused" | "handed" => {
                    if let Some(o) = opened.take() {
                        close.push(at.saturating_sub(o));
                    }
                }
                _ => {}
            }
        }
    }
    let mean = |v: &[u64]| -> u64 {
        if v.is_empty() {
            0
        } else {
            v.iter().sum::<u64>() / v.len() as u64 / 60_000
        }
    };
    json!({
        "open": ready + deferred + taken, "ready": ready, "deferred": deferred, "taken": taken,
        "ready_urgent": of("urgent"), "ready_high": of("high"),
        "ready_normal": of("normal"), "ready_low": of("low"),
        "done": done, "blocked": blocked, "aside": aside,
        "overdue": items.iter().filter(|i| overdue(i, now)).count(),
        "reopened": reopened, "escalated": escalated, "handed_in": handed,
        "take_minutes": mean(&take), "close_minutes": mean(&close), "accept_minutes": mean(&accept),
        "taken_samples": take.len(), "closed_samples": close.len(),
    })
}

fn run(m: &mut Map<String, Value>, op: &Op, now: u64) -> Result<Value, String> {
    let done = act(m, op, now)?;
    settle(m, now);
    Ok(done)
}

/// An item found again with `replacing` while a run held it takes what was
/// said then, once that run lets go of it: closed, it is opened again with
/// it; put back or let go, it is what is said last.
fn settle(m: &mut Map<String, Value>, now: u64) {
    let queues = m.get_mut("queues").and_then(|q| q.as_object_mut());
    let items = queues.into_iter().flat_map(|q| q.values_mut());
    let waiting = items
        .filter_map(|q| q.get_mut("items").and_then(|i| i.as_object_mut()))
        .flat_map(|i| i.values_mut())
        .filter(|i| i["newer"].is_object() && i["state"] != "taken");
    for it in waiting {
        let new = it.as_object_mut().unwrap().remove("newer").unwrap();
        let run = new["run"].as_str().unwrap_or("").to_string();
        let reason = new["reason"].as_str().unwrap_or("");
        it["value"] = new["value"].clone();
        let what = if closed(it) {
            it["state"] = json!(match new["until"].is_null() {
                true => "ready",
                false => "deferred",
            });
            it["until"] = new["until"].clone();
            it["by"] = new["by"].clone();
            reopened(it);
            "reopened"
        } else {
            said_anew(it);
            "replaced"
        };
        log(it, now, &run, what, reason);
        set_work(it, &new["work"], now, &run);
    }
}

/// What is said now takes the place of what was: so does until when it is for
/// anybody.
fn said_anew(it: &mut Value) {
    let o = it.as_object_mut().unwrap();
    for of_before in ["expires", "gone", "trail"] {
        o.remove(of_before);
    }
}

/// A closed item is a new piece of work: its attempts start from none, and
/// what the last handoff said of it is over.
fn reopened(it: &mut Value) {
    it["attempts"] = json!(0);
    it["reopened"] = json!(it["reopened"].as_u64().unwrap_or(0) + 1);
    let o = it.as_object_mut().unwrap();
    for of_before in ["handoff", "expires", "gone", "trail"] {
        o.remove(of_before);
    }
}

fn act(m: &mut Map<String, Value>, op: &Op, now: u64) -> Result<Value, String> {
    match op {
        Op::Holders { workflow } => {
            let of = format!("{workflow}(");
            let all = m["notes"].as_object().into_iter().flatten();
            Ok(all
                .filter(|(h, n)| h.starts_with(&of) && n.as_object().is_some_and(|n| !n.is_empty()))
                .map(|(h, _)| json!(h))
                .collect())
        }
        Op::Notes { workflow } => Ok(m["notes"]
            .get(workflow)
            .cloned()
            .unwrap_or_else(|| json!({}))),
        Op::Write {
            workflow,
            name,
            value,
            add,
            expect,
            start,
            was,
            run,
        } => {
            let notes = m["notes"]
                .as_object_mut()
                .unwrap()
                .entry(workflow)
                .or_insert_with(|| json!({}));
            let held = notes.get(name);
            let version = held.map_or(0, |h| h["version"].as_u64().unwrap_or(0));
            if let (false, Some(seen)) = (*add, expect) {
                if *seen != version {
                    let by = held.and_then(|h| h["by"].as_str()).unwrap_or("a person");
                    let at = held
                        .and_then(|h| h["at"].as_u64())
                        .map(show)
                        .unwrap_or_default();
                    if by == run {
                        return Err(format!(
                            "another branch of this run wrote `{name}` beside this one (version {version}; this one read version {seen}). It was not written over: write it in one branch, or after them, or use `+=` where writes may be added together (`note {name} = ... anyway` writes over it)"
                        ));
                    }
                    return Err(format!(
                        "another run wrote `{name}` while this one was playing: {by}, at {at}, made it version {version}, and this run read version {seen}. It was not written over; start the run again to read what the other wrote (or write `note {name} = ... anyway`, or use `+=` where writes may be added together)"
                    ));
                }
            }
            let now_value = if *add {
                added(held.map(|h| &h["value"]).unwrap_or(start), value)?
            } else {
                value.clone()
            };
            if now_value.to_string().len() > NOTE_LIMIT {
                return Err(format!(
                    "note `{name}` would hold more than {} KB: a note is what the next run needs to know, not a record of what happened (the journal is that)",
                    NOTE_LIMIT / 1024
                ));
            }
            let mut kept = json!({"version": version + 1, "at": now, "by": run});
            kept["value"] = now_value.clone();
            let mut out = json!({"version": version + 1});
            if *was {
                out["was"] = match held {
                    Some(h) => h["value"].clone(),
                    None => start.clone(),
                };
            }
            notes[name] = kept;
            out["value"] = now_value;
            Ok(out)
        }
        Op::Items { queue } => {
            let mut all: Vec<Value> = items(m, queue).values().cloned().collect();
            all.sort_by_key(|i| i["seq"].as_u64().unwrap_or(0));
            Ok(Value::Array(all))
        }
        Op::Put {
            queue,
            id,
            value,
            until,
            reason,
            run,
            by,
            work,
            replacing,
        } => put(
            m, queue, id, value, until, reason, run, by, work, *replacing, now,
        ),
        Op::Hand {
            from,
            queue,
            id,
            value,
            reason,
            run,
            by,
            terms,
            work,
        } => {
            // The source first: an item held by another run is not handed.
            let mut had = Value::Null;
            if let Some(src) = from {
                if let Some(it) = items(m, src).get(id) {
                    its_own(it, src, run, "hand")?;
                    had = it.clone();
                }
            }
            let why = if reason.is_empty() {
                format!("handed by {by}")
            } else {
                reason.clone()
            };
            let mut out = put(
                m,
                queue,
                id,
                value,
                &Value::Null,
                &why,
                run,
                by,
                work,
                false,
                now,
            )?;
            let handed = out["changed"] == true;
            if handed {
                let it = items(m, queue).get_mut(id).unwrap();
                it["handoff"] = json!({
                    "from": from, "by": by, "run": run, "at": now,
                    "accept_by": terms["accept_by"], "done_by": terms["done_by"],
                    "notify": terms["notify"], "message": terms["message"], "signal": terms["signal"],
                    "accepted_at": null, "refused": null, "escalated": [],
                });
                if let Some(last) = it["history"].as_array_mut().and_then(|h| h.last_mut()) {
                    last["event"] = json!("handed in");
                }
                // What it is as work goes with it, where nothing else is said.
                for k in [
                    "priority", "due", "late", "expires", "stage", "next", "evidence", "then",
                ] {
                    let said = match k {
                        "late" => work.get("late").is_some() || work.get("due").is_some(),
                        "expires" => work.get("expires").is_some() || work.get("lasts").is_some(),
                        "evidence" => false,
                        k => work.get(k).is_some(),
                    };
                    if said || had[k].is_null() {
                        continue;
                    }
                    match (had[k].as_array().cloned(), it[k].as_array().cloned()) {
                        (Some(mut all), Some(own)) => {
                            all.extend(own);
                            it[k] = Value::Array(all);
                        }
                        _ => it[k] = had[k].clone(),
                    }
                }
            }
            if let Some(src) = from {
                if let Some(it) = items(m, src).get_mut(id) {
                    if !closed(it) {
                        forgiven(it);
                        it["state"] = json!("done");
                        it["taken_by"] = Value::Null;
                        it["until"] = Value::Null;
                        it["by"] = json!(by);
                        it.as_object_mut().unwrap().remove("then");
                        it["stage"] = json!(format!("handed to {queue}"));
                        log(it, now, run, "handed", &format!("handed to {queue}"));
                    }
                }
            }
            out["handed"] = json!(handed);
            Ok(out)
        }
        Op::Whole(all) => {
            let before = m.clone();
            let mut out = Map::new();
            for one in all {
                match self::run(m, &one.op, now) {
                    Ok(said) => out.insert(one.key.clone(), said),
                    Err(why) => {
                        *m = before;
                        return Err(format!("`{}`: {why}", one.label));
                    }
                };
            }
            Ok(Value::Object(out))
        }
        Op::Did { key } => {
            let all = m["results"].as_array().into_iter().flatten();
            let said = all.filter(|p| p[0] == *key).map(|p| p[1].clone()).next();
            Ok(said.unwrap_or(Value::Null))
        }
        Op::Refuse {
            queue,
            id,
            reason,
            run,
            by,
        } => {
            let Some(it) = items(m, queue).get_mut(id) else {
                return Err(format!("`{queue}` has no item `{id}` to refuse"));
            };
            its_own(it, queue, run, "refuse")?;
            forgiven(it);
            it["state"] = json!("blocked");
            it["taken_by"] = Value::Null;
            it["until"] = Value::Null;
            it["by"] = json!(by);
            log(it, now, run, "refused", reason);
            let from = it["handoff"]["from"].as_str().map(String::from);
            if it["handoff"].is_object() {
                it["handoff"]["refused"] = json!({"at": now, "by": by, "reason": reason});
            }
            // Back where it came from, open again, with the reason.
            let mut back = Value::Null;
            if let Some(src) = from {
                if let Some(o) = items(m, &src).get_mut(id) {
                    forgiven(o);
                    o["state"] = json!("ready");
                    o["attempts"] = json!(0);
                    o["taken_by"] = Value::Null;
                    o["until"] = Value::Null;
                    o["stage"] = json!(format!("refused by {queue}"));
                    o["reopened"] = json!(o["reopened"].as_u64().unwrap_or(0) + 1);
                    log(
                        o,
                        now,
                        run,
                        "reopened",
                        &format!("refused by {queue}: {reason}"),
                    );
                    back = json!(src);
                }
            }
            Ok(json!({"id": id, "state": "blocked", "back_to": back}))
        }
        Op::Mark {
            queue,
            id,
            work,
            run,
            by,
        } => {
            let Some(it) = items(m, queue).get_mut(id) else {
                return Err(format!("`{queue}` has no item `{id}` to mark"));
            };
            its_still(it, queue, run, "mark")?;
            set_work(it, work, now, run);
            it["by"] = json!(by);
            it["updated"] = json!(now);
            let changed: Vec<String> = work
                .as_object()
                .map(|w| w.keys().cloned().collect())
                .unwrap_or_default();
            history(it, now, run, "marked", &changed.join(", "));
            Ok(json!({"id": id, "state": it["state"]}))
        }
        Op::Escalate => Ok(Value::Array(escalate(m, now))),
        Op::Terms => Ok(json!(next_term(m))),
        Op::Unsaid => Ok(json!(unsaid(m))),
        Op::Said { queue, id, signal } => {
            if let Some(it) = items(m, queue).get_mut(id) {
                if let Some(l) = it["unsaid"].as_array_mut() {
                    l.retain(|s| s["id"] != signal.as_str());
                    if l.is_empty() {
                        it.as_object_mut().unwrap().remove("unsaid");
                    }
                }
            }
            Ok(Value::Null)
        }
        Op::Figures { queue } => {
            let all: Vec<Value> = items(m, queue).values().cloned().collect();
            Ok(figures(&all, now))
        }
        Op::Take {
            queue,
            ids,
            limit,
            wip,
            run,
            by,
            owner,
            own,
        } => {
            let mut out = vec![];
            // Work in progress: what runs hold already counts.
            let held = items(m, queue).values().filter(|i| at_work(i)).count();
            let room = wip.map(|w| w.saturating_sub(held));
            for (id, until) in ids {
                if limit.is_some_and(|l| out.len() >= l) || room.is_some_and(|r| out.len() >= r) {
                    break;
                }
                let Some(it) = items(m, queue).get_mut(id) else {
                    continue;
                };
                let st = it["state"].as_str().unwrap_or("");
                if !(st == "ready" || st == "deferred") || it["until"] != *until || expired(it, now)
                {
                    continue;
                }
                it["state"] = json!("taken");
                it["taken_by"] = json!(run);
                if let Some(l) = it["let_go_of"].as_array_mut() {
                    l.retain(|x| x["run"] != run.as_str());
                }
                if it["put_by"].is_null() {
                    it["put_by"] = it["by"].clone();
                }
                it["by"] = json!(by);
                it["attempts"] = json!(it["attempts"].as_u64().unwrap_or(0) + 1);
                log(it, now, run, "taken", "");
                // Handed in: taken is accepted.
                if it["handoff"].is_object() && it["handoff"]["accepted_at"].is_null() {
                    it["handoff"]["accepted_at"] = json!(now);
                    history(it, now, run, "accepted", by);
                }
                out.push(json!({"id": id, "value": view_as(it, now, owner, own), "attempts": it["attempts"], "reason": it["reason"]}));
            }
            Ok(Value::Array(out))
        }
        Op::Status { queue, id } => Ok(match items(m, queue).get(id) {
            None => {
                let mut v = json!({"state": "none", "by": "", "reason": "", "attempts": 0,
                    "priority": "normal", "due": "", "overdue": false, "expires": "", "assignee": "",
                    "stage": "", "next": "", "reopened": 0, "aside": false});
                merge(&mut v, handoff_status(&Value::Null));
                v
            }
            Some(it) => {
                let mut v = json!({"state": it["state"], "by": it["by"].as_str().unwrap_or(""),
                    "reason": it["reason"].as_str().unwrap_or(""), "attempts": it["attempts"].as_u64().unwrap_or(0),
                    "priority": it["priority"].as_str().unwrap_or("normal"),
                    "due": it["due"].as_u64().map(stamp).unwrap_or_default(),
                    "overdue": overdue(it, now),
                    "expires": it["expires"].as_u64().map(stamp).unwrap_or_default(),
                    "assignee": it["assignee"].as_str().unwrap_or(""),
                    "stage": it["stage"].as_str().unwrap_or(""),
                    "next": it["next"].as_str().unwrap_or(""),
                    "reopened": it["reopened"].as_u64().unwrap_or(0), "aside": is_aside(it)});
                merge(&mut v, handoff_status(it));
                // Nobody has looked since.
                if expired(it, now) {
                    v["state"] = json!("blocked");
                    v["reason"] = json!(EXPIRED);
                }
                v
            }
        }),
        Op::Close {
            queue,
            id,
            done,
            reason,
            run,
            by,
            work,
            anyway,
        } => {
            let Some(it) = items(m, queue).get_mut(id) else {
                return Err(format!("`{queue}` has no item `{id}` to close"));
            };
            match *anyway && it["state"] == "taken" && it["person"].is_object() {
                true => its_still(it, queue, run, "close")?,
                false => its_own(it, queue, run, "close")?,
            }
            set_work(it, work, now, run);
            let to = if *done { "done" } else { "blocked" };
            forgiven(it);
            it["state"] = json!(to);
            it["taken_by"] = Value::Null;
            it["by"] = json!(by);
            it["until"] = Value::Null;
            log(it, now, run, to, reason);
            now_closed(it, queue, now);
            Ok(json!({"id": id, "state": to}))
        }
        Op::Lock(l) => Ok(crate::lock::run(m, l, now)),
        Op::Failed {
            run,
            items: named,
            why,
            wait,
            tries,
        } => {
            let mut out = vec![];
            let queues: Vec<String> = m["queues"].as_object().unwrap().keys().cloned().collect();
            for q in queues {
                let all = Value::Array(items(m, &q).values().cloned().collect());
                let ids: Vec<String> = failing(&all, &q, run, named.as_deref())
                    .iter()
                    .filter_map(|i| i["id"].as_str().map(String::from))
                    .collect();
                let most = tries
                    .iter()
                    .find(|(name, _)| *name == q)
                    .map_or(TRIES, |t| t.1);
                for id in ids {
                    let it = items(m, &q).get_mut(&id).expect("just listed");
                    let n = it["failed"].as_u64().unwrap_or(0) + 1;
                    it["failed"] = json!(n);
                    it["failure"] = json!(why);
                    it["taken_by"] = Value::Null;
                    it["state"] = json!("deferred");
                    let aside = n >= most;
                    if aside {
                        it["until"] = json!({"aside": true});
                        it["aside"] = json!({"at": now, "run": run});
                    } else {
                        it["until"] = json!({"at": now + retry_ms(n, *wait)});
                    }
                    // The reason a program reads is the engine's own words:
                    // why a run failed may quote what someone outside wrote.
                    log(
                        it,
                        now,
                        run,
                        if aside { "set aside" } else { "failed" },
                        &format!("the run failed with it open ({n} of {most})"),
                    );
                    out.push(json!({"queue": q, "id": id, "failed": n, "aside": aside,
                        "until": it["until"]["at"]}));
                }
            }
            Ok(Value::Array(out))
        }
        Op::Release { run, why, idle, to } => {
            if let Some(next) = to {
                crate::lock::go_on(m, run, &next.id, &next.holds);
            }
            crate::lock::run_over(m, run);
            let mut n = 0;
            let queues: Vec<String> = m["queues"].as_object().unwrap().keys().cloned().collect();
            for q in queues {
                for (id, it) in items(m, &q).iter_mut() {
                    if it["state"] == "taken" && it["taken_by"] == run.as_str() {
                        let goes_on = |n: &&crate::host::Next| {
                            !n.id.is_empty() && n.items.iter().any(|(of, k)| *of == q && k == id)
                        };
                        if let Some(next) = to.as_deref().filter(goes_on) {
                            it["taken_by"] = json!(next.id);
                            let why = format!("goes on in the place of {run}");
                            log(it, now, &next.id, "taken", &why);
                            continue;
                        }
                        it["state"] = json!("ready");
                        it["taken_by"] = Value::Null;
                        it["until"] = Value::Null;
                        if *idle {
                            left_open(it, run);
                        }
                        log(it, now, run, "released", why);
                        n += 1;
                    }
                }
            }
            Ok(json!({"released": n}))
        }
        Op::HandBack {
            run,
            items: named,
            why,
            idle,
        } => {
            let mut out = vec![];
            for (q, id) in named {
                let Some(it) = items(m, q).get_mut(id) else {
                    continue;
                };
                if it["state"] != "taken" || it["taken_by"] != run.as_str() {
                    continue;
                }
                it["state"] = json!("ready");
                it["taken_by"] = Value::Null;
                it["until"] = Value::Null;
                if *idle {
                    left_open(it, run);
                }
                log(it, now, run, "released", why);
                out.push(json!({"queue": q, "id": id}));
            }
            Ok(Value::Array(out))
        }
        Op::Turn { of, among } => {
            let turns = m.entry("turns").or_insert_with(|| json!({}));
            if !turns[of].is_object() {
                turns[of] = json!({});
            }
            let given = turns[of].as_object_mut().expect("just made");
            let last =
                |given: &Map<String, Value>, k: &String| given.get(k).and_then(Value::as_u64);
            let nth = (0..among.len()).min_by_key(|i| last(given, &among[*i]).unwrap_or(0));
            let nth = nth.ok_or("there is none to choose from: the list is empty")?;
            let n = given.values().filter_map(Value::as_u64).max().unwrap_or(0);
            given.insert(among[nth].clone(), json!(n + 1));
            // Those of a list long gone are forgotten, the oldest first.
            if given.len() > TURNS.max(among.len()) {
                let first = given.iter().min_by_key(|(_, n)| n.as_u64());
                if let Some(k) = first.map(|(k, _)| k.clone()) {
                    given.remove(&k);
                }
            }
            Ok(json!({"nth": nth}))
        }
        Op::NoteSet {
            workflow,
            name,
            value,
        } => {
            let notes = m["notes"]
                .as_object_mut()
                .unwrap()
                .entry(workflow)
                .or_insert_with(|| json!({}));
            let version = notes
                .get(name)
                .and_then(|h| h["version"].as_u64())
                .unwrap_or(0);
            notes[name] =
                json!({"value": value, "version": version + 1, "at": now, "by": "a person"});
            Ok(json!({"version": version + 1}))
        }
        Op::NoteBack {
            workflow,
            name,
            wrote,
            add,
            was,
            run,
        } => {
            let gone = || format!("note `{name}` is no longer there: somebody cleared it");
            let held = m["notes"][workflow].get(name).cloned();
            let held = held.ok_or_else(gone)?;
            let value = match add {
                true => taken_out(&held["value"], wrote)?,
                false if held["value"] == *wrote => was.clone(),
                false => {
                    let by = match held["by"].as_str() {
                        Some(r) if r == run => "this run itself".to_string(),
                        Some(r) if r != "a person" => format!("run `{r}`"),
                        _ => "a person".to_string(),
                    };
                    return Err(format!(
                        "{by} wrote `{name}` since, at {}: it stays as it is",
                        show(held["at"].as_u64().unwrap_or(0))
                    ));
                }
            };
            let version = held["version"].as_u64().unwrap_or(0) + 1;
            m["notes"][workflow][name] =
                json!({"value": value, "version": version, "at": now, "by": run});
            Ok(json!({"value": value, "version": version}))
        }
        Op::ItemBack { queue, id, run, by } => {
            let Some(it) = items(m, queue).get(id) else {
                return Ok(json!({"dropped": 0}));
            };
            let history = it["history"].as_array().into_iter().flatten();
            let other = history.map(|h| &h["run"]).find(|r| *r != run && *r != by);
            let state = it["state"].as_str().unwrap_or("");
            let why = match (state, other) {
                ("ready", None) => {
                    items(m, queue).remove(id);
                    return Ok(json!({"dropped": 1}));
                }
                ("taken", _) => format!(
                    "run `{}` has it in hand",
                    it["taken_by"].as_str().unwrap_or("")
                ),
                (_, Some(r)) => format!(
                    "`{}` had to do with it since, and it is `{state}`",
                    r.as_str().unwrap_or("a person")
                ),
                _ => format!("it is `{state}`"),
            };
            Err(format!("`{id}` stays in `{queue}`: {why}"))
        }
        Op::NoteClear { workflow, name } => {
            let Some(notes) = m["notes"].get_mut(workflow).and_then(|n| n.as_object_mut()) else {
                return Ok(json!({"cleared": 0}));
            };
            let n = match name {
                Some(name) => notes.remove(name).is_some() as usize,
                None => {
                    let n = notes.len();
                    notes.clear();
                    n
                }
            };
            Ok(json!({"cleared": n}))
        }
        Op::Person(p) => crate::people::on_item(m, p, now),
        Op::Staff(s) => crate::staff::apply(m, s, now),
        Op::Away(a) => crate::away::apply(m, a, now),
        Op::Rest(r) => crate::rest::apply(m, r, now),
        Op::ItemRelease { queue, id, who } | Op::ItemReady { queue, id, who } => {
            let ready = matches!(op, Op::ItemReady { .. });
            let Some(it) = items(m, queue).get_mut(id) else {
                return Err(format!("`{queue}` has no item `{id}`"));
            };
            let was = it["state"].as_str().unwrap_or("").to_string();
            if !ready && was != "taken" {
                return Err(format!("item `{id}` is {was}, held by nobody"));
            }
            taken_away(it, who, now);
            forgiven(it);
            if ready {
                it.as_object_mut().unwrap().remove("not_before");
            }
            let state = given_back(it, now);
            log(
                it,
                now,
                who,
                if ready { "made ready" } else { "released" },
                "",
            );
            Ok(json!({"id": id, "state": state}))
        }
        Op::ItemClose {
            queue,
            id,
            done,
            reason,
            who,
        } => {
            let Some(it) = items(m, queue).get_mut(id) else {
                return Err(format!("`{queue}` has no item `{id}`"));
            };
            if it["state"] == "taken" {
                return Err(format!(
                    "item `{id}` of `{queue}` is held by {}: `release` it first, and it is not closed under whoever works on it",
                    it["taken_by"].as_str().unwrap_or("")
                ));
            }
            let to = if *done { "done" } else { "blocked" };
            forgiven(it);
            it["state"] = json!(to);
            it["taken_by"] = Value::Null;
            it["by"] = json!(who);
            it["until"] = Value::Null;
            log(it, now, who, to, reason);
            now_closed(it, queue, now);
            Ok(json!({"id": id, "state": to}))
        }
        Op::Load { queue, item } => {
            let seq = next_seq(m, queue);
            let mut it = item.clone();
            it["seq"] = json!(seq);
            let id = it["id"].as_str().unwrap_or("").to_string();
            items(m, queue).insert(id.clone(), it);
            Ok(json!({"id": id}))
        }
        Op::ItemDrop { queue, id } => {
            let had = items(m, queue).remove(id).is_some();
            Ok(json!({"dropped": had as usize}))
        }
        Op::Memory(op) => crate::memory::apply(m, op, now),
        Op::Sweep {
            notes_after,
            carried_after,
            redact,
            memory,
        } => {
            let (mut dropped, mut scrubbed) = crate::memory::sweep(m, memory, now);
            let memories = dropped + scrubbed;
            let age = |at: u64| now.saturating_sub(at);
            let kinds_for = |at: u64| -> Vec<Kind> {
                redact
                    .iter()
                    .filter(|(_, after)| age(at) >= *after)
                    .flat_map(|(k, _)| k.iter().copied())
                    .collect()
            };
            let scrub = |v: &mut Value, kinds: &[Kind]| -> bool {
                if kinds.is_empty() {
                    return false;
                }
                let mut touched = false;
                redact::walk(v, &mut |s| {
                    let t = redact::personal(s, kinds);
                    touched |= t != s;
                    t
                });
                touched
            };
            for (_, notes) in m["notes"].as_object_mut().unwrap().iter_mut() {
                let notes = notes.as_object_mut().unwrap();
                let old: Vec<String> = notes
                    .iter()
                    .filter(|(_, n)| {
                        notes_after.is_some_and(|d| age(n["at"].as_u64().unwrap_or(0)) >= d)
                    })
                    .map(|(k, _)| k.clone())
                    .collect();
                for k in old {
                    notes.remove(&k);
                    dropped += 1;
                }
                for n in notes.values_mut() {
                    let kinds = kinds_for(n["at"].as_u64().unwrap_or(0));
                    scrubbed += scrub(&mut n["value"], &kinds) as usize;
                }
            }
            let queues: Vec<String> = m["queues"].as_object().unwrap().keys().cloned().collect();
            for q in queues {
                let its = items(m, &q);
                let old: Vec<String> = its
                    .iter()
                    .filter(|(_, i)| {
                        closed(i)
                            && carried_after
                                .is_some_and(|d| age(i["updated"].as_u64().unwrap_or(0)) >= d)
                    })
                    .map(|(k, _)| k.clone())
                    .collect();
                for k in old {
                    its.remove(&k);
                    dropped += 1;
                }
                // What is still open is the work itself: it is not scrubbed.
                for i in its.values_mut().filter(|i| closed(i)) {
                    let kinds = kinds_for(i["updated"].as_u64().unwrap_or(0));
                    let mut touched = scrub(&mut i["value"], &kinds);
                    touched |= scrub(&mut i["history"], &kinds);
                    touched |= scrub(&mut i["reason"], &kinds);
                    scrubbed += touched as usize;
                }
            }
            Ok(json!({"dropped": dropped, "scrubbed": scrubbed, "memories": memories}))
        }
    }
}

/// `add` and `defer` (and the queue a `hand` carries to): a new item, one
/// found again while open (nothing changes), or one closed and opened again.
#[allow(clippy::too_many_arguments)]
fn put(
    m: &mut Map<String, Value>,
    queue: &str,
    id: &str,
    value: &Value,
    until: &Value,
    reason: &str,
    run: &str,
    by: &str,
    work: &Value,
    replacing: bool,
    now: u64,
) -> Result<Value, String> {
    {
        {
            let state = if until.is_null() { "ready" } else { "deferred" };
            let event = if until.is_null() { "added" } else { "deferred" };
            let held = items(m, queue).get(id).cloned();
            match held {
                Some(mut it) => {
                    let st = it["state"].as_str().unwrap_or("").to_string();
                    let mine = it["taken_by"] == run;
                    let reopens = st == "done" || st == "blocked";
                    if st == "taken" && !mine {
                        if replacing {
                            // Its run goes on with what it took.
                            items(m, queue)[id]["newer"] = json!({"value": value, "until": until,
                                "reason": reason, "run": run, "by": by, "work": work});
                        }
                        return Ok(
                            json!({"id": id, "state": st, "created": false, "changed": false, "newer": replacing}),
                        );
                    }
                    if !(mine || reopens) && replacing {
                        let it = items(m, queue).get_mut(id).unwrap();
                        it["value"] = value.clone();
                        // One that waits because runs failed on it goes on
                        // waiting: found again is no reason to try at once.
                        if it["failed"].as_u64().unwrap_or(0) == 0 {
                            it["state"] = json!(state);
                            it["until"] = until.clone();
                        }
                        it["by"] = json!(by);
                        it["put_by"] = json!(by);
                        said_anew(it);
                        log(it, now, run, "replaced", reason);
                        set_work(it, work, now, run);
                        return Ok(
                            json!({"id": id, "state": it["state"], "created": false, "changed": true, "replaced": true}),
                        );
                    }
                    if !(mine || reopens) {
                        // Found again, not carried twice.
                        return Ok(
                            json!({"id": id, "state": st, "created": false, "changed": false}),
                        );
                    }
                    it["value"] = value.clone();
                    it["state"] = json!(state);
                    it["until"] = until.clone();
                    it["taken_by"] = Value::Null;
                    it["by"] = json!(by);
                    it["put_by"] = json!(by);
                    forgiven(&mut it);
                    if replacing {
                        it.as_object_mut().unwrap().remove("newer");
                    }
                    let what = if reopens {
                        reopened(&mut it);
                        "reopened"
                    } else {
                        event
                    };
                    log(&mut it, now, run, what, reason);
                    set_work(&mut it, work, now, run);
                    items(m, queue).insert(id.to_string(), it);
                    Ok(json!({"id": id, "state": state, "created": false, "changed": true}))
                }
                None => {
                    let seq = next_seq(m, queue);
                    let mut it = json!({
                        "id": id, "seq": seq, "value": value, "state": state, "until": until,
                        "attempts": 0, "failed": 0, "let_go": 0,
                        "reason": "", "taken_by": null, "by": by, "put_by": by, "created": now,
                        "updated": now, "history": [], "priority": "normal", "due": null,
                        "assignee": "", "stage": "", "next": "", "evidence": [], "reopened": 0
                    });
                    log(&mut it, now, run, event, reason);
                    set_work(&mut it, work, now, run);
                    items(m, queue).insert(id.to_string(), it);
                    Ok(json!({"id": id, "state": state, "created": true, "changed": true}))
                }
            }
        }
    }
}

/// Why an item that was for nobody any more is closed.
const EXPIRED: &str = "expired";

/// The times that stand on an item and have not been said to have passed: to
/// be taken by, and to be done by.
fn terms(it: &Value) -> Vec<(&'static str, u64)> {
    if closed(it) {
        return vec![];
    }
    // The moment it is for nobody any more, whoever would have taken it.
    let free = matches!(it["state"].as_str(), Some("ready" | "deferred"));
    let gone = it["expires"].as_u64().filter(|_| free);
    let gone = gone.map(|at| ("expired", at));
    // Its own time, where something is to happen once it has passed.
    let stands = it["late"].is_object() && it["late"]["said"] != true;
    let due = it["due"].as_u64().filter(|_| stands);
    let due = due.map(|at| ("due", at));
    // `release after 2h`: whoever has it, but where they laid it aside.
    let p = &it["person"];
    let has = it["state"] == "taken" && p["suspended"].is_null();
    let until = p["lasts"].as_u64().filter(|_| has).map(|ms| {
        let still = p["still"].as_u64().unwrap_or(0);
        let since = p["at"].as_u64().unwrap_or(0);
        ("release", since.saturating_add(ms).saturating_add(still))
    });
    let due = gone.into_iter().chain(due).chain(until);
    let h = &it["handoff"];
    if !h.is_object() || h["refused"].is_object() {
        return due.collect();
    }
    let said = |what: &str| {
        let all = h["escalated"].as_array().into_iter().flatten();
        all.into_iter().any(|x| x == what)
    };
    let accept = h["accept_by"]
        .as_u64()
        .filter(|_| h["accepted_at"].is_null() && !said("accept"));
    let done = h["done_by"].as_u64().filter(|_| !said("done"));
    let both = [("accept", accept), ("done", done)];
    both.into_iter()
        .filter_map(|(what, at)| Some((what, at?)))
        .chain(due)
        .collect()
}

/// Who put it there: whoever has it since is another.
fn put_by(it: &Value) -> &Value {
    match it["put_by"].is_null() {
        true => &it["by"],
        false => &it["put_by"],
    }
}

/// The signals to say: of which queue, of which item, and the signal.
fn unsaid(m: &Map<String, Value>) -> Vec<Value> {
    let mut out = vec![];
    let queues = m["queues"].as_object().into_iter().flatten();
    for (q, held) in queues {
        for it in held["items"]
            .as_object()
            .into_iter()
            .flat_map(|i| i.values())
        {
            for s in it["unsaid"].as_array().into_iter().flatten() {
                let mut s = s.clone();
                s["queue"] = json!(q);
                s["item"] = it["id"].clone();
                s["by"] = match s["late"].as_str() {
                    Some("due" | "expired") => put_by(it).clone(),
                    _ => it["by"].clone(),
                };
                out.push(s);
            }
        }
    }
    out
}

fn next_term(m: &Map<String, Value>) -> Option<u64> {
    let queues = m["queues"].as_object().into_iter().flat_map(|q| q.values());
    let items = queues.flat_map(|q| q["items"].as_object().into_iter().flat_map(|i| i.values()));
    items.flat_map(terms).map(|(_, at)| at).min()
}

/// The handoffs whose time has passed and that have not yet said so: each
/// escalates once, on the item's history, and the item becomes urgent.
fn escalate(m: &mut Map<String, Value>, now: u64) -> Vec<Value> {
    let mut out = vec![];
    let mut on: Vec<(String, String, Value)> = vec![];
    let queues: Vec<String> = m["queues"].as_object().unwrap().keys().cloned().collect();
    for q in queues {
        for it in items(m, &q).values_mut() {
            let mut late = terms(it);
            late.retain(|(_, at)| *at <= now);
            // It is for nobody any more: nothing else of it is late.
            if late.iter().any(|(what, _)| *what == "expired") {
                late.retain(|(what, _)| *what == "expired");
            }
            for (what, at) in late {
                if what == "expired" {
                    let gone = it["gone"].clone();
                    if gone["signal"].is_object() {
                        say_later(it, &q, what, at, &gone["signal"]);
                    }
                    let to = gone["to"].as_str();
                    if let Some(to) = to {
                        on.push((q.clone(), to.to_string(), it.clone()));
                    }
                    forgiven(it);
                    it["state"] = json!("blocked");
                    it["until"] = Value::Null;
                    log(it, now, "the engine", what, EXPIRED);
                    let by = put_by(it).clone();
                    now_closed(it, &q, now);
                    let mut e = json!({"queue": q, "id": it["id"], "late": what, "notify": gone["notify"].as_str().unwrap_or(""),
                        "message": gone["message"].as_str().unwrap_or(""), "by": by, "at": now});
                    if gone["signal"].is_object() {
                        e["signal"] = gone["signal"]["name"].clone();
                    }
                    if let Some(to) = to {
                        e["to"] = json!(to);
                    }
                    out.push(e);
                    continue;
                }
                if what == "release" {
                    let holder = it["taken_by"].clone();
                    if it["person"]["fresh"] == true {
                        it["draft"] = Value::Null;
                    }
                    let had = it["person"]["lasts"].as_u64().unwrap_or(0);
                    crate::people::let_go(it, "the engine", now);
                    let line = format!(
                        "not done {} after {} took it",
                        crate::recorded::duration(had),
                        holder.as_str().unwrap_or("")
                    );
                    log(it, now, "the engine", "released", &line);
                    out.push(
                        json!({"queue": q, "id": it["id"], "late": what, "from": holder,
                        "message": line, "at": now}),
                    );
                    continue;
                }
                let words = match what {
                    "accept" => "not taken in time",
                    _ => "not done in time",
                };
                let h = match what {
                    "due" => {
                        it["late"]["said"] = json!(true);
                        it["late"].clone()
                    }
                    _ => {
                        let said = it["handoff"]["escalated"].as_array_mut();
                        said.unwrap().push(json!(what));
                        it["handoff"].clone()
                    }
                };
                // The signal is said by a server, which tells the board once
                // it has.
                if h["signal"].is_object() {
                    say_later(it, &q, what, at, &h["signal"]);
                }
                it["priority"] = json!("urgent");
                let to = h["notify"].as_str().unwrap_or("");
                let msg = h["message"].as_str().unwrap_or("");
                let line = if to.is_empty() {
                    words.to_string()
                } else {
                    format!("{words}; {to} told: {msg}")
                };
                history(it, now, "the engine", "escalated", &line);
                it["updated"] = json!(now);
                let by = match what {
                    "due" => put_by(it),
                    _ => &h["by"],
                };
                let mut e = json!({"queue": q, "id": it["id"], "late": what, "notify": to,
                    "message": msg, "by": by, "at": now});
                if h["signal"].is_object() {
                    e["signal"] = h["signal"]["name"].clone();
                }
                out.push(e);
            }
        }
    }
    // What has expired goes on where its queue says, with how pressing it was.
    for (from, to, it) in on {
        let id = it["id"].as_str().unwrap_or("");
        let why = format!("expired in `{from}`");
        let mut work = json!({"priority": it["priority"]});
        if let Some(t) = it["trail"].as_array() {
            let here = crate::attributes::hop(&to, id, "the engine", None, now, &[json!(id)]);
            work["trail"] = json!(crate::attributes::on_to(t.clone(), here, &[]));
        }
        let _ = put(
            m,
            &to,
            id,
            &it["value"],
            &Value::Null,
            &why,
            "the engine",
            put_by(&it).as_str().unwrap_or(""),
            &work,
            true,
            now,
        );
    }
    out
}

fn merge(into: &mut Value, from: Value) {
    if let (Some(a), Value::Object(b)) = (into.as_object_mut(), from) {
        a.extend(b);
    }
}

/// Whether an item was set aside: runs failed on it as often as its queue
/// allows, and none takes it until a person makes it ready again.
pub fn is_aside(item: &Value) -> bool {
    item["aside"].is_object()
}

/// How long an item waits after the `n`th run that failed on it: four times
/// longer each time, six hours at most.
pub fn retry_ms(n: u64, first: u64) -> u64 {
    first
        .saturating_mul(4u64.saturating_pow(n.saturating_sub(1).min(20) as u32))
        .min(RETRY_MOST_MS.max(first))
}

/// The items a run holds that a failure of it would be counted on: those
/// named, or every one.
pub fn failing<'a>(
    items: &'a Value,
    queue: &str,
    run: &str,
    named: Option<&[(String, String)]>,
) -> Vec<&'a Value> {
    items
        .as_array()
        .into_iter()
        .flatten()
        .filter(|i| i["state"] == "taken" && i["taken_by"] == run)
        .filter(|i| {
            named.is_none_or(|n| n.iter().any(|(q, id)| q == queue && i["id"] == id.as_str()))
        })
        .collect()
}

/// What failed before no longer counts: the item was put back, closed or
/// made ready on purpose.
pub(crate) fn forgiven(it: &mut Value) {
    it["failed"] = json!(0);
    it["let_go"] = json!(0);
    if let Some(o) = it.as_object_mut() {
        o.remove("aside");
        o.remove("let_go_by");
    }
}

/// A person takes in hand what the program put off to a day (and not what
/// waits because runs failed on it): the day is kept with it.
pub(crate) fn taken_early(it: &mut Value) {
    let put_off = it["state"] == "deferred" && !it["until"].is_null();
    if put_off && !is_aside(it) && it["failed"].as_u64().unwrap_or(0) == 0 {
        it["not_before"] = it["until"].clone();
    }
}

/// An item that is in nobody's hands any more: ready, or put off as it was
/// where its day has not come. Says which.
pub(crate) fn given_back(it: &mut Value, now: u64) -> &'static str {
    let day = it.as_object_mut().and_then(|o| o.remove("not_before"));
    let day = day.filter(|d| due(d, now) != Some(true));
    let state = match day {
        Some(_) => "deferred",
        None => "ready",
    };
    it["state"] = json!(state);
    it["taken_by"] = Value::Null;
    it["until"] = day.unwrap_or(Value::Null);
    state
}

pub(crate) fn closed(item: &Value) -> bool {
    matches!(item["state"].as_str(), Some("done" | "blocked"))
}

/// `+=`: a number or an amount is added to, a list is added to (an item, or
/// the items of a list). `-=` adds what it takes away with its sign turned.
fn added(base: &Value, by: &Value) -> Result<Value, String> {
    use crate::{money::Money, number::Num};
    match (base, by) {
        (Value::Number(a), Value::Number(b)) => match a.as_i64().zip(b.as_i64()) {
            Some((a, b)) => (a.checked_add(b).map(Value::from))
                .ok_or_else(|| "the note is too large to add to".to_string()),
            None => Ok(Num::read(base)?.plus(&Num::read(by)?)?.value()),
        },
        (Value::Object(m), Value::Object(_)) if m.contains_key("money") => {
            Ok(Money::read(base)?.plus(&Money::read(by)?)?.value())
        }
        // Two durations: the types let no other text here.
        (Value::String(_), Value::String(_)) => crate::span::worked("+", base, by),
        (Value::Array(a), Value::Array(b)) => {
            let mut a = a.clone();
            a.extend(b.iter().cloned());
            Ok(Value::Array(a))
        }
        (Value::Array(a), one) => {
            let mut a = a.clone();
            a.push(one.clone());
            Ok(Value::Array(a))
        }
        (base, _) => Err(format!(
            "`+=` adds to a number, an amount or a list, and the note holds {base}"
        )),
    }
}

/// What `+=` added, taken out again. What a list no longer holds is out of it.
fn taken_out(held: &Value, by: &Value) -> Result<Value, String> {
    use crate::{money::Money, number::Num};
    match (held, by) {
        (Value::Number(a), Value::Number(b)) => match a.as_i64().zip(b.as_i64()) {
            Some((a, b)) => (a.checked_sub(b).map(Value::from))
                .ok_or_else(|| "the note is too large to take from".to_string()),
            None => Ok(Num::read(held)?.minus(&Num::read(by)?)?.value()),
        },
        (Value::Object(m), Value::Object(_)) if m.contains_key("money") => {
            Ok(Money::read(held)?.minus(&Money::read(by)?)?.value())
        }
        (Value::String(_), Value::String(_)) => crate::span::worked("-", held, by),
        (Value::Array(all), by) => {
            let mut all = all.clone();
            let one = std::slice::from_ref(by);
            // As `added` has it: a list by its items.
            for gone in by.as_array().map_or(one, |l| l).iter().rev() {
                if let Some(at) = all.iter().rposition(|x| x == gone) {
                    all.remove(at);
                }
            }
            Ok(Value::Array(all))
        }
        (held, _) => Err(format!("the note holds {held} now")),
    }
}

/// Whether an item whose `until` is this one is ready now, when it needs no
/// rule asked. `None`: a rule decides.
pub fn due(until: &Value, now: u64) -> Option<bool> {
    if until.is_null() {
        return Some(true);
    }
    until["at"].as_u64().map(|at| at <= now)
}

/// What `+=` and `-=` may be written on.
fn adds(ty: &crate::ast::Type) -> bool {
    use crate::ast::Type;
    matches!(
        ty,
        Type::Int | Type::Number | Type::Money | Type::Duration | Type::List(_)
    )
}

/// `note seen -= name`, on a list.
fn takes_out(ty: &crate::ast::Type, value: &crate::ast::Expr) -> bool {
    matches!(ty, crate::ast::Type::List(_)) && matches!(value, crate::ast::Expr::Neg(_))
}

fn no_taking_out(note: &str) -> String {
    format!("`note {note} -= ...`: only a number, an amount of money or a duration can be taken from. A list without one of its items is written anew: `note {note} = {note}.filter(x => x != gone)`")
}

/// What the compiler refuses of notes and queues: each with its line.
pub fn check(f: &File) -> Vec<(usize, String)> {
    use crate::ast::{Body, KeepOp, Step, Type, Until};
    let mut out: Vec<(usize, String)> = vec![];
    let mut seen = std::collections::HashSet::new();
    for q in &f.queues {
        if !seen.insert(&q.name) {
            out.push((q.line, format!("queue `{}` is declared twice", q.name)));
        }
        let Type::Named(base) = &q.ty else {
            out.push((
                q.line,
                format!(
                    "queue `{}`: an item is a record: a type with fields",
                    q.name
                ),
            ));
            continue;
        };
        match f.types.iter().find(|t| &t.name == base) {
            Some(t) if !t.fields.is_empty() && t.variants.is_empty() && t.choices.is_empty() => {
                match t.fields.iter().find(|(n, _)| n == &q.by) {
                    None => out.push((
                        q.line,
                        format!(
                            "queue `{}` names its items by `{}`, and `{base}` has no such field",
                            q.name, q.by
                        ),
                    )),
                    Some((_, ty)) if !matches!(f.under(ty), Type::Text | Type::Int) => out.push((
                        q.line,
                        format!(
                            "queue `{}`: `{base}.{}` names an item, so it is a Text or an Int",
                            q.name, q.by
                        ),
                    )),
                    _ => {}
                }
            }
            _ => out.push((
                q.line,
                format!(
                    "queue `{}`: `{base}` is not a record type declared in the program",
                    q.name
                ),
            )),
        }
    }
    fn walk(
        f: &File,
        w: &str,
        agents: &[String],
        notes: &[String],
        steps: &[Step],
        out: &mut Vec<(usize, String)>,
    ) {
        for s in steps {
            // Taking and closing the items of a queue that has an owner is
            // for the workflows its agent works in; handing work over is
            // for anyone.
            if let Step::Keep(k) = s {
                let (queue, what) = match &k.op {
                    KeepOp::Take { queue, .. } => (Some(queue), "takes"),
                    KeepOp::Close { queue, .. } => (Some(queue), "closes"),
                    KeepOp::Refuse { queue, .. } => (Some(queue), "refuses"),
                    KeepOp::Move(m) => (m.queue(), "moves"),
                    KeepOp::Hand {
                        from: Some(queue), ..
                    } => (Some(queue), "closes, as handed,"),
                    KeepOp::Mark { queue, work, .. } if !work.helps_only() => {
                        (Some(queue), "says what is to be done with")
                    }
                    _ => (None, ""),
                };
                // A helper adds evidence and comments; nobody else does.
                if let KeepOp::Mark { queue, work, .. } = &k.op {
                    if work.helps_only() {
                        if let Some(d) = f.queue(queue) {
                            if let Some(owner) = &d.owner {
                                let may = agents.contains(owner)
                                    || d.helpers.iter().any(|h| agents.contains(h));
                                if !may && f.agent(owner).is_some() {
                                    out.push((
                                        k.line,
                                        format!(
                                            "`{}` adds to the items of `{queue}`, which `{owner}` owns, and workflow `{w}` is {}: its owner and its helpers (`helped by ...`) add evidence and comments; anyone may hand work in with `add`, `defer` or `hand`",
                                            k.label(),
                                            if agents.is_empty() { "run by no agent".to_string() } else { format!("run by {}", agents.join(", ")) }
                                        ),
                                    ));
                                }
                            }
                        }
                    }
                }
                if let Some(owner) = queue
                    .and_then(|q| f.queue(q))
                    .and_then(|q| q.owner.as_ref())
                {
                    if !agents.contains(owner) && f.agent(owner).is_some() {
                        out.push((
                            k.line,
                            format!(
                                "`{}` {what} the items of `{}`, which `{owner}` owns, and workflow `{w}` is {}: hand the work over with `add` or `defer`, and let `{owner}` take it, or read where it stands with `let s = {}.status(key)`",
                                match &k.op {
                                    KeepOp::Hand { from: Some(from), queue: to, .. } => format!("hand {from} ... to {to}"),
                                    _ => k.label(),
                                },
                                queue.unwrap(),
                                if agents.is_empty() {
                                    "run by no agent".to_string()
                                } else {
                                    format!("run by {}", agents.join(", "))
                                },
                                queue.unwrap()
                            ),
                        ));
                    }
                }
            }
            match s {
                Step::Keep(k) => match &k.op {
                    KeepOp::Note {
                        set: Some(set),
                        name,
                        add,
                        value,
                        ..
                    } => match f.shared(set) {
                        None => out.push((
                            k.line,
                            format!(
                                "`note {set}.{name}`: no shared notes `{set}` (they are declared at the top of a file: `notes {set} {{ {name}: Text = \"\" }}`){}",
                                crate::check::near(set, f.shared_notes.iter().map(|s| s.name.as_str()))
                            ),
                        )),
                        Some(sh) => match sh.notes.iter().find(|n| &n.name == name) {
                            None => out.push((
                                k.line,
                                format!(
                                    "`note {set}.{name}`: `{set}` keeps no such note (it declares {})",
                                    sh.notes.iter().map(|n| n.name.as_str()).collect::<Vec<_>>().join(", ")
                                ),
                            )),
                            Some(d) if *add && takes_out(&d.ty, value) => {
                                out.push((k.line, no_taking_out(&format!("{set}.{name}"))))
                            }
                            Some(d) if *add && !adds(&d.ty) => out.push((
                                k.line,
                                format!("`note {set}.{name} += ...`: only a number, an amount of money, a duration or a list can be added to"),
                            )),
                            _ => {}
                        },
                    },
                    KeepOp::Look { queue, .. } if f.queue(queue).is_none() => out.push((
                        k.line,
                        format!("`{queue}.status(...)`: no queue of that name"),
                    )),
                    KeepOp::Count { queue, .. } if f.queue(queue).is_none() => out.push((
                        k.line,
                        format!("`{queue}.figures()`: no queue of that name"),
                    )),
                    KeepOp::Move(m) => {
                        let q = m.queue().and_then(|q| f.queue(q));
                        if let Some(q) = q.filter(|q| q.people.is_empty()) {
                            out.push((
                                k.line,
                                format!(
                                    "`{}`: `{}` is worked by the program alone, and is in nobody's hands: a queue whose items people take says so, `queue {}: ... for {}`",
                                    k.label(),
                                    q.name,
                                    q.name,
                                    f.roles.first().map_or("clerk", String::as_str)
                                ),
                            ));
                        }
                    }
                    KeepOp::Mark { queue, .. } | KeepOp::Refuse { queue, .. } | KeepOp::Hand { queue, .. }
                        if f.queue(queue).is_none() =>
                    {
                        out.push((
                            k.line,
                            format!(
                                "`{}`: no queue `{queue}`{}",
                                k.label(),
                                crate::check::near(queue, f.queues.iter().map(|q| q.name.as_str()))
                            ),
                        ))
                    }
                    KeepOp::Hand { from: Some(src), queue, .. } => match (f.queue(src), f.queue(queue)) {
                        (Some(a), Some(b)) if a.ty != b.ty => out.push((
                            k.line,
                            format!(
                                "`hand {src} ... to {queue}`: an item of `{src}` is a {}, and `{queue}` carries {}: a handoff carries the same work",
                                crate::expr::type_name(&a.ty),
                                crate::expr::type_name(&b.ty)
                            ),
                        )),
                        (_, Some(b)) if src == queue => out.push((
                            k.line,
                            format!("`hand {src} ... to {}`: an item is handed to another queue than its own", b.name),
                        )),
                        _ => {}
                    },
                    KeepOp::Note {
                        name, add, value, ..
                    } => {
                        if !notes.contains(name) {
                            out.push((
                                k.line,
                                format!(
                                    "`note {name}`: workflow `{w}` keeps no such note (its `notes {{ }}` block declares {})",
                                    if notes.is_empty() {
                                        "none".to_string()
                                    } else {
                                        notes.join(", ")
                                    }
                                ),
                            ));
                        } else if *add {
                            if let Some(d) = f
                                .workflow(w)
                                .and_then(|wf| wf.body.notes.iter().find(|n| &n.name == name))
                            {
                                if takes_out(&d.ty, value) {
                                    out.push((k.line, no_taking_out(name)));
                                } else if !adds(&d.ty) {
                                    out.push((
                                        k.line,
                                        format!("`note {name} += ...`: only a number, an amount of money, a duration or a list can be added to"),
                                    ));
                                }
                            }
                        }
                    }
                    KeepOp::Put { queue, .. } | KeepOp::Close { queue, .. }
                        if f.queue(queue).is_none() =>
                    {
                        out.push((
                            k.line,
                            format!(
                                "`{}`: no queue of that name{}",
                                k.label(),
                                crate::check::near(queue, f.queues.iter().map(|q| q.name.as_str()))
                            ),
                        ));
                    }
                    KeepOp::Put {
                        until: Some(Until::Rule(rule, args)),
                        ..
                    } => match f.rule(rule) {
                        Some(r) if r.params.len() != args.len() => out.push((
                            k.line,
                            format!(
                                "`until {rule}(...)`: the rule takes {} value(s), and {} are given",
                                r.params.len(),
                                args.len()
                            ),
                        )),
                        _ => {}
                    },
                    KeepOp::Take { queue, .. } if f.queue(queue).is_none() => out.push((
                        k.line,
                        format!("`for ... in {queue}.ready`: no queue of that name"),
                    )),
                    _ => {}
                },
                Step::Workflow(inner) => {
                    for n in &inner.body.notes {
                        out.push((
                            n.line,
                            "notes belong to a workflow of the file that a run begins, not to one nested in another".into(),
                        ));
                    }
                    let own = agents_of(&inner.body);
                    let agents = if own.is_empty() { agents.to_vec() } else { own };
                    walk(f, w, &agents, notes, &inner.body.steps, out);
                }
                Step::Run(r) if !r.background => {
                    if let Some(target) = f.workflow(&r.target) {
                        if !target.body.notes.is_empty() {
                            out.push((
                                r.line,
                                format!(
                                    "`run {}`: it keeps notes, which belong to the runs it begins itself: begin it with `spawn`, a schedule or a signal",
                                    r.target
                                ),
                            ));
                        }
                    }
                }
                _ => {}
            }
            for b in s.blocks() {
                walk(f, w, agents, notes, b, out);
            }
        }
    }
    fn declared(b: &Body) -> Vec<String> {
        b.notes.iter().map(|n| n.name.clone()).collect()
    }
    fn agents_of(b: &Body) -> Vec<String> {
        b.agents
            .iter()
            .filter(|a| !a.handed)
            .map(|a| a.name.clone())
            .collect()
    }
    // An agent's tool is played within the run that uses it, as `run` is.
    for (_, full) in f
        .tools
        .iter()
        .filter(|e| e.workflows)
        .flat_map(|e| &e.remote)
    {
        let Some(n) = f.workflow(full).and_then(|w| w.body.notes.first()) else {
            continue;
        };
        out.push((
            n.line,
            format!(
                "`{full}` is offered to an agent as a tool, and keeps notes, which belong to the runs it begins itself: keep them at the top of the file (`notes office {{ ... }}`), where every workflow may read them"
            ),
        ));
    }
    for q in &f.queues {
        for h in &q.helpers {
            if f.agent(h).is_none() {
                out.push((
                    q.line,
                    format!(
                        "queue `{}` is `helped by {h}`, and there is no agent of that name{}",
                        q.name,
                        crate::check::near(h, f.agents.iter().map(|a| a.name.as_str()))
                    ),
                ));
            }
            if q.owner.as_ref() == Some(h) {
                out.push((
                    q.line,
                    format!(
                        "queue `{}`: `{h}` owns it, and does not also help with it",
                        q.name
                    ),
                ));
            }
        }
        if !q.seen.is_empty() && q.people.is_empty() {
            out.push((
                q.line,
                format!(
                    "queue `{}` is `seen by {}` beside those who work it: say who they are too, `for clerk`",
                    q.name,
                    q.seen.join(", ")
                ),
            ));
        }
        for r in q.people.iter().chain(&q.seen) {
            if !f.roles.contains(r) {
                let hint = crate::check::near(r, f.roles.iter().map(String::as_str));
                out.push((
                    q.line,
                    format!(
                        "queue `{}` names `{r}`, and there is no role of that name{hint}: the people who work its items, or look at them, are of the roles of `use roles`",
                        q.name
                    ),
                ));
            }
        }
        if !q.helpers.is_empty() && q.owner.is_none() {
            out.push((
                q.line,
                format!(
                    "queue `{}` is helped by {}, and owned by nobody: helpers help an owner (`owned by ... helped by ...`)",
                    q.name,
                    q.helpers.join(", ")
                ),
            ));
        }
        if let Some((_, Some(to))) = &q.expires {
            let takes = f.queue(to);
            if takes.is_some_and(|t| t.expires.is_some() && t.name != q.name) {
                out.push((
                    q.line,
                    format!(
                        "queue `{}`: what `expires` goes to `{to}`, and there it would expire again: what is in the last of them stays until somebody takes it",
                        q.name
                    ),
                ));
            }
            if to == &q.name || takes.is_none_or(|t| t.ty != q.ty || t.by != q.by) {
                let hint = match takes {
                    None => crate::check::near(to, f.queues.iter().map(|q| q.name.as_str())),
                    Some(_) => String::new(),
                };
                out.push((
                    q.line,
                    format!(
                        "queue `{}`: what `expires` goes to another queue of the same items (`queue {to}: {} by {}`){hint}",
                        q.name,
                        crate::expr::type_name(&q.ty),
                        q.by
                    ),
                ));
            }
        }
        if let Some(owner) = &q.owner {
            if f.agent(owner).is_none() {
                out.push((
                    q.line,
                    format!(
                        "queue `{}` is `owned by {owner}`, and there is no agent of that name: the owner is the agent whose workflows take its items{}",
                        q.name,
                        crate::check::near(owner, f.agents.iter().map(|a| a.name.as_str()))
                    ),
                ));
            }
        }
    }
    if f.type_decl(crate::ast::RECEIVED)
        .is_some_and(|t| t.line != 0)
        && crate::attributes::is_read(f)
    {
        out.push((
            f.type_decl(crate::ast::RECEIVED).map_or(0, |t| t.line),
            format!(
                "type `{}` is the language's own where a workflow listens for signals, or reads `received(...)`: what `received` holds. Choose another name",
                crate::ast::RECEIVED
            ),
        ));
    }
    let hop = f.type_decl(crate::attributes::HOP);
    if hop.is_some_and(|t| t.line != 0)
        && crate::attributes::is_read(f)
        && f.asked.contains(crate::attributes::READS_TRAIL)
    {
        let line = hop.map_or(0, |t| t.line);
        out.push((line, "type `Hop` is the language's own where a program reads `received(...).trail`: a line of it. Choose another name".into()));
    }
    let asks = crate::memory::asks(f);
    let pressing = asks.iter().any(|a| a.press.priority.is_some());
    for (own, what) in [
        (crate::ast::ITEM_STATUS, "what `queue.status(key)` answers"),
        (crate::ast::PRIORITY, "an item's priority"),
        (crate::ast::FIGURES, "what `queue.figures()` answers"),
    ] {
        if f.type_decl(own).is_some_and(|t| t.line != 0)
            && (!f.queues.is_empty() || pressing && own == crate::ast::PRIORITY)
        {
            out.push((
                f.type_decl(own).map_or(0, |t| t.line),
                format!(
                    "type `{own}` is the language's own where a program carries work: {what}. Choose another name"
                ),
            ));
        }
    }
    // Shared notes: one name for one thing.
    let mut sets = std::collections::HashSet::new();
    for set in &f.shared_notes {
        if !sets.insert(&set.name) {
            out.push((
                set.line,
                format!("shared notes `{}` are declared twice", set.name),
            ));
        }
        let n = &set.name;
        if f.workflow(n).is_some()
            || f.queue(n).is_some()
            || f.metric(n).is_some()
            || f.signal(n).is_some()
            || f.memory(n).is_some()
            || f.session(n).is_some()
            || f.texts.iter().any(|t| &t.name == n)
            || f.context.iter().any(|c| c == n)
            || matches!(n.as_str(), "today" | "started" | "result" | "tenant")
            || f.workflows.iter().any(|w| {
                w.params.iter().any(|p| &p.name == n) || w.body.notes.iter().any(|x| &x.name == n)
            })
        {
            out.push((
                set.line,
                format!(
                    "shared notes `{n}`: the name is also a workflow, a queue, a figure, a signal, a memory, an input or a note: choose another (the board keeps them under it, beside each workflow's own)"
                ),
            ));
        }
        let mut names = std::collections::HashSet::new();
        for note in &set.notes {
            if !names.insert(&note.name) {
                out.push((
                    note.line,
                    format!("shared notes `{n}` keep two notes named `{}`", note.name),
                ));
            }
        }
    }
    for w in &f.workflows {
        let notes = declared(&w.body);
        let mut names = std::collections::HashSet::new();
        for n in &w.body.notes {
            if !names.insert(&n.name) {
                out.push((
                    n.line,
                    format!("workflow `{}` keeps two notes named `{}`", w.name, n.name),
                ));
            }
            if w.params.iter().any(|p| p.name == n.name)
                || f.metric(&n.name).is_some()
                || matches!(n.name.as_str(), "today" | "started")
            {
                out.push((
                    n.line,
                    format!(
                        "note `{}` is also an input, a metric or one of the language's own names: choose another name",
                        n.name
                    ),
                ));
            }
        }
        walk(
            f,
            &w.name,
            &agents_of(&w.body),
            &notes,
            &w.body.steps,
            &mut out,
        );
        for l in &w.body.ready_listens {
            if let Some(owner) = f.queue(&l.queue).and_then(|q| q.owner.as_ref()) {
                if !agents_of(&w.body).contains(owner) && f.agent(owner).is_some() {
                    out.push((
                        l.line,
                        format!(
                            "`on ready {}`: `{owner}` owns `{}`, and `{}` is not run by it: a run begun by ready work is there to take it",
                            l.queue, l.queue, w.name
                        ),
                    ));
                }
            }
            if f.queue(&l.queue).is_none() {
                out.push((
                    l.line,
                    format!(
                        "`on ready {}`: no queue of that name{}",
                        l.queue,
                        crate::check::near(&l.queue, f.queues.iter().map(|q| q.name.as_str()))
                    ),
                ));
            }
            if !f.roles.contains(&l.role) {
                out.push((
                    l.line,
                    format!("`on ready {}`: role `{}` is not declared", l.queue, l.role),
                ));
            }
            if w.params.iter().any(|p| p.default.is_none()) {
                out.push((
                    l.line,
                    format!(
                        "`on ready {}`: a run begun by ready work is given no inputs, so every input of `{}` needs a default",
                        l.queue, w.name
                    ),
                ));
            }
        }
    }
    out
}

/// The handoffs whose time has passed, escalated now (each once): what
/// `leash serve` does at each look, `leash tick` when asked, and a run
/// before it takes work.
pub fn escalate_now(board: &dyn crate::board::Board, now: u64) -> Result<Vec<Value>, String> {
    let got = crate::board::kept(board, "", &Op::Escalate, now)?;
    Ok(got.as_array().cloned().unwrap_or_default())
}

/// What comes with a signal that a queue says of one of its items: it goes on
/// from where the item had been.
pub fn comes_with(said: &Value) -> crate::inbox::About {
    crate::inbox::About {
        trail: said["trail"].as_array().cloned().unwrap_or_default(),
        ..Default::default()
    }
}

/// Says the signals of the times that have passed, each once: `say` gives
/// back whether it is done with. One that cannot be said now is said at the
/// next look, under the same id.
pub fn say_late(
    board: &dyn crate::board::Board,
    now: u64,
    mut say: impl FnMut(&Value) -> bool,
) -> Result<(), String> {
    let all = crate::board::kept(board, "", &Op::Unsaid, now)?;
    for s in all.as_array().into_iter().flatten() {
        if !say(s) {
            continue;
        }
        let of = |k: &str| s[k].as_str().unwrap_or("").to_string();
        let op = Op::Said {
            queue: of("queue"),
            id: of("item"),
            signal: of("id"),
        };
        crate::board::kept(board, "", &op, now)?;
    }
    Ok(())
}

/// When the next time of a handoff passes: a day by which it is to be taken,
/// or to be done.
pub fn next_term_of(board: &dyn crate::board::Board, now: u64) -> Option<u64> {
    let got = crate::board::kept(board, "", &Op::Terms, now).ok()?;
    got.as_u64()
}

/// Where an item stands in the order `.ready` takes: its priority, its due
/// moment (none last), the order it was first carried in.
///
/// Before all of it, an item no run has failed on comes ahead of one that
/// was: what cannot be done does not stand before what can.
pub fn order(item: &Value) -> (u64, usize, u64, u64) {
    let p = item["priority"].as_str().unwrap_or("normal");
    let rank = crate::ast::PRIORITIES
        .iter()
        .position(|x| *x == p)
        .unwrap_or(2);
    (
        item["failed"].as_u64().unwrap_or(0),
        rank,
        item["due"].as_u64().unwrap_or(u64::MAX),
        item["seq"].as_u64().unwrap_or(0),
    )
}

/// What a program reads of a queue's figures (`q.figures()`): the type
/// `CarriedFigures`.
pub fn program_figures(f: &Value) -> Value {
    let mut out = serde_json::Map::new();
    for (k, _) in FIGURE_FIELDS {
        out.insert(k.into(), json!(f[k].as_u64().unwrap_or(0)));
    }
    Value::Object(out)
}

/// The fields of `CarriedFigures`, each a whole number.
pub const FIGURE_FIELDS: [(&str, &str); 17] = [
    ("open", "items ready, deferred or taken"),
    ("ready", "items ready"),
    ("ready_urgent", "items ready whose priority is urgent"),
    ("ready_high", "items ready whose priority is high"),
    ("ready_normal", "items ready whose priority is normal"),
    ("ready_low", "items ready whose priority is low"),
    ("taken", "items held by runs"),
    ("done", "items closed done"),
    ("blocked", "items closed blocked"),
    ("aside", "open items set aside after runs failed on them"),
    ("overdue", "open items past their due moment"),
    (
        "reopened",
        "times items were opened again after being closed",
    ),
    ("escalated", "times a handoff's time passed"),
    ("handed_in", "items handed in by another queue or workflow"),
    ("take_minutes", "mean minutes from carried to first taken"),
    ("close_minutes", "mean minutes from carried to closed"),
    ("accept_minutes", "mean minutes from handed to taken"),
];

/// An escalation, in words.
pub fn escalation_line(e: &Value) -> String {
    if e["late"] == "release" {
        return format!(
            "given back: `{}` of `{}`, {}",
            e["id"].as_str().unwrap_or(""),
            e["queue"].as_str().unwrap_or(""),
            e["message"].as_str().unwrap_or("")
        );
    }
    let told = match e["notify"].as_str().filter(|n| !n.is_empty()) {
        Some(n) => format!("; {n} told: {}", e["message"].as_str().unwrap_or("")),
        None => String::new(),
    };
    let said = match e["signal"].as_str() {
        Some(s) => format!("; signal `{s}` said"),
        None => String::new(),
    };
    if e["late"] == EXPIRED {
        return format!(
            "expired: `{}` of `{}`, taken by nobody in time{}{told}{said}",
            e["id"].as_str().unwrap_or(""),
            e["queue"].as_str().unwrap_or(""),
            match e["to"].as_str() {
                Some(to) => format!("; it is in `{to}` now"),
                None => String::new(),
            }
        );
    }
    format!(
        "escalated: `{}` of `{}`, {} by {}, {}{told}{said}",
        e["id"].as_str().unwrap_or(""),
        e["queue"].as_str().unwrap_or(""),
        match e["late"] == "due" {
            true => "added",
            false => "handed",
        },
        e["by"].as_str().unwrap_or("?"),
        if e["late"] == "accept" {
            "not taken in time"
        } else {
            "not done in time"
        },
    )
}

/// The rules some `defer ... until rule(...)` of the program asks.
pub fn until_rules(f: &File) -> std::collections::HashSet<String> {
    use crate::ast::{KeepOp, Step, Until};
    fn walk(steps: &[Step], out: &mut std::collections::HashSet<String>) {
        for s in steps {
            match s {
                Step::Keep(k) => {
                    if let KeepOp::Put {
                        until: Some(Until::Rule(name, _)),
                        ..
                    } = &k.op
                    {
                        out.insert(name.clone());
                    }
                }
                Step::Workflow(w) => walk(&w.body.steps, out),
                _ => {}
            }
            for b in s.blocks() {
                walk(b, out);
            }
        }
    }
    let mut out = std::collections::HashSet::new();
    for w in &f.workflows {
        walk(&w.body.steps, &mut out);
    }
    out
}

/// Carries out what a program's policy says of what is kept (`keep notes`,
/// `keep carried`, `redact`) on a board. Answers what it dropped and
/// scrubbed. With `dry`, nothing is changed.
pub fn sweep(
    board: &dyn crate::board::Board,
    rules: &crate::retention::Rules,
    now: u64,
    dry: bool,
) -> Result<Value, String> {
    let op = rules.kept_op();
    if dry {
        // On a copy: the same arithmetic, written nowhere.
        let mut copy = Value::Null;
        board.keep(&mut |doc| {
            copy = doc.clone();
            Ok(Value::Null)
        })?;
        return apply(&mut copy, "", &op, now);
    }
    crate::board::kept(board, "", &op, now)
}

/// The last time an item of `queue` that is ready (or deferred and due) was
/// added or changed, in ms: its creation, or the latest of its history that
/// is not a run taking it or letting it go. A listener whose runs keep
/// failing is held back (`serve`), and is let go at once by work newer than
/// its last run: something the failed runs never saw. What those runs did
/// themselves (`failed_runs`, by their ids) is not such work: a run that puts
/// its item back and fails would let itself go again for ever.
pub fn ready_changed(
    board: &dyn crate::board::Board,
    queue: &str,
    now: u64,
    failed_runs: &[String],
    begins: &dyn Fn(&Value) -> bool,
) -> u64 {
    let Ok(items) = crate::board::kept(
        board,
        "",
        &Op::Items {
            queue: queue.to_string(),
        },
        now,
    ) else {
        return 0;
    };
    items
        .as_array()
        .into_iter()
        .flatten()
        .filter(|i| match i["state"].as_str() {
            Some("ready" | "deferred") => due(&i["until"], now).unwrap_or(false) && begins(i),
            _ => false,
        })
        .map(|i| {
            let history = || i["history"].as_array().into_iter().flatten();
            let own = |h: &Value| failed_runs.iter().any(|r| h["run"] == r.as_str());
            let touched = history()
                .filter(|h| {
                    !matches!(
                        h["event"].as_str(),
                        Some("taken" | "released" | "failed" | "set aside" | "accepted")
                    )
                })
                .filter(|h| !own(h))
                .filter_map(|h| h["at"].as_u64())
                .max()
                .unwrap_or(0);
            let created = i["created"].as_u64().unwrap_or(0);
            if history().any(|h| h["at"] == created && own(h)) {
                touched
            } else {
                created.max(touched)
            }
        })
        .max()
        .unwrap_or(0)
}

/// One more run took it and closed it not, though it did not fail: counted
/// once for a run, however often it let go of it.
fn left_open(it: &mut Value, run: &str) {
    if it["let_go_by"] == run {
        return;
    }
    // Uncounted so far, its attempts hold this one.
    let n = it["let_go"].as_u64().map(|n| n + 1);
    it["let_go"] = json!(n.unwrap_or_else(|| let_go(it)));
    it["let_go_by"] = json!(run);
}

/// How many times runs that ended well took an item and closed it not. One
/// carried before this was counted is read by how often it was taken.
fn let_go(item: &Value) -> u64 {
    item["let_go"]
        .as_u64()
        .unwrap_or_else(|| item["attempts"].as_u64().unwrap_or(0))
}

/// Whether this listener begins a run for an item that is ready: not where it
/// skips it, nor where nobody is to take it any more. A condition that fails
/// lets it begin: the run says why.
pub fn begins_for(file: &File, l: &crate::ast::ReadyListen, item: &Value, now: u64) -> bool {
    if expired(item, now) {
        return false;
    }
    let (Some((name, cond, _)), Some(q)) = (&l.skip, file.queue(&l.queue)) else {
        return true;
    };
    let seen = seen_as(file, q, item, now);
    crate::testing::eval_in(file, cond, &json!({ name: seen })) != Ok(json!(true))
}

/// What a run is given of an item of this queue.
pub(crate) fn seen_as(file: &File, q: &QueueDecl, item: &Value, now: u64) -> Value {
    let own = crate::testing::own_fields(file, q);
    let owner = q.owner.as_deref().unwrap_or("");
    crate::expr::whole(view_as(item, now, owner, &own), &q.ty, file)
}

/// The workflows that begin when work is ready: each with the role it
/// begins as, for each queue that has an item ready (or whose deferred item
/// is due by the clock) and no run of that workflow already holding one.
/// An item that waits on a rule is not looked at here: a run asks the rule.
pub fn ready_listeners(
    file: &File,
    board: &dyn crate::board::Board,
    now: u64,
) -> Vec<(String, String, String)> {
    ready_and_next(file, board, now).0
}

/// The same, and when the next item of theirs that is put off is ready.
#[allow(clippy::type_complexity)]
pub(crate) fn ready_and_next(
    file: &File,
    board: &dyn crate::board::Board,
    now: u64,
) -> (Vec<(String, String, String)>, Option<u64>) {
    let mut out = vec![];
    let mut next: Option<u64> = None;
    for w in &file.workflows {
        for l in &w.body.ready_listens {
            let Ok(items) = crate::board::kept(
                board,
                "",
                &Op::Items {
                    queue: l.queue.clone(),
                },
                now,
            ) else {
                continue;
            };
            for i in items.as_array().into_iter().flatten() {
                let at = i["until"]["at"].as_u64().filter(|at| *at > now);
                if let ("deferred", Some(at)) = (i["state"].as_str().unwrap_or(""), at) {
                    next = Some(next.map_or(at, |n| n.min(at)));
                }
            }
            let ready = items
                .as_array()
                .into_iter()
                .flatten()
                .any(|i| match i["state"].as_str() {
                    Some("ready" | "deferred") => {
                        let_go(i) < 3
                            && due(&i["until"], now).unwrap_or(false)
                            && begins_for(file, l, i, now)
                    }
                    _ => false,
                });
            if ready {
                out.push((w.name.clone(), l.role.clone(), l.queue.clone()));
            }
        }
    }
    (out, next)
}
