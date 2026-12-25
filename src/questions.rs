//! What a `remote` agent asks while it is at a task (`questions: reply`).
//!
//! An agent of another program may need to know something before it can go
//! on: which size, whose signature. Its task there waits, and says what for
//! (`input-required` in Agent2Agent, an open question in a run of another
//! Leash server). The question is put to a workflow of this program, as a
//! model's call of a tool would be: it is journaled, may wait for a person
//! for days, and is not asked twice by a process that died. What the
//! workflow returns is sent to the same task, which goes on.
use crate::ast::{File, Param, Task, Type, Workflow};
use crate::host::{Msg, ToolCall, Turn};
use serde_json::{json, Value};

/// Questions one attempt answers.
pub const MOST: u32 = 12;

/// Where the answer comes from: the workflow, by the name the agent's call
/// has, and its inputs for the question and the words it is answered with.
#[derive(Debug, Clone, PartialEq)]
pub struct Asked {
    pub tool: String,
    pub question: String,
    pub choices: Option<String>,
}

impl Asked {
    pub fn call(&self, question: &str, choices: &Value) -> Value {
        let mut args = json!({self.question.as_str(): question});
        if let Some(c) = &self.choices {
            args[c.as_str()] = match choices {
                Value::Array(_) => choices.clone(),
                _ => json!([]),
            };
        }
        args
    }
}

/// What the turn before asked (its `raw`), and what came of it: the answer,
/// or why there is none. `None` when the last turn asked nothing.
pub fn answer<'m>(
    messages: &'m [Msg],
    asked: Option<&Asked>,
) -> Option<(&'m Value, Result<&'m str, &'m str>)> {
    let tool = &asked?.tool;
    let at = messages
        .iter()
        .rposition(|m| matches!(m, Msg::Assistant { .. }))?;
    let Msg::Assistant { raw, calls, .. } = &messages[at] else {
        return None;
    };
    let call = calls.iter().find(|c| c.name == *tool)?;
    let of = |m: &'m Msg| match m {
        Msg::ToolResults(rs) => rs.iter().find(|r| r.id == call.id),
        _ => None,
    };
    let r = messages[at + 1..].iter().find_map(of)?;
    let said = r.content.as_str();
    Some((raw, if r.is_error { Err(said) } else { Ok(said) }))
}

/// A question, as the turn that brought it: a call of the workflow that
/// answers. `raw` is what the next turn needs to find the task again.
pub fn turn(asked: &Asked, question: &str, choices: &Value, id: &str, raw: Value) -> Turn {
    Turn {
        calls: vec![ToolCall {
            id: id.to_string(),
            name: asked.tool.clone(),
            args: asked.call(question, choices),
        }],
        raw,
        ..Default::default()
    }
}

/// Why one more question is not answered: as many were as there may be.
pub fn too_many(messages: &[Msg], asked: &Asked) -> Option<String> {
    let of = |m: &&Msg| matches!(m, Msg::Assistant { calls, .. } if calls.iter().any(|c| c.name == asked.tool));
    let n = messages.iter().filter(of).count() as u32;
    (n >= MOST).then(|| format!("asked more than {MOST} questions and handed in nothing"))
}

/// The inputs of the workflow that a question fills in, those the program
/// gives left out. `Err` says what stands in the way.
pub fn asked(f: &File, t: &Task) -> Option<Result<Asked, String>> {
    let name = t.questions.as_ref()?;
    let form = format!("`workflow {name}(question: Text) -> Text {{ ... }}`");
    let Some(w) = f.offered_workflow(name) else {
        return Some(Err(format!(
            "`questions: {name}` names a workflow of the program, which is given what the agent asks and returns the answer: {form}"
        )));
    };
    Some(inputs(w, t, name).map_err(|m| format!("`questions: {name}`: {m}: {form}")))
}

fn inputs(w: &Workflow, t: &Task, name: &str) -> Result<Asked, String> {
    let given = |p: &Param| {
        let mut own = t.fixed.iter().filter(|x| x.tool == *name);
        own.any(|x| x.args.iter().any(|(n, _)| *n == p.name))
    };
    let open: Vec<&Param> = w.params.iter().filter(|p| !given(p)).collect();
    let choices = open
        .iter()
        .find(|p| p.name == "choices" && p.ty == Type::List(Box::new(Type::Text)));
    let Some(question) = open.iter().find(|p| p.ty == Type::Text) else {
        return Err("it has no input that is a `Text`, for the question to go in".into());
    };
    let left = open.iter().find(|p| {
        p.default.is_none() && p.name != question.name && choices.is_none_or(|c| c.name != p.name)
    });
    if let Some(p) = left {
        return Err(format!(
            "nothing gives it its `{}` (`questions: {name}({}: ...)`), and what the agent asks is its `{}`",
            p.name, p.name, question.name
        ));
    }
    if w.out_type != Type::Text {
        return Err("it returns the answer, a `Text`".into());
    }
    Ok(Asked {
        tool: name.into(),
        question: question.name.clone(),
        choices: choices.map(|p| p.name.clone()),
    })
}
