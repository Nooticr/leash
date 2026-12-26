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

use crate::ast::*;
use crate::host::{EarlierCall, Msg, ToolSpec};
use serde_json::{json, Value};
use std::collections::HashMap;

/// The tool a model hands the task over with.
pub const TOOL: &str = "hand_over";
/// How many times a task changes hands when it does not say.
pub const MOST: u32 = 8;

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

/// What a task that changes hands is refused for.
pub fn wrong(f: &File, t: &Task) -> Vec<String> {
    let Some(h) = &t.hands else { return vec![] };
    let word = word(h);
    let mut out = vec![];
    if h.to.is_empty() {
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
    if let Some(a) = (t.by.as_ref().filter(|b| !b.handed)).and_then(|b| f.agent(&b.name)) {
        if let Some(why) = cannot(a, false) {
            out.push(format!(
                "`{word}`: the task begins with `{}`, {why}",
                a.name
            ));
        }
    }
    out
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

/// The tool that hands the task to one of these, as its model is told of it.
pub fn spec(f: &File, h: &Hands, to: &[String], left: u32) -> ToolSpec {
    let mut who = String::new();
    for n in to {
        let can = f.agent(n).map(|a| a.can.join(", ")).unwrap_or_default();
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
    pub said: Vec<Said>,
}

/// One turn of it, or what a person told it meanwhile.
#[derive(Debug, Clone)]
pub struct Said {
    pub person: bool,
    pub text: String,
    pub calls: Vec<EarlierCall>,
}

/// The stretches of a task that ended in other hands, since it last went up
/// to another agent (`escalate to` begins anew): from the events of its step.
pub fn legs<'e>(events: impl IntoIterator<Item = &'e Value>) -> Vec<Leg> {
    let mut out: Vec<Leg> = vec![];
    for e in events {
        match e["kind"].as_str().unwrap_or("") {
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
                    said: d["said"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(said)
                        .collect(),
                });
            }
            _ => {}
        }
    }
    out
}

/// The words of people (by their place among the run's) that stand in what
/// `me` reads of these stretches: those told to whoever had the task then,
/// or in a talk that one leads, to `me` itself.
pub fn stands<'e>(events: impl IntoIterator<Item = &'e Value>, me: &str, led: bool) -> Vec<u64> {
    let (mut all, mut now) = (vec![], vec![]);
    for e in events {
        let d = &e["data"];
        match e["kind"].as_str().unwrap_or("") {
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
fn say(out: &mut Vec<Msg>, theirs: bool, said: &str) {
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

/// Puts what was said before `me` has the task after its own message, and
/// the words that put it in its hands. `last`: it can go to nobody from here.
///
/// Handed over, the whole of it is read as one conversation, whoever spoke.
/// In a talk that one leads, each reads what the others said on their floor,
/// as said to it, and what it looked up itself.
pub fn before(out: &mut Vec<Msg>, legs: &[Leg], led: bool, me: &str, last: bool) {
    let Some(end) = legs.last() else { return };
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
            (true, _) => say(out, own, &as_said(&leg.why)),
            (false, true) if own => say(out, true, &format!("(to {}) {}", leg.to, leg.why)),
            (false, true) => say(
                out,
                false,
                &format!("({}, to {}) {}", leg.by, leg.to, leg.why),
            ),
            (false, false) => say(
                out,
                true,
                &format!("({} hands this to {}) {}", leg.by, leg.to, leg.why),
            ),
        }
    }
    let mut now = match (led, end.back) {
        (true, false) => format!("You are {me}, and {} gives you the floor. What stands above was said before. Answer in words, as {me}: what you write is what the others read.", end.by),
        (true, true) => format!("You are {me}, and it is your turn again."),
        (false, _) => format!("You are {me}, and this task is yours now: {} handed it to you. What stands above was said and done before. Go on from there: what is done is not done again.", end.by),
    };
    match (led, end.back, last) {
        (true, false, _) => {}
        (true, true, false) => now.push_str(" Give the floor to somebody, or finish the task."),
        (true, true, true) => now.push_str(" Nobody has the floor after this: finish the task."),
        (false, _, true) => now.push_str(" It cannot be handed on: finish it."),
        (false, _, false) => {}
    }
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
