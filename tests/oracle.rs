//! `interface: oci`: an agent whose model Oracle's Generative AI service
//! keeps, asked in that service's own form. What is sent, what comes back,
//! whole and in pieces, for the three forms a model may want. (The fields
//! were held to Oracle's own library, and the pieces to two of its clients.)

use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::{Arc, Mutex};

/// What was asked: the path, the headers and the body.
type Asked = Arc<Mutex<Vec<(String, String, Value)>>>;

/// A service that answers each request with what this makes of its chat and
/// of how many came before. A list is a stream, one event for each.
fn service(answer: impl Fn(&Value, usize) -> (u16, Value) + Send + 'static) -> (String, Asked) {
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
            let body: Value = serde_json::from_slice(&body).unwrap();
            let n = kept.lock().unwrap().len();
            let (status, said) = answer(&body["chatRequest"], n);
            kept.lock().unwrap().push((path, heads, body));
            let (kind, said) = match said.as_array() {
                Some(all) => (
                    "text/event-stream",
                    all.iter().map(|e| format!("data: {e}\n\n")).collect(),
                ),
                None => ("application/json", said.to_string()),
            };
            let _ = write!(
                s,
                "HTTP/1.1 {status} X\r\ncontent-type: {kind}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{said}",
                said.len()
            );
        }
    });
    (format!("http://127.0.0.1:{port}"), asked)
}

