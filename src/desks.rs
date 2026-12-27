//! What an agent brings to the tasks it does, and tasks that change hands.
//!
//! `agent billing { tools: [refund]  knows: [tariffs] }`: the tools and the
//! knowledge are the agent's own, offered to it in every task it does and to
//! nobody else who does the same task. The compiler writes them into the
//! tasks an agent may do, each marked with whose it is (`Task::theirs`,
//! `Knows::of`), so that every rule about what a task is offered, reads and
//! may send sees all that may come together there.
//!
//! `handoffs: [billing, tech] up to 4`: the agent at work may hand the task
//! to one of these, who goes on in the same conversation, having read all of
//! it. `speakers: [critic, writer] up to 10`: the task's agent leads, and
//! gives the floor to one after the other; each says its words, and only the
//! one who leads hands in. An agent that hands over ends its attempt; whoever
//! takes over begins the next with what was said before it.
//!
//! A person may have the floor (`speakers: [critic, manager]`, a role of the
//! program), or give it (`led by manager`): each time a question, whose answer
//! is what they say. A talk that a person leads is over when they say so, and
//! the task's own agent then does the task from what was said.

use crate::ast::*;
use crate::host::{EarlierCall, Msg, ToolSpec};
use serde_json::{json, Value};
use std::collections::HashMap;

/// The tool a model hands the task over with.
pub const TOOL: &str = "hand_over";
/// How many times a task changes hands when it does not say.
pub const MOST: u32 = 8;
/// What a person who leads answers when the talk is over.
pub const FINISH: &str = "finish";
/// Words of an answer that mean something else already: whoever goes by one
/// cannot be picked by a person.
const ANSWERS: [&str; 5] = ["provide", "approve", "reject", "retry", "abort"];

/// The agents that may do a task, by name; none of it: any of the program.
type May = Option<Vec<String>>;

fn named(r: &AgentRef) -> May {
    (!r.handed && r.path.is_empty()).then(|| vec![r.name.clone()])
}

fn join(a: &mut May, b: May) {
    match (a.as_mut(), b) {
        (Some(all), Some(more)) => {
            for n in more {
                if !all.contains(&n) {
                    all.push(n);
                }
            }
        }
        (_, None) => *a = None,
        (None, _) => {}
    }
}

fn ups(acts: &[Action]) -> impl Iterator<Item = &AgentRef> {
    acts.iter().filter_map(|x| match x {
        Action::Escalate(r) => Some(r),
        _ => None,
    })
}

struct Brings {
    tools: Vec<String>,
    knows: Vec<Knows>,
}

struct Writing<'a> {
    brings: &'a HashMap<String, Brings>,
    /// Whom each agent hands a failed task up to, itself.
    after: &'a HashMap<String, May>,
    /// The agents of whoever runs a task that is a workflow of its own.
    runners: HashMap<String, May>,
    write: bool,
}

