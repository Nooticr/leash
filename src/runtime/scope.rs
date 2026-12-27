//! What the engine does, while a run is played, for the policy of one agent,
//! the limits over a window of time or a key, and the people who say yes
//! (SPEC §8). The rules themselves, and what needs no run, are in
//! `policy_scope.rs`.
//!
//! Every decision here is written on the journal before it is acted on, and
//! read back from it when the run is played again: a moment is read from
//! the clock once (`clock.read`, `limit.window`), a counter on the board is
//! read once (`limit.window`), and a person's answer is the journal's
//! (`ask.answered`). A run played again reads none of them live.

use super::turnstile::{look_again, Pass};
use super::*;
use crate::people::{Person, Told};
use crate::policy_scope as ps;

/// What a limit has counted, in words.
fn so_much(c: &Counted, n: i64) -> String {
    match &c.what {
        Counting::Total(_, _, money) => ps::amount(n, money),
        Counting::Money(cur, _) => format!("{} {cur}", crate::costs::amount(n)),
        _ => n.to_string(),
    }
}

impl<'a, 'h> Runtime<'a, 'h> {
    /// Whether a gate of the policy that speaks of this tool reads the clock.
    pub(super) fn reads_clock(&self, full: &str, agent: Option<&str>) -> bool {
        let file: &'a File = self.file;
        let speaks = |h: &Hook| match h {
            Hook::Gate(pattern, e, _) => tool_matches(pattern, full) && !ps::hours_in(e).is_empty(),
            _ => false,
        };
        file.policy_gates.iter().any(speaks)
            || agent.is_some_and(|who| {
                ps::policies_for(file, who)
                    .iter()
                    .any(|ap| ap.gates.iter().any(|(h, _)| speaks(h)))
            })
    }

    /// The moment the gates weigh this call at, read from the clock once and
    /// written on the journal: a call weighed again reads it from there.
    pub(super) fn stamp(&mut self, a: &str, p: &str, key: &str, full: &str, agent: Option<&str>) {
        self.call_at = None;
        if !self.reads_clock(full, agent) {
            return;
        }
        let n = key_of(&[key, "clock"]);
        let at = match self.journal.recorded(a, "clock.read", n) {
            Some(ev) => ev["data"]["at"].as_u64().unwrap_or_else(|| self.clock()),
            None => {
                let at = self.clock();
                self.emit(a, p, "clock.read", n, json!({"at": at, "key": key}));
                at
            }
        };
        self.call_at = Some(at);
    }

    /// The gates over a call, the program's and the agent's: the first that
    /// does not hold says why.
    pub(super) fn gate_for(&mut self, full: &str, agent: Option<&str>) -> Option<String> {
        // A gate may be about the team's figures: those of this moment.
        self.refresh_figures();
        let held = self.hooks.len();
        let mut all: Vec<&'a Hook> = self.hooks.clone();
        let file: &'a File = self.file;
        if let Some(who) = agent {
            for ap in ps::policies_for(file, who) {
                all.extend(ap.gates.iter().map(|(h, _)| h));
            }
        }
        for (i, h) in all.into_iter().enumerate() {
            if let Hook::Gate(pattern, cond, src) = h {
                if !tool_matches(pattern, full) {
                    continue;
                }
                let at = self.call_at.unwrap_or_else(|| self.clock());
                for name in ps::hours_in(cond) {
                    let open = ps::open_at(&name, at).unwrap_or(false);
                    self.globals.insert(name, Value::Bool(open));
                }
                // Of a workflow around this one, it reads that one's names.
                let of = Some(i).filter(|i| *i < held);
                if !matches!(
                    self.in_names_of(of, |me| me.eval(cond)),
                    Ok(Value::Bool(true))
                ) {
                    return Some(src.clone());
                }
            }
        }
        None
    }

