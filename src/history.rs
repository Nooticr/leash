//! `history:` in a task (SPEC §2, *What was said before*): the turns of a
//! conversation, sent to the model as the messages they were, before the
//! task's own.

use crate::ast::{File, Type};
use crate::host::{EarlierCall, Msg};
use serde_json::{json, Value};

/// What stands before an answer that answers nothing the model is shown:
/// several models refuse a conversation the agent begins. (The agent did
/// begin it, or what came before was left out: it holds for both.)
const BEFORE: &str = "(The conversation, from here on:)";

/// In the place of words, where a turn is kept with none before what the
/// agent called.
const NO_WORDS: &str = "(No words are kept of this turn.)";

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
    // What was called then: as a session keeps it, or as `work(t)` gives it.
    let calls = |t: &Type| match t {
        Type::Optional(t) => matches!(**t, Type::Text) || is_calls(t),
        t => is_text(t) || is_calls(t),
    };
    if field("calls").is_some_and(|t| !calls(t)) {
        return Some(format!(
            "what was called in a turn is a text (`calls: Text?`, as `work(t).called` gives it) or the calls themselves (`calls: List<TaskCall>`, as `work(t).calls` does), and in `{name}` it is something else"
        ));
    }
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

/// `List<TaskCall>`.
fn is_calls(t: &Type) -> bool {
    matches!(t, Type::List(item) if matches!(&**item, Type::Named(n) if n == crate::work::CALL))
}

/// The calls a record holds: read back, with how many before them were left
/// out, or the words a program put in their place.
enum Called {
    None,
    Read(usize, Vec<EarlierCall>),
    Words(String),
}

fn called(v: &Value) -> Called {
    if let Some(all) = v.as_array() {
        let text = |c: &Value, k: &str| c[k].as_str().unwrap_or("").to_string();
        let one = |c: &Value| EarlierCall {
            tool: text(c, "tool"),
            args: serde_json::from_str(&text(c, "input")).unwrap_or_else(|_| json!({})),
            answer: text(c, "answer"),
            failed: c["ok"] != true,
        };
        return match all.is_empty() {
            true => Called::None,
            false => Called::Read(0, all.iter().map(one).collect()),
        };
    }
    match v.as_str().filter(|c| !c.trim().is_empty()) {
        None => Called::None,
        Some(kept) => match crate::work::calls_kept(kept) {
            Some((left_out, calls)) => Called::Read(left_out, calls),
            None => Called::Words(kept.to_string()),
        },
    }
}

fn left_out_said(n: usize) -> String {
    match n {
        0 => String::new(),
        n => format!("\n\n(The first {n} of the calls you made then are left out here.)"),
    }
}

/// What was said by somebody with a name, as another reads it.
fn named(who: &str, text: &str) -> Value {
    Value::from(match text.trim() {
        "" => String::new(),
        _ => format!("{who}: {}", text.trim_end()),
    })
}

/// A turn as the agent `me` reads it: under the name of who spoke, where the
/// turn says it (`from`), and what another agent answered (`by`) on the side
/// of those it listens to. What that one called is its own.
fn heard(turn: &Value, me: &str) -> Option<[Value; 2]> {
    let who = |k: &str| turn[k].as_str().filter(|w| !w.trim().is_empty());
    let (from, by) = (who("from"), who("by").filter(|by| *by != me));
    if turn["role"].is_string() || (from, by) == (None, None) {
        return None;
    }
    let said = |k: &str| turn[k].as_str().unwrap_or("");
    let mut own = turn.clone();
    if let Some(from) = from {
        own["user"] = named(from, said("user"));
    }
    let mut other = Value::Null;
    if let Some(by) = by {
        other = json!({"role": ROLES[0], "text": named(by, said("assistant"))});
        own["assistant"] = Value::Null;
        own["calls"] = Value::Null;
    }
    Some([own, other])
}

/// The messages: what was said, in turn, as the agent `me` reads it. Two of
/// the same side running are one, as some models are not made to read them
/// otherwise; what the user said last, with nothing answered, is given apart,
/// to stand at the head of the task's own message.
pub fn messages(v: &Value, me: &str) -> (Vec<Msg>, Option<String>) {
    let all = v.as_array().into_iter().flatten();
    let heard: Vec<Value> = all
        .flat_map(|turn| match heard(turn, me) {
            Some(two) => two.into_iter().filter(|t| !t.is_null()).collect(),
            None => vec![turn.clone()],
        })
        .collect();
    of_turns(&heard)
}

