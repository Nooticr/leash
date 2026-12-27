//! Oracle's own interface for a chat (`interface: oci`): one address for
//! every model it serves, and three forms of a request, which follow from who
//! made the model. The engine writes one request and reads one answer, in the
//! form of OpenAI's chat completions: here the request is put into Oracle's
//! form, and its answer back, whole or in pieces.
//!
//! What stands here was held to Oracle's own library for Python, which names
//! the fields, and to two clients that say how the pieces of a stream come.

use super::responses::Wait;
use super::*;

/// `ocid1.generativeaiendpoint...`: a cluster that serves one model for this
/// client alone, and not a model by its name.
const ENDPOINT: &str = "ocid1.generativeaiendpoint";

/// The form of a request, as Oracle calls it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Form {
    /// Llama, Grok, Gemini, GPT and the others.
    Generic,
    /// Cohere's older form: the last words apart, the rest a history, and
    /// calls with no ids.
    Cohere,
    /// Its newer one, for a model that sees.
    CohereV2,
}

impl Form {
    fn name(self) -> &'static str {
        match self {
            Form::Generic => "GENERIC",
            Form::Cohere => "COHERE",
            Form::CohereV2 => "COHEREV2",
        }
    }

    /// The form of an agent's model: what `parameters: { apiFormat: "..." }`
    /// says, or what follows from its name.
    pub(crate) fn of(model: &str, said: Option<&Value>) -> Result<Form, String> {
        let all = [Form::Generic, Form::Cohere, Form::CohereV2];
        match said {
            Some(v) => (all.into_iter().find(|f| v == f.name())).ok_or_else(|| {
                format!("`apiFormat` is \"GENERIC\", \"COHERE\" or \"COHEREV2\", not {v}")
            }),
            None if !model.starts_with("cohere.") => Ok(Form::Generic),
            None if model.contains("vision") => Ok(Form::CohereV2),
            None => Ok(Form::Cohere),
        }
    }
}

/// The whole request: whose it is, which model, and the chat.
pub(super) fn asked(chat: &Value, compartment: &str, pieces: bool) -> Result<Value, String> {
    let model = chat["model"].as_str().unwrap_or("");
    let none = vec![];
    let messages = chat["messages"].as_array().unwrap_or(&none);
    let mut form = Form::of(model, chat.get("apiFormat"))?;
    // The older form holds words alone.
    let sees = |m: &Value| {
        let parts = m["content"].as_array();
        parts.is_some_and(|p| p.iter().any(|p| p["type"] != "text"))
    };
    if form == Form::Cohere && messages.iter().any(sees) {
        form = Form::CohereV2;
    }
    let mut body = match form {
        Form::Cohere => history(messages),
        _ => json!({"messages": listed(messages, model, form)?}),
    };
    body["apiFormat"] = json!(form.name());
    for (k, v) in chat.as_object().into_iter().flatten() {
        match k.as_str() {
            "model" | "messages" | "apiFormat" => {}
            "tools" => {
                let tools = v.as_array().into_iter().flatten();
                body["tools"] = tools.map(|t| tool(&t["function"], form)).collect();
            }
            // OpenAI's reasoning models refuse the older word, there too.
            "max_tokens" | "max_completion_tokens" if model.starts_with("openai.") => {
                body["maxCompletionTokens"] = v.clone();
            }
            "max_tokens" | "max_completion_tokens" => body["maxTokens"] = v.clone(),
            "top_p" => body["topP"] = v.clone(),
            "stop" if form != Form::Generic => body["stopSequences"] = v.clone(),
            "reasoning_effort" if form == Form::Generic => {
                body["reasoningEffort"] = json!(v.as_str().unwrap_or("").to_uppercase());
            }
            "reasoning_effort" => {
                let on = if v == "none" { "DISABLED" } else { "ENABLED" };
                body["thinking"] = json!({"type": on});
            }
            "response_format" => body["responseFormat"] = shape(v, form),
            _ => body[k] = v.clone(),
        }
    }
    if pieces {
        body["isStream"] = json!(true);
        body["streamOptions"] = json!({"isIncludeUsage": true});
    }
    let serving = match model.starts_with(ENDPOINT) {
        true => json!({"servingType": "DEDICATED", "endpointId": model}),
        false => json!({"servingType": "ON_DEMAND", "modelId": model}),
    };
    Ok(json!({"compartmentId": compartment, "servingMode": serving, "chatRequest": body}))
}

