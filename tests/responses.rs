//! `interface: responses`: an agent asked over OpenAI's Responses API. What
//! is sent, what comes back, and what goes back to the model on the next
//! turn. (The stand-in here was held to the types of OpenAI's own library.)
//! And what the newest version of Anthropic's API refuses of a request.

use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::{Arc, Mutex};

/// What was asked: the path, the headers and the body.
type Asked = Arc<Mutex<Vec<(String, String, Value)>>>;

/// A service that answers each request with what this makes of its body and
/// of how many came before: a status, and a JSON value or a stream of events.
fn service(
    answer: impl Fn(&str, &Value, usize) -> (u16, Value) + Send + 'static,
) -> (String, Asked) {
    let at = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = at.local_addr().unwrap().port();
    let asked = Asked::default();
    let kept = asked.clone();
    std::thread::spawn(move || {
        for mut s in at.incoming().flatten() {
            let mut r = BufReader::new(s.try_clone().unwrap());
            let (mut first, mut length, mut heads) = (String::new(), 0, String::new());
            r.read_line(&mut first).unwrap();
            loop {
                let mut line = String::new();
                r.read_line(&mut line).unwrap();
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap();
                }
                if line.trim().is_empty() {
                    break;
                }
                heads.push_str(&line.to_ascii_lowercase());
            }
            let mut body = vec![0u8; length];
            r.read_exact(&mut body).unwrap();
            let path = first.split(' ').nth(1).unwrap_or("").to_string();
            let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            let n = kept.lock().unwrap().len();
            kept.lock()
                .unwrap()
                .push((path.clone(), heads, body.clone()));
            let (status, said) = answer(&path, &body, n);
            let (kind, said) = match (body["stream"] == true, said.as_array()) {
                (true, Some(events)) => ("text/event-stream", stream(events)),
                _ => ("application/json", said.to_string()),
            };
            let _ = write!(
                s,
                "HTTP/1.1 {status} X\r\ncontent-type: {kind}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{said}",
                said.len()
            );
        }
    });
    (format!("http://127.0.0.1:{port}/v1"), asked)
}

fn stream(events: &[Value]) -> String {
    let one = |e: &Value| format!("event: {}\ndata: {e}\n\n", e["type"].as_str().unwrap());
    events.iter().map(one).collect()
}

/// An answer of the Responses API that holds these items.
fn response(n: usize, items: Value) -> Value {
    json!({"id": format!("resp_{n}"), "object": "response", "status": "completed",
        "error": null, "incomplete_details": null, "output": items,
        "usage": {"input_tokens": 100, "input_tokens_details": {"cached_tokens": 40},
                  "output_tokens": 20, "output_tokens_details": {"reasoning_tokens": 5},
                  "total_tokens": 120}})
}

fn thought(n: usize) -> Value {
    json!({"type": "reasoning", "id": format!("rs_{n}"), "summary": [], "encrypted_content": format!("sealed-{n}")})
}

fn call(n: usize, name: &str, args: Value) -> Value {
    json!({"type": "function_call", "id": format!("fc_{n}"), "call_id": format!("call_{n}"),
        "name": name, "arguments": args.to_string(), "status": "completed"})
}

fn message(n: usize, text: &str) -> Value {
    json!({"type": "message", "id": format!("msg_{n}"), "role": "assistant", "status": "completed",
        "phase": "commentary", "content": [{"type": "output_text", "text": text, "annotations": []}]})
}

/// The events by which that answer comes in pieces.
fn pieces(whole: &Value) -> Value {
    let mut out = vec![json!({"type": "response.created", "response": {}})];
    for (at, i) in whole["output"].as_array().unwrap().iter().enumerate() {
        let mut empty = i.clone();
        empty["arguments"] = json!("");
        out.push(json!({"type": "response.output_item.added", "output_index": at, "item": empty}));
        let words = match i["type"].as_str() {
            Some("function_call") => i["arguments"].as_str(),
            Some("message") => i["content"][0]["text"].as_str(),
            _ => None,
        };
        let kind = match i["type"] == "message" {
            true => "response.output_text.delta",
            false => "response.function_call_arguments.delta",
        };
        for c in words.unwrap_or("").chars() {
            out.push(json!({"type": kind, "output_index": at, "delta": c.to_string()}));
        }
        out.push(json!({"type": "response.output_item.done", "output_index": at, "item": i}));
    }
    out.push(json!({"type": "response.completed", "response": whole}));
    json!(out)
}