fn of_turns(turns: &[Value]) -> (Vec<Msg>, Option<String>) {
    let mut said: Vec<(bool, String, Vec<EarlierCall>)> = vec![];
    let mut add = |agent: bool, v: &Value, calls: Vec<EarlierCall>| {
        let text = v.as_str().unwrap_or("");
        // An agent may have called without a word.
        if text.trim().is_empty() && (calls.is_empty() || !agent) {
            return;
        }
        match said.last_mut() {
            Some((by, all, before)) if *by == agent && before.is_empty() => {
                if !text.trim().is_empty() {
                    all.push_str("\n\n");
                    all.push_str(text);
                }
                *before = calls;
            }
            _ => said.push((agent, text.to_string(), calls)),
        }
    };
    for turn in turns {
        match turn["role"].as_str() {
            Some(role) => {
                let agent = role == "assistant";
                let text = turn["text"].as_str().unwrap_or("").trim_end();
                match called(&turn["calls"]) {
                    Called::None => add(agent, &turn["text"], vec![]),
                    // An agent's calls came with its words, a person's with
                    // the answer they were made for.
                    Called::Read(left_out, calls) => {
                        let text = match (text, agent) {
                            ("", false) => NO_WORDS,
                            (text, _) => text,
                        };
                        let said = format!("{text}{}", left_out_said(left_out));
                        add(agent, &Value::String(said.trim_start().to_string()), calls)
                    }
                    Called::Words(calls) => {
                        let said = format!("{text}\n\n{CALLED}\n{calls}");
                        add(agent, &Value::String(said.trim_start().to_string()), vec![])
                    }
                }
            }
            None => {
                let user = turn["user"].as_str().unwrap_or("").trim_end();
                match called(&turn["calls"]) {
                    Called::Read(left_out, calls) => {
                        let user = match user {
                            "" => NO_WORDS,
                            user => user,
                        };
                        let said = format!("{user}{}", left_out_said(left_out));
                        add(false, &Value::String(said), calls)
                    }
                    // The program's own words of them. What its tools
                    // answered came to it from that side too.
                    Called::Words(calls) => {
                        let said = format!("{user}\n\n{CALLED}\n{calls}");
                        add(false, &Value::String(said.trim_start().to_string()), vec![])
                    }
                    Called::None => add(false, &turn["user"], vec![]),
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

    fn shown(v: Value) -> (Vec<String>, Option<String>) {
        let (all, last) = messages(&v, "me");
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
        // What the agent said and called in one turn of several.
        let look =
            json!([{"tool": "house.look", "input": "{\"at\":1}", "answer": "warm", "ok": true}]);
        let (all, _) = messages(
            &json!([
                {"role": "user", "text": "Is it warm?"},
                {"role": "assistant", "text": "I look.", "calls": look},
                {"role": "assistant", "text": "", "calls": "- house.look with {\"at\":2}: failed, \"no\""},
                {"role": "assistant", "text": "It is."},
            ]),
            "me",
        );
        let calls = |m: &Msg| match m {
            Msg::Earlier { agent, text, calls } => {
                let calls: Vec<String> = calls
                    .iter()
                    .map(|c| format!("{}{}{}", c.args, c.answer, c.failed))
                    .collect();
                format!("{agent} {text} {}", calls.join(" "))
            }
            _ => unreachable!(),
        };
        let said: Vec<String> = all.iter().map(calls).collect();
        assert_eq!(
            said,
            [
                "false Is it warm? ",
                "true I look. {\"at\":1}warmfalse",
                "true  {\"at\":2}notrue",
                "true It is. "
            ]
        );
        assert_eq!(shown(json!([])), (vec![], None));
        assert_eq!(shown(json!([{"user": null, "assistant": null}])).0.len(), 0);
    }

    /// Several agents in one conversation: each reads its own answers as its
    /// own, and those of the others as said to it, by name.
    #[test]
    fn what_another_agent_said_is_no_answer_of_this_one() {
        let (all, last) = shown(json!([
            {"user": "Write.", "assistant": "A draft.", "by": "writer"},
            {"user": "Look at it.", "assistant": "Too long.", "by": "me", "calls": null},
            {"user": "", "assistant": "Shorter now.", "by": "writer", "calls": "- a.b with {}: answered \"x\""},
            {"user": "Send it", "assistant": "", "from": "ana"},
        ]));
        let first = "u: Write.\n\nwriter: A draft.\n\nLook at it.";
        assert_eq!(all, [first, "a: Too long."]);
        assert_eq!(
            last.as_deref(),
            Some("writer: Shorter now.\n\nana: Send it")
        );
    }
}
