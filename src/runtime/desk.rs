//! A task that changes hands (`handoffs:`, `speakers:`), while it is played:
//! who has it, whom it may go to from here, and what each of them said.

use super::*;
use crate::ast::Hands;
use crate::desks;

/// A task that may change hands, as it stands before an attempt.
pub(super) struct Desk<'a> {
    pub hands: &'a Hands,
    /// The stretches that ended in other hands.
    legs: Vec<desks::Leg>,
    /// Whom it may go to from here.
    to: Vec<String>,
    left: u32,
    /// The one who has it was given the floor by who leads: it says its
    /// words, and hands nothing in.
    pub speaks: bool,
    /// What was said and called in the attempt that ended, for whoever has
    /// the task next.
    pub said: Vec<Value>,
}

/// To whom, and why.
pub(super) struct Over {
    pub to: String,
    pub why: String,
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
        Ok(Over { to, why })
    }

    /// Those who had the task before, and the tools that answered them.
    pub fn answered(&self) -> Vec<String> {
        let all = self.legs.iter().flat_map(|l| &l.said);
        let calls = all.flat_map(|s| &s.calls).filter(|c| !c.failed);
        calls.map(|c| c.tool.clone()).collect()
    }

    /// Puts what was said before `me` into the conversation. Answers whose
    /// calls are shown in it.
    pub fn before(&self, me: &str, messages: &mut Vec<Msg>) {
        desks::before(
            messages,
            &self.legs,
            self.hands.led,
            me,
            self.to.is_empty() && !self.speaks,
        );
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
        h: &'a Hands,
        first: &Arc<Bound>,
        a: &str,
    ) -> Result<(Desk<'a>, Arc<Bound>), String> {
        let legs = self.journal.with(|j| desks::legs(j.at(a)));
        let mut others: Vec<Arc<Bound>> = vec![];
        for r in &h.to {
            let word = desks::word(h);
            let b = self.bind_agent(r).map_err(|m| format!("`{word}`: {m}"))?;
            if let Some(why) = desks::cannot(&b.agent, h.led) {
                return Err(format!("`{word}` names `{}`, {why}", b.agent.name));
            }
            let known = |x: &Arc<Bound>| x.agent.name == b.agent.name;
            if !known(first) && !others.iter().any(known) {
                others.push(b);
            }
        }
        let speaks = h.led && legs.last().is_some_and(|l| !l.back);
        let up = match legs.last().filter(|l| !l.back) {
            Some(l) => others.iter().find(|b| b.agent.name == l.to),
            None => None,
        };
        let up = up.unwrap_or(first).clone();
        let gone = legs.iter().filter(|l| !l.back).count() as u32;
        let left = h.most.saturating_sub(gone);
        let mut to = vec![];
        if left > 0 && !speaks {
            let all = std::iter::once(first).chain(&others);
            to.extend(all.map(|b| b.agent.name.clone()));
            to.retain(|n| *n != up.agent.name);
        }
        let desk = Desk {
            hands: h,
            legs,
            to,
            left,
            speaks,
            said: vec![],
        };
        Ok((desk, up))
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
