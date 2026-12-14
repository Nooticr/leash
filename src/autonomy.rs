//! Rules the owner can adjust: `rule refunds for shop.refund { ... }` in the
//! policy says, for each call to a tool, whether the agent may make it alone
//! (`auto`), alone with word to those who decide (`notify`), only once a
//! person of a role said yes (`ask owner`), or not at all (`never`). Its
//! `may change` lines say who may move that while the program runs, and how
//! far: never looser than the code allows, and tighter at any time.
//!
//! What a person set lives on the board, beside notes and carried work, in
//! a section of its own (`rules`), under the board's lock:
//!
//! ```text
//! { "rules": { name: { "version": n,
//!                      "entries": [ {level, when, like, by, at, reason} ],
//!                      "history": [ {at, by, from, to, reason, via, version, key} ] } } }
//! ```
//!
//! An entry speaks of the calls its `when` holds for (all, without one) and,
//! with `like`, of those the code puts in that arm. The last entry that
//! speaks of a call decides it, held to the loosest level the role that set
//! it may reach for that very call. Every change counts one more version.
//!
//! A run reads the store before each call a rule speaks of and writes what
//! it used on its journal (`rule.applied`): a run played again reads that
//! line, never the store.

use crate::ast::{tool_matches, AutoRule, Expr, File, Level};
use crate::board::Board;
use serde_json::{json, Value};
use std::collections::HashMap;

/// Lines of history a rule keeps: the oldest go first.
const HISTORY: usize = 500;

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
        .filter(|r| tool_matches(&r.target, full))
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
    let mut locals: Vec<(String, Value)> = args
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
    match crate::expr::eval(e, &env, &mut locals, &mut crate::host::NoHost) {
        Ok(Value::Bool(b)) => Ok(b),
        Ok(v) => Err(format!("it gives {v}, not true or false")),
        Err(m) => Err(m),
    }
}

fn strictest_arm(rule: &AutoRule) -> Level {
    rule.arms
        .iter()
        .map(|a| a.level.clone())
        .fold(Level::Auto, Level::stricter)
}

/// What the code says of a call: the level of the first arm that holds, and
/// that arm's condition as written. An arm that cannot be read on these
/// arguments decides the call as the strictest arm of the rule, and says so.
pub fn code_level(file: &File, rule: &AutoRule, args: &Value) -> (Level, String, Option<String>) {
    for arm in &rule.arms {
        match &arm.when {
            None => return (arm.level.clone(), arm.src().to_string(), None),
            Some((e, src)) => match holds(file, e, args) {
                Ok(true) => return (arm.level.clone(), src.clone(), None),
                Ok(false) => {}
                Err(m) => return (strictest_arm(rule), src.clone(), Some(m)),
            },
        }
    }
    (Level::Never, "otherwise".into(), None)
}

