//! Where text that someone outside the program wrote can go.
//!
//! A program says what it does not trust: an input (`email: Text
//! untrusted`), a field of a type (`body: Text untrusted`), what a tool
//! answers (`tool fetch_page(url: Text) -> Text untrusted`). This pass
//! follows such text through the program, name by name, as `flow` follows
//! agents, and refuses two things before anything runs:
//!
//! - a `call` of a tool that acts, given a value the text reached;
//! - a task that reads such text, or a tool that answers it, and is offered
//!   a tool that acts. What a task reads can tell its agent what to call.
//!
//! The control flow of a program is its own, and a model never chooses a
//! step. What is left to the text is the data: the words that go into a
//! reply, an address, an amount. So the rule is about data, and it is the
//! rule of a quarantined model: what a model made while it read untrusted
//! text is untrusted, unless it can only be one of a few values the program
//! wrote down (a `Bool`, a choice type, a record of such). A person's yes to
//! the very call (`approve tool_call` in the policy) lets any value through,
//! and `.vouch("why")` says in words that the program has made one safe.
//!
//! What is not followed: which branch was taken. A value picked among the
//! program's own values (`if`, `match`, `.find`, `.filter`) is the program's
//! even when untrusted text chose the pick, since the choice is among what
//! the program wrote.

use crate::ast::*;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

/// What is known of where a value came from: untrusted as a whole, or in
/// some of its fields.
#[derive(Clone, Default, PartialEq, Debug)]
struct T {
    whole: Option<Rc<str>>,
    fields: BTreeMap<String, T>,
    /// For private data (the pass that follows `pii` and `secret`): which
    /// kinds the whole holds, one bit each (`bit`).
    kinds: u8,
    /// How the text is spotlit, where its source said.
    spot: Option<Spot>,
}

/// Where what the runs of a workflow show is kept, beside what they give.
fn shown_key(workflow: &str) -> String {
    format!("{workflow}.shown")
}

/// One bit for each kind of data a label names: the five kinds the
/// detectors find, and secrets.
fn bit(word: &str) -> u8 {
    match crate::redact::Kind::named(word) {
        Some(k) => {
            1 << crate::redact::KINDS
                .iter()
                .position(|x| *x == k)
                .unwrap_or(0)
        }
        None if word == "secrets" || word == "secret" => 1 << 5,
        None => 0,
    }
}

fn bits_of(l: &Labels) -> u8 {
    l.pii
        .iter()
        .fold(if l.secret { 1 << 5 } else { 0 }, |a, k| a | bit(k))
}

/// The words of the kinds in a set of bits.
pub fn kind_words(bits: u8) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = crate::redact::KINDS
        .iter()
        .enumerate()
        .filter(|(i, _)| bits & (1 << i) != 0)
        .map(|(_, k)| k.single())
        .collect();
    if bits & (1 << 5) != 0 {
        out.push("secret");
    }
    out
}

/// What is called a number, and not a text, where it may not go.
fn is_a_number(t: &Type) -> bool {
    matches!(
        t.solid(),
        Type::Int | Type::Number | Type::Money | Type::Duration
    )
}

impl T {
    fn of(origin: impl Into<String>) -> T {
        T {
            whole: Some(Rc::from(origin.into())),
            ..Default::default()
        }
    }
    fn with(mut self, kinds: u8, spot: Option<Spot>) -> T {
        self.kinds = kinds;
        self.spot = spot;
        self
    }
    /// The kinds of private data anywhere in the value.
    fn all_kinds(&self) -> u8 {
        self.fields
            .values()
            .fold(self.kinds, |a, f| a | f.all_kinds())
    }
    /// The first place untrusted text came in, in this value.
    fn origin(&self) -> Option<String> {
        self.whole
            .as_ref()
            .map(|w| w.to_string())
            .or_else(|| self.fields.values().find_map(T::origin))
    }
    fn is_clean(&self) -> bool {
        self.origin().is_none()
    }
    fn spotlit(&self) -> Option<Spot> {
        self.spot
            .or_else(|| self.fields.values().find_map(T::spotlit))
    }
    /// The same said of the whole: of a value made out of this one, whose
    /// parts are no longer told apart.
    fn melted(&self) -> T {
        T {
            whole: self.origin().map(Rc::from),
            fields: BTreeMap::new(),
            kinds: self.all_kinds(),
            spot: self.spotlit(),
        }
    }
    /// As one part of a value that has several.
    fn under(self, name: impl Into<String>) -> T {
        let mut t = T::default();
        if self != T::default() {
            t.fields.insert(name.into(), self);
        }
        t
    }
    fn join(&mut self, other: &T) {
        if self.whole.is_none() {
            self.whole = other.whole.clone();
        }
        if self.spot.is_none() {
            self.spot = other.spot;
        }
        self.kinds |= other.kinds;
        for (k, v) in &other.fields {
            self.fields.entry(k.clone()).or_default().join(v);
        }
    }
    fn joined(mut self, other: &T) -> T {
        self.join(other);
        self
    }
    /// What reading one field of the value gives.
    fn field(&self, name: &str) -> T {
        let mut out = T {
            whole: self.whole.clone(),
            fields: BTreeMap::new(),
            kinds: self.kinds,
            spot: self.spot,
        };
        if let Some(inner) = self.fields.get(name) {
            out.join(inner);
        }
        out
    }
}

/// A name, what is known of its value, and its type when that is known.
#[derive(Clone, Default)]
struct V {
    t: T,
    ty: Option<Type>,
}

impl V {
    fn clean(ty: Option<Type>) -> V {
        V {
            t: T::default(),
            ty,
        }
    }
}

/// What a program says of a tool.
struct Info {
    full: String,
    acts: bool,
    untrusted: bool,
    /// The kinds of private data its answer holds, and how its answer is
    /// spotlit.
    kinds: u8,
    spot: Option<Spot>,
    /// The kinds the type of its answer holds in its fields: what is read of
    /// the answer is read field by field, but a task that is offered the
    /// tool is told the answer can bring them.
    typed: u8,
    /// The program says what the tool is.
    said: bool,
}

/// How deep a type is followed into those it holds: one that holds itself has
/// no end.
const DEEP: usize = 12;

struct Taint<'f> {
    f: &'f File,
    /// Who sums up what the agent of a task reads.
    sums: crate::condense::Sums<'f>,
    /// A value that says nothing (one of a few names) is followed as well:
    /// it still chooses.
    chooses: bool,
    /// The workflows' inputs: what comes in from outside, and from `run`.
    params: HashMap<(String, String), T>,
    /// What each signal has been said with, by an `emit` or a `watch`: what a
    /// run that waits for it receives.
    signals: HashMap<String, T>,
    /// What each workflow hands back.
    rets: HashMap<String, T>,
    /// What each workflow may fail with: a reason holds what a tool or a
    /// service answered.
    fails: HashMap<String, T>,
    /// The same, of the steps gone through so far in what is being read.
    met: T,
    changed: bool,
    /// The `stages` whose steps are looked at, the innermost last.
    stands_in: Vec<&'f Stages>,
    /// The last round says what is wrong; the rounds before only learn.
    report: bool,
    errs: Vec<String>,
    /// For the workflow being read.
    wf: String,
    /// What the workflow whose steps are read says it gives.
    out: Option<Type>,
    vars: HashMap<String, V>,
    /// What the agents of the workflows around read: their given values.
    ambient: Vec<T>,
    line: usize,
    depth: usize,
    /// Every field name that some type marks untrusted.
    marked: HashSet<String>,
    /// This pass follows private data (`pii`, `secret`), not untrusted text.
    private: bool,
    /// What each task read, for the passes that look at it afterwards.
    facts: Vec<Fact>,
    /// The agents whose workflows are being read, innermost last.
    agents: Vec<Option<String>>,
    /// Where untrusted text reaches a tool that acts on the word of a rule
    /// of the policy: the line of the task or step, and the tool.
    relied: HashSet<(usize, String)>,
    /// The `may change` lines already refused.
    bounds_said: HashSet<usize>,
}

/// What one task read and was offered: for the lint of a task that can
/// leak, and for what the engine spotlights.
#[derive(Clone, Debug)]
pub struct Fact {
    pub line: usize,
    pub workflow: String,
    pub task: String,
    /// What it read that came in as the pass follows, and where from.
    pub read: Option<String>,
    pub kinds: u8,
    /// The tools it is offered, by their full names.
    pub tools: Vec<String>,
    pub sources: Vec<crate::hardening::Source>,
}

/// Whether the program says anything of untrusted text at all.
pub fn used(f: &File) -> bool {
    f.workflows
        .iter()
        .any(|w| w.params.iter().any(|p| p.untrusted))
        || f.types.iter().any(|t| {
            // The language's own, of what comes with a signal: where it is read.
            let own = [crate::ast::RECEIVED, crate::attributes::HOP];
            let made = t.line == 0 && own.contains(&t.name.as_str());
            !t.untrusted.is_empty() && (!made || crate::attributes::from_senders(f))
        })
        || f.tools
            .iter()
            .flat_map(|e| e.apis.iter().chain(&e.contracts))
            .any(|c| c.untrusted)
        || f.tools.iter().any(|e| !e.untrusted.is_empty())
        // What a tool answers as knowledge, and what a conversation holds.
        || f.knowledge.iter().any(|k| k.tool.is_some())
        || !f.sessions.is_empty()
        || f.agents.iter().any(|a| a.quarantined)
        // What another service passes on, strangers wrote.
        || !f.webhooks.is_empty()
        // What an agent of another program asks.
        || crate::memory::tasks(f).iter().any(|t| t.questions.is_some())
}

/// Whether the program labels anything as personal data or a secret.
pub fn private_used(f: &File) -> bool {
    f.workflows
        .iter()
        .any(|w| w.params.iter().any(|p| p.labels.private()))
        || f.types
            .iter()
            .any(|t| t.labels.iter().any(|(_, l)| l.private()))
        || f.tools
            .iter()
            .flat_map(|e| e.apis.iter().chain(&e.contracts))
            .any(|c| c.labels.private())
}

/// Whether a tool changes something outside the program, by what its
/// contract says: `acts`; `once`; an api tool that is not a `get` (the call
/// of a gRPC service, too), unless it `reads`.
pub fn acts(c: &ApiTool) -> bool {
    if c.reads {
        return false;
    }
    // Any method but those that only ask is one that acts: `method "PURGE"`.
    let asks = c.only_asks() || c.is_asked();
    let no_request = matches!(c.method.as_str(), "" | "sql" | "operation");
    c.acts || c.once || !(asks || no_request)
}

pub fn analyze(f: &File) -> Vec<String> {
    let mut errs = if signs_in(f) { whose(f) } else { vec![] };
    if used(f) {
        errs.extend(run(f, false).0);
    }
    if private_used(f) || crate::data_policy::said(f) {
        errs.extend(leaks(f));
    }
    errs.sort_by_key(|e| {
        e.strip_prefix("line ")
            .and_then(|r| r.split(':').next())
            .and_then(|n| n.parse::<usize>().ok())
            .unwrap_or(0)
    });
    errs.dedup();
    errs
}

/// What the refusal of a `connect` for somebody an outsider named says.
const ON_WHOSE: &str = "whose account the run acts on";

/// Whether a run of the program acts on people's own accounts.
fn signs_in(f: &File) -> bool {
    f.tools
        .iter()
        .any(|e| e.oauth.as_ref().is_some_and(|o| o.each))
}

/// The program with every input a stranger fills marked untrusted: all of a
/// workflow whose door is `open`, and of one people sign in to, those that
/// are not read from who they are (`claims`), where `signed`.
fn by_strangers(f: &File, signed: bool) -> Option<File> {
    let mut g = f.clone();
    let mut any = false;
    for w in &mut g.workflows {
        let doors = (w.body.exposes.iter()).chain(w.body.routes.iter().map(|r| &r.door));
        let doors: Vec<_> = doors.cloned().collect();
        let fills = |input: &str| {
            let its = |d: &crate::ast::Expose| {
                d.open || (signed && d.signed_in.is_some() && !d.knows(input))
            };
            doors.iter().any(its)
        };
        for p in w.params.iter_mut().filter(|p| !p.untrusted) {
            if fills(&p.name) {
                (p.untrusted, any) = (true, true);
            }
        }
    }
    any.then_some(g)
}

/// Every `connect` for somebody whom a stranger names: the run would act on
/// the account of whomever they like. Whatever the type: a number, or one of
/// a few names, chooses as well as a text does.
fn whose(f: &File) -> Vec<String> {
    let Some(g) = by_strangers(f, true) else {
        return vec![];
    };
    let mut errs = run_as(&g, false, true).0;
    errs.retain(|e| e.contains(ON_WHOSE));
    for e in &mut errs {
        *e = e.replace(
            "marked untrusted",
            "which whoever calls it writes as they like",
        );
    }
    errs
}

/// Where what anyone may write reaches a tool that acts: the text a workflow
/// is given at an address that is `open`, and that the program does not mark.
/// Each with its line, for a program the compiler accepts.
pub fn from_anyone(f: &File) -> Vec<(usize, String)> {
    let Some(g) = by_strangers(f, false) else {
        return vec![];
    };
    let parts = |e: String| {
        let (n, said) = e.strip_prefix("line ")?.split_once(": ")?;
        let said = said.split(". ").next()?;
        said.contains("the input `").then(|| {
            (
                n.parse().ok(),
                said.replace("marked untrusted", "which anyone may write (`open: yes`)"),
            )
        })
    };
    let mut out: Vec<(usize, String)> = run(&g, false)
        .0
        .into_iter()
        .filter_map(parts)
        .filter_map(|(n, said)| Some((n?, said)))
        .collect();
    out.sort();
    out.dedup();
    out
}

/// The pass over the program, following untrusted text (`private` false) or
/// private data (`private` true): what it refuses, and what each task read.
fn run(f: &File, private: bool) -> (Vec<String>, Vec<Fact>) {
    run_as(f, private, false)
}

fn run_as(f: &File, private: bool, chooses: bool) -> (Vec<String>, Vec<Fact>) {
    let mut t = Taint {
        f,
        sums: crate::condense::Sums::new(f),
        chooses,
        params: HashMap::new(),
        signals: HashMap::new(),
        rets: HashMap::new(),
        fails: HashMap::new(),
        met: T::default(),
        changed: false,
        stands_in: vec![],
        report: false,
        errs: vec![],
        wf: String::new(),
        out: None,
        vars: HashMap::new(),
        ambient: vec![],
        line: 0,
        depth: 0,
        marked: f
            .types
            .iter()
            .flat_map(|d| {
                d.fields
                    .iter()
                    .filter(|(n, _)| source_of(private, d, n).is_some())
                    .map(|(n, _)| n.clone())
            })
            .collect(),
        private,
        facts: vec![],
        agents: vec![],
        relied: HashSet::new(),
        bounds_said: HashSet::new(),
    };
    for w in &f.workflows {
        for p in &w.params {
            if let Some((kinds, spot)) = param_source(private, p) {
                t.params.insert(
                    (w.name.clone(), p.name.clone()),
                    T::of(format!(
                        "the input `{}` of `{}`, marked {}",
                        p.name,
                        w.name,
                        if private { "private" } else { "untrusted" }
                    ))
                    .with(kinds, spot),
                );
            }
        }
    }
    for _ in 0..12 {
        t.changed = false;
        t.round();
        if !t.changed {
            break;
        }
    }
    t.report = true;
    t.facts.clear();
    t.round();
    RELIED.with(|r| *r.borrow_mut() = std::mem::take(&mut t.relied));
    (t.errs, t.facts)
}

thread_local! {
    /// What the last pass found the rules let through: read by `relied`.
    static RELIED: std::cell::RefCell<HashSet<(usize, String)>> = Default::default();
}