/// The program: one agent with these settings, and one task that calls
/// `half` and hands in its answer.
fn program(url: &str, settings: &str, task: &str) -> String {
    format!(
        r#"use roles {{ owner }}
agent desk {{
  provider: openai  url: "{url}"  model: "m"  interface: responses
  {settings}
  on fail {{ retry 0  notify owner "The desk did not answer"  abort }}
}}
/// Halves a number.
workflow half(n: Int) -> Int {{ return n / 2 }}
main() -> Text {{
  agent: desk
  {task}
  return r
}}
"#
    )
}

const HALVES: &str =
    r#"task find -> r: Text { goal: "Halve 8."  tools: [half]  ensure r.len > 1 }"#;

fn parse(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")))
}

fn play(src: &str) -> (Outcome, Vec<Value>) {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("leash-responses-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let journal = dir.join("j.jsonl").to_string_lossy().to_string();
    let out = Engine::live(&parse(src))
        .without_sleeping()
        .journal(&journal)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap()
        .outcome;
    let text = std::fs::read_to_string(&journal).unwrap();
    let all = text.lines().map(|l| serde_json::from_str(l).unwrap());
    (out, all.collect())
}

fn failed(out: &Outcome) -> &str {
    match out {
        Outcome::Failed(why) => why,
        other => panic!("{other:?}"),
    }
}

/// The first turn looks, the second hands in.
fn two_turns(b: &Value, n: usize) -> (u16, Value) {
    let whole = match n {
        0 => response(
            n,
            json!([
                thought(n),
                message(n, "I halve it."),
                call(n, "half", json!({"n": 8}))
            ]),
        ),
        _ => response(
            n,
            json!([thought(n), call(n, "submit", json!({"r": "four"}))]),
        ),
    };
    match b["stream"] == true {
        true => (200, pieces(&whole)),
        false => (200, whole),
    }
}

#[test]
fn a_task_is_asked_and_its_reasoning_goes_back_sealed() {
    for settings in ["", "quiet: 30s"] {
        let (url, asked) = service(|_, b, n| two_turns(b, n));
        let settings = format!(
            "{settings}  thinking: high  max_tokens: 900  parameters: {{ service_tier: \"flex\"  text: {{ verbosity: \"low\" }}  reasoning: {{ summary: \"auto\" }} }}"
        );
        let (out, all) = play(&program(&url, &settings, HALVES));
        assert!(matches!(&out, Outcome::Done(v) if v == "four"), "{out:?}");

        let asked = asked.lock().unwrap();
        assert_eq!(asked.len(), 2);
        let (path, _, b) = &asked[0];
        assert_eq!(path, "/v1/responses");
        assert_eq!(b["store"], false, "nothing is left with the provider");
        assert_eq!(b["include"], json!(["reasoning.encrypted_content"]));
        assert_eq!(b["reasoning"], json!({"effort": "high", "summary": "auto"}));
        assert_eq!(b["max_output_tokens"], 900);
        assert_eq!(b["service_tier"], "flex");
        assert_eq!(b["text"], json!({"verbosity": "low"}));
        assert!(!b["instructions"].as_str().unwrap().is_empty());
        for older in ["messages", "max_completion_tokens", "reasoning_effort"] {
            assert!(b.get(older).is_none(), "{older}: {b}");
        }
        assert_eq!(b["input"].as_array().unwrap().len(), 1);
        assert_eq!(b["input"][0]["role"], "user");
        let half = &b["tools"][0];
        assert_eq!(
            (&half["type"], &half["name"]),
            (&json!("function"), &json!("half"))
        );
        assert_eq!(half["strict"], false);
        assert_eq!(half["parameters"]["type"], "object");

        // What it wrote goes back as it came, then what the tool answered.
        let input = asked[1].2["input"].as_array().unwrap();
        assert_eq!(input[1], thought(0));
        assert_eq!(input[2], message(0, "I halve it."));
        assert_eq!(input[3], call(0, "half", json!({"n": 8})));
        assert_eq!(
            input[4],
            json!({"type": "function_call_output", "call_id": "call_0", "output": "4"})
        );
        assert_eq!(input.len(), 5);

        // The tokens held from before are told from those worked through.
        let turn = all.iter().find(|e| e["kind"] == "agent.turn").unwrap();
        assert_eq!(turn["data"]["input_tokens"], 60, "{turn}");
        assert_eq!(turn["data"]["output_tokens"], 20);
    }
}

#[test]
fn a_server_that_seals_nothing_is_asked_without_and_told_the_plain_words() {
    let (url, asked) = service(|_, b, n| {
        if b.get("include").is_some() {
            let e = "Encrypted content is not supported with this model.";
            return (
                400,
                json!({"error": {"message": e, "type": "invalid_request_error"}}),
            );
        }
        let (code, mut v) = two_turns(b, n - 1);
        if let Some(thought) = v["output"][0].as_object_mut() {
            thought.remove("encrypted_content");
        }
        (code, v)
    });
    let (out, _) = play(&program(&url, "", HALVES));
    assert!(matches!(&out, Outcome::Done(v) if v == "four"), "{out:?}");
    let asked = asked.lock().unwrap();
    // Refused once; from then on it is not asked for.
    assert_eq!(asked.len(), 3);
    let input = asked[2].2["input"].as_array().unwrap();
    // A reasoning that nobody kept is left out, and so are the names by
    // which the rest would be looked for beside it.
    let words = json!({"role": "assistant", "content": "I halve it.", "phase": "commentary"});
    assert_eq!(input[1], words);
    assert_eq!(input[2]["type"], "function_call");
    assert!(input[2].get("id").is_none(), "{}", input[2]);
    assert_eq!(input[2]["call_id"], "call_0");
}

#[test]
fn what_the_program_lets_the_provider_keep_is_kept() {
    let (url, asked) = service(|_, b, n| {
        let (code, mut v) = two_turns(b, n);
        if let Some(thought) = v["output"][0].as_object_mut() {
            thought.remove("encrypted_content");
        }
        (code, v)
    });
    let (out, _) = play(&program(&url, "parameters: { store: true }", HALVES));
    assert!(matches!(&out, Outcome::Done(v) if v == "four"), "{out:?}");
    let asked = asked.lock().unwrap();
    assert_eq!(asked[0].2["store"], true);
    assert!(asked[0].2.get("include").is_none());
    assert_eq!(
        asked[1].2["input"][1]["id"], "rs_0",
        "it is found there by its id"
    );
}

#[test]
fn an_answer_that_did_not_end_well_fails_as_what_it_was() {
    let ends = |v: Value| {
        let (url, _) = service(move |_, b, _| match b["stream"] == true {
            true => {
                let kind = format!("response.{}", v["status"].as_str().unwrap());
                (200, json!([{"type": kind, "response": v}]))
            }
            false => (200, v.clone()),
        });
        let said = |settings: &str| {
            let (out, _) = play(&program(&url, settings, HALVES));
            failed(&out).to_string()
        };
        let whole = said("max_tokens: 50");
        assert_eq!(
            whole,
            said("max_tokens: 50  quiet: 30s"),
            "whole or in pieces"
        );
        whole
    };
    let with = |status: &str, more: Value| {
        let mut v = response(0, json!([]));
        v["status"] = json!(status);
        for (k, x) in more.as_object().unwrap() {
            v[k] = x.clone();
        }
        v
    };
    let cut = ends(with(
        "incomplete",
        json!({"incomplete_details": {"reason": "max_output_tokens"}}),
    ));
    assert!(cut.contains("was cut at `max_tokens: 50`"), "{cut}");
    let kept = ends(with(
        "incomplete",
        json!({"incomplete_details": {"reason": "content_filter"}}),
    ));
    assert!(kept.contains("the model declined"), "{kept}");
    let broke = ends(with(
        "failed",
        json!({"error": {"code": "server_error", "message": "The model broke down."}}),
    ));
    assert!(
        broke.contains("The model broke down. (server_error)"),
        "{broke}"
    );
    let mut no = message(0, "");
    no["content"] = json!([{"type": "refusal", "refusal": "I will not halve that."}]);
    let no = ends(with("completed", json!({"output": [no]})));
    assert!(
        no.contains("the model declined: I will not halve that."),
        "{no}"
    );
}

#[test]
fn an_agent_without_tools_answers_under_the_shape_and_a_variant_may_say_so() {
    let (url, asked) = service(|_, b, n| {
        let form = &b["text"]["format"];
        assert_eq!(
            (&form["type"], &form["strict"]),
            (&json!("json_schema"), &json!(true))
        );
        assert_eq!(form["schema"]["required"], json!(["r"]));
        let whole = response(n, json!([thought(n), message(n, "{\"r\": \"four\"}")]));
        (200, whole)
    });
    let task = r#"task find -> r: Text { by: plain  goal: "Halve 8."  ensure r.len > 1 }"#;
    let src = program(&url, "thinking: low", task)
        .replace(
            "/// Halves",
            "agent plain from desk { tools: none }\n/// Halves",
        )
        .replace("  agent: desk\n", "");
    let (out, _) = play(&src);
    assert!(matches!(&out, Outcome::Done(v) if v == "four"), "{out:?}");
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 1);
    assert!(asked[0].2.get("tools").is_none());
    assert_eq!(asked[0].2["reasoning"]["effort"], "low");
}