/// The shape asked of an answer that is to be JSON.
fn shape(v: &Value, form: Form) -> Value {
    let named = &v["json_schema"];
    let schema = [&named["schema"], &v["schema"]];
    let schema = schema.into_iter().find(|s| !s.is_null());
    match (form, schema) {
        (Form::Generic, Some(s)) if v["type"] == "json_schema" => json!({"type": "JSON_SCHEMA",
            "jsonSchema": {"name": named["name"], "isStrict": named["strict"], "schema": s}}),
        (Form::Generic, _) | (_, None) => json!({"type": "JSON_OBJECT"}),
        (_, Some(s)) => json!({"type": "JSON_OBJECT", "schema": s}),
    }
}

/// A tool as each form has it.
fn tool(f: &Value, form: Form) -> Value {
    let (name, about) = (&f["name"], &f["description"]);
    match form {
        Form::Generic => json!({"type": "FUNCTION", "name": name, "description": about,
            "parameters": f["parameters"]}),
        Form::CohereV2 => json!({"type": "FUNCTION", "function": f}),
        Form::Cohere => {
            let all = &f["parameters"];
            let must =
                |n: &str| (all["required"].as_array()).is_some_and(|r| r.contains(&json!(n)));
            let props = all["properties"].as_object().into_iter().flatten();
            let props: serde_json::Map<String, Value> =
                props.map(|(n, p)| (n.clone(), input(p, must(n)))).collect();
            json!({"name": name, "description": about, "parameterDefinitions": props})
        }
    }
}

/// An input of a tool in Cohere's older form, which knows a type by its name
/// in Python and nothing within it: the rest is said in words.
fn input(p: &Value, required: bool) -> Value {
    let one = |t: &Value| match t.as_str() {
        Some("string") => Some("str"),
        Some("integer") => Some("int"),
        Some("number") => Some("float"),
        Some("boolean") => Some("bool"),
        Some("array") => Some("list"),
        Some("object") => Some("dict"),
        _ => None,
    };
    let alone = one(&p["type"]);
    // `Text?` is a text, or nothing.
    let of = |k: &str| {
        p[k].as_array().into_iter().flatten().find_map(|t| match k {
            "type" => one(t),
            _ => one(&t["type"]),
        })
    };
    let ty = alone.or_else(|| of("type")).or_else(|| of("anyOf"));
    let plain = alone.is_some()
        && (p.as_object()).is_some_and(|o| o.keys().all(|k| k == "type" || k == "description"));
    let mut about = p["description"].as_str().unwrap_or("").to_string();
    if !plain {
        let mut rest = p.clone();
        if let Some(o) = rest.as_object_mut() {
            o.remove("description");
        }
        let gap = if about.is_empty() { "" } else { " " };
        about.push_str(&format!("{gap}(JSON Schema: {rest})"));
    }
    json!({"type": ty.unwrap_or("any"), "description": about, "isRequired": required})
}

/// The conversation as a list of messages, whose content is a list of parts.
fn listed(messages: &[Value], model: &str, form: Form) -> Result<Vec<Value>, String> {
    let mut out = vec![];
    let mut push = |m: &Value, calls: &[Value]| -> Result<(), String> {
        let role = m["role"].as_str().unwrap_or("user").to_uppercase();
        let mut one = json!({"role": role, "content": parts(&m["content"], form)?});
        if role == "TOOL" {
            one["toolCallId"] = m["tool_call_id"].clone();
        }
        if !calls.is_empty() {
            one["toolCalls"] = calls.iter().map(|c| made(c, form)).collect();
        }
        out.push(one);
        Ok(())
    };
    let mut i = 0;
    while let Some(m) = messages.get(i) {
        i += 1;
        let calls = m["tool_calls"].as_array().map_or(&[][..], |c| c);
        // Gemini is told what one call gave before it is told of the next.
        let answers = &messages[i..];
        let paired = |c: &Value| answers.iter().find(|a| a["tool_call_id"] == c["id"]);
        if model.starts_with("google.")
            && calls.len() > 1
            && calls.iter().all(|c| paired(c).is_some())
        {
            let mut m = m.clone();
            for c in calls {
                push(&m, std::slice::from_ref(c))?;
                m["content"] = Value::Null;
                push(paired(c).unwrap_or(&Value::Null), &[])?;
            }
            while messages.get(i).is_some_and(|m| m["role"] == "tool") {
                i += 1;
            }
            continue;
        }
        push(m, calls)?;
    }
    Ok(out)
}

fn made(c: &Value, form: Form) -> Value {
    let f = &c["function"];
    match form {
        Form::CohereV2 => json!({"id": c["id"], "type": "FUNCTION", "function": f}),
        _ => json!({"id": c["id"], "type": "FUNCTION",
            "name": f["name"], "arguments": f["arguments"]}),
    }
}

