//! Policy that attaches to an agent, limits over a window of time or a key,
//! and who may say yes (SPEC §8: *Policy for one agent*, *Limits over time
//! and by key*, *Separation of duties*).
//!
//! This module holds what needs no run: the agent × tool matrix, what the
//! compiler refuses, the arithmetic of windows, the counters on the board,
//! and the business-hours clock. The engine's use of them while a run is
//! played is in `runtime/scope.rs`.

use crate::ast::*;
use crate::board::Board;
use crate::money::Money;
use crate::parts::part;
use serde_json::{json, Map, Value};
use std::collections::HashMap;

/// The agent and the agents it starts from, the root first: what a
/// `policy for` block of any of them says holds for the agent.
pub fn chain(file: &File, agent: &str) -> Vec<String> {
    let mut out = vec![agent.to_string()];
    let mut at = agent.to_string();
    while let Some((base, _)) = file.agent(&at).and_then(|a| a.base.clone()) {
        if out.contains(&base) {
            break;
        }
        out.push(base.clone());
        at = base;
    }
    out.reverse();
    out
}

/// Whether a program has any policy of an agent's own: a `policy for`
/// block, or a limit that names an agent.
pub fn scoped(file: &File) -> bool {
    !file.agent_policies.is_empty()
        || file
            .policy
            .iter()
            .any(|p| matches!(p, Policy::Counted(c) if c.agent.is_some()))
}

/// The `policy for` blocks that hold for an agent: its own and its bases'.
pub fn policies_for<'f>(file: &'f File, agent: &str) -> Vec<&'f AgentPolicy> {
    let names = chain(file, agent);
    file.agent_policies
        .iter()
        .filter(|p| names.contains(&p.agent))
        .collect()
}

/// Whether a limit that is for an agent (or a block's agent) holds for a
/// call made by `by`: that agent, or one that starts from it.
pub fn covers(file: &File, limit_agent: &Option<String>, by: &str) -> bool {
    match limit_agent {
        None => true,
        Some(a) => chain(file, by).contains(a),
    }
}

/// Every counted limit that holds for a call by an agent (or by none, for
/// the engine's own `call`): the program's lines and the agent's.
pub fn counted_for<'f>(file: &'f File, by: Option<&str>) -> Vec<&'f Counted> {
    let mut out: Vec<&Counted> = vec![];
    for p in &file.policy {
        if let Policy::Counted(c) = p {
            if c.agent.is_none() || by.is_some_and(|b| covers(file, &c.agent, b)) {
                out.push(c);
            }
        }
    }
    if let Some(b) = by {
        for ap in policies_for(file, b) {
            for p in &ap.lines {
                if let Policy::Counted(c) = p {
                    out.push(c);
                }
            }
        }
    }
    out
}

/// What an agent's policy says of a tool, as a refusal: `deny tools` that
/// names it, or an `allow tools` that does not. `None`: it is not refused.
pub fn denied(file: &File, agent: &str, full: &str) -> Option<String> {
    for ap in policies_for(file, agent) {
        for (patterns, _) in &ap.deny {
            if let Some(p) = patterns.iter().find(|p| tool_matches(p, full)) {
                return Some(format!("the policy for {} denies `{p}`", ap.agent));
            }
        }
        for (patterns, _) in &ap.allow {
            if !patterns.iter().any(|p| tool_matches(p, full)) {
                return Some(format!(
                    "the policy for {} allows only [{}]",
                    ap.agent,
                    patterns.join(", ")
                ));
            }
        }
    }
    None
}

/// The `approve` lines that hold for a call by an agent beside the
/// program's: the roles to ask, how many people, whether the starter is
/// left out, how long to wait, and where the line is written.
#[derive(Debug, Clone)]
pub struct Need {
    /// What tells this question from the program's own: empty for the
    /// program's line, `agent` for the agent's.
    pub tag: String,
    pub roles: Vec<String>,
    pub people: usize,
    pub not_starter: bool,
    pub timeout: Option<String>,
    /// `else admin after 4h`: the role asked as well once that time passed.
    pub backup: Option<(String, String)>,
    /// `timeout 24h skip "..."`: past the timeout, the call is let go.
    pub skip: Option<String>,
    /// `refused skip`: a no is told to the agent, which goes on without the
    /// call; the words the policy has for it, or none.
    pub refused: Option<String>,
    /// `queued`: the question is put to a run of its own, not awaited.
    pub queued: bool,
    /// `queued as asked`: whoever says yes may not change the call's inputs.
    pub as_asked: bool,
    /// The adjustable rule that asks, when one does (`ask owner` of a
    /// `rule`), not an `approve` line.
    pub rule: Option<String>,
    pub line: usize,
}

fn need_of(lines: &[Policy], full: &str, tag: &str) -> Vec<Need> {
    let mut out = vec![];
    for (i, p) in lines.iter().enumerate() {
        let Policy::Approve(pattern, role, timeout, line) = p else {
            continue;
        };
        if !tool_matches(pattern, full) {
            continue;
        }
        // The duty of a line is written right after it.
        let duty = lines.get(i + 1).and_then(|d| match d {
            Policy::Duty(d) if d.pattern == *pattern => Some(d),
            _ => None,
        });
        let (roles, people) = match duty.and_then(|d| d.quorum.as_ref()) {
            Some((n, roles)) => (roles.clone(), *n),
            None => (vec![role.clone()], 1),
        };
        out.push(Need {
            tag: tag.to_string(),
            roles,
            people,
            not_starter: duty.is_some_and(|d| d.not_starter),
            timeout: timeout.clone(),
            backup: duty.and_then(|d| d.backup.clone()),
            skip: duty.and_then(|d| d.skip.clone()),
            refused: duty.and_then(|d| d.refused.clone()),
            queued: duty.is_some_and(|d| d.queued),
            as_asked: duty.is_some_and(|d| d.as_asked),
            rule: None,
            line: *line,
        });
    }
    out
}

/// Whether a question about a call to `full` that nobody answered in time
/// lets the call go (`timeout 24h skip "..."`), in the program's policy or
/// an agent's.
pub fn skips(file: &File, full: &str) -> bool {
    std::iter::once(&file.policy[..])
        .chain(file.agent_policies.iter().map(|a| &a.lines[..]))
        .any(|lines| {
            need_of(lines, full, "")
                .into_iter()
                .take(1)
                .any(|n| n.skip.is_some())
        })
        || rule_skips(file, full)
}

/// Whether a question about a call to `full` may be queued (`queued` on an
/// `approve` line or on an `ask` arm of a rule): the call is then not made
/// by the run that asks for it, and a `call` step, which needs its answer,
/// is refused it.
pub fn queues(file: &File, full: &str) -> bool {
    std::iter::once(&file.policy[..])
        .chain(file.agent_policies.iter().map(|a| &a.lines[..]))
        .any(|lines| {
            need_of(lines, full, "")
                .into_iter()
                .take(1)
                .any(|n| n.queued)
        })
        || file
            .autonomy_rules
            .iter()
            .filter(|r| r.covers(file, full))
            .any(|r| crate::policy_scope::deciding_arms(&r.arms, full).any(|a| a.queued))
}

