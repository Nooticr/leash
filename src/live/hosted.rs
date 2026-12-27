//! An agent that Oracle's cloud runs (`provider: remote  interface: oci`):
//! it has its own model, instructions and knowledge there, stands at an
//! endpoint, and is given a task as somebody would write to it. Each task is
//! a session, which the next may go on in (`conversation:`).
//!
//! What it needs from its caller before it goes on are actions: a function
//! of the caller's that it calls, which is a tool of the task here, and a
//! yes to what one of its own tools would do, which `questions:` answers.
//!
//! What stands here was held to Oracle's own library for Python, which names
//! the fields, and to a client of Oracle's that speaks to such agents.

use super::*;
use sha2::{Digest, Sha256};

/// What the address of an endpoint has in it.
pub(crate) const PLACE: &str = "/agentEndpoints/";

const CALLS: &str = "FUNCTION_CALLING";
const ASKS: &str = "HUMAN_APPROVAL";

/// One turn: the task, or what came of the actions that the turn before
/// asked for, and what the agent answers.
pub(super) fn turn(
    host: &LiveHost,
    req: &TurnRequest,
    url: &str,
    headers: &[(&str, String)],
    task: &str,
    out: &str,
) -> Result<Turn, String> {
    let submit = req.tools.iter().find(|t| t.name == "submit");
    let schema = submit.map_or(Value::Null, |t| t.schema["properties"][out].clone());
    let before = req
        .messages
        .iter()
        .rposition(|m| matches!(m, Msg::Assistant { .. }));
    let raw = match before.map(|at| &req.messages[at]) {
        Some(Msg::Assistant { raw, .. }) if raw["oci"].is_string() => raw,
        _ => &Value::Null,
    };
    let results: Vec<_> = (req.messages.iter())
        .skip(before.map_or(0, |at| at + 1))
        .filter_map(|m| match m {
            Msg::ToolResults(rs) => Some(rs),
            _ => None,
        })
        .flatten()
        .collect();
    // The same for a process that died and asks again, and another for each
    // turn: Oracle does what comes under one name once.
    let turns = req
        .messages
        .iter()
        .filter(|m| matches!(m, Msg::Assistant { .. }));
    let named = format!("{}:{}:{}", req.agent.name, req.key, turns.count());
    let once = |what: &str| {
        let sum = Sha256::digest(format!("{named}:{what}"));
        let name: String = sum.iter().take(16).map(|b| format!("{b:02x}")).collect();
        let mut all = headers.to_vec();
        all.push(("opc-retry-token", name));
        all
    };
    let limit = req.agent.timeout.as_deref().and_then(crate::expr::fine_ms);
    let limit = Duration::from_millis(limit.unwrap_or(600_000).max(1_000) as u64);
    let shown = crate::net::hide(url);
    let ask = |what: &str, at: String, body: &Value| {
        let said = host.post_within(&at, &once(what), body, Some(limit))?.body;
        serde_json::from_str::<Value>(&said).map_err(|e| format!("{shown}: not JSON ({e})"))
    };
    let session = match (raw["context"].as_str(), req.conversation) {
        (Some(id), _) | (None, Some(id)) => id.to_string(),
        (None, None) => {
            let v = ask("session", format!("{url}/sessions"), &json!({}))?;
            let id = v["id"].as_str().filter(|id| !id.is_empty());
            id.ok_or_else(|| format!("{shown} opened no session: {}", cut(&v.to_string())))?
                .to_string()
        }
    };
    let mut body = json!({"shouldStream": false, "sessionId": session});
    match raw["actions"].as_array() {
        Some(actions) => {
            let done: Result<Vec<Value>, String> = actions
                .iter()
                .map(|a| performed(a, &results, &shown))
                .collect();
            body["performedActions"] = json!(done?);
        }
        None => {
            let mut text = match raw.is_null() {
                // The session knows the task: it is told what was wrong.
                false => (results.iter().filter(|r| r.is_error))
                    .map(|r| format!("Your last result was refused: {}", r.content))
                    .collect::<Vec<_>>()
                    .join("\n\n"),
                true => {
                    let given = req.given.as_object().filter(|m| !m.is_empty());
                    let given = given.map(|g| format!("\n\nWhat you are given:\n{}", json!(g)));
                    format!("{task}{}", given.unwrap_or_default())
                }
            };
            if schema["type"] != "string" {
                text.push_str(&format!(
                    "\n\nAnswer with JSON and nothing else, of this shape:\n{schema}"
                ));
            }
            body["userMessage"] = json!(text);
        }
    }
    let v = ask("chat", format!("{url}/actions/chat"), &body)?;
    let (input, output) = spent(&v["traces"]);
    let mut kept = json!({"oci": url, "context": session});
    let calls = match v["requiredActions"].as_array().filter(|a| !a.is_empty()) {
        Some(actions) => {
            kept["actions"] = json!(actions);
            (actions.iter())
                .map(|a| wanted(a, req, &shown))
                .collect::<Result<Vec<_>, _>>()?
        }
        None => {
            let content = &v["message"]["content"];
            let text = content["text"].as_str().unwrap_or("");
            if text.trim().is_empty() {
                return Err(nothing(&v, &shown));
            }
            for of in ["citations", "paragraphCitations"] {
                if content[of].as_array().is_some_and(|c| !c.is_empty()) {
                    kept[of] = content[of].clone();
                }
            }
            let value = crate::a2a::client::result_of(&[json!({"text": text})], &schema)?;
            vec![ToolCall {
                id: "oci".into(),
                name: "submit".into(),
                args: json!({out: value}),
            }]
        }
    };
    Ok(Turn {
        calls,
        raw: kept,
        input_tokens: input,
        output_tokens: output,
        ..Default::default()
    })
}

