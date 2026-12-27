//! What an agent reads, made shorter by a workflow of the program (SPEC §2,
//! *Long answers and long conversations, summed up*).
//!
//! `long_answers: digest over 8000 characters` hands each longer answer of a
//! tool to the workflow `digest`, and the agent reads what it gives in its
//! place. `long_messages` does the same with a longer text that the task gives
//! it or that was said before, and `long_conversation: digest over 60000
//! characters keep 3 turns` with what was said and answered before the last
//! turns, once that is so much. The workflow is played inside the run, in the place of the
//! task: its model, its checks and what it costs are those of any other. What
//! came of it is on the journal (`context.summed`), so a run played again
//! reads the same and asks nobody twice.

use crate::ast::{AgentDecl, AgentRef, File, Param, Step, Task, Type, Workflow};
use crate::host::{Msg, ToolResult};
use serde_json::{json, Value};
use std::collections::HashMap;

/// How the name of a summary begins, among the calls of a task.
pub const KEY: &str = "sum:";
/// The turns that stay as they are where the program does not say.
pub const KEEP: usize = 2;
/// The fewest characters a text, and a conversation, is summed up over.
pub const LEAST: (usize, usize) = (200, 1000);

/// One of the three settings.
#[derive(Debug, Clone, PartialEq)]
pub struct Condense {
    /// The workflow that sums up.
    pub by: String,
    pub over: usize,
    /// `over 20 turns`, not characters.
    pub turns: bool,
    /// The last turns that stay as they are.
    pub keep: usize,
    /// `as "In short: {summary}"`: the words around it.
    pub read_as: Option<(String, String)>,
    pub line: usize,
}

impl Condense {
    /// A summary as the agent reads it: in the words the program says, or
    /// after a line of the engine that says what it is.
    pub fn reads(&self, note: &str, summary: &str) -> String {
        match &self.read_as {
            Some((before, after)) => format!("{before}{summary}{after}"),
            None => format!("({note})\n{summary}"),
        }
    }

    /// All it says, for what is to change when it does.
    pub fn print(&self, what: &str) -> Value {
        let mut all = json!([what, self.by, self.over, self.turns, self.keep]);
        if let (Some(words), Some(all)) = (&self.read_as, all.as_array_mut()) {
            all.push(json!(words));
        }
        all
    }
}

/// Where a workflow is told what: its inputs for the text, and for the goal
/// of the task whose agent reads it, where it has one of that name.
#[derive(Debug, PartialEq)]
pub struct Told<'f> {
    pub said: &'f str,
    pub goal: Option<&'f str>,
}

/// The settings of an agent that hand a text to a workflow, by name.
pub fn of(a: &AgentDecl) -> impl Iterator<Item = (&'static str, &Condense)> {
    [
        ("long_messages", &a.long_messages),
        ("long_answers", &a.long_answers),
        ("long_conversation", &a.long_conversation),
    ]
    .into_iter()
    .filter_map(|(name, c)| Some((name, c.as_ref()?)))
}

/// The inputs a workflow that sums up is given, or what stands in the way.
pub fn told<'f>(f: &File, w: &'f Workflow) -> Result<Told<'f>, String> {
    let text = |p: &&Param| *f.under(&p.ty) == Type::Text;
    let goal = w.params.iter().filter(text).find(|p| p.name == "goal");
    let Some(said) = w.params.iter().filter(text).find(|p| p.name != "goal") else {
        return Err("it has no input that is a `Text`, for what is long to go in".into());
    };
    let left = w.params.iter().find(|p| {
        p.default.is_none() && p.name != said.name && goal.is_none_or(|g| g.name != p.name)
    });
    if let Some(p) = left {
        return Err(format!(
            "nothing gives it its `{}`: it is given what is long as its `{}`, and as its `goal`, if it has one, the goal of the task",
            p.name, said.name
        ));
    }
    let own = match &w.body {
        b if b.one_per.is_some() => Some("one per"),
        b if b.shows.is_some() => Some("shows"),
        _ => None,
    };
    if let Some(own) = own {
        return Err(format!(
            "it says `{own}`, which is of a run of its own, and it is played inside the task's"
        ));
    }
    if *f.under(&w.out_type) != Type::Text {
        return Err("it returns what is read in its place, a `Text`".into());
    }
    Ok(Told {
        said: &said.name,
        goal: goal.map(|g| g.name.as_str()),
    })
}

/// The workflows that may sum up for whoever does a task, by the task's line:
/// what follows a program's steps goes on into them. An agent is one that may
/// do a task where the task, the workflows around it or another such agent
/// names it.
#[derive(Default)]
pub struct Sums<'f>(HashMap<usize, Vec<&'f Workflow>>);