/// Whether an `ask` arm of a rule over `full` lets an unanswered question
/// skip the call (`timeout 24h skip "..."`).
pub fn rule_skips(file: &File, full: &str) -> bool {
    file.autonomy_rules
        .iter()
        .filter(|r| r.covers(file, full))
        .any(|r| deciding_arms(&r.arms, full).any(|a| a.skip.is_some()))
}

/// The arms of a rule that may decide a call to `full`, in order: each arm
/// that speaks of it, up to the first that speaks of every call to it (one
/// with no `when`). The arms after that one never decide it, whatever a
/// client sets: a setting changes the level, and the backups, timeouts and
/// `queued` stay those of the arm the code decides the call by.
pub fn deciding_arms<'a>(
    arms: &'a [crate::ast::RuleArm],
    full: &'a str,
) -> impl Iterator<Item = &'a crate::ast::RuleArm> + 'a {
    let mut done = false;
    arms.iter().filter(move |a| {
        if done || !a.applies(full) {
            return false;
        }
        if a.when.is_none() {
            done = true;
        }
        true
    })
}

/// Who must say yes to a call to `full` by an agent. The program's `approve`
/// is the first line that speaks of the tool (as it always was); each
/// `policy for` block of the agent's chain adds its first.
pub fn needs(file: &File, by: Option<&str>, full: &str) -> Vec<Need> {
    let mut out: Vec<Need> = need_of(&file.policy, full, "")
        .into_iter()
        .take(1)
        .collect();
    if let Some(b) = by {
        for ap in policies_for(file, b) {
            out.extend(need_of(&ap.lines, full, &ap.agent).into_iter().take(1));
        }
    }
    out
}

// ---- windows ----

impl Window {
    pub fn word(&self) -> String {
        match self {
            Window::Hour => "hour".into(),
            Window::Day => "day".into(),
            Window::Week => "week".into(),
            Window::Month => "month".into(),
            Window::Span(s) => s.clone(),
            Window::Sliding(s) => format!("sliding {s}"),
        }
    }

    /// How long a sliding window is, in milliseconds: `None` for the fixed
    /// slices of the clock.
    pub fn sliding(&self) -> Option<u64> {
        let Window::Sliding(s) = self else {
            return None;
        };
        Some(match s.as_str() {
            "hour" => 3_600_000,
            "day" => 86_400_000,
            "week" => 7 * 86_400_000,
            d => crate::expr::duration_ms(d).unwrap_or(3_600_000).max(1_000) as u64,
        })
    }

    /// How long the window is, in milliseconds (a month: 28 days at least).
    pub fn length(&self) -> u64 {
        match self {
            Window::Month => 28 * 86_400_000,
            _ => {
                let (from, to) = self.bounds(0);
                match self.sliding() {
                    Some(len) => len,
                    None => to.saturating_sub(from),
                }
            }
        }
    }

    /// The window `now` (milliseconds since 1970, UTC) falls in: where it
    /// begins and where it ends. An hour begins on the hour, a day at 00:00
    /// UTC (as `limit money ... per day` always did), a week on Monday, a
    /// month on the first; `30d` and the like are blocks of that length
    /// counted from 1970-01-01. A sliding window is the time just before
    /// `now`, `now` included: it begins its length earlier, and ends just
    /// after `now`.
    pub fn bounds(&self, now: u64) -> (u64, u64) {
        if let Some(len) = self.sliding() {
            return ((now + 1).saturating_sub(len), now + 1);
        }
        use chrono::{Datelike, TimeZone, Timelike};
        let when = chrono::Utc
            .timestamp_millis_opt(now as i64)
            .single()
            .unwrap_or_default();
        let midnight = |d: chrono::NaiveDate| {
            chrono::Utc
                .from_utc_datetime(&d.and_hms_opt(0, 0, 0).expect("midnight"))
                .timestamp_millis() as u64
        };
        match self {
            Window::Hour => {
                let start = now - now % 3_600_000;
                let _ = when.hour();
                (start, start + 3_600_000)
            }
            Window::Day => {
                let start = midnight(when.date_naive());
                (start, start + 86_400_000)
            }
            Window::Week => {
                let back = when.weekday().num_days_from_monday() as i64;
                let day = when.date_naive() - chrono::Duration::days(back);
                let start = midnight(day);
                (start, start + 7 * 86_400_000)
            }
            Window::Month => {
                let first = when.date_naive().with_day(1).expect("first of the month");
                let next = if first.month() == 12 {
                    chrono::NaiveDate::from_ymd_opt(first.year() + 1, 1, 1)
                } else {
                    chrono::NaiveDate::from_ymd_opt(first.year(), first.month() + 1, 1)
                }
                .expect("next month");
                (midnight(first), midnight(next))
            }
            Window::Sliding(_) => unreachable!("a sliding window was answered above"),
            Window::Span(s) => {
                let len = crate::expr::duration_ms(s)
                    .unwrap_or(86_400_000)
                    .max(60_000) as u64;
                let start = now - now % len;
                (start, start + len)
            }
        }
    }
}

impl Counting {
    /// What it counts, in words: `calls to mail.send`.
    pub fn said(&self) -> String {
        match self {
            Counting::Calls(p) => format!("call(s) to {p}"),
            Counting::Total(t, i, None) => format!("in all for `{i}` of {t}"),
            Counting::Total(t, i, Some(c)) => format!("in all for `{i}` of {t}, in {c}"),
            Counting::Turns => "model turn(s)".into(),
            Counting::Money(c, text) => format!("{text} {c}"),
        }
    }
}

impl Counted {
    /// What names this limit on the board and on the journal: what is
    /// counted, over what, for whom. The same words are the same counter.
    pub fn id(&self) -> String {
        let what = match &self.what {
            Counting::Calls(p) => format!("calls {p}"),
            Counting::Total(t, i, None) => format!("total {t}.{i}"),
            Counting::Total(t, i, Some(c)) => format!("total {t}.{i} {c}"),
            Counting::Turns => "turns".into(),
            Counting::Money(c, _) => format!("money {c}"),
        };
        format!(
            "{what} per {}{}{}",
            self.window
                .as_ref()
                .map(|w| w.word())
                .unwrap_or_else(|| "run".into()),
            self.key
                .as_ref()
                .map(|(n, _, s)| format!(" per {n}({s})"))
                .unwrap_or_default(),
            self.agent
                .as_ref()
                .map(|a| format!(" for {a}"))
                .unwrap_or_default()
        )
    }

