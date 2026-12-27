//! What an agent reads, summed up by a workflow of the program: `long_answers`
//! and `long_conversation` (SPEC §2). `crate::condense` says what is long and
//! puts the summary in its place; this has it written, and keeps on the
//! journal what came of it.

use super::*;
use crate::condense::{self, Condense};
use crate::data_policy::Sieve;
use crate::desks;

/// The step whose agent reads: its address and path, the task, the agent, and
/// the attempt; and the goal it works at.
pub(super) struct Reader<'s, 'a> {
    pub at: (&'s str, &'s str),
    pub task: &'a Task,
    pub agent: &'s AgentDecl,
    pub attempt: u32,
    pub goal: &'s str,
}

/// What an attempt has had summed up so far.
#[derive(Default)]
pub(super) struct Summed {
    /// The first of its own turns holds a summary.
    already: bool,
    /// It could not be written: this attempt asks for no other.
    given_up: bool,
}

impl<'a> Runtime<'a, '_> {
    /// Hands a text to the workflow that sums up. `Err` is what ends the
    /// attempt; that no summary came is no such thing: why not is told.
    fn summary(
        &mut self,
        c: &Condense,
        who: &Reader<'_, 'a>,
        said: &str,
        key: &str,
    ) -> Result<Result<String, String>, Fault> {
        let file: &'a File = self.file;
        let Some(wf) = file.workflow(&c.by) else {
            return Ok(Err(format!("no workflow `{}`", c.by)));
        };
        let told = match condense::told(file, wf) {
            Ok(told) => told,
            Err(why) => return Ok(Err(why)),
        };
        let mut args = json!({told.said: said});
        if let Some(goal) = told.goal {
            args[goal] = json!(who.goal);
        }
        let full = format!(
            "{}.{}",
            crate::offered::SET,
            crate::offered::short(&wf.name)
        );
        let (a, p) = who.at;
        let place = (a, p, who.task.name.as_str(), who.agent.name.as_str());
        match self.workflow_tool(wf, &full, &args, place, key, (who.attempt, 0)) {
            Ok(v) => {
                let v = expr::text(&v);
                Ok(match v.trim().is_empty() {
                    true => Err("it gave nothing".into()),
                    false if v.chars().count() >= said.chars().count() => {
                        Err("what it gave is no shorter".into())
                    }
                    false => Ok(v),
                })
            }
            Err(Stop::Failed(why)) => Ok(Err(why)),
            Err(Stop::Waiting) => Err(Fault::Waiting),
            Err(Stop::Cancelled) => Err(Fault::Cancelled),
        }
    }

    /// What the journal says came of summing up under this key.
    fn summed_at(&self, a: &str, key: &str) -> Option<Value> {
        self.journal.with(|j| {
            j.at(a)
                .find(|e| e["kind"] == "context.summed" && e["data"]["key"] == key)
                .map(|e| as_it_was(e)["data"].clone())
        })
    }

    /// The same, or a summary asked for now and put on the journal with what
    /// is said of it there.
    fn summed(
        &mut self,
        c: &Condense,
        who: &Reader<'_, 'a>,
        said: &str,
        key: &str,
        mut data: Value,
    ) -> Result<Option<String>, Fault> {
        let done = match self.summed_at(who.at.0, key) {
            Some(d) => d,
            None => {
                data["key"] = json!(key);
                data["agent"] = json!(who.agent.name);
                data["by"] = json!(c.by);
                data["chars"] = json!(said.chars().count());
                match self.summary(c, who, said, key)? {
                    Ok(s) => {
                        data["ok"] = json!(true);
                        data["summary"] = json!(s);
                    }
                    Err(why) => {
                        data["ok"] = json!(false);
                        data["why"] = json!(expr::one_line(&why));
                    }
                }
                let (a, p) = who.at;
                self.emit(a, p, "context.summed", who.attempt, data.clone());
                data
            }
        };
        Ok(done["summary"].as_str().map(String::from))
    }

    /// `long_answers`: each answer of this turn that is longer than the agent
    /// is to read is summed up before it reads it. The checks of the task
    /// know the whole.
    pub(super) fn answers_summed(
        &mut self,
        who: &Reader<'_, 'a>,
        results: &mut [ToolResult],
        sieve: &mut Sieve,
        turn_at: &str,
    ) -> Result<(), Fault> {
        let Some(c) = &who.agent.long_answers else {
            return Ok(());
        };
        for (i, r) in results.iter_mut().enumerate() {
            // What it goes by, and what the engine says, is read as it is.
            let its = [
                "submit",
                "load_skill",
                "read_skill_file",
                crate::desks::TOOL,
            ];
            let long = sieve.spot.size(&r.content);
            if r.is_error || its.contains(&r.name.as_str()) || long <= c.over {
                continue;
            }
            let own = crate::offered::own(self.file, &r.name).to_string();
            let full = self.file.full_tool(&own).unwrap_or_default();
            let said = sieve.spot.plain(&r.content);
            let key = format!("{}{turn_at}:{i}", condense::KEY);
            let data = json!({"what": "answer", "tool": r.name});
            if let Some(s) = self.summed(c, who, &said, &key, data)? {
                let s = match self.marked_as(&full) {
                    Some(mode) => sieve.spot.hold(&s, mode),
                    None => s,
                };
                r.content = format!("(This answer had {long} characters. Summed up:)\n{s}");
            }
        }
        Ok(())
    }

    /// `long_conversation`: before a turn, what was said and answered before
    /// the last ones is summed up once it is long enough. A turn that is on
    /// the journal is left as it was sent.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn conversation_summed(
        &mut self,
        known: &mut Summed,
        who: &Reader<'_, 'a>,
        messages: &mut Vec<Msg>,
        own: &mut desk::Own,
        sent_upto: &mut usize,
        sieve: &mut Sieve,
        (turn, turn_at): (u32, &str),
    ) -> Result<(), Fault> {
        let Some(c) = &who.agent.long_conversation else {
            return Ok(());
        };
        let key = format!("{}{turn_at}", condense::KEY);
        let done = self.summed_at(who.at.0, &key);
        if done.is_none() {
            let made = |e: &Value| e["kind"] == "agent.turn" && e["data"]["key"] == turn_at;
            if known.given_up || (self.journal).with(|j| j.at(who.at.0).rev().any(made)) {
                return Ok(());
            }
        }
        let place = |i: usize| done.as_ref().and_then(|d| d["at"][i].as_u64());
        let found = match (place(0), place(1)) {
            (Some(from), Some(to)) => Some((from as usize, to as usize)),
            _ => {
                let size = |m: &[Msg]| crate::room::chars("", m, &[], &sieve.spot);
                condense::old(c, messages, own.from, known.already, &size)
            }
        };
        let Some((from, to)) = found.filter(|(from, to)| from < to && *to <= messages.len()) else {
            return Ok(());
        };
        let old = &messages[from..to];
        let turns = old.iter().filter(|m| matches!(m, Msg::Assistant { .. }));
        let turns = turns.count() - usize::from(known.already);
        let said = self.as_told_on(old, known.already, sieve);
        let data = json!({"what": "conversation", "turn": turn, "at": [from, to], "turns": turns});
        let Some(s) = self.summed(c, who, &said, &key, data)? else {
            known.given_up = true;
            return Ok(());
        };
        let s = sieve.spot.hold(&s, None);
        let note = format!("(What you did up to here, summed up: the answers themselves were taken away to make room. A tool that only reads may be called again for what is missing here.)\n{s}");
        let (stand, words) = condense::put(messages, (from, to), note);
        for m in messages.iter_mut() {
            if let Msg::Assistant { raw, .. } = m {
                crate::live::without_thinking(who.agent, raw);
            }
        }
        let moved = |i: usize| match i {
            i if i < from => i,
            i if i >= to => i - to + from + stand,
            _ => words,
        };
        own.heard.iter_mut().for_each(|(i, _)| *i = moved(*i));
        *sent_upto = moved(*sent_upto);
        known.already = true;
        Ok(())
    }

    /// `long_conversation`, of a task that changes hands: what was said in it
    /// before the last times it did is summed up once it is long enough. How
    /// many stretches that is, and what stands for them.
    pub(super) fn talk_summed(
        &mut self,
        d: &desk::Desk<'_>,
        who: &Reader<'_, 'a>,
        spot: &mut crate::hardening::Spotlight,
    ) -> Result<Option<(usize, String)>, Fault> {
        let Some(c) = &who.agent.long_conversation else {
            return Ok(None);
        };
        let me = who.agent.name.as_str();
        let (led, legs) = (d.hands.led, &d.legs[..]);
        // What was summed up of them already: a talk that begins anew, as
        // the task goes up to another agent, has nothing of the one before.
        let ups = |j: &mut Journal| {
            j.at(who.at.0)
                .filter(|e| e["kind"] == "task.escalated")
                .count()
        };
        let head = format!("{}talk:{}:{me}:", condense::KEY, self.journal.with(ups));
        let done = self.journal.with(|j| {
            let its = |e: &&Value| {
                let key = e["data"]["key"].as_str().unwrap_or("");
                e["kind"] == "context.summed" && key.starts_with(&head)
            };
            let all = j.at(who.at.0).filter(its).map(as_it_was);
            all.map(|e| e["data"].clone()).collect::<Vec<_>>()
        });
        let good = done.iter().rev().find(|d| d["summary"].is_string());
        let mut to = good.map_or(0, |d| d["legs"].as_u64().unwrap_or(0) as usize);
        let mut summary = good.map(|d| d["summary"].as_str().unwrap_or("").to_string());
        if to > legs.len() {
            return Ok(None);
        }
        let had = summary.as_deref().map_or(0, |s| s.chars().count());
        let size = |l: &[desks::Leg]| desks::told_on(l, me, led).0.chars().count();
        // What was summed up is as long as its summary now.
        let over = c.over.saturating_sub(if c.turns { 0 } else { had });
        let rest = Condense { over, ..c.clone() };
        if let Some(more) = desks::old(&rest, &legs[to..], &size) {
            let next = to + more;
            let mut said = desks::told_on(&legs[to..next], me, led).0;
            if let Some(s) = &summary {
                said = format!("Before that, summed up:\n{s}\n\n{said}");
            }
            let turns = legs[to..next].iter().filter(|l| !l.back && !l.ends);
            let data = json!({"what": "talk", "legs": next, "turns": turns.count()});
            if let Some(s) = self.summed(c, who, &said, &format!("{head}{next}"), data)? {
                (to, summary) = (next, Some(s));
            }
        }
        let Some(s) = summary else { return Ok(None) };
        let s = spot.hold(&s, None);
        let mut note = format!("(What was said and done here before, summed up:)\n{s}");
        let people = desks::told_on(&legs[..to], me, led).1;
        if !people.is_empty() {
            note.push_str("\n\n");
            note.push_str(&people.join("\n\n"));
        }
        Ok(Some((to, note)))
    }

    /// Turns of an agent as a text: what it wrote, what it called, and what
    /// was answered.
    fn as_told_on(&self, old: &[Msg], summed: bool, sieve: &Sieve) -> String {
        let mut out: Vec<String> = vec![];
        let mut asked: &[crate::host::ToolCall] = &[];
        let mut summed = summed;
        for m in old {
            match m {
                Msg::Assistant { text, calls, .. } => {
                    let text = sieve.masker.restore(text.trim());
                    if !text.is_empty() && !summed {
                        out.push(format!("The agent wrote: {text}"));
                    }
                    asked = calls;
                }
                // Of the turns summed up before, their summary.
                Msg::ToolResults(rs) if std::mem::take(&mut summed) => {
                    let first = rs.first().map(|r| sieve.spot.plain(&r.content));
                    let first = first.unwrap_or_default();
                    let said = first.split_once('\n').map_or("", |(_, s)| s);
                    out.push(format!("Before that, summed up:\n{said}"));
                }
                Msg::ToolResults(rs) => {
                    for r in rs {
                        let args = asked.iter().find(|c| c.id == r.id).map(|c| &c.args);
                        let args = args.map(|x| sieve.masker.restore_value(x));
                        let args = args.map(|x| expr::one_line(&expr::short(&x, 2000)));
                        out.push(format!(
                            "The agent called {} with {}, {}:\n{}",
                            r.name,
                            args.unwrap_or_default(),
                            if r.is_error {
                                "which failed"
                            } else {
                                "and was answered"
                            },
                            sieve.spot.plain(&r.content)
                        ));
                    }
                }
                Msg::User(said) => out.push(format!("A person said to it: {said}")),
                Msg::Earlier { .. } => {}
            }
        }
        out.join("\n\n")
    }
}