    /// What an agent's `allow tools` and `deny tools` say of this call, put
    /// on the journal as `policy.applied`; the refusal if it is refused.
    pub(super) fn agent_weigh(
        &mut self,
        a: &str,
        p: &str,
        key: &str,
        full: &str,
        agent: &str,
    ) -> Result<(), String> {
        let file: &'a File = self.file;
        if ps::policies_for(file, agent).is_empty() {
            return Ok(());
        }
        let n = key_of(&[key, "policy"]);
        // A call weighed before is held to what was written then.
        let before = self.journal.recorded(a, "policy.applied", n);
        let denied = match &before {
            Some(ev) => (ev["data"]["level"] == "never")
                .then(|| ev["data"]["rule"].as_str().unwrap_or("").to_string()),
            None => ps::denied(file, agent, full),
        };
        let needs = ps::needs(file, Some(agent), full);
        let asks = needs.iter().any(|x| !x.tag.is_empty());
        let (level, rule) = match (&denied, asks) {
            (Some(why), _) => ("never".to_string(), why.clone()),
            (None, true) => (
                format!(
                    "ask {}",
                    needs
                        .iter()
                        .filter(|x| !x.tag.is_empty())
                        .flat_map(|x| x.roles.clone())
                        .collect::<Vec<_>>()
                        .join("+")
                ),
                "approve".to_string(),
            ),
            (None, false) => ("auto".to_string(), "allowed".to_string()),
        };
        self.emit(
            a,
            p,
            "policy.applied",
            n,
            json!({"agent": agent, "tool": full, "level": level, "rule": rule, "key": key}),
        );
        match denied {
            Some(why) => {
                self.emit(
                    a,
                    p,
                    "gate.blocked",
                    key_of(&[key, "policy.denied"]),
                    json!({"tool": full, "require": why, "agent": agent}),
                );
                Err(why)
            }
            None => Ok(()),
        }
    }

    /// What the run's journal says a limit has counted, for the calls of
    /// this run alone.
    pub(super) fn run_used(&self, c: &Counted, full: &str, key: &str, args: &Value) -> i64 {
        let file: &'a File = self.file;
        let want = ps::subject(file, c, args);
        self.journal.with(|j| {
            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
            let mut sum = 0i64;
            for e in j.of_kind("tool.called") {
                if !e["data"]["by"].is_null() {
                    continue;
                }
                let e = &crate::journal::as_it_was(e);
                let tool = e["data"]["tool"].as_str().unwrap_or("");
                if tool.is_empty() || !c.counts(tool, &e["data"]["args"]) {
                    continue;
                }
                let Some(k) = e["data"]["key"].as_str().filter(|k| *k != key) else {
                    continue;
                };
                if c.agent.is_some()
                    && !e["data"]["agent"]
                        .as_str()
                        .is_some_and(|by| ps::covers(file, &c.agent, by))
                {
                    continue;
                }
                if c.key.is_some() && ps::subject(file, c, &e["data"]["args"]) != want {
                    continue;
                }
                if seen.insert(k.to_string()) {
                    sum += c.adds(&e["data"]["args"]);
                }
            }
            let _ = full;
            sum
        })
    }

    /// What a limit says in words, for a refusal: `3 call(s) to mail.send
    /// per day for each customer(to)`.
    fn limit_said(c: &Counted) -> String {
        let most = match &c.what {
            Counting::Money(..) => c.what.said(),
            Counting::Total(_, _, money) => {
                format!("{} {}", ps::amount(c.most, money), c.what.said())
            }
            _ => format!("{} {}", c.most, c.what.said()),
        };
        format!(
            "{most} per {}{}{}",
            c.window
                .as_ref()
                .map(|w| w.word())
                .unwrap_or_else(|| "run".into()),
            c.key
                .as_ref()
                .map(|(n, _, s)| format!(" for each {n}({s})"))
                .unwrap_or_default(),
            c.agent
                .as_ref()
                .map(|a| format!(" by {a}"))
                .unwrap_or_default()
        )
    }

    /// The limits over the calls of one run that name an agent or a key,
    /// read from the journal: whether this call would pass one.
    pub(super) fn counted_over_run(
        &self,
        full: &str,
        key: &str,
        args: &Value,
        agent: Option<&str>,
    ) -> Option<String> {
        let file: &'a File = self.file;
        for c in ps::counted_for(file, agent) {
            if c.window.is_some() || !c.counts(full, args) {
                continue;
            }
            let used = self.run_used(c, full, key, args);
            if used + c.adds(args) > c.most {
                return Some(format!(
                    "the policy allows {}: {} so far, and this call would make {}",
                    Self::limit_said(c),
                    so_much(c, used),
                    so_much(c, used + c.adds(args))
                ));
            }
        }
        None
    }