/// Where untrusted text reaches a tool that acts, let through on the word
/// of an adjustable rule of the policy (its `ask`, or a setting a role made
/// under an `even untrusted` bound): the line of the task or step, and the
/// tool. The engine marks those calls on the journal.
pub fn relied(f: &File) -> HashSet<(usize, String)> {
    if !used(f) || f.autonomy_rules.is_empty() {
        return HashSet::new();
    }
    run(f, false);
    RELIED.with(|r| std::mem::take(&mut *r.borrow_mut()))
}

fn approve_line(f: &File, full: &str) -> bool {
    f.policy
        .iter()
        .any(|p| matches!(p, Policy::Approve(pattern, ..) if tool_matches(pattern, full)))
}

/// What the rules of the program's policy say of calls to `full` that
/// carry text from outside.
#[derive(Debug, Clone, PartialEq)]
pub enum RuleWay {
    /// No rule asks for every call.
    Nothing,
    /// A rule asks a person for every call, or lets calls go otherwise
    /// only where its arm, or the bound of a role, says `even untrusted`.
    Person(String),
    /// A rule would ask for every call, but a bound lets a role loosen it
    /// without saying `even untrusted`: the line, the rule, the bound.
    Bound(usize, String, String),
}

pub fn rule_way(f: &File, full: &str) -> RuleWay {
    let mut out = RuleWay::Nothing;
    for r in f
        .autonomy_rules
        .iter()
        .filter(|r| r.agent.is_none() && r.covers(f, full))
    {
        let arms: Vec<&RuleArm> = r.arms_for(full);
        // A call the code lets go alone carries what it carries, unless the
        // rule says in so many words that it may.
        if arms.is_empty()
            || arms.iter().any(|a| a.level.rank() < 2 && !a.untrusted)
            || arms.iter().all(|a| a.level.rank() < 2)
        {
            continue;
        }
        let loosened = arms.iter().any(|a| !a.always && a.level != Level::Never);
        let bad = r
            .bounds
            .iter()
            .find(|b| loosened && b.applies(full) && b.up_to.rank() < 2 && !b.untrusted);
        match bad {
            None => return RuleWay::Person(r.name.clone()),
            Some(b) if out == RuleWay::Nothing => {
                out = RuleWay::Bound(
                    b.line,
                    r.name.clone(),
                    format!("{} may change it {}", b.role, b.said()),
                )
            }
            Some(_) => {}
        }
    }
    out
}

/// Where a rule asks a person of some calls to `full` and lets the others go:
/// how the program says that those may go even so.
fn some_asked(f: &File, full: &str) -> String {
    let rules = f.autonomy_rules.iter().filter(|r| r.agent.is_none());
    for r in rules.filter(|r| r.covers(f, full)) {
        let arms = r.arms_for(full);
        let loose = arms.iter().find(|a| a.level.rank() < 2 && !a.untrusted);
        if let (Some(a), true) = (loose, arms.iter().any(|a| a.level.rank() >= 2)) {
            let arm = format!("{} {}", a.level.word(), a.src());
            let arm = match &a.when {
                Some(w) if a.tools.is_empty() => format!("{} when {}", a.level.word(), w.1),
                _ => arm,
            };
            return format!(
                ". Rule `{}` asks a person of some of these calls: where that is enough, say so on the arm that lets the others go: `{arm} even untrusted`",
                r.name
            );
        }
    }
    String::new()
}

/// A person says yes to each call: an `approve` line, or a rule that asks.
fn approved_in(f: &File, full: &str) -> bool {
    approve_line(f, full) || matches!(rule_way(f, full), RuleWay::Person(_))
}

/// The bit a kind of data stands for.
fn dbit(k: crate::data_policy::DataKind) -> u8 {
    match k {
        crate::data_policy::DataKind::Pii(p) => bit(p.word()),
        crate::data_policy::DataKind::Secret => 1 << 5,
    }
}

/// What marks a field in this pass: private data, or untrusted text. The
/// kinds, and how it is spotlit.
fn source_of(private: bool, d: &TypeDecl, field: &str) -> Option<(u8, Option<Spot>)> {
    let labels = d.labels.iter().find(|(n, _)| n == field).map(|(_, l)| l);
    if private {
        labels.filter(|l| l.private()).map(|l| (bits_of(l), None))
    } else {
        d.untrusted
            .iter()
            .any(|n| n == field)
            .then(|| (0, labels.and_then(|l| l.spot)))
    }
}

fn param_source(private: bool, p: &Param) -> Option<(u8, Option<Spot>)> {
    if private {
        p.labels.private().then(|| (bits_of(&p.labels), None))
    } else {
        p.untrusted.then_some((0, p.labels.spot))
    }
}

/// What each task of the program read of untrusted text, by the line it is
/// written on: the names and the fields the engine spotlights.
pub fn sources(f: &File) -> crate::hardening::Sources {
    let (_, facts) = run(f, false);
    facts.into_iter().map(|x| (x.line, x.sources)).collect()
}

/// The tasks that read private data and untrusted text and are offered a
/// tool that reaches the network, and the calls that give a tool data the
/// policy does not let it have.
fn leaks(f: &File) -> Vec<String> {
    let (mut errs, private) = run(f, true);
    let untrusted = if used(f) { run(f, false).1 } else { vec![] };
    for p in private.iter().filter(|p| p.read.is_some()) {
        let Some(u) = untrusted
            .iter()
            .find(|u| u.line == p.line && u.read.is_some())
        else {
            continue;
        };
        let loose: Vec<(&String, String)> = p
            .tools
            .iter()
            .filter_map(|full| crate::hardening::reaches_network(f, full).map(|h| (full, h)))
            .filter(|(full, _)| !approved_in(f, full))
            .collect();
        if loose.is_empty() {
            continue;
        }
        let names = loose
            .iter()
            .map(|(full, host)| format!("`{full}` (it reaches {host})"))
            .collect::<Vec<_>>()
            .join(" and ");
        errs.push(format!(
            "line {}: task `{}` reads private data ({}) and untrusted text ({}), and is offered {names}. Text from outside can tell the agent to send what it read out through a tool: that takes all three. Have a person approve each call (`approve tool_call {} by <role>` in the `policy`), give the tool to a task that reads one of them, or hand the task only what it needs",
            p.line,
            p.task,
            p.read.clone().unwrap_or_default(),
            u.read.clone().unwrap_or_default(),
            loose[0].0,
        ));
    }
    errs
}

/// A webhook, in a sentence.
fn the(h: &crate::ast::Webhook) -> String {
    match h.heard {
        Some(_) => format!("`{}`", h.what()),
        None => format!("the {}", h.what()),
    }
}

impl<'f> Taint<'f> {
    /// What a webhook brings is untrusted: the service signs that it sent
    /// it, not that nobody else wrote what is in it. A type that marks some
    /// of its fields has said which, and the others are the service's own.
    fn webhooks(&mut self) {
        for h in &self.f.webhooks {
            for l in &h.lines {
                self.wf = h.what();
                self.vars.clear();
                self.ambient.clear();
                self.line = l.line;
                let marked = self.marks(&l.ty).is_some();
                let t = if self.private || marked || self.closed(&l.ty, 0) {
                    T::default()
                } else {
                    T::of(format!("what {} hears", the(h)))
                };
                self.bind(
                    &l.bind,
                    V {
                        t,
                        ty: Some(l.ty.clone()),
                    },
                );
                // Whoever makes an event of this kind chooses its id too.
                let mut with = V::clean(Some(crate::attributes::ty(true)));
                let any = [crate::webhook::EVENTS, crate::webhook::BROKER];
                if any.contains(&h.from.as_str()) && !self.private {
                    let from = format!("the id of what {} hears", the(h));
                    with.t = T::of(from).under("id".to_string());
                }
                let key = crate::attributes::key(&l.signal);
                self.give_signal(&key, &with.t.clone());
                self.bind(&crate::attributes::key(&l.bind), with);
                if let Some(said) = &l.said {
                    self.said_with(&l.signal, said);
                }
                let v = self.ev(&l.value, &mut vec![]);
                self.give_signal(&l.signal, &v.t);
                for (w, how) in self.f.listeners(&l.signal) {
                    if let Some(p) = how.input(w, &l.signal) {
                        self.give(&w.name, &p.name, &v.t);
                    }
                }
            }
        }
    }

    fn round(&mut self) {
        self.webhooks();
        for w in &self.f.workflows {
            self.wf = w.name.clone();
            self.out = Some(w.out_type.clone());
            self.vars.clear();
            self.ambient.clear();
            self.met = T::default();
            for p in &w.params {
                let t = self
                    .params
                    .get(&(w.name.clone(), p.name.clone()))
                    .cloned()
                    .unwrap_or_default();
                let t = if self.closed(&p.ty, 0) {
                    T::default()
                } else {
                    t
                };
                self.vars.insert(
                    p.name.clone(),
                    V {
                        t,
                        ty: Some(p.ty.clone()),
                    },
                );
            }
            // What came with the signals that begin it.
            if !w.body.listens.is_empty() {
                let one =
                    self.comes_with(&mut w.body.listens.iter().flat_map(|l| l.signals()), true);
                for p in crate::attributes::given(w) {
                    let ty = Some(crate::attributes::ty(false));
                    let with = V {
                        t: one.t.clone(),
                        ty,
                    };
                    self.vars.insert(crate::attributes::key(p), with);
                }
                let all = V {
                    t: one.t,
                    ty: one.ty.map(|t| Type::List(Box::new(t))),
                };
                // An input of that name is what is read by it.
                let own = crate::attributes::RECEIVED;
                if !w.params.iter().any(|p| p.name == own) {
                    self.vars.insert(own.to_string(), all);
                }
            }
            // What a run kept for the next one: untrusted when it says so,
            // since a value that was written by someone outside does not
            // become the program's by waiting a day.
            for n in &w.body.notes {
                let t = if n.untrusted && !self.private && !self.closed(&n.ty, 0) {
                    T::of(format!("note `{}`, marked untrusted", n.name))
                } else {
                    T::default()
                };
                self.vars.insert(
                    n.name.clone(),
                    V {
                        t,
                        ty: Some(n.ty.clone()),
                    },
                );
            }
            // Shared notes: each note marked untrusted is an untrusted field
            // of the set's record.
            for set in &self.f.shared_notes {
                let mut t = T::default();
                for n in &set.notes {
                    if n.untrusted && !self.private && !self.closed(&n.ty, 0) {
                        t.fields.insert(
                            n.name.clone(),
                            T::of(format!("note `{}.{}`, marked untrusted", set.name, n.name)),
                        );
                    }
                }
                self.vars.insert(
                    set.name.clone(),
                    V {
                        t,
                        ty: Some(Type::Named(set.type_name())),
                    },
                );
            }
            for l in w.body.when_listens.iter().filter(|l| !l.holds) {
                self.line = l.line;
                if let (None, Some(p)) = (l.memory(self.f), w.params.first()) {
                    let v = self.ev(&l.on, &mut vec![]);
                    self.give(&w.name, &p.name, &v.t);
                }
            }
            let mut ret = T::default();
            self.body(&w.body, &mut ret, &mut None);
            if let Some(out) = &w.out_name {
                if let Some(v) = self.vars.get(out) {
                    ret.join(&v.t.clone());
                }
            }
            if self.closed(&w.out_type, 0) {
                ret = T::default();
            }
            let old = self.rets.entry(w.name.clone()).or_default();
            if *old != ret {
                *old = ret;
                self.changed = true;
            }
            let met = std::mem::take(&mut self.met);
            let old = self.fails.entry(w.name.clone()).or_default();
            if old.is_clean() && !met.is_clean() {
                *old = met;
                self.changed = true;
            }
        }
    }

    fn err(&mut self, line: usize, msg: String) {
        if self.report {
            let msg = crate::attributes::in_words(msg);
            self.errs.push(format!("line {line}: {msg}"));
        }
    }

    // ---- types ----

    /// A type whose values can only be what the program wrote down: a
    /// `Bool`, one of a few texts, and what is made of those alone. Text
    /// that came in cannot be one of these but by being one of the few.
    fn closed(&self, t: &Type, depth: usize) -> bool {
        if depth > DEEP {
            return false;
        }
        match self.f.under(t) {
            // A secret is a name in the run, whatever somebody sent.
            Type::Bool | Type::Approval | Type::Agent | Type::Secret => true,
            Type::List(i) | Type::Optional(i) => self.closed(i, depth + 1),
            // Its keys are texts: what came in may be one.
            Type::Map(_) => false,
            Type::Tuple(parts) => parts.iter().all(|p| self.closed(p, depth + 1)),
            Type::Named(n) => match self.f.type_decl(n) {
                Some(_) if self.chooses => false,
                Some(d) if !d.choices.is_empty() => true,
                Some(d) if !d.variants.is_empty() => d
                    .variants
                    .iter()
                    .all(|v| v.fields.iter().all(|(_, t)| self.closed(t, depth + 1))),
                Some(d) => d.fields.iter().all(|(_, t)| self.closed(t, depth + 1)),
                None => false,
            },
            _ => false,
        }
    }

    /// The first field, in a type or those it holds, that is marked, with
    /// the kinds of private data every marked field of the type holds.
    fn marks(&self, t: &Type) -> Option<(String, u8, Option<Spot>)> {
        self.marks_of(t, &mut vec![])
    }

    /// `seen`: the types looked at already, each once however deep it is, and
    /// though it holds itself.
    fn marks_of(&self, t: &Type, seen: &mut Vec<String>) -> Option<(String, u8, Option<Spot>)> {
        match self.f.under(t) {
            Type::List(i) | Type::Map(i) | Type::Optional(i) => self.marks_of(i, seen),
            Type::Tuple(parts) => {
                let mut found: Option<(String, u8, Option<Spot>)> = None;
                for p in parts {
                    if let Some(m) = self.marks_of(p, seen) {
                        merge_mark(&mut found, m);
                    }
                }
                found
            }
            Type::Named(n) => {
                if seen.contains(n) {
                    return None;
                }
                seen.push(n.clone());
                let d = self.f.type_decl(n)?;
                let mut found: Option<(String, u8, Option<Spot>)> = None;
                for (name, ty) in &d.fields {
                    if self.closed(ty, 0) {
                        continue;
                    }
                    if let Some((kinds, spot)) = source_of(self.private, d, name) {
                        merge_mark(
                            &mut found,
                            (
                                format!(
                                    "the field `{name}` of `{n}`, marked {}",
                                    if self.private { "private" } else { "untrusted" }
                                ),
                                kinds,
                                spot,
                            ),
                        );
                    }
                }
                for (_, ty) in d
                    .fields
                    .iter()
                    .chain(d.variants.iter().flat_map(|v| v.fields.iter()))
                {
                    if let Some(m) = self.marks_of(ty, seen) {
                        merge_mark(&mut found, m);
                    }
                }
                found
            }
            _ => None,
        }
    }

    fn field_type(&self, t: &Type, name: &str) -> Option<Type> {
        // What a vouched value holds is vouched for too, all the way down.
        if t.is_hole() {
            return Some(Type::hole());
        }
        match self.f.solid(t) {
            Type::Named(n) => {
                let d = self.f.type_decl(n)?;
                d.fields
                    .iter()
                    .find(|(f, _)| f == name)
                    .map(|(_, t)| t.clone())
            }
            // `pair.1`: the parts of a tuple go by their places.
            Type::Tuple(parts) => parts.get(name.parse::<usize>().ok()?).cloned(),
            _ => None,
        }
    }