impl<'f> Sums<'f> {
    pub fn of(&self, t: &Task) -> &[&'f Workflow] {
        self.0.get(&t.line).map_or(&[], Vec::as_slice)
    }

    pub fn new(f: &'f File) -> Sums<'f> {
        let mut all = Sums::default();
        if f.agents.iter().all(|a| of(a).next().is_none()) {
            return all;
        }
        let whole = f.agents.iter().map(|a| (a, format!("{a:?}")));
        let known = Agents {
            f,
            whole: whole.collect(),
        };
        let sole = match f.agents.as_slice() {
            [one] => vec![one.name.clone()],
            _ => vec![],
        };
        for w in &f.workflows {
            all.body(&known, w, &sole);
        }
        all
    }

    fn body(&mut self, known: &Agents<'f>, w: &'f Workflow, around: &[String]) {
        let mut here = match w.body.agents.is_empty() {
            true => around.to_vec(),
            false => known.named(&w.body.agents),
        };
        known.said_in(&format!("{:?}", w.body.hooks), &mut here);
        self.steps(known, &w.body.steps, &here);
    }

    fn steps(&mut self, known: &Agents<'f>, steps: &'f [Step], around: &[String]) {
        for s in steps {
            match s {
                Step::Workflow(w) => self.body(known, w, around),
                Step::Task(t) => {
                    let sums = known.sum_up(t, around);
                    if !sums.is_empty() {
                        self.0.entry(t.line).or_default().extend(sums);
                    }
                }
                _ => {}
            }
            s.blocks()
                .into_iter()
                .for_each(|b| self.steps(known, b, around));
        }
    }
}

struct Agents<'f> {
    f: &'f File,
    /// Each with all it says, spelled out.
    whole: Vec<(&'f AgentDecl, String)>,
}

impl<'f> Agents<'f> {
    /// The agents these name; every one of them where a value of the run does.
    fn named(&self, refs: &[AgentRef]) -> Vec<String> {
        match refs.iter().any(|r| r.handed || !r.path.is_empty()) {
            true => self.f.agents.iter().map(|a| a.name.clone()).collect(),
            false => refs.iter().map(|r| r.name.clone()).collect(),
        }
    }

    fn said_in(&self, whole: &str, out: &mut Vec<String>) {
        for (a, _) in &self.whole {
            if !out.contains(&a.name) && whole.contains(&format!("{:?}", a.name)) {
                out.push(a.name.clone());
            }
        }
    }

    fn sum_up(&self, t: &Task, around: &[String]) -> Vec<&'f Workflow> {
        let mut who = match &t.by {
            Some(by) => self.named(std::slice::from_ref(by)),
            None => around.to_vec(),
        };
        // Whoever it goes to when it fails, or is handed to.
        self.said_in(
            &format!("{:?} {:?} {:?}", t.on_fail, t.hands, t.delegates),
            &mut who,
        );
        let mut at = 0;
        while let Some(name) = who.get(at).cloned() {
            if let Some((_, whole)) = self.whole.iter().find(|(a, _)| a.name == name) {
                self.said_in(whole, &mut who);
            }
            at += 1;
        }
        let mut out: Vec<&'f Workflow> = vec![];
        for a in who.iter().filter_map(|n| self.f.agent(n)) {
            // With nothing to call there is no answer, and with nobody to talk
            // with and nothing said before, no conversation.
            let calls = !(t.tools.is_empty() && a.tools.is_empty() && a.skills.is_empty());
            let talks = t.hands.is_some() || t.history.is_some();
            let reads = |what: &str| match what {
                "long_messages" => true,
                "long_answers" => calls || t.hands.is_some(),
                _ => calls || talks,
            };
            for (_, c) in of(a).filter(|(what, _)| reads(what)) {
                if let Some(w) = self.f.workflow(&c.by) {
                    if !out.iter().any(|x| x.name == w.name) {
                        out.push(w);
                    }
                }
            }
        }
        out
    }
}