    /// Every limit on calls that holds here, the plain ones first: whether
    /// this call would pass them, and, if it does, counted among those over
    /// a window. `Some(why)`: refused.
    pub(super) fn limits_say(
        &mut self,
        a: &str,
        p: &str,
        key: &str,
        full: &str,
        args: &Value,
        agent: Option<&str>,
    ) -> R<Option<String>> {
        if let Some(why) =
            ps::uncapped(self.file, full, args, agent).or_else(|| self.over_calls(full, key, args))
        {
            return Ok(Some(why));
        }
        if let Some(why) = self.counted_over_run(full, key, args, agent) {
            return Ok(Some(why));
        }
        loop {
            match self.window_take(a, p, key, full, args, agent) {
                Pass::Go => return Ok(None),
                Pass::No(why) => return Ok(Some(why)),
                Pass::At(line, until, given) => {
                    self.wait_for_room(a, p, key, agent, (line, until, given))?
                }
            }
        }
    }

    /// The limits over a window: counted on the board, this call among them
    /// once (by its key), the moment and the count written on the journal
    /// (`limit.window`) and read back from it. `Some(why)`: refused.
    pub(super) fn window_take(
        &mut self,
        a: &str,
        p: &str,
        key: &str,
        full: &str,
        args: &Value,
        agent: Option<&str>,
    ) -> Pass {
        let file: &'a File = self.file;
        // What has been decided already is read back; the rest is counted
        // together, in one transaction, so a call that one limit refuses is
        // counted by none.
        let mut todo: Vec<(&'a Counted, String, u32, &'a Window)> = vec![];
        for c in ps::counted_for(file, agent) {
            let Some(w) = &c.window else { continue };
            if !c.counts(full, args) {
                continue;
            }
            let id = c.id();
            let n = key_of(&[key, "limit.window", &id]);
            if let Some(ev) = self.journal.recorded(a, "limit.window", n) {
                if ev["data"]["ok"] == true {
                    continue;
                }
                return Pass::No(ev["data"]["why"].as_str().unwrap_or("").to_string());
            }
            todo.push((c, id, n, w));
        }
        if todo.is_empty() {
            return Pass::Go;
        }
        let at = self.clock();
        let items: Vec<ps::Item> = todo
            .iter()
            .map(|(c, id, _, w)| ps::Item {
                id: id.clone(),
                start: w.bounds(at).0,
                subject: ps::subject(file, c, args),
                add: c.adds(args),
                most: c.most,
                now: w.sliding().map(|_| at),
                waits: self.behind(c.wait, w),
            })
            .collect();
        let counted: Result<Vec<ps::Taken>, String> = match &self.board {
            Some(b) => ps::take_all(&**b, &items, key, true),
            None => {
                // No board to count on: this run's own record.
                Ok(items
                    .iter()
                    .map(|it| {
                        let used = self.journal.with(|j| {
                            let mut seen = std::collections::HashSet::new();
                            j.of_kind("limit.window")
                                .filter(|e| e["data"]["limit"] == it.id.as_str())
                                .filter(|e| {
                                    let inside = match it.now {
                                        // Sliding: each call by its own moment.
                                        Some(now) => {
                                            ps::within(e["data"]["now"].as_u64(), it.start, now)
                                        }
                                        None => e["data"]["start"] == it.start,
                                    };
                                    e["data"]["ok"] == true && inside
                                })
                                .filter(|e| e["data"]["subject"] == it.subject.as_str())
                                .filter(|e| e["data"]["key"].as_str().is_some_and(|k| k != key))
                                .filter(|e| {
                                    seen.insert(e["data"]["key"].as_str().unwrap_or("").to_string())
                                })
                                .map(|e| e["data"]["adds"].as_i64().unwrap_or(0))
                                .sum::<i64>()
                        });
                        ps::Taken {
                            ok: used + it.add <= it.most,
                            used,
                            ..ps::Taken::default()
                        }
                    })
                    .collect())
            }
        };
        if matches!(&counted, Ok(all) if all.iter().all(|t| t.ok)) {
            self.counted_late(&items, key, at);
        }
        // To the second where the window is one of seconds.
        let fine = todo.iter().any(|(.., w)| w.length() < 60_000);
        let how = if fine {
            "%Y-%m-%d %H:%M:%S UTC"
        } else {
            "%Y-%m-%d %H:%M UTC"
        };
        let said = |ms: u64| {
            chrono::DateTime::from_timestamp_millis(ms as i64)
                .map(|t| t.format(how).to_string())
                .unwrap_or_default()
        };
        // Room is waited for when nothing refuses it for good: nothing is
        // counted, and nothing decided, until it is there.
        let mut later = Pass::Go;
        if let Ok(all) = &counted {
            for (i, (c, _, _, w)) in todo.iter().enumerate() {
                let Some(t) = all.get(i).filter(|t| !t.ok) else {
                    continue;
                };
                later = later.and(match c.wait && items[i].add <= c.most {
                    true => Pass::At(
                        c.said(),
                        match w.sliding() {
                            Some(len) => t.room.unwrap_or(at + look_again(len)),
                            None => w.bounds(at).1,
                        },
                        t.given,
                    ),
                    false => Pass::No(String::new()),
                });
            }
        }
        if matches!(later, Pass::At(..)) {
            return later;
        }
        let mut refused: Option<String> = None;
        for (i, (c, id, n, w)) in todo.iter().enumerate() {
            let it = &items[i];
            let (ok, used, problem) = match &counted {
                Ok(all) => match all.get(i) {
                    Some(t) => (t.ok, t.used, None),
                    None => (false, 0, Some("the board did not answer".to_string())),
                },
                Err(m) => (false, 0, Some(m.clone())),
            };
            let end = w.bounds(at).1;
            let so_much = |n: i64| so_much(c, n);
            let why = match problem {
                Some(m) => format!(
                    "the policy allows {}, and this call could not be counted ({m}): it is refused rather than let through uncounted",
                    Self::limit_said(c)
                ),
                None if w.sliding().is_some() => format!(
                    "the policy allows {}: {} since {}, and this call would make {}",
                    Self::limit_said(c),
                    so_much(used),
                    said(it.start),
                    so_much(used + it.add),
                ),
                None => format!(
                    "the policy allows {}: {} so far, and this call would make {} (the window began {}, and ends {})",
                    Self::limit_said(c),
                    so_much(used),
                    so_much(used + it.add),
                    said(it.start),
                    said(end)
                ),
            };
            let mut data = json!({"limit": id, "line": c.said(), "subject": it.subject, "start": it.start, "ends": end,
                "now": at, "used": used, "adds": it.add, "most": c.most, "ok": ok, "key": key});
            if !ok {
                data["why"] = json!(why);
            }
            self.emit(a, p, "limit.window", *n, data);
            if !ok && refused.is_none() {
                refused = Some(why);
            }
        }
        refused.map_or(Pass::Go, Pass::No)
    }