    /// The line as the program wrote it, near enough to read back.
    pub fn said(&self) -> String {
        let head = match &self.what {
            Counting::Calls(p) => format!("limit tool_call {p} to {}", self.most),
            Counting::Total(t, i, money) => {
                format!("limit total {t}.{i} to {}", amount(self.most, money))
            }
            Counting::Turns => format!("limit turns {}", self.most),
            Counting::Money(c, text) => format!("limit money \"{text}\" {c}"),
        };
        format!(
            "{head}{}{}{}{}",
            self.window
                .as_ref()
                .map(|w| format!(" per {}", w.word()))
                .unwrap_or_default(),
            self.key
                .as_ref()
                .map(|(n, _, s)| format!(" per {n}({s})"))
                .unwrap_or_default(),
            self.agent
                .as_ref()
                .map(|a| format!(" for {a}"))
                .unwrap_or_default(),
            if self.wait { " else wait" } else { "" }
        )
    }

    /// Whether a call to `full` is one this limit counts.
    pub fn counts(&self, full: &str, args: &Value) -> bool {
        match &self.what {
            Counting::Calls(p) => tool_matches(p, full),
            Counting::Total(t, _, None) => t == full,
            // Only the calls in its currency: one in another is held to the
            // limit of that one, or to none and refused (`uncapped`).
            Counting::Total(t, input, Some(c)) => {
                t == full && Money::read(&args[input.as_str()]).is_ok_and(|m| m.currency == *c)
            }
            _ => false,
        }
    }

    /// What the call adds to the count: 1 call, or the input it carries.
    pub fn adds(&self, args: &Value) -> i64 {
        match &self.what {
            Counting::Total(_, input, money) => adds_up(&args[input.as_str()], money),
            _ => 1,
        }
    }
}

/// What one input of a call adds to a total: a whole number, or an amount of
/// money in the currency the total is kept in, in its smallest unit.
pub fn adds_up(v: &Value, money: &Option<String>) -> i64 {
    match money {
        None => v.as_i64().unwrap_or(0),
        Some(c) => Money::read(v)
            .ok()
            .filter(|m| m.currency == *c)
            .map_or(0, |m| m.minor),
    }
}

/// A count as a person reads it: `2000`, or `20.00 EUR`.
pub fn amount(n: i64, money: &Option<String>) -> String {
    match money.as_ref().and_then(|c| Money::new(n, c).ok()) {
        Some(m) => m.to_string(),
        None => n.to_string(),
    }
}

/// Whether a total may be kept of an input of this type, to a most written
/// this way; if not, why.
pub fn total_fits(t: &Type, money: &Option<String>) -> Result<(), String> {
    match (t, money) {
        (Type::Int, None) | (Type::Money, Some(_)) => Ok(()),
        (Type::Money, None) => {
            Err("is an amount of money: say the most with its currency, `to 2000.00 EUR`".into())
        }
        (Type::Int, Some(_)) => {
            Err("is a whole number: say the most as one, or make the input a `Money`".into())
        }
        (t, _) => Err(format!(
            "is a {}: only a whole number or an amount of money adds up",
            crate::expr::type_name(t)
        )),
    }
}

/// A payment no limit speaks for. Where the policy keeps a total of an
/// input in some currencies, a call in another one is refused: it would
/// otherwise go past every limit by changing currency. And an amount below
/// zero is refused: it would make room for a larger one.
pub fn uncapped(file: &File, full: &str, args: &Value, by: Option<&str>) -> Option<String> {
    let counted = counted_for(file, by);
    let kept: Vec<(&String, &String)> = file
        .policy
        .iter()
        .filter_map(|p| match p {
            Policy::LimitTotal(t, i, _, _, Some(c)) if t == full => Some((i, c)),
            _ => None,
        })
        .chain(counted.iter().filter_map(|c| match &c.what {
            Counting::Total(t, i, Some(c)) if t == full => Some((i, c)),
            _ => None,
        }))
        .collect();
    kept.iter().find_map(|(input, _)| {
        let m = Money::read(&args[input.as_str()]).ok()?;
        if m.minor < 0 {
            return Some(format!(
                "`{input}` of {full} is {m}: an amount below zero does not count against a limit"
            ));
        }
        let mut have: Vec<&str> = kept
            .iter()
            .filter(|(i, _)| i == input)
            .map(|(_, c)| c.as_str())
            .collect();
        have.sort_unstable();
        have.dedup();
        (!have.contains(&m.currency.as_str())).then(|| {
            format!(
                "the policy keeps a total of `{input}` of {full} in {} and none in {}: a payment in {} has no limit, so it is not made",
                have.join(", "),
                m.currency,
                m.currency
            )
        })
    })
}

/// The key a limit keeps its count under for a call: what `customer(to)`
/// reads of the call's inputs. A call that does not give it counts under
/// one shared name, so what cannot be told apart is not let through.
pub fn subject(file: &File, c: &Counted, args: &Value) -> String {
    let Some((_, e, _)) = &c.key else {
        return String::new();
    };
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
        Ok(Value::String(s)) => s,
        Ok(v) => v.to_string(),
        Err(_) => "\u{0}unreadable".to_string(),
    }
}

// ---- the counters on the board ----

/// What one transaction on a counter found.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Taken {
    /// Counted, or already counted (`again`).
    pub ok: bool,
    /// What the count stood at before this call.
    pub used: i64,
    pub again: bool,
    /// Of a sliding window that is full: the moment enough of it has gone by.
    pub room: Option<u64>,
    /// That moment is this call's own: nobody else is let through on it.
    pub given: bool,
}

/// One counter a call is to be counted on.
#[derive(Debug, Clone)]
pub struct Item {
    pub id: String,
    pub start: u64,
    pub subject: String,
    pub add: i64,
    pub most: i64,
    /// A sliding window: the moment of this call. Each call is kept with
    /// its moment, and those before `start` have left the window.
    pub now: Option<u64>,
    /// A call that does not fit waits until it does, and is given its moment
    /// then: how much more than the window it stands behind those it waits
    /// for, in milliseconds (`apart`).
    pub waits: Option<u64>,
}

impl Item {
    /// How long its sliding window is.
    fn length(&self, now: u64) -> u64 {
        (now + 1).saturating_sub(self.start)
    }
}

/// The most calls a sliding counter keeps for one subject. Past it, the two
/// oldest are kept as one, at the later moment: the count can only be
/// higher than it was, never let more through.
const SLID_MOST: usize = 20_000;

/// A call kept by a sliding counter: its moment, what it counts for, which it
/// is, and whether the moment is one it was given and has not come for yet.
#[derive(Clone)]
struct Slid {
    at: u64,
    add: i64,
    call: String,
    given: bool,
}

fn slid(w: &Value, subject: &str) -> Vec<Slid> {
    let calls = w["subjects"][subject]["calls"].as_array();
    let one = |c: &Value| {
        Some(Slid {
            at: c[0].as_u64()?,
            add: c[1].as_i64().unwrap_or(0),
            call: c[2].as_str().unwrap_or("").to_string(),
            given: c[3] == true,
        })
    };
    let mut calls: Vec<Slid> = calls.into_iter().flatten().filter_map(one).collect();
    // A counter kept by an engine of before may be a little out of order.
    calls.sort_by_key(|c| c.at);
    calls
}