    /// What the names of a pattern stand for: each part of a tuple, or of a
    /// shape of an `enum`, with its own type and its own marks.
    fn taken(&self, p: &Pattern, v: &V, out: &mut Vec<(String, V)>) {
        match p {
            Pattern::Bind(n) => out.push((n.clone(), v.clone())),
            Pattern::Tuple(parts) => {
                for (i, p) in parts.iter().enumerate() {
                    self.taken(p, &self.field_of(v.clone(), &i.to_string()), out);
                }
            }
            Pattern::Variant(name, parts) => {
                let fields = self
                    .f
                    .variant(name)
                    .map(|(_, d)| d.fields.clone())
                    .unwrap_or_default();
                for (i, (named, p)) in parts.iter().enumerate() {
                    let of = match named {
                        Some(n) => fields.iter().find(|(f, _)| f == n),
                        None => fields.get(i),
                    };
                    let part = match of {
                        Some((f, ty)) => V {
                            t: v.t.field(f),
                            ty: Some(ty.clone()),
                        },
                        None => self.unknown(v),
                    };
                    self.taken(p, &part, out);
                }
            }
            Pattern::Wild | Pattern::Lit(_) => {}
        }
    }

    /// The marks a type puts on its values, part by part: what a value carries
    /// into a place whose type does not say what is there (the `T` of a
    /// `Page<T>`).
    fn spelled(&self, t: &Type) -> T {
        self.spelled_in(t, &mut vec![])
    }

    /// `within`: the types it is a part of. One that holds itself is spelled
    /// twice, and then spoken of whole.
    fn spelled_in(&self, t: &Type, within: &mut Vec<String>) -> T {
        let again = |n: &String| within.iter().filter(|w| *w == n).count() > 1;
        if within.len() > DEEP || matches!(t, Type::Named(n) if again(n)) {
            return match self.marks(t) {
                Some((o, kinds, spot)) => T::of(o).with(kinds, spot),
                None => T::default(),
            };
        }
        match self.f.under(t) {
            Type::List(i) | Type::Map(i) | Type::Optional(i) => self.spelled_in(i, within),
            Type::Tuple(parts) => {
                let mut out = T::default();
                for (n, p) in parts.iter().enumerate() {
                    out.join(&self.spelled_in(p, within).under(n.to_string()));
                }
                out
            }
            Type::Named(n) => {
                let Some(d) = self.f.type_decl(n) else {
                    return T::default();
                };
                within.push(n.clone());
                let mut out = T::default();
                let shapes = d.variants.iter().flat_map(|v| v.fields.iter());
                for (name, ty) in d.fields.iter().chain(shapes) {
                    if self.closed(ty, 0) {
                        continue;
                    }
                    let mut part = self.spelled_in(ty, within);
                    if let Some((kinds, spot)) = source_of(self.private, d, name) {
                        let word = if self.private { "private" } else { "untrusted" };
                        part.join(
                            &T::of(format!("the field `{name}` of `{n}`, marked {word}"))
                                .with(kinds, spot),
                        );
                    }
                    out.join(&part.under(name));
                }
                within.pop();
                out
            }
            _ => T::default(),
        }
    }

    /// What goes into a field: its marks, and those of its type where the
    /// field's own says nothing of them.
    fn put(&self, declared: Option<&Type>, v: &V) -> T {
        match (declared, &v.ty) {
            (Some(t), _) if !is_open(t) => self.as_said(t, v),
            (_, Some(ty)) => v.t.clone().joined(&self.spelled(ty)),
            _ => v.t.clone(),
        }
    }

    /// What a value holds once it goes where a type is written. A `Json`
    /// says nothing of the fields of what it was made from: their marks are
    /// then those of all of it.
    fn as_said(&self, declared: &Type, v: &V) -> T {
        match (crate::json::within(declared), &v.ty) {
            (true, Some(ty)) if !crate::json::within(ty) => self.whole(v).melted(),
            _ => v.t.clone(),
        }
    }

    /// A tuple of these: each part keeps its own marks, under its place.
    fn side_by_side(&self, parts: Vec<V>) -> V {
        let mut t = T::default();
        let mut tys = vec![];
        for (n, v) in parts.into_iter().enumerate() {
            let v = match v.ty {
                None => self.unknown(&v),
                Some(_) => v,
            };
            t.join(&v.t.under(n.to_string()));
            // A part whose type is not known here is a part all the same.
            tys.push(v.ty.unwrap_or(Type::Text));
        }
        V {
            t,
            ty: Some(Type::Tuple(tys)),
        }
    }

    /// A value whose type is not followed from here on. The marks of its type
    /// are lost with the type: what it may hold is said of all of it.
    fn unknown(&self, v: &V) -> V {
        V {
            t: self.whole(v).melted(),
            ty: None,
        }
    }

    fn item_type(t: &Option<Type>) -> Option<Type> {
        if t.as_ref().is_some_and(Type::is_hole) {
            return Some(Type::hole());
        }
        match t.as_ref()?.solid() {
            Type::List(i) => Some((**i).clone()),
            _ => None,
        }
    }

    /// What one of its items is: of a map, a key beside its value. Of a value
    /// that is no list, or whose type is not known here, all that it may hold.
    fn item(&self, v: &V) -> V {
        if let Some(ty) = Self::item_type(&v.ty) {
            return V {
                t: v.t.clone(),
                ty: Some(ty),
            };
        }
        match v.ty.as_ref().map(Type::solid) {
            Some(Type::Map(of)) => {
                let key = V {
                    t: names_of(&v.t),
                    ty: Some(Type::Text),
                };
                let value = V {
                    t: v.t.clone(),
                    ty: Some((**of).clone()),
                };
                self.side_by_side(vec![key, value])
            }
            _ => self.unknown(v),
        }
    }

    /// A value taken whole: the text a record spells out holds all of its
    /// fields, marked ones too.
    fn whole(&self, v: &V) -> T {
        let mut t = v.t.clone();
        if t.whole.is_none() {
            if let Some((o, kinds, spot)) = v.ty.as_ref().and_then(|ty| self.marks(ty)) {
                t.whole = Some(Rc::from(o));
                t.kinds |= kinds;
                t.spot = t.spot.or(spot);
            }
        }
        t
    }

    /// Where a value holds marked text that its declared type does not say
    /// it holds: whoever reads it back is told of the fields the type marks,
    /// and of nothing else.
    fn beyond(&self, v: &V, declared: &Type) -> Option<String> {
        // `note seen += one`: an item for a list of them.
        let one = !matches!(v.ty.as_ref().map(Type::solid), Some(Type::List(_)));
        let declared = match declared.solid() {
            Type::List(i) if one => i,
            _ => declared,
        };
        match v.ty.as_ref().is_some_and(|t| alike(t, declared)) {
            true => self.past(&v.t, declared),
            false => self.whole(v).origin(),
        }
    }

    fn past(&self, t: &T, ty: &Type) -> Option<String> {
        if self.closed(ty, 0) {
            return None;
        }
        if let Some(w) = &t.whole {
            return Some(w.to_string());
        }
        match self.f.under(ty) {
            Type::List(i) | Type::Map(i) | Type::Optional(i) => self.past(t, i),
            Type::Named(n) => {
                let Some(d) = self.f.type_decl(n) else {
                    return t.origin();
                };
                let shapes = || d.variants.iter().flat_map(|v| v.fields.iter());
                t.fields.iter().find_map(|(name, part)| {
                    if source_of(self.private, d, name).is_some() {
                        return None;
                    }
                    let of = d.fields.iter().chain(shapes()).find(|(f, _)| f == name);
                    match of {
                        Some((_, ty)) => self.past(part, ty),
                        None => part.origin(),
                    }
                })
            }
            _ => t.origin(),
        }
    }

    // ---- tools ----

    fn info(&self, name: &str) -> Info {
        let full = if name.contains('.') {
            name.to_string()
        } else {
            self.f.full_tool(name).unwrap_or_else(|| name.to_string())
        };
        match self.f.contract(&full) {
            // A workflow offered as a tool answers what it returns: what
            // this pass found its result can hold.
            Some(c) if self.f.offered_workflow(&full).is_some() => {
                let ret = self
                    .f
                    .offered_workflow(&full)
                    .and_then(|w| self.rets.get(&w.name))
                    .cloned()
                    .unwrap_or_default();
                Info {
                    acts: acts(c),
                    untrusted: !ret.is_clean(),
                    kinds: if self.private { ret.all_kinds() } else { 0 },
                    spot: None,
                    typed: 0,
                    said: true,
                    full,
                }
            }
            Some(c) => {
                // What its answer holds, by what it says and by the type it
                // answers.
                let (untrusted, kinds, spot, typed) = if self.private {
                    let out = c.output.as_ref().and_then(|t| self.marks(t));
                    (
                        c.labels.private(),
                        bits_of(&c.labels),
                        None,
                        out.map(|m| m.1).unwrap_or(0),
                    )
                } else {
                    (c.untrusted, 0, c.labels.spot, 0)
                };
                Info {
                    acts: acts(c),
                    untrusted,
                    kinds,
                    spot,
                    typed,
                    said: true,
                    full,
                }
            }
            // A tool its set describes in short (`reads:`, `untrusted:`):
            // what it does and what it answers, and nothing of its type.
            None if self.f.short_contract(&full).is_some() => {
                let (acts, untrusted) = self.f.short_contract(&full).unwrap_or_default();
                Info {
                    acts,
                    untrusted: untrusted && !self.private,
                    kinds: 0,
                    spot: None,
                    typed: 0,
                    said: true,
                    full,
                }
            }
            // A tool the program has not described may do anything, and
            // answer anything.
            None => Info {
                acts: true,
                untrusted: !self.private,
                kinds: 0,
                spot: None,
                typed: 0,
                said: false,
                full,
            },
        }
    }

    /// What reading the answer of a tool is.
    fn answer(&self, info: &Info) -> T {
        if info.untrusted {
            T::of(format!(
                "the answer of `{}`, marked {}",
                info.full,
                if self.private { "private" } else { "untrusted" }
            ))
            .with(info.kinds, info.spot)
        } else {
            T::default()
        }
    }

    /// The words of a check on `e`. `answered` in them is what the tool of a
    /// `check` said: it is read as if whoever reads them had called it.
    fn reads_words(&mut self, e: &Expr, words: Option<&[Part]>, t: &mut T) {
        let Some(words) = words else { return };
        let its = crate::types::ANSWERED;
        let own = self.vars.contains_key(its);
        if let (Some(tool), false) = (crate::expr::checks_in(e).first(), own) {
            let v = self.answered(tool);
            self.vars.insert(its.to_string(), v);
        }
        self.reads(words, t);
        if !own {
            self.vars.remove(its);
        }
    }

    /// A program of the machine is taken to act until its set says that it
    /// does not: the words for that, where one is refused.
    fn only_reads(&self, full: &str) -> String {
        let (set, name) = full.rsplit_once('.').unwrap_or(("", full));
        let set_of = self.f.tools.iter().find(|e| e.cli && e.name == set);
        if set_of.is_some_and(|e| e.image.is_some()) {
            return format!(
                ". A program in a container is taken to act where it can: `tools {set}` gives it a network, a folder it may write in (`root`, `volumes`), `options` or a container that stays (`per run`). With none of these it only reads; or say so, where `{name}` only reads what it is given and prints: `reads: [{name}]`"
            );
        }
        match set_of.is_some() {
            true => format!(
                ". A program listed with `allow` may do anything, and is taken to act: where `{name}` only reads what it is given and prints, say so in `tools {set}`: `reads: [{name}]`"
            ),
            false => String::new(),
        }
    }

    /// What the answer of a tool is made of, beside what the tool says of
    /// it. A program of the machine and a script work on what they are given:
    /// what they print is as much from outside as that was. (The answer of a
    /// service is the service's, whatever it was asked.)
    fn made_of(&self, info: &Info, given: &T) -> T {
        match crate::reply::ends(self.f, &info.full) {
            true => given.clone(),
            false => T::default(),
        }
    }

    /// What a tool answered, for an agent to read.
    fn answered(&self, tool: &str) -> V {
        let info = self.info(tool);
        let t = match info.typed {
            0 => self.answer(&info),
            typed => {
                let from = format!("the answer of `{}`", info.full);
                T::of(from).with(info.kinds | typed, info.spot)
            }
        };
        let ty = self.f.contract(&info.full).and_then(|c| c.output.clone());
        V { t, ty }
    }

    /// A person says yes to each call of the tool. Where it is a rule that
    /// asks, the line is kept: the engine marks those calls.
    fn approved(&mut self, full: &str, line: usize) -> bool {
        if approve_line(self.f, full) {
            return true;
        }
        if matches!(rule_way(self.f, full), RuleWay::Person(_)) {
            if self.report && !self.private {
                self.relied.insert((line, full.to_string()));
            }
            return true;
        }
        false
    }

    /// The refusal of a bound that lets a role loosen, without a person, a
    /// rule that would otherwise be the person's yes to calls carrying
    /// untrusted text. `true`: said.
    fn bound_refused(&mut self, full: &str, what: &str) -> bool {
        let RuleWay::Bound(line, rule, bound) = rule_way(self.f, full) else {
            return false;
        };
        // Said once for each line: the fix is the same for every call.
        if !self.report || !self.bounds_said.insert(line) {
            return true;
        }
        self.err(
            line,
            format!(
                "policy: rule `{rule}`: `{bound}` lets {what} reach `{full}` without a person's yes. The rule asks a person for these calls, and the compiler takes that yes in place of `approve`; this line lets a role make them automatic. If the role's choice is the decision you want for calls that carry text from outside, say so: `{bound} even untrusted` (the journal marks each call that goes out so). Otherwise keep its ceiling at `ask`, or give it a `for` that leaves `{full}` out"
            ),
        );
        true
    }

    // ---- expressions ----

