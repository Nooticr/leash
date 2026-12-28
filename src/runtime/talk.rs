//! The conversation that the steps of a workflow share (`crate::talk`): which
//! one it is, and what each step says in it.

use super::*;
use crate::ast::{AskStep, Made, Talks, Task};
use crate::memory::Mop;

/// The place, among the writes of a step, of what it says in a conversation:
/// past those of what it `remembers` and of what it learns.
const SAID: u32 = 9000;

/// What somebody said to the agent.
fn heard(text: &str) -> Value {
    json!({"user": text, "assistant": ""})
}

/// What the program said, in the agent's place.
fn told(text: &str) -> Value {
    json!({"user": "", "assistant": text})
}

/// One stretch of a task that changed hands, in a conversation: the words of a
/// person are what the agents hear, those of an agent what they say. `first`:
/// whose task it is; `names`: whether each turn says who spoke.
fn said_on_the_floor(turns: &mut Vec<Value>, l: &crate::desks::Leg, (first, names): (&str, bool)) {
    let words = l.why.trim();
    if words.is_empty() {
        return;
    }
    if l.person {
        let mut turn = heard(words);
        if names {
            turn["from"] = json!(l.who.as_deref().unwrap_or(&l.by));
        }
        turns.push(turn);
        return;
    }
    // Without names, another agent's words say whose they are.
    let said = match names || l.by == first {
        true => words.to_string(),
        false => format!("({}) {words}", l.by),
    };
    let mut turn = match turns.pop() {
        Some(t) if t["assistant"] == "" => t,
        before => {
            turns.extend(before);
            heard("")
        }
    };
    turn["assistant"] = json!(said);
    if names {
        turn["by"] = json!(l.by);
    }
    turns.push(turn);
}

impl<'a, 'h> Runtime<'a, 'h> {
    /// The first step of a workflow that shares a conversation: its key,
    /// decided once. One that says what it is of has that; one that says
    /// nothing goes on in that of the workflow that called it, where it is
    /// kept by the same session, and is the run's own otherwise.
    pub(super) fn joins(&mut self, u: &'a Made, addr: &str, path: &str, idx: &str) -> R<()> {
        let a = format!("{addr}.{}{idx}", u.num);
        let p = format!("{path}/{}{idx}", u.name);
        let kind = u.what.event();
        let Some(Expr::Lit(Value::String(session))) = u.args.first() else {
            unreachable!("written in with its session")
        };
        let forks = self
            .journal
            .with(|j| j.of_kind("run.forked").count() as u32);
        let key = match self.journal.recorded(&a, kind, forks) {
            Some(e) => e["data"]["value"].as_str().unwrap_or("").to_string(),
            None => {
                self.stop_here()?;
                let shown = crate::talk::shown(u).unwrap_or_default();
                let of_caller = self.talks.last().cloned().flatten();
                let of_caller = of_caller.filter(|(s, _)| s == session).map(|(_, k)| k);
                let mut d = json!({"session": session});
                let key = match (u.args.get(1), of_caller) {
                    (Some(key), _) => {
                        let v = self.ev(key)?;
                        crate::memory::key_of(&v)
                            .map_err(|m| Stop::Failed(format!("{shown}: {m}")))?
                    }
                    (None, Some(key)) => key,
                    (None, None) => {
                        let own = match (self.run_id.as_str(), addr) {
                            ("", "1") => "run".to_string(),
                            (id, "1") => id.to_string(),
                            (id, _) => format!("{id}:{addr}"),
                        };
                        self.goes_on_from(session, &own, &a, forks, &shown)?;
                        d["own"] = json!(true);
                        own
                    }
                };
                d["value"] = json!(key);
                self.emit(&a, &p, kind, forks, d);
                key
            }
        };
        self.talk = Some((session.clone(), key.clone()));
        self.bind(&u.name, Value::from(key));
        Ok(())
    }

    /// A run forked from another has a conversation of its own, which begins
    /// with what had been said where it was forked.
    fn goes_on_from(&mut self, session: &str, own: &str, a: &str, n: u32, shown: &str) -> R<()> {
        let kind = crate::ast::Making::Talk.event();
        let was = (0..n).rev().find_map(|k| self.journal.recorded(a, kind, k));
        let Some(was) = was.map(|e| e["data"]["value"].clone()) else {
            return Ok(());
        };
        let said = self.journal.with(|j| {
            let of = |e: &&Value| {
                e["data"]["memory"] == session
                    && e["data"]["key"] == was
                    && e["data"]["value"]["turns"].is_array()
            };
            let version = |e: &&Value| e["data"]["version"].as_u64().unwrap_or(0);
            let last = j.of_kind("memory.written").filter(of).max_by_key(version);
            last.map(|e| e["data"]["value"].clone())
        });
        let Some(value) = said else { return Ok(()) };
        let put = Mop::Put {
            was: false,
            memory: session.to_string(),
            key: own.to_string(),
            value,
            expect: 0,
            run: self.run_id.clone(),
        };
        let id = format!("{}:{a}#conversation", self.run_id);
        self.memorized(&id, put, shown).map(|_| ())
    }