fn keep_slid(w: &mut Value, subject: &str, calls: &[Slid]) {
    let subjects = w["subjects"].as_object_mut().expect("subjects");
    if calls.is_empty() {
        subjects.remove(subject);
        return;
    }
    let kept = |c: &Slid| match c.given {
        true => json!([c.at, c.add, c.call, true]),
        false => json!([c.at, c.add, c.call]),
    };
    let kept: Vec<Value> = calls.iter().map(kept).collect();
    subjects.insert(subject.to_string(), json!({"calls": kept}));
}

/// The first moment from `from` on where `add` more fits among these, in the
/// order of their moments: as many as `most` in any stretch of `len`.
fn first_room(calls: &[Slid], len: u64, add: i64, most: i64, from: u64) -> Option<u64> {
    let left = most.checked_sub(add).filter(|left| *left >= 0)?;
    let (mut lo, mut hi, mut sum) = (0, 0, 0i64);
    let times = calls.iter().map(|c| c.at + len).filter(|t| *t > from);
    for t in std::iter::once(from).chain(times) {
        // Those less than a window away from it, before and after.
        while hi < calls.len() && calls[hi].at < t + len {
            sum = sum.saturating_add(calls[hi].add);
            hi += 1;
        }
        while lo < hi && calls[lo].at + len <= t {
            sum = sum.saturating_sub(calls[lo].add);
            lo += 1;
        }
        if sum <= left {
            return Some(t);
        }
    }
    None
}

/// Those that were given a moment still to come, put off where they would no
/// longer fit behind one that came late for its own: by as little as it
/// takes, and each behind those it stands behind.
fn put_off(calls: &mut [Slid], len: u64, apart: u64, most: i64, now: u64) {
    let (mut lo, mut sum) = (0, 0i64);
    for i in 0..calls.len() {
        let (add, moves) = (calls[i].add, calls[i].given && calls[i].at > now);
        let mut at = calls[i].at;
        if moves && i > 0 {
            at = at.max(calls[i - 1].at);
        }
        while lo < i {
            if calls[lo].at + len > at {
                // Among those before it that count when it goes, too many.
                if !moves || sum.saturating_add(add) <= most {
                    break;
                }
                at = calls[lo].at + len + apart;
            }
            sum = sum.saturating_sub(calls[lo].add);
            lo += 1;
        }
        calls[i].at = at;
        sum = sum.saturating_add(add);
    }
}

/// What a sliding counter says of a call.
struct Says {
    /// The others it keeps, and whether this call was among them.
    others: Vec<Slid>,
    had: bool,
    /// It was given this moment, or is now, coming too late for its own.
    at: Option<u64>,
    /// That moment is the one it had.
    stays: bool,
}

/// What a call is counted under, once however often it is asked: the first
/// letters of its key where that is a hash, and else those of its hash. (A
/// turn's key begins with the run's name, which alone is almost as long: cut
/// short, the turns of one run were all one turn.)
fn short_of(call: &str) -> String {
    match call.len() >= 24 && call.bytes().all(|b| b.is_ascii_hexdigit()) {
        true => call[..24].to_string(),
        false => crate::knowledge::sha(call.as_bytes())[..24].to_string(),
    }
}

/// Counts `add` for the call `call` on each counter, under its subject in
/// the window that begins at its `start`, if it stays within its `most`.
/// One transaction: two runs on one board cannot both take the last one,
/// and a call that one limit refuses is counted by none. The same call
/// counts once. A window that has gone by is forgotten. `hard: false` counts
/// whatever the sum is (money is known only after the turn).
///
/// A call that finds sliding windows full, and waits, is given its moment
/// (`room`, with `given`): the first at which it fits behind those already
/// given one. It is counted there, and asks again when the moment comes: a
/// crowd is served in the order it came, without asking all together. One
/// that comes late goes at once if it fits among those that went, or as
/// soon as it does, and puts off those behind it (`put_off`).
pub fn take_all(
    board: &dyn Board,
    items: &[Item],
    call: &str,
    hard: bool,
) -> Result<Vec<Taken>, String> {
    let of = |_: &Value| Some(items.iter().map(|it| part(&["windows", &it.id])).collect());
    let out = board.keep_at(&of, &mut |doc| {
        let all = windows(doc);
        let short = &*short_of(call);
        // First what each says of this call, with nothing written.
        let mut taken: Vec<Taken> = vec![];
        let mut says: Vec<Says> = vec![];
        for it in items {
            let w = all
                .entry(it.id.clone())
                .or_insert_with(|| json!({"start": it.start, "subjects": {}}));
            let Some(now) = it.now else {
                if w["start"].as_u64().unwrap_or(0) < it.start {
                    *w = json!({"start": it.start, "subjects": {}});
                }
                let s = &w["subjects"][it.subject.as_str()];
                let used = s["used"].as_i64().unwrap_or(0);
                let again = s["seen"]
                    .as_array()
                    .is_some_and(|a| a.iter().any(|k| k == short));
                taken.push(Taken {
                    ok: again || !hard || used.saturating_add(it.add) <= it.most,
                    used,
                    again,
                    ..Taken::default()
                });
                says.push(Says {
                    others: vec![],
                    had: false,
                    at: None,
                    stays: false,
                });
                continue;
            };
            // A sliding window forgets each call as it leaves, not all at once.
            if w["sliding"] != true {
                *w = json!({"sliding": true, "subjects": {}});
            }
            let mut calls = slid(w, &it.subject);
            calls.retain(|c| c.at >= it.start);
            let inside = |c: &Slid| within(Some(c.at), it.start, now);
            let mine = calls.iter().position(|c| c.call == short);
            let mine = mine.filter(|i| calls[*i].given || inside(&calls[*i]));
            let place = mine.unwrap_or(calls.len());
            let mine = mine.map(|i| calls.remove(i));
            let used = calls
                .iter()
                .filter(|c| inside(c))
                .fold(0i64, |a, c| a.saturating_add(c.add));
            let mut said = Taken {
                ok: !hard || used.saturating_add(it.add) <= it.most,
                used,
                ..Taken::default()
            };
            let mut at = None;
            let len = it.length(now);
            match &mine {
                // Its moment is still to come.
                Some(c) if c.given && c.at > now => (said.ok, at) = (false, Some(c.at)),
                // It comes for it: those that stood behind it make room.
                Some(c) if c.given && !said.ok => {
                    let before = calls.iter().enumerate();
                    let before = before.filter(|(i, c)| *i < place || !c.given);
                    let before: Vec<Slid> = before.map(|(_, c)| c.clone()).collect();
                    let room = first_room(&before, len, it.add, it.most, now);
                    said.ok = room == Some(now);
                    at = room.filter(|t| *t > now);
                }
                Some(c) if !c.given => (said.ok, said.again) = (true, true),
                _ => {}
            }
            if !said.ok && it.add <= it.most {
                let mut left = used.saturating_add(it.add);
                let mut inside = calls.iter().filter(|c| inside(c));
                let leaves = inside.find(|c| {
                    left = left.saturating_sub(c.add);
                    left <= it.most
                });
                said.room = leaves.map(|c| c.at + len);
            }
            taken.push(said);
            says.push(Says {
                others: calls,
                had: mine.is_some(),
                at,
                stays: at.is_some() && at == mine.map(|c| c.at),
            });
        }
        let fits = taken.iter().all(|t| t.ok);
        // It is given its moment where every limit it is under slides, and
        // those that are full have it wait.
        let waits = !fits
            && items.iter().all(|it| it.now.is_some())
            && taken
                .iter()
                .zip(items)
                .all(|(t, it)| t.ok || it.waits.is_some());
        let fresh = !says.iter().any(|s| s.at.is_some());
        let first = match waits && fresh {
            true => moment(items, &says),
            false => None,
        };
        for ((it, t), s) in items.iter().zip(&mut taken).zip(says) {
            let Some(now) = it.now else {
                if fits && !t.again {
                    let subjects = all[it.id.as_str()]["subjects"].as_object_mut();
                    let s = subjects
                        .expect("subjects")
                        .entry(it.subject.clone())
                        .or_insert_with(|| json!({"used": 0, "seen": []}));
                    s["used"] = json!(t.used.saturating_add(it.add));
                    let seen = s["seen"].as_array_mut().expect("seen");
                    seen.push(json!(short));
                    if seen.len() > 20_000 {
                        let extra = seen.len() - 20_000;
                        seen.drain(..extra);
                    }
                }
                continue;
            };
            if waits && s.stays {
                (t.room, t.given) = (s.at, true);
                continue;
            }
            let at = match (fits, waits) {
                (true, _) if t.again => continue,
                (true, _) => Some(now),
                // Each limit has a moment for it, and it waits for the last.
                (_, true) => s.at.or(first).or(s.had.then_some(now)),
                // Refused, it is not among them: nor is a moment it had.
                (_, false) if !s.had => continue,
                (_, false) => None,
            };
            let mut calls = s.others;
            if let Some(at) = at {
                // In the order of their moments: which says who leaves the
                // window first.
                let behind = calls.partition_point(|c| c.at < at || c.at == at && !c.given);
                let behind = match s.had {
                    true => behind,
                    false => calls.partition_point(|c| c.at <= at),
                };
                let mine = Slid {
                    at,
                    add: it.add,
                    call: short.to_string(),
                    given: !fits,
                };
                calls.insert(behind, mine);
                let apart = it.waits.unwrap_or(0);
                put_off(&mut calls, it.length(now), apart, it.most, now);
                if !fits {
                    let at = calls.iter().find(|c| c.call == short).map(|c| c.at);
                    (t.ok, t.room, t.given) = (false, at, true);
                }
            }
            while calls.len() > SLID_MOST {
                let first = calls.remove(0);
                calls[0].add = calls[0].add.saturating_add(first.add);
            }
            keep_slid(&mut all[it.id.as_str()], &it.subject, &calls);
        }
        Ok(json!(taken
            .iter()
            .map(|t| json!({"ok": t.ok, "used": t.used, "again": t.again, "room": t.room, "given": t.given}))
            .collect::<Vec<_>>()))
    })?;
    Ok(out
        .as_array()
        .map(|a| {
            a.iter()
                .map(|t| Taken {
                    ok: t["ok"] == true,
                    used: t["used"].as_i64().unwrap_or(0),
                    again: t["again"] == true,
                    room: t["room"].as_u64(),
                    given: t["given"] == true,
                })
                .collect()
        })
        .unwrap_or_default())
}

