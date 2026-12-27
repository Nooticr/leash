//! What an agent reads, summed up by a workflow of the program:
//! `long_messages`, `long_answers` and `long_conversation` (SPEC §2). `crate::condense` says what is long and
//! puts the summary in its place; this has it written, and keeps on the
//! journal what came of it.

use super::*;
use crate::condense::{self, Condense, Piece, Shorter};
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
    /// The summary that the first of its own turns holds.
    already: Option<String>,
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

    /// A text summed up under what it says: one task asks once for it,
    /// whichever attempt reads it, and once more where that did not go well.
    fn text_summed(
        &mut self,
        c: &Condense,
        who: &Reader<'_, 'a>,
        said: &str,
        data: Value,
    ) -> Result<Option<String>, Fault> {
        let what = crate::events::hash_of(&json!([c.by, said]));
        let head = format!("{}text:{what}:", condense::KEY);
        let good = self.journal.with(|j| {
            let its = |e: &&Value| {
                let key = e["data"]["key"].as_str().unwrap_or("");
                e["kind"] == "context.summed" && key.starts_with(&head)
            };
            let mut all = j.at(who.at.0).filter(its).map(as_it_was);
            all.find_map(|e| e["data"]["summary"].as_str().map(String::from))
        });
        match good {
            Some(s) => Ok(Some(s)),
            None => self.summed(c, who, said, &format!("{head}{}", who.attempt), data),
        }
    }

    /// The goal of a task in the pieces it is made of.
    pub(super) fn in_pieces(&mut self, parts: &'a [Part]) -> Vec<Piece<'a>> {
        let file: &'a File = self.file;
        let mut out = vec![];
        for p in parts {
            let e = match p {
                Part::Lit(s) => {
                    out.push(Piece::Words(s));
                    continue;
                }
                Part::Expr(e) => e,
            };
            // It was worked out just now, for the goal as it is written.
            let v = self.eval(e).unwrap_or(Value::Null);
            // What the program says itself is no message.
            let given = match e {
                Expr::Var(n) if file.texts.iter().any(|t| t.name == *n) => Some(vec![]),
                Expr::Rule(n, args) => {
                    let its = |f: &&FnDecl| {
                        f.body.lets.is_empty() && matches!(f.body.value, Expr::Str(_))
                    };
                    let its = file.func(n).filter(its).is_some();
                    its.then(|| args.iter().filter_map(|x| self.eval(x).ok()).collect())
                }
                _ => None,
            };
            out.push(match (given, v) {
                (Some(given), Value::String(s)) => Piece::Told(s, given),
                (_, v) => Piece::Value(v),
            });
        }
        out
    }

    /// `long_messages`: what the agent reads in the place of the texts that
    /// are too long, of those its goal is made of and of the values it reads.
    pub(super) fn task_summed(
        &mut self,
        who: &Reader<'_, 'a>,
        goal: &[Piece<'a>],
        inputs: &Value,
        shows: &dyn Fn(&str) -> bool,
    ) -> Result<Shorter, Fault> {
        let Some(c) = &who.agent.long_messages else {
            return Ok(Shorter::default());
        };
        let mut long = vec![];
        for p in goal {
            match p {
                Piece::Words(_) => {}
                Piece::Value(v) => condense::long_in(v, c.over, &mut long),
                Piece::Told(_, given) => {
                    (given.iter()).for_each(|v| condense::long_in(v, c.over, &mut long))
                }
            }
        }
        for (name, v) in inputs.as_object().into_iter().flatten() {
            if shows(name) && !self.file.texts.iter().any(|t| t.name == *name) {
                condense::long_in(v, c.over, &mut long);
            }
        }
        // The goal as whoever sums them up is told of it: without them.
        let mut short = Shorter::default();
        for text in &long {
            let n = text.chars().count();
            short.put(text.clone(), format!("(a text of {n} characters)"));
        }
        let goal = match long.is_empty() {
            true => String::new(),
            false => short.text(goal),
        };
        self.texts_summed(
            &Reader {
                goal: &goal,
                ..*who
            },
            &long,
        )
    }

    /// The same, of these texts where they are too long.
    pub(super) fn texts_summed(
        &mut self,
        who: &Reader<'_, 'a>,
        texts: &[String],
    ) -> Result<Shorter, Fault> {
        let mut short = Shorter::default();
        let Some(c) = &who.agent.long_messages else {
            return Ok(short);
        };
        for text in texts {
            let long = text.chars().count();
            if long <= c.over || short.of(text).is_some() {
                continue;
            }
            if let Some(s) = self.text_summed(c, who, text, json!({"what": "message"}))? {
                let note = format!("This text had {long} characters. Summed up:");
                short.put(text.clone(), c.reads(&note, &s));
            }
        }
        Ok(short)
    }

    /// What was said before the task (its `history:`): the turns before the
    /// last ones summed up in one, once they are long (`long_conversation`),
    /// and each long message of those that are left (`long_messages`).
    /// `asked`: what was said last, with nothing answered.
    pub(super) fn before_summed(
        &mut self,
        who: &Reader<'_, 'a>,
        earlier: &mut Vec<Msg>,
        asked: &mut Option<String>,
        spot: &mut crate::hardening::Spotlight,
    ) -> Result<(), Fault> {
        let mut summary = None;
        if let Some(c) = &who.agent.long_conversation {
            let begins =
                |i: &usize| *i == 0 || matches!(earlier[*i], Msg::Earlier { agent: false, .. });
            let mut turns: Vec<usize> = (0..earlier.len()).filter(begins).collect();
            turns.push(earlier.len());
            let size = |t: &[usize]| crate::room::chars("", &earlier[t[0]..t[1]], &[], spot);
            let sizes: Vec<usize> = turns.windows(2).map(size).collect();
            let n = condense::before(c, &sizes);
            let old = &earlier[..turns[n]];
            let said = said_before(old, spot);
            let data = json!({"what": "before", "turns": n});
            if n > 0 {
                if let Some(s) = self.text_summed(c, who, &said, data)? {
                    let s = spot.hold(&s, None);
                    summary = Some(c.reads("What was said before, summed up:", &s));
                    earlier.drain(..turns[n]);
                }
            }
        }
        if who.agent.long_messages.is_some() {
            let texts = earlier.iter_mut().filter_map(|m| match m {
                Msg::Earlier { text, .. } => Some(text),
                _ => None,
            });
            for text in texts.chain(asked) {
                let said = spot.plain(text);
                let short = self.texts_summed(who, std::slice::from_ref(&said))?;
                if let Some(now) = short.of(&said) {
                    *text = match spot.mode_in(text) {
                        Some(mode) => spot.hold(now, Some(mode)),
                        None => now.to_string(),
                    };
                }
            }
        }
        // It stands on the side of whoever the agent answers.
        if let Some(s) = summary {
            match earlier.first_mut() {
                Some(Msg::Earlier {
                    agent: false, text, ..
                }) => *text = format!("{s}\n\n{text}"),
                _ => earlier.insert(
                    0,
                    Msg::Earlier {
                        agent: false,
                        text: s,
                        calls: vec![],
                    },
                ),
            }
        }
        Ok(())
    }

    /// What each said while a task changed hands, with what is long summed up
    /// (`long_messages`). The words that people told an agent while it worked
    /// stay as they are.
    pub(super) fn legs_summed(
        &mut self,
        who: &Reader<'_, 'a>,
        legs: &[desks::Leg],
    ) -> Result<Vec<desks::Leg>, Fault> {
        let mut legs = legs.to_vec();
        if who.agent.long_messages.is_none() {
            return Ok(legs);
        }
        let mut texts: Vec<String> = vec![];
        for l in &legs {
            let said = l.said.iter().filter(|s| !s.person).map(|s| s.text.trim());
            texts.extend(said.chain([l.why.trim()]).map(String::from));
        }
        let short = self.texts_summed(who, &texts)?;
        for l in &mut legs {
            for s in l.said.iter_mut().filter(|s| !s.person) {
                if let Some(now) = short.of(s.text.trim()) {
                    s.text = now.trim().to_string();
                }
            }
            if let Some(now) = short.of(l.why.trim()) {
                l.line = l.line.replace(l.why.trim(), now.trim());
                l.why = now.trim().to_string();
            }
        }
        Ok(legs)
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
                let note = format!("This answer had {long} characters. Summed up:");
                r.content = c.reads(&note, &s);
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
                condense::old(c, messages, own.from, known.already.is_some(), &size)
            }
        };
        let Some((from, to)) = found.filter(|(from, to)| from < to && *to <= messages.len()) else {
            return Ok(());
        };
        let old = &messages[from..to];
        let turns = old.iter().filter(|m| matches!(m, Msg::Assistant { .. }));
        let turns = turns.count() - usize::from(known.already.is_some());
        let said = self.as_told_on(old, known.already.as_deref(), sieve);
        let data = json!({"what": "conversation", "turn": turn, "at": [from, to], "turns": turns});
        let Some(s) = self.summed(c, who, &said, &key, data)? else {
            known.given_up = true;
            return Ok(());
        };
        let held = sieve.spot.hold(&s, None);
        let note = "What you did up to here, summed up: the answers themselves were taken away to make room. A tool that only reads may be called again for what is missing here.";
        let (stand, words) = condense::put(messages, (from, to), c.reads(note, &held));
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
        known.already = Some(s);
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
        let mut note = c.reads("What was said and done here before, summed up:", &s);
        let people = desks::told_on(&legs[..to], me, led).1;
        if !people.is_empty() {
            note.push_str("\n\n");
            note.push_str(&people.join("\n\n"));
        }
        Ok(Some((to, note)))
    }

    /// Turns of an agent as a text: what it wrote, what it called, and what
    /// was answered.
    fn as_told_on(&self, old: &[Msg], summed: Option<&str>, sieve: &Sieve) -> String {
        let mut out: Vec<String> = vec![];
        let mut asked: &[crate::host::ToolCall] = &[];
        let mut summed = summed;
        for m in old {
            match m {
                Msg::Assistant { text, calls, .. } => {
                    let text = sieve.masker.restore(text.trim());
                    if !text.is_empty() && summed.is_none() {
                        out.push(format!("The agent wrote: {text}"));
                    }
                    asked = calls;
                }
                // Of the turns summed up before, their summary.
                Msg::ToolResults(_) if summed.is_some() => {
                    let said = summed.take().unwrap_or_default();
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

/// Turns from before the task as a text: what was said to the agent, and what
/// it answered and called.
fn said_before(old: &[Msg], spot: &crate::hardening::Spotlight) -> String {
    let told = |m: &Msg| match m {
        Msg::Earlier { agent, text, calls } => {
            let mut calls = calls.clone();
            for c in &mut calls {
                c.answer = spot.plain(&c.answer);
            }
            let who = match agent {
                true => "The agent answered",
                false => "Said to the agent",
            };
            let all = crate::history::whole(&spot.plain(text), &calls);
            Some(format!("{who}: {}", all.trim()))
        }
        _ => None,
    };
    old.iter().filter_map(told).collect::<Vec<_>>().join("\n\n")
}
