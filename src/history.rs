//! `history:` in a task (SPEC §2, *What was said before*): the turns of a
//! conversation, sent to the model as the messages they were, before the
//! task's own.

use crate::ast::{File, Type};
use crate::host::{EarlierCall, Msg};
use serde_json::Value;

/// What stands before an answer that answers nothing the model is shown:
/// several models refuse a conversation the agent begins.
const BEFORE: &str = "(What was said before this is not shown.)";

/// What stands before the calls an agent made in an earlier turn.
const CALLED: &str = "(What you called then, before you answered:)";

/// Who says it, in a record of a conversation.
const ROLES: [&str; 2] = ["user", "assistant"];

/// The side a message is on, as every provider names it.
pub fn side(agent: bool) -> &'static str {
    ROLES[usize::from(agent)]
}

fn is_text(t: &Type) -> bool {
    match t {
        Type::Optional(inner) => **inner == Type::Text,
        t => *t == Type::Text,
    }
}

/// Why a list of these is no conversation; none if it is one: records that
/// hold what was said and what was answered (`user`, `assistant`: a
/// session's turns), or who says it and what (`role`, `text`).
pub fn problem(ty: &Type, f: &File) -> Option<String> {
    let takes = "it takes a list of what was said, oldest first: records with `user: Text` and `assistant: Text` (as the turns of a session are), or with `role` (one of \"user\", \"assistant\") and `text: Text`";
    let Type::List(item) = ty else {
        return Some(takes.into());
    };
    let Type::Named(name) = &**item else {
        return Some(takes.into());
    };
    let Some(d) = f.type_decl(name).filter(|d| !d.fields.is_empty()) else {
        return Some(takes.into());
    };
    let field = |n: &str| d.fields.iter().find(|(f, _)| f == n).map(|(_, t)| t);
    if let (Some(user), Some(assistant)) = (field("user"), field("assistant")) {
        return (!is_text(user) || !is_text(assistant))
            .then(|| format!("{takes}; in `{name}` they are not both texts"));
    }
    let (Some(role), Some(text)) = (field("role"), field("text")) else {
        return Some(format!("{takes}; `{name}` has neither"));
    };
    if !is_text(text) {
        return Some(format!("{takes}; in `{name}` the `text` is not one"));
    }
    let choices = match role {
        Type::Named(r) => f.type_decl(r).map(|d| d.choices.clone()),
        _ => None,
    };
    match choices.filter(|c| !c.is_empty()) {
        Some(c) if c.iter().all(|c| ROLES.contains(&c.as_str())) => None,
        _ => Some(format!(
            "{takes}; the `role` of `{name}` may be something else: give it a type of these two (`type Side = \"user\" | \"assistant\"`, then `role: Side`)"
        )),
    }
}

/// The messages: what was said, in turn. Two of the same side running are
/// one, as some models are not made to read them otherwise; what the user
/// said last, with nothing answered, is given apart, to stand at the head of
/// the task's own message.
pub fn messages(v: &Value) -> (Vec<Msg>, Option<String>) {
    let mut said: Vec<(bool, String, Vec<EarlierCall>)> = vec![];
    let mut add = |agent: bool, v: &Value, calls: Vec<EarlierCall>| {
        let Some(text) = v.as_str().filter(|t| !t.trim().is_empty()) else {
            return;
        };
        match said.last_mut() {
            Some((by, all, before)) if *by == agent && before.is_empty() => {
                all.push_str("\n\n");
                all.push_str(text);
                *before = calls;
            }
            _ => said.push((agent, text.to_string(), calls)),
        }
    };
    for turn in v.as_array().into_iter().flatten() {
        match turn["role"].as_str() {
            Some(role) => add(role == "assistant", &turn["text"], vec![]),
            None => {
                let user = turn["user"].as_str().unwrap_or("").trim_end();
                let kept = turn["calls"].as_str().filter(|c| !c.trim().is_empty());
                match (kept, kept.and_then(crate::work::calls_kept)) {
                    (_, Some((left_out, calls))) => {
                        let mut said = match user {
                            "" => BEFORE.to_string(),
                            user => user.to_string(),
                        };
                        if left_out > 0 {
                            said.push_str(&format!(
                                "\n\n(The first {left_out} of the calls you made then are left out here.)"
                            ));
                        }
                        add(false, &Value::String(said), calls)
                    }
                    // The program's own words of them. What its tools
                    // answered came to it from that side too.
                    (Some(calls), None) => {
                        let said = format!("{user}\n\n{CALLED}\n{calls}");
                        add(false, &Value::String(said.trim_start().to_string()), vec![])
                    }
                    (None, _) => add(false, &turn["user"], vec![]),
                }
                add(true, &turn["assistant"], vec![]);
            }
        }
    }
    let last = match said.last() {
        Some((false, ..)) => said.pop().map(|(_, text, calls)| whole(&text, &calls)),
        _ => None,
    };
    if said.first().is_some_and(|(agent, ..)| *agent) {
        said.insert(0, (false, BEFORE.into(), vec![]));
    }
    let said = said
        .into_iter()
        .map(|(agent, text, calls)| Msg::Earlier { agent, text, calls });
    (said.collect(), last)
}