fn windows(doc: &mut Value) -> &mut Map<String, Value> {
    if !doc.is_object() {
        *doc = json!({});
    }
    let doc = doc.as_object_mut().expect("made one");
    let all = doc.entry("windows").or_insert_with(|| json!({}));
    if !all.is_object() {
        *all = json!({});
    }
    all.as_object_mut().expect("made one")
}

/// The first moment at which a call fits every one of these sliding windows,
/// `calls` being what each keeps. Two moments given one after the other are a
/// little more than the window apart: each comes for its own a little late.
fn moment(items: &[Item], says: &[Says]) -> Option<u64> {
    let mut t = items.iter().filter_map(|it| it.now).max()?;
    // Each limit may put it off once more for the others: it only goes on.
    for _ in 0..64 {
        let was = t;
        for (it, says) in items.iter().zip(says) {
            let len = it.length(it.now?) + it.waits.unwrap_or(0);
            t = first_room(&says.others, len, it.add, it.most, t)?;
        }
        if t == was {
            return Some(t);
        }
    }
    None
}

/// How much later than the moment it is counted at a call may go, before the
/// count is put right (`went_at`): half of what it stands behind others.
pub fn lag(len: u64) -> u64 {
    (len / 40).clamp(25, 2_500)
}

/// A call that was counted, and leaves only now: a board that took its time
/// (a slow disk, a crowd before it) had read the clock before. It is counted
/// where it goes, and those given a moment behind it make room.
pub fn went_at(board: &dyn Board, items: &[Item], call: &str, now: u64) -> Result<(), String> {
    let of = |_: &Value| Some(items.iter().map(|it| part(&["windows", &it.id])).collect());
    let short = &*short_of(call);
    board.keep_at(&of, &mut |doc| {
        for it in items {
            let Some(then) = it.now else { continue };
            let w = &mut doc["windows"][it.id.as_str()];
            let mut calls = slid(w, &it.subject);
            let Some(i) = calls.iter().position(|c| c.call == short && !c.given) else {
                continue;
            };
            let mut mine = calls.remove(i);
            mine.at = mine.at.max(now);
            calls.insert(calls.partition_point(|c| c.at <= mine.at), mine);
            put_off(
                &mut calls,
                it.length(then),
                it.waits.unwrap_or(0),
                it.most,
                now,
            );
            keep_slid(w, &it.subject, &calls);
        }
        Ok(Value::Null)
    })?;
    Ok(())
}

/// The moment a call was given is given back: it will not come for it.
pub fn give_back(board: &dyn Board, ids: &[String], call: &str) {
    let of = |_: &Value| Some(ids.iter().map(|id| part(&["windows", id])).collect());
    let short = &*short_of(call);
    let _ = board.keep_at(&of, &mut |doc| {
        for id in ids {
            let subjects = doc["windows"][id]["subjects"].as_object_mut();
            for s in subjects.into_iter().flat_map(|s| s.values_mut()) {
                if let Some(calls) = s["calls"].as_array_mut() {
                    calls.retain(|c| c[3] != true || c[2] != short);
                }
            }
        }
        Ok(Value::Null)
    });
}

/// Whether a call of that moment is in the sliding window from `start` to
/// `now`. One stamped a little later than `now` is: of many made together,
/// each reads the clock before it waits for its turn on the board, and is
/// counted after others that read it later. (Not one from past the whole
/// length of the window: a server whose clock is wrong holds up nobody.)
pub(crate) fn within(t: Option<u64>, start: u64, now: u64) -> bool {
    let len = now.saturating_sub(start);
    t.is_some_and(|t| t >= start && t <= now.saturating_add(len))
}

