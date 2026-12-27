//! OpenAI's Responses API (`interface: responses`), beside its older chat
//! completions. The engine writes one request and reads one answer, in the
//! older form: here the request is put into the newer one, and its answer
//! back. What the model wrote, its reasoning too, is kept as it came
//! (`items`) and goes back to it unchanged on the next turn.
//!
//! Nothing is left with the provider: each request holds the whole
//! conversation (`store: false`), so a run is played again from its own
//! record. The reasoning then comes sealed (`encrypted_content`), and is
//! read by nobody but the model.

use super::*;

/// How an answer is waited for.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Wait {
    /// In pieces, as it is written.
    Pieces,
    Whole,
    /// Whole, and a server that is busy is not asked again.
    Once,
}

/// What a server says that cannot seal a reasoning, or whose model has none.
fn cannot_seal(e: &str) -> bool {
    (e.contains("HTTP 400 ") || e.contains("HTTP 422 "))
        && (e.contains("ncrypted") || e.contains("`include`") || e.contains("\"include\""))
}

/// Whether the provider keeps the answers, because the program says so.
fn stored(chat: &Value) -> bool {
    chat["store"].as_bool().unwrap_or(false)
}

/// The request in the form of the Responses API. `seals` asks for the
/// reasoning, sealed.
pub(super) fn asked(chat: &Value, seals: bool) -> Value {
    let keeps = stored(chat);
    let mut body = json!({"store": false});
    let mut input = vec![];
    let Some(all) = chat.as_object() else {
        return body;
    };
    for (k, v) in all {
        match k.as_str() {
            "messages" => {
                for (i, m) in v.as_array().into_iter().flatten().enumerate() {
                    match (i, m["role"].as_str(), &m["content"]) {
                        (0, Some("system"), Value::String(s)) => body["instructions"] = json!(s),
                        _ => input.extend(items_of(m, keeps)),
                    }
                }
            }
            "tools" => {
                let tools = v.as_array().into_iter().flatten();
                body["tools"] = tools
                    .map(|t| {
                        let f = &t["function"];
                        json!({"type": "function", "name": f["name"], "description": f["description"],
                               "parameters": f["parameters"],
                               // (Unsaid, it would be taken as strict, which not every schema can be.)
                               "strict": false})
                    })
                    .collect();
            }
            "max_completion_tokens" | "max_tokens" => body["max_output_tokens"] = v.clone(),
            "reasoning_effort" => body["reasoning"]["effort"] = v.clone(),
            // `parameters: { reasoning: { summary: "auto" } }`.
            "reasoning" => {
                for (k, v) in v.as_object().into_iter().flatten() {
                    body["reasoning"][k] = v.clone();
                }
            }
            "response_format" => {
                let mut format = v.clone();
                if v["type"] == "json_schema" {
                    format = v["json_schema"].clone();
                    format["type"] = json!("json_schema");
                }
                body["text"]["format"] = format;
            }
            // `parameters: { text: { verbosity: "low" } }`.
            "text" => {
                for (k, v) in v.as_object().into_iter().flatten() {
                    body["text"][k] = v.clone();
                }
            }
            _ => body[k] = v.clone(),
        }
    }
    body["input"] = json!(input);
    if seals && !keeps {
        let sealed = json!("reasoning.encrypted_content");
        match body["include"].as_array_mut() {
            Some(more) if !more.contains(&sealed) => more.push(sealed),
            Some(_) => {}
            None => body["include"] = json!([sealed]),
        }
    }
    body
}

/// One message as the items it is.
fn items_of(m: &Value, keeps: bool) -> Vec<Value> {
    if let Some(items) = m["items"].as_array() {
        return as_they_came(items, keeps);
    }
    let role = m["role"].as_str().unwrap_or("user");
    if role == "tool" {
        return vec![json!({"type": "function_call_output",
            "call_id": m["tool_call_id"], "output": m["content"]})];
    }
    let mut out = vec![];
    match &m["content"] {
        Value::String(s) if s.is_empty() && m["tool_calls"].is_array() => {}
        Value::Array(parts) => {
            let parts: Vec<Value> = parts.iter().map(part_of).collect();
            out.push(json!({"role": role, "content": parts}));
        }
        Value::Null => {}
        text => out.push(json!({"role": role, "content": text})),
    }
    for c in m["tool_calls"].as_array().into_iter().flatten() {
        out.push(json!({"type": "function_call", "call_id": c["id"],
            "name": c["function"]["name"], "arguments": c["function"]["arguments"]}));
    }
    out
}