/// What was said, and what the agent called then, in one text: for whoever is
/// sent words alone.
pub fn whole(text: &str, calls: &[EarlierCall]) -> String {
    let mut out = text.to_string();
    for (i, c) in calls.iter().enumerate() {
        if i == 0 {
            out.push_str(&format!("\n\n{CALLED}"));
        }
        let how = if c.failed { "failed," } else { "answered" };
        let answer = Value::from(c.answer.as_str());
        out.push_str(&format!("\n- {} with {}: {how} {answer}", c.tool, c.args));
    }
    out
}

/// The name a call of an earlier turn goes back to its provider by: the
/// tool's own, in the letters a provider takes.
pub fn name_of(tool: &str) -> String {
    let own = tool.rsplit('.').next().unwrap_or(tool);
    let letter = |c: char| match c.is_ascii_alphanumeric() || c == '_' || c == '-' {
        true => c,
        false => '_',
    };
    own.chars().take(64).map(letter).collect()
}

/// The id of the `i`th call of the `m`th message, which its answer names.
pub fn id_of(m: usize, i: usize) -> String {
    format!("earlier_{m}_{i}")
}

/// The task's own message, the first the engine writes.
pub fn opening(messages: &mut [Msg]) -> Option<&mut String> {
    messages.iter_mut().find_map(|m| match m {
        Msg::User(t) => Some(t),
        _ => None,
    })
}

/// Its place among the messages.
pub fn opens_at(messages: &[Msg]) -> usize {
    messages
        .iter()
        .position(|m| matches!(m, Msg::User(_)))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn shown(v: Value) -> (Vec<String>, Option<String>) {
        let (all, last) = messages(&v);
        let all = all.iter().map(|m| match m {
            Msg::Earlier { agent, text, calls } => {
                format!("{}: {}", if *agent { "a" } else { "u" }, whole(text, calls))
            }
            _ => unreachable!(),
        });
        (all.collect(), last)
    }

    #[test]
    fn the_sides_alternate_and_the_user_begins() {
        let (all, last) = shown(json!([
            {"user": "Hi", "assistant": "Hello"},
            {"user": "Two?", "assistant": ""},
            {"user": "Yes?", "assistant": "Yes."},
        ]));
        assert_eq!(all, ["u: Hi", "a: Hello", "u: Two?\n\nYes?", "a: Yes."]);
        assert_eq!(last, None);
        let (all, last) = shown(json!([
            {"role": "assistant", "text": "Welcome."},
            {"role": "user", "text": "Hi"},
            {"role": "user", "text": "There?"},
        ]));
        assert_eq!(all, [&format!("u: {BEFORE}"), "a: Welcome."]);
        assert_eq!(last.as_deref(), Some("Hi\n\nThere?"));
        assert_eq!(shown(json!([])), (vec![], None));
        assert_eq!(shown(json!([{"user": null, "assistant": null}])).0.len(), 0);
    }
}
