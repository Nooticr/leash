//! Rules the owner can adjust: `rule refunds for shop.refund { ... }` in the
//! policy says, for each call to a tool, whether the agent may make it alone
//! (`auto`), alone with word to those who decide (`notify`), only once a
//! person of a role said yes (`ask owner`), or not at all (`never`). Its
//! `may change` lines say who may move that while the program runs, and how
//! far: never looser than the code allows, and tighter at any time.
//!
//! One rule may speak of many tools (`rule actions for every action`), and
//! what a person sets may be said of all of them or of one scope: a tool, a
//! set of tools, an agent, a workflow. The most specific setting that speaks
//! of a call decides it, and the code's bounds hold whatever is set.
//!
//! What a person set lives on the board, beside notes and carried work, in
//! a section of its own (`rules`), under the board's lock:
//!
//! ```text
//! { "rules": { name: { "version": n,
//!                      "entries": [ {level, when, like, scope, by, at, reason} ],
//!                      "history": [ {at, by, from, to, reason, via, version, key} ] } } }
//! ```
//!
//! An entry speaks of the calls its `scope` takes in (all, without one), its
//! `when` holds for (all, without one) and, with `like`, of those the code
//! puts in that arm. Of the entries that speak of a call, the most specific
//! scope decides, and among as specific ones the last written; it is held to
//! the loosest level the role that set it may reach for that very call.
//! Every change counts one more version.
//!
//! A person who answers a question may speak for the rest of that run alone
//! (`always this run`). That is on the run's own journal, beside the answer:
//! no other run reads it, and it is over with the run. It lets go what would
//! be asked, never what is set to `never`, nor what was tightened since.
//!
//! A run reads the store before each call a rule speaks of and writes what
//! it used on its journal (`rule.applied`): a run played again reads that
//! line, never the store.

use crate::ast::{tool_matches, AutoRule, Expr, File, Level};
use crate::board::Board;
use crate::parts::part;
use serde_json::{json, Value};
use std::collections::HashMap;

/// Lines of history a rule keeps: the oldest go first.
const HISTORY: usize = 500;

/// What a setting speaks of: every call of the rule (nothing said), or the
/// calls to one tool, to the tools of one set, by one agent (and the agents
/// that start from it), in one workflow. Several may be said together.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Scope {
    pub tool: Option<String>,
    pub set: Option<String>,
    pub agent: Option<String>,
    pub workflow: Option<String>,
}

/// Where a call is made: the tool, the agent that makes it (none for a
/// `call` step) and the workflow it is made in.
#[derive(Debug, Clone, Copy, Default)]
pub struct At<'a> {
    pub agent: Option<&'a str>,
    pub workflow: Option<&'a str>,
}

impl Scope {
    pub fn is_empty(&self) -> bool {
        *self == Scope::default()
    }
    pub fn of(v: &Value) -> Scope {
        let get = |k: &str| v[k].as_str().filter(|s| !s.is_empty()).map(String::from);
        Scope {
            tool: get("tool"),
            set: get("set"),
            agent: get("agent"),
            workflow: get("workflow"),
        }
    }
    pub fn json(&self) -> Value {
        if self.is_empty() {
            return Value::Null;
        }
        let mut m = serde_json::Map::new();
        for (k, v) in [
            ("tool", &self.tool),
            ("set", &self.set),
            ("agent", &self.agent),
            ("workflow", &self.workflow),
        ] {
            if let Some(v) = v {
                m.insert(k.into(), json!(v));
            }
        }
        Value::Object(m)
    }
    /// How specific: what the call is first (a tool, then a set), then
    /// where (a workflow, then an agent). The higher, the more specific.
    pub fn rank(&self) -> (u8, u8, u8) {
        (
            if self.tool.is_some() {
                2
            } else if self.set.is_some() {
                1
            } else {
                0
            },
            self.workflow.is_some() as u8,
            self.agent.is_some() as u8,
        )
    }
    /// In words: `every call`, `tool mail.send`, `agent support, workflow main`.
    pub fn said(&self) -> String {
        let mut parts = vec![];
        if let Some(t) = &self.tool {
            parts.push(format!("tool {t}"));
        }
        if let Some(s) = &self.set {
            parts.push(format!("set {s}"));
        }
        if let Some(a) = &self.agent {
            parts.push(format!("agent {a}"));
        }
        if let Some(w) = &self.workflow {
            parts.push(format!("workflow {w}"));
        }
        if parts.is_empty() {
            "every call".into()
        } else {
            parts.join(", ")
        }
    }
    /// Whether it speaks of a call to `full`, made where `at` says.
    pub fn takes(&self, file: &File, full: &str, at: At) -> bool {
        if self.tool.as_deref().is_some_and(|t| t != full) {
            return false;
        }
        if let Some(s) = &self.set {
            if full.rsplit_once('.').map(|(set, _)| set) != Some(s.as_str()) {
                return false;
            }
        }
        if let Some(a) = &self.agent {
            match at.agent {
                Some(by) if crate::policy_scope::chain(file, by).contains(a) => {}
                _ => return false,
            }
        }
        if let Some(w) = &self.workflow {
            if at.workflow != Some(w.as_str()) {
                return false;
            }
        }
        true
    }
    /// Whether a setting at this scope speaks of everything `point` does:
    /// what a screen of settings shows for one scope.
    pub fn within(&self, point: &Scope) -> bool {
        let tool_ok = match (&self.tool, &point.tool) {
            (None, _) => true,
            (Some(a), Some(b)) => a == b,
            (Some(_), None) => false,
        };
        let set_ok = match &self.set {
            None => true,
            Some(s) => {
                point.set.as_deref() == Some(s.as_str())
                    || point
                        .tool
                        .as_deref()
                        .and_then(|t| t.rsplit_once('.'))
                        .is_some_and(|(set, _)| set == s)
            }
        };
        let agent_ok = self.agent.is_none() || self.agent == point.agent;
        let wf_ok = self.workflow.is_none() || self.workflow == point.workflow;
        tool_ok && set_ok && agent_ok && wf_ok
    }
}

/// The rules that speak of a tool, in the order written.
pub fn rules_for<'f>(file: &'f File, full: &str) -> Vec<&'f AutoRule> {
    rules_for_agent(file, full, None)
}

/// The rules that speak of a tool for a call by an agent: the program's,
/// and those of a `policy for` block of the agent or of an agent it starts
/// from.
pub fn rules_for_agent<'f>(file: &'f File, full: &str, agent: Option<&str>) -> Vec<&'f AutoRule> {
    let chain = agent
        .map(|a| crate::policy_scope::chain(file, a))
        .unwrap_or_default();
    file.autonomy_rules
        .iter()
        .filter(|r| r.agent.as_ref().is_none_or(|a| chain.contains(a)))
        .filter(|r| r.covers(file, full))
        .collect()
}

pub fn rule<'f>(file: &'f File, name: &str) -> Result<&'f AutoRule, String> {
    file.autonomy_rules
        .iter()
        .find(|r| r.name == name)
        .ok_or_else(|| {
            let all: Vec<&str> = file
                .autonomy_rules
                .iter()
                .map(|r| r.name.as_str())
                .collect();
            if all.is_empty() {
                format!("no rule `{name}`: the program's policy has no `rule ... for ...`")
            } else {
                format!("no rule `{name}`: the rules are {}", all.join(", "))
            }
        })
}

/// Whether a condition holds on a call's arguments, read by name. `Err`:
/// it could not be read.
pub fn holds(file: &File, e: &Expr, args: &Value) -> Result<bool, String> {
    let locals: Vec<(String, Value)> = args
        .as_object()
        .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default();
    let none = HashMap::new();
    let env = crate::expr::Env {
        file,
        globals: &none,
        scopes: &[],
        agents: &[],
    };
    match crate::expr::eval(e, &env, &locals, &mut crate::host::NoHost) {
        Ok(Value::Bool(b)) => Ok(b),
        Ok(v) => Err(format!("it gives {v}, not true or false")),
        Err(m) => Err(m),
    }
}

fn strictest_arm(rule: &AutoRule, full: &str) -> Level {
    rule.arms
        .iter()
        .filter(|a| a.applies(full))
        .map(|a| a.level.clone())
        .fold(Level::Auto, Level::stricter)
}

/// What the code says of a call: the level of the first arm that holds,
/// that arm's condition as written, why it could not be read if it could
/// not, and the arm. An arm that cannot be read on these arguments decides
/// the call as the strictest arm of the rule, and says so.
pub fn code_level(
    file: &File,
    rule: &AutoRule,
    full: &str,
    args: &Value,
) -> (Level, String, Option<String>, Option<usize>) {
    for (i, arm) in rule.arms.iter().enumerate() {
        if !arm.applies(full) {
            continue;
        }
        match &arm.when {
            None => return (arm.level.clone(), arm.src(), None, Some(i)),
            Some((e, _)) => match holds(file, e, args) {
                Ok(true) => return (arm.level.clone(), arm.src(), None, Some(i)),
                Ok(false) => {}
                Err(m) => return (strictest_arm(rule, full), arm.src(), Some(m), Some(i)),
            },
        }
    }
    (Level::Never, "otherwise".into(), None, None)
}