    fn lookup(&self, name: &str, loc: &[(String, V)]) -> Option<V> {
        loc.iter()
            .rev()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.clone())
            .or_else(|| self.vars.get(name).cloned())
    }

    fn block(&mut self, b: &Block, loc: &mut Vec<(String, V)>) -> V {
        let mark = loc.len();
        for (name, e) in &b.lets {
            let v = self.ev(e, loc);
            loc.push((name.clone(), v));
        }
        let v = self.ev(&b.value, loc);
        loc.truncate(mark);
        v
    }

    fn ev(&mut self, e: &Expr, loc: &mut Vec<(String, V)>) -> V {
        let mut v = self.ev_open(e, loc);
        // What can only be one of a few values the program wrote carries
        // nothing of the text that chose it.
        if v.ty.as_ref().is_some_and(|t| self.closed(t, 0)) {
            v.t = T::default();
        }
        v
    }

    fn ev_open(&mut self, e: &Expr, loc: &mut Vec<(String, V)>) -> V {
        match e {
            Expr::Lit(x) => V::clean(match x {
                serde_json::Value::Bool(_) => Some(Type::Bool),
                serde_json::Value::Number(n) if n.is_f64() => Some(Type::Number),
                serde_json::Value::Number(_) => Some(Type::Int),
                serde_json::Value::String(_) => Some(Type::Text),
                _ => None,
            }),
            Expr::Str(parts) => {
                let mut t = T::default();
                for p in parts {
                    if let Part::Expr(x) = p {
                        let v = self.ev(x, loc);
                        t.join(&self.whole(&v));
                    }
                }
                V {
                    t,
                    ty: Some(Type::Text),
                }
            }
            Expr::Var(n) => self.lookup(n, loc).unwrap_or_default(),
            Expr::Field(o, name) => {
                let v = self.ev(o, loc);
                match self.holds(&v.ty, name) {
                    Some(true) => self.field_of(v, name),
                    Some(false) => self.asked(v, name, &[], loc),
                    // Of a value whose type is not known here: whichever it
                    // is, what either carries is carried.
                    None => {
                        let t = self.field_of(v.clone(), name).t;
                        let asked = self.asked(v, name, &[], loc);
                        V {
                            t: t.joined(&asked.t),
                            ty: asked.ty,
                        }
                    }
                }
            }
            Expr::Call(o, method, args) => self.call(o, method, args, loc),
            Expr::Not(x) => {
                self.ev(x, loc);
                V::clean(Some(Type::Bool))
            }
            Expr::Neg(x) => self.ev(x, loc),
            Expr::Binary(l, op, r) => {
                let a = self.ev(l, loc);
                let b = self.ev(r, loc);
                match *op {
                    "==" | "!=" | "<" | ">" | "<=" | ">=" | "&&" | "||" => {
                        V::clean(Some(Type::Bool))
                    }
                    // One or the other, as it is.
                    "??" => {
                        let there = a.ty.map(|t| match t {
                            Type::Optional(t) => *t,
                            t => t,
                        });
                        self.or(V { t: a.t, ty: there }, b)
                    }
                    // Two lists made one: their items are as they were, and
                    // what is read of one is read by its field.
                    "+" | "++" if Self::lists(l, &a) && Self::lists(r, &b) => self.or(a, b),
                    _ => V {
                        t: self.whole(&a).joined(&self.whole(&b)),
                        ty: Self::either(a.ty, b.ty),
                    },
                }
            }
            Expr::Struct(name, items) => {
                let mut t = T::default();
                for it in items {
                    match it {
                        StructItem::Spread(x) => {
                            let v = self.ev(x, loc);
                            t.join(&v.t);
                        }
                        StructItem::Field(n, x) => {
                            let v = self.ev(x, loc);
                            let declared = self
                                .f
                                .type_decl(name)
                                .and_then(|d| d.fields.iter().find(|(f, _)| f == n));
                            let part = self.put(declared.map(|(_, t)| t), &v);
                            if !part.is_clean() {
                                t.fields.entry(n.clone()).or_default().join(&part);
                            }
                        }
                    }
                }
                V {
                    t,
                    ty: Some(Type::Named(name.clone())),
                }
            }
            Expr::List(items) => {
                let mut v = V::default();
                for x in items {
                    let i = self.ev(x, loc);
                    v = self.or(v, i);
                }
                v.ty = v.ty.map(|t| match t.is_hole() {
                    true => t,
                    false => Type::List(Box::new(t)),
                });
                v
            }
            Expr::Tuple(items) => {
                let parts = items.iter().map(|x| self.ev(x, loc)).collect();
                self.side_by_side(parts)
            }
            Expr::Check(tool, args) => {
                let info = self.info(tool);
                let mut given = T::default();
                for (name, x) in args {
                    let v = self.ev(x, loc);
                    let t = self.whole(&v);
                    self.leads(&format!("`check {tool}`"), &info, name, &t, self.line);
                    given.join(&t);
                }
                let ty = self.f.contract(&info.full).and_then(|c| c.output.clone());
                V {
                    t: self.answer(&info).joined(&self.made_of(&info, &given)),
                    ty,
                }
            }
            // What the agent of a task did: whatever it read may be in it.
            Expr::Rule(name, args) if name == crate::expr::WORK => {
                let done = args.first().and_then(|a| match a {
                    Expr::Var(n) => self.vars.get(&crate::expr::work_key(n)),
                    _ => None,
                });
                done.cloned()
                    .unwrap_or_else(|| V::clean(Some(crate::work::ty())))
            }
            Expr::Rule(name, args) | Expr::Agent(AgentRef { name, args, .. }) => {
                let vals: Vec<V> = args.iter().map(|a| self.ev(a, loc)).collect();
                if self.f.rule(name).is_some() {
                    return V::clean(Some(Type::Bool));
                }
                if let Some(d) = self.f.func(name) {
                    return self.inline(d, vals, loc);
                }
                if let Some((decl, shape)) = self.f.variant(name) {
                    let mut t = T::default();
                    for (i, v) in vals.iter().enumerate() {
                        match shape.fields.get(i) {
                            Some((f, ty)) => t.join(&self.put(Some(ty), v).under(f)),
                            None => t.join(&self.whole(v)),
                        }
                    }
                    return V {
                        t,
                        ty: Some(Type::Named(decl.name.clone())),
                    };
                }
                if self.f.agent(name).is_some() {
                    return V::default();
                }
                // One of the language's own (`json_at`, `max`): made of what
                // it is given.
                let mut t = T::default();
                for v in &vals {
                    t.join(&self.whole(v).melted());
                }
                V { t, ty: None }
            }
            Expr::If(c, a, b) => {
                self.ev(c, loc);
                let x = self.block(a, loc);
                let y = self.block(b, loc);
                self.or(x, y)
            }
            Expr::Match(of, arms, _) => {
                let scrutinee = self.ev(of, loc);
                let mut out = V::default();
                for arm in arms {
                    let mark = loc.len();
                    if let Some(p) = arm.pats.first() {
                        self.taken(p, &scrutinee, loc);
                    }
                    if let Some(g) = &arm.guard {
                        self.ev(g, loc);
                    }
                    let v = self.block(&arm.body, loc);
                    loc.truncate(mark);
                    out = self.or(out, v);
                }
                out
            }
        }
    }

    /// What an `fn` gives, read from its body with its inputs as they are
    /// here: it is the program's own, so it picks among the program's values
    /// as an `if` does.
    fn inline(&mut self, d: &FnDecl, vals: Vec<V>, loc: &mut Vec<(String, V)>) -> V {
        if self.depth > 6 {
            let mut t = T::default();
            for v in &vals {
                t.join(&self.whole(v).melted());
            }
            return V {
                t,
                ty: Some(d.out.clone()),
            };
        }
        self.depth += 1;
        let mut inner: Vec<(String, V)> = vec![];
        for (p, v) in d.params.iter().zip(vals) {
            inner.push((
                p.name.clone(),
                V {
                    t: self.as_said(&p.ty, &v),
                    ty: match crate::json::within(&p.ty) {
                        true => Some(p.ty.clone()),
                        false => v.ty.or(Some(p.ty.clone())),
                    },
                },
            ));
        }
        let _ = loc;
        let mut out = self.block(&d.body, &mut inner);
        self.depth -= 1;
        // Of an `fn` for any type (`fn first<T>(...) -> T`), what it gives
        // here is what its body gives; and one that vouches has vouched.
        if out.ty.is_none() {
            out = self.unknown(&out);
        }
        out.t = self.as_said(&d.out, &out);
        if !is_open(&d.out) && !out.ty.as_ref().is_some_and(Type::is_hole) {
            out.ty = Some(d.out.clone());
        }
        out
    }

    /// Whether `name`, written after a value of this type with no brackets, is
    /// a field of it. A method may be written so too (`hits.first`,
    /// `order.to_json`), and what it gives holds what the value holds. None:
    /// the type is not known here.
    fn holds(&self, ty: &Option<Type>, name: &str) -> Option<bool> {
        let method = crate::members::known(name) || crate::members::FIELDS.contains(&name);
        let Some(ty) = ty.as_ref().filter(|t| !matches!(t.solid(), Type::Param(_))) else {
            return (!method).then_some(true);
        };
        if ty.is_hole() {
            return Some(true);
        }
        match self.f.solid(ty) {
            Type::Named(n) => {
                let d = self.f.type_decl(n);
                let has = d.is_some_and(|d| d.fields.iter().any(|(f, _)| f == name));
                Some(has || !method)
            }
            Type::Tuple(_) => Some(!method),
            _ => Some(false),
        }
    }

    fn field_of(&self, v: V, name: &str) -> V {
        let mut t = v.t.field(name);
        let ty = v.ty.as_ref().and_then(|t| self.field_type(t, name));
        match &v.ty {
            Some(ty) => {
                if let Type::Named(n) = self.f.solid(ty) {
                    let src = self
                        .f
                        .type_decl(n)
                        .and_then(|d| source_of(self.private, d, name));
                    if let Some((kinds, spot)) = src {
                        if t.whole.is_none() {
                            t.whole = Some(Rc::from(format!(
                                "the field `{name}` of `{n}`, marked {}",
                                if self.private { "private" } else { "untrusted" }
                            )));
                            t.spot = t.spot.or(spot);
                        }
                        t.kinds |= kinds;
                    }
                }
            }
            // A value whose type is not known by this pass: a field
            // of that name that any type marks is read as marked.
            None if self.marked.contains(name) => {
                t.whole.get_or_insert_with(|| {
                    Rc::from(format!(
                        "a field `{name}`, marked {}",
                        if self.private { "private" } else { "untrusted" }
                    ))
                });
            }
            None => {}
        }
        V { t, ty }
    }

    fn lists(e: &Expr, v: &V) -> bool {
        matches!(&v.ty, Some(Type::List(_))) || matches!(e, Expr::List(items) if items.is_empty())
    }

    /// The type of a value that is one or the other: of two that are not the
    /// same, the one that says more. One vouched for beside one that is not
    /// does not vouch for it.
    /// One value or the other. A `Json` beside a value of a type is a `Json`
    /// that may be either, as the types say (`one_type`).
    fn or(&self, a: V, b: V) -> V {
        let json = [&a, &b]
            .into_iter()
            .find_map(|v| v.ty.clone().filter(crate::json::within));
        if let Some(json) = json {
            return V {
                t: self.as_said(&json, &a).joined(&self.as_said(&json, &b)),
                ty: Some(json),
            };
        }
        // Two types: a list written for a `Json`. The marks of each are of
        // the whole, since one type is kept.
        let two = matches!((&a.ty, &b.ty), (Some(x), Some(y))
            if !x.is_hole() && !y.is_hole() && x.solid() != y.solid());
        V {
            t: match two {
                true => self.whole(&a).joined(&self.whole(&b)),
                false => a.t.joined(&b.t),
            },
            ty: Self::either(a.ty, b.ty),
        }
    }

    fn either(a: Option<Type>, b: Option<Type>) -> Option<Type> {
        match (a, b) {
            (Some(a), b) if a.is_hole() => b,
            (a, Some(b)) if b.is_hole() => a,
            (a, b) => a.or(b),
        }
    }

    fn call(&mut self, o: &Expr, method: &str, args: &[Arg], loc: &mut Vec<(String, V)>) -> V {
        let recv = self.ev(o, loc);
        self.asked(recv, method, args, loc)
    }

    /// What a method of a value gives.
    fn asked(&mut self, recv: V, method: &str, args: &[Arg], loc: &mut Vec<(String, V)>) -> V {
        // As the types pass wrote it, once it knew the value was a map.
        let method = method.strip_prefix("map:").unwrap_or(method);
        if method == "vouch" {
            let said = matches!(args, [Arg::Expr(Expr::Str(p))]
                if p.iter().any(|x| matches!(x, Part::Lit(t) if !t.trim().is_empty()))
                    && p.iter().all(|x| matches!(x, Part::Lit(_))));
            if !said {
                self.err(
                    self.line,
                    "`.vouch` takes the reason, in words, as a text written out: `reply.vouch(\"it holds only the figures its sources give\")`".into(),
                );
            }
            // Whatever it was, the program now says it is safe: the marks of
            // its type no longer hold for it.
            return V::clean(Some(Type::hole()));
        }
        let one = match recv.ty.as_ref().map(Type::solid) {
            Some(Type::Map(v)) if method == "map_values" => V {
                t: recv.t.clone(),
                ty: Some((**v).clone()),
            },
            _ => self.item(&recv),
        };
        let item = one.ty.clone();
        // Each lambda is read with its item, as the items of the list are.
        let mut bodies = vec![];
        let mut exprs = vec![];
        for a in args {
            match a {
                Arg::Lambda(p, body) => {
                    loc.push((p.clone(), one.clone()));
                    bodies.push(self.ev(body, loc));
                    loc.pop();
                }
                Arg::Expr(x) => exprs.push(self.ev(x, loc)),
            }
        }
        let boolean = matches!(
            method,
            "contains"
                | "starts_with"
                | "ends_with"
                | "any"
                | "all"
                | "is_empty"
                | "exists"
                | "is_blank"
                | "has"
                | "map:is_empty"
        ) || method.starts_with("is_");
        if boolean {
            return V::clean(Some(Type::Bool));
        }
        match method {
            // What a `Json` is, and how much of it, is none of its texts.
            "json:kind" => V::clean(Some(Type::Text)),
            "json:bool" => V::clean(Some(Type::Bool)),
            "json:len" => V::clean(Some(Type::Int)),
            // Which of its shapes a value has is one of the program's words.
            "is" => V::clean(Some(Type::Text)),
            // How many there are, and under which names: nothing of the items.
            "len" | "keys"
                if matches!(
                    recv.ty.as_ref().map(Type::solid),
                    Some(Type::List(_) | Type::Map(_))
                ) =>
            {
                let ty = match method {
                    "len" => Type::Int,
                    _ => Type::List(Box::new(Type::Text)),
                };
                V {
                    t: names_of(&recv.t),
                    ty: Some(ty),
                }
            }
            // How many of them, or which place: as much as `len` says.
            "count" | "position"
                if matches!(recv.ty.as_ref().map(Type::solid), Some(Type::List(_))) =>
            {
                V {
                    t: names_of(&recv.t),
                    ty: Some(Type::Int),
                }
            }
            // Items of the list, or values of the map, as they are.
            "values" | "get" | "at" | "flatten" | "enumerate" | "chunks" | "windows" | "slice"
            | "take_last" | "minus" | "intersect" | "union"
                if recv.ty.as_ref().is_some_and(|t| !t.is_hole()) =>
            {
                let ty = recv.ty.clone().unwrap_or_else(Type::hole);
                let list = |t: Type| Type::List(Box::new(t));
                let ty = match (method, ty.solid()) {
                    ("values", Type::Map(v)) => Some(list((**v).clone())),
                    ("get" | "at", Type::Map(v) | Type::List(v)) => Some(Type::Optional(v.clone())),
                    ("flatten", Type::List(l)) => match l.solid() {
                        Type::List(_) => Some((**l).clone()),
                        _ => None,
                    },
                    ("enumerate", Type::List(i)) => {
                        Some(list(Type::Tuple(vec![Type::Int, (**i).clone()])))
                    }
                    ("chunks" | "windows", l @ Type::List(_)) => Some(list(l.clone())),
                    (
                        "slice" | "take_last" | "minus" | "intersect" | "union",
                        l @ Type::List(_),
                    ) => Some(l.clone()),
                    _ => None,
                };
                // An item goes with its place: it is the second of the two.
                let mut t = match (method, &ty) {
                    (_, None) => self.whole(&recv).melted(),
                    ("enumerate", _) => recv.t.under("1"),
                    _ => recv.t,
                };
                // What stands for one that is not there, and another list's
                // items, are among them. A key, or a place, is not.
                let given = match method {
                    "get" => exprs.get(1),
                    "union" => exprs.first(),
                    _ => None,
                };
                if let Some(x) = given {
                    t.join(&self.whole(x));
                }
                V { t, ty }
            }
            // Made from each, one by one, as with `map`.
            "flat_map" | "filter_map" | "sum_by" | "map_values" if !bodies.is_empty() => {
                let mut out = V::default();
                for b in &bodies {
                    out = self.or(out, b.clone());
                }
                if method == "filter_map" {
                    out.ty = out.ty.map(|t| Type::List(Box::new(t.solid().clone())));
                }
                if method == "map_values" {
                    out.t.join(&names_of(&recv.t));
                    out.ty = out.ty.map(|t| Type::Map(Box::new(t)));
                }
                out
            }
            // The items again, beside something else or in two lists.
            "partition" | "group_by" | "zip" | "entries" => {
                let list = |t: &Type| Type::List(Box::new(t.clone()));
                let (first, second) = match (method, &item) {
                    ("partition", Some(i)) => (
                        V {
                            t: recv.t.clone(),
                            ty: Some(list(i)),
                        },
                        V {
                            t: recv.t.clone(),
                            ty: Some(list(i)),
                        },
                    ),
                    ("group_by", Some(i)) => (
                        bodies.first().cloned().unwrap_or_default(),
                        V {
                            t: recv.t.clone(),
                            ty: Some(list(i)),
                        },
                    ),
                    ("zip", Some(i)) => {
                        let other = exprs.first().cloned().unwrap_or_default();
                        (
                            V {
                                t: recv.t.clone(),
                                ty: Some(i.clone()),
                            },
                            match Self::item_type(&other.ty) {
                                Some(ty) => V {
                                    t: other.t,
                                    ty: Some(ty),
                                },
                                None => self.unknown(&other),
                            },
                        )
                    }
                    // `m.entries`: what going through the map gives.
                    _ => {
                        return V {
                            t: one.t,
                            ty: one.ty.map(|t| Type::List(Box::new(t))),
                        }
                    }
                };
                let both = self.side_by_side(vec![first, second]);
                match method {
                    "partition" => both,
                    _ => V {
                        t: both.t,
                        ty: both.ty.map(|t| Type::List(Box::new(t))),
                    },
                }
            }
            // What these give is some of the list's own items, picked by a
            // condition: nothing of what the condition reads is in them.
            "filter" | "find" | "first" | "last" | "take" | "skip" | "reverse" | "unique"
            | "unique_by" | "take_while" | "skip_while" | "sort" | "sort_by" | "max_by"
            | "min_by" => {
                let ty = match method {
                    "find" | "first" | "last" => item.map(|i| Type::Optional(Box::new(i))),
                    _ => recv.ty.clone(),
                };
                match ty {
                    Some(_) => V { t: recv.t, ty },
                    None => self.unknown(&recv),
                }
            }
            // Made from the items one by one: what the body gives.
            "map" => {
                let mut out = V::default();
                for b in &bodies {
                    out = self.or(out, b.clone());
                }
                out.ty = out.ty.map(|i| Type::List(Box::new(i)));
                out
            }
            _ => {
                let mut t = self.whole(&recv);
                for b in &bodies {
                    t.join(&b.t);
                }
                for x in &exprs {
                    t.join(&self.whole(x));
                }
                let ty = match method {
                    "to_json" | "to_text" | "to_xml" | "join" => Some(Type::Text),
                    // Made of what was vouched for alone.
                    _ if recv.ty.as_ref().is_some_and(Type::is_hole) && t.is_clean() => {
                        Some(Type::hole())
                    }
                    _ => None,
                };
                V { t: t.melted(), ty }
            }
        }
    }

    // ---- steps ----

    /// A step that can fail with what `t` says.
    fn may_fail_with(&mut self, t: &T) {
        if !self.private && !t.is_clean() {
            self.met.join(&t.melted());
        }
    }

    /// Why something failed, as a text the program reads.
    fn why_failed(what: &str, met: &T) -> T {
        match met.origin() {
            Some(o) => {
                T::of(format!("{what}, which may be the words of {o}")).with(0, met.spotlit())
            }
            None => T::default(),
        }
    }

    /// What is played once a workflow is over reads why it is, where the
    /// program has no name of its own by that word.
    fn once_over(&mut self, what: &str, plays: impl FnOnce(&mut Self)) {
        let had = self.vars.contains_key(crate::failure::REASON);
        if !had {
            let met = self.fails.get(&self.wf).cloned().unwrap_or_default();
            let t = Self::why_failed(what, &met);
            let ty = Some(Type::Text);
            self.bind(crate::failure::REASON, V { t, ty });
        }
        plays(self);
        if !had {
            self.vars.remove(crate::failure::REASON);
        }
    }

    /// The steps of an `isolated` block, and the list of what it set aside.
    fn set_aside(&mut self, name: &Option<String>, steps: impl FnOnce(&mut Self)) {
        let before = std::mem::take(&mut self.met);
        steps(self);
        if let Some(name) = name {
            let t = Self::why_failed("why an item failed", &self.met);
            self.bind(name, V { t, ty: None });
        }
        self.met.join(&before);
    }

    /// A piece of work with an `on fail` of its own: what it gives, and why
    /// it failed, for `work(...)`.
    fn again(
        &mut self,
        f: &'f crate::ast::For,
        a: &crate::ast::Again,
        ret: &mut T,
        yields: &mut Option<V>,
    ) {
        let before = std::mem::take(&mut self.met);
        let mut acc = f.bind.as_ref().map(|_| V::default());
        match acc.is_some() {
            true => self.steps(&f.steps, ret, &mut acc),
            false => self.steps(&f.steps, ret, yields),
        }
        if let Some(w) = &a.work {
            let t = Self::why_failed("why it failed", &self.met);
            let ty = Some(crate::work::ty());
            self.bind(w, V { t, ty });
        }
        self.met.join(&before);
        if let (Some(name), Some(v)) = (&f.bind, acc) {
            let maybe = |t: Type| match (t, a.skips()) {
                (t @ Type::Optional(_), _) | (t, false) => t,
                (t, true) => Type::Optional(Box::new(t)),
            };
            self.bind(
                name,
                V {
                    t: v.t,
                    ty: v.ty.map(maybe),
                },
            );
        }
    }

    fn body(&mut self, b: &'f Body, ret: &mut T, yields: &mut Option<V>) {
        let mark = self.ambient.len();
        let performer = match b.agents.first() {
            Some(r) if !r.handed => Some(r.name.clone()),
            Some(_) => None,
            None => self.agents.last().cloned().flatten(),
        };
        self.agents.push(performer);
        let mut loc = vec![];
        for r in &b.agents {
            for a in &r.args {
                let v = self.ev(a, &mut loc);
                let t = self.whole(&v);
                self.ambient.push(t);
            }
        }
        // What the workflow's `system` text says is told to every task in it.
        if let Some(parts) = &b.system {
            let mut t = T::default();
            self.reads(parts, &mut t);
            self.ambient.push(t);
        }
        self.steps(&b.steps, ret, yields);
        // The signals its hooks say, of what its steps have made.
        for e in b.hooks.iter().flat_map(crate::ast::Hook::says) {
            self.line = e.line;
            self.once_over("why the workflow failed", |t| {
                let v = t.ev(&e.value, &mut vec![]);
                t.emitted(&e.signal, &v);
            });
        }
        self.ambient.truncate(mark);
        self.agents.pop();
    }

    fn bind(&mut self, name: &str, v: V) {
        self.vars.insert(name.to_string(), v);
    }

    fn reads(&mut self, parts: &[Part], t: &mut T) {
        let mut loc = vec![];
        for p in parts {
            if let Part::Expr(e) = p {
                let v = self.ev(e, &mut loc);
                t.join(&self.whole(&v));
            }
        }
    }

    fn steps(&mut self, steps: &'f [Step], ret: &mut T, yields: &mut Option<V>) {
        for s in steps {
            match s {
                Step::Task(t) => {
                    for u in &t.unless {
                        self.line = u.line;
                        self.ev(&u.on, &mut vec![]);
                    }
                    self.steps(&t.needs, ret, yields);
                    self.task(t)
                }
                Step::Call(c) => self.call_step(c),
                Step::Let(name, e, line, ann) => {
                    self.line = *line;
                    let mut v = self.ev(e, &mut vec![]);
                    if let Some(a) = ann {
                        v.t = self.as_said(a, &v);
                        v.ty = Some(a.clone());
                        if self.closed(a, 0) {
                            v.t = T::default();
                        }
                    }
                    self.bind(name, v);
                }
                Step::Return(e, line) => {
                    self.line = *line;
                    let v = self.ev(e, &mut vec![]);
                    ret.join(&match &self.out {
                        Some(out) => self.as_said(out, &v),
                        None => v.t,
                    });
                }
                Step::Yield(e, line) => {
                    self.line = *line;
                    let v = self.ev(e, &mut vec![]);
                    if let Some(acc) = yields {
                        let v = match v.ty {
                            None => self.unknown(&v),
                            Some(_) => v,
                        };
                        *acc = self.or(std::mem::take(acc), v);
                    }
                }
                Step::Break(_) | Step::Continue(_) | Step::Stop(_) | Step::Noted(_) => {}
                Step::Keep(k) => self.keep_step(k),
                Step::WaitHeld(w) => {
                    self.line = w.line;
                    if let (Some(_), Some(l)) = (&w.connect, w.looks.first()) {
                        let v = l.key.as_ref().map(|k| self.ev(k, &mut vec![]));
                        if let Some(o) = v.and_then(|v| self.whole(&v).origin()) {
                            self.err(w.line, format!(
                                "`{}`: {ON_WHOSE} is named by untrusted text ({o}), and text someone outside the program wrote must not choose it: name the person by who they signed in as (`signed_in ... claims: {{ user: \"sub\" }}`), or by the program's own values, or say why it is safe with `.vouch(\"...\")`",
                                w.cond_src
                            ));
                        }
                    }
                    if let Some(b) = &w.out_name {
                        let ty = Some(Type::Bool);
                        self.bind(b, V { ty, ..V::default() });
                    }
                }
                Step::WaitSignal(w) => {
                    self.line = w.line;
                    for (signal, name) in w.each() {
                        let t = self.signals.get(signal).cloned().unwrap_or_default();
                        let ty = self.f.signal(signal).map(|s| match w.open {
                            true => s.ty.clone(),
                            false => Type::Optional(Box::new(s.ty.clone())),
                        });
                        self.bind(name, V { t, ty });
                        let with = self.comes_with(&mut [signal].into_iter(), w.open);
                        self.bind(&crate::attributes::key(name), with);
                    }
                }
                Step::Follow(f) => {
                    self.line = f.line;
                    self.steps(&f.look, ret, &mut None);
                    self.steps(&f.steps, ret, &mut None);
                }
                Step::Watch(w) => {
                    self.line = w.line;
                    self.steps(&w.look, ret, &mut None);
                    let mut loc = vec![];
                    let items = self.vars.get("seen_now").cloned().unwrap_or_default();
                    let one = self.item(&items);
                    self.bind(&w.item, one);
                    let v = self.ev(&w.value, &mut loc);
                    self.give_signal(&w.signal, &v.t);
                    for (l, how) in self.f.listeners(&w.signal) {
                        if let Some(p) = how.input(l, &w.signal) {
                            self.give(&l.name, &p.name, &v.t);
                        }
                    }
                }
                Step::Emit(em) => {
                    self.line = em.line;
                    let v = self.ev(&em.value, &mut vec![]);
                    self.emitted(&em.signal, &v);
                    if let Some(said) = &em.said {
                        self.said_with(&em.signal, said);
                    }
                }
                Step::Run(r) => self.run(r),
                Step::Ask(a) => {
                    for (role, p) in a.named() {
                        self.asked_of(role, p, a.line);
                    }
                    // What is left as it was in the draft, nobody wrote anew.
                    let t = match &a.draft {
                        Some(e) => {
                            self.line = a.line;
                            let v = self.ev(e, &mut vec![]);
                            self.as_said(&a.out_type, &v)
                        }
                        None => T::default(),
                    };
                    let ty = Some(a.out_type.clone());
                    self.bind(&a.out_name, V { t, ty });
                    let key = crate::expr::work_key(&a.out_name);
                    self.bind(&key, V::clean(Some(crate::work::answered())));
                }
                Step::Workflow(w) => {
                    for p in &w.params {
                        if let Some(d) = &p.default {
                            let v = self.ev(d, &mut vec![]);
                            self.bind(
                                &p.name,
                                V {
                                    t: self.as_said(&p.ty, &v),
                                    ty: Some(p.ty.clone()),
                                },
                            );
                        }
                    }
                    let mut inner = T::default();
                    let outer = self.out.replace(w.out_type.clone());
                    self.body(&w.body, &mut inner, &mut None);
                    self.out = outer;
                    if let Some(out) = &w.out_name {
                        let mut v = self.vars.get(out).cloned().unwrap_or_default();
                        v.t.join(&inner);
                        self.bind(out, v);
                    }
                }
                Step::For(f) => {
                    self.line = f.line;
                    let it = self.ev(&f.iter, &mut vec![]);
                    let mut one = self.item(&it);
                    if let Some(m) = &f.more {
                        let t = self.signals.get(&m.signal).cloned().unwrap_or_default();
                        one.t.join(&t);
                    }
                    if let Some(q) = crate::attributes::queue_over(&f.iter) {
                        // What names an item is a field of it, and as clean.
                        let by = self.f.queue(q).map(|q| q.by.clone()).unwrap_or_default();
                        let id = self.field_of(one.clone(), &by);
                        let with = V {
                            t: self.whole(&id).under("id".to_string()),
                            ty: Some(crate::attributes::ty(true)),
                        };
                        self.bind(&crate::attributes::key(&f.var), with);
                    }
                    self.bind(&f.var, one);
                    if let Some(a) = &f.again {
                        self.again(f, a, ret, yields);
                        continue;
                    }
                    let mut acc = f.bind.as_ref().map(|_| V::default());
                    self.set_aside(&f.isolated, |t| t.steps(&f.steps, ret, &mut acc));
                    if let (Some(name), Some(acc)) = (&f.bind, acc) {
                        self.bind(
                            name,
                            V {
                                t: acc.t,
                                ty: acc.ty.map(|t| Type::List(Box::new(t))),
                            },
                        );
                    }
                }
                Step::If(i) => {
                    self.line = i.line;
                    self.ev(&i.cond, &mut vec![]);
                    let mut acc = i.bind.as_ref().map(|_| V::default());
                    let outer = acc.is_none();
                    if outer {
                        self.steps(&i.then, ret, yields);
                        self.steps(&i.els, ret, yields);
                    } else {
                        self.steps(&i.then, ret, &mut acc);
                        self.steps(&i.els, ret, &mut acc);
                    }
                    if let (Some(name), Some(acc)) = (&i.bind, acc) {
                        self.bind(name, acc);
                    }
                }
                Step::Repeat(r) => {
                    self.line = r.line;
                    let mut acc = r.bind.as_ref().map(|_| V::default());
                    self.steps(&r.steps, ret, &mut acc);
                    if let (Some(name), Some(acc)) = (&r.bind, acc) {
                        self.bind(name, acc);
                    }
                }
                Step::Stages(g) => {
                    self.line = g.line;
                    if let Some((most, _)) = &g.most {
                        self.ev(most, &mut vec![]);
                    }
                    if let Some(from) = &g.from {
                        self.goes_with(g, from, &g.args);
                    }
                    let mut acc = g.bind.as_ref().map(|_| V::default());
                    self.stands_in.push(g);
                    for s in &g.list {
                        // Its inputs may hide values of the same name, which
                        // are read again after it.
                        let names = s.params.iter().map(|p| p.name.clone());
                        let hidden: Vec<(String, Option<V>)> = names
                            .map(|n| (n.clone(), self.vars.get(&n).cloned()))
                            .collect();
                        for p in &s.params {
                            self.line = s.line;
                            let own = p.default.as_ref().map(|d| self.ev(d, &mut vec![]));
                            let mut t = own.map(|v| self.as_said(&p.ty, &v)).unwrap_or_default();
                            if let Some(given) = self.params.get(&stage_input(g, s, &p.name)) {
                                t.join(given);
                            }
                            let ty = Some(p.ty.clone());
                            self.bind(&p.name, V { t, ty });
                        }
                        self.steps(&s.steps, ret, &mut acc);
                        for (name, was) in hidden {
                            match was {
                                Some(v) => self.vars.insert(name, v),
                                None => self.vars.remove(&name),
                            };
                        }
                    }
                    self.stands_in.pop();
                    if let (Some(name), Some(acc)) = (&g.bind, acc) {
                        self.bind(name, acc);
                    }
                }
                Step::Go(go) => {
                    self.line = go.line;
                    if let Some(g) = self.stands_in.last().copied() {
                        self.goes_with(g, &go.to, &go.args);
                    }
                }
                Step::Listen(l) => {
                    self.line = l.line;
                    let mut acc = l.bind.as_ref().map(|_| V::default());
                    for ear in &l.ears {
                        self.steps(&ear.steps, ret, &mut acc);
                    }
                    if let (Some(name), Some(acc)) = (&l.bind, acc) {
                        self.bind(name, acc);
                    }
                }
                Step::Parallel(list, _) | Step::Seq(list) => self.steps(list, ret, yields),
                Step::Branches(b) => {
                    for one in &b.list {
                        self.line = one.line;
                        if let After::Some { n, .. } | After::Items { n, when: false, .. } =
                            &one.after
                        {
                            self.ev(n, &mut vec![]);
                        }
                        // What the first items yielded is what the loop yields.
                        if let After::Items {
                            name: Some(name), ..
                        } = &one.after
                        {
                            let of = b.list[0].steps.iter().find_map(|s| match s {
                                Step::For(f) => f.bind.clone(),
                                _ => None,
                            });
                            let v = of.and_then(|n| self.vars.get(&n).cloned());
                            self.bind(name, v.unwrap_or_default());
                        }
                        if let After::Items { n, when: true, .. } = &one.after {
                            self.ev(n, &mut vec![]);
                        }
                        if let Some((c, _)) = &one.cond {
                            self.ev(c, &mut vec![]);
                        }
                        self.steps(&one.steps, ret, yields);
                    }
                }
                Step::Undo(u) => {
                    // Played once the workflow is over, for whatever it met.
                    self.once_over("why the workflow is undone", |t| {
                        t.steps(&u.steps, ret, yields)
                    });
                }
                Step::Hold(h) => {
                    self.line = h.line;
                    for o in &h.on {
                        for (i, a) in o.args.iter().enumerate() {
                            let of = self.ev(a, &mut vec![]);
                            if let (true, Some(who)) = (o.one == Some(i), &h.who) {
                                let one = self.item(&of);
                                self.bind(who, one);
                            }
                        }
                    }
                    let mut acc = h.bind.as_ref().map(|_| V::default());
                    let to = if acc.is_some() {
                        &mut acc
                    } else {
                        &mut *yields
                    };
                    for b in s.blocks() {
                        self.steps(b, ret, to);
                    }
                    if let (Some(name), Some(acc)) = (&h.bind, acc) {
                        self.bind(name, acc);
                    }
                }
                Step::Race(r) => {
                    self.line = r.line;
                    let mut acc = r.bind.as_ref().map(|_| V::default());
                    let to = if acc.is_some() {
                        &mut acc
                    } else {
                        &mut *yields
                    };
                    self.set_aside(&r.isolated, |t| {
                        for way in &r.ways {
                            t.steps(way, ret, to);
                        }
                    });
                    if let (Some(name), Some(acc)) = (&r.bind, acc) {
                        self.bind(name, acc);
                    }
                }
                // Made by the engine: nobody outside wrote it.
                Step::Made(u) => {
                    self.line = u.line;
                    let mut of = V::default();
                    for e in &u.args {
                        of = self.ev(e, &mut vec![]);
                    }
                    if u.what == Making::Talk && u.args.len() > 1 {
                        let shown = crate::talk::shown(u).unwrap_or_default();
                        self.subject(&of, &shown, u.line);
                    }
                    // One of a list comes from where the list does.
                    let v = match u.of_list() {
                        Some(_) => self.item(&of),
                        None if u.some_of().is_some() => of,
                        // Sealed, it is still what it was, and is read again.
                        None if matches!(u.what, Making::Seal | Making::Unseal) => {
                            V { ty: u.ty(), ..of }
                        }
                        None => V {
                            t: T::default(),
                            ty: u.ty(),
                        },
                    };
                    self.bind(&u.name, v)
                }
                Step::Fail(x) => {
                    self.line = x.line;
                    let mut t = T::default();
                    match &x.why {
                        crate::ast::Why::Words(words, _, named) => {
                            self.reads(words, &mut t);
                            for said in named.all() {
                                self.reads(said, &mut t);
                            }
                        }
                        crate::ast::Why::Failure(e) => t = self.ev(e, &mut vec![]).t,
                    }
                    self.may_fail_with(&t);
                }
                // What it says when it does not hold is why the run failed.
                Step::Ensure(en, ..) => {
                    let mut t = T::default();
                    if let Ensure::Expr(e, _, words) = en {
                        self.reads_words(e, words.as_deref(), &mut t);
                    }
                    self.may_fail_with(&t);
                }
                Step::Say(_) | Step::Wait(_) | Step::Post(_) => {}
            }
        }
    }

    /// A signal said with this value, by a step or for one: whoever hears it.
    fn emitted(&mut self, signal: &str, v: &V) {
        self.give_signal(signal, &v.t);
        for (l, how) in self.f.listeners(signal) {
            if let Some(p) = how.input(l, signal) {
                self.give(&l.name, &p.name, &v.t);
            }
        }
    }

    fn give_signal(&mut self, signal: &str, t: &T) {
        if t.is_clean() {
            return;
        }
        let slot = self.signals.entry(signal.to_string()).or_default();
        let before = slot.clone();
        slot.join(t);
        if *slot != before {
            self.changed = true;
        }
    }

    /// What an `emit` says of the signal beside its value, by the name it is
    /// read under: `received(order).id` is the id that was given there.
    fn said_with(&mut self, signal: &str, said: &crate::attributes::Said) {
        let mut t = T::default();
        for (name, e) in said.exprs() {
            let v = self.ev(e, &mut vec![]);
            t.join(&self.whole(&v).under(name.to_string()));
        }
        self.give_signal(&crate::attributes::key(signal), &t);
    }

    /// What comes with a signal of one of these names.
    fn comes_with(&self, signals: &mut dyn Iterator<Item = &str>, sure: bool) -> V {
        let mut t = T::default();
        for s in signals {
            if let Some(its) = self.signals.get(&crate::attributes::key(s)) {
                t.join(its);
            }
        }
        V {
            t,
            ty: Some(crate::attributes::ty(sure)),
        }
    }

    fn give(&mut self, wf: &str, param: &str, t: &T) {
        if t.is_clean() {
            return;
        }
        let slot = self
            .params
            .entry((wf.to_string(), param.to_string()))
            .or_default();
        let before = slot.clone();
        slot.join(t);
        if *slot != before {
            self.changed = true;
        }
    }

    /// What a stage is given, wherever a `go to` stands: a run may come back
    /// to it, so it is as trusted as the least of what it is ever given.
    fn goes_with(&mut self, g: &Stages, to: &str, args: &[(String, Expr)]) {
        let stage = g.at(to).map(|k| &g.list[k]);
        for (name, e) in args {
            let v = self.ev(e, &mut vec![]);
            let p = stage.and_then(|s| Some((s, s.params.iter().find(|p| &p.name == name)?)));
            if let Some((s, p)) = p {
                let t = self.as_said(&p.ty, &v);
                let (of, input) = stage_input(g, s, &p.name);
                self.give(&of, &input, &t);
            }
        }
    }

    /// Who is asked is named by the program, and by no stranger.
    fn asked_of(&mut self, role: &str, p: &crate::ast::AskedOf, line: usize) {
        let Some(e) = &p.who else { return };
        let v = self.ev(e, &mut vec![]);
        if let Some(o) = self.whole(&v).origin() {
            self.err(
                line,
                format!(
                    "`ask {}({})`: who is asked is named by untrusted text ({o}), and text someone outside the program wrote must not choose who decides: pick the name among the program's own, or say why it is safe with `.vouch(\"...\")`",
                    role, p.src
                ),
            );
        }
    }

    fn run(&mut self, r: &Run) {
        self.line = r.line;
        for (role, p) in crate::ast::named_in(&r.whom) {
            self.asked_of(role, p, r.line);
        }
        let vals: Vec<V> = r.args.iter().map(|a| self.ev(a, &mut vec![])).collect();
        let Some(target) = self.f.workflow(&r.target) else {
            let mut t = T::default();
            for v in &vals {
                t.join(&self.whole(v));
            }
            self.bind(&r.out_name, V { t, ty: None });
            return;
        };
        for (p, v) in target.params.iter().zip(&vals) {
            self.give(
                &target.name.clone(),
                &p.name.clone(),
                &self.as_said(&p.ty, v),
            );
        }
        if r.background {
            self.bind(&r.out_name, V::clean(Some(Type::Text)));
        } else {
            let failed = self.fails.get(&target.name).cloned().unwrap_or_default();
            self.may_fail_with(&failed);
            let t = self.rets.get(&target.name).cloned().unwrap_or_default();
            self.bind(
                &r.out_name,
                V {
                    t,
                    ty: Some(target.out_type.clone()),
                },
            );
        }
    }

    /// The agent that performs a task, when the program names it.
    fn performer(&self, t: &Task) -> Option<&'f AgentDecl> {
        let name = match &t.by {
            Some(r) if !r.handed => Some(r.name.clone()),
            Some(_) => None,
            None => self.agents.last().cloned().flatten(),
        }?;
        self.f.agent(&name)
    }

    /// Where the untrusted text is in a value a task is handed: the whole
    /// of it, or the fields that carry it.
    fn sources_of(&self, name: &str, v: &V, out: &mut Vec<crate::hardening::Source>) {
        use crate::hardening::Source;
        let mut add = |path: Vec<String>, spot: Option<Spot>| {
            if !out.iter().any(|s| s.name == name && s.path == path) {
                out.push(Source {
                    name: name.to_string(),
                    path,
                    spot,
                });
            }
        };
        if v.t.whole.is_some() {
            add(vec![], v.t.spot);
            return;
        }
        fn fields(t: &T, path: Vec<String>, add: &mut dyn FnMut(Vec<String>, Option<Spot>)) {
            for (k, f) in &t.fields {
                let mut p = path.clone();
                p.push(k.clone());
                if f.whole.is_some() {
                    add(p, f.spot);
                } else {
                    fields(f, p, add);
                }
            }
        }
        fields(&v.t, vec![], &mut add);
        // The fields its type marks: a record's own words.
        if let Some(ty) = &v.ty {
            self.type_sources(ty, vec![], 0, &mut add);
        }
    }

    fn type_sources(
        &self,
        ty: &Type,
        path: Vec<String>,
        depth: usize,
        add: &mut dyn FnMut(Vec<String>, Option<Spot>),
    ) {
        if depth > DEEP {
            return;
        }
        match self.f.solid(ty) {
            Type::List(i) => {
                let mut p = path;
                p.push("*".into());
                self.type_sources(i, p, depth + 1, add);
            }
            Type::Optional(i) => self.type_sources(i, path, depth + 1, add),
            Type::Named(n) => {
                let Some(d) = self.f.type_decl(n) else { return };
                for (name, fty) in &d.fields {
                    let mut p = path.clone();
                    p.push(name.clone());
                    match source_of(false, d, name) {
                        Some((_, spot)) if !self.closed(fty, 0) => add(p, spot),
                        _ => self.type_sources(fty, p, depth + 1, add),
                    }
                }
            }
            _ => {}
        }
    }

    /// A task that reads what the program remembers or knows: a memory's
    /// untrusted fields, a session's turns (what someone said), a knowledge
    /// source that comes from a tool are text from outside; and what it
    /// writes to a memory is read by a later run as the program's own.
    fn task(&mut self, t: &Task) {
        if t.kept.is_empty() {
            return self.task_inner(t);
        }
        let mut shadowed: Vec<(String, Option<V>)> = vec![];
        let mark = self.ambient.len();
        for r in &t.kept.reads {
            if let Some(w) = &r.when {
                self.ev(w, &mut vec![]);
            }
            // Whoever writes the key chooses the subject: a customer's
            // record is not read, nor written, for a name an outsider typed.
            let key = self.ev(&r.key, &mut vec![]);
            // A recall by meaning only reads: what it is compared with
            // chooses nothing that is written.
            if r.similar.is_none() {
                self.subject(&key, &format!("reads: {}({})", r.name, r.src), r.line);
            }
            if let Some(ty) = crate::memory::read_type(self.f, &r.name) {
                let ty = match r.similar {
                    Some(_) => Type::List(Box::new(ty)),
                    None => ty,
                };
                let v = V {
                    t: T::default(),
                    // Vouched for: read as a type that marks nothing.
                    ty: match &r.vouched {
                        Some(_) => Some(Type::hole()),
                        None => Some(ty),
                    },
                };
                let seen = self.whole(&v);
                if seen.origin().is_some() {
                    self.ambient.push(seen);
                }
                shadowed.push((r.name.clone(), self.vars.insert(r.name.clone(), v)));
            }
        }
        for k in &t.kept.knows {
            let Some(decl) = self.f.knowledge_of(&k.source) else {
                continue;
            };
            let seen = match &decl.tool {
                Some(tool) => {
                    let t = T::of(format!(
                        "knowledge `{}`, which comes from the tool `{tool}`",
                        k.source
                    ));
                    self.ambient.push(t.clone());
                    t
                }
                None => T::default(),
            };
            let v = V {
                t: seen,
                ty: Some(Type::List(Box::new(Type::Text))),
            };
            shadowed.push((k.source.clone(), self.vars.insert(k.source.clone(), v)));
        }
        self.task_inner(t);
        self.remembers(t);
        self.ambient.truncate(mark);
        for (name, old) in shadowed.into_iter().rev() {
            match old {
                Some(v) => self.vars.insert(name, v),
                None => self.vars.remove(&name),
            };
        }
    }

    /// The subject of what is read or written is not chosen by an outsider.
    fn subject(&mut self, key: &V, shown: &str, line: usize) {
        if let Some(o) = self.whole(key).origin() {
            self.err(
                line,
                format!("`{shown}`: the key is untrusted text: {o}. Whoever wrote it chooses which subject is read, and written: name the subject by a value the program holds (an id from its own data), narrow the text to a choice type, or say why it is safe with `.vouch(\"...\")`"),
            );
        }
    }

    /// The first thing kept that a task reads and that marks it, as written.
    fn kept_untrusted(&self, t: &Task) -> Option<String> {
        let marks = |r: &&crate::ast::KeptRef| {
            let ty = crate::memory::read_type(self.f, &r.name);
            r.vouched.is_none()
                && self
                    .whole(&V {
                        t: T::default(),
                        ty,
                    })
                    .origin()
                    .is_some()
        };
        let r = t.kept.reads.iter().find(marks)?;
        Some(match r.similar {
            Some(_) => format!("{} similar({})", r.name, r.src),
            None => format!("{}({})", r.name, r.src),
        })
    }

    /// What a task proposes to write to a memory is kept for a later run,
    /// which reads it as the program's own: untrusted text goes only into
    /// a field marked `untrusted`.
    fn remembers(&mut self, t: &Task) {
        for r in &t.kept.remembers {
            self.written(r, "remembers: ");
        }
    }

    fn written(&mut self, r: &crate::ast::Remembers, how: &str) {
        let Some(m) = self.f.memory(&r.name) else {
            return;
        };
        let Type::Named(base) = &m.ty else { return };
        let Some(decl) = self.f.type_decl(base) else {
            return;
        };
        for (field, e, _) in &r.fields {
            let v = self.ev(e, &mut vec![]);
            let Some((_, ty)) = decl.fields.iter().find(|(n, _)| n == field) else {
                continue;
            };
            let Some(o) = self.beyond(&v, ty) else {
                continue;
            };
            if !decl.untrusted.contains(field) && !self.closed(ty, 0) {
                let number = is_a_number(ty);
                self.err(
                        r.line,
                        format!(
                            "`{how}{}` writes {} into `{field}`: {o}. A memory is read by a later run as the program's own: mark `{field}` `untrusted` in `{base}`, {}or say why it is safe with `.vouch(\"...\")`",
                            r.name,
                            if number { "an untrusted number" } else { "untrusted text" },
                            if number { "" } else { "narrow the text to a choice type, " },
                        ),
                    );
            }
        }
    }

    fn task_inner(&mut self, t: &Task) {
        self.line = t.line;
        let mut read = T::default();
        for a in &self.ambient {
            read.join(a);
        }
        self.reads(&t.goal, &mut read);
        if let Some((e, _)) = &t.history {
            let v = self.ev(e, &mut vec![]);
            read.join(&self.whole(&v));
        }
        if let Some((e, _)) = &t.conversation {
            let v = self.ev(e, &mut vec![]);
            read.join(&self.whole(&v));
        }
        if let Some(s) = &t.system {
            self.reads(s, &mut read);
        }
        if let Some((e, _)) = &t.example {
            let v = self.ev(e, &mut vec![]);
            read.join(&self.whole(&v));
        }
        // The names the agent is handed, for what the engine spotlights.
        let mut handed: Vec<String> = t.reads.clone();
        {
            let mut bound = vec![];
            crate::expr::parts_read(&t.goal, &mut bound, &mut handed);
            if let Some((e, _)) = &t.history {
                crate::expr::reads(e, &mut bound, &mut handed);
            }
            if let Some((e, _)) = &t.conversation {
                crate::expr::reads(e, &mut bound, &mut handed);
            }
            if let Some(s) = &t.system {
                crate::expr::parts_read(s, &mut bound, &mut handed);
            }
        }
        for n in &t.reads {
            if let Some(v) = self.vars.get(n).cloned() {
                read.join(&self.whole(&v));
            }
        }
        // The agent is handed the values its checks speak of, too.
        let mut named = vec![];
        let mut bound = vec![t.out_name.clone()];
        for en in &t.ensures {
            match en {
                Ensure::Judge(parts, _, _, words) => {
                    if let Some(words) = words {
                        self.reads(words, &mut read);
                    }
                    self.reads(parts, &mut read);
                    crate::expr::parts_read(parts, &mut bound, &mut named);
                }
                Ensure::Expr(e, _, words) | Ensure::Should(e, _, words) => {
                    self.reads_words(e, words.as_deref(), &mut read);
                    crate::expr::reads(e, &mut bound, &mut named);
                }
            }
        }
        handed.extend(named.iter().cloned());
        for n in named {
            if let Some(v) = self.vars.get(&n).cloned() {
                read.join(&self.whole(&v));
            }
        }
        let to = t.hands.iter().flat_map(|h| &h.to);
        for a in t.by.iter().chain(to).flat_map(|r| &r.args) {
            let v = self.ev(a, &mut vec![]);
            read.join(&self.whole(&v));
        }
        for (role, p) in t.hands.iter().flat_map(|h| h.named()) {
            self.asked_of(role, p, t.line);
        }
        // A program given a value by the task prints what it made of it.
        for x in &t.fixed {
            let info = self.info(&x.tool);
            for (_, e) in &x.args {
                let v = self.ev(e, &mut vec![]);
                let given = self.whole(&v);
                read.join(&self.made_of(&info, &given));
            }
        }
        // The summary of what it read before is read, too.
        for w in self.sums.of(t) {
            if let Some(ret) = self.rets.get(&w.name) {
                read.join(ret);
            }
        }
        let mut origin = read.origin();
        // What a tool answers is read as well.
        let mut tools = vec![];
        for name in &t.tools {
            tools.push(self.info(name));
        }
        let source = tools.iter().find(|i| i.untrusted || i.typed != 0);
        let seen = origin.clone().or_else(|| {
            source.map(|i| {
                if i.said {
                    format!(
                        "the answer of `{}`, marked {}",
                        i.full,
                        if self.private { "private" } else { "untrusted" }
                    )
                } else {
                    format!(
                        "the answer of `{}`, a tool the program does not describe",
                        i.full
                    )
                }
            })
        });
        // What the task read, as a fact for the passes that look at tasks.
        let mut kinds = read.all_kinds();
        for i in tools.iter().filter(|i| i.untrusted || i.typed != 0) {
            kinds |= i.kinds | i.typed;
        }
        let mut sources = vec![];
        if !self.private {
            handed.sort();
            handed.dedup();
            for n in &handed {
                if let Some(v) = self.vars.get(n).cloned() {
                    self.sources_of(n, &v, &mut sources);
                }
            }
        }
        self.facts.push(Fact {
            line: t.line,
            workflow: self.wf.clone(),
            task: t.name.clone(),
            read: seen.clone(),
            kinds,
            tools: tools.iter().map(|i| i.full.clone()).collect(),
            sources,
        });
        // Private data is not to be given to a tool the policy shuts it out
        // of: the task is offered one.
        if self.private && kinds != 0 {
            for i in &tools {
                let denied = crate::data_policy::denied_to_tool(self.f, None, &i.full);
                let hit: Vec<&str> = denied
                    .iter()
                    .filter(|d| kinds & dbit(**d) != 0)
                    .map(|d| d.word())
                    .collect();
                if !hit.is_empty() {
                    self.err(
                        t.line,
                        format!(
                            "task `{}` reads {} ({}) and is offered `{}`, which the policy does not let have it (`deny ... to tool`). Take the tool out of the task's tools, or keep the data from the task",
                            t.name,
                            hit.join(", "),
                            seen.clone().unwrap_or_default(),
                            i.full
                        ),
                    );
                }
            }
        }
        let quarantined = self.performer(t).is_some_and(|a| a.quarantined);
        let seen = if quarantined && !self.private && seen.is_none() {
            Some(format!(
                "agent `{}` is quarantined: what it writes is untrusted whatever it read",
                self.performer(t)
                    .map(|a| a.name.clone())
                    .unwrap_or_default()
            ))
        } else {
            seen
        };
        if let (Some(why), false) = (&seen, self.private) {
            let mut loose: Vec<&Info> = vec![];
            for i in tools.iter().filter(|i| i.acts) {
                if self.approved(&i.full, t.line) {
                    continue;
                }
                let what = format!("untrusted text that task `{}` reads ({why})", t.name);
                if self.bound_refused(&i.full, &what) {
                    continue;
                }
                loose.push(i);
            }
            if !loose.is_empty() {
                let names = loose
                    .iter()
                    .map(|i| format!("`{}`", i.full))
                    .collect::<Vec<_>>()
                    .join(" and ");
                let describe = loose
                    .iter()
                    .filter(|i| !i.said)
                    .map(|i| format!("`{}`", i.full))
                    .collect::<Vec<_>>();
                let undescribed = if describe.is_empty() {
                    loose
                        .iter()
                        .map(|i| self.only_reads(&i.full))
                        .find(|s| !s.is_empty())
                        .unwrap_or_default()
                } else {
                    format!(
                        ". The program does not say what {} {}: give {} a contract that says `reads` or `acts`, or say which tools of the set only read in its `reads: [...]`{}",
                        describe.join(" and "),
                        if describe.len() == 1 { "does" } else { "do" },
                        if describe.len() == 1 { "it" } else { "them" },
                        match describe.iter().any(|d| d.ends_with(".*`")) {
                            true => " (`reads: all` when every one does), and offer those by name",
                            false => "",
                        },
                    )
                };
                // All it reads that is untrusted is what another of its tools
                // answers: no value of the workflow can be vouched for.
                let by_hand = match (&origin, source.filter(|i| i.said && !i.acts)) {
                    (None, Some(i)) => format!(
                        ". Where what `{}` answers may lead to these calls, a workflow of yours stands in its place among the tools: it calls it, and returns `found.vouch(\"why that is safe\")`",
                        i.full
                    ),
                    _ => String::new(),
                };
                let first = loose[0];
                self.err(
                    t.line,
                    format!(
                        "task `{}` reads untrusted text ({why}) and is offered {names}, which {}. What a task reads can tell its agent what to call, and with what: give the tool to a task that reads nothing untrusted and hand it values the program has checked, or have a person approve each call (`approve tool_call {} by <role>` in the `policy`){}{}{by_hand}{undescribed}",
                        t.name,
                        if loose.len() == 1 { "acts" } else { "act" },
                        first.full,
                        some_asked(self.f, &first.full),
                        match self.kept_untrusted(t) {
                            Some(r) => format!(". Where whoever speaks in `{r}` may have these tools used, say so and why: {}",
                                match r.strip_suffix(&format!("({})", crate::talk::KEY)) {
                                    Some(of) => format!("`conversation: {of}.vouch(\"...\")` in the head of its workflow, or leave the task out of it with `conversation: none`"),
                                    None => format!("`reads: [{r}.vouch(\"...\")]`"),
                                }),
                            None => String::new(),
                        },
                    ),
                );
            }
        }
        // What the program gives a tool itself is held to what a `call` is.
        for x in &t.fixed {
            let info = self.info(&x.tool);
            let said = format!("`{}`, offered to task `{}`,", x.tool, t.name);
            if let Some(child) = self.f.offered_workflow(&x.tool) {
                for (name, e) in &x.args {
                    let v = self.ev(e, &mut vec![]);
                    self.give(&child.name, name, &v.t);
                }
                continue;
            }
            self.given_args(&said, &info, false, &x.args, x.line);
        }
        // What an agent of another program asks is that program's text,
        // whatever the task gave it to read.
        if let Some(Ok(q)) = crate::questions::asked(self.f, t) {
            if let Some(child) = self.f.offered_workflow(&q.tool) {
                let given = T::of(format!("what the agent of task `{}` asks", t.name))
                    .with(if self.private { kinds } else { 0 }, None);
                for name in [Some(&q.question), q.choices.as_ref()]
                    .into_iter()
                    .flatten()
                {
                    self.give(&child.name, name, &given);
                }
            }
        }
        // What sums up for an agent is given what the agent reads.
        if let Some(why) = &seen {
            let given = T::of(format!("what the agent of task `{}` read, {why}", t.name))
                .with(if self.private { kinds } else { 0 }, None);
            for child in self.sums.of(t).to_vec() {
                if let Ok(told) = crate::condense::told(self.f, child) {
                    for name in [Some(told.said), told.goal].into_iter().flatten() {
                        self.give(&child.name, name, &given);
                    }
                }
            }
        }
        // What the agent writes as the arguments of a workflow it is offered
        // as a tool is what it wrote having read all this: the inputs of
        // that workflow hold it, under the rules for any input.
        if let Some(why) = &seen {
            for name in &t.tools {
                let own = |p: &str| {
                    let mut given = t.fixed.iter().filter(|x| x.tool == *name);
                    given.any(|x| x.args.iter().any(|(n, _)| n == p))
                };
                if let Some(child) = self.f.offered_workflow(name) {
                    let given = T::of(format!(
                        "what the agent of task `{}` wrote, having read {why}",
                        t.name
                    ))
                    .with(if self.private { kinds } else { 0 }, None);
                    for p in child.params.iter().filter(|p| !own(&p.name)) {
                        self.give(&child.name, &p.name, &given);
                    }
                }
            }
        }
        if origin.is_none() {
            origin = seen;
        }
        if let Some(o) = &origin {
            self.may_fail_with(&T::of(o.clone()));
        }
        if self.f.asked.contains(&t.name) {
            let did = match &origin {
                Some(o) => T::of(format!(
                    "what the agent of task `{}` did, which read {o}",
                    t.name
                ))
                .with(if self.private { kinds } else { 0 }, None),
                None => T::default(),
            };
            self.bind(
                &crate::expr::work_key(&t.name),
                V {
                    t: did,
                    ty: Some(crate::work::ty()),
                },
            );
        }
        let closed = self.closed(&t.out_type, 0);
        let result = match origin {
            Some(o) if !closed => T::of(format!(
                "the result `{}` of task `{}`, which read {o}",
                t.out_name, t.name
            ))
            .with(if self.private { kinds } else { 0 }, None),
            _ => T::default(),
        };
        self.bind(
            &t.out_name,
            V {
                t: result,
                ty: Some(t.out_type.clone()),
            },
        );
    }

    /// What is kept for a later run comes back as the program's own, unless
    /// it says otherwise: so untrusted text may not be written to a note
    /// that is not marked `untrusted`, nor to a field of an item that is not.
    fn keep_step(&mut self, k: &Keep) {
        self.line = k.line;
        // What a note holds for the next run is a matter of trust, not of
        // what it says of a person.
        if self.private {
            return;
        }
        match &k.op {
            KeepOp::Recall { read, bind } => {
                let key = self.ev(&read.key, &mut vec![]);
                if read.similar.is_none() {
                    self.subject(&key, &format!("recall {}", read.shown()), k.line);
                }
                // Each of its fields is what its type says of it.
                let ty =
                    crate::memory::read_type(self.f, &read.name).map(|ty| match read.similar {
                        Some(_) => Type::List(Box::new(ty)),
                        None => ty,
                    });
                self.bind(
                    bind,
                    V {
                        t: T::default(),
                        ty: match read.vouched {
                            Some(_) => Some(Type::hole()),
                            None => ty,
                        },
                    },
                );
            }
            KeepOp::Remember { write } => {
                let key = self.ev(&write.key, &mut vec![]);
                let shown = format!("remember {}({})", write.name, write.src);
                self.subject(&key, &shown, k.line);
                let v = V {
                    t: T::default(),
                    ty: crate::memory::read_type(self.f, &write.name),
                };
                let old = self.vars.insert(write.name.clone(), v);
                self.written(write, "remember ");
                match old {
                    Some(v) => self.vars.insert(write.name.clone(), v),
                    None => self.vars.remove(&write.name),
                };
            }
            KeepOp::Forget { name, key, src } => {
                let v = self.ev(key, &mut vec![]);
                self.subject(&v, &format!("forget {name}({src})"), k.line);
            }
            KeepOp::Note {
                set, name, value, ..
            } => {
                let v = self.ev(value, &mut vec![]);
                let decl = self.f.note_decl(&self.wf, set.as_deref(), name);
                let short = name;
                let name = &match set {
                    Some(s) => format!("{s}.{name}"),
                    None => name.clone(),
                };
                if let Some((o, d)) = decl.and_then(|d| Some((self.beyond(&v, &d.ty)?, d))) {
                    if !d.untrusted && !self.closed(&d.ty, 0) {
                        let number = is_a_number(&d.ty);
                        self.err(
                            k.line,
                            format!(
                                "`note {name}` is written {}: {o}. A note is read by the next run as the program's own: mark it `{short}: ... untrusted` where it is declared, {}or say why it is safe with `.vouch(\"...\")`",
                                if number { "an untrusted number" } else { "untrusted text" },
                                if number { "" } else { "narrow the text to a choice type, " },
                            ),
                        );
                    }
                }
            }
            KeepOp::Put { queue, item, .. } | KeepOp::Hand { queue, item, .. } => {
                self.work_texts(k);
                let v = self.ev(item, &mut vec![]);
                let Some(q) = self.f.queue(queue) else { return };
                let Type::Named(base) = &q.ty else { return };
                let fields = self.f.type_decl(base).map(|d| &d.fields);
                let own = |f: &str| fields.is_some_and(|all| all.iter().any(|(n, _)| n == f));
                // An item given back is one of its type: what the queue knows
                // of it is not carried again.
                let given_back = v
                    .ty
                    .as_ref()
                    .is_some_and(|t| matches!(t.solid(), Type::Named(n) if self.f.queues.iter().any(|q| &q.item_type() == n && q.ty == Type::Named(base.clone()))));
                let v = match given_back {
                    true => {
                        let mut t = v.t;
                        t.fields.retain(|f, _| own(f));
                        V {
                            t,
                            ty: Some(q.ty.clone()),
                        }
                    }
                    false => v,
                };
                let field = v.t.fields.iter().find_map(|(f, t)| {
                    let alone = V {
                        t: t.clone().under(f.clone()),
                        ty: v.ty.clone(),
                    };
                    let o = self.beyond(&alone, &q.ty)?;
                    Some(format!("field `{f}`: {o}"))
                });
                let bad = match v.t.whole.is_some() {
                    true => self.beyond(&v, &q.ty),
                    false => field.or_else(|| self.beyond(&v, &q.ty)),
                };
                if let Some(o) = bad {
                    self.err(
                        k.line,
                        format!(
                            "`{}` carries untrusted text into `{queue}` ({o}), and a later run reads an item as the program's own: mark that field `untrusted` in `{base}`, narrow the text, or say why it is safe with `.vouch(\"...\")`",
                            k.label()
                        ),
                    );
                }
            }
            KeepOp::Take { queue, bind, .. } => {
                // An item taken is as untrusted as the fields its type marks,
                // and as its reason, unless that is a field of its own.
                let own = self.f.queue(queue).and_then(|q| match &q.ty {
                    Type::Named(base) => self.f.type_decl(base),
                    _ => None,
                });
                let t = match own.is_some_and(|d| d.fields.iter().any(|(f, _)| f == "reason")) {
                    true => T::default(),
                    false => Self::reason_of(queue),
                };
                let ty = Type::List(Box::new(Type::Named(
                    self.f
                        .queue(queue)
                        .map(|q| q.item_type())
                        .unwrap_or_default(),
                )));
                self.bind(bind, V { t, ty: Some(ty) });
            }
            // What a proposal says is read by the person who decides it.
            // The state of an item is the program's own words, but for why it
            // is there.
            KeepOp::Look { queue, bind, .. } => {
                self.bind(
                    bind,
                    V {
                        t: Self::reason_of(queue),
                        ty: Some(Type::Named(crate::ast::ITEM_STATUS.into())),
                    },
                );
            }
            KeepOp::Count { bind, .. } => {
                self.bind(
                    bind,
                    V {
                        t: T::default(),
                        ty: Some(Type::Named(crate::ast::FIGURES.into())),
                    },
                );
            }
            // What a run shows is read where its status is.
            KeepOp::Show { value } => {
                let v = self.ev(value, &mut vec![]);
                let t = self.whole(&v);
                let slot = self.rets.entry(shown_key(&self.wf)).or_default();
                let before = slot.clone();
                slot.join(&t);
                if *slot != before {
                    self.changed = true;
                }
            }
            KeepOp::Stand {
                workflow,
                which,
                bind,
            } => {
                self.ev(which, &mut vec![]);
                let of = |k: &str| self.rets.get(k).cloned().unwrap_or_default();
                let (result, shown) = (of(workflow), of(&shown_key(workflow)));
                let mut t = T::default();
                t.fields.insert("result".into(), result);
                t.fields.insert("shown".into(), shown);
                // Why it failed is what a tool or a service answered; what it
                // asks holds what its inputs held.
                if !self.private {
                    for (f, what) in [("error", "why it failed"), ("asks", "what it asks")] {
                        t.fields
                            .insert(f.into(), T::of(format!("{what}, of a run of `{workflow}`")));
                    }
                }
                t.fields.retain(|_, t| !t.is_clean());
                self.bind(
                    bind,
                    V {
                        t,
                        ty: Some(Type::Named(crate::others::type_name(workflow))),
                    },
                );
            }
            KeepOp::Stop {
                which,
                reason,
                bind,
                ..
            } => {
                self.ev(which, &mut vec![]);
                if let Some(r) = reason {
                    self.ev(r, &mut vec![]);
                }
                if let Some(b) = bind {
                    self.bind(b, V::clean(Some(Type::Bool)));
                }
            }
            KeepOp::StopEvery { reason, bind, .. } => {
                if let Some(r) = reason {
                    self.ev(r, &mut vec![]);
                }
                if let Some(b) = bind {
                    self.bind(b, V::clean(Some(Type::Int)));
                }
            }
            // Read by the agents of that run as the program's own word.
            KeepOp::Tell {
                workflow,
                which,
                text,
                bind,
            } => {
                self.ev(which, &mut vec![]);
                let v = self.ev(text, &mut vec![]);
                if let Some(o) = v.t.origin() {
                    self.err(
                        k.line,
                        format!(
                            "`tell {workflow}(...)` says untrusted text to its agents, who read it as the program's own word: {o}. Narrow it to a choice type, send it as a signal the run waits for, or say why it is safe with `.vouch(\"...\")`"
                        ),
                    );
                }
                if let Some(b) = bind {
                    self.bind(b, V::clean(Some(Type::Bool)));
                }
            }
            KeepOp::Close { .. } | KeepOp::Mark { .. } => self.work_texts(k),
            KeepOp::Move(m) => {
                for e in m.exprs() {
                    self.ev(e, &mut vec![]);
                }
                let to: Vec<&Expr> = match &m.to {
                    Some(crate::ast::MoveTo::One(e)) => vec![e],
                    Some(crate::ast::MoveTo::Role(_, people)) => {
                        people.iter().filter_map(|p| p.who.as_ref()).collect()
                    }
                    None => vec![],
                };
                for e in to {
                    let v = self.ev(e, &mut vec![]);
                    if let Some(o) = self.whole(&v).origin() {
                        self.err(
                            k.line,
                            format!(
                                "`{}`: whom it is passed on to is named by untrusted text ({o}), and text someone outside the program wrote must not choose who decides: pick the name among the program's own, or say why it is safe with `.vouch(\"...\")`",
                                k.label()
                            ),
                        );
                    }
                }
                if let Some(b) = &m.bind {
                    self.bind(b, V::clean(Some(Type::Bool)));
                }
            }
            KeepOp::Refuse { .. } | KeepOp::Propose { .. } => {}
        }
    }

    /// Why an item is where it is: what whoever put it there said, or what the
    /// run that failed on it was answered.
    fn reason_of(queue: &str) -> T {
        T::of(format!(
            "the reason of an item of `{queue}`, which may be what a failed run was answered"
        ))
        .under("reason")
    }

    /// What an item is as work (its stage, next action, assignee, evidence,
    /// comments) is read by a later run as the program's own words.
    fn work_texts(&mut self, k: &Keep) {
        for (signal, e) in k.later_signals() {
            let v = self.ev(e, &mut vec![]);
            self.emitted(signal, &v);
        }
        let Some(w) = k.work() else { return };
        let named = [
            ("assign", &w.assign),
            ("stage", &w.stage),
            ("next", &w.next),
            ("evidence", &w.evidence),
            ("comment", &w.comment),
            ("priority", &w.priority),
        ];
        for (what, e) in named {
            let Some(e) = e else { continue };
            let v = self.ev(e, &mut vec![]);
            if let Some(o) = self.whole(&v).origin() {
                self.err(
                    k.line,
                    format!(
                        "`{} ... {what}` is given untrusted text ({o}), and a later run reads what an item is as work as the program's own: narrow the text, or say why it is safe with `.vouch(\"...\")`",
                        k.label()
                    ),
                );
            }
        }
    }

    /// What is untrusted of a value that is given: all of it, or a field of a
    /// record that is written there.
    fn marked_as(&mut self, e: &Expr) -> String {
        if let Expr::Struct(_, items) = e {
            let mut fields = vec![];
            for item in items {
                if let crate::ast::StructItem::Field(name, x) = item {
                    let v = self.ev(x, &mut vec![]);
                    if self.whole(&v).origin().is_some() {
                        fields.push(format!("`{name}`"));
                    }
                }
            }
            if let Some(last) = fields.pop() {
                return match fields.is_empty() {
                    true => format!("untrusted in its field {last}"),
                    false => format!("untrusted in its fields {} and {last}", fields.join(", ")),
                };
            }
        }
        match self.ev(e, &mut vec![]).ty {
            Some(Type::Int | Type::Number) => "an untrusted number".into(),
            Some(Type::Duration) => "an untrusted duration".into(),
            _ => "untrusted text".into(),
        }
    }

    /// The values the program gives a tool: in a `call`, or as inputs of a
    /// tool it offers an agent.
    /// Text from outside does not say to which host a key goes.
    fn leads(&mut self, said: &str, info: &Info, name: &str, t: &T, line: usize) {
        let Some(o) = t.origin().filter(|_| !self.private) else {
            return;
        };
        let set = info.full.split('.').next().unwrap_or("");
        let set = self.f.tools.iter().find(|e| e.name == set);
        let tool = set.and_then(|e| {
            let of = |t: &&ApiTool| info.full == format!("{}.{}", e.name, t.name);
            Some((e, e.apis.iter().chain(&e.contracts).find(of)?))
        });
        if tool.is_some_and(|(e, t)| crate::hosts::decide(self.f, e, t).contains(&name)) {
            let says = crate::hosts::says(self.f, &info.full, name);
            self.err(
                line,
                format!("{said}: its input `{name}` says {says}, and is untrusted text ({o}): pick it among the program's own values, or say why it is safe with `.vouch(\"...\")`"),
            );
        }
    }

    fn given_args(
        &mut self,
        said: &str,
        info: &Info,
        handler: bool,
        args: &[(String, Expr)],
        line: usize,
    ) -> T {
        let (mut bad, mut all) = (vec![], T::default());
        let denied = if self.private {
            crate::data_policy::denied_to_tool(self.f, None, &info.full)
        } else {
            vec![]
        };
        for (name, e) in args {
            let v = self.ev(e, &mut vec![]);
            let t = self.whole(&v);
            all.join(&t);
            self.leads(said, info, name, &t, line);
            if let Some(o) = t.origin() {
                // Private data goes to a tool the policy shuts it out of.
                let hit: Vec<&str> = denied
                    .iter()
                    .filter(|d| t.all_kinds() & dbit(**d) != 0)
                    .map(|d| d.word())
                    .collect();
                if !hit.is_empty() {
                    self.err(
                        line,
                        format!(
                            "{said} is given {} in its input `{name}` ({o}), which the policy does not let it have (`deny ... to tool`): leave it out, or mask it where a model reads it and say `allow` for the tools that need it",
                            hit.join(", ")
                        ),
                    );
                }
                bad.push((name.clone(), o));
            }
        }
        let refused_here = !self.private
            && !handler
            && info.acts
            && !bad.is_empty()
            && !self.approved(&info.full, line)
            && !self.bound_refused(
                &info.full,
                &format!("the untrusted input `{}` of {said}", bad[0].0),
            );
        if refused_here {
            let (arg, why) = &bad[0];
            let more = if bad.len() > 1 {
                format!(" (and {} more of its inputs)", bad.len() - 1)
            } else {
                String::new()
            };
            let given = args.iter().find(|(name, _)| name == arg);
            let what = given.map_or("untrusted text".into(), |(_, e)| self.marked_as(e));
            let undescribed = if info.said {
                self.only_reads(&info.full)
            } else {
                format!(
                    ". The program does not say what `{}` does: give it a contract that says `reads` or `acts`, or say which tools of its set only read in the set's `reads: [...]`",
                    info.full
                )
            };
            self.err(
                line,
                format!(
                    "{said} acts, and its input `{arg}` is {what}{more}: {why}. Text someone outside the program wrote must not choose what a tool that acts is given: narrow it to a choice type, pick it among the program's own values, say why it is safe with `.vouch(\"...\")`, or have a person approve each call (`approve tool_call {} by <role>` in the `policy`){undescribed}",
                    info.full
                ),
            );
        }
        all
    }

    fn call_step(&mut self, c: &CallStep) {
        self.line = c.line;
        let info = self.info(&c.tool);
        let handler = self.f.handlers.contains(&c.tool);
        let given = self.given_args(
            &format!("`call {}`", c.tool),
            &info,
            handler,
            &c.args,
            c.line,
        );
        let t = if handler {
            T::default()
        } else {
            self.answer(&info).joined(&self.made_of(&info, &given))
        };
        self.may_fail_with(&t);
        if self.f.asked.contains(&c.out_name) {
            // What it answered, and what it said when it failed.
            let did = V {
                t: t.clone(),
                ty: Some(crate::work::ty()),
            };
            self.bind(&crate::expr::work_key(&c.out_name), did);
        }
        self.bind(
            &c.out_name,
            V {
                t,
                ty: Some(c.out_type.clone()),
            },
        );
    }
}