fn program(url: &str, model: &str, settings: &str, task: &str) -> String {
    format!(
        r#"use roles {{ owner }}
agent desk {{
  provider: openai  interface: oci  url: "{url}"  model: "{model}"
  headers {{ "opc-compartment-id": "ocid1.compartment.a" }}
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

fn play(src: &str) -> (Outcome, Vec<Value>) {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("leash-oracle-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let journal = dir.join("j.jsonl").to_string_lossy().to_string();
    let p = Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")));
    let out = Engine::live(&p)
        .without_sleeping()
        .journal(&journal)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap()
        .outcome;
    let text = std::fs::read_to_string(&journal).unwrap();
    let all = text.lines().map(|l| serde_json::from_str(l).unwrap());
    (out, all.collect())
}

fn done(out: &Outcome, with: &str) {
    assert!(matches!(out, Outcome::Done(v) if v == with), "{out:?}");
}

/// An answer in the form most models have.
fn generic(text: &str, calls: Value, finish: &str) -> Value {
    json!({"modelId": "m", "modelVersion": "1", "chatResponse": {
        "apiFormat": "GENERIC", "timeCreated": "2026-12-27T00:00:00Z",
        "choices": [{"index": 0, "finishReason": finish, "message": {"role": "ASSISTANT",
            "content": [{"type": "TEXT", "text": text}], "toolCalls": calls}}],
        "usage": {"promptTokens": 100, "completionTokens": 20, "totalTokens": 120,
            "promptTokensDetails": {"cachedTokens": 40}}}})
}

fn call(id: &str, name: &str, args: Value) -> Value {
    json!({"id": id, "type": "FUNCTION", "name": name, "arguments": args.to_string()})
}

/// The same in pieces: the words one by one, each call opened by its first
/// piece and then only added to, the reason of the end, the tokens.
fn pieces(whole: &Value) -> Value {
    let r = &whole["chatResponse"];
    let m = &r["choices"][0]["message"];
    let mut out = vec![];
    for w in m["content"][0]["text"]
        .as_str()
        .unwrap()
        .split_inclusive(' ')
    {
        out.push(json!({"index": 0, "message": {"role": "ASSISTANT",
            "content": [{"type": "TEXT", "text": w}]}, "pad": "aaa"}));
    }
    for c in m["toolCalls"].as_array().into_iter().flatten() {
        let (a, b) = c["arguments"].as_str().unwrap().split_at(3);
        let mut first = c.clone();
        first["arguments"] = json!(a);
        out.push(json!({"index": 0, "message": {"role": "ASSISTANT", "toolCalls": [first]}}));
        out.push(json!({"index": 0, "message": {"role": "ASSISTANT",
            "toolCalls": [{"type": "FUNCTION", "arguments": b}]}}));
    }
    out.push(json!({"finishReason": r["choices"][0]["finishReason"], "message": m}));
    out.push(json!({"usage": r["usage"]}));
    json!(out)
}

fn either(b: &Value, whole: Value) -> (u16, Value) {
    match b["isStream"] == true {
        true => (200, pieces(&whole)),
        false => (200, whole),
    }
}

#[test]
fn a_task_is_asked_in_oracles_form() {
    for (settings, streamed) in [("", false), ("quiet: 30s", true)] {
        let (url, asked) = service(|b, n| {
            let whole = match n {
                // Two calls of one turn, which in pieces come at one place.
                0 => json!([
                    call("c1", "half", json!({"n": 8})),
                    call("c2", "half", json!({"n": 6}))
                ]),
                _ => json!([call("c3", "submit", json!({"r": "four"}))]),
            };
            either(b, generic("I halve it.", whole, "tool_calls"))
        });
        let settings = format!(
            r#"{settings}  max_tokens: 900  temperature: 0.2  top_p: 0.9  stop: ["END"]  seed: 7  thinking: low  parameters: {{ topK: 5  verbosity: "LOW" }}"#
        );
        let (out, all) = play(&program(
            &url,
            "meta.llama-3.3-70b-instruct",
            &settings,
            HALVES,
        ));
        done(&out, "four");
        let asked = asked.lock().unwrap();
        assert_eq!(asked.len(), 2);
        let (path, heads, b) = &asked[0];
        assert_eq!(path, "/20231130/actions/chat");
        assert!(!heads.contains("compartment"), "it is in the body: {heads}");
        assert_eq!(b["compartmentId"], "ocid1.compartment.a");
        assert_eq!(
            b["servingMode"],
            json!({"servingType": "ON_DEMAND", "modelId": "meta.llama-3.3-70b-instruct"})
        );
        let c = &b["chatRequest"];
        for (k, v) in [
            ("apiFormat", json!("GENERIC")),
            ("maxTokens", json!(900)),
            ("temperature", json!(0.2)),
            ("topP", json!(0.9)),
            ("topK", json!(5)),
            ("stop", json!(["END"])),
            ("seed", json!(7)),
            ("reasoningEffort", json!("LOW")),
            ("verbosity", json!("LOW")),
        ] {
            assert_eq!(c[k], v, "{k}");
        }
        for older in ["model", "max_tokens", "top_p", "stream", "reasoning_effort"] {
            assert!(c.get(older).is_none(), "{older}: {c}");
        }
        assert_eq!(c.get("isStream").is_some(), streamed);
        assert_eq!(c["messages"][0]["role"], "SYSTEM");
        assert_eq!(c["messages"][0]["content"][0]["type"], "TEXT");
        assert_eq!(c["messages"][1]["role"], "USER");
        let half = &c["tools"][0];
        assert_eq!(
            (&half["type"], &half["name"]),
            (&json!("FUNCTION"), &json!("half"))
        );
        assert_eq!(half["parameters"]["type"], "object");

        // What it wrote goes back, and what each call gave.
        let m = asked[1].2["chatRequest"]["messages"].as_array().unwrap();
        assert_eq!(
            m[2],
            json!({"role": "ASSISTANT", "content": [{"type": "TEXT", "text": "I halve it."}],
                "toolCalls": [call("c1", "half", json!({"n": 8})), call("c2", "half", json!({"n": 6}))]})
        );
        assert_eq!(
            m[3],
            json!({"role": "TOOL", "toolCallId": "c1", "content": [{"type": "TEXT", "text": "4"}]})
        );
        assert_eq!(m[4]["toolCallId"], "c2");
        assert_eq!(m.len(), 5);
        let turn = all.iter().find(|e| e["kind"] == "agent.turn").unwrap();
        assert_eq!(turn["data"]["input_tokens"], 60, "{turn}");
        assert_eq!(turn["data"]["output_tokens"], 20);
    }
}

#[test]
fn gemini_is_told_of_one_call_after_the_other() {
    let (url, asked) = service(|b, n| {
        let calls = match n {
            0 => json!([
                call("c1", "half", json!({"n": 8})),
                call("c2", "half", json!({"n": 6}))
            ]),
            _ => json!([call("c3", "submit", json!({"r": "four"}))]),
        };
        either(b, generic("", calls, "stop"))
    });
    let (out, _) = play(&program(&url, "google.gemini-2.5-flash", "", HALVES));
    done(&out, "four");
    let asked = asked.lock().unwrap();
    let m = asked[1].2["chatRequest"]["messages"].as_array().unwrap();
    let told: Vec<_> = (m[2..].iter())
        .map(|m| match m["role"] == "TOOL" {
            true => format!("got {}", m["toolCallId"].as_str().unwrap()),
            false => format!("call {}", m["toolCalls"][0]["id"].as_str().unwrap()),
        })
        .collect();
    assert_eq!(told, ["call c1", "got c1", "call c2", "got c2"]);
}

/// Cohere's older form: a history, the words of now, and calls with no ids.
#[test]
fn a_model_of_cohere_is_asked_in_its_own_form() {
    for (settings, streamed) in [("", false), ("quiet: 30s", true)] {
        let (url, asked) = service(|b, n| {
            let (name, args) = match n {
                0 => ("half", json!({"n": 8})),
                1 => ("half", json!({"n": 4})),
                _ => ("submit", json!({"r": "two"})),
            };
            let calls = json!([{"name": name, "parameters": args}]);
            let usage = json!({"promptTokens": 50, "completionTokens": 9, "totalTokens": 59});
            let whole = json!({"apiFormat": "COHERE", "text": "I halve it.", "finishReason": "COMPLETE",
                "toolCalls": calls, "usage": usage});
            match b["isStream"] == true {
                // The last two say again all that came before.
                true => (
                    200,
                    json!([{"apiFormat": "COHERE", "text": "I halve"}, {"apiFormat": "COHERE", "text": " it."},
                        {"apiFormat": "COHERE", "text": "I halve it.", "toolCalls": calls},
                        {"apiFormat": "COHERE", "text": "I halve it.", "toolCalls": calls, "chatHistory": [],
                         "finishReason": "COMPLETE", "usage": usage}]),
                ),
                false => (
                    200,
                    json!({"modelId": "m", "modelVersion": "1", "chatResponse": whole}),
                ),
            }
        });
        let settings = format!(r#"{settings} stop: ["END"]  system: "Be brief.""#);
        let (out, all) = play(&program(
            &url,
            "cohere.command-r-plus-08-2024",
            &settings,
            HALVES,
        ));
        done(&out, "two");
        let asked = asked.lock().unwrap();
        let c = &asked[0].2["chatRequest"];
        assert_eq!(c["apiFormat"], "COHERE");
        assert_eq!(c.get("isStream").is_some(), streamed);
        assert_eq!(c["stopSequences"], json!(["END"]));
        assert!(c["preambleOverride"]
            .as_str()
            .unwrap()
            .contains("Be brief."));
        assert_eq!(c["chatHistory"], json!([]));
        assert!(c["message"].as_str().unwrap().contains("Halve 8."));
        let n = json!({"type": "int", "description": "", "isRequired": true});
        assert_eq!(c["tools"][0]["parameterDefinitions"], json!({"n": n}));
        // The third request: what the last call gave stands apart, the rest
        // is history.
        let c = &asked[2].2["chatRequest"];
        assert_eq!(c["message"], "");
        let gave = |n: i64, out: &str| json!([{"call": {"name": "half", "parameters": {"n": n}}, "outputs": [{"output": out}]}]);
        assert_eq!(c["toolResults"], gave(4, "2"));
        let h = c["chatHistory"].as_array().unwrap();
        let roles: Vec<_> = h.iter().map(|m| m["role"].as_str().unwrap()).collect();
        assert_eq!(roles, ["USER", "CHATBOT", "TOOL", "CHATBOT"]);
        assert_eq!(h[1]["message"], "I halve it.");
        assert_eq!(
            h[1]["toolCalls"],
            json!([{"name": "half", "parameters": {"n": 8}}])
        );
        assert_eq!(h[2]["toolResults"], gave(8, "4"));
        let turn = all.iter().find(|e| e["kind"] == "agent.turn").unwrap();
        assert_eq!(turn["data"]["input_tokens"], 50, "{turn}");
    }
}

#[test]
fn a_cluster_of_ones_own_is_asked_by_its_id() {
    let id = "ocid1.generativeaiendpoint.oc1.us-chicago-1.x";
    let (url, asked) = service(|b, _| {
        let words = json!([{"type": "THINKING", "thinking": "Hm."}, {"type": "TEXT", "text": "{\"r\": \"Good day.\"}"}]);
        let whole = json!({"apiFormat": "COHEREV2", "id": "1", "finishReason": "COMPLETE",
            "message": {"role": "ASSISTANT", "content": words}});
        match b["isStream"] == true {
            true => (
                200,
                json!([{"apiFormat": "COHEREV2", "message": whole["message"]}, {"finishReason": "COMPLETE"}]),
            ),
            false => (200, json!({"chatResponse": whole})),
        }
    });
    let settings = r#"tools: none  thinking: medium  parameters: { apiFormat: "COHEREV2" }"#;
    let task = r#"task find -> r: Text { goal: "Say hello."  ensure r.len > 1 }"#;
    let (out, _) = play(&program(&format!("{url}/20231130/"), id, settings, task));
    done(&out, "Good day.");
    let asked = asked.lock().unwrap();
    assert_eq!(asked[0].0, "/20231130/actions/chat");
    let b = &asked[0].2;
    assert_eq!(
        b["servingMode"],
        json!({"servingType": "DEDICATED", "endpointId": id})
    );
    assert_eq!(b["chatRequest"]["apiFormat"], "COHEREV2");
    assert_eq!(b["chatRequest"]["thinking"], json!({"type": "ENABLED"}));
}

/// With `tool_calls: json` the shape of the answer is asked for.
#[test]
fn the_shape_of_an_answer_is_asked_for() {
    for (model, form) in [
        ("xai.grok-4", "JSON_SCHEMA"),
        ("cohere.command-a-03-2025", "JSON_OBJECT"),
    ] {
        let (url, asked) = service(|b, _| match b["apiFormat"] == "COHERE" {
            true => (
                200,
                json!({"chatResponse": {"text": "{\"n\": 3}", "finishReason": "COMPLETE"}}),
            ),
            false => (200, generic("{\"n\": 3}", Value::Null, "stop")),
        });
        let task = r#"task find -> n: Int { goal: "How many?"  ensure n > 1  on fail { notify owner "no" } }
  let r = "{n}""#;
        let (out, _) = play(&program(&url, model, "tool_calls: json", task));
        done(&out, "3");
        let asked = asked.lock().unwrap();
        let f = &asked[0].2["chatRequest"]["responseFormat"];
        assert_eq!(f["type"], form);
        let schema = if form == "JSON_SCHEMA" {
            &f["jsonSchema"]["schema"]
        } else {
            &f["schema"]
        };
        assert!(schema["properties"]["n"].is_object(), "{f}");
    }
}

#[test]
fn an_answer_that_did_not_end_well_fails_as_what_it_was() {
    for (end, why) in [
        ("length", "was cut at `max_tokens: 50`"),
        ("MAX_TOKENS", "was cut at `max_tokens: 50`"),
        ("content_filter", "a filter of the provider"),
        ("ERROR", "ended in an error: ERROR"),
    ] {
        for settings in ["max_tokens: 50", "max_tokens: 50  quiet: 30s"] {
            let (url, _) = service(move |b, _| either(b, generic("Half", json!([]), end)));
            let (out, _) = play(&program(&url, "openai.gpt-oss-120b", settings, HALVES));
            let Outcome::Failed(said) = &out else {
                panic!("{out:?}")
            };
            assert!(said.contains(why), "{end}, {settings}: {said}");
        }
    }
    let (url, _) = service(|_, _| {
        (
            200,
            json!([{"message": {"content": [{"type": "TEXT", "text": "Hal"}]}}, {"code": "429", "message": "Too many requests"}]),
        )
    });
    let (out, _) = play(&program(&url, "openai.gpt-oss-120b", "quiet: 30s", HALVES));
    let Outcome::Failed(said) = &out else {
        panic!("{out:?}")
    };
    assert!(said.contains("Too many requests (429)"), "{said}");
}

// ---- an agent that Oracle's cloud runs ----

fn hosted(url: &str, tasks: &str) -> String {
    format!(
        r#"use roles {{ owner }}
agent help(plan: Text) {{
  provider: remote  interface: oci  url: "{url}/20240531/agentEndpoints/ocid1.genaiagentendpoint.a"
  oci {{ tenancy: "ocid1.tenancy.a"  user: "ocid1.user.b"  fingerprint: "20:3b"  key: ORACLE_TEST_KEY }}
  on fail {{ retry 0  notify owner "The desk did not answer"  abort }}
}}
type Order {{ item: Text, count: Int }}
/// How many are left.
workflow left(sku: Text) -> Int {{ return sku.len }}
workflow agree(question: Text, choices: List<Text>) -> Text {{ return (choices.first ?? "").lower }}
main() -> Text {{
  {tasks}
}}
"#
    )
}

/// A key of this test alone, made as it begins.
fn with_a_key() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let made = std::process::Command::new("openssl")
            .args([
                "genpkey",
                "-algorithm",
                "RSA",
                "-pkeyopt",
                "rsa_keygen_bits:2048",
            ])
            .output()
            .expect("openssl makes the key of this test");
        assert!(made.status.success());
        std::env::set_var("ORACLE_TEST_KEY", String::from_utf8(made.stdout).unwrap());
    });
}

fn says(text: &str) -> Value {
    json!({"message": {"role": "AGENT", "content": {"text": text}, "timeCreated": "2026-12-27T10:00:00Z"}})
}

/// The first request opens a session, and each after it is answered with the
/// next of these.
fn agent(answers: Vec<Value>) -> (String, Asked) {
    with_a_key();
    service(move |_, n| match n {
        0 => (200, json!({"id": "ocid1.session.s"})),
        n => (200, answers[(n - 1).min(answers.len() - 1)].clone()),
    })
}

#[test]
fn an_agent_of_oracles_cloud_is_given_a_task_and_goes_on_with_the_next() {
    let mut first = says("```json\n{\"item\": \"cup\", \"count\": 2}\n```");
    first["traces"] = json!([{"traceType": "GENERATION_TRACE", "usage": [
        {"modelDetails": {"modelName": "m"}, "usageDetails": {"inputTokenCount": 30, "outputTokenCount": 4}}]}]);
    let mut second = says("Two cups it is.");
    second["message"]["content"]["citations"] =
        json!([{"sourceText": "Cups are sold in pairs.", "title": "House rules"}]);
    let (url, asked) = agent(vec![first, second]);
    let (out, journal) = play(&hosted(
        &url,
        r#"order: Order = task read { by: help("gold")  goal: "What do they want?"  ensure order.count > 0 }
  told: Text = task tell { by: help("gold")  goal: "Say it."  conversation: work(read).conversation  ensure told.len > 1 }
  return "{order.count}: {told}""#,
    ));
    done(&out, "2: Two cups it is.");
    let asked = asked.lock().unwrap();
    let paths: Vec<&str> = asked.iter().map(|a| a.0.as_str()).collect();
    let at = "/20240531/agentEndpoints/ocid1.genaiagentendpoint.a";
    let (session, chat) = (format!("{at}/sessions"), format!("{at}/actions/chat"));
    // One session for both: the second task goes on in it.
    assert_eq!(paths, [session.as_str(), &chat, &chat]);
    let mut names = vec![];
    for (_, heads, _) in asked.iter() {
        assert!(
            heads.contains("authorization: signature version=\"1\""),
            "{heads}"
        );
        let name = heads.lines().find(|l| l.starts_with("opc-retry-token:"));
        names.push(name.expect("a name to be sent again under").to_string());
    }
    names.dedup();
    assert_eq!(names.len(), 3, "each request has a name of its own");
    let sent = &asked[1].2;
    assert_eq!(sent["sessionId"], "ocid1.session.s");
    assert_eq!(sent["shouldStream"], false);
    let words = sent["userMessage"].as_str().unwrap();
    for part in [
        "What do they want?",
        r#"{"plan":"gold"}"#,
        "Answer with JSON",
    ] {
        assert!(words.contains(part), "{words}");
    }
    assert!(!asked[2].2["userMessage"].as_str().unwrap().contains("JSON"));
    let turns: Vec<&Value> = journal
        .iter()
        .filter(|e| e["kind"] == "agent.turn")
        .collect();
    assert_eq!(turns[0]["data"]["input_tokens"], 30, "{}", turns[0]);
    assert_eq!(turns[0]["data"]["output_tokens"], 4);
}

#[test]
fn an_agent_of_oracles_cloud_calls_a_tool_and_asks_for_a_yes() {
    let wants = json!({"requiredActions": [
        {"requiredActionType": "FUNCTION_CALLING_REQUIRED_ACTION", "actionId": "a1",
         "functionCall": {"name": "left", "arguments": "{\"sku\": \"cups\"}"}},
        {"requiredActionType": "HUMAN_APPROVAL_REQUIRED_ACTION", "actionId": "a2",
         "message": "Look into the stock?", "options": ["APPROVE", "DENY"]}]});
    let task = r#"r: Text = task ask { by: help("gold")  goal: "How many cups are left?"  tools: [left]  questions: agree  ensure r.contains("4")  on fail { retry 1 in place  notify owner "Refused"  abort } }
  return r"#;
    let answers = vec![wants, says("Some are left."), says("There are 4.")];
    let (url, asked) = agent(answers);
    let (out, _) = play(&hosted(&url, task));
    done(&out, "There are 4.");
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 4);
    let sent = &asked[2].2;
    assert_eq!(sent["sessionId"], "ocid1.session.s");
    assert!(sent["userMessage"].is_null(), "{sent}");
    assert_eq!(
        sent["performedActions"],
        json!([
            {"performedActionType": "FUNCTION_CALLING_PERFORMED_ACTION", "actionId": "a1", "functionCallOutput": "4"},
            {"performedActionType": "HUMAN_APPROVAL_PERFORMED_ACTION", "actionId": "a2", "chosenOption": "APPROVE"}
        ])
    );
    // What was refused is said in the same session, and nothing is said twice.
    let again = asked[3].2["userMessage"].as_str().unwrap();
    assert!(
        again.starts_with("Your last result was refused: "),
        "{again}"
    );
    assert!(!again.contains("How many cups"), "{again}");
}

#[test]
fn what_an_agent_of_oracles_cloud_cannot_be_given_is_said() {
    let task = |settings: &str| {
        format!(
            r#"r: Text = task ask {{ by: help("gold")  goal: "How many?"  ensure r.len > 1  {settings} }}  return r"#
        )
    };
    let fails = |answer: Value, settings: &str, why: &str| {
        let (url, _) = agent(vec![answer]);
        let (out, _) = play(&hosted(&url, &task(settings)));
        let Outcome::Failed(said) = &out else {
            panic!("{out:?}, for {why}")
        };
        assert!(said.contains(why), "{said}\nnot: {why}");
    };
    let call = json!({"requiredActions": [{"requiredActionType": "FUNCTION_CALLING_REQUIRED_ACTION",
        "actionId": "a", "functionCall": {"name": "price", "arguments": "{}"}}]});
    fails(
        call,
        "tools: [left]",
        "the task has no tool of that name: `tools: [price]`",
    );
    let yes = json!({"requiredActions": [{"requiredActionType": "HUMAN_APPROVAL_REQUIRED_ACTION",
        "actionId": "a", "message": "Shall I?", "options": ["YES", "DENY"]}]});
    fails(yes.clone(), "", "asks its caller for a yes: \"Shall I?\"");
    let mut other = yes;
    other["requiredActions"][0]["requiredActionType"] = json!("SING_REQUIRED_ACTION");
    fails(
        other,
        "",
        "waits for its caller to do something this engine does not know",
    );
    let guarded = json!({"guardrailResult": "{\"input\": \"blocked\"}"});
    fails(guarded, "", "answered nothing, and its guardrails say");
    let failed =
        json!({"traces": [{"traceType": "ERROR_TRACE", "errorMessage": "The tool is gone"}]});
    fails(failed, "", "failed: The tool is gone");

    let ok = hosted("https://a.example", &task(""));
    assert!(Program::parse(&ok).is_ok());
    let refused = |src: String, why: &str| {
        let said = Program::parse(&src)
            .err()
            .unwrap_or_else(|| panic!("accepted, for {why}"));
        assert!(
            said.join("\n").contains(why),
            "{}\nnot: {why}",
            said.join("\n")
        );
    };
    refused(
        ok.replace("/agentEndpoints/", "/agents/"),
        "its `url` is that of the agent's endpoint",
    );
    refused(
        ok.replace("plan: Text", "plan: File"),
        "`plan` holds a file",
    );
    refused(
        ok.replace("interface: oci", "interface: oci  poll: 1s"),
        "nothing to `poll`",
    );
    // Any other remote agent works with its own tools.
    let with = hosted("https://a.example", &task("tools: [left]"));
    assert!(Program::parse(&with).is_ok());
    refused(with.replace("interface: oci", ""), "cannot be handed over");
}

#[test]
fn what_oracle_would_refuse_is_refused_before() {
    let ok = program("https://a.example", "meta.llama", "", HALVES);
    assert!(Program::parse(&ok).is_ok());
    // The address may stand in a variable, as any agent's.
    let held = ok.replace(r#""https://a.example""#, "ORACLE_URL");
    assert!(Program::parse(&held).is_ok(), "{held}");
    let refused = |src: String, why: &str| {
        let said = Program::parse(&src)
            .err()
            .unwrap_or_else(|| panic!("accepted, for {why}"));
        assert!(
            said.join("\n").contains(why),
            "{}\nnot: {why}",
            said.join("\n")
        );
    };
    let with = |settings: &str| program("https://a.example", "meta.llama", settings, HALVES);
    refused(
        ok.replace(
            r#"headers { "opc-compartment-id": "ocid1.compartment.a" }"#,
            "",
        ),
        "each request says whose compartment it is of",
    );
    refused(
        ok.replace(r#"url: "https://a.example""#, ""),
        "it needs the `url` of the service",
    );
    refused(
        ok.replace("interface: oci", "interface: oracle"),
        "or `oci` (Oracle's Generative AI service), not `oracle`",
    );
    refused(
        with("thinking: max"),
        "off, low, medium or high there, not `max`",
    );
    refused(
        with(r#"parameters: { apiFormat: "LLAMA" }"#),
        "`apiFormat` is \"GENERIC\", \"COHERE\" or \"COHEREV2\"",
    );
    refused(
        with("parameters: { topP: 0.5 }"),
        "holds `topP`, which is a setting of the agent: `top_p: ...`",
    );
    refused(
        with("parameters: { isStream: true }"),
        "holds `isStream`, which the engine writes itself",
    );
    refused(
        program(
            "https://a.example",
            "cohere.command-r",
            "thinking: low",
            HALVES,
        ),
        "a model of Cohere is told how to think in its newer form alone",
    );
}