    /// A call counted at `at`, and let go only now that the board has
    /// answered: where that took long for the window, it is counted anew at
    /// the moment it goes.
    fn counted_late(&self, items: &[ps::Item], key: &str, mut at: u64) {
        let Some(b) = self.board.as_ref().filter(|_| !self.no_sleep) else {
            return;
        };
        let sliding = items.iter().filter_map(|it| Some(it.now? + 1 - it.start));
        let Some(len) = sliding.min() else { return };
        for _ in 0..3 {
            let now = self.clock();
            if now.saturating_sub(at) <= ps::lag(len) {
                return;
            }
            at = now;
            if ps::went_at(&**b, items, key, now).is_err() {
                return;
            }
        }
    }

    /// The limits that count an agent's model turns and money, looked at
    /// before each turn: over a run (from the journal), and over a window
    /// (on the board: a turn is counted as it is taken, money once it has
    /// been paid for). `Some(why)`: no turn is taken.
    pub(super) fn agent_turn_over(
        &mut self,
        a: &str,
        p: &str,
        agent: &str,
        turn_key: &str,
    ) -> Pass {
        let file: &'a File = self.file;
        for c in ps::counted_for(file, Some(agent)) {
            if !matches!(c.what, Counting::Turns | Counting::Money(..)) {
                continue;
            }
            // Only the limits that speak of an agent are looked at here: the
            // program's own turns and money have their own place.
            if c.agent.is_none() && c.window.is_none() {
                continue;
            }
            let id = c.id();
            match &c.window {
                None => {
                    let (turns, micros) = self.journal.with(|j| {
                        let (mut t, mut m) = (0i64, 0i64);
                        let asked = |e: &&Value| e["data"]["replayed"] != true;
                        for e in j.of_kind("agent.turn").filter(asked) {
                            if !e["data"]["agent"]
                                .as_str()
                                .is_some_and(|by| ps::covers(file, &c.agent, by))
                            {
                                continue;
                            }
                            t += 1;
                            if let Counting::Money(cur, _) = &c.what {
                                if e["data"]["money"]["currency"] == cur.as_str() {
                                    m += e["data"]["money"]["micros"].as_i64().unwrap_or(0);
                                }
                            }
                        }
                        (t, m)
                    });
                    let (used, over) = match &c.what {
                        Counting::Turns => (turns, turns >= c.most),
                        _ => (micros, micros >= c.most),
                    };
                    if over {
                        let _ = used;
                        return Pass::No(format!("the policy allows {}", Self::limit_said(c)));
                    }
                }
                Some(w) => {
                    let n = key_of(&[turn_key, "limit.window", &id]);
                    if let Some(ev) = self.journal.recorded(a, "limit.window", n) {
                        if ev["data"]["ok"] != true {
                            return Pass::No(ev["data"]["why"].as_str().unwrap_or("").to_string());
                        }
                        continue;
                    }
                    let at = self.clock();
                    let (start, end) = w.bounds(at);
                    let counted = match (&self.board, &c.what) {
                        (Some(b), Counting::Turns) => ps::take(
                            &**b,
                            &id,
                            w,
                            at,
                            "",
                            turn_key,
                            1,
                            c.most,
                            true,
                            self.behind(c.wait, w),
                        )
                        .map(|t| {
                            if t.ok && w.sliding().is_some() {
                                let it = ps::Item {
                                    id: id.clone(),
                                    start,
                                    subject: String::new(),
                                    add: 1,
                                    most: c.most,
                                    now: Some(at),
                                    waits: self.behind(c.wait, w),
                                };
                                self.counted_late(&[it], turn_key, at);
                            }
                            (t.ok, t.used, t.room, t.given)
                        }),
                        (Some(b), _) => {
                            let used = ps::used(&**b, &id, w, at, "");
                            Ok((used < c.most, used, None, false))
                        }
                        (None, _) => Ok((true, 0, None, false)),
                    };
                    if let (true, Ok((false, _, room, given))) = (c.wait && c.most > 0, &counted) {
                        let until = match w.sliding() {
                            Some(len) => room.unwrap_or(at + look_again(len)),
                            None => end,
                        };
                        return Pass::At(c.said(), until, *given);
                    }
                    let (ok, used, problem) = match counted {
                        Ok((ok, used, ..)) => (ok, used, None),
                        Err(m) => (false, 0, Some(m)),
                    };
                    let why = match problem {
                        Some(m) => format!(
                            "the policy allows {}, and it could not be counted ({m})",
                            Self::limit_said(c)
                        ),
                        None => {
                            let used = so_much(c, used);
                            format!(
                                "the policy allows {}: {used} so far in this window",
                                Self::limit_said(c)
                            )
                        }
                    };
                    let mut data = json!({"limit": id, "line": c.said(), "subject": "", "start": start, "ends": end,
                        "now": at, "used": used, "adds": 1, "most": c.most, "ok": ok, "key": turn_key});
                    if !ok {
                        data["why"] = json!(why);
                    }
                    self.emit(a, p, "limit.window", n, data);
                    if !ok {
                        return Pass::No(why);
                    }
                }
            }
        }
        Pass::Go
    }