/// Every `.vouch("...")` of the program, with the line of the step that
/// holds it and the reason given: what a person reads to know where the
/// program has said that text is safe.
pub fn vouched(f: &File) -> Vec<(usize, String)> {
    fn walk(e: &Expr, line: usize, out: &mut Vec<(usize, String)>) {
        if let Expr::Call(_, m, args) = e {
            if m == "vouch" {
                if let [Arg::Expr(Expr::Str(p))] = args.as_slice() {
                    let reason: String = p
                        .iter()
                        .filter_map(|x| match x {
                            Part::Lit(t) => Some(t.as_str()),
                            _ => None,
                        })
                        .collect();
                    out.push((line, reason));
                }
            }
        }
        for (x, _) in e.inner() {
            walk(x, line, out);
        }
    }
    // Every value of every kind of step is read, whatever the step is.
    fn steps(list: &mut [Step], out: &mut Vec<(usize, String)>) {
        for s in list {
            let line = s.line();
            for e in s.exprs_mut() {
                walk(e, line, out);
            }
            if let Step::Workflow(w) = s {
                body(&mut w.body, w.line, out);
            }
            if let Step::Task(t) = s {
                let kept = t.kept.reads.iter();
                for said in kept.filter_map(|r| Some((r.line, r.vouched.clone()?))) {
                    // (A conversation is vouched for once, for all its steps.)
                    if !out.contains(&said) {
                        out.push(said);
                    }
                }
            }
            for b in s.blocks_mut() {
                steps(b, out);
            }
        }
    }
    fn body(b: &mut Body, line: usize, out: &mut Vec<(usize, String)>) {
        for e in b.exprs_mut() {
            walk(e, line, out);
        }
        steps(&mut b.steps, out);
    }
    let mut out = vec![];
    for w in &mut f.workflows.clone() {
        body(&mut w.body, w.line, &mut out);
    }
    for g in &f.fns {
        for (_, e) in &g.body.lets {
            walk(e, g.line, &mut out);
        }
        walk(&g.body.value, g.line, &mut out);
    }
    out.sort();
    out
}