#[test]
fn files_go_in_the_form_it_reads() {
    let (url, asked) = service(|_, _, n| {
        (
            200,
            response(n, json!([call(n, "submit", json!({"r": "a dot"}))])),
        )
    });
    let dot = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/files/media/dot.png");
    let task = format!(
        r#"let pic: Image = "{dot}"
  task find -> r: Text {{ goal: "What is it?"  reads: [pic]  ensure r.len > 1 }}"#
    );
    let (out, _) = play(&program(&url, "takes: [image, pdf]", &task));
    assert!(matches!(&out, Outcome::Done(v) if v == "a dot"), "{out:?}");
    let asked = asked.lock().unwrap();
    let parts = asked[0].2["input"][0]["content"].as_array().unwrap();
    let all: Vec<&str> = parts.iter().map(|p| p["type"].as_str().unwrap()).collect();
    assert_eq!(all, ["input_text", "input_image"]);
    let address = parts[1]["image_url"].as_str().unwrap();
    assert!(address.starts_with("data:image/png;base64,"), "{address}");
}

fn refused(src: &str, why: &str) {
    match Program::parse(src) {
        Ok(_) => panic!("accepted, though: {why}\n{src}"),
        Err(e) => assert!(e.iter().any(|e| e.contains(why)), "{e:#?}\nnot: {why}"),
    }
}