/// How far beyond the window's own length a call that waited stands behind
/// those it waited for: a thread wakes a little late, now and then.
pub fn apart(len: u64) -> u64 {
    (len / 20).clamp(50, 5_000)
}

/// As `take_all`, for one counter, over the window `w` as it stands at `at`.
#[allow(clippy::too_many_arguments)]
pub fn take(
    board: &dyn Board,
    id: &str,
    w: &Window,
    at: u64,
    subject: &str,
    call: &str,
    add: i64,
    most: i64,
    hard: bool,
    waits: Option<u64>,
) -> Result<Taken, String> {
    let item = Item {
        id: id.to_string(),
        start: w.bounds(at).0,
        subject: subject.to_string(),
        add,
        most,
        now: w.sliding().map(|_| at),
        waits,
    };
    take_all(board, &[item], call, hard)?
        .into_iter()
        .next()
        .ok_or_else(|| "the board did not answer".to_string())
}

/// What a counter stands at, over the window `w` as it stands at `at`.
pub fn used(board: &dyn Board, id: &str, w: &Window, at: u64, subject: &str) -> i64 {
    let start = w.bounds(at).0;
    let sliding = w.sliding().is_some();
    board
        .keep_at(&|_| Some(vec![part(&["windows", id])]), &mut |doc| {
            let w = &doc["windows"][id];
            if sliding {
                let sum: i64 = w["subjects"][subject]["calls"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|c| within(c[0].as_u64(), start, at))
                    .map(|c| c[1].as_i64().unwrap_or(0))
                    .fold(0i64, |a, b| a.saturating_add(b));
                return Ok(json!(sum));
            }
            if w["start"].as_u64() != Some(start) {
                return Ok(json!(0));
            }
            Ok(w["subjects"][subject]["used"].clone())
        })
        .ok()
        .and_then(|v| v.as_i64())
        .unwrap_or(0)
}

// ---- business hours ----

/// The name a gate's `business_hours("Europe/Berlin")` is read under: the
/// engine gives that name a value, true or false, at each call the gate
/// weighs, from the clock the journal holds.
pub const HOURS: &str = "business_hours(";

/// `business_hours("Europe/Berlin")` or `("Europe/Berlin", "08:00",
/// "18:00")`, with the days it is shut if any (`holidays: ["2026-12-24",
/// "12-25"]`), as the name it is read under.
pub fn hours_name(parts: &[String], holidays: &[String]) -> Result<String, String> {
    for h in holidays {
        if holiday(h).is_none() {
            return Err(format!(
                "`{h}` is not a day: a date (\"2026-12-24\") or a day of every year (\"12-25\")"
            ));
        }
    }
    let shut = if holidays.is_empty() {
        String::new()
    } else {
        format!(",{}", holidays.join(";"))
    };
    let (zone, from, to) = match parts {
        [z] => (z, "09:00", "17:00"),
        [z, a, b] => (z, a.as_str(), b.as_str()),
        _ => {
            return Err(
                "a time zone, and if you like the hours: `business_hours(\"Europe/Berlin\", \"08:00\", \"18:00\")`"
                    .into(),
            )
        }
    };
    if zone.parse::<chrono_tz::Tz>().is_err() {
        return Err(format!(
            "`{zone}` is not a time zone of the IANA database (write `Europe/Berlin`, `America/New_York`, `UTC`)"
        ));
    }
    let (a, b) = (minutes(from), minutes(to));
    match (a, b) {
        (Some(a), Some(b)) if a < b => Ok(format!("{HOURS}{zone},{from},{to}{shut})")),
        (Some(_), Some(_)) => Err("it opens before it closes: \"09:00\", \"17:00\"".into()),
        _ => Err(format!(
            "`{from}` and `{to}` are times of the day: \"09:00\""
        )),
    }
}

fn minutes(t: &str) -> Option<u32> {
    let (h, m) = t.split_once(':')?;
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

/// A day it is shut: `(Some(year), month, day)` for one date, `(None, month,
/// day)` for that day every year.
fn holiday(h: &str) -> Option<(Option<i32>, u32, u32)> {
    let parts: Vec<&str> = h.split('-').collect();
    let (year, m, d) = match parts.as_slice() {
        [y, m, d] if y.len() == 4 => (Some(y.parse().ok()?), *m, *d),
        [m, d] => (None, *m, *d),
        _ => return None,
    };
    if m.len() != 2 || d.len() != 2 {
        return None;
    }
    let (m, d): (u32, u32) = (m.parse().ok()?, d.parse().ok()?);
    // A day of every year is checked against a leap year, so 02-29 is one.
    chrono::NaiveDate::from_ymd_opt(year.unwrap_or(2024), m, d)?;
    Some((year, m, d))
}

/// Whether the name `business_hours(zone,from,to[,holidays])` is true at
/// `at` (milliseconds since 1970): a weekday there that is not one of its
/// holidays, from the opening time up to but not including the closing
/// time. The holidays are the days written: no calendar of a country's is
/// known.
pub fn open_at(name: &str, at: u64) -> Option<bool> {
    use chrono::{Datelike, TimeZone, Timelike};
    let inner = name.strip_prefix(HOURS)?.strip_suffix(')')?;
    let mut it = inner.split(',');
    let zone: chrono_tz::Tz = it.next()?.parse().ok()?;
    let (from, to) = (minutes(it.next()?)?, minutes(it.next()?)?);
    let local = zone.timestamp_millis_opt(at as i64).single()?;
    let now = local.hour() * 60 + local.minute();
    let weekday = local.weekday().num_days_from_monday() < 5;
    let shut = it.next().is_some_and(|days| {
        days.split(';').filter_map(holiday).any(|(y, m, d)| {
            y.is_none_or(|y| y == local.year()) && m == local.month() && d == local.day()
        })
    });
    Some(weekday && !shut && now >= from && now < to)
}

/// The names of `business_hours(...)` an expression reads.
pub fn hours_in(e: &Expr) -> Vec<String> {
    let mut read = vec![];
    crate::expr::reads(e, &mut vec![], &mut read);
    read.retain(|n| n.starts_with(HOURS));
    read
}

// ---- the matrix ----

/// What the policy says of one agent's calls to one tool, from the loosest
/// it can be to the strictest (rules whose arms depend on the call span
/// both).
#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    pub loosest: Level,
    pub strictest: Level,
    /// What held it: `deny tools`, `allow tools`, a rule, an `approve`.
    pub by: Vec<String>,
}

impl Cell {
    pub fn said(&self) -> String {
        if self.loosest == self.strictest {
            self.strictest.word()
        } else {
            format!("{}..{}", self.loosest.word(), self.strictest.word())
        }
    }
}

fn ask_word(roles: &[String]) -> Level {
    Level::Ask(roles.join("+"))
}