/// The loosest level `role` may set for this call, for good: the code's own, or what
/// a `may change` line of that role whose condition holds lets it reach. A
/// call the code says `never` to stays `never`, and so does what an `always`
/// arm decides.
pub fn ceiling(
    file: &File,
    rule: &AutoRule,
    full: &str,
    args: &Value,
    role: &str,
    code: &Level,
) -> Level {
    ceiling_for(file, rule, full, args, role, code, false)
}

/// As `ceiling`; for one run, the lines that say `in one run` count too.
#[allow(clippy::too_many_arguments)]
pub fn ceiling_for(
    file: &File,
    rule: &AutoRule,
    full: &str,
    args: &Value,
    role: &str,
    code: &Level,
    this_run: bool,
) -> Level {
    if *code == Level::Never {
        return Level::Never;
    }
    let (_, _, _, arm) = code_level(file, rule, full, args);
    if arm.is_some_and(|i| rule.arms[i].always) {
        return code.clone();
    }
    let mut c = code.clone();
    for b in rule
        .bounds
        .iter()
        .filter(|b| b.role == role && b.applies(full) && (this_run || !b.one_run))
    {
        let ok = match &b.when {
            None => true,
            Some((e, _)) => holds(file, e, args) == Ok(true),
        };
        if ok && b.up_to.rank() < c.rank() {
            c = b.up_to.clone();
        }
    }
    c
}

/// What decided a call.
#[derive(Debug, Clone)]
pub struct Decided {
    pub rule: String,
    pub level: Level,
    /// What the code alone says.
    pub code: Level,
    /// The arm of the code that holds, by its condition.
    pub arm: String,
    /// Its place among the rule's arms.
    pub arm_at: Option<usize>,
    /// The version of the setting that was read.
    pub version: u64,
    /// `code`, `override` (what is set of the rule), or `run` (what was
    /// answered for the rest of this run).
    pub from: &'static str,
    /// The setting used, when one was: its scope, who set it and when.
    pub scope: Option<Scope>,
    pub by: Option<String>,
    pub at: Option<u64>,
    /// Why they set it, in their own words.
    pub why: Option<String>,
    pub note: String,
}

impl Decided {
    pub fn json(&self, tool: &str) -> Value {
        let mut v = json!({"rule": self.rule, "tool": tool, "level": self.level.word(), "code": self.code.word(),
            "arm": self.arm, "version": self.version, "from": self.from, "note": self.note});
        if let Some(s) = &self.scope {
            v["scope"] = json!(s.said());
            v["set_by"] = json!(self.by);
            v["set_at"] = json!(self.at);
            if let Some(why) = &self.why {
                v["set_why"] = json!(why);
            }
        }
        v
    }
}

/// How one rule decides a call, with what is kept of it on the board.
pub fn decide(
    file: &File,
    rule: &AutoRule,
    full: &str,
    args: &Value,
    stored: &Value,
    at: At,
) -> Decided {
    let (code, arm, unread, arm_at) = code_level(file, rule, full, args);
    let mut d = Decided {
        rule: rule.name.clone(),
        level: code.clone(),
        code,
        arm,
        arm_at,
        version: stored["version"].as_u64().unwrap_or(0),
        from: "code",
        scope: None,
        by: None,
        at: None,
        why: None,
        note: String::new(),
    };
    if let Some(m) = unread {
        d.note = format!(
            "`{}` could not be read on this call ({m}): the strictest arm applies",
            d.arm
        );
        return d;
    }
    // The most specific entry that speaks of the call; the last written of
    // as specific ones.
    let arm = d.arm.clone();
    let best = |entries: &Value| {
        let mut best: Option<(Value, Scope, Level)> = None;
        for entry in entries.as_array().into_iter().flatten() {
            if entry["like"].as_str().is_some_and(|l| l != arm) {
                continue;
            }
            let scope = Scope::of(&entry["scope"]);
            if !scope.takes(file, full, at) {
                continue;
            }
            if let Some(w) = entry["when"].as_str() {
                let held = crate::parser::parse_condition(w).and_then(|e| holds(file, &e, args));
                if held != Ok(true) {
                    continue;
                }
            }
            let Some(level) = entry["level"].as_str().and_then(Level::parse) else {
                continue;
            };
            if best
                .as_ref()
                .is_none_or(|(_, s, _)| scope.rank() >= s.rank())
            {
                best = Some((entry.clone(), scope, level));
            }
        }
        best
    };
    let mut use_of = |(entry, scope, level): (Value, Scope, Level), from: &'static str| {
        let by = entry["by"].as_str().unwrap_or("");
        let top = ceiling_for(file, rule, full, args, by, &d.code, from == "run");
        d.note = String::new();
        let used = level.clone().stricter(top.clone());
        if used != level {
            d.note = format!(
                "set to `{}` by {by}, held to `{}`: the most the code lets {by} set for this call",
                level.word(),
                top.word()
            );
        }
        d.level = used;
        d.from = from;
        d.scope = Some(scope);
        d.by = Some(by.to_string());
        d.at = entry["at"].as_u64();
        let why = entry["said"].as_str().or(entry["reason"].as_str());
        d.why = why
            .map(str::trim)
            .filter(|w| !w.is_empty())
            .map(String::from);
    };
    let set = best(&stored["entries"]);
    if let Some(set) = set.clone() {
        use_of(set, "override");
    }
    if let Some(here) = best(&stored["run"]) {
        // It answers for a question: a `never` is none, and what was
        // tightened after it was said is the later word.
        let over = set.is_none_or(|(entry, _, level)| {
            here.2.rank() >= level.rank()
                || (level != Level::Never && entry["at"].as_u64() <= here.0["at"].as_u64())
        });
        if over {
            use_of(here, "run");
        }
    }
    d
}

/// The strictest of what every rule over a tool says of a call. `None`: no
/// rule speaks of it.
pub fn decide_all(file: &File, full: &str, args: &Value, stored: &Value) -> Option<Decided> {
    decide_all_at(file, full, args, stored, At::default())
}

/// As `decide_all`, for a call by an agent: its own rules count too.
pub fn decide_all_for(
    file: &File,
    full: &str,
    args: &Value,
    stored: &Value,
    agent: Option<&str>,
) -> Option<Decided> {
    decide_all_at(
        file,
        full,
        args,
        stored,
        At {
            agent,
            workflow: None,
        },
    )
}

/// As `decide_all`, for a call made where `at` says: the agent's own rules
/// count too, and the settings said of that agent or workflow.
pub fn decide_all_at(
    file: &File,
    full: &str,
    args: &Value,
    stored: &Value,
    at: At,
) -> Option<Decided> {
    let mut best: Option<Decided> = None;
    for r in rules_for_agent(file, full, at.agent) {
        let d = decide(file, r, full, args, &stored[&r.name], at);
        best = match best {
            Some(b) if b.level.rank() >= d.level.rank() => Some(b),
            _ => Some(d),
        };
    }
    best
}

/// What the board keeps of every rule. A board that keeps nothing keeps no
/// setting: the code alone speaks.
pub fn stored(board: &dyn Board) -> Value {
    board
        .keep_at(&|_| Some(vec![part(&["rules"])]), &mut |doc| {
            Ok(doc.get("rules").cloned().unwrap_or(json!({})))
        })
        .unwrap_or(json!({}))
}

/// Beside what the board keeps, what was answered for the rest of this run
/// (`always this run`), read from its journal.
pub fn said_here(journal: &crate::journal::Journal, stored: &mut Value) {
    for e in journal.of_kind("ask.answered") {
        let said = &e["data"]["value"];
        let Some(rule) = said["rule"].as_str().filter(|_| said["always"] == "run") else {
            continue;
        };
        if !stored.is_object() {
            *stored = json!({});
        }
        let kept = &mut stored[rule]["run"];
        if !kept.is_array() {
            *kept = json!([]);
        }
        if let Some(kept) = kept.as_array_mut() {
            kept.push(said["entry"].clone());
        }
    }
}

/// One change to a rule's setting.
#[derive(Debug, Clone, Default)]
pub struct Change {
    pub rule: String,
    /// `None`: back to the code.
    pub level: Option<Level>,
    pub when: Option<String>,
    /// The arm of the code it speaks of, by its condition.
    pub like: Option<String>,
    /// What it speaks of: every call, or a tool, a set, an agent, a workflow.
    pub scope: Scope,
    pub by: String,
    pub reason: String,
    /// The person's own words, where `reason` holds more than those.
    pub said: Option<String>,
    /// Where it came from: `leash rules`, the server, an answer, a test.
    pub via: String,
    /// Names the change: the same key twice changes the rule once.
    pub key: String,
}

impl Change {
    /// What it sets, as it is kept.
    fn entry(&self, now: u64) -> Value {
        let level = self.level.as_ref().map(Level::word);
        let mut entry = json!({"level": level, "when": self.when, "like": self.like,
            "by": self.by, "at": now, "reason": self.reason});
        if !self.scope.is_empty() {
            entry["scope"] = self.scope.json();
        }
        if let Some(words) = &self.said {
            entry["said"] = json!(words);
        }
        entry
    }