/// Which kind of action it is, whether it is wanted or was done.
fn is(action: &Value, kind: &str) -> bool {
    let of = action["requiredActionType"].as_str().unwrap_or("");
    of.strip_prefix(kind) == Some("_REQUIRED_ACTION")
}

/// An action the agent waits for, as a call of this side.
fn wanted(a: &Value, req: &TurnRequest, shown: &str) -> Result<ToolCall, String> {
    let id = crate::expr::text(&a["actionId"]);
    if is(a, CALLS) {
        let name = crate::expr::text(&a["functionCall"]["name"]);
        if !req.tools.iter().any(|t| t.name == name && name != "submit") {
            return Err(format!(
                "the agent at {shown} calls the function `{name}` of its caller, and the task has no tool of that name: `tools: [{name}]`"
            ));
        }
        let said = a["functionCall"]["arguments"].as_str().unwrap_or("");
        let args = match said.trim() {
            "" => json!({}),
            said => serde_json::from_str(said).map_err(|e| {
                format!(
                    "the agent at {shown} calls `{name}` with what is no JSON ({e}): {}",
                    cut(said)
                )
            })?,
        };
        return Ok(ToolCall { id, name, args });
    }
    let asked = crate::expr::text(&a["message"]);
    if !is(a, ASKS) {
        return Err(format!(
            "the agent at {shown} waits for its caller to do something this engine does not know: {}",
            cut(&a.to_string())
        ));
    }
    let Some(by) = req.asked else {
        return Err(format!(
            "the agent at {shown} asks its caller for a yes: \"{asked}\", and this task says nobody who answers: `questions: reply`, a workflow of the program"
        ));
    };
    if let Some(why) = crate::questions::too_many(req.messages, by) {
        return Err(format!("the agent at {shown} {why}"));
    }
    Ok(ToolCall {
        id,
        name: by.tool.clone(),
        args: by.call(&asked, &a["options"]),
    })
}

/// What came of an action, as the agent is told it.
fn performed(a: &Value, results: &[&ToolResult], shown: &str) -> Result<Value, String> {
    let id = crate::expr::text(&a["actionId"]);
    let r = results.iter().find(|r| r.id == id);
    let r = r.ok_or_else(|| format!("what the agent at {shown} waits for was not done"))?;
    if is(a, CALLS) {
        return Ok(
            json!({"performedActionType": format!("{CALLS}_PERFORMED_ACTION"),
            "actionId": id, "functionCallOutput": r.content}),
        );
    }
    let asked = crate::expr::text(&a["message"]);
    let said = r.content.trim();
    if r.is_error {
        return Err(format!(
            "what the agent at {shown} asks could not be answered: {said}"
        ));
    }
    let none = vec![];
    let options = a["options"].as_array().unwrap_or(&none);
    let words: Vec<&str> = options.iter().filter_map(Value::as_str).collect();
    let chosen = words.iter().find(|w| w.eq_ignore_ascii_case(said));
    let chosen = chosen.ok_or_else(|| {
        format!(
            "the agent at {shown} asks its caller \"{asked}\", and was answered \"{}\": it takes {}",
            cut(said),
            words.join(" or ")
        )
    })?;
    Ok(
        json!({"performedActionType": format!("{ASKS}_PERFORMED_ACTION"),
        "actionId": id, "chosenOption": chosen}),
    )
}

/// Why there is no answer: what a guard of the agent's found, or an error
/// that it met.
fn nothing(v: &Value, shown: &str) -> String {
    let none = vec![];
    let failed = (v["traces"].as_array().unwrap_or(&none).iter())
        .rev()
        .find_map(|t| t["errorMessage"].as_str().filter(|m| !m.is_empty()));
    let guard = v["guardrailResult"]
        .as_str()
        .filter(|g| !g.trim().is_empty());
    match (failed, guard) {
        (Some(why), _) => format!("the agent at {shown} failed: {}", cut(why)),
        (None, Some(why)) => format!(
            "the agent at {shown} answered nothing, and its guardrails say: {}",
            cut(why)
        ),
        (None, None) => format!("the agent at {shown} answered nothing"),
    }
}

/// The tokens that its models read and wrote, where its traces say.
fn spent(traces: &Value) -> (u64, u64) {
    let none = vec![];
    let all = traces.as_array().unwrap_or(&none).iter();
    let used = all.flat_map(|t| t["usage"].as_array().unwrap_or(&none));
    used.fold((0, 0), |(i, o), u| {
        let of = |k: &str| u["usageDetails"][k].as_u64().unwrap_or(0);
        (i + of("inputTokenCount"), o + of("outputTokenCount"))
    })
}