/// The cell for one agent and one tool, the program's policy and the
/// agent's together, the strictest of each.
pub fn cell(file: &File, agent: &str, full: &str) -> Cell {
    let mut lo = Level::Auto;
    let mut hi = Level::Auto;
    let mut by = vec![];
    fn put(l: Level, h: Level, why: String, lo: &mut Level, hi: &mut Level, by: &mut Vec<String>) {
        if l.rank() > lo.rank() {
            *lo = l;
        }
        if h.rank() > hi.rank() {
            *hi = h;
        }
        by.push(why);
    }
    for r in &file.autonomy_rules {
        let mine = r
            .agent
            .as_ref()
            .is_none_or(|a| chain(file, agent).contains(a));
        if !mine || !r.covers(file, full) {
            continue;
        }
        let levels: Vec<&Level> = r
            .arms
            .iter()
            .filter(|a| a.applies(full))
            .map(|a| &a.level)
            .collect();
        let l = levels
            .iter()
            .copied()
            .fold(None::<&Level>, |m, x| match m {
                Some(y) if y.rank() <= x.rank() => Some(y),
                _ => Some(x),
            })
            .cloned()
            .unwrap_or(Level::Never);
        let h = levels
            .iter()
            .copied()
            .fold(Level::Auto, |m, x| m.stricter(x.clone()));
        put(l, h, format!("rule {}", r.name), &mut lo, &mut hi, &mut by);
    }
    for n in needs(file, Some(agent), full) {
        let l = ask_word(&n.roles);
        let why = if n.tag.is_empty() {
            "approve".to_string()
        } else {
            format!("approve ({})", n.tag)
        };
        put(l.clone(), l, why, &mut lo, &mut hi, &mut by);
    }
    if let Some(why) = denied(file, agent, full) {
        put(Level::Never, Level::Never, why, &mut lo, &mut hi, &mut by);
    }
    Cell {
        loosest: lo,
        strictest: hi,
        by,
    }
}

/// Every tool the program declares, by full name, and those it speaks of.
pub fn tools_of(file: &File) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for e in &file.tools {
        for n in &e.names {
            out.push(format!("{}.{n}", e.name));
        }
    }
    // `calc` is every task's, declared or not.
    if !out.iter().any(|t| t == "leash.calc") {
        let said = file.agent_policies.iter().any(|p| {
            p.allow
                .iter()
                .chain(&p.deny)
                .any(|(ps, _)| ps.iter().any(|x| x.starts_with("leash.")))
        });
        if said {
            out.push("leash.calc".into());
        }
    }
    out.sort();
    out.dedup();
    out
}

/// The matrix as lines to print: one row an agent, one column a tool.
pub fn matrix_lines(file: &File) -> Vec<String> {
    let tools = tools_of(file);
    if tools.is_empty() || file.agents.is_empty() {
        return vec![];
    }
    let rows: Vec<(String, Vec<String>)> = file
        .agents
        .iter()
        .map(|a| {
            (
                a.name.clone(),
                tools
                    .iter()
                    .map(|t| cell(file, &a.name, t).said())
                    .collect(),
            )
        })
        .collect();
    // Columns are as wide as their widest word.
    let head: usize = rows.iter().map(|r| r.0.len()).max().unwrap_or(0).max(5);
    let widths: Vec<usize> = tools
        .iter()
        .enumerate()
        .map(|(i, t)| {
            rows.iter()
                .map(|r| r.1[i].len())
                .max()
                .unwrap_or(0)
                .max(t.len())
        })
        .collect();
    let mut out = vec![];
    let mut line = format!("{:<head$}", "agent");
    for (t, w) in tools.iter().zip(&widths) {
        line.push_str(&format!("  {t:<w$}"));
    }
    out.push(line.trim_end().to_string());
    for (name, cells) in rows {
        let mut line = format!("{name:<head$}");
        for (c, w) in cells.iter().zip(&widths) {
            line.push_str(&format!("  {c:<w$}"));
        }
        out.push(line.trim_end().to_string());
    }
    out
}

/// What `leash policy show` and `leash check` say of the policy that holds
/// for agents: the matrix, then what each agent's own lines add.
pub fn show(file: &File) -> Vec<String> {
    let mut out = vec![];
    let m = matrix_lines(file);
    if m.is_empty() {
        return out;
    }
    out.push("what each agent may do with each tool (strictest of the program's policy and the agent's):".to_string());
    out.extend(m.into_iter().map(|l| format!("  {l}")));
    for ap in &file.agent_policies {
        out.push(format!("policy for {} (line {}):", ap.agent, ap.line));
        for (p, _) in &ap.allow {
            out.push(format!("  allow tools [{}]", p.join(", ")));
        }
        for (p, _) in &ap.deny {
            out.push(format!("  deny tools {}", p.join(", ")));
        }
        for l in &ap.lines {
            match l {
                Policy::Counted(c) => out.push(format!("  {}", c.said())),
                Policy::Approve(p, r, _, _) => out.push(format!("  approve tool_call {p} by {r}")),
                Policy::Duty(d) => {
                    let mut said = format!("    {}: ", d.pattern);
                    if d.not_starter {
                        said.push_str("not the person who started the run");
                    }
                    if let Some((n, roles)) = &d.quorum {
                        if d.not_starter {
                            said.push_str(", ");
                        }
                        said.push_str(&format!("{n} people of [{}]", roles.join(", ")));
                    }
                    if let Some((b, after)) = &d.backup {
                        said.push_str(&format!(" else {b} after {after}"));
                    }
                    if let Some(why) = &d.skip {
                        said.push_str(&format!(" (unanswered: skipped, {why:?})"));
                    }
                    if d.refused.is_some() {
                        said.push_str(" (a no: the agent is told, and goes on)");
                    }
                    if d.queued {
                        said.push_str(" queued (the run goes on; a run of its own asks)");
                        if d.as_asked {
                            said.push_str(", as asked (no edits)");
                        }
                    }
                    out.push(said);
                }
                Policy::LimitCalls(p, n, _) => out.push(format!("  limit tool_call {p} to {n}")),
                Policy::LimitTurns(n, _) => out.push(format!("  limit turns {n}")),
                _ => {}
            }
        }
        for (h, _) in &ap.gates {
            if let Hook::Gate(p, _, src) = h {
                out.push(format!("  gate tool_call {p} {{ require {src} }}"));
            }
        }
    }
    out
}

// ---- what the compiler refuses ----

