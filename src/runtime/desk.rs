//! A task that changes hands (`handoffs:`, `speakers:`), while it is played:
//! who has it, whom it may go to from here, and what each of them said. A
//! person who has the floor, or who gives it, is asked a question.

use super::*;
use crate::ast::{AskedOf, Hands};
use crate::desks;

/// A task that may change hands, as it stands before an attempt.
pub(super) struct Desk<'a> {
    pub hands: &'a Hands,
    /// The stretches that ended in other hands.
    pub legs: Vec<desks::Leg>,
    /// Whom it may go to from here.
    to: Vec<String>,
    left: u32,
    /// The one who has it was given the floor by who leads: it says its
    /// words, and hands nothing in.
    pub speaks: bool,
    /// It is a person's turn, and no agent's.
    pub person: Option<Asked<'a>>,
    /// What was said and called in the attempt that ended, for whoever has
    /// the task next.
    pub said: Vec<Value>,
}

/// Whose turn it is, where it is a person's.
#[derive(Clone, Copy)]
pub(super) struct Asked<'a> {
    role: &'a str,
    people: &'a [AskedOf],
    /// They say who speaks next.
    leads: bool,
}

/// To whom, and why.
pub(super) struct Over {
    pub to: String,
    pub why: String,
    /// Those it named beside, in the same turn, who have not been asked.
    pub waits: Vec<(String, String)>,
}

/// The conversation of an attempt, from where its own turns begin.
pub(super) struct Own {
    pub from: usize,
    /// The words of people it read, and before which message.
    pub heard: Vec<(usize, String)>,
}

impl<'a> Desk<'a> {
    /// The tool that hands it over, while there is somebody to hand it to.
    pub fn tool(&self, f: &File) -> Option<ToolSpec> {
        (!self.to.is_empty()).then(|| desks::spec(f, self.hands, &self.to, self.left))
    }

    /// A call of it, read.
    pub fn asked(&self, args: &Value) -> Result<Over, String> {
        let said = |k: &str| args[k].as_str().unwrap_or("").trim().to_string();
        let (to, why) = (said("to"), said("why"));
        let whom = || {
            let all: Vec<String> = self.to.iter().map(|n| format!("`{n}`")).collect();
            all.join(", ")
        };
        if !self.to.contains(&to) {
            return Err(match to.is_empty() {
                true => format!("`to` says who: one of {}", whom()),
                false => format!("`{to}` is nobody it can go to: `to` is one of {}", whom()),
            });
        }
        if why.is_empty() {
            return Err(format!(
                "`why` is what `{to}` reads of you: say it in a sentence or two"
            ));
        }
        Ok(Over {
            to,
            why,
            waits: vec![],
        })
    }

    /// Those who had the task before, and the tools that answered them.
    pub fn answered(&self) -> Vec<String> {
        let all = self.legs.iter().flat_map(|l| &l.said);
        let calls = all.flat_map(|s| &s.calls).filter(|c| !c.failed);
        calls.map(|c| c.tool.clone()).collect()
    }

    /// Puts what was said before `me` into the conversation: that of the
    /// first stretches as it was `summed` up, where it was.
    pub fn before(&self, me: &str, summed: Option<(usize, String)>, messages: &mut Vec<Msg>) {
        let last = self.to.is_empty();
        let now = match (self.hands.led, self.speaks) {
            (false, _) => desks::As::Next { last },
            (true, true) => desks::As::Speaker,
            (true, false) if self.hands.leader.is_some() => desks::As::Closer,
            (true, false) => desks::As::Leader { last },
        };
        let from = summed.as_ref().map_or(0, |(to, _)| *to);
        if let Some((_, said)) = summed {
            desks::say(messages, false, &said);
        }
        desks::before(messages, &self.legs[from..], me, now);
    }

    /// Whether what was called in a stretch of this agent's is read by `me`.
    pub fn shows(&self, by: &str, me: &str) -> bool {
        !self.hands.led || by == me
    }
}