impl Writing<'_> {
    /// These, and whom each of them hands a task up to, as far as that goes.
    fn with_ups(&self, mut who: May) -> May {
        let mut i = 0;
        while let Some(n) = who.as_ref().and_then(|all| all.get(i)).cloned() {
            join(
                &mut who,
                self.after.get(&n).cloned().unwrap_or(Some(vec![])),
            );
            i += 1;
        }
        who
    }

    fn body(&mut self, b: &mut Body, first: &May, around: &May) {
        let first = b.agents.first().map(named).unwrap_or(first.clone());
        let mut around = around.clone();
        for h in &b.hooks {
            if let Hook::OnFail(acts, _) = h {
                ups(acts).for_each(|r| join(&mut around, named(r)));
            }
        }
        self.steps(&mut b.steps, &first, &around);
    }

    fn steps(&mut self, steps: &mut [Step], first: &May, around: &May) {
        for s in steps {
            match s {
                Step::Task(t) if self.write => {
                    let mut who = t.by.as_ref().map(named).unwrap_or(first.clone());
                    join(&mut who, around.clone());
                    let to = t.hands.iter().flat_map(|h| &h.to);
                    let up = t.on_fail.iter().flat_map(|acts| ups(acts));
                    to.chain(up).for_each(|r| join(&mut who, named(r)));
                    let who = self.with_ups(who);
                    self.bring(t, who);
                }
                Step::Task(_) => {}
                Step::Workflow(w) => self.body(&mut w.body, first, around),
                Step::Run(r) if !self.write => {
                    let its = self.runners.entry(r.target.clone()).or_insert(Some(vec![]));
                    join(its, first.clone());
                    join(its, around.clone());
                }
                other => {
                    for b in other.blocks_mut() {
                        self.steps(b, first, around);
                    }
                }
            }
        }
    }

    fn bring(&self, t: &mut Task, who: May) {
        let mut all: Vec<(&String, &Brings)> = self.brings.iter().collect();
        all.sort_by_key(|(n, _)| *n);
        for (name, brings) in all {
            if who.as_ref().is_some_and(|w| !w.contains(name)) {
                continue;
            }
            for tool in &brings.tools {
                match t.theirs.iter_mut().find(|(n, _)| n == tool) {
                    Some((_, who)) if who.contains(name) => {}
                    Some((_, who)) => who.push(name.clone()),
                    // The task's own: whoever does it has it.
                    None if t.tools.contains(tool) => {
                        match t.both.iter_mut().find(|(n, _)| n == tool) {
                            Some((_, who)) if who.contains(name) => {}
                            Some((_, who)) => who.push(name.clone()),
                            None => t.both.push((tool.clone(), vec![name.clone()])),
                        }
                    }
                    None => {
                        t.tools.push(tool.clone());
                        t.theirs.push((tool.clone(), vec![name.clone()]));
                    }
                }
            }
            for k in &brings.knows {
                let has =
                    |x: &Knows| x.source == k.source && x.of.as_ref().is_none_or(|of| of == name);
                if !t.kept.knows.iter().any(has) {
                    t.kept.knows.push(Knows {
                        of: Some(name.clone()),
                        ..k.clone()
                    });
                }
            }
        }
    }
}

/// Writes what each agent brings into the tasks it may do. A second reading
/// finds it there.
pub fn apply(file: &mut File) {
    let mut brings = HashMap::new();
    for a in &file.agents {
        // One that names nothing is said where the agent is checked.
        let whole = |n: &str| {
            file.tools
                .iter()
                .any(|e| Some(e.name.as_str()) == set_of_every(n))
        };
        let known = |n: &&String| file.full_tool(n).is_some() || whole(n);
        let tools: Vec<String> = a.tools.iter().filter(known).cloned().collect();
        let knows = a.knows.iter();
        let knows: Vec<Knows> = knows
            .filter(|k| file.knowledge_of(&k.source).is_some())
            .cloned()
            .collect();
        if !tools.is_empty() || !knows.is_empty() {
            brings.insert(a.name.clone(), Brings { tools, knows });
        }
    }
    if brings.is_empty() {
        return;
    }
    let after = file.agents.iter().map(|a| {
        let mut up = Some(vec![]);
        for r in a.on_fail.iter().flat_map(|(acts, _)| ups(acts)) {
            join(&mut up, named(r));
        }
        (a.name.clone(), up)
    });
    let after = after.collect();
    let mut w = Writing {
        brings: &brings,
        after: &after,
        runners: HashMap::new(),
        write: false,
    };
    for write in [false, true] {
        w.write = write;
        for wf in &mut file.workflows {
            // One that an agent wrote has the tools of the task it was
            // written in, whoever does its tasks.
            if wf.line >= crate::made::SPAN {
                continue;
            }
            // A task of its own is done by the agent it names, else by the
            // one of whoever runs it.
            let first = match (wf.from_task, w.runners.get(&wf.name)) {
                (true, Some(Some(who))) if !who.is_empty() => Some(who.clone()),
                _ => None,
            };
            w.body(&mut wf.body, &first, &Some(vec![]));
        }
    }
}

/// What an agent brings that it cannot: `(line, why)`. What is named is
/// looked up where the agent is checked.
pub fn cannot_bring(a: &AgentDecl) -> Option<String> {
    let what = match (a.tools.is_empty(), a.knows.is_empty()) {
        (true, true) => return None,
        (false, _) => format!("tools: [{}]", a.tools.join(", ")),
        (true, false) => format!("knows: [{}]", a.knows[0].source),
    };
    let why = if a.provider == "remote" {
        "a remote agent works with its own tools, on its own side"
    } else if a.does.is_some() {
        "its model does not answer in words, and calls nothing"
    } else if a.quarantined && !a.tools.is_empty() {
        "a quarantined agent has no tool"
    } else if a.no_tools && !a.tools.is_empty() {
        "it says `tools: none` too"
    } else {
        return None;
    };
    Some(format!("agent `{}`: `{what}` cannot be: {why}", a.name))
}