fn part_of(p: &Value) -> Value {
    match p["type"].as_str() {
        Some("text") => json!({"type": "input_text", "text": p["text"]}),
        Some("image_url") => {
            json!({"type": "input_image", "image_url": p["image_url"]["url"], "detail": "auto"})
        }
        Some("file") => json!({"type": "input_file",
            "filename": p["file"]["filename"], "file_data": p["file"]["file_data"]}),
        // (`input_audio` is the same in both.)
        _ => p.clone(),
    }
}

/// What the model wrote, to be sent back to it. A reasoning that is neither
/// kept there nor sealed is known to nobody: it is left out, and with it the
/// names by which the rest would be looked for beside it.
fn as_they_came(items: &[Value], keeps: bool) -> Vec<Value> {
    let known = |i: &Value| keeps || i["type"] != "reasoning" || i["encrypted_content"].is_string();
    let whole = items.iter().all(known);
    let mut out: Vec<Value> = items.iter().filter(|i| known(i)).cloned().collect();
    if !whole {
        nameless(&mut out);
    }
    out
}

/// What it wrote, with no ids: they would be looked for where nothing is
/// kept, or beside a reasoning that is not sent. A message without one is
/// the plain words it held.
pub(super) fn nameless(items: &mut [Value]) {
    for i in items {
        if i["type"] == "message" {
            let mut plain = json!({"role": "assistant", "content": words_of(i, "text")});
            if i["phase"].is_string() {
                plain["phase"] = i["phase"].clone();
            }
            *i = plain;
        } else if let Some(i) = i.as_object_mut() {
            i.remove("id");
        }
    }
}

/// The words of a message the model wrote: its `text`, or its `refusal`.
fn words_of(message: &Value, kind: &str) -> String {
    let parts = message["content"].as_array().into_iter().flatten();
    parts.filter_map(|c| c[kind].as_str()).collect()
}

/// The answer in the older form: one choice, whose message holds the items
/// too.
pub(super) fn answered(v: &Value) -> Result<Value, String> {
    let why = |e: &Value| {
        let code = (e["code"].as_str()).map_or(String::new(), |c| format!(" ({c})"));
        format!(
            "the model's answer ended in an error: {}{code}",
            e["message"].as_str().unwrap_or("unknown")
        )
    };
    if v["error"].is_object() {
        return Err(why(&v["error"]));
    }
    let items = v["output"]
        .as_array()
        .ok_or("the model returned no `output`")?;
    let (mut text, mut refusal, mut calls) = (String::new(), String::new(), vec![]);
    for i in items {
        match i["type"].as_str() {
            Some("message") => {
                text.push_str(&words_of(i, "text"));
                refusal.push_str(&words_of(i, "refusal"));
            }
            Some("function_call") => {
                let id = i["call_id"].as_str().or(i["id"].as_str());
                calls.push(json!({"id": id, "type": "function",
                    "function": {"name": i["name"], "arguments": i["arguments"]}}));
            }
            _ => {}
        }
    }
    let finish = match v["status"].as_str() {
        Some("incomplete") => match v["incomplete_details"]["reason"].as_str() {
            Some("content_filter") => "content_filter",
            Some("max_output_tokens") | None => "length",
            Some(other) => {
                return Err(format!("the model's answer ended before its end: {other}"));
            }
        },
        Some(s @ ("failed" | "cancelled" | "queued" | "in_progress")) => {
            return Err(format!("the model's answer is `{s}`, and there is none"));
        }
        _ if calls.is_empty() => "stop",
        _ => "tool_calls",
    };
    let mut msg = json!({"role": "assistant", "items": items,
        "content": if text.is_empty() { Value::Null } else { json!(text) }});
    if !calls.is_empty() {
        msg["tool_calls"] = json!(calls);
    }
    if !refusal.is_empty() {
        msg["refusal"] = json!(refusal);
    }
    let u = &v["usage"];
    Ok(
        json!({"choices": [{"message": msg, "finish_reason": finish}], "usage": {
        "prompt_tokens": u["input_tokens"], "completion_tokens": u["output_tokens"],
        "prompt_tokens_details": u["input_tokens_details"],
        "completion_tokens_details": u["output_tokens_details"]}}),
    )
}