    /// Set by an answer to the question `id`: the words given with it are
    /// kept with the setting.
    pub fn answers(&mut self, answer: &str, id: &str, why: Option<&str>) {
        let why = why.map(str::trim).unwrap_or("");
        self.said = Some(why.to_string());
        self.reason = format!("{answer} always, answering {id}");
        if !why.is_empty() {
            self.reason.push_str(&format!(": {why}"));
        }
    }

    /// What goes beside an answer that speaks for the rest of its run.
    pub fn here(&self, now: u64) -> Value {
        json!({"always": "run", "rule": self.rule, "entry": self.entry(now)})
    }
}

fn summary(entries: &[Value]) -> String {
    if entries.is_empty() {
        return "code".into();
    }
    entries
        .iter()
        .map(|e| {
            let mut s = e["level"].as_str().unwrap_or("").to_string();
            let scope = Scope::of(&e["scope"]);
            if !scope.is_empty() {
                s.push_str(&format!(" for {}", scope.said()));
            }
            if let Some(l) = e["like"].as_str() {
                s.push_str(&format!(" for calls under `{l}`"));
            }
            if let Some(w) = e["when"].as_str() {
                s.push_str(&format!(" when {w}"));
            }
            s
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// Records a change, one transaction on the board: `{version, from, to}`.
pub fn record(board: &dyn Board, c: &Change, now: u64) -> Result<Value, String> {
    board.keep_at(&|_| Some(vec![part(&["rules", &c.rule])]), &mut |doc| {
        if !doc.is_object() {
            *doc = json!({});
        }
        let all = doc
            .as_object_mut()
            .unwrap()
            .entry("rules")
            .or_insert_with(|| json!({}));
        if !all.is_object() {
            *all = json!({});
        }
        let r = all
            .as_object_mut()
            .unwrap()
            .entry(c.rule.clone())
            .or_insert_with(|| json!({"version": 0, "entries": [], "history": []}));
        if !c.key.is_empty() {
            if let Some(h) = r["history"]
                .as_array()
                .and_then(|h| h.iter().find(|h| h["key"] == c.key.as_str()))
            {
                return Ok(json!({"version": h["version"], "from": h["from"], "to": h["to"], "again": true}));
            }
        }
        let mut entries = r["entries"].as_array().cloned().unwrap_or_default();
        let before = summary(&entries);
        let same_scope = |e: &Value| Scope::of(&e["scope"]) == c.scope;
        match &c.level {
            // Back to the code: everything, or what was said of this scope.
            None if c.scope.is_empty() => entries.clear(),
            None => entries.retain(|e| !same_scope(e)),
            Some(_) => {
                if c.when.is_none() && c.like.is_none() {
                    // Said of every call of the scope: what was said of
                    // some of them is over.
                    entries.retain(|e| !same_scope(e));
                } else {
                    entries.retain(|e| {
                        !same_scope(e)
                            || e["when"].as_str() != c.when.as_deref()
                            || e["like"].as_str() != c.like.as_deref()
                    });
                }
                entries.push(c.entry(now));
            }
        }
        let after = summary(&entries);
        let version = r["version"].as_u64().unwrap_or(0) + 1;
        r["version"] = json!(version);
        r["entries"] = Value::Array(entries);
        if !r["history"].is_array() {
            r["history"] = json!([]);
        }
        let h = r["history"].as_array_mut().unwrap();
        let mut line = json!({"at": now, "by": c.by, "from": before, "to": after, "reason": c.reason,
            "via": c.via, "version": version, "key": c.key});
        if !c.scope.is_empty() {
            line["scope"] = c.scope.json();
        }
        h.push(line);
        if h.len() > HISTORY {
            let extra = h.len() - HISTORY;
            h.drain(..extra);
        }
        Ok(json!({"version": version, "from": before, "to": after}))
    })
}

fn bounds_said(rule: &AutoRule, role: Option<&str>) -> String {
    let lines: Vec<String> = rule
        .bounds
        .iter()
        .filter(|b| role.is_none_or(|r| r == b.role))
        .map(|b| {
            let rest = b.said();
            let rest = rest
                .split_once(&b.up_to.word())
                .map(|(_, r)| r)
                .unwrap_or("");
            format!("{} up to `{}`{rest}", b.role, b.up_to.word())
        })
        .collect();
    if lines.is_empty() {
        "nobody may loosen it".into()
    } else {
        lines.join("; ")
    }
}

/// The roles that may tighten a rule: those of its `may change` lines, and
/// those it asks.
fn tighteners(rule: &AutoRule) -> Vec<String> {
    let lasting = rule.bounds.iter().filter(|b| !b.one_run);
    let mut out: Vec<String> = lasting.map(|b| b.role.clone()).collect();
    for a in &rule.arms {
        if let Level::Ask(r) = &a.level {
            out.push(r.clone());
        }
    }
    out.sort();
    out.dedup();
    out
}

/// The inputs of the one tool a condition is read on: the scope's tool, or
/// the one the rule names, when it has a contract.
fn inputs_for(file: &File, rule: &AutoRule, tool: Option<&str>) -> Option<(String, Vec<String>)> {
    let tool = tool.or(rule.single())?;
    if tool.ends_with('*') {
        return None;
    }
    file.contract(tool).map(|c| {
        (
            tool.to_string(),
            c.inputs.iter().map(|(n, _)| n.clone()).collect(),
        )
    })
}

/// A condition a person writes, read and held to the names the tool takes.
fn condition(file: &File, rule: &AutoRule, tool: Option<&str>, src: &str) -> Result<Expr, String> {
    let e = crate::parser::parse_condition(src).map_err(|m| format!("`when {src}`: {m}"))?;
    if let Some((tool, inputs)) = inputs_for(file, rule, tool) {
        let mut read = vec![];
        crate::expr::reads(&e, &mut vec![], &mut read);
        for n in read {
            if !inputs.contains(&n) && file.rule(&n).is_none() && file.func(&n).is_none() {
                return Err(format!(
                    "`when {src}`: `{tool}` takes no `{n}` (it takes {})",
                    inputs.join(", ")
                ));
            }
        }
    }
    Ok(e)
}

/// The inputs of the one tool a rule names, when it names one that has a
/// contract.
pub fn inputs_of(file: &File, target: &str) -> Option<Vec<String>> {
    if target.ends_with('*') {
        return None;
    }
    file.contract(target)
        .map(|c| c.inputs.iter().map(|(n, _)| n.clone()).collect())
}

/// Every scope a setting of a rule can speak of, for a person to choose
/// from: the tools it covers, their sets, the agents and the workflows.
pub fn scopes(file: &File, rule: &AutoRule) -> Vec<Scope> {
    let mut out = vec![Scope::default()];
    let tools = rule.covered(file);
    if rule.single().is_none() {
        let mut sets: Vec<String> = tools
            .iter()
            .filter_map(|t| t.rsplit_once('.').map(|(s, _)| s.to_string()))
            .collect();
        sets.dedup();
        sets.sort();
        sets.dedup();
        for s in sets {
            out.push(Scope {
                set: Some(s),
                ..Default::default()
            });
        }
        for t in &tools {
            out.push(Scope {
                tool: Some(t.clone()),
                ..Default::default()
            });
        }
    }
    let agents: Vec<String> = match &rule.agent {
        Some(a) => file
            .agents
            .iter()
            .filter(|x| crate::policy_scope::chain(file, &x.name).contains(a))
            .map(|x| x.name.clone())
            .collect(),
        None => file.agents.iter().map(|x| x.name.clone()).collect(),
    };
    for a in agents {
        out.push(Scope {
            agent: Some(a),
            ..Default::default()
        });
    }
    for w in &file.workflows {
        out.push(Scope {
            workflow: Some(w.name.clone()),
            ..Default::default()
        });
    }
    out
}

/// Whether a scope is one the rule can be set for: a tool it covers, a set
/// one of them is in, a declared agent, a declared workflow.
pub fn scope_ok(file: &File, rule: &AutoRule, scope: &Scope) -> Result<(), String> {
    let tools = rule.covered(file);
    if let Some(t) = &scope.tool {
        if !tools.contains(t) {
            let hint = crate::check::near(t, tools.iter().map(String::as_str));
            return Err(format!(
                "rule `{}` does not speak of `{t}`{hint}: it speaks of {}",
                rule.name,
                if tools.is_empty() {
                    "no declared tool".to_string()
                } else {
                    tools.join(", ")
                }
            ));
        }
    }
    if let Some(s) = &scope.set {
        if !tools
            .iter()
            .any(|t| t.rsplit_once('.').is_some_and(|(x, _)| x == s))
        {
            return Err(format!(
                "rule `{}` speaks of no tool of set `{s}`",
                rule.name
            ));
        }
    }
    if let (Some(t), Some(s)) = (&scope.tool, &scope.set) {
        if t.rsplit_once('.').map(|(x, _)| x) != Some(s.as_str()) {
            return Err(format!("`{t}` is not a tool of set `{s}`"));
        }
    }
    if let Some(a) = &scope.agent {
        if file.agent(a).is_none() {
            let hint = crate::check::near(a, file.agents.iter().map(|x| x.name.as_str()));
            return Err(format!("no agent `{a}`{hint}"));
        }
        if let Some(own) = &rule.agent {
            if !crate::policy_scope::chain(file, a).contains(own) {
                return Err(format!(
                    "rule `{}` is of the policy for {own}, and speaks of no call by `{a}`",
                    rule.name
                ));
            }
        }
    }
    if let Some(w) = &scope.workflow {
        if file.workflow(w).is_none() {
            let hint = crate::check::near(w, file.workflows.iter().map(|x| x.name.as_str()));
            return Err(format!("no workflow `{w}`{hint}"));
        }
    }
    Ok(())
}

/// What a person names after `for`: `tool mail.send`, `set mail`, `agent
/// support`, `workflow main`, or a bare name read as the one of them it is
/// (a tool by its short name too). Several, separated by `,` or `and`.
pub fn parse_scope(file: &File, rule: &AutoRule, words: &[String]) -> Result<Scope, String> {
    let mut scope = Scope::default();
    let mut i = 0;
    let tools = rule.covered(file);
    while i < words.len() {
        let w = words[i].trim_end_matches(',');
        if w.is_empty() || w == "and" || w == "," {
            i += 1;
            continue;
        }
        let (kind, name) = match w {
            "tool" | "set" | "agent" | "workflow" if i + 1 < words.len() => {
                i += 1;
                (
                    Some(w.to_string()),
                    words[i].trim_end_matches(',').to_string(),
                )
            }
            _ => (None, w.to_string()),
        };
        i += 1;
        let kind = match kind {
            Some(k) => k,
            None => {
                let mut found = vec![];
                if tools
                    .iter()
                    .any(|t| *t == name || t.rsplit('.').next() == Some(name.as_str()))
                {
                    found.push("tool");
                }
                if tools
                    .iter()
                    .any(|t| t.rsplit_once('.').is_some_and(|(s, _)| s == name))
                {
                    found.push("set");
                }
                if file.agent(&name).is_some() {
                    found.push("agent");
                }
                if file.workflow(&name).is_some() {
                    found.push("workflow");
                }
                match found.as_slice() {
                    [one] => one.to_string(),
                    [] => {
                        return Err(format!(
                            "`{name}` is no tool rule `{}` speaks of, no set, agent or workflow of the program",
                            rule.name
                        ))
                    }
                    many => {
                        return Err(format!(
                            "`{name}` is a {} of the program: say which (`for {} {name}`)",
                            many.join(" and a "),
                            many[0]
                        ))
                    }
                }
            }
        };
        let slot = match kind.as_str() {
            "tool" => {
                // By its short name, where one tool the rule covers has it.
                let full = if name.contains('.') {
                    name.clone()
                } else {
                    let hits: Vec<&String> = tools
                        .iter()
                        .filter(|t| t.rsplit('.').next() == Some(name.as_str()))
                        .collect();
                    match hits.as_slice() {
                        [one] => (*one).clone(),
                        [] => name.clone(),
                        many => {
                            return Err(format!(
                                "`{name}` names {}: write the set too",
                                many.iter()
                                    .map(|t| format!("`{t}`"))
                                    .collect::<Vec<_>>()
                                    .join(" and ")
                            ))
                        }
                    }
                };
                (&mut scope.tool, full)
            }
            "set" => (&mut scope.set, name),
            "agent" => (&mut scope.agent, name),
            "workflow" => (&mut scope.workflow, name),
            _ => unreachable!(),
        };
        if slot.0.is_some() {
            return Err(format!("a scope names one {kind}"));
        }
        *slot.0 = Some(slot.1);
    }
    scope_ok(file, rule, &scope)?;
    Ok(scope)
}

/// Whether `role` may set `rule` to `level`, for the calls of `scope`:
/// tighter, by a role that holds the rule; looser, only up to what that
/// role's `may change` lines reach.
pub fn may_set(
    file: &File,
    rule: &AutoRule,
    level: &Level,
    when: Option<&str>,
    role: &str,
) -> Result<(), String> {
    may_set_for(file, rule, level, when, role, &Scope::default())
}

/// As `may_set`, for one scope.
pub fn may_set_for(
    file: &File,
    rule: &AutoRule,
    level: &Level,
    when: Option<&str>,
    role: &str,
    scope: &Scope,
) -> Result<(), String> {
    if !file.roles.iter().any(|r| r == role) {
        return Err(format!("role `{role}` is not declared"));
    }
    if let Level::Ask(r) = level {
        if !file.roles.iter().any(|x| x == r) {
            return Err(format!("`ask {r}`: role `{r}` is not declared"));
        }
    }
    scope_ok(file, rule, scope)?;
    if let Some(w) = when {
        condition(file, rule, scope.tool.as_deref(), w)?;
    }
    let tight = tighteners(rule);
    if !tight.iter().any(|r| r == role) {
        return Err(format!(
            "`{role}` may not change rule `{}`: it is for {}",
            rule.name,
            if tight.is_empty() {
                "nobody: no `may change` line names a role".to_string()
            } else {
                tight.join(", ")
            }
        ));
    }
    // The tools the setting speaks of: what the scope names, else all.
    let tools: Vec<String> = rule
        .covered(file)
        .into_iter()
        .filter(|t| scope.tool.as_ref().is_none_or(|x| x == t))
        .filter(|t| {
            scope
                .set
                .as_ref()
                .is_none_or(|s| t.rsplit_once('.').is_some_and(|(x, _)| x == s))
        })
        .collect();
    let speaks =
        |applies: &dyn Fn(&str) -> bool| tools.is_empty() || tools.iter().any(|t| applies(t));
    // The arms that can decide a call of the scope.
    let reached = |a: &crate::ast::RuleArm| {
        tools.is_empty()
            || tools
                .iter()
                .any(|t| rule.arms_for(t).iter().any(|x| std::ptr::eq(*x, a)))
    };
    // As strict as every arm that is not `never`: it only tightens.
    let top = rule
        .arms
        .iter()
        .filter(|a| a.level != Level::Never && reached(a))
        .map(|a| a.level.rank())
        .max()
        .unwrap_or(3);
    if level.rank() >= top {
        return Ok(());
    }
    // What `always` and `never` keep, no setting loosens.
    if !rule
        .arms
        .iter()
        .any(|a| !a.always && a.level != Level::Never && reached(a))
    {
        return Err(format!(
            "rule `{}`: the code keeps {} as it is (`always` or `never`): it can only be tightened",
            rule.name,
            if scope.is_empty() {
                "every call".to_string()
            } else {
                format!("the calls of {}", scope.said())
            }
        ));
    }
    let reach = rule
        .bounds
        .iter()
        .filter(|b| b.role == role && !b.one_run && speaks(&|t| b.applies(t)))
        .map(|b| b.up_to.rank())
        .min();
    match reach {
        Some(r) if r <= level.rank() => Ok(()),
        _ => Err(format!(
            "rule `{}`: `{role}` may not loosen it to `{}`{}. The code lets {}; anything else can only be tightened",
            rule.name,
            level.word(),
            if scope.is_empty() { String::new() } else { format!(" for {}", scope.said()) },
            bounds_said(rule, None)
        )),
    }
}

fn now() -> u64 {
    chrono::Utc::now().timestamp_millis().max(0) as u64
}

/// `ask` alone asks whom the rule already asks.
fn level_of(r: &AutoRule, level: &str) -> Result<Level, String> {
    let mut level_text = level.trim().to_string();
    if level_text == "ask" {
        match r.arms.iter().find_map(|a| match &a.level {
            Level::Ask(w) => Some(w.clone()),
            _ => None,
        }) {
            Some(w) => level_text = format!("ask {w}"),
            None => return Err("`ask` says whom: `ask owner`".into()),
        }
    }
    Level::parse(&level_text)
        .ok_or_else(|| format!("`{level}` is not a level: auto, notify, ask <role> or never"))
}

/// `leash rules <program> set <rule> <level> [when <cond>]`, and the server's
/// `POST /rules/{name}`.
#[allow(clippy::too_many_arguments)]
pub fn set(
    file: &File,
    board: &dyn Board,
    name: &str,
    level: &str,
    when: Option<&str>,
    role: &str,
    reason: &str,
    via: &str,
) -> Result<Value, String> {
    set_for(
        file,
        board,
        name,
        level,
        when,
        &Scope::default(),
        role,
        reason,
        via,
    )
}

/// As `set`, for the calls of one scope.
#[allow(clippy::too_many_arguments)]
pub fn set_for(
    file: &File,
    board: &dyn Board,
    name: &str,
    level: &str,
    when: Option<&str>,
    scope: &Scope,
    role: &str,
    reason: &str,
    via: &str,
) -> Result<Value, String> {
    let r = rule(file, name)?;
    let level = level_of(r, level)?;
    let when = when.map(str::trim).filter(|w| !w.is_empty());
    may_set_for(file, r, &level, when, role, scope)?;
    record(
        board,
        &Change {
            rule: name.into(),
            level: Some(level),
            when: when.map(String::from),
            like: None,
            scope: scope.clone(),
            by: role.into(),
            reason: reason.into(),
            said: None,
            via: via.into(),
            key: String::new(),
        },
        now(),
    )
}

/// Back to what the code says.
pub fn reset(
    file: &File,
    board: &dyn Board,
    name: &str,
    role: &str,
    reason: &str,
    via: &str,
) -> Result<Value, String> {
    reset_for(file, board, name, &Scope::default(), role, reason, via)
}

/// Back to what the code says, for one scope (all of them, with none).
pub fn reset_for(
    file: &File,
    board: &dyn Board,
    name: &str,
    scope: &Scope,
    role: &str,
    reason: &str,
    via: &str,
) -> Result<Value, String> {
    let r = rule(file, name)?;
    if !tighteners(r).iter().any(|x| x == role) {
        return Err(format!(
            "`{role}` may not change rule `{name}`: it is for {}",
            tighteners(r).join(", ")
        ));
    }
    scope_ok(file, r, scope)?;
    record(
        board,
        &Change {
            rule: name.into(),
            level: None,
            scope: scope.clone(),
            by: role.into(),
            reason: reason.into(),
            via: via.into(),
            ..Default::default()
        },
        now(),
    )
}

/// "Yes, and from now on": a person who answers a rule's question with
/// `always` sets the rule for calls like this one, the same arm of the code
/// (and the `when` they give), and, where the rule speaks of several tools,
/// for this tool: `auto` on a yes, `never` on a no. A yes is held to the
/// `may change` lines of their role, on this very call; `this_run`: it is for
/// the run that asks alone, and the lines that say `in one run` count too.
#[allow(clippy::too_many_arguments)]
pub fn always(
    file: &File,
    name: &str,
    tool: &str,
    args: &Value,
    approve: bool,
    when: Option<&str>,
    role: &str,
    this_run: bool,
) -> Result<Change, String> {
    let r = rule(file, name)?;
    let (code, arm, _, _) = code_level(file, r, tool, args);
    let scope = if r.single().is_some() || tool.is_empty() {
        Scope::default()
    } else {
        Scope {
            tool: Some(tool.to_string()),
            ..Default::default()
        }
    };
    let when = when.map(str::trim).filter(|w| !w.is_empty());
    if let Some(w) = when {
        let e = condition(
            file,
            r,
            scope
                .tool
                .as_deref()
                .or(Some(tool))
                .filter(|t| !t.is_empty()),
            w,
        )?;
        if holds(file, &e, args) != Ok(true) {
            return Err(format!(
                "`when {w}` does not hold for the call you are answering ({tool} {}): it would not speak of calls like it",
                crate::expr::short(args, 200)
            ));
        }
    }
    let level = if approve {
        let top = ceiling_for(file, r, tool, args, role, &code, this_run);
        if top != Level::Auto {
            // What the role may not say for good, it may for this run.
            let here =
                !this_run && ceiling_for(file, r, tool, args, role, &code, true) == Level::Auto;
            return Err(format!(
                "not recorded: rule `{name}` lets {role} loosen this call up to `{}` at most ({}). Answer {} to let this one call through",
                top.word(),
                bounds_said(r, Some(role)),
                if here {
                    "`always` for this run alone (`--always run`, or `\"always\": \"run\"`), or without it"
                } else {
                    "without `always`"
                }
            ));
        }
        Level::Auto
    } else {
        let here = this_run && r.bounds.iter().any(|b| b.role == role);
        if !here && !tighteners(r).iter().any(|x| x == role) {
            return Err(format!("`{role}` may not change rule `{name}`"));
        }
        Level::Never
    };
    Ok(Change {
        rule: name.into(),
        level: Some(level),
        when: when.map(String::from),
        like: Some(arm),
        scope,
        by: role.into(),
        reason: String::new(),
        said: None,
        via: "answer".into(),
        key: String::new(),
    })
}

/// How far a yes to this call may go by one of these roles: `true` for every
/// run (`approve always`), `"run"` for the rest of the one that asks, `null`
/// for this call alone.
pub fn how_far(file: &File, name: &str, tool: &str, args: &Value, roles: &[String]) -> Value {
    let may = |this_run: bool| {
        roles
            .iter()
            .any(|role| always(file, name, tool, args, true, None, role, this_run).is_ok())
    };
    match may(false) {
        true => json!(true),
        false if may(true) => json!("run"),
        false => Value::Null,
    }
}

/// `leash answer RUN ask-id approve --always [--when COND]`: the answer, and
/// the setting it makes, or neither.
#[allow(clippy::too_many_arguments)]
pub fn answer_always(
    file: &File,
    board: &dyn Board,
    journal: &str,
    id: &str,
    answer: &str,
    when: Option<&str>,
    role: &str,
    this_run: bool,
) -> Result<Value, String> {
    answer_always_as(
        file, board, journal, id, answer, when, role, this_run, None, None,
    )
}

/// As `answer_always`, by the person `who`, with `why`: the words given with
/// a no. They are on record with the answer, kept with the setting, and what
/// an agent is told of the calls it then refuses.
#[allow(clippy::too_many_arguments)]
pub fn answer_always_as(
    file: &File,
    board: &dyn Board,
    journal: &str,
    id: &str,
    answer: &str,
    when: Option<&str>,
    role: &str,
    this_run: bool,
    who: Option<&str>,
    why: Option<&str>,
) -> Result<Value, String> {
    let approve = match answer {
        "approve" => true,
        "reject" => false,
        _ => return Err("`always` goes with `approve` or `reject`".into()),
    };
    if approve && why.is_some() {
        return Err("a reason goes with `reject`: it says why the answer is no".into());
    }
    let _turn = crate::journal::take_turn(journal)?;
    let mut j = crate::journal::Journal::existing_for_writing(journal)?;
    let ask = j
        .pending()
        .into_iter()
        .find(|e| e["data"]["id"] == id)
        .ok_or_else(|| format!("nothing is waiting under `{id}`"))?;
    let ctx = &ask["data"]["context"];
    let Some(name) = ctx["rule"].as_str() else {
        return Err(format!(
            "`{id}` is not asked by a rule of the policy: `always` sets a rule, and there is none to set here"
        ));
    };
    if !ask["data"]["roles"]
        .as_array()
        .is_some_and(|r| r.iter().any(|x| x == role))
    {
        return Err(format!("role `{role}` may not decide this"));
    }
    let mut change = always(
        file,
        name,
        ctx["tool"].as_str().unwrap_or(""),
        &ctx["args"],
        approve,
        when,
        role,
        this_run,
    )?;
    change.answers(answer, id, why);
    let with_why = |mut v: Value| {
        if let Some(w) = why.map(str::trim).filter(|w| !w.is_empty()) {
            v["reason"] = json!(w);
        }
        Some(v)
    };
    if this_run {
        let done = json!({"to": summary(&[change.entry(now())])});
        j.record_answer_as(id, answer, with_why(change.here(now())), role, who)?;
        return Ok(with_others(
            done,
            also_answered(file, board, &mut j, id, answer, (role, who)),
        ));
    }
    change.key = format!("answer:{journal}:{id}");
    let done = record(board, &change, now())?;
    let value = json!({"always": true, "rule": name, "version": done["version"], "to": done["to"]});
    j.record_answer_as(id, answer, with_why(value), role, who)?;
    Ok(with_others(
        done,
        also_answered(file, board, &mut j, id, answer, (role, who)),
    ))
}

fn with_others(mut done: Value, others: Vec<String>) -> Value {
    if !others.is_empty() {
        done["also"] = json!(others);
    }
    done
}

/// What `always` says holds for the questions already open as it does for the
/// calls to come: those of this run the rule asked, and would no longer ask,
/// get the same answer. `first` is the question that was answered. The ids of
/// the others; a call a person signs for (AP2) is never among them.
pub fn also_answered(
    file: &File,
    board: &dyn Board,
    j: &mut crate::journal::Journal,
    first: &str,
    answer: &str,
    (role, who): (&str, Option<&str>),
) -> Vec<String> {
    let mut kept = stored(board);
    said_here(j, &mut kept);
    let settled = match answer {
        "approve" => Level::Auto,
        _ => Level::Never,
    };
    let mut done = vec![];
    for ask in j.pending() {
        let (id, ctx) = (&ask["data"]["id"], &ask["data"]["context"]);
        let (Some(id), Some(rule)) = (id.as_str(), ctx["rule"].as_str()) else {
            continue;
        };
        let may = ask["data"]["roles"].as_array();
        let may = may.is_some_and(|r| r.iter().any(|x| x == role));
        if id == first || !may || !ctx["call"].is_null() {
            continue;
        }
        let full = ctx["tool"].as_str().unwrap_or("");
        let args = &ctx["args"];
        // Where the call is made from, as it was weighed.
        let weighed = j.of_kind("rule.applied").find(|e| {
            let key = e["data"]["key"].as_str().unwrap_or("");
            e["addr"] == ask["addr"] && !key.is_empty() && id.contains(&key[..8.min(key.len())])
        });
        let Some(d) = weighed.map(|e| e["data"].clone()) else {
            continue;
        };
        let at = At {
            agent: d["agent"].as_str(),
            workflow: d["workflow"].as_str(),
        };
        let now = decide_all_at(file, full, args, &kept, at);
        let now_why = now.as_ref().and_then(|d| d.why.clone());
        let now_why = now_why.filter(|_| answer == "reject");
        if d["rule"] == rule && now.is_some_and(|d| d.level == settled) {
            let mut value = json!({"with": first});
            if let Some(why) = now_why {
                value["reason"] = json!(why);
            }
            if j.record_answer_as(id, answer, Some(value), role, who)
                .is_ok()
            {
                done.push(id.to_string());
            }
        }
    }
    done
}

fn arm_json(a: &crate::ast::RuleArm) -> Value {
    let mut v = json!({"level": a.level.word(), "when": a.when.as_ref().map(|w| w.1.clone())});
    if !a.tools.is_empty() {
        v["for"] = json!(a.tools);
    }
    if a.always {
        v["always"] = json!(true);
    }
    if a.untrusted {
        v["even_untrusted"] = json!(true);
    }
    if let Some((to, after)) = &a.backup {
        v["backup"] = json!({"to": to, "after": after});
    }
    if let Some(t) = &a.timeout {
        v["timeout"] = json!(t);
    }
    if let Some(words) = &a.refused {
        v["refused"] = json!({"skip": words});
    }
    if let Some(s) = &a.skip {
        v["skip"] = json!(s);
    }
    if a.queued {
        v["queued"] = json!(true);
        if a.as_asked {
            v["as_asked"] = json!(true);
        }
    }
    v
}

fn bound_json(b: &crate::ast::RuleBound) -> Value {
    let mut v = json!({"role": b.role, "up_to": b.up_to.word(), "when": b.when.as_ref().map(|w| w.1.clone())});
    if !b.tools.is_empty() {
        v["for"] = json!(b.tools);
    }
    if b.untrusted {
        v["even_untrusted"] = json!(true);
    }
    if b.one_run {
        v["in_one_run"] = json!(true);
    }
    v
}

/// One scope of a rule, for a screen of settings: what the code says of its
/// calls, the loosest each role may set, and the setting that holds there
/// now with the scope it comes from.
fn scope_view(file: &File, r: &AutoRule, scope: &Scope, entries: &[Value]) -> Value {
    let tools: Vec<String> = match (&scope.tool, &scope.set) {
        (Some(t), _) => vec![t.clone()],
        (None, Some(s)) => r
            .covered(file)
            .into_iter()
            .filter(|t| t.rsplit_once('.').is_some_and(|(x, _)| x == s))
            .collect(),
        _ => vec![],
    };
    let speaks =
        |applies: &dyn Fn(&str) -> bool| tools.is_empty() || tools.iter().any(|t| applies(t));
    let code: Vec<Value> = r
        .arms
        .iter()
        .filter(|a| speaks(&|t| a.applies(t)))
        .map(arm_json)
        .collect();
    let may: Vec<Value> = r
        .bounds
        .iter()
        .filter(|b| speaks(&|t| b.applies(t)))
        .map(bound_json)
        .collect();
    // The setting that speaks of all of this scope: the most specific, the
    // last written of as specific ones. Those that speak of part of it
    // (a condition, an arm, a narrower scope) are listed beside.
    let mut now: Option<(&Value, Scope)> = None;
    let mut partly = vec![];
    for e in entries {
        let s = Scope::of(&e["scope"]);
        if !s.within(scope) {
            if scope.within(&s) && s != *scope {
                partly.push(e.clone());
            }
            continue;
        }
        if e["when"].is_string() || e["like"].is_string() {
            partly.push(e.clone());
            continue;
        }
        if now.as_ref().is_none_or(|(_, b)| s.rank() >= b.rank()) {
            now = Some((e, s));
        }
    }
    let mut v = json!({
        "scope": scope.json(),
        "said": scope.said(),
        "code": code,
        "may_change": may,
        "now": now.as_ref().map(|(e, _)| e["level"].clone()).unwrap_or(json!("code")),
        "from": now.as_ref().map(|(_, s)| json!(s.said())).unwrap_or(json!("code")),
    });
    if let Some((e, _)) = &now {
        v["set_by"] = e["by"].clone();
        v["set_at"] = e["at"].clone();
    }
    if !partly.is_empty() {
        v["also"] = Value::Array(partly);
    }
    for k in ["tool", "set", "agent", "workflow"] {
        if let Some(x) = scope.json().get(k) {
            v["kind"] = json!(k);
            v["name"] = x.clone();
        }
    }
    if scope.is_empty() {
        v["kind"] = json!("program");
    }
    v
}

/// Every rule: what the code says, what is set now, and what was changed;
/// for each, every scope it can be set for, with what holds there now.
pub fn show(file: &File, board: &dyn Board) -> Value {
    let kept = stored(board);
    let list: Vec<Value> = file
        .autonomy_rules
        .iter()
        .map(|r| {
            let k = &kept[&r.name];
            let entries = k["entries"].as_array().cloned().unwrap_or_default();
            let mut v = json!({
                "name": r.name,
                "for": r.target,
                "tools": r.covered(file),
                "code": r.arms.iter().map(arm_json).collect::<Vec<_>>(),
                "may_change": r.bounds.iter().map(bound_json).collect::<Vec<_>>(),
                "set": entries,
                "now": summary(&entries),
                "version": k["version"].as_u64().unwrap_or(0),
                "history": k["history"].as_array().cloned().unwrap_or_default(),
                "scopes": scopes(file, r).iter().map(|s| scope_view(file, r, s, &entries)).collect::<Vec<_>>(),
            });
            if let Some(a) = &r.agent {
                v["agent"] = json!(a);
            }
            v
        })
        .collect();
    json!({"rules": list})
}

/// After the level: `for <scope>` and `when <condition>`, in that order.
fn scope_and_when(
    file: &File,
    board_rule: &AutoRule,
    rest: &[String],
) -> Result<(Scope, Option<String>), String> {
    let mut i = 0;
    let mut scope = Scope::default();
    if rest.first().map(String::as_str) == Some("for") {
        let end = rest.iter().position(|w| w == "when").unwrap_or(rest.len());
        scope = parse_scope(file, board_rule, &rest[1..end])?;
        i = end;
    }
    let when = match rest.get(i).map(String::as_str) {
        None => None,
        Some("when") if rest.len() > i + 1 => Some(rest[i + 1..].join(" ")),
        Some(other) => {
            return Err(format!(
                "`{other}`: after the level comes `for <tool, set, agent or workflow>`, then `when <condition>`, or nothing"
            ))
        }
    };
    Ok((scope, when))
}

/// `leash rules <program> [set RULE LEVEL [for SCOPE] [when COND] | reset RULE [for SCOPE]]`.
pub fn command(
    file: &File,
    board: &dyn Board,
    args: &[String],
    role: Option<&str>,
    reason: &str,
) -> Result<i32, String> {
    match args.first().map(String::as_str) {
        None => {
            let s = show(file, board);
            let rules = s["rules"].as_array().cloned().unwrap_or_default();
            if rules.is_empty() {
                println!("the policy has no rule the owner can adjust");
            }
            for r in rules {
                println!("rule {} for {}", r["name"].as_str().unwrap_or(""), r["for"].as_str().unwrap_or(""));
                for a in r["code"].as_array().into_iter().flatten() {
                    let word = format!(
                        "{}{}",
                        if a["always"] == true { "always " } else { "" },
                        a["level"].as_str().unwrap_or("")
                    );
                    let mut line = format!("  {word:<12}");
                    if let Some(t) = a["for"].as_array() {
                        let t: Vec<&str> = t.iter().filter_map(Value::as_str).collect();
                        line.push_str(&format!(" for {}", t.join(", ")));
                    }
                    match a["when"].as_str() {
                        Some(w) => line.push_str(&format!(" when {w}")),
                        None if a["for"].is_array() => {}
                        None => line.push_str(" otherwise"),
                    }
                    if a["even_untrusted"] == true {
                        line.push_str(" even untrusted");
                    }
                    if let Some(b) = a["backup"].as_object() {
                        line.push_str(&format!(
                            ", else {} after {}",
                            b["to"].as_str().unwrap_or(""),
                            b["after"].as_str().unwrap_or("")
                        ));
                    }
                    if let Some(t) = a["timeout"].as_str() {
                        line.push_str(&format!(", timeout {t}"));
                        if let Some(s) = a["skip"].as_str() {
                            line.push_str(&format!(" skip \"{s}\""));
                        }
                    }
                    if a["refused"].is_object() {
                        line.push_str(", refused skip");
                        if let Some(s) = a["refused"]["skip"].as_str().filter(|s| !s.is_empty()) {
                            line.push_str(&format!(" \"{s}\""));
                        }
                    }
                    if a["queued"] == true {
                        line.push_str(", queued");
                        if a["as_asked"] == true {
                            line.push_str(" as asked");
                        }
                    }
                    println!("{line}");
                }
                for b in r["may_change"].as_array().into_iter().flatten() {
                    println!(
                        "  {} may change it up to {}{}{}{}{}",
                        b["role"].as_str().unwrap_or(""),
                        b["up_to"].as_str().unwrap_or(""),
                        if b["in_one_run"] == true { " in one run" } else { "" },
                        b["for"]
                            .as_array()
                            .map(|t| format!(
                                " for {}",
                                t.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")
                            ))
                            .unwrap_or_default(),
                        b["when"].as_str().map(|w| format!(" when {w}")).unwrap_or_default(),
                        if b["even_untrusted"] == true { " even untrusted" } else { "" }
                    );
                }
                println!("  now: {} (version {})", r["now"].as_str().unwrap_or(""), r["version"]);
                let scopes = r["scopes"].as_array().cloned().unwrap_or_default();
                if scopes.len() > 1 {
                    println!("  settable for:");
                    for s in &scopes {
                        let now = match &s["now"] {
                            Value::String(l) if l == "code" => "code".to_string(),
                            l => format!(
                                "{} (set for {})",
                                l.as_str().unwrap_or(""),
                                s["from"].as_str().unwrap_or("")
                            ),
                        };
                        println!("    {:<40} {now}", s["said"].as_str().unwrap_or(""));
                    }
                }
                for h in r["history"].as_array().into_iter().flatten() {
                    println!(
                        "  {}  {:<8} {} -> {}{}  [{}]",
                        crate::keep::show(h["at"].as_u64().unwrap_or(0)),
                        h["by"].as_str().unwrap_or(""),
                        h["from"].as_str().unwrap_or(""),
                        h["to"].as_str().unwrap_or(""),
                        h["reason"].as_str().filter(|r| !r.is_empty()).map(|r| format!(": {r}")).unwrap_or_default(),
                        h["via"].as_str().unwrap_or("")
                    );
                }
            }
            Ok(0)
        }
        Some("set") if args.len() >= 3 => {
            let role = role.ok_or("--as ROLE is required: who is changing the rule?")?;
            let name = &args[1];
            let r = rule(file, name)?;
            let (level, rest) = if args[2] == "ask" && args.len() >= 4 && args[3] != "when" && args[3] != "for" {
                (format!("ask {}", args[3]), &args[4..])
            } else {
                (args[2].clone(), &args[3..])
            };
            let (scope, when) = scope_and_when(file, r, rest)?;
            let done = set_for(file, board, name, &level, when.as_deref(), &scope, role, reason, "leash rules")?;
            println!(
                "rule {name}: {} -> {} (version {})",
                done["from"].as_str().unwrap_or(""),
                done["to"].as_str().unwrap_or(""),
                done["version"]
            );
            Ok(0)
        }
        Some("reset") if args.len() >= 2 => {
            let role = role.ok_or("--as ROLE is required: who is changing the rule?")?;
            let r = rule(file, &args[1])?;
            let scope = match args.get(2).map(String::as_str) {
                None => Scope::default(),
                Some("for") => parse_scope(file, r, &args[3..])?,
                Some(other) => return Err(format!("`{other}`: after the rule comes `for <scope>`, or nothing")),
            };
            let done = reset_for(file, board, &args[1], &scope, role, reason, "leash rules")?;
            println!(
                "rule {}{}: {} -> {} (version {})",
                args[1],
                if scope.is_empty() { String::new() } else { format!(" for {}", scope.said()) },
                done["from"].as_str().unwrap_or(""),
                done["to"].as_str().unwrap_or(""),
                done["version"]
            );
            Ok(0)
        }
        _ => Err("leash rules <program> [set RULE LEVEL [for SCOPE] [when COND] | reset RULE [for SCOPE]] --as ROLE [--reason TEXT]".into()),
    }
}

/// The scope a call to the server names: `"for": "mail.send"` (a name read
/// as on the command line), or `"scope": {"tool"?, "set"?, "agent"?, "workflow"?}`.
fn body_scope(file: &File, r: &AutoRule, body: &Value) -> Result<Scope, String> {
    if let Some(words) = body["for"].as_str() {
        let words: Vec<String> = words.split_whitespace().map(String::from).collect();
        return parse_scope(file, r, &words);
    }
    let s = Scope::of(&body["scope"]);
    scope_ok(file, r, &s)?;
    Ok(s)
}

/// `GET /rules`, `POST /rules/{name}` `{"level"?, "when"?, "for"? | "scope"?, "as", "reason"?}`
/// (no level, or `"reset": true`: back to the code).
pub fn route(
    file: &File,
    board: &dyn Board,
    method: &str,
    segments: &[&str],
    body: &Value,
) -> (u16, Value) {
    match (method, segments) {
        ("GET", ["rules"]) => (200, show(file, board)),
        ("POST", ["rules", name]) => {
            let role = body["as"].as_str().unwrap_or("");
            let reason = body["reason"].as_str().unwrap_or("");
            let r = match rule(file, name) {
                Ok(r) => r,
                Err(m) => return (404, json!({"error": m})),
            };
            let scope = match body_scope(file, r, body) {
                Ok(s) => s,
                Err(m) => return (422, json!({"error": m})),
            };
            let done = match body["level"].as_str() {
                Some(level) if body["reset"] != true => set_for(
                    file,
                    board,
                    name,
                    level,
                    body["when"].as_str(),
                    &scope,
                    role,
                    reason,
                    "server",
                ),
                _ => reset_for(file, board, name, &scope, role, reason, "server"),
            };
            match done {
                Ok(v) => (200, v),
                Err(m) if m.starts_with("no rule") => (404, json!({"error": m})),
                Err(m) => (403, json!({"error": m})),
            }
        }
        _ => (404, json!({"error": "no such route"})),
    }
}

// ---- what the compiler refuses ----

/// A condition on one number of the call: the path read, and the whole
/// numbers it lets through, from and to.
fn interval(e: &Expr) -> Option<(String, i64, i64)> {
    fn path(e: &Expr) -> Option<String> {
        match e {
            Expr::Var(n) => Some(n.clone()),
            Expr::Field(b, f) => Some(format!("{}.{f}", path(b)?)),
            _ => None,
        }
    }
    fn num(e: &Expr) -> Option<i64> {
        match e {
            Expr::Lit(Value::Number(n)) => n.as_i64(),
            Expr::Neg(x) => num(x).map(|n| -n),
            _ => None,
        }
    }
    let Expr::Binary(l, op, r) = e else {
        return None;
    };
    if *op == "&&" {
        let (a, lo1, hi1) = interval(l)?;
        let (b, lo2, hi2) = interval(r)?;
        return (a == b).then(|| (a, lo1.max(lo2), hi1.min(hi2)));
    }
    let (p, n, op) = match (path(l), num(r), path(r), num(l)) {
        (Some(p), Some(n), _, _) => (p, n, *op),
        (_, _, Some(p), Some(n)) => (
            p,
            n,
            match *op {
                "<" => ">",
                "<=" => ">=",
                ">" => "<",
                ">=" => "<=",
                o => o,
            },
        ),
        _ => return None,
    };
    let (lo, hi) = match op {
        "<=" => (i64::MIN, n),
        "<" => (i64::MIN, n.checked_sub(1)?),
        ">=" => (n, i64::MAX),
        ">" => (n.checked_add(1)?, i64::MAX),
        "==" => (n, n),
        _ => return None,
    };
    Some((p, lo, hi))
}

type Spans = Vec<(i64, i64)>;

fn cut(set: &Spans, lo: i64, hi: i64) -> (Spans, Spans) {
    let (mut inside, mut outside) = (vec![], vec![]);
    for &(a, b) in set {
        let (x, y) = (a.max(lo), b.min(hi));
        if x <= y {
            inside.push((x, y));
            if a < x {
                outside.push((a, x - 1));
            }
            if y < b {
                outside.push((y + 1, b));
            }
        } else {
            outside.push((a, b));
        }
    }
    (inside, outside)
}

/// The calls a rule's code says `never` to, as spans of one number, when
/// every condition of its arms is a comparison of that number.
fn never_spans(rule: &AutoRule) -> Option<(String, Spans)> {
    let mut on: Option<String> = None;
    let mut left: Spans = vec![(i64::MIN, i64::MAX)];
    let mut never: Spans = vec![];
    if rule.arms.iter().any(|a| !a.tools.is_empty()) {
        return None;
    }
    for arm in &rule.arms {
        let here = match &arm.when {
            None => std::mem::take(&mut left),
            Some((e, _)) => {
                let (p, lo, hi) = interval(e)?;
                if on.get_or_insert(p.clone()) != &p {
                    return None;
                }
                let (inside, outside) = cut(&left, lo, hi);
                left = outside;
                inside
            }
        };
        if arm.level == Level::Never {
            never.extend(here);
        }
    }
    Some((on.unwrap_or_default(), never))
}

fn span_said(path: &str, (a, b): (i64, i64)) -> String {
    match (a, b) {
        (i64::MIN, b) => format!("{path} <= {b}"),
        (a, i64::MAX) => format!("{path} >= {a}"),
        (a, b) if a == b => format!("{path} == {a}"),
        (a, b) => format!("{a} <= {path} <= {b}"),
    }
}

/// What the compiler refuses of the rules of the policy.
pub fn check(f: &File) -> Vec<(usize, String)> {
    let mut out = vec![];
    let known_tool = |pattern: &str| {
        f.tools.iter().any(|e| {
            e.names
                .iter()
                .any(|n| tool_matches(pattern, &format!("{}.{n}", e.name)))
        })
    };
    let role_ok = |r: &str| f.roles.iter().any(|x| x == r);
    let hint = |r: &str| crate::check::near(r, f.roles.iter().map(String::as_str));
    let mut seen = std::collections::HashSet::new();
    for r in &f.autonomy_rules {
        let at = |what: String| (r.line, format!("policy: rule `{}`: {what}", r.name));
        if !seen.insert(&r.name) {
            out.push(at("two rules have this name".into()));
        }
        for p in &r.tools {
            if !known_tool(p) {
                out.push(at(format!(
                    "`{p}` matches no declared tool (write `set.tool` or `set.*`)"
                )));
            }
        }
        let covered = r.covered(f);
        if r.actions && covered.is_empty() && r.tools.iter().all(|p| known_tool(p)) {
            out.push(at(format!(
                "`{}`: no declared tool acts (a tool acts when its contract says `acts` or `once`, it is an api tool that is not a `get`, or its set does not list it in `reads:`)",
                r.target
            )));
        }
        for (pats, line, what) in r.arms.iter().map(|a| (&a.tools, a.line, "an arm")).chain(
            r.bounds
                .iter()
                .map(|b| (&b.tools, b.line, "a `may change` line")),
        ) {
            for p in pats {
                if !covered.iter().any(|t| tool_matches(p, t)) {
                    out.push((
                        line,
                        format!(
                            "policy: rule `{}`: {what} is for `{p}`, and the rule speaks of no such tool{}",
                            r.name,
                            if r.actions { " (it speaks of the tools that act)" } else { "" }
                        ),
                    ));
                }
            }
        }
        if r.arms.is_empty() {
            out.push(at(
                "it has no arms: `auto when ...`, then `never otherwise`".into(),
            ));
        }
        match r.arms.iter().position(|a| a.when.is_none() && a.tools.is_empty()) {
            None if !r.arms.is_empty() => out.push(at(
                "it has no `otherwise` arm: say what holds for every other call (`never otherwise`, `ask owner otherwise`)".into(),
            )),
            Some(i) if i + 1 < r.arms.len() => out.push((
                r.arms[i + 1].line,
                format!(
                    "policy: rule `{}`: nothing comes after `otherwise`: this arm is never reached",
                    r.name
                ),
            )),
            _ => {}
        }
        // A condition reads the inputs of the one tool its line, or its
        // rule, speaks of.
        let one = |tools: &Vec<String>| -> Option<String> {
            match tools.as_slice() {
                [t] if !t.ends_with('*') => Some(t.clone()),
                [] => r.single().map(String::from),
                _ => None,
            }
        };
        let conds = r
            .arms
            .iter()
            .filter_map(|a| a.when.as_ref().map(|w| (&w.0, &w.1, a.line, one(&a.tools))))
            .chain(
                r.bounds
                    .iter()
                    .filter_map(|b| b.when.as_ref().map(|w| (&w.0, &w.1, b.line, one(&b.tools)))),
            );
        for (e, src, line, tool) in conds {
            let inputs = tool.as_deref().and_then(|t| inputs_of(f, t));
            if let (Some(inputs), Some(tool)) = (&inputs, &tool) {
                let mut read = vec![];
                crate::expr::reads(e, &mut vec![], &mut read);
                for n in read {
                    if !inputs.contains(&n) && f.rule(&n).is_none() && f.func(&n).is_none() {
                        out.push((
                            line,
                            format!(
                                "policy: rule `{}`: `{src}` reads `{n}`, which `{}` does not take (it takes {})",
                                r.name,
                                tool,
                                if inputs.is_empty() { "nothing".to_string() } else { inputs.join(", ") }
                            ),
                        ));
                    }
                }
            }
        }
        let held = r.arms.iter().any(|a| a.level.rank() >= 2);
        for a in &r.arms {
            let why = match a.untrusted {
                true if a.level.rank() >= 2 => Some("is for an arm that lets calls go without a person: a person's yes already lets untrusted text through"),
                true if !held => Some("lets some calls go beside others a person is asked about, and this rule asks nobody"),
                _ => None,
            };
            if let Some(why) = why {
                out.push((
                    a.line,
                    format!(
                        "policy: rule `{}`: `{} {} even untrusted`: `even untrusted` {why}",
                        r.name,
                        a.level.word(),
                        a.src()
                    ),
                ));
            }
            if let Some((role, _)) = &a.backup {
                if !role_ok(role) {
                    out.push((
                        a.line,
                        format!(
                            "policy: rule `{}`: `else {role}`: role `{role}` is not declared{}",
                            r.name,
                            hint(role)
                        ),
                    ));
                }
            }
            if let Level::Ask(role) = &a.level {
                if !role_ok(role) {
                    out.push((
                        a.line,
                        format!(
                            "policy: rule `{}`: role `{role}` is not declared{}",
                            r.name,
                            hint(role)
                        ),
                    ));
                }
            }
        }
        let spans = never_spans(r);
        for b in &r.bounds {
            // The arms a line may loosen: those of the tools it speaks of,
            // and not those `always` keeps.
            let reaches = |a: &&crate::ast::RuleArm| {
                !a.always
                    && (b.tools.is_empty()
                        || a.tools.is_empty()
                        || covered.iter().any(|t| b.applies(t) && a.applies(t)))
            };
            let loosest_arm = r
                .arms
                .iter()
                .filter(reaches)
                .filter(|a| a.level != Level::Never)
                .map(|a| a.level.rank())
                .max();
            let say = |what: String| {
                (
                    b.line,
                    format!(
                        "policy: rule `{}`: `{} may change it {}`: {what}",
                        r.name,
                        b.role,
                        b.said()
                    ),
                )
            };
            if !role_ok(&b.role) {
                out.push(say(format!(
                    "role `{}` is not declared in `use roles`{}",
                    b.role,
                    hint(&b.role)
                )));
            }
            if let Level::Ask(role) = &b.up_to {
                if !role_ok(role) {
                    out.push(say(format!("role `{role}` is not declared{}", hint(role))));
                }
            }
            if b.untrusted && b.up_to.rank() >= 2 {
                out.push(say(
                    "`even untrusted` is for a ceiling looser than `ask`: a person's yes already lets untrusted text through".into(),
                ));
            }
            if b.up_to == Level::Never {
                out.push(say(
                    "tightening is always allowed: a ceiling of `never` lets nothing more".into(),
                ));
                continue;
            }
            match loosest_arm {
                Some(top) if b.up_to.rank() >= top => out.push(say(format!(
                    "every arm that is not `never` is already that loose or looser: this lets nothing more (write the loosest level {} may set)",
                    b.role
                ))),
                None if !r.arms.is_empty() => out.push(say(
                    "every arm it reaches is `never` or `always`: what the code holds, nobody may loosen".into(),
                )),
                _ => {}
            }
            // The calls the code says `never` to stay refused: a ceiling
            // that reaches them would mean nothing.
            // A `never` said of named tools is plain: it is those tools'.
            let has_never = r
                .arms
                .iter()
                .any(|a| a.level == Level::Never && a.tools.is_empty());
            match (&b.when, &spans) {
                (None, Some((_, never))) if !never.is_empty() => out.push(say(
                    "it has no `when`, and the rule says `never` to some calls: give it a condition that keeps to the calls the code does not forbid".into(),
                )),
                (None, None) if has_never => out.push(say(
                    "it has no `when`, and the rule says `never` to some calls: give it a condition that keeps to the calls the code does not forbid".into(),
                )),
                (Some((e, src)), Some((path, never))) if !never.is_empty() => {
                    if let Some((p, lo, hi)) = interval(e) {
                        if &p == path {
                            let (inside, _) = cut(never, lo, hi);
                            if let Some(first) = inside.first() {
                                out.push(say(format!(
                                    "`when {src}` reaches calls the rule says `never` to ({}): its ceiling cannot be looser than the code makes sense of",
                                    span_said(path, *first)
                                )));
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spans() {
        let e = crate::parser::parse_condition("amount.cents <= 50000").unwrap();
        assert_eq!(interval(&e), Some(("amount.cents".into(), i64::MIN, 50000)));
        let (inside, outside) = cut(&vec![(i64::MIN, i64::MAX)], i64::MIN, 10);
        assert_eq!(inside, vec![(i64::MIN, 10)]);
        assert_eq!(outside, vec![(11, i64::MAX)]);
    }
}