/// What is wrong with who may hand the task to whom. `first`: who has it
/// first, where that is known.
fn unlinked(h: &Hands, first: Option<&str>) -> Vec<String> {
    let mut out = vec![];
    let name = |i: usize| h.to[i].spelled();
    for (i, l) in h.links.iter().enumerate() {
        let to = name(l.to);
        let Some(from) = l.from.as_ref().map(AgentRef::spelled) else {
            continue;
        };
        if from == to {
            out.push(format!("`{from} -> {to}` hands the task to who has it"));
        }
        let same = |x: &&Link| x.to == l.to && x.from.as_ref().is_some_and(|x| x.spelled() == from);
        if h.links[..i].iter().any(|x| same(&x)) {
            out.push(format!("`handoffs` says `{from} -> {to}` twice"));
        }
    }
    // One that a value holds may be any agent: who has the task is not known.
    let known = |r: &AgentRef| !r.handed && r.path.is_empty();
    let from = h.links.iter().filter_map(|l| l.from.as_ref());
    let Some(first) = first.filter(|_| h.to.iter().chain(from).all(known)) else {
        return out;
    };
    let mut have = vec![first.to_string()];
    let mut i = 0;
    while let Some(who) = have.get(i).cloned() {
        for l in &h.links {
            let may = l.from.as_ref().is_none_or(|f| f.name == who);
            if may && !have.contains(&h.to[l.to].name) {
                have.push(h.to[l.to].name.clone());
            }
        }
        i += 1;
    }
    let mut never: Vec<&str> = vec![];
    for l in &h.links {
        for n in l.from.iter().chain([&h.to[l.to]]).map(|r| r.name.as_str()) {
            if !have.iter().any(|x| x == n) && !never.contains(&n) {
                never.push(n);
            }
        }
    }
    for n in never {
        out.push(format!(
            "the task never comes to `{n}`: it begins with `{first}`, and by these `handoffs` nobody who has it may hand it to `{n}`"
        ));
    }
    out
}

/// What a task that changes hands is refused for. `first`: who does it where
/// it does not say.
pub fn wrong(f: &File, t: &Task, first: Option<&str>) -> Vec<String> {
    let Some(h) = &t.hands else { return vec![] };
    let word = word(h);
    let first = match &t.by {
        Some(b) if b.handed || !b.path.is_empty() => None,
        Some(b) => Some(b.name.as_str()),
        None => first,
    };
    let mut out = match h.links.is_empty() {
        true => vec![],
        false => unlinked(h, first),
    };
    let leads = h.leader.as_ref().map(|(role, _)| role.as_str());
    if h.to.is_empty() && h.people.is_empty() {
        out.push(match h.led {
            true => "`speakers: []` names nobody to give the floor to".to_string(),
            false => "`handoffs: []` names nobody to hand the task to".to_string(),
        });
    }
    if t.best.is_some() {
        out.push(format!("`{word}` and `best of` do not go together: a candidate is written by one agent, apart from the others"));
    }
    if t.reuse.is_some() {
        out.push(format!("`{word}` and `reuse` do not go together: who did it, and what was said, would not be used again"));
    }
    if !t.answer_from.is_empty() {
        out.push(format!("`{word}` and `answer` do not go together: the result is handed in by whoever has the task in the end"));
    }
    for (i, r) in h.to.iter().enumerate() {
        let said = r.spelled();
        if h.to[..i]
            .iter()
            .any(|x| x.name == r.name && x.path == r.path)
        {
            out.push(format!("`{word}` names `{said}` twice"));
        }
        if h.led
            && leads.is_none()
            && t.by
                .as_ref()
                .is_some_and(|b| b.name == r.name && b.path == r.path)
        {
            out.push(format!(
                "`{said}` leads the talk, and is not one of its `speakers`"
            ));
        }
        let Some(a) = f.agent(&r.name).filter(|_| !r.handed) else {
            continue;
        };
        if let Some(why) = cannot(a, h.led) {
            out.push(format!("`{word}` names `{said}`, {why}"));
        }
    }
    for (i, (role, _)) in h.people.iter().enumerate() {
        if h.people[..i].iter().any(|(r, _)| r == role) {
            out.push(format!(
                "`{word}` names `{role}` twice: name its people once, `{role}(ana, bo)`"
            ));
        }
        if leads == Some(role) {
            out.push(format!(
                "`{role}` leads the talk, and is not one of its `speakers`: who leads says what they have to say as they give the floor"
            ));
        }
    }
    if let Some(leader) = leads {
        let all = h.to.iter().map(|r| r.name.as_str());
        let all = all.chain(h.people.iter().map(|(r, _)| r.as_str()));
        let taken =
            |n: &&str| *n == FINISH || ANSWERS.contains(n) || crate::people::HANDS.contains(n);
        for n in all.filter(taken) {
            out.push(format!(
                "`{n}` cannot be picked by `{leader}`, who leads: that word is an answer of its own. Give it another name"
            ));
        }
        if h.to.iter().any(|r| r.name == leader) || t.by.as_ref().is_some_and(|b| b.name == leader)
        {
            out.push(format!(
                "`{leader}` is the role that leads and an agent of the talk: nobody could tell one from the other"
            ));
        }
    }
    if let (Some(long), true) = (&h.timeout, h.asked().next().is_none()) {
        out.push(format!(
            "`{word}: [...] timeout {long}` is how long a person is waited for, and nobody but agents takes part: how long an agent has is `within: {long}`"
        ));
    }
    if let Some(a) = (t.by.as_ref().filter(|b| !b.handed)).and_then(|b| f.agent(&b.name)) {
        // Where a person leads, it hands nothing over.
        if let Some(why) = cannot(a, leads.is_some()) {
            out.push(format!(
                "`{word}`: the task begins with `{}`, {why}",
                a.name
            ));
        }
    }
    out
}