    /// What a model turn cost, added to the windows of the limits on money
    /// that hold for the agent, once.
    pub(super) fn account_windows(&self, agent: &str, turn: &str, cost: &Value) {
        let file: &'a File = self.file;
        let (Some(currency), Some(micros), Some(board)) = (
            cost["currency"].as_str(),
            cost["micros"].as_i64(),
            self.board.as_ref(),
        ) else {
            return;
        };
        for c in ps::counted_for(file, Some(agent)) {
            let (Counting::Money(cur, _), Some(w)) = (&c.what, &c.window) else {
                continue;
            };
            if cur != currency {
                continue;
            }
            let _ = ps::take(
                &**board,
                &c.id(),
                w,
                self.clock(),
                "",
                &format!("{}:{turn}", self.run_id),
                micros,
                0,
                false,
                None,
            );
        }
    }

    /// The questions about the other calls of the same turn, put beside the
    /// one just put: a person who looks sees all an agent wants to do, and
    /// the run goes on once, when each is answered. Only where a no ends
    /// nothing (`refused skip`): then each is sure to matter, whatever is
    /// answered to the others. A call that anything else may hold back is
    /// asked about in its turn, as ever. Answers which of them, by their
    /// place, have their yes already: they go out while the others wait.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn ask_ahead(
        &mut self,
        t: &Task,
        agent: &AgentDecl,
        a: &str,
        p: &str,
        calls: &[crate::host::ToolCall],
        after: usize,
        asked: &HashMap<String, u32>,
        attempt: u32,
        offered: &[String],
    ) -> Vec<usize> {
        let mut allowed = vec![];
        let file: &'a File = self.file;
        let who = Some(agent.name.as_str());
        for (i, call) in calls.iter().enumerate().skip(after + 1) {
            let Some(full) = file.full_tool(&call.name) else {
                continue;
            };
            let Some(c) = file.contract(&full) else {
                continue;
            };
            let same = format!("{full} {}", canonical(&call.args));
            let key = call_key(self.asks_as(a), a, &full, &call.args, 0);
            // One line of the policy asks, or its rules alone do.
            let mut needs = ps::needs(file, who, &full);
            let ruled = !crate::autonomy::rules_for_agent(file, &full, who).is_empty();
            let one = match &needs[..] {
                [n] => n.refused.is_some() && !n.queued && !ruled,
                [] => ruled,
                _ => false,
            };
            let plain = one
                && offered.contains(&call.name)
                && t.tools
                    .iter()
                    .any(|x| file.full_tool(x).as_ref() == Some(&full))
                // One done already is not asked about: it is not made again.
                && file.once_of(&full).flatten().is_none()
                && !(c.once
                    && self
                        .done_before(a, &full, &same, attempt)
                        .is_some())
                && !asked.contains_key(&same)
                && !calls[..i]
                    .iter()
                    .any(|b| b.name == call.name && b.args == call.args)
                && expr::conform_args(&call.args, c, file).is_ok()
                && ps::denied(file, &agent.name, &full).is_none()
                && ps::uncapped(file, &full, &call.args, who).is_none()
                && self.over_calls(&full, &key, &call.args).is_none()
                && !ps::counted_for(file, who)
                    .iter()
                    .any(|l| l.counts(&full, &call.args))
                && !self.reads_clock(&full, who)
                && self.gate_for(&full, who).is_none()
                && self.tool_out(&full).is_none()
                && crate::data_policy::Fence::new(file, who, self.host.live())
                    .call(file, who, &full, &call.args)
                    .is_ok();
            if !plain {
                continue;
            }
            let mut context = json!({"task": t.name});
            if let Some(src) = crate::made::shown(&full, &call.args) {
                context["show"] = json!(src);
            }
            if ruled {
                // What the rules say of it: a call they ask about, whose no
                // the agent hears. The others are weighed in their turn.
                let asks = |d: &Value| match d["level"].as_str().and_then(crate::ast::Level::parse)
                {
                    Some(crate::ast::Level::Ask(role))
                        if d["refused"].is_object() && d["queued"] != true =>
                    {
                        Some(role)
                    }
                    _ => None,
                };
                let d = self.rule_weighed(&key, &full, &call.args, who, t.line);
                let Some(role) = d.as_ref().and_then(asks) else {
                    continue;
                };
                let Some(d) = self.rule_decision(a, p, &key, &full, &call.args, who, t.line) else {
                    continue;
                };
                context = rule_asks(&d, context);
                needs = vec![rule_need(&d, role)];
            }
            // A no is told when its turn comes.
            let said = self.need_yes(a, p, &key, &full, &call.args, &context, "", &needs[0]);
            if matches!(said, Ok(None)) {
                allowed.push(i);
            }
        }
        allowed
    }

    /// Asks the people one `approve` line names, and waits for their yes:
    /// one question, or one for each of the people a `quorum` asks for. A
    /// yes from the person who began the run, where the line says `not
    /// starter`, and two yeses from one person, are not taken.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn need_yes(
        &mut self,
        a: &str,
        p: &str,
        key: &str,
        full: &str,
        args: &Value,
        context: &Value,
        note: &str,
        need: &ps::Need,
    ) -> Result<Option<String>, Held> {
        let short = &key[..8.min(key.len())];
        let base = if need.tag.is_empty() {
            format!("{a}!{short}")
        } else {
            format!("{a}!{short}~{}", need.tag)
        };
        let limit = need.timeout.as_deref().and_then(expr::duration_ms);
        let starter = self.journal.with(|j| j.starter());
        let duty = need.not_starter || need.people > 1;
        let mut said_yes: Vec<Value> = vec![];
        for seat in 1..=need.people {
            let id = if need.people > 1 {
                format!("{base}#{seat}")
            } else {
                base.clone()
            };
            let mut ctx = context.clone();
            ctx["tool"] = json!(full);
            ctx["args"] = args.clone();
            // A yes that will be signed for is a yes to this very call.
            if crate::ap2::covers(self.file, full) {
                ctx["call"] = json!(crate::ap2::call_digest(full, args));
            }
            ctx["timeout_ms"] = json!(limit);
            // `else admin after 4h`: who is asked as well, and when.
            if let Some((to, after)) = &need.backup {
                ctx["backup"] = json!({"to": to, "after": after});
            }
            // `refused skip`: a no is told to the agent, and its task goes on.
            if let Some(words) = &need.refused {
                ctx["refused"] = json!({"skip": words});
            }
            if duty {
                ctx["duty"] = json!({"group": base, "seat": seat, "of": need.people,
                    "not_starter": need.not_starter, "starter": starter});
            }
            let whose = match self.account_here(full) {
                // Which secret of the run says nothing to who is asked.
                Some(whose) if self.once_with(full).is_some() => {
                    ctx["account"] = json!(whose);
                    " with the key the run was given".into()
                }
                Some(whose) => {
                    ctx["account"] = json!(whose);
                    format!(" on the account of {whose}")
                }
                None => String::new(),
            };
            let mut message = format!(
                "Allow this call to {full}{whose}? {}{note}",
                expr::short(args, 300)
            );
            if need.people > 1 {
                message.push_str(&format!(
                    " (yes {seat} of {}: from {} different people)",
                    need.people, need.people
                ));
            }
            if need.not_starter {
                message.push_str(" (not the person who started the run)");
            }
            match &need.rule {
                Some(rule) => {
                    let far = crate::autonomy::how_far(self.file, rule, full, args, &need.roles);
                    let more = match &far {
                        Value::Null => "",
                        Value::String(_) => "; answer `approve always` for this run to let calls like it go alone for the rest of it",
                        _ => "; answer `approve always` to let calls like it go alone from now on",
                    };
                    message.push_str(&format!(" (rule `{rule}`{more})"));
                    if !far.is_null() {
                        ctx["always"] = far;
                    }
                }
                None if !need.tag.is_empty() => {
                    message.push_str(&format!(" (the policy for {})", need.tag))
                }
                None => {}
            }
            let asked = self.ask(
                &id,
                a,
                p,
                0,
                &need.roles,
                &message,
                &["approve", "reject"],
                ctx,
                need.timeout.as_deref(),
            );
            match asked {
                Ok(ans) if ans["answer"] == "approve" => {
                    let me = Person::of(&ans);
                    // The journal holds what was recorded; a yes that was
                    // not taken when it was given is not taken now.
                    if need.not_starter {
                        if let Err(why) = self.journal.with(|j| j.not_the_starter(&me)) {
                            return Err(Held::Shut(format!(
                                "the yes to its call to {full} came from `{}`: {why}",
                                me.name()
                            )));
                        }
                    }
                    if said_yes
                        .iter()
                        .any(|y| me.beside(&Person::of(y)) != Told::Another)
                    {
                        return Err(Held::Shut(format!(
                            "`{}` said yes twice to its call to {full}, as far as anyone can tell: the policy asks for different people",
                            me.name()
                        )));
                    }
                    said_yes.push(ans.clone());
                }
                Ok(ans) => {
                    if ans["by"] == "timeout" {
                        if let Some(why) = &need.skip {
                            return Ok(Some(why.clone()));
                        }
                    }
                    if ans["by"] != "timeout" {
                        self.heard();
                    }
                    let why = if ans["by"] == "timeout" {
                        format!("nobody answered in time about its call to {full}")
                    } else {
                        format!(
                            "a person refused its call to {full}{}",
                            said(crate::journal::why_not(&ans))
                        )
                    };
                    return Err(match &need.refused {
                        Some(words) => Held::Told(why, words.clone()),
                        None => Held::Refused(why),
                    });
                }
                Err(stop) => return Err(Held::Stop(stop)),
            }
        }
        Ok(None)
    }
}

/// `: too early`, after what was refused: the reason a person gave with it.
pub(super) fn said(why: Option<&str>) -> String {
    why.map(|w| format!(": {}", expr::one_line(w)))
        .unwrap_or_default()
}