fn parts(content: &Value, form: Form) -> Result<Vec<Value>, String> {
    let text = |t: &str| json!({"type": "TEXT", "text": t});
    let list = match content {
        Value::Array(list) => list,
        // (A message that only calls: a content of nothing is refused.)
        Value::String(s) if !s.is_empty() => return Ok(vec![text(s)]),
        _ => return Ok(vec![text(".")]),
    };
    let one = |p: &Value| {
        Ok(match p["type"].as_str() {
            Some("image_url") => {
                let kind = if form == Form::CohereV2 {
                    "IMAGE_URL"
                } else {
                    "IMAGE"
                };
                json!({"type": kind, "imageUrl": {"url": p["image_url"]["url"]}})
            }
            Some("text") | None => text(p["text"].as_str().unwrap_or("")),
            Some(_) if form == Form::CohereV2 => {
                return Err(
                    "a model of Cohere at Oracle is shown pictures, and no other file".to_string(),
                )
            }
            Some("input_audio") => {
                let (data, format) = (&p["input_audio"]["data"], &p["input_audio"]["format"]);
                let url = |s: &Value| s.as_str().unwrap_or("").to_string();
                json!({"type": "AUDIO", "audioUrl": {
                    "url": format!("data:audio/{};base64,{}", url(format), url(data))}})
            }
            _ => json!({"type": "DOCUMENT", "documentUrl": {"url": p["file"]["file_data"]}}),
        })
    };
    list.iter().map(one).collect()
}

/// Cohere's older form: the words to answer now, or what the tools of the
/// last turn gave, and all that came before.
fn history(messages: &[Value]) -> Value {
    let words = |m: &Value| match &m["content"] {
        Value::String(s) => s.clone(),
        Value::Array(parts) => (parts.iter().filter_map(|p| p["text"].as_str())).collect(),
        _ => String::new(),
    };
    let args =
        |c: &Value| crate::host::arguments(c["function"]["arguments"].as_str().unwrap_or("{}"));
    let call = |c: &Value| json!({"name": c["function"]["name"], "parameters": args(c)});
    let every = || (messages.iter()).flat_map(|m| m["tool_calls"].as_array().into_iter().flatten());
    let gave = |m: &Value| {
        let of = every().filter(|c| c["id"] == m["tool_call_id"]).last();
        json!({"call": of.map_or(json!({"name": "", "parameters": {}}), call),
               "outputs": [{"output": words(m)}]})
    };
    let mut body = json!({});
    let mut before = messages;
    if let Some(first) = messages.first().filter(|m| m["role"] == "system") {
        body["preambleOverride"] = json!(words(first));
        before = &before[1..];
    }
    let end = before
        .iter()
        .rev()
        .take_while(|m| m["role"] == "tool")
        .count();
    let (told, last) = match end {
        0 => before.split_at(before.len().saturating_sub(1)),
        n => before.split_at(before.len() - n),
    };
    let mut out: Vec<Value> = vec![];
    for m in told {
        let after_a_tool = out.last().is_some_and(|l| l["role"] == "TOOL");
        match m["role"].as_str() {
            // What several calls of one turn gave stands together.
            Some("tool") => match out.last_mut().filter(|_| after_a_tool) {
                Some(l) => {
                    if let Some(all) = l["toolResults"].as_array_mut() {
                        all.push(gave(m));
                    }
                }
                None => out.push(json!({"role": "TOOL", "toolResults": [gave(m)]})),
            },
            Some("assistant") => {
                let said = words(m);
                let said = if said.is_empty() {
                    " ".to_string()
                } else {
                    said
                };
                let mut one = json!({"role": "CHATBOT", "message": said});
                if let Some(calls) = m["tool_calls"].as_array().filter(|c| !c.is_empty()) {
                    one["toolCalls"] = calls.iter().map(call).collect();
                }
                out.push(one);
            }
            role => {
                if after_a_tool {
                    out.push(json!({"role": "CHATBOT", "message": " "}));
                }
                let role = if role == Some("system") {
                    "SYSTEM"
                } else {
                    "USER"
                };
                out.push(json!({"role": role, "message": words(m)}));
            }
        }
    }
    body["message"] = json!("");
    if end > 0 {
        body["toolResults"] = last.iter().map(gave).collect();
    } else {
        // (After what a tool gave, its model says something first.)
        if out.last().is_some_and(|l| l["role"] == "TOOL") {
            out.push(json!({"role": "CHATBOT", "message": " "}));
        }
        body["message"] = json!(last.first().map(words).unwrap_or_default());
    }
    body["chatHistory"] = json!(out);
    body
}