/// A role and those of its people that are named: `clerk(case.lead)`.
pub fn spelled(role: &str, people: &[crate::ast::AskedOf]) -> String {
    let of: Vec<&str> = people.iter().map(|p| p.src.as_str()).collect();
    match of.is_empty() {
        true => role.to_string(),
        false => format!("{role}({})", of.join(", ")),
    }
}

/// Everyone the task may go to, as the program names them.
pub fn all(h: &Hands) -> Vec<String> {
    if !h.links.is_empty() {
        let one = |l: &Link| match &l.from {
            Some(from) => format!("{} -> {}", from.spelled(), h.to[l.to].spelled()),
            None => h.to[l.to].spelled(),
        };
        return h.links.iter().map(one).collect();
    }
    let people = h.people.iter().map(|(role, of)| spelled(role, of));
    h.to.iter().map(|r| r.spelled()).chain(people).collect()
}

pub fn word(h: &Hands) -> &'static str {
    match h.led {
        true => "speakers",
        false => "handoffs",
    }
}

/// Why an agent cannot hold a conversation that others go on with. `speaks`:
/// it is given the floor, and hands nothing over itself.
pub fn cannot(a: &AgentDecl, speaks: bool) -> Option<String> {
    if a.provider == "remote" {
        return Some("a remote agent, which is given its task whole and answers once: call it from a task of its own".into());
    }
    if a.does.is_some() {
        return Some("whose model does not answer in words".into());
    }
    if a.no_tools && !speaks {
        return Some("which says `tools: none`, and handing over is a tool".into());
    }
    if a.quarantined {
        return Some("which is `quarantined`: what it read would go with the task".into());
    }
    if a.unrecorded {
        return Some(
            "whose turns are not on record (`record: result`): nobody could go on from them".into(),
        );
    }
    None
}

/// Those a task can go to now, read off the schema of the tool that does it.
pub fn whom(schema: &serde_json::Value) -> Vec<&str> {
    let all = schema["properties"]["to"]["enum"].as_array();
    all.into_iter()
        .flatten()
        .filter_map(|n| n.as_str())
        .collect()
}