#[test]
fn what_it_does_not_take_is_said_before_a_run() {
    let with = |settings: &str| program("https://m.example/v1", settings, HALVES);
    refused(
        &with("seed: 7"),
        "`seed` is not taken by OpenAI's Responses API",
    );
    refused(
        &with("stop: [\"END\"]"),
        "`stop` is not taken by OpenAI's Responses API",
    );
    refused(
        &with("parameters: { previous_response_id: \"r\" }"),
        "holds `previous_response_id`, which the engine writes itself",
    );
    refused(
        &with("parameters: { reasoning: { effort: \"low\" } }"),
        "holds `reasoning`, which is a setting of the agent: `thinking: ...`",
    );
    refused(
        &with("").replace("interface: responses", "interface: assistants"),
        "`interface` is `chat` (OpenAI's chat completions, as unsaid) or `responses`",
    );
    refused(
        &with("").replace("provider: openai", "provider: anthropic"),
        "`interface: responses` is for `provider: openai`",
    );
    // A variant goes back to the older one, and may then say them.
    parse(&with("").replace(
        "/// Halves",
        "agent older from desk { interface: chat  seed: 7  stop: [\"END\"] }\nagent unsaid from desk { interface: none  seed: 7 }\n/// Halves",
    ));
}

/// An agent of Anthropic's with these settings.
fn claude(url: &str, model: &str, settings: &str) -> String {
    program(url, settings, HALVES)
        .replace("provider: openai", "provider: anthropic")
        .replace("  interface: responses", "")
        .replace("model: \"m\"", &format!("model: \"{model}\""))
}