/// Why the model ended, in OpenAI's words.
fn ended(v: &Value) -> Result<Value, String> {
    let Some(why) = v["finishReason"].as_str() else {
        return Ok(Value::Null);
    };
    let word = match why.to_uppercase().as_str() {
        "STOP" | "COMPLETE" | "STOP_SEQUENCE" => "stop",
        "LENGTH" | "MAX_TOKENS" => "length",
        "TOOL_CALL" | "TOOL_CALLS" => "tool_calls",
        "ERROR_TOXIC" => "content_filter",
        w if w.starts_with("CONTENT_FILTER") => "content_filter",
        w if w.starts_with("ERROR") || w.ends_with("CANCEL") || w == "CANCELLED" => {
            let more = v["errorMessage"].as_str().unwrap_or("");
            let gap = if more.is_empty() { "" } else { ": " };
            return Err(format!(
                "the model's answer ended in an error: {why}{gap}{more}"
            ));
        }
        _ => "stop",
    };
    Ok(json!(word))
}

fn used(v: &Value) -> Value {
    let u = &v["usage"];
    match u.is_object() {
        true => {
            json!({"prompt_tokens": u["promptTokens"], "completion_tokens": u["completionTokens"],
            "prompt_tokens_details": {"cached_tokens": u["promptTokensDetails"]["cachedTokens"]},
            "completion_tokens_details": {
                "reasoning_tokens": u["completionTokensDetails"]["reasoningTokens"]}})
        }
        false => Value::Null,
    }
}

/// What a message says, and what it thought first.
fn said(m: &Value) -> (String, String) {
    let of = |k: &str| -> String {
        let parts = m["content"].as_array().into_iter().flatten();
        parts.filter_map(|p| p[k].as_str()).collect()
    };
    let thought = m["reasoningContent"].as_str().map(str::to_string);
    (of("text"), thought.unwrap_or_else(|| of("thinking")))
}

/// The calls of an answer or of one of its pieces, wherever its form has
/// them: id, name, arguments.
fn calls(v: &Value) -> Vec<(Option<&str>, Option<&str>, String)> {
    let all = [&v["message"]["toolCalls"], &v["toolCalls"]];
    let all = all.into_iter().find_map(|c| c.as_array());
    let one = |c: &Value| -> String {
        let of = [
            &c["arguments"],
            &c["function"]["arguments"],
            &c["parameters"],
        ];
        match of.into_iter().find(|a| !a.is_null()) {
            Some(Value::String(s)) => s.clone(),
            Some(v) => v.to_string(),
            None => String::new(),
        }
    };
    (all.into_iter().flatten())
        .map(|c| {
            let name = c["name"].as_str().or(c["function"]["name"].as_str());
            let id = c["id"].as_str().filter(|s| !s.is_empty());
            (id, name.filter(|s| !s.is_empty()), one(c))
        })
        .collect()
}

/// A whole answer, in the form of a chat completion. `turn` tells the calls
/// of this turn from another's, where the model gives them no ids.
pub(super) fn answered(v: &Value, turn: usize) -> Result<Value, String> {
    let r = &v["chatResponse"];
    if !r.is_object() {
        return Err("the model returned no `chatResponse`".into());
    }
    // Generic: the first of its choices. Cohere's: the answer itself.
    let c = r["choices"].get(0).unwrap_or(r);
    let m = &c["message"];
    let (mut text, thought) = said(m);
    if let Some(t) = c["text"].as_str() {
        text.push_str(t);
    }
    let mut msg = json!({"role": "assistant",
        "content": if text.is_empty() { Value::Null } else { json!(text) }});
    let calls = calls(c);
    if !calls.is_empty() {
        let one = |(n, (id, name, args)): (usize, (Option<&str>, Option<&str>, String))| {
            json!({"id": id.map_or(format!("call_{turn}_{n}"), str::to_string), "type": "function",
                "function": {"name": name, "arguments": args}})
        };
        msg["tool_calls"] = calls.into_iter().enumerate().map(one).collect();
    }
    if m["refusal"].is_string() {
        msg["refusal"] = m["refusal"].clone();
    }
    if !thought.is_empty() {
        msg["reasoning_content"] = json!(thought);
    }
    let mut usage = used(r);
    if usage.is_null() {
        usage = used(c);
    }
    let finish = ended(c)?;
    Ok(json!({"choices": [{"message": msg, "finish_reason": finish}], "usage": usage}))
}