/// The tool that hands the task to one of these, as its model is told of it.
pub fn spec(f: &File, h: &Hands, to: &[String], left: u32) -> ToolSpec {
    let mut who = String::new();
    for n in to {
        let can = match f.agent(n) {
            Some(a) => a.can.join(", "),
            None => "a person, who reads the talk and may take their time".to_string(),
        };
        who.push_str(&match can.is_empty() {
            true => format!("\n- {n}"),
            false => format!("\n- {n}: {can}"),
        });
    }
    let times = match left {
        1 => "once more".to_string(),
        n => format!("{n} times more"),
    };
    let (does, why) = match h.led {
        true => (
            format!("Give the floor to one of those below. They read all that was said, and say their words; then it is your turn again. You can do so {times}. Only you hand in the result."),
            "What you want of them now, in a sentence or two.",
        ),
        false => (
            format!("Hand this task to one of those below, when it is theirs to do and not yours. They read all that was said and done here, and go on from there: your part ends. It can change hands {times}."),
            "Why it is theirs, and what is left to do, in a sentence or two.",
        ),
    };
    ToolSpec {
        name: TOOL.into(),
        description: format!("{does}{who}"),
        schema: json!({
            "type": "object",
            "properties": {
                "to": {"type": "string", "enum": to, "description": "Who."},
                "why": {"type": "string", "description": why},
            },
            "required": ["to", "why"],
        }),
    }
}

/// One stretch of a task that changed hands: who had it, what was said and
/// called in it, and how it ended.
#[derive(Debug, Clone)]
pub struct Leg {
    pub by: String,
    pub to: String,
    pub why: String,
    /// The floor was given back: `why` is what was said on it.
    pub back: bool,
    /// A person who led has ended the talk: the task's agent does it now.
    pub ends: bool,
    /// The same, as the log of the task has it: `(editor, to critic) well?`.
    pub line: String,
    pub said: Vec<Said>,
    /// It was a person's, and who that was, where they said it.
    pub person: bool,
    pub who: Option<String>,
    /// Whom it named beside, in the same turn, and why: one has the floor at a
    /// time, and these were not asked.
    pub waits: Vec<(String, String)>,
}

/// One turn of it, or what a person told it meanwhile.
#[derive(Debug, Clone)]
pub struct Said {
    pub person: bool,
    pub text: String,
    pub calls: Vec<EarlierCall>,
}

/// How a task went from one to the other, in a line: who, to whom, and the
/// words. `d`: what `task.handed` says.
pub fn line(d: &Value) -> String {
    let of = |k: &str| d[k].as_str().unwrap_or("").trim();
    let (from, to, why) = (of("from"), of("to"), of("why"));
    let from = match of("who") {
        "" => from.to_string(),
        who => format!("{who}, {from}"),
    };
    let late = d["unanswered"].as_str();
    let said = match (d["back"] == true, d["ends"] == true, late) {
        (true, _, Some(long)) => format!("({from}) (no answer within {long})"),
        (true, _, None) if d["passes"] == true => format!("({from} passes) {why}"),
        (true, _, None) => format!("({from}) {why}"),
        (_, true, Some(long)) => {
            format!("({from}) (has not said within {long} who goes on: the talk ends here)")
        }
        (_, true, None) => format!("({from} ends the talk) {why}"),
        _ => format!("({from}, to {to}) {why}"),
    };
    said.trim().to_string()
}

/// Whether it was a person who had the floor, or who gave it: no attempt of
/// an agent's ended.
pub fn by_person(e: &Value) -> bool {
    e["kind"] == "task.handed" && e["data"]["person"] == true
}