/// The name an input of a stage has among those of the workflows: one that no
/// program can write.
fn stage_input(g: &Stages, s: &Stage, input: &str) -> (String, String) {
    (
        format!("\u{b7}stage {}.{}.{}", g.line, g.seq, s.name),
        input.to_string(),
    )
}

/// What is said of a list or a map as a whole, and not of what it holds: how
/// many there are, or the names they go by.
fn names_of(t: &T) -> T {
    T {
        fields: BTreeMap::new(),
        ..t.clone()
    }
}

/// Whether a type holds one that an `fn` takes (`T`, `Page<T>`): what it is
/// is known where the `fn` is called, and not from what it says it gives.
/// Whether two types name the same record in the same places.
fn alike(a: &Type, b: &Type) -> bool {
    match (a.solid(), b.solid()) {
        (Type::List(a), Type::List(b)) | (Type::Map(a), Type::Map(b)) => alike(a, b),
        (Type::Named(a), Type::Named(b)) => a == b && !a.contains('<'),
        _ => false,
    }
}

fn is_open(t: &Type) -> bool {
    match t {
        Type::Param(_) => true,
        Type::Named(n) => n.contains('<'),
        Type::List(i) | Type::Map(i) | Type::Optional(i) => is_open(i),
        Type::Tuple(parts) => parts.iter().any(is_open),
        _ => false,
    }
}

fn merge_mark(into: &mut Option<(String, u8, Option<Spot>)>, m: (String, u8, Option<Spot>)) {
    match into {
        Some(x) => {
            x.1 |= m.1;
            x.2 = x.2.or(m.2);
        }
        None => *into = Some(m),
    }
}