    /// These turns come after what the conversation holds by now, whoever
    /// else speaks in it meanwhile. Once: a run played again has said them.
    /// They are made with what was said last on the agent's side: what it
    /// has just said, and the program says or shows again, is not said twice.
    fn adds(&mut self, a: &str, p: &str, turns: impl Fn(&str) -> Vec<Value>) -> R<()> {
        let Some((session, key)) = self.talk.clone() else {
            return Ok(());
        };
        let file = self.file;
        let Some(s) = file.session(&session) else {
            return Ok(());
        };
        let slot = format!("{session}\u{0}{key}");
        if let Some(e) = self.journal.recorded(a, "memory.written", SAID) {
            let version = e["data"]["version"].as_u64().unwrap_or(0);
            let value = e["data"]["value"].clone();
            if value["turns"].is_array() {
                self.seen_since(slot, version, value);
            }
            return Ok(());
        }
        let shown = format!("the conversation `{session}`");
        let id = format!("{}:{a}#said", self.run_id);
        let get = Mop::Get {
            memory: session.clone(),
            key: key.clone(),
        };
        let mut tries = 0;
        let (version, value, said) = loop {
            let got = self.memorized("", get.clone(), &shown)?;
            let version = got["version"].as_u64().unwrap_or(0);
            let stored = self.or_blank(got["value"].clone(), &session, &key);
            let last = stored["turns"].as_array().and_then(|t| t.last());
            let more = turns(
                last.and_then(|t| t["assistant"].as_str())
                    .unwrap_or("")
                    .trim(),
            );
            let said = more.len();
            if said == 0 {
                break (version, stored, 0);
            }
            let value = super::kept::and_said(s, &stored, more);
            let put = Mop::Put {
                was: false,
                memory: session.clone(),
                key: key.clone(),
                value: value.clone(),
                expect: version,
                run: self.run_id.clone(),
            };
            match self.memorized(&id, put, &shown) {
                Ok(r) if r["version"].as_u64() == Some(version + 1) => {
                    break (version + 1, value, said)
                }
                // Said already, before this process died.
                Ok(_) => break (version, stored, said),
                Err(e) => {
                    let after = self.memorized("", get.clone(), &shown)?;
                    // Another step spoke in between: once more, after it.
                    if after["version"].as_u64() == Some(version) || tries >= 100 {
                        return Err(e);
                    }
                    tries += 1;
                    std::thread::sleep(std::time::Duration::from_millis(tries.min(20)));
                }
            }
        };
        let mut d = json!({"memory": session, "key": key, "kind": "session", "said": said,
            "value": value, "version": version});
        if said == 0 {
            d["already"] = json!(true);
        }
        self.emit(a, p, "memory.written", SAID, d);
        self.seen_since(slot, version, value);
        Ok(())
    }

    /// What this run knows of a subject is never set back by a branch that
    /// read it before another wrote.
    fn seen_since(&self, slot: String, version: u64, value: Value) {
        let mut seen = self.kept_seen.lock().unwrap();
        if seen.get(&slot).is_none_or(|(v, _)| *v < version) {
            seen.insert(slot, (version, value));
        }
    }

    fn names_who(&self) -> bool {
        let of = |(s, _): &(String, String)| self.file.session(s).is_some_and(|s| s.names);
        self.talk.as_ref().is_some_and(of)
    }