/// The stretches of a task that ended in other hands, since it last went up
/// to another agent (`escalate to` begins anew): from the events of its step.
/// `keeps`: a person led the talk, which is over before the task goes up; it
/// is not held again.
pub fn legs<'e>(events: impl IntoIterator<Item = &'e Value>, keeps: bool) -> Vec<Leg> {
    let mut out: Vec<Leg> = vec![];
    for e in events {
        match e["kind"].as_str().unwrap_or("") {
            "task.escalated" if keeps => {}
            "task.escalated" => out.clear(),
            "task.handed" => {
                let whole = crate::journal::as_it_was(e);
                let d = &whole["data"];
                let of = |d: &Value, k: &str| d[k].as_str().unwrap_or("").to_string();
                let call = |c: &Value| EarlierCall {
                    tool: of(c, "tool"),
                    args: c["args"].clone(),
                    answer: of(c, "answer"),
                    failed: c["failed"] == true,
                };
                let said = |s: &Value| Said {
                    person: s["person"].is_string(),
                    text: match s["person"].is_string() {
                        true => of(s, "person"),
                        false => of(s, "text"),
                    },
                    calls: s["calls"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(call)
                        .collect(),
                };
                out.push(Leg {
                    by: of(d, "from"),
                    to: of(d, "to"),
                    why: of(d, "why").trim().to_string(),
                    back: d["back"] == true,
                    ends: d["ends"] == true,
                    line: line(d),
                    person: d["person"] == true,
                    who: d["who"].as_str().map(String::from),
                    said: d["said"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(said)
                        .collect(),
                    waits: (d["waits"].as_array().into_iter().flatten())
                        .map(|w| (of(w, "to"), of(w, "why")))
                        .collect(),
                });
            }
            _ => {}
        }
    }
    out
}

/// Where the stretches end that are old enough to be summed up, once there is
/// enough of them: a turn of a talk begins as the floor is given, and one of a
/// task that is handed on as it is handed. `size` is what these take.
pub fn old(
    c: &crate::condense::Condense,
    legs: &[Leg],
    size: &dyn Fn(&[Leg]) -> usize,
) -> Option<usize> {
    let gives = |i: &usize| !legs[*i].back && !legs[*i].ends;
    let turns: Vec<usize> = (0..legs.len()).filter(gives).collect();
    let to = *turns.get(turns.len().checked_sub(c.keep.max(1))?)?;
    let long = match c.turns {
        true => turns.len() > c.over,
        false => size(legs) > c.over && size(&legs[..to]) >= c.over / 4,
    };
    (long && to > 0).then_some(to)
}

/// These stretches as a text, for whoever sums them up: what `me` reads of
/// them. The words that people told an agent meanwhile are given apart.
pub fn told_on(legs: &[Leg], me: &str, led: bool) -> (String, Vec<String>) {
    let (mut out, mut people) = (vec![], vec![]);
    for leg in legs {
        for s in leg.said.iter().filter(|_| leg.by == me || !led) {
            if s.person {
                people.push(s.text.clone());
                continue;
            }
            // Its last words, given back, stand in the line below.
            if !s.text.trim().is_empty() && !(leg.back && s.text.trim() == leg.why) {
                out.push(format!("({}) {}", leg.by, s.text.trim()));
            }
            for c in &s.calls {
                let how = if c.failed { "failed" } else { "was answered" };
                let args = crate::expr::one_line(&crate::expr::short(&c.args, 2000));
                out.push(format!(
                    "{} called {} with {args}, which {how}:\n{}",
                    leg.by, c.tool, c.answer
                ));
            }
        }
        out.push(leg.line.clone());
    }
    (out.join("\n\n"), people)
}

/// The words of people (by their place among the run's) that stand in what
/// `me` reads of these stretches: those told to whoever had the task then,
/// or in a talk that one leads, to `me` itself.
pub fn stands<'e>(
    events: impl IntoIterator<Item = &'e Value>,
    me: &str,
    h: &crate::ast::Hands,
) -> Vec<u64> {
    let led = h.led;
    let (mut all, mut now) = (vec![], vec![]);
    for e in events {
        let d = &e["data"];
        match e["kind"].as_str().unwrap_or("") {
            "task.escalated" if h.leader.is_some() => {}
            "task.escalated" => all.clear(),
            "task.told" => now.extend(d["n"].as_u64().map(|n| (n, d["attempt"].clone()))),
            "task.handed" => {
                if !led || d["from"] == me {
                    let its = now.iter().filter(|(_, at)| *at == d["attempt"]);
                    all.extend(its.map(|(n, _)| *n));
                }
                now.clear();
            }
            _ => {}
        }
    }
    all
}

/// Adds what one side said: two messages of the same side running are more
/// than some models are made to read.
pub fn say(out: &mut Vec<Msg>, theirs: bool, said: &str) {
    let said = said.trim();
    if said.is_empty() {
        return;
    }
    match (out.last_mut(), theirs) {
        (Some(Msg::User(last)), false) => last.push_str(&format!("\n\n{said}")),
        (Some(Msg::Earlier { agent, text, calls }), _) if *agent == theirs && calls.is_empty() => {
            text.push_str(&format!("\n\n{said}"))
        }
        _ => out.push(Msg::Earlier {
            agent: theirs,
            text: said.to_string(),
            calls: vec![],
        }),
    }
}

/// As what an agent has the task now. `last`: it can go to nobody from here.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum As {
    /// It is given the floor, and says its words.
    Speaker,
    /// It leads the talk.
    Leader { last: bool },
    /// The talk that a person led is over: it does the task.
    Closer,
    /// The task was handed to it.
    Next { last: bool },
}