impl<'a, 'h> Runtime<'a, 'h> {
    /// Who has the task now. `first`: who does it when it has not changed
    /// hands.
    pub(super) fn desk(
        &mut self,
        (t, h): (&'a Task, &'a Hands),
        first: &Arc<Bound>,
        a: &str,
    ) -> Result<(Desk<'a>, Arc<Bound>), String> {
        let legs = (self.journal).with(|j| desks::legs(j.at(a), h.leader.is_some()));
        let mut others: Vec<Arc<Bound>> = vec![];
        // The names of those it may go to, as `h.to` has them.
        let mut names: Vec<String> = vec![];
        for r in &h.to {
            let word = desks::word(h);
            let b = self.bind_agent(r).map_err(|m| format!("`{word}`: {m}"))?;
            if let Some(why) = desks::cannot(&b.agent, h.led) {
                return Err(format!("`{word}` names `{}`, {why}", b.agent.name));
            }
            names.push(b.agent.name.clone());
            let known = |x: &Arc<Bound>| x.agent.name == b.agent.name;
            if !known(first) && !others.iter().any(known) {
                others.push(b);
            }
        }
        let given = legs.last().filter(|l| !l.back && !l.ends);
        let speaks = h.led && given.is_some();
        let up = match given {
            Some(l) => others.iter().find(|b| b.agent.name == l.to),
            None => None,
        };
        let up = up.unwrap_or(first).clone();
        let gone = legs.iter().filter(|l| !l.back && !l.ends).count() as u32;
        let left = h.most.saturating_sub(gone);
        let ended = legs.last().is_some_and(|l| l.ends);
        let of = |(role, people): &'a (String, Vec<AskedOf>), leads: bool| Asked {
            role,
            people,
            leads,
        };
        let person = match (given, &h.leader) {
            (Some(l), _) => {
                // An agent of the talk goes by its own name.
                let agent = up.agent.name == l.to;
                let role = h.people.iter().find(|(role, _)| !agent && *role == l.to);
                role.map(|r| of(r, false))
            }
            (None, Some(leader)) if left > 0 && !ended => Some(of(leader, true)),
            _ => None,
        };
        let leads = person.is_some_and(|w| w.leads);
        let goes_on = left > 0 && !speaks && h.leader.is_none();
        let mut to = vec![];
        if leads {
            // The task's own agent speaks where it is named among them.
            let named = |b: &&Arc<Bound>| h.to.iter().any(|r| r.name == b.agent.name);
            let all = std::iter::once(first).filter(named).chain(&others);
            to.extend(all.map(|b| b.agent.name.clone()));
        } else if goes_on {
            let all = std::iter::once(first).chain(&others);
            to.extend(all.map(|b| b.agent.name.clone()));
            to.retain(|n| *n != up.agent.name);
        }
        if goes_on && !h.links.is_empty() {
            let mut may = vec![];
            // Who the program says has it first: an agent above that took
            // its place hands it to the same.
            let its = match &t.by {
                Some(by) => Some(self.bind_agent(by)?.agent.name.clone()),
                None => None,
            };
            let is_first = up.agent.name == first.agent.name;
            for l in &h.links {
                let from = match &l.from {
                    None => true,
                    Some(f) => {
                        let f = &self.bind_agent(f)?.agent.name;
                        let first = match &its {
                            Some(its) => its == f,
                            None => !names.contains(f),
                        };
                        *f == up.agent.name || is_first && first
                    }
                };
                if from {
                    may.push(&names[l.to]);
                }
            }
            to.retain(|n| may.contains(&n));
        }
        // (Where a person is the only other one there is, too.)
        if goes_on || leads {
            to.extend(h.people.iter().map(|(role, _)| role.clone()));
        }
        let desk = Desk {
            hands: h,
            legs,
            to,
            left,
            speaks,
            person,
            said: vec![],
        };
        Ok((desk, up))
    }

    /// The turn of a person in a talk: their words on the floor they were
    /// given, or whom they give it to. It is asked as any question is, and
    /// what they say is on record as what an agent says there.
    pub(super) fn a_person_speaks(
        &mut self,
        t: &'a Task,
        (d, who): (&Desk<'a>, Asked<'a>),
        first: &str,
        (a, p): (&str, &str),
    ) -> R<()> {
        let handed = |j: &Journal| j.at(a).filter(|e| e["kind"] == "task.handed").count();
        let nth = self.journal.with(|j| handed(j)) as u32 + 1;
        let id = format!("{a}#floor{nth}");
        let said: Vec<&str> = d.legs.iter().map(|l| l.line.as_str()).collect();
        let mut context = json!({"show": {"task": self.goal_words(t)}});
        if !said.is_empty() {
            context["show"]["said"] = json!(said);
        }
        self.rights_on(&t.name, &mut context);
        let whom = !who.people.is_empty() || self.whom.iter().any(|(r, _)| r == who.role);
        if whom {
            match self.asked_as(who.role, who.people) {
                Ok(people) => context["people"] = people,
                Err(why) => return self.task_failed(a, p, &why),
            }
        }
        let put = self.journal.recorded(a, "ask.waiting", key_of(&[&id]));
        if put.is_none() && self.halted().is_none() {
            if let Err(why) = crate::staff::somebody(self.file, &[who.role], &context["people"]) {
                return self.task_failed(a, p, &format!("`{}` has the floor: {why}", who.role));
            }
        }
        let mut choices: Vec<&str> = vec![];
        let message = match d.legs.last().filter(|_| !who.leads) {
            Some(l) => {
                choices.push("provide");
                for (k, v) in [("text", json!(true)), ("wants", json!("Text"))] {
                    context[k] = v;
                }
                // They may let it pass: the talk goes on.
                context["declines"] = json!(true);
                context["optional"] = json!(true);
                match l.why.is_empty() {
                    true => format!("{} gives you the floor", l.by),
                    false => format!("{} gives you the floor: {}", l.by, l.why),
                }
            }
            None => {
                choices.extend(d.to.iter().map(String::as_str));
                choices.push(desks::FINISH);
                // What they have to say goes with whom they pick.
                context["says"] = json!(true);
                match (d.legs.is_empty(), d.left) {
                    (true, _) => "You lead this talk: who speaks first?".to_string(),
                    (_, 1) => "Who speaks next, for the last time? Or is the talk over?".into(),
                    _ => "Who speaks next? Or is the talk over?".into(),
                }
            }
        };
        let after = d.hands.timeout.as_deref();
        let roles = [who.role.to_string()];
        let ans = self.ask(&id, a, p, 0, &roles, &message, &choices, context, after);
        let mut over = json!({"from": who.role, "person": true, "cost": 0, "why": ""});
        let ans = match (ans, after) {
            (Err(Stop::Waiting), Some(after)) => {
                self.escalate_asks(a);
                let limit = expr::duration_ms(after).unwrap_or(i64::MAX) as u64;
                let key = key_of(&[&id]);
                // On record as over, and this process died before it went on.
                let was = self.journal.recorded(a, "ask.timeout", key).is_some();
                if !was && !self.open_so_long(&id, limit) {
                    return Err(Stop::Waiting);
                }
                let said = json!({"after": after, "over": true, "id": id});
                self.emit(a, p, "ask.timeout", key, said);
                over["unanswered"] = json!(after);
                Value::Null
            }
            (Err(Stop::Waiting), None) => {
                self.escalate_asks(a);
                return Err(Stop::Waiting);
            }
            (ans, _) => ans?,
        };
        self.heard();
        if let Some(name) = ans["who"].as_str().filter(|w| !w.is_empty()) {
            over["who"] = json!(name);
        }
        let words = match ans["answer"].as_str() {
            Some("reject") => crate::journal::why_not(&ans).unwrap_or("").to_string(),
            _ if ans["value"].is_null() => String::new(),
            _ => expr::text(&ans["value"]),
        };
        over["why"] = json!(words.trim());
        let picked = ans["answer"].as_str().unwrap_or(desks::FINISH);
        match (who.leads, picked) {
            (false, answer) => {
                let to = d.legs.last().map_or(first, |l| l.by.as_str());
                over["to"] = json!(to);
                over["back"] = json!(true);
                if answer == "reject" {
                    over["passes"] = json!(true);
                }
            }
            (true, desks::FINISH) => {
                over["to"] = json!(first);
                over["ends"] = json!(true);
            }
            (true, next) => over["to"] = json!(next),
        }
        let key = key_of(&["floor"]).wrapping_add(nth);
        self.emit(a, p, "task.handed", key, over);
        Ok(())
    }

    /// A tool the task is done with, as this agent is told of it: where
    /// another has it, who.
    pub(super) fn has_it(&self, t: &Task, tool: &str, agent: &AgentDecl) -> String {
        let shown = crate::offered::to_model(self.file, tool, t.exact);
        let theirs = t.theirs.iter().find(|(n, _)| n == tool);
        match theirs.filter(|_| !t.offers(tool, &agent.name)) {
            Some((_, who)) => format!("`{shown}` (which {} has)", who.join(" or ")),
            None => format!("`{shown}`"),
        }
    }

    /// What was said and called from there on, as whoever has the task next
    /// reads it: the values that were masked, and none of the marks put on
    /// what came from outside.
    pub(super) fn tale(
        &self,
        own: &Own,
        messages: &[Msg],
        now: &[ToolResult],
        sieve: &crate::data_policy::Sieve,
    ) -> Vec<Value> {
        let mut out = vec![];
        for i in own.from..=messages.len() {
            for (_, said) in own.heard.iter().filter(|(at, _)| *at == i) {
                out.push(json!({"person": said}));
            }
            let Some(Msg::Assistant { text, calls, .. }) = messages.get(i) else {
                continue;
            };
            let had = match messages.get(i + 1) {
                Some(Msg::ToolResults(all)) => all,
                _ => now,
            };
            let made: Vec<Value> = calls
                .iter()
                .filter(|c| c.name != desks::TOOL && c.name != "submit" && c.garbled().is_none())
                .filter_map(|c| {
                    let r = had.iter().find(|r| r.id == c.id)?;
                    Some(
                        json!({"tool": c.name, "args": sieve.masker.restore_value(&c.args),
                        "answer": sieve.spot.plain(&r.content), "failed": r.is_error}),
                    )
                })
                .collect();
            let text = sieve.masker.restore(text.trim());
            if text.is_empty() && made.is_empty() {
                continue;
            }
            let mut one = json!({"text": text});
            if !made.is_empty() {
                one["calls"] = json!(made);
            }
            out.push(one);
        }
        out
    }

    /// The knowledge that is this agent's own, looked up the first time it
    /// has the task.
    pub(super) fn know_own(&mut self, t: &'a Task, agent: &str, a: &str, p: &str) -> R<()> {
        for (j, k) in t.kept.knows.iter().enumerate() {
            let its = k.of.as_deref() == Some(agent);
            let had = |x: &Known| x.source == k.source && x.of == k.of;
            if its && !self.know.iter().any(had) {
                self.kept_know(t, k, j as u32, a, p)?;
            }
        }
        Ok(())
    }
}