/// The compiler's word on `policy for` blocks, limits over windows and keys,
/// and `approve` lines with a duty.
pub fn check(f: &File) -> Vec<(usize, String)> {
    let mut out = vec![];
    let known_tool = |pattern: &str| pattern == "leash.calc" || crate::whole::speaks_of(f, pattern);
    let role_ok = |r: &str| f.roles.iter().any(|x| x == r);
    let hint = |r: &str| crate::check::near(r, f.roles.iter().map(String::as_str));
    let agent_ok = |a: &str| f.agent(a).is_some();
    let lines_of = |lines: &[Policy], scope: &str, out: &mut Vec<(usize, String)>| {
        for (at, p) in lines.iter().enumerate() {
            match p {
                Policy::Approve(pattern, role, _, line) => {
                    if !known_tool(pattern) {
                        out.push((*line, format!("{scope}: `{pattern}` matches no declared tool (write `set.tool` or `set.*`)")));
                    }
                    if !role_ok(role) {
                        out.push((
                            *line,
                            format!("{scope}: role `{role}` is not declared{}", hint(role)),
                        ));
                    }
                    let duty = lines.get(at + 1).and_then(|d| match d {
                        Policy::Duty(d) if d.pattern == *pattern => Some(d),
                        _ => None,
                    });
                    if let Some((b, _)) = duty.and_then(|d| d.backup.as_ref()) {
                        if !role_ok(b) {
                            out.push((
                                *line,
                                format!(
                                    "{scope}: `else {b}`: role `{b}` is not declared{}",
                                    hint(b)
                                ),
                            ));
                        } else if b == role {
                            out.push((*line, format!("{scope}: `else {b}`: the backup is another role than `{role}`, who is asked first")));
                        }
                    }
                    if let Some((n, roles)) = duty.and_then(|d| d.quorum.as_ref()) {
                        for r in roles {
                            if !role_ok(r) {
                                out.push((
                                    *line,
                                    format!("{scope}: role `{r}` is not declared{}", hint(r)),
                                ));
                            }
                        }
                        if !roles.contains(role) {
                            out.push((*line, format!("{scope}: `by {role}` is not one of the roles of the quorum [{}]: those who say yes are among them", roles.join(", "))));
                        }
                        let _ = n;
                    }
                }
                Policy::Counted(c) => {
                    let at = |m: String| (c.line, format!("{scope}: `{}`: {m}", c.said()));
                    if let Some(a) = &c.agent {
                        if !agent_ok(a) {
                            out.push(at(format!(
                                "agent `{a}` is not declared{}",
                                crate::check::near(a, f.agents.iter().map(|x| x.name.as_str()))
                            )));
                        }
                    }
                    if c.most < 0 || (matches!(c.what, Counting::Turns) && c.most < 1) {
                        out.push(at("a limit is zero or more (turns, one or more)".into()));
                    }
                    match &c.what {
                        Counting::Calls(p) => {
                            if !known_tool(p) {
                                out.push(at(format!("`{p}` matches no declared tool (write `set.tool` or `set.*`)")));
                            }
                        }
                        Counting::Total(tool, input, money) => match f.contract(tool).filter(|_| known_tool(tool)) {
                            None => out.push(at(format!(
                                "`{tool}` is no declared tool with a contract: give it one, so there is an `{input}` to add up"
                            ))),
                            Some(k) => match k.inputs.iter().find(|(i, _)| i == input) {
                                Some((_, t)) if total_fits(t, money).is_ok() => {}
                                Some((_, t)) => out.push(at(format!(
                                    "`{input}` of `{tool}` {}",
                                    total_fits(t, money).unwrap_err()
                                ))),
                                None => out.push(at(format!("`{tool}` takes no `{input}`"))),
                            },
                        },
                        Counting::Turns => {
                            if c.key.is_some() {
                                out.push(at("model turns have no input to key by".into()));
                            }
                        }
                        Counting::Money(currency, _) => {
                            let priced = |a: &AgentDecl| {
                                a.price.as_ref().is_some_and(|p| p.2 == *currency)
                            };
                            match &c.agent {
                                Some(name) => {
                                    // The agent, and those that start from it.
                                    for a in f
                                        .agents
                                        .iter()
                                        .filter(|a| chain(f, &a.name).contains(name))
                                    {
                                        if !priced(a) {
                                            out.push(at(format!(
                                                "agent `{}` has no `price` in {currency}: what it spends would escape the limit",
                                                a.name
                                            )));
                                        }
                                    }
                                }
                                None => {
                                    if !f.agents.iter().any(priced) {
                                        out.push(at(format!("no agent has a `price` in {currency}, so this limit could never be measured")));
                                    }
                                    if let Some(a) = f.agents.iter().find(|a| a.price.is_none()) {
                                        out.push(at(format!("agent `{}` has no `price`: what it spends would escape the limit", a.name)));
                                    }
                                }
                            }
                        }
                    }
                    if let (Some((_, e, src)), Counting::Calls(p) | Counting::Total(p, ..)) =
                        (&c.key, &c.what)
                    {
                        if !p.ends_with('*') {
                            if let Some(k) = f.contract(p) {
                                let mut read = vec![];
                                crate::expr::reads(e, &mut vec![], &mut read);
                                for n in read {
                                    if !k.inputs.iter().any(|(i, _)| *i == n)
                                        && f.rule(&n).is_none()
                                        && f.func(&n).is_none()
                                    {
                                        out.push(at(format!(
                                            "`{src}` reads `{n}`, which `{p}` does not take (it takes {})",
                                            k.inputs.iter().map(|(i, _)| i.as_str()).collect::<Vec<_>>().join(", ")
                                        )));
                                    }
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    };
    lines_of(&f.policy, "policy", &mut out);
    for ap in &f.agent_policies {
        let scope = format!("policy for {}", ap.agent);
        if !agent_ok(&ap.agent) {
            out.push((
                ap.line,
                format!(
                    "{scope}: agent `{}` is not declared{}",
                    ap.agent,
                    crate::check::near(&ap.agent, f.agents.iter().map(|x| x.name.as_str()))
                ),
            ));
        }
        for (patterns, line) in ap.allow.iter().chain(&ap.deny) {
            for p in patterns {
                if !known_tool(p) {
                    out.push((
                        *line,
                        format!(
                            "{scope}: `{p}` matches no declared tool (write `set.tool` or `set.*`)"
                        ),
                    ));
                }
            }
        }
        for (h, line) in &ap.gates {
            if let Hook::Gate(p, _, _) = h {
                if !known_tool(p) {
                    out.push((
                        *line,
                        format!(
                            "{scope}: `{p}` matches no declared tool (write `set.tool` or `set.*`)"
                        ),
                    ));
                }
            }
        }
        lines_of(&ap.lines, &scope, &mut out);
    }
    for r in &f.autonomy_rules {
        if let Some(a) = &r.agent {
            if !agent_ok(a) {
                out.push((
                    r.line,
                    format!("policy for {a}: agent `{a}` is not declared"),
                ));
            }
        }
    }
    out
}

/// A task is offered, on some agent that may do it, a tool the agent's
/// policy denies: the words for the refusal.
pub fn offered_denied(task: &str, workflow: &str, tool: &str, agent: &str, why: &str) -> String {
    format!(
        "task `{task}` of `{workflow}` is offered `{tool}`, and agent `{agent}` may perform it: {why}. Take `{tool}` out of the task's tools, give the task another agent (`by:`), or change the policy"
    )
}