#[test]
fn a_temperature_is_sent_only_to_a_claude_that_takes_one() {
    let answer = |v: Value| json!({"stop_reason": "tool_use", "usage": {}, "content": [v]});
    for (settings, version) in [
        ("temperature: 0.2", "2023-06-01"),
        ("top_p: 0.9", "2023-06-01"),
        ("parameters: { top_k: 5 }", "2023-06-01"),
        ("max_tokens: 100", "2026-10-21"),
    ] {
        let (url, asked) = service(move |_, _, _| {
            let v =
                json!({"type": "tool_use", "id": "t", "name": "submit", "input": {"r": "four"}});
            (200, answer(v))
        });
        let (out, _) = play(&claude(&url, "claude-haiku-4-5", settings));
        assert!(matches!(&out, Outcome::Done(v) if v == "four"), "{out:?}");
        let heads = &asked.lock().unwrap()[0].1;
        assert!(
            heads.contains(&format!("anthropic-version: {version}")),
            "{settings}: {heads}"
        );
    }
    let no = |model: &str, settings: &str, why: &str| {
        refused(&claude("https://m.example", model, settings), why)
    };
    for model in [
        "claude-opus-5-6",
        "claude-sonnet-5-6",
        "claude-haiku-5-5",
        "claude-opus-4-7",
    ] {
        let why = format!("`temperature` is not taken by {model}: Claude models from 4.7 on");
        no(model, "temperature: 0.2", &why);
        no(model, "top_p: 0.9", "`top_p` is not taken by");
        no(
            model,
            "parameters: { top_k: 5 }",
            "`parameters` holds `top_k`, which",
        );
    }
    let older = "claude-haiku-4-5";
    no(
        older,
        "temperature: 0.2  top_p: 0.9",
        "`top_p` is not taken beside `temperature`",
    );
    no(
        older,
        "temperature: 0.2  thinking: low",
        "is not taken beside `thinking`",
    );
    no(
        older,
        "temperature: 1.4",
        "`temperature` is from 0 to 1 for a Claude model",
    );
    for model in [
        older,
        "claude-sonnet-4-6",
        "claude-opus-4-1",
        "claude-3-haiku",
        "our-own-name",
    ] {
        parse(&claude(
            "https://m.example",
            model,
            "temperature: 0.2  thinking: off",
        ));
    }
    for model in ["claude-opus-5-6", "claude-sonnet-5-6"] {
        no(
            model,
            "thinking: off",
            "thinks on every call, so `thinking: off` cannot be kept",
        );
    }
}

#[test]
fn an_answer_that_never_fitted_its_shape_is_asked_for_another_way() {
    let (url, asked) = service(|_, b, _| {
        if b["output_config"]["format"].is_object() {
            let cut = json!({"type": "text", "text": "{\"r\": \"fo"});
            return (
                200,
                json!({"stop_reason": "schema_enforcement_failed", "usage": {}, "content": [cut]}),
            );
        }
        let v = json!({"type": "tool_use", "id": "t", "name": "submit", "input": {"r": "four"}});
        (
            200,
            json!({"stop_reason": "tool_use", "usage": {}, "content": [v]}),
        )
    });
    let task = r#"task find -> r: Text { goal: "Halve 8."  ensure r.len > 1 }"#;
    let src = claude(&url, "claude-opus-5-6", "").replace(HALVES, task);
    let (out, _) = play(&src);
    assert!(matches!(&out, Outcome::Done(v) if v == "four"), "{out:?}");
    assert_eq!(asked.lock().unwrap().len(), 2);
}