/// The turns of a conversation that are old enough to be summed up, and
/// whether it is long enough for it: where they begin and end. `from` is where
/// the agent's own turns begin, `summed` whether the first of them holds a
/// summary already, `size` what so many messages take.
pub fn old(
    c: &Condense,
    messages: &[Msg],
    from: usize,
    summed: bool,
    size: &dyn Fn(&[Msg]) -> usize,
) -> Option<(usize, usize)> {
    let turns: Vec<usize> = (from..messages.len())
        .filter(|i| matches!(messages[*i], Msg::Assistant { .. }))
        .collect();
    let to = *turns.get(turns.len().checked_sub(c.keep.max(1))?)?;
    // What is new since the last summary.
    let new = match summed {
        true => *turns.get(1)?,
        false => from,
    };
    let answered = |m: &Msg| matches!(m, Msg::ToolResults(_));
    if new >= to || !messages[new..to].iter().any(answered) {
        return None;
    }
    let long = match c.turns {
        true => turns.len() - usize::from(summed) > c.over,
        // So little at a time is not worth asking a model for.
        false => size(&messages[from..]) > c.over && size(&messages[new..to]) >= c.over / 4,
    };
    long.then_some((from, to))
}

/// How many of the turns that were said before the task are summed up: these
/// take so much each. They are counted from the first one on, as if they had
/// been summed up while they were said, so that a conversation with one more
/// turn is cut where it was for as long as there is room.
pub fn before(c: &Condense, turns: &[usize]) -> usize {
    let mut cut = 0;
    for i in 0..turns.len() {
        let to = (i + 1).saturating_sub(c.keep.max(1));
        let size = |t: &[usize]| t.iter().sum::<usize>();
        let long = match c.turns {
            true => i + 1 - cut > c.over,
            // So little at a time is not worth asking a model for.
            false => size(&turns[cut..=i]) > c.over && size(&turns[cut..to.max(cut)]) >= c.over / 4,
        };
        if long && to > cut {
            cut = to;
        }
    }
    cut
}

/// A text of the program, in the pieces it is made of.
pub enum Piece<'f> {
    Words(&'f str),
    Value(Value),
    /// An imported text or a template of the program (`brief(ticket)`): its
    /// own words, and what it was given.
    Told(String, Vec<Value>),
}

/// The texts in a value that are longer than that.
pub fn long_in(v: &Value, over: usize, out: &mut Vec<String>) {
    match v {
        Value::String(s) if s.chars().count() > over && !out.contains(s) => out.push(s.clone()),
        Value::Array(all) => all.iter().for_each(|x| long_in(x, over, out)),
        Value::Object(all) => all.values().for_each(|x| long_in(x, over, out)),
        _ => {}
    }
}

/// What is read in the place of texts that are too long.
#[derive(Default)]
pub struct Shorter(Vec<(String, String)>);

impl Shorter {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn put(&mut self, text: String, now: String) {
        self.0.push((text, now));
    }

    pub fn all(&self) -> &[(String, String)] {
        &self.0
    }

    pub fn of(&self, text: &str) -> Option<&str> {
        let its = self.0.iter().find(|(t, _)| t == text);
        its.map(|(_, now)| now.as_str())
    }

    /// A value with each such text in it replaced.
    pub fn value(&self, v: &Value) -> Value {
        match v {
            Value::String(s) => self.of(s).map_or_else(|| v.clone(), Value::from),
            Value::Array(all) => all.iter().map(|x| self.value(x)).collect(),
            Value::Object(all) => {
                let its = all.iter().map(|(k, x)| (k.clone(), self.value(x)));
                Value::Object(its.collect())
            }
            _ => v.clone(),
        }
    }

    pub fn text(&self, pieces: &[Piece]) -> String {
        let mut out = String::new();
        for p in pieces {
            match p {
                Piece::Words(s) => out.push_str(s),
                Piece::Value(v) => out.push_str(&crate::expr::text(&self.value(v))),
                Piece::Told(s, _) => {
                    let all = self.0.iter();
                    out.push_str(&all.fold(s.clone(), |s, (t, now)| s.replace(t, now)))
                }
            }
        }
        out
    }
}