    /// What a task was asked, and what its agent answered.
    pub(super) fn said_by_task(&mut self, t: &'a Task, a: &str, p: &str) -> R<()> {
        if matches!(t.talks, Talks::No | Talks::Reads) || self.talk.is_none() {
            return Ok(());
        }
        // One that was left out, or skipped, answered nothing.
        let Some(done) = self.journal.done_event(a) else {
            return Ok(());
        };
        if done["data"]["output"].is_null() {
            return Ok(());
        }
        let asked = self.journal.with(|j| {
            let asked = |e: &Value| e["data"]["goal"].as_str().map(String::from);
            j.at(a)
                .rev()
                .filter(|e| e["kind"] == "task.started")
                .find_map(asked)
        });
        let mut asked = match (asked, &t.talks) {
            (Some(asked), _) => asked,
            // One candidate was left, and no pick was asked.
            (None, Talks::Picks(_)) => self.text_of(&t.goal, "the goal").unwrap_or_default(),
            (None, _) => String::new(),
        };
        let mut answer = done["data"]["output"].clone();
        if let Talks::Picks(list) = &t.talks {
            // What the candidates were asked, and the one that was kept.
            let ends = [t.goal.first(), t.goal.last()].map(|part| match part {
                Some(crate::ast::Part::Lit(text)) => text.as_str(),
                _ => "",
            });
            let own = asked.strip_prefix(ends[0]);
            let own = own.and_then(|g| g.strip_suffix(ends[1])).map(String::from);
            asked = own.unwrap_or(asked);
            let n = answer.as_u64().unwrap_or(0) as usize;
            let all = self.eval(&Expr::Var(list.clone())).unwrap_or(Value::Null);
            answer = all[n.saturating_sub(1)].clone();
        }
        // What was said in the task itself, where it changed hands: to the
        // people who had the floor, and by them.
        let mut turns = vec![heard(asked.trim())];
        if let Some(h) = &t.hands {
            let names = self.names_who();
            let of = |j: &mut Journal| crate::desks::legs(j.at(a), h.leader.is_some());
            let first = done["data"]["by"].as_str().unwrap_or("");
            for l in self.journal.with(of) {
                said_on_the_floor(&mut turns, &l, (first, names));
            }
        }
        let answer = expr::text(&answer);
        match turns.last_mut() {
            Some(t) if t["assistant"] == "" => t["assistant"] = json!(answer),
            _ => turns.push(told(&answer)),
        }
        let mut turn = turns.pop().unwrap_or(Value::Null);
        let calls = |(s, _): &(String, String)| self.file.session(s).is_some_and(|s| s.calls);
        if self.talk.as_ref().is_some_and(calls) {
            let made = self.journal.with(|j| crate::work::calls(j, a));
            if let Some(made) = made.filter(|m| !m.is_empty()) {
                turn["calls"] = json!(made);
            }
        }
        if let (true, Some(by)) = (self.names_who(), done["data"]["by"].as_str()) {
            turn["by"] = json!(by);
        }
        turns.push(turn);
        self.adds(a, p, |_| turns.clone())
    }

    /// `say "..."`: what the program says to whoever it speaks with.
    pub(super) fn said_by_step(&mut self, a: &str, p: &str, kind: &str) -> R<()> {
        let said = self.journal.recorded(a, kind, 0);
        let said = said.map(|e| e["data"]["text"].as_str().unwrap_or("").to_string());
        match said.filter(|s| !s.trim().is_empty()) {
            Some(text) => self.adds(a, p, |last| match last == text.trim() {
                true => vec![],
                false => vec![told(&text)],
            }),
            None => Ok(()),
        }
    }

    /// A question that was put to a person, and what they answered.
    pub(super) fn said_by_person(
        &mut self,
        s: &'a AskStep,
        a: &str,
        p: &str,
        show: &Value,
        ans: &Value,
    ) -> R<()> {
        if !s.talks || self.talk.is_none() {
            return Ok(());
        }
        let shown = match show.is_null() {
            true => String::new(),
            false => expr::text(show),
        };
        let label = s.label.as_deref().unwrap_or("").trim();
        let why = crate::journal::why_not(ans);
        let answer = match ans["answer"].as_str() {
            Some("approve") => "Approved.".to_string(),
            Some("reject") => {
                let no = match s.out_type == Type::Approval {
                    true => "Rejected",
                    false => "Declined",
                };
                why.map_or_else(|| format!("{no}."), |why| format!("{no}: {why}"))
            }
            _ => expr::text(&ans["value"]),
        };
        let mut turn = heard(&answer);
        if self.names_who() {
            turn["from"] = json!(crate::people::Person::of(ans).name());
        }
        self.adds(a, p, |last| {
            let shown = Some(shown.trim()).filter(|t| *t != last);
            let asked = [label, shown.unwrap_or("")];
            let asked: Vec<&str> = asked.into_iter().filter(|t| !t.is_empty()).collect();
            let asked = Some(asked.join("\n\n")).filter(|t| !t.is_empty());
            let mut turns: Vec<Value> = asked.iter().map(|t| told(t)).collect();
            turns.push(turn.clone());
            turns
        })
    }
}