/// A message for the older interface: the items are the newer one's.
pub(super) fn plain(raw: &Value) -> Value {
    let mut raw = raw.clone();
    if let Some(m) = raw.as_object_mut() {
        m.remove("items");
    }
    raw
}

impl LiveHost {
    /// A turn asked over the Responses API: `chat` is the request in the
    /// older form, and so is the answer given back. `shown` as in
    /// `openai_streamed`.
    pub(super) fn responded(
        &self,
        req: &TurnRequest,
        base: &str,
        headers: &[(&str, String)],
        chat: &Value,
        shown: bool,
        wait: Wait,
    ) -> Result<Value, String> {
        let url = format!("{base}/responses");
        // A server that seals none, or a model that has none, says so once.
        let known = format!("sealed {base} {}", req.agent.model);
        let seals = !(self.shapes.lock()).is_ok_and(|m| m.get(&known) == Some(&0));
        let ask = |seals: bool| {
            let body = asked(chat, seals);
            match wait {
                Wait::Pieces => self.responses_streamed(req, &url, headers, &body, shown),
                Wait::Whole => self.post_json(&url, headers, &body),
                Wait::Once => self.post_json_once(&url, headers, &body),
            }
        };
        let v = match ask(seals) {
            Err(e) if seals && !stored(chat) && cannot_seal(&e) => {
                if let Ok(mut m) = self.shapes.lock() {
                    m.insert(known, 0);
                }
                ask(false)?
            }
            other => other?,
        };
        answered(&v)
    }

    /// The whole answer, put together from its pieces, each told as it comes.
    fn responses_streamed(
        &self,
        req: &TurnRequest,
        url: &str,
        headers: &[(&str, String)],
        body: &Value,
        shown: bool,
    ) -> Result<Value, String> {
        let mut body = body.clone();
        body["stream"] = json!(true);
        self.begun(req, |p| *p = Default::default());
        let (mut words, mut said, mut spoke) = (handing(req), handing(req), false);
        // The calls being written, by their place in the answer.
        let mut names = std::collections::HashMap::<u64, String>::new();
        let mut items: Vec<Value> = vec![];
        let mut whole: Option<Value> = None;
        self.post_events(url, headers, &body, |event, v| {
            let kind = v["type"].as_str().unwrap_or(event);
            let at = v["output_index"].as_u64().unwrap_or(0);
            match kind {
                "response.output_text.delta" => {
                    let t = v["delta"].as_str().unwrap_or("");
                    self.begun(req, |p| match shown {
                        true => p.text.push_str(t),
                        false => p.submitted.push_str(t),
                    });
                    if shown {
                        spoke |= self.piece_said(req, &mut said, Some(t));
                    } else {
                        self.piece_words(req, &mut words, t, false);
                    }
                }
                "response.reasoning_text.delta" | "response.reasoning_summary_text.delta"
                    if shown =>
                {
                    self.piece(req, "thinking", v["delta"].as_str().unwrap_or(""));
                }
                "response.output_item.added" if v["item"]["type"] == "function_call" => {
                    let name = v["item"]["name"].as_str().unwrap_or("");
                    self.piece_tool(req, name, &words);
                    names.insert(at, name.to_string());
                }
                "response.function_call_arguments.delta"
                    if names.get(&at).is_some_and(|n| n == "submit") =>
                {
                    let t = v["delta"].as_str().unwrap_or("");
                    self.begun(req, |p| p.submitted.push_str(t));
                    self.piece_words(req, &mut words, t, spoke);
                }
                "response.output_item.done" => items.push(v["item"].clone()),
                "response.completed" | "response.incomplete" | "response.failed" => {
                    whole = Some(v["response"].clone());
                }
                "error" => {
                    let e = if v["error"].is_object() {
                        &v["error"]
                    } else {
                        &v
                    };
                    whole = Some(json!({"error": e}));
                }
                // A server that does not stream: the answer itself.
                _ if v["object"] == "response" => whole = Some(v),
                _ if v["error"].is_object() => whole = Some(json!({"error": v["error"]})),
                _ => {}
            }
            Ok(())
        })?;
        if shown {
            self.piece_said(req, &mut said, None);
        }
        let mut whole = whole.ok_or_else(|| broke_off(url))?;
        // (Some servers end with an answer that leaves out what they gave
        // piece by piece.)
        if whole["output"].as_array().is_none_or(|o| o.is_empty()) && !items.is_empty() {
            whole["output"] = json!(items);
        }
        Ok(whole)
    }
}