/// The loosest level `role` may set for this call: the code's own, or what
/// a `may change` line of that role whose condition holds lets it reach. A
/// call the code says `never` to stays `never`.
pub fn ceiling(file: &File, rule: &AutoRule, args: &Value, role: &str, code: &Level) -> Level {
    if *code == Level::Never {
        return Level::Never;
    }
    let mut c = code.clone();
    for b in rule.bounds.iter().filter(|b| b.role == role) {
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
    /// The version of the setting that was read.
    pub version: u64,
    /// `code`, or `override`.
    pub from: &'static str,
    pub note: String,
}

impl Decided {
    pub fn json(&self, tool: &str) -> Value {
        json!({"rule": self.rule, "tool": tool, "level": self.level.word(), "code": self.code.word(),
            "arm": self.arm, "version": self.version, "from": self.from, "note": self.note})
    }
}

/// How one rule decides a call, with what is kept of it on the board.
pub fn decide(file: &File, rule: &AutoRule, args: &Value, stored: &Value) -> Decided {
    let (code, arm, unread) = code_level(file, rule, args);
    let mut d = Decided {
        rule: rule.name.clone(),
        level: code.clone(),
        code,
        arm,
        version: stored["version"].as_u64().unwrap_or(0),
        from: "code",
        note: String::new(),
    };
    if let Some(m) = unread {
        d.note = format!(
            "`{}` could not be read on this call ({m}): the strictest arm applies",
            d.arm
        );
        return d;
    }
    let entries = stored["entries"].as_array().cloned().unwrap_or_default();
    for entry in entries.iter().rev() {
        if entry["like"].as_str().is_some_and(|l| l != d.arm) {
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
        let by = entry["by"].as_str().unwrap_or("");
        let top = ceiling(file, rule, args, by, &d.code);
        let used = level.clone().stricter(top.clone());
        if used != level {
            d.note = format!(
                "set to `{}` by {by}, held to `{}`: the most the code lets {by} set for this call",
                level.word(),
                top.word()
            );
        }
        d.level = used;
        d.from = "override";
        break;
    }
    d
}

/// The strictest of what every rule over a tool says of a call. `None`: no
/// rule speaks of it.
pub fn decide_all(file: &File, full: &str, args: &Value, stored: &Value) -> Option<Decided> {
    decide_all_for(file, full, args, stored, None)
}

/// As `decide_all`, for a call by an agent: its own rules count too.
pub fn decide_all_for(
    file: &File,
    full: &str,
    args: &Value,
    stored: &Value,
    agent: Option<&str>,
) -> Option<Decided> {
    let mut best: Option<Decided> = None;
    for r in rules_for_agent(file, full, agent) {
        let d = decide(file, r, args, &stored[&r.name]);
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
        .keep(&mut |doc| Ok(doc.get("rules").cloned().unwrap_or(json!({}))))
        .unwrap_or(json!({}))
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
    pub by: String,
    pub reason: String,
    /// Where it came from: `leash rules`, the server, an answer, a test.
    pub via: String,
    /// Names the change: the same key twice changes the rule once.
    pub key: String,
}

fn summary(entries: &[Value]) -> String {
    if entries.is_empty() {
        return "code".into();
    }
    entries
        .iter()
        .map(|e| {
            let mut s = e["level"].as_str().unwrap_or("").to_string();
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
    board.keep(&mut |doc| {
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
        match &c.level {
            None => entries.clear(),
            Some(level) => {
                if c.when.is_none() && c.like.is_none() {
                    // Said of every call: what was said of some is over.
                    entries.clear();
                } else {
                    entries.retain(|e| {
                        e["when"].as_str() != c.when.as_deref() || e["like"].as_str() != c.like.as_deref()
                    });
                }
                entries.push(json!({"level": level.word(), "when": c.when, "like": c.like,
                    "by": c.by, "at": now, "reason": c.reason}));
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
        h.push(json!({"at": now, "by": c.by, "from": before, "to": after, "reason": c.reason,
            "via": c.via, "version": version, "key": c.key}));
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
        .map(|b| match &b.when {
            Some((_, w)) => format!("{} up to `{}` when {w}", b.role, b.up_to.word()),
            None => format!("{} up to `{}`", b.role, b.up_to.word()),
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
    let mut out: Vec<String> = rule.bounds.iter().map(|b| b.role.clone()).collect();
    for a in &rule.arms {
        if let Level::Ask(r) = &a.level {
            out.push(r.clone());
        }
    }
    out.sort();
    out.dedup();
    out
}

/// A condition a person writes, read and held to the names the rule's tool
/// takes.
fn condition(file: &File, rule: &AutoRule, src: &str) -> Result<Expr, String> {
    let e = crate::parser::parse_condition(src).map_err(|m| format!("`when {src}`: {m}"))?;
    if let Some(inputs) = inputs_of(file, &rule.target) {
        let mut read = vec![];
        crate::expr::reads(&e, &mut vec![], &mut read);
        for n in read {
            if !inputs.contains(&n) && file.rule(&n).is_none() && file.func(&n).is_none() {
                return Err(format!(
                    "`when {src}`: `{}` takes no `{n}` (it takes {})",
                    rule.target,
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

/// Whether `role` may set `rule` to `level`: tighter, by a role that holds
/// the rule; looser, only up to what that role's `may change` lines reach.
pub fn may_set(
    file: &File,
    rule: &AutoRule,
    level: &Level,
    when: Option<&str>,
    role: &str,
) -> Result<(), String> {
    if !file.roles.iter().any(|r| r == role) {
        return Err(format!("role `{role}` is not declared"));
    }
    if let Level::Ask(r) = level {
        if !file.roles.iter().any(|x| x == r) {
            return Err(format!("`ask {r}`: role `{r}` is not declared"));
        }
    }
    if let Some(w) = when {
        condition(file, rule, w)?;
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
    // As strict as every arm that is not `never`: it only tightens.
    let top = rule
        .arms
        .iter()
        .filter(|a| a.level != Level::Never)
        .map(|a| a.level.rank())
        .max()
        .unwrap_or(3);
    if level.rank() >= top {
        return Ok(());
    }
    let reach = rule
        .bounds
        .iter()
        .filter(|b| b.role == role)
        .map(|b| b.up_to.rank())
        .min();
    match reach {
        Some(r) if r <= level.rank() => Ok(()),
        _ => Err(format!(
            "rule `{}`: `{role}` may not loosen it to `{}`. The code lets {}; anything else can only be tightened",
            rule.name,
            level.word(),
            bounds_said(rule, None)
        )),
    }
}

fn now() -> u64 {
    chrono::Utc::now().timestamp_millis().max(0) as u64
}

/// `leash rules <program> set <rule> <level> [when <cond>]`, and the server's
/// `POST /rules/{name}`.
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
    let r = rule(file, name)?;
    let mut level_text = level.trim().to_string();
    // `ask` alone asks whom the rule already asks.
    if level_text == "ask" {
        match r.arms.iter().find_map(|a| match &a.level {
            Level::Ask(w) => Some(w.clone()),
            _ => None,
        }) {
            Some(w) => level_text = format!("ask {w}"),
            None => return Err("`ask` says whom: `ask owner`".into()),
        }
    }
    let level = Level::parse(&level_text)
        .ok_or_else(|| format!("`{level}` is not a level: auto, notify, ask <role> or never"))?;
    let when = when.map(str::trim).filter(|w| !w.is_empty());
    may_set(file, r, &level, when, role)?;
    record(
        board,
        &Change {
            rule: name.into(),
            level: Some(level),
            when: when.map(String::from),
            like: None,
            by: role.into(),
            reason: reason.into(),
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
    let r = rule(file, name)?;
    if !tighteners(r).iter().any(|x| x == role) {
        return Err(format!(
            "`{role}` may not change rule `{name}`: it is for {}",
            tighteners(r).join(", ")
        ));
    }
    record(
        board,
        &Change {
            rule: name.into(),
            level: None,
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
/// (and the `when` they give): `auto` on a yes, `never` on a no. A yes is
/// held to the `may change` lines of their role, on this very call.
pub fn always(
    file: &File,
    name: &str,
    tool: &str,
    args: &Value,
    approve: bool,
    when: Option<&str>,
    role: &str,
) -> Result<Change, String> {
    let r = rule(file, name)?;
    let (code, arm, _) = code_level(file, r, args);
    let when = when.map(str::trim).filter(|w| !w.is_empty());
    if let Some(w) = when {
        let e = condition(file, r, w)?;
        if holds(file, &e, args) != Ok(true) {
            return Err(format!(
                "`when {w}` does not hold for the call you are answering ({tool} {}): it would not speak of calls like it",
                crate::expr::short(args, 200)
            ));
        }
    }
    let level = if approve {
        let top = ceiling(file, r, args, role, &code);
        if top != Level::Auto {
            return Err(format!(
                "not recorded: rule `{name}` lets {role} loosen this call up to `{}` at most ({}). Answer without `always` to let this one call through",
                top.word(),
                bounds_said(r, Some(role))
            ));
        }
        Level::Auto
    } else {
        if !tighteners(r).iter().any(|x| x == role) {
            return Err(format!("`{role}` may not change rule `{name}`"));
        }
        Level::Never
    };
    Ok(Change {
        rule: name.into(),
        level: Some(level),
        when: when.map(String::from),
        like: Some(arm),
        by: role.into(),
        reason: String::new(),
        via: "answer".into(),
        key: String::new(),
    })
}

/// `leash answer RUN ask-id approve --always [--when COND]`: the answer, and
/// the setting it makes, or neither.
pub fn answer_always(
    file: &File,
    board: &dyn Board,
    journal: &str,
    id: &str,
    answer: &str,
    when: Option<&str>,
    role: &str,
) -> Result<Value, String> {
    let approve = match answer {
        "approve" => true,
        "reject" => false,
        _ => return Err("`always` goes with `approve` or `reject`".into()),
    };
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
    )?;
    change.reason = format!("{answer} always, answering {id}");
    change.key = format!("answer:{journal}:{id}");
    let done = record(board, &change, now())?;
    j.record_answer(
        id,
        answer,
        Some(json!({"always": true, "rule": name, "version": done["version"], "to": done["to"]})),
        role,
    )?;
    Ok(done)
}

/// Every rule: what the code says, what is set now, and what was changed.
pub fn show(file: &File, board: &dyn Board) -> Value {
    let kept = stored(board);
    let list: Vec<Value> = file
        .autonomy_rules
        .iter()
        .map(|r| {
            let k = &kept[&r.name];
            json!({
                "name": r.name,
                "for": r.target,
                "code": r.arms.iter().map(|a| json!({"level": a.level.word(), "when": a.when.as_ref().map(|w| w.1.clone())})).collect::<Vec<_>>(),
                "may_change": r.bounds.iter().map(|b| json!({"role": b.role, "up_to": b.up_to.word(), "when": b.when.as_ref().map(|w| w.1.clone())})).collect::<Vec<_>>(),
                "set": k["entries"].as_array().cloned().unwrap_or_default(),
                "now": summary(k["entries"].as_array().map(Vec::as_slice).unwrap_or(&[])),
                "version": k["version"].as_u64().unwrap_or(0),
                "history": k["history"].as_array().cloned().unwrap_or_default(),
            })
        })
        .collect();
    json!({"rules": list})
}

/// `leash rules <program> [set RULE LEVEL [when COND] | reset RULE]`.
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
                    match a["when"].as_str() {
                        Some(w) => println!("  {:<12} when {w}", a["level"].as_str().unwrap_or("")),
                        None => println!("  {:<12} otherwise", a["level"].as_str().unwrap_or("")),
                    }
                }
                for b in r["may_change"].as_array().into_iter().flatten() {
                    println!(
                        "  {} may change it up to {}{}",
                        b["role"].as_str().unwrap_or(""),
                        b["up_to"].as_str().unwrap_or(""),
                        b["when"].as_str().map(|w| format!(" when {w}")).unwrap_or_default()
                    );
                }
                println!("  now: {} (version {})", r["now"].as_str().unwrap_or(""), r["version"]);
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
            let (level, rest) = if args[2] == "ask" && args.len() >= 4 && args[3] != "when" {
                (format!("ask {}", args[3]), &args[4..])
            } else {
                (args[2].clone(), &args[3..])
            };
            let when = match rest.first().map(String::as_str) {
                None => None,
                Some("when") if rest.len() > 1 => Some(rest[1..].join(" ")),
                Some(other) => return Err(format!("`{other}`: after the level comes `when <condition>`, or nothing")),
            };
            let done = set(file, board, name, &level, when.as_deref(), role, reason, "leash rules")?;
            println!(
                "rule {name}: {} -> {} (version {})",
                done["from"].as_str().unwrap_or(""),
                done["to"].as_str().unwrap_or(""),
                done["version"]
            );
            Ok(0)
        }
        Some("reset") if args.len() == 2 => {
            let role = role.ok_or("--as ROLE is required: who is changing the rule?")?;
            let done = reset(file, board, &args[1], role, reason, "leash rules")?;
            println!(
                "rule {}: {} -> code (version {})",
                args[1],
                done["from"].as_str().unwrap_or(""),
                done["version"]
            );
            Ok(0)
        }
        _ => Err("leash rules <program> [set RULE LEVEL [when COND] | reset RULE] --as ROLE [--reason TEXT]".into()),
    }
}

/// `GET /rules`, `POST /rules/{name}` `{"level"?, "when"?, "as", "reason"?}`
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
            let done = match body["level"].as_str() {
                Some(level) if body["reset"] != true => set(
                    file,
                    board,
                    name,
                    level,
                    body["when"].as_str(),
                    role,
                    reason,
                    "server",
                ),
                _ => reset(file, board, name, role, reason, "server"),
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
        if !known_tool(&r.target) {
            out.push(at(format!(
                "`{}` matches no declared tool (write `set.tool` or `set.*`)",
                r.target
            )));
        }
        if r.arms.is_empty() {
            out.push(at(
                "it has no arms: `auto when ...`, then `never otherwise`".into(),
            ));
        }
        match r.arms.iter().position(|a| a.when.is_none()) {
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
        let inputs = inputs_of(f, &r.target);
        let conds = r
            .arms
            .iter()
            .filter_map(|a| a.when.as_ref().map(|w| (&w.0, &w.1, a.line)))
            .chain(
                r.bounds
                    .iter()
                    .filter_map(|b| b.when.as_ref().map(|w| (&w.0, &w.1, b.line))),
            );
        for (e, src, line) in conds {
            if let Some(inputs) = &inputs {
                let mut read = vec![];
                crate::expr::reads(e, &mut vec![], &mut read);
                for n in read {
                    if !inputs.contains(&n) && f.rule(&n).is_none() && f.func(&n).is_none() {
                        out.push((
                            line,
                            format!(
                                "policy: rule `{}`: `{src}` reads `{n}`, which `{}` does not take (it takes {})",
                                r.name,
                                r.target,
                                if inputs.is_empty() { "nothing".to_string() } else { inputs.join(", ") }
                            ),
                        ));
                    }
                }
            }
        }
        for a in &r.arms {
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
        let loosest_arm = r
            .arms
            .iter()
            .filter(|a| a.level != Level::Never)
            .map(|a| a.level.rank())
            .max();
        let spans = never_spans(r);
        for b in &r.bounds {
            let say = |what: String| {
                (
                    b.line,
                    format!(
                        "policy: rule `{}`: `{} may change it up to {}`: {what}",
                        r.name,
                        b.role,
                        b.up_to.word()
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
                    "every arm is `never`: what the code forbids, nobody may allow".into(),
                )),
                _ => {}
            }
            // The calls the code says `never` to stay refused: a ceiling
            // that reaches them would mean nothing.
            let has_never = r.arms.iter().any(|a| a.level == Level::Never);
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