/// Whom the leader named in its last turn beside the one who was given the
/// floor: nobody else would tell it that they were never asked.
fn not_asked(legs: &[Leg], me: &str) -> String {
    let last = legs.iter().rev().find(|l| l.by == me && !l.back);
    let waits = last.map_or(&[][..], |l| &l.waits);
    let each: Vec<String> = (waits.iter())
        .map(|(to, why)| format!("{to} ({why})"))
        .collect();
    match each.is_empty() {
        true => String::new(),
        false => format!(
            "One has the floor at a time, and you named others in the same turn who have not been asked: {}. ",
            each.join("; ")
        ),
    }
}

/// Puts what was said before `me` has the task after its own message, and
/// the words that put it in its hands.
///
/// Handed over, the whole of it is read as one conversation, whoever spoke.
/// In a talk that one leads, each reads what the others said on their floor,
/// as said to it, and what it looked up itself.
pub fn before(out: &mut Vec<Msg>, legs: &[Leg], me: &str, now: As) {
    let Some(end) = legs.last() else { return };
    let led = !matches!(now, As::Next { .. });
    for leg in legs {
        let own = leg.by == me;
        let as_said = |s: &str| match own {
            true => s.to_string(),
            false => format!("({}) {s}", leg.by),
        };
        for s in leg.said.iter().filter(|_| own || !led) {
            if s.person {
                say(out, false, &s.text);
                continue;
            }
            // Given back, its last words stand below, as what it said.
            let words = match leg.back && s.text.trim() == leg.why || s.text.trim().is_empty() {
                true => String::new(),
                false => as_said(&s.text),
            };
            match s.calls.is_empty() {
                true => say(out, true, &words),
                false => out.push(Msg::Earlier {
                    agent: true,
                    text: words,
                    calls: s.calls.clone(),
                }),
            }
        }
        match (leg.back, led) {
            (true, _) if own => say(out, true, &leg.why),
            (true, _) => say(out, false, &leg.line),
            (false, true) if own => say(out, true, &format!("(to {}) {}", leg.to, leg.why)),
            (false, true) => say(out, false, &leg.line),
            (false, false) => say(
                out,
                true,
                &format!("({} hands this to {}) {}", leg.by, leg.to, leg.why),
            ),
        }
    }
    let mut now = match now {
        As::Speaker => format!("You are {me}, and {} gives you the floor. What stands above was said before. Answer in words, as {me}: what you write is what the others read.", end.by),
        As::Leader { last } => format!(
            "You are {me}, and it is your turn again. {}{}",
            not_asked(legs, me),
            match last {
                false => "Give the floor to somebody, or finish the task.",
                true => "Nobody has the floor after this: finish the task.",
            }
        ),
        As::Closer => format!("You are {me}, and the talk above is over. Now do the task from what was said in it."),
        As::Next { last } => format!("You are {me}, and this task is yours now: {} handed it to you. What stands above was said and done before. Go on from there: what is done is not done again.{}", end.by, if last { " It cannot be handed on: finish it." } else { "" }),
    };
    match out.last_mut() {
        Some(Msg::User(last)) => last.push_str(&format!("\n\n{now}")),
        // What the others said to it ends in what it is to do.
        Some(Msg::Earlier {
            agent: false,
            text,
            calls,
        }) if calls.is_empty() => {
            now = format!("{text}\n\n{now}");
            out.pop();
            out.push(Msg::User(now));
        }
        _ => out.push(Msg::User(now)),
    }
}

/// The task as one who is given the floor has it: its words are the result,
/// held to nothing, with the tools it brings itself and no other.
pub fn floor(t: &Task) -> Task {
    let mut own = t.clone();
    own.hands = None;
    own.exact = true;
    own.out_name = "said".into();
    own.out_type = Type::Text;
    own.allow_empty = false;
    own.ensures.clear();
    own.fixes.clear();
    own.requires.clear();
    own.answer_from.clear();
    own.example = None;
    own.best = None;
    own.theirs.append(&mut own.both);
    let theirs = &own.theirs;
    own.tools.retain(|n| theirs.iter().any(|(x, _)| x == n));
    own
}