/// What has come of an answer in pieces, to tell the next piece by.
#[derive(Default)]
pub(super) struct Pieces {
    turn: usize,
    /// The calls, by their ids, in the order they were begun.
    ids: Vec<String>,
    /// Which of them the next words at a place of a piece belong to.
    at: std::collections::HashMap<usize, usize>,
    spoke: bool,
}

impl Pieces {
    /// One piece as a chat completion has it.
    pub(super) fn turned(&mut self, v: &Value) -> Result<Value, String> {
        // A server that does not stream: the answer itself.
        if v["chatResponse"].is_object() {
            return answered(v, self.turn);
        }
        if v["message"].is_string() && !v["code"].is_null() {
            return Ok(json!({"error": {"message":
                format!("{} ({})", v["message"].as_str().unwrap_or(""), crate::expr::text(&v["code"]))}}));
        }
        let (mut text, thought) = said(&v["message"]);
        if let Some(t) = v["text"].as_str() {
            text.push_str(t);
        }
        // The last piece says all of it once more.
        let last = v["finishReason"].is_string() || v["chatHistory"].is_array();
        if (last || v["toolCalls"].is_array()) && self.spoke {
            text.clear();
        }
        self.spoke |= !text.is_empty();
        let mut delta = json!({});
        if !text.is_empty() {
            delta["content"] = json!(text);
        }
        if !thought.is_empty() && !last {
            delta["reasoning_content"] = json!(thought);
        }
        if v["message"]["refusal"].is_string() {
            delta["refusal"] = v["message"]["refusal"].clone();
        }
        if !last || self.ids.is_empty() {
            let all: Vec<Value> = (calls(v).into_iter().enumerate())
                .map(|(place, c)| self.call(place, c))
                .collect();
            if !all.is_empty() {
                delta["tool_calls"] = json!(all);
            }
        }
        let mut out = json!({"choices": [{"delta": delta, "finish_reason": ended(v)?}]});
        let usage = used(v);
        if !usage.is_null() {
            out["usage"] = usage;
        }
        Ok(out)
    }

    /// A piece of a call: the first of it, or more of its arguments. Two
    /// calls of one turn may come one after the other at the same place, the
    /// second told by its id; and an id may be said again with every piece.
    fn call(&mut self, place: usize, c: (Option<&str>, Option<&str>, String)) -> Value {
        let (id, name, args) = c;
        let known = match id {
            Some(id) => self.ids.iter().position(|i| i == id),
            // (A whole call has a name; more of one has none.)
            None => self.at.get(&place).copied().filter(|_| name.is_none()),
        };
        let index = known.unwrap_or(self.ids.len());
        self.at.insert(place, index);
        let mut out = json!({"index": index, "function": {"arguments": args}});
        if known.is_none() {
            let id = id.map_or(format!("call_{}_{index}", self.turn), str::to_string);
            out["id"] = json!(id);
            out["function"]["name"] = json!(name);
            self.ids.push(id);
        }
        out
    }
}

/// What says whose request it is: `headers { "opc-compartment-id": ... }`.
pub(crate) const COMPARTMENT: &str = "opc-compartment-id";

impl LiveHost {
    /// A turn asked at Oracle's own address: `chat` is the request in the
    /// form of a chat completion, and so is the answer given back. `shown`
    /// as in `openai_streamed`.
    pub(super) fn oracle(
        &self,
        req: &TurnRequest,
        base: &str,
        headers: &[(&str, String)],
        chat: &Value,
        shown: bool,
        wait: Wait,
    ) -> Result<Value, String> {
        let base = base.trim_end_matches("/20231130");
        let url = format!("{base}/20231130/actions/chat");
        // Whose it is stands in the request, and no longer in its headers.
        let whose = |h: &&(&str, String)| h.0.eq_ignore_ascii_case(COMPARTMENT);
        let compartment = headers.iter().find(whose).map_or("", |(_, v)| v);
        let headers: Vec<_> = headers.iter().filter(|h| !whose(h)).cloned().collect();
        let body = asked(chat, compartment, wait == Wait::Pieces)?;
        let turn = chat["messages"].as_array().map_or(0, |m| m.len());
        match wait {
            Wait::Pieces => {
                let mut so_far = Pieces {
                    turn,
                    ..Default::default()
                };
                self.chat_streamed(req, &url, &headers, &body, shown, |v| so_far.turned(&v))
            }
            Wait::Whole => answered(&self.post_json(&url, &headers, &body)?, turn),
            Wait::Once => answered(&self.post_json_once(&url, &headers, &body)?, turn),
        }
    }
}