/// Puts a summary in the place of the messages from `from` to `to`: it is what
/// the first call of them answered. What people said meanwhile stays, word
/// for word. How many messages stand there now, and where those words are.
pub fn put(messages: &mut Vec<Msg>, (from, to): (usize, usize), summary: String) -> (usize, usize) {
    let mut first: Option<(Msg, Vec<ToolResult>)> = None;
    let mut asked: Option<Msg> = None;
    let mut people = vec![];
    for m in messages.drain(from..to) {
        match m {
            Msg::User(said) => people.push(said),
            Msg::ToolResults(rs) if first.is_none() => {
                first = asked.take().map(|a| (a, rs));
            }
            m @ Msg::Assistant { .. } => asked = Some(m),
            _ => {}
        }
    }
    let mut now = vec![];
    if let Some((call, mut rs)) = first {
        let mut said = Some(summary);
        for r in &mut rs {
            r.content = said
                .take()
                .unwrap_or_else(|| "(In the summary above.)".into());
            r.is_error = false;
            r.media.clear();
        }
        now = vec![call, Msg::ToolResults(rs)];
    }
    let words = from + now.len();
    if !people.is_empty() {
        now.push(Msg::User(people.join("\n\n")));
    }
    let stand = now.len();
    messages.splice(from..from, now);
    (stand, words)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::ToolCall;
    use serde_json::json;

    fn turn(n: usize, long: usize) -> [Msg; 2] {
        let call = ToolCall {
            id: format!("c{n}"),
            name: "find".into(),
            args: json!({"n": n}),
        };
        [
            Msg::Assistant {
                text: String::new(),
                calls: vec![call],
                raw: json!(null),
            },
            Msg::ToolResults(vec![ToolResult {
                id: format!("c{n}"),
                name: "find".into(),
                content: "x".repeat(long),
                is_error: false,
                media: vec![],
            }]),
        ]
    }

    fn size(all: &[Msg]) -> usize {
        all.iter()
            .map(|m| match m {
                Msg::ToolResults(rs) => rs.iter().map(|r| r.content.len()).sum(),
                _ => 0,
            })
            .sum()
    }

    fn setting(over: usize, turns: bool, keep: usize) -> Condense {
        Condense {
            by: "digest".into(),
            over,
            turns,
            keep,
            read_as: None,
            line: 1,
        }
    }

    #[test]
    fn what_was_said_before_is_cut_at_the_same_place_while_there_is_room() {
        let c = setting(4, true, 2);
        let cuts: Vec<usize> = (0..=10).map(|n| before(&c, &vec![1; n])).collect();
        assert_eq!(cuts, [0, 0, 0, 0, 0, 3, 3, 3, 6, 6, 6]);
        let c = setting(1000, false, 1);
        assert_eq!(before(&c, &[400, 400]), 0);
        assert_eq!(before(&c, &[400, 400, 400]), 2);
        // One short turn before a long one is left where it is.
        assert_eq!(before(&c, &[10, 5000]), 0);
        assert_eq!(before(&c, &[10, 5000, 10]), 2);
    }

    #[test]
    fn what_is_old_goes_once_there_is_enough_of_it() {
        let mut all = vec![Msg::User("the task".into())];
        let c = setting(1000, false, 2);
        for n in 1..=3 {
            all.extend(turn(n, 300));
            assert_eq!(old(&c, &all, 1, false, &size), None, "{n}");
        }
        all.extend(turn(4, 300));
        assert_eq!(old(&c, &all, 1, false, &size), Some((1, 5)));
        let (stand, words) = put(&mut all, (1, 5), "short".into());
        assert_eq!((stand, words, all.len()), (2, 3, 7));
        // Only the summary is old: nothing to do again.
        assert_eq!(old(&setting(10, false, 2), &all, 1, true, &size), None);
        all.extend(turn(5, 600));
        assert_eq!(old(&c, &all, 1, true, &size), Some((1, 5)));
    }

    #[test]
    fn turns_are_counted_since_the_last_summary() {
        let c = setting(3, true, 1);
        let mut all = vec![Msg::User("the task".into())];
        (1..=3).for_each(|n| all.extend(turn(n, 1)));
        assert_eq!(old(&c, &all, 1, false, &size), None);
        all.extend(turn(4, 1));
        assert_eq!(old(&c, &all, 1, false, &size), Some((1, 7)));
        put(&mut all, (1, 7), "s".into());
        assert_eq!(old(&c, &all, 1, true, &size), None);
        (5..=6).for_each(|n| all.extend(turn(n, 1)));
        assert_eq!(old(&c, &all, 1, true, &size), None);
        all.extend(turn(7, 1));
        assert_eq!(old(&c, &all, 1, true, &size), Some((1, 9)));
    }

    #[test]
    fn what_people_said_stays_word_for_word() {
        let mut all = vec![Msg::User("the task".into())];
        all.extend(turn(1, 5));
        all.push(Msg::User("only in Lyon".into()));
        all.extend(turn(2, 5));
        all.push(Msg::User("and in May".into()));
        all.extend(turn(3, 5));
        assert_eq!(put(&mut all, (1, 7), "short".into()), (3, 3));
        assert_eq!(all.len(), 6);
        assert!(matches!(&all[2], Msg::ToolResults(r) if r[0].content == "short"));
        assert!(matches!(&all[3], Msg::User(s) if s == "only in Lyon\n\nand in May"));
    }
}
