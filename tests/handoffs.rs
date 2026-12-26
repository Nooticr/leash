//! A task that goes from one agent to another (`handoffs:`), agents that talk
//! with one of them leading (`speakers:`), and what an agent brings to every
//! task it does (`tools:` and `knows:` in its declaration).

use leash::Program;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex};

const BIN: &str = env!("CARGO_BIN_EXE_leash");

const SHOP: &str = r#"
use roles { owner }

tools shop {
  url: "http://127.0.0.1:PORT/mcp"
  tool refund(invoice: Text) -> Text once "Gives money back on an invoice."
  tool invoices(who: Text) -> Text reads "The invoices of a customer."
  tool status(service: Text) -> Text reads "The state of a service."
}

agent triage { provider: PROVIDER  model: "m"  system: "You answer customers." }
agent billing { provider: PROVIDER  model: "m"  system: "You handle money."  tools: [invoices, refund] }
agent tech { provider: PROVIDER  model: "m"  system: "You handle faults."  tools: [status] }

workflow help(question: Text, who: Text) -> Text {
  task reply -> answer: Text {
    by: triage
    goal: "Answer {who}: {question}"
    handoffs: [billing, tech] up to 3
    ensure answer.len > 3 else "say something"
  }
  let done = work(reply)
  say "by {done.by} after {done.attempts}"
  say done.log
  return answer
}
"#;

fn shop(rest: &str) -> String {
    format!("{SHOP}{rest}")
        .replace("PROVIDER", "anthropic")
        .replace("PORT", "9")
}

fn refused(src: &str, why: &str) {
    let said = match Program::parse(src) {
        Ok(_) => panic!("accepted:\n{src}"),
        Err(e) => e.join("\n"),
    };
    assert!(said.contains(why), "{said}\n--- does not say\n{why}");
}

/// Every test of a program holds, and again when it is played again.
fn all_pass(src: &str) {
    let p = Program::parse(src).unwrap_or_else(|e| panic!("{}\n{src}", e.join("\n")));
    for _ in 0..2 {
        let all = p.test();
        assert!(!all.is_empty());
        for r in all {
            assert!(
                r.failures.is_empty(),
                "\"{}\":\n{}",
                r.name,
                r.failures.join("\n")
            );
        }
    }
}

/// A model's service and a shop's tools, which answer what a test gives them,
/// one answer a request, and keep what they were sent.
struct Service {
    port: u16,
    asked: Arc<Mutex<Vec<Value>>>,
    called: Arc<Mutex<Vec<Value>>>,
    answers: Arc<Mutex<Value>>,
}

impl Service {
    /// What it answers from here on, and nothing asked yet.
    fn begin(&self, answers: Value) {
        *self.answers.lock().unwrap() = answers;
        self.asked.lock().unwrap().clear();
        self.called.lock().unwrap().clear();
    }
}

fn answered(s: &mut TcpStream, code: &str, v: &Value) {
    let b = v.to_string();
    let _ = write!(
        s,
        "HTTP/1.1 {code}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{b}",
        b.len()
    );
}

/// One turn, as each door writes it: words, and calls.
fn turn(anthropic: bool, i: usize, a: &Value) -> Value {
    let text = a["text"].as_str();
    let calls = a["calls"].as_array().cloned().unwrap_or_default();
    if anthropic {
        let mut c: Vec<Value> = text
            .map(|t| json!({"type": "text", "text": t}))
            .into_iter()
            .collect();
        for (k, x) in calls.iter().enumerate() {
            c.push(
                json!({"type": "tool_use", "id": format!("t{i}_{k}"), "name": x[0], "input": x[1]}),
            );
        }
        let stop = if calls.is_empty() {
            "end_turn"
        } else {
            "tool_use"
        };
        return json!({"type": "message", "role": "assistant", "content": c, "stop_reason": stop, "usage": {"input_tokens": 10, "output_tokens": 5}});
    }
    let mut m = json!({"role": "assistant", "content": text});
    if !calls.is_empty() {
        let all = calls.iter().enumerate();
        m["tool_calls"] = all
            .map(|(k, x)| json!({"id": format!("t{i}_{k}"), "type": "function", "function": {"name": x[0], "arguments": x[1].to_string()}}))
            .collect();
    }
    json!({"choices": [{"message": m, "finish_reason": if calls.is_empty() { "stop" } else { "tool_calls" }}], "usage": {"prompt_tokens": 10, "completion_tokens": 5}})
}

fn service(answers: Value) -> Service {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let (asked, called) = (Arc::new(Mutex::new(vec![])), Arc::new(Mutex::new(vec![])));
    let answers = Arc::new(Mutex::new(answers));
    let (a, c, says) = (asked.clone(), called.clone(), answers.clone());
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            let mut r = BufReader::new(s.try_clone().unwrap());
            let mut first = String::new();
            if r.read_line(&mut first).unwrap_or(0) == 0 {
                continue;
            }
            let mut len = 0;
            loop {
                let mut line = String::new();
                if r.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                    break;
                }
                if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
                    len = n.trim().parse().unwrap_or(0);
                }
            }
            let mut b = vec![0; len];
            let _ = r.read_exact(&mut b);
            let body: Value = serde_json::from_slice(&b).unwrap_or(Value::Null);
            if first.starts_with("GET") {
                answered(&mut s, "405 Method Not Allowed", &json!({}));
                continue;
            }
            if first.contains("/mcp") {
                let result = match body["method"].as_str().unwrap_or("") {
                    "initialize" => {
                        json!({"protocolVersion": body["params"]["protocolVersion"], "capabilities": {"tools": {}}, "serverInfo": {"name": "shop", "version": "1"}})
                    }
                    "tools/list" => {
                        let tool = |n: &str, p: &str| json!({"name": n, "description": n, "inputSchema": {"type": "object", "properties": {p: {"type": "string"}}, "required": [p]}});
                        json!({"tools": [tool("refund", "invoice"), tool("invoices", "who"), tool("status", "service")]})
                    }
                    "tools/call" => {
                        c.lock().unwrap().push(body["params"].clone());
                        let t = match body["params"]["name"].as_str().unwrap_or("") {
                            "refund" => "refunded",
                            "invoices" => "inv-7",
                            _ => "up",
                        };
                        json!({"content": [{"type": "text", "text": t}]})
                    }
                    _ => {
                        answered(&mut s, "202 Accepted", &json!({}));
                        continue;
                    }
                };
                answered(
                    &mut s,
                    "200 OK",
                    &json!({"jsonrpc": "2.0", "id": body["id"], "result": result}),
                );
                continue;
            }
            let i = {
                let mut all = a.lock().unwrap();
                all.push(body);
                all.len() - 1
            };
            let all = says.lock().unwrap().as_array().unwrap().clone();
            let now = &all[i.min(all.len() - 1)];
            match now["status"].as_u64() {
                Some(n) => answered(
                    &mut s,
                    &format!("{n} Busy"),
                    &json!({"error": {"message": "busy"}}),
                ),
                None => answered(&mut s, "200 OK", &turn(first.contains("/messages"), i, now)),
            }
        }
    });
    Service {
        port,
        asked,
        called,
        answers,
    }
}

fn folder(name: &str, src: &str) -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!("leash-handoffs-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("main.leash"), src).unwrap();
    d
}

fn leash(dir: &Path, args: &[&str]) -> Output {
    let mut c = Command::new(BIN);
    c.args(args).current_dir(dir).env("K", "k");
    c.env("NO_PROXY", "127.0.0.1").env("no_proxy", "127.0.0.1");
    c.env_remove("LEASH_TRACE").stdin(Stdio::null());
    c.output().unwrap()
}

/// A program with every agent at that service.
fn at(src: &str, s: &Service, provider: &str) -> String {
    let model = format!(
        "provider: {provider}  url: \"http://127.0.0.1:{}/v1\"  key: K",
        s.port
    );
    src.replace("provider: PROVIDER", &model)
        .replace("PORT", &s.port.to_string())
}

/// What a request says to its model, message by message: who, and what.
fn read(body: &Value) -> Vec<(String, String)> {
    let mut out = vec![];
    match &body["system"] {
        Value::String(s) => out.push(("system".into(), s.clone())),
        Value::Array(all) => {
            let all: Vec<&str> = all.iter().filter_map(|x| x["text"].as_str()).collect();
            out.push(("system".into(), all.join("\n")));
        }
        _ => {}
    }
    for m in body["messages"].as_array().unwrap() {
        let mut said = match &m["content"] {
            Value::Array(all) => all
                .iter()
                .map(|x| match x["type"].as_str().unwrap_or("") {
                    "tool_use" => format!("[{} {}]", x["name"].as_str().unwrap(), x["input"]),
                    "tool_result" => match &x["content"] {
                        Value::String(s) => format!("[= {s}]"),
                        v => format!("[= {}]", v[0]["text"].as_str().unwrap_or("")),
                    },
                    _ => x["text"].as_str().unwrap_or("").to_string(),
                })
                .collect::<Vec<_>>()
                .join("\n"),
            v => v.as_str().unwrap_or("").to_string(),
        };
        for c in m["tool_calls"].as_array().into_iter().flatten() {
            let f = &c["function"];
            said.push_str(&format!(
                "[{} {}]",
                f["name"].as_str().unwrap(),
                f["arguments"].as_str().unwrap()
            ));
        }
        out.push((m["role"].as_str().unwrap().into(), said));
    }
    out
}

fn tools(body: &Value) -> Vec<String> {
    let all = body["tools"].as_array().into_iter().flatten();
    let name = |t: &Value| {
        t["name"]
            .as_str()
            .or(t["function"]["name"].as_str())
            .map(String::from)
    };
    all.filter_map(name).collect()
}

#[test]
fn a_test_says_whom_a_task_goes_to() {
    all_pass(&shop(
        r#"
test "to billing, who pays back" {
  task reply hands over to billing "a refund" then calls invoices(who: "ana") then calls refund(invoice: "inv-7") then returns "On its way."
  tool invoices returns "inv-7"
  tool refund returns "refunded"
  run help(question: "money back", who: "ana") as owner
  expect result == "On its way."
  expect said "by billing after 1"
  expect said "(triage, to billing) a refund"
  expect event task.handed in reply
  expect called refund(invoice: "inv-7")
}
test "it stays" {
  task reply returns "Hello Ana"
  run help(question: "hello", who: "ana") as owner
  expect said "by triage after 1"
  expect !event task.handed
}
test "there and back, and refused once" {
  task reply hands over to tech "a fault" then calls status(service: "web") then hands over to triage "it is up" then returns "no" then returns "All is well."
  tool status returns "up"
  run help(question: "is it down?", who: "ana") as owner
  expect result == "All is well."
  expect said "by triage after 2"
}
"#,
    ));
}

/// Who is given the floor has every tool it brings, and of the task's own
/// none but those: also where the leader is offered the same one.
#[test]
fn a_speaker_keeps_a_tool_the_leader_has_too() {
    let talk = |more: &str| {
        format!(
            r#"
use roles {{ owner }}
tools parks {{ url: "http://127.0.0.1:9"  tool width(of: Text) -> Text reads "How wide."  tool shut(what: Text) -> Text reads "Shut." }}
agent chair {{ provider: anthropic  model: "m" }}
agent ecology {{ provider: anthropic  model: "m"  tools: [width] }}
workflow talk() -> Text {{
  task t3 -> f: Text {{ by: chair  goal: "Go"  tools: [width, shut]  speakers: [ecology] up to 4  ensure f.words >= 2 else "x" }}
  return f
}}
test "it asks" {{
  tool width returns "2 m"
  tool shut returns "yes"
  task t3 hands over to ecology "how wide is it?" then calls {more} then says "2 m, they say." then returns "It is 2 m."
  run talk() as owner
  expect result == "It is 2 m."
}}
"#
        )
    };
    all_pass(&talk("width(of: \"path\")"));
    let shut = talk("shut(what: \"path\")");
    let p = Program::parse(&shut).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let journal = &p.test()[0].journal;
    let denied = |e: &&Value| e["kind"] == "tool.denied" && e["data"]["tool"] == "shut";
    assert_eq!(journal.iter().filter(denied).count(), 1);
}

#[test]
fn a_talk_is_led_by_one() {
    let talk = r#"
use roles { owner }
agent editor { provider: anthropic  model: "m" }
agent critic { provider: anthropic  model: "m" }
agent writer { provider: anthropic  model: "m" }
workflow slogan(product: Text) -> Text {
  task agree -> slogan: Text {
    by: editor
    goal: "A slogan for {product}."
    speakers: [critic, writer] up to 6
    ensure slogan.len > 3 else "a slogan"
  }
  say work(agree).log
  say "by {work(agree).by} after {work(agree).attempts}"
  return slogan
}
"#;
    all_pass(&format!(
        r#"{talk}
test "each says its words" {{
  task agree hands over to writer "a first one" then says "Shoes that walk for you" then hands over to critic "well?" then says "Too long." then returns "Walk on."
  run slogan(product: "shoes") as owner
  expect result == "Walk on."
  expect said "(writer) Shoes that walk for you"
  expect said "(editor, to critic) well?"
  expect said "by editor after 1"
}}
"#
    ));
    let says = |line: &str| {
        format!("{talk}\ntest \"x\" {{ {line} run slogan(product: \"s\") as owner expect done }}")
    };
    refused(
        &says("task agree hands over to nobody \"x\" then returns \"abcd\""),
        "task `agree` cannot go to `nobody`: it goes from hand to hand among `editor`, `critic`, `writer`",
    );
    refused(
        &talk.replace("speakers: [critic, writer]", "speakers: [editor, writer]"),
        "`editor` leads the talk, and is not one of its `speakers`",
    );
    refused(
        &shop("test \"x\" { task reply says \"hm\" run help(question: \"q\", who: \"a\") as owner expect done }"),
        "`says` is what an agent answers that was given the floor",
    );
}

#[test]
fn whoever_takes_over_reads_what_was_said_and_has_its_own_tools() {
    for provider in ["anthropic", "openai"] {
        let s = service(json!([
            {"text": "One moment.", "calls": [["hand_over", {"to": "billing", "why": "She wants her money back."}]]},
            {"calls": [["invoices", {"who": "ana"}]]},
            {"text": "Found it.", "calls": [["refund", {"invoice": "inv-7"}]]},
            {"calls": [["hand_over", {"to": "tech", "why": "And the site is down."}]]},
            {"calls": [["status", {"service": "web"}]]},
            {"calls": [["submit", {"answer": "Paid back, and it is up."}]]},
        ]));
        let d = folder(&format!("whole-{provider}"), &at(SHOP, &s, provider));
        let args = [
            "run",
            ".",
            "help",
            "question=money",
            "who=ana",
            "--as",
            "owner",
        ];
        let out = leash(&d, &[&args[..], &["--journal", "r.jsonl"]].concat());
        let said = String::from_utf8_lossy(&out.stdout).to_string();
        assert!(
            out.status.success(),
            "{said}{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(said.contains("by tech after 1"), "{said}");
        let asked = s.asked.lock().unwrap();
        assert_eq!(asked.len(), 6);
        assert_eq!(tools(&asked[0]), ["calc", "submit", "hand_over"]);
        assert_eq!(
            tools(&asked[1]),
            ["invoices", "refund", "calc", "submit", "hand_over"]
        );
        assert_eq!(tools(&asked[4]), ["status", "calc", "submit", "hand_over"]);
        let last = read(&asked[4]);
        assert!(last[0].1.contains("You handle faults."), "{last:#?}");
        let whole = last
            .iter()
            .map(|(_, t)| t.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        for part in [
            "(triage) One moment.",
            "(triage hands this to billing) She wants her money back.",
            "[refund {\"invoice\":\"inv-7\"}]",
            "refunded",
            "(billing hands this to tech) And the site is down.",
            "You are tech, and this task is yours now",
        ] {
            assert!(whole.contains(part), "no {part:?} in\n{whole}");
        }
        assert_eq!(s.called.lock().unwrap().len(), 3);
        // The record, as a test: it holds.
        let out = leash(
            &d,
            &["test", ".", "--from", "r.jsonl", "--name", "as it was"],
        );
        let said = String::from_utf8_lossy(&out.stdout).to_string()
            + &String::from_utf8_lossy(&out.stderr);
        assert!(said.contains("it passes"), "{said}");
        assert!(said.contains("hands over to billing"), "{said}");
    }
}

#[test]
fn a_run_that_died_goes_on_with_whoever_had_the_task() {
    let mut first = vec![
        json!({"calls": [["hand_over", {"to": "billing", "why": "money"}]]}),
        json!({"calls": [["refund", {"invoice": "inv-7"}]]}),
    ];
    first.push(json!({"calls": [["submit", {"answer": "Paid back."}]]}));
    let s = service(json!(first));
    let d = folder("died", &at(SHOP, &s, "anthropic"));
    let args = [
        "run",
        ".",
        "help",
        "question=money",
        "who=ana",
        "--as",
        "owner",
        "--journal",
        "r.jsonl",
    ];
    assert!(leash(&d, &args).status.success());
    let all = std::fs::read_to_string(d.join("r.jsonl")).unwrap();
    // Cut after each line of the record, and taken up again: the refund is
    // made once, and nobody is asked again who had handed over.
    let lines: Vec<&str> = all.lines().collect();
    let kind = |l: &str| serde_json::from_str::<Value>(l).unwrap()["kind"].clone();
    for cut in 2..lines.len() {
        // Whether a call that was cut off was made is not known: another test.
        if kind(lines[cut - 1]) == "tool.called" {
            continue;
        }
        let of = |k: &str| lines[..cut].iter().filter(|l| kind(l) == k).count();
        s.begin(json!(first[of("agent.turn").min(2)..]));
        std::fs::write(d.join("r.jsonl"), lines[..cut].join("\n") + "\n").unwrap();
        let out = leash(&d, &args);
        let said = String::from_utf8_lossy(&out.stdout).to_string()
            + &String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "cut at {cut}: {said}");
        assert!(said.contains("Paid back."), "cut at {cut}: {said}");
        assert_eq!(
            s.called.lock().unwrap().len(),
            1 - of("tool.returned").min(1),
            "cut at {cut}: {said}"
        );
    }
}

#[test]
fn it_changes_hands_as_often_as_it_says_and_only_among_its_own() {
    let s = service(json!([
        {"calls": [["hand_over", {"to": "nobody", "why": "x"}]]},
        {"calls": [["hand_over", {"to": "tech"}]]},
        {"calls": [["hand_over", {"to": "tech", "why": "a fault"}]]},
        {"calls": [["hand_over", {"to": "billing", "why": "money"}]]},
        {"calls": [["hand_over", {"to": "triage", "why": "not mine"}]]},
        {"calls": [["submit", {"answer": "Done here."}]]},
    ]));
    let d = folder("often", &at(SHOP, &s, "anthropic"));
    let args = ["run", ".", "help", "question=q", "who=ana", "--as", "owner"];
    let out = leash(&d, &args);
    let said = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(said.contains("by triage after 1"), "{said}");
    let asked = s.asked.lock().unwrap();
    let last = |i: usize| read(&asked[i]).last().unwrap().1.clone();
    assert!(
        last(1).contains("`nobody` is nobody it can go to: `to` is one of `billing`, `tech`"),
        "{}",
        last(1)
    );
    assert!(
        last(2).contains("`why` is what `tech` reads of you"),
        "{}",
        last(2)
    );
    // Three times, and no more: the last one ends it.
    assert!(!tools(&asked[5]).contains(&"hand_over".to_string()));
    assert!(!last(5).contains("hand it over"), "{}", last(5));
}

#[test]
fn a_task_done_with_a_tool_another_agent_has() {
    let src = SHOP.replace("up to 3", "up to 3\n    requires: [refund]");
    let s = service(json!([
        {"calls": [["submit", {"answer": "Paid back."}]]},
        {"calls": [["hand_over", {"to": "billing", "why": "refund inv-7"}]]},
        {"calls": [["submit", {"answer": "Paid back."}]]},
        {"calls": [["refund", {"invoice": "inv-7"}]]},
        {"calls": [["hand_over", {"to": "triage", "why": "it is paid back"}]]},
        {"calls": [["submit", {"answer": "Paid back."}]]},
    ]));
    let d = folder("another-has", &at(&src, &s, "anthropic"));
    let args = ["run", ".", "help", "question=q", "who=ana", "--as", "owner"];
    let out = leash(&d, &args);
    let said = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(said.contains("by triage after 1"), "{said}");
    let asked = s.asked.lock().unwrap();
    let whole = |i: usize| {
        let all: Vec<String> = read(&asked[i]).into_iter().map(|(_, t)| t).collect();
        all.join("\n")
    };
    let first = whole(0);
    assert!(
        first.contains("This task is done with `refund` (which billing has)"),
        "{first}"
    );
    assert!(
        whole(1).contains("`refund` (which billing has)"),
        "{}",
        whole(1)
    );
    let billing = whole(3);
    assert!(
        billing.contains("This task is done with `refund`: call it"),
        "{billing}"
    );
    // It was paid back by another: that is what the task is done with.
    let back = whole(5);
    assert!(!back.contains("This task is done with"), "{back}");
}

#[test]
fn an_agent_that_took_over_asks_a_person_and_goes_on() {
    let src = format!("{SHOP}\npolicy {{ approve tool_call shop.refund by owner timeout 1h }}\n");
    let s = service(json!([
        {"calls": [["hand_over", {"to": "billing", "why": "refund inv-7"}]]},
        {"calls": [["refund", {"invoice": "inv-7"}]]},
        {"calls": [["submit", {"answer": "Paid back."}]]},
    ]));
    let d = folder("asks", &at(&src, &s, "anthropic"));
    let args = [
        "run",
        ".",
        "help",
        "question=q",
        "who=ana",
        "--as",
        "owner",
        "--journal",
        "r.jsonl",
    ];
    leash(&d, &args);
    assert_eq!(s.called.lock().unwrap().len(), 0);
    let all = std::fs::read_to_string(d.join("r.jsonl")).unwrap();
    let mut asked = all
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap());
    let q = asked.rfind(|e| e["kind"] == "ask.waiting").unwrap();
    let id = q["data"]["id"].as_str().unwrap().to_string();
    let out = leash(&d, &["answer", "r.jsonl", &id, "approve", "--as", "owner"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let out = leash(&d, &args);
    let said = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(said.contains("by billing after 1"), "{said}");
    assert_eq!(s.called.lock().unwrap().len(), 1);
}

#[test]
fn a_task_that_fails_in_other_hands() {
    all_pass(&shop(
        r#"
agent boss { provider: anthropic  model: "m" }
workflow twice(q: Text) -> Text {
  on fail { retry 1 then escalate to boss then notify owner "it failed" }
  task look -> note: Text {
    by: triage
    goal: "Look at {q}."
    handoffs: [tech]
    ensure note.len > 3 else "say something"
  }
  say "by {work(look).by} after {work(look).attempts}"
  return note
}
test "handing over is no failure" {
  task look hands over to tech "a fault" then fails "503 busy" then returns "It is up."
  run twice(q: "web") as owner
  expect said "by tech after 2"
}
test "and whom it is escalated to begins it anew" {
  task look hands over to tech "a fault" then returns "no" then returns "no" then returns "From the boss."
  run twice(q: "web") as owner
  expect result == "From the boss."
  expect said "by boss after 3"
}
"#,
    ));
}

#[test]
fn what_an_agent_brings_is_its_own() {
    let own = |rest: &str| {
        format!(
            r#"
use roles {{ owner }}
tools shop {{
  url: "http://127.0.0.1:9/mcp"
  tool refund(invoice: Text) -> Text once "Gives money back."
  tool find(q: Text) -> Text reads "Finds pages."
}}
agent clerk {{ provider: anthropic  model: "m"  tools: [refund] }}
agent reader {{ provider: anthropic  model: "m"  tools: [find] }}
{rest}
"#
        )
    };
    // A call of what the agent at work was not given is not made.
    all_pass(&own(r#"
workflow a(q: Text) -> Text {
  task look -> note: Text { by: reader  goal: "Look at {q}."  ensure note.len > 3 else "words" }
  return note
}
test "x" {
  task look calls refund(invoice: "1") then returns "Done."
  tool refund returns "ok"
  run a(q: "it") as owner
  expect result == "Done."
  expect !called refund
}
"#));
    refused(
        &own(
            "agent x { provider: anthropic  model: \"m\"  tools: [nothing] }\nmain() { say \"a\" }",
        ),
        "nothing",
    );
}

// What an agent looks up for itself is shown to it, and to no other.
#[test]
fn what_an_agent_knows_is_shown_to_it_alone() {
    let s = service(json!([
        {"calls": [["hand_over", {"to": "tariffs", "why": "a price"}]]},
        {"calls": [["submit", {"answer": "Four euros."}]]},
    ]));
    let d = folder(
        "knows",
        &at(
            r#"
use roles { owner }
knowledge prices { from: "kb/*.md" }
agent desk { provider: PROVIDER  model: "m" }
agent tariffs { provider: PROVIDER  model: "m"  knows: [prices top 1] }
main(question: Text) -> Text {
  task reply -> answer: Text {
    by: desk
    goal: "{question}"
    handoffs: [tariffs]
    ensure answer.len > 3 else "words"
  }
  return answer
}
"#,
            &s,
            "anthropic",
        ),
    );
    std::fs::create_dir_all(d.join("kb")).unwrap();
    std::fs::write(
        d.join("kb/a.md"),
        "# Parcels\n\nA parcel costs four euros.\n",
    )
    .unwrap();
    let args = [
        "run",
        ".",
        "question=What does a parcel cost?",
        "--as",
        "owner",
    ];
    let out = leash(&d, &args);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let asked = s.asked.lock().unwrap();
    let shown = |i: usize| asked[i].to_string().contains("four euros");
    assert!(!shown(0) && shown(1), "{:?}", *asked);
}

// A task that goes from hand to hand was not tried again by it: `leash
// steps` counts one attempt, and no escalation.
#[test]
fn the_steps_count_no_handover_as_a_try() {
    let s = service(json!([
        {"calls": [["hand_over", {"to": "billing", "why": "money"}]]},
        {"calls": [["submit", {"answer": "Paid back."}]]},
    ]));
    let d = folder("steps", &at(SHOP, &s, "anthropic"));
    let args = [
        "run",
        ".",
        "help",
        "question=money",
        "who=ana",
        "--as",
        "owner",
        "--journal",
        "runs/r.jsonl",
    ];
    assert!(leash(&d, &args).status.success());
    let out = leash(&d, &["steps", ".", "--json", "yes"]);
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    let step = &v["versions"][0]["steps"][0];
    assert_eq!(step["first_try_pass"], 1, "{step}");
    assert_eq!(step["escalations"], 0, "{step}");
    assert_eq!(step["attempts"]["mean"], 1.0, "{step}");
    let none = step["spend"].as_array().unwrap();
    assert!(none.iter().all(|s| s["role"] == "producer"), "{step}");
}

const TALK: &str = r#"
use roles { owner, employee, moderator }
type Case { lead: Text }
agent chair { provider: PROVIDER  model: "m" }
agent ecology { provider: PROVIDER  model: "m"  can: ["rivers"] }
workflow debate(q: Text, case: Case) -> Text {
  task talk -> verdict: Text {
    by: chair
    goal: "Settle this: {q}"
    speakers: [ecology, employee(case.lead)] up to 5 timeout 1d
    ensure verdict.words > 2 else "say it in a sentence"
  }
  say work(talk).log
  say "after {work(talk).attempts}"
  return verdict
}
agent critic { provider: PROVIDER  model: "m"  can: ["money"] }
workflow other(q: Text) -> Text {
  task panel -> verdict: Text {
    by: chair
    goal: "Settle this: {q}"
    speakers: [critic] up to 3
    ensure verdict.words > 2 else "say it in a sentence"
  }
  return verdict
}
workflow alone(q: Text) -> Text {
  task alone -> verdict: Text {
    by: chair
    goal: "Settle this: {q}"
    speakers: [employee] up to 5 timeout 1d
    ensure verdict.words > 2 else "say it in a sentence"
  }
  say work(alone).log
  return verdict
}
workflow led(q: Text) -> Text {
  task panel -> verdict: Text {
    by: chair
    goal: "Settle this: {q}"
    speakers: [chair, ecology, employee] up to 3 led by moderator timeout 2h
    ensure verdict.words > 2 else "say it in a sentence"
  }
  say work(panel).log
  return verdict
}
"#;

fn talk(rest: &str) -> String {
    format!("{TALK}{rest}").replace("PROVIDER", "anthropic")
}

#[test]
fn a_person_has_the_floor() {
    all_pass(&talk(
        r#"
test "says their words" {
  task talk hands over to ecology "is the bank safe?" then says "Yes, but for the reeds." then hands over to employee "easier to mow?" then returns "East it is."
  answer talk with provide "The east side." as employee who ana
  run debate(q: "side?", case: { lead: "ana" }) as owner
  expect result == "East it is."
  expect said "(chair, to employee) easier to mow?"
  expect said "(ana, employee) The east side."
  expect said "after 1"
}
test "lets it pass" {
  task talk hands over to employee "easier to mow?" then returns "East it is."
  answer talk with reject "not my field" as employee who ana
  run debate(q: "side?", case: { lead: "ana" }) as owner
  expect said "(ana, employee passes) not my field"
  expect result == "East it is."
}
test "never answers, twice" {
  task talk hands over to employee "easier to mow?" then hands over to employee "still there?" then returns "East it is."
  later 1d
  later 1d
  run debate(q: "side?", case: { lead: "ana" }) as owner
  expect said "(employee) (no answer within 1d)"
  expect result == "East it is."
}
test "is the only other one there is" {
  task alone hands over to employee "easier to mow?" then hands over to employee "and the reeds?" then returns "East it is."
  answer alone with provide "The east side." as employee
  answer alone with provide "Keep them." as employee
  run alone(q: "side?") as owner
  expect result == "East it is."
  expect said "(employee) Keep them."
}
test "of a name with a task that a person leads" {
  task panel hands over to critic "Dear?" then says "No." then returns "East it is."
  run other(q: "side?") as owner
  expect result == "East it is."
}
test "is one of those named" {
  task talk hands over to employee "easier to mow?" then returns "East it is."
  answer talk with provide "The west side." as employee who bo refused "ana"
  answer talk with provide "The east side." as employee who ana
  run debate(q: "side?", case: { lead: "ana" }) as owner
  expect said "(ana, employee) The east side."
}
"#,
    ));
}

#[test]
fn a_person_leads() {
    all_pass(&talk(
        r#"
test "to the end" {
  answer panel with ecology "What of the reeds?" as moderator
  task panel says "They grow on the west." then returns "East side it is."
  answer panel with employee as moderator
  answer panel with provide "East, for the mower." as employee
  answer panel with finish "East it is." as moderator
  run led(q: "side?") as owner
  expect result == "East side it is."
  expect said "(moderator, to ecology) What of the reeds?"
  expect said "(ecology) They grow on the west."
  expect said "(employee) East, for the mower."
  expect said "(moderator ends the talk) East it is."
}
test "the one who hands in speaks too" {
  answer panel with chair "What do you say?" as moderator
  answer panel with finish as moderator
  task panel says "I say east." then returns "East side it is."
  run led(q: "side?") as owner
  expect said "(moderator, to chair) What do you say?\n(chair) I say east.\n(moderator ends the talk)"
  expect result == "East side it is."
}
test "gone away" {
  task panel returns "East side it is."
  later 2h
  run led(q: "side?") as owner
  expect said "(moderator) (has not said within 2h who goes on: the talk ends here)"
  expect result == "East side it is."
}
test "as often as it says, and what is refused is tried again" {
  answer panel with employee "a" as moderator
  answer panel with provide "one" as employee
  answer panel with employee "b" as moderator
  answer panel with provide "two" as employee
  answer panel with employee "c" as moderator
  answer panel with provide "three" as employee
  task panel returns "no." then returns "East side it is."
  run led(q: "side?") as owner
  expect result == "East side it is."
}
"#,
    ));
}

#[test]
fn what_a_talk_with_people_is_refused_for() {
    let with = |a: &str, b: &str| talk("").replace(a, b);
    let led = "speakers: [chair, ecology, employee] up to 3 led by moderator timeout 2h";
    refused(
        &with(led, "handoffs: [ecology, employee]"),
        "`handoffs` goes from agent to agent, and this is a role",
    );
    refused(
        &with(led, "speakers: [ecology] led by ecology"),
        "An agent leads as the one that does the task: `by: editor`",
    );
    refused(
        &with(
            led,
            "speakers: [ecology, moderator] up to 3 led by moderator",
        ),
        "`moderator` leads the talk, and is not one of its `speakers`",
    );
    refused(
        &with(led, "speakers: [ecology, employee, employee(\"ana\")]"),
        "`speakers` names `employee` twice",
    );
    refused(
        &with(led, "speakers: [ecology] timeout 1d"),
        "is how long a person is waited for, and nobody but agents takes part",
    );
    refused(
        &with(led, "speakers: [ecology, employee] timeout 1d then abort"),
        "nothing is said after the `timeout` of a talk",
    );
    refused(
        &with(led, "speakers: [ecology, employee(q.len)]"),
        "who is asked is a name, or a list of names",
    );
    refused(
        &with(led, "speakers: [ecology, employee(whoever)]"),
        "whoever",
    );
    refused(
        &talk("test \"x\" { task panel hands over to ecology \"x\" then returns \"a b c\" run led(q: \"s\") as owner expect done }"),
        "a `moderator` says who speaks next, `answer panel with ecology \"...\" as moderator`",
    );
    refused(
        &talk("").replace(
            "workflow led(q: Text) -> Text {",
            "workflow led(q: Text) -> Text {\n  access { run: [owner]  answer panle: [owner] }",
        ),
        "it asks nothing under the name `panle` (did you mean `panel`?)",
    );
    refused(
        &talk("").replace(
            "  say work(talk).log\n",
            "  call undoes()\n  undo { task sorry -> s: Text { by: chair goal: \"x\" speakers: [employee] ensure s.words > 1 } }\n",
        ).replace("workflow debate", "tools t { url: \"http://127.0.0.1:9/mcp\"  tool undoes() -> Text once \"Does.\" }\nworkflow debate"),
        "a talk that a person takes part in waits for them",
    );
    let finish = talk("").replace("ecology", "finish");
    refused(&finish, "`finish` cannot be picked by `moderator`");
    let outside = talk("").replace(
        "type Case { lead: Text }",
        "type Case { lead: Text untrusted }",
    );
    refused(&outside, "who is asked is named by untrusted text");
}

/// The question open in the run of a folder: its id, and all of it.
fn still_open(d: &Path) -> Option<Value> {
    let j = d.join("r.jsonl");
    let all = leash::pending(j.to_str().unwrap()).unwrap();
    all.first().map(|q| q["data"].clone())
}

/// One has the floor at a time: whoever leads and names two in one turn is
/// told, as the floor comes back, who was not asked.
#[test]
fn a_leader_hears_who_was_not_asked() {
    let s = service(json!([
        {"calls": [
            ["hand_over", {"to": "ecology", "why": "Is it safe?"}],
            ["hand_over", {"to": "critic", "why": "Is it dear?"}]
        ]},
        {"text": "Yes, but for the reeds."},
        {"calls": [["hand_over", {"to": "critic", "why": "Is it dear?"}]]},
        {"text": "Not very."},
        {"calls": [["submit", {"verdict": "East side it is."}]]},
    ]));
    let src = r#"
use roles { owner }
agent chair { provider: PROVIDER  model: "m" }
agent ecology { provider: PROVIDER  model: "m"  can: ["rivers"] }
agent critic { provider: PROVIDER  model: "m"  can: ["money"] }
workflow debate(q: Text) -> Text {
  task talk -> verdict: Text {
    by: chair
    goal: "Settle this: {q}"
    speakers: [ecology, critic] up to 5
    ensure verdict.words > 2 else "say it in a sentence"
  }
  return verdict
}
"#;
    let d = folder("two-at-once", &at(src, &s, "anthropic"));
    let out = leash(&d, &["run", ".", "debate", "q=side", "--as", "owner"]);
    let said = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(out.status.success(), "{said}");
    let asked = s.asked.lock().unwrap().clone();
    let told = |n: usize| read(&asked[n]).last().unwrap().1.clone();
    let why = "you named others in the same turn who have not been asked: critic (Is it dear?).";
    assert!(told(2).contains(why), "{}", told(2));
    assert!(!told(1).contains("not been asked"), "{}", told(1));
    assert!(!told(4).contains("not been asked"), "{}", told(4));
}

#[test]
fn a_person_reads_the_talk_and_is_read_by_the_agents() {
    let s = service(json!([
        {"calls": [["hand_over", {"to": "ecology", "why": "Is it safe?"}]]},
        {"text": "Yes, but for the reeds."},
        {"calls": [["hand_over", {"to": "employee", "why": "Easier to mow?"}]]},
        {"calls": [["submit", {"verdict": "East side it is."}]]},
    ]));
    let d = folder("floor", &at(TALK, &s, "anthropic"));
    let args = [
        "run",
        ".",
        "debate",
        "q=side",
        "case={\"lead\": \"ana\"}",
        "--as",
        "owner",
        "--journal",
        "r.jsonl",
    ];
    leash(&d, &args);
    let q = still_open(&d).unwrap();
    assert_eq!(q["roles"], json!(["employee"]));
    assert_eq!(q["message"], "chair gives you the floor: Easier to mow?");
    assert_eq!(q["context"]["people"]["only"], json!(["ana"]));
    let read_first = json!({"task": "Settle this: side", "said": [
        "(chair, to ecology) Is it safe?", "(ecology) Yes, but for the reeds.", "(chair, to employee) Easier to mow?"]});
    assert_eq!(q["context"]["show"], read_first);
    // Played again without an answer, it waits, and asks no model.
    leash(&d, &args);
    assert_eq!(s.asked.lock().unwrap().len(), 3);
    let id = q["id"].as_str().unwrap();
    let say = |who: &str| {
        let words = "The east side.";
        let as_ = ["answer", "r.jsonl", id, "provide", "--value", words, "--as"];
        leash(&d, &[&as_[..], &["employee", "--who", who]].concat())
    };
    assert!(!say("bo").status.success());
    let out = say("ana");
    let why = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(out.status.success(), "{why}");
    let out = leash(&d, &args);
    let said = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(said.contains("(ana, employee) The east side."), "{said}");
    assert!(said.contains("after 1"), "{said}");
    let asked = s.asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 4);
    let last = read(&asked[3]);
    let theirs = last.last().unwrap();
    assert_eq!(theirs.0, "user");
    assert!(
        theirs.1.contains("(ana, employee) The east side."),
        "{last:?}"
    );
    // It is told who may have the floor, and which of them is a person.
    let tool = asked[2]["tools"].as_array().unwrap();
    let tool = tool.iter().find(|t| t["name"] == "hand_over").unwrap();
    let says = tool["description"].as_str().unwrap();
    assert!(says.contains("- employee: a person"), "{says}");

    // Cut after each line of the record, and taken up again: what they said
    // is asked of them once, and no model is asked again.
    let all = std::fs::read_to_string(d.join("r.jsonl")).unwrap();
    let lines: Vec<&str> = all.lines().collect();
    let kind = |l: &str| serde_json::from_str::<Value>(l).unwrap()["kind"].clone();
    let had = s.answers.lock().unwrap().as_array().unwrap().clone();
    let answered = lines.iter().position(|l| kind(l) == "ask.answered");
    for cut in answered.unwrap() + 1..lines.len() {
        let turns = lines[..cut]
            .iter()
            .filter(|l| kind(l) == "agent.turn")
            .count();
        s.begin(json!(had[turns.min(3)..]));
        std::fs::write(d.join("r.jsonl"), lines[..cut].join("\n") + "\n").unwrap();
        let out = leash(&d, &args);
        let said = String::from_utf8_lossy(&out.stdout).to_string();
        assert!(out.status.success(), "cut at {cut}: {said}");
        let whole = std::fs::read_to_string(d.join("r.jsonl")).unwrap();
        let theirs = whole.matches("\"person\":true").count();
        assert_eq!(theirs, 1, "cut at {cut}: {whole}");
    }

    // The record is a test of the program.
    let out = leash(
        &d,
        &["test", ".", "--from", "r.jsonl", "--name", "as it went"],
    );
    let made = String::from_utf8_lossy(&out.stdout).to_string();
    let why = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(out.status.success(), "{made}{why}");
    let written = std::fs::read_to_string(d.join("main.leash")).unwrap() + &made;
    assert!(
        written.contains("answer talk with provide \"The east side.\" as employee who ana"),
        "{written}{why}"
    );
}

#[test]
fn a_person_leads_from_one_process_to_the_next() {
    let s = service(json!([
        {"text": "They grow on the west."},
        {"calls": [["submit", {"verdict": "East side it is."}]]},
    ]));
    let d = folder("leads", &at(TALK, &s, "anthropic"));
    let args = [
        "run",
        ".",
        "led",
        "q=side",
        "--as",
        "owner",
        "--journal",
        "r.jsonl",
    ];
    leash(&d, &args);
    let q = still_open(&d).unwrap();
    assert_eq!(q["roles"], json!(["moderator"]));
    assert_eq!(
        q["choices"],
        json!(["chair", "ecology", "employee", "finish"])
    );
    assert_eq!(s.asked.lock().unwrap().len(), 0);
    let answer = |what: &[&str]| {
        let id = still_open(&d).unwrap()["id"].as_str().unwrap().to_string();
        let out = leash(&d, &[&["answer", "r.jsonl", &id], what].concat());
        let why = String::from_utf8_lossy(&out.stderr).to_string();
        assert!(out.status.success(), "{why}");
        leash(&d, &args)
    };
    answer(&[
        "ecology",
        "--value",
        "What of the reeds?",
        "--as",
        "moderator",
    ]);
    // Read by the one who has the floor, which has nothing to hand in with.
    let asked = s.asked.lock().unwrap().clone();
    let last = read(&asked[0]).last().unwrap().1.clone();
    assert!(
        last.contains("(moderator, to ecology) What of the reeds?"),
        "{last}"
    );
    assert!(
        last.contains("You are ecology, and moderator gives you the floor."),
        "{last}"
    );
    assert!(!tools(&asked[0]).contains(&"submit".to_string()));
    answer(&["employee", "--as", "moderator"]);
    answer(&[
        "provide",
        "--value",
        "East, for the mower.",
        "--as",
        "employee",
    ]);
    let out = answer(&["finish", "--value", "East, then.", "--as", "moderator"]);
    let said = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(
        said.contains("(moderator ends the talk) East, then."),
        "{said}"
    );
    let asked = s.asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 2);
    let last = read(&asked[1]).last().unwrap().1.clone();
    for line in [
        "(ecology) They grow on the west.",
        "(moderator, to employee)\n",
        "(employee) East, for the mower.",
        "(moderator ends the talk) East, then.",
        "You are chair, and the talk above is over.",
    ] {
        assert!(last.contains(line), "{last}\n--- does not say\n{line}");
    }
    assert!(!tools(&asked[1]).contains(&"hand_over".to_string()));
}

/// The same three desks, with who may hand it to whom.
fn linked(links: &str) -> String {
    let all = "handoffs: [billing, tech] up to 3";
    assert!(SHOP.contains(all));
    SHOP.replace(all, &format!("handoffs: [{links}] up to 3"))
}

#[test]
fn a_task_goes_only_where_an_arrow_does() {
    let s = service(json!([
        {"calls": [["hand_over", {"to": "tech", "why": "a fault"}]]},
        {"calls": [["hand_over", {"to": "triage", "why": "not mine"}]]},
        {"calls": [["hand_over", {"to": "billing", "why": "money"}]]},
        {"calls": [["submit", {"answer": "Done here."}]]},
    ]));
    let src = linked("triage -> [billing, tech], tech -> billing");
    let d = folder("arrows", &at(&src, &s, "anthropic"));
    let args = ["run", ".", "help", "question=q", "who=ana", "--as", "owner"];
    let out = leash(&d, &args);
    let said = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(said.contains("by billing after 1"), "{said}");
    let asked = s.asked.lock().unwrap();
    let told = |i: usize| asked[i]["tools"].to_string();
    // The first may go to both, the second to one, the last to nobody.
    assert!(told(0).contains("- billing") && told(0).contains("- tech"));
    assert!(told(1).contains("- billing") && !told(1).contains("- triage"));
    let last = read(&asked[2]).last().unwrap().1.clone();
    assert!(
        last.contains("`triage` is nobody it can go to: `to` is one of `billing`"),
        "{last}"
    );
    assert!(!tools(&asked[3]).contains(&"hand_over".to_string()));
    let last = read(&asked[3]).last().unwrap().1.clone();
    assert!(!last.contains("hand it over"), "{last}");
}

#[test]
fn a_test_and_the_plan_know_the_arrows() {
    let back = linked("triage -> tech, tech -> triage, billing");
    let of = |src: &str, rest: &str| {
        format!("{src}{rest}")
            .replace("PROVIDER", "anthropic")
            .replace("PORT", "9")
    };
    // A name with no arrow is for whoever has the task.
    all_pass(&of(
        &back,
        r#"
test "round and out" {
  task reply hands over to tech "a fault" then hands over to triage "none" then hands over to billing "money" then returns "Done."
  run help(question: "q", who: "ana") as owner
  expect said "by billing after 1"
}
"#,
    ));
    let d = folder("plan", &of(&back, ""));
    let plan = String::from_utf8_lossy(&leash(&d, &["plan", "."]).stdout).to_string();
    let arrows = "handoffs=[triage -> tech, tech -> triage, billing] up to 3";
    assert!(plan.contains(arrows), "{plan}");
    // A test that sends it where no arrow goes does not pass.
    let p = Program::parse(&of(
        &linked("triage -> tech, tech -> billing"),
        r#"
test "straight to billing" {
  task reply hands over to billing "money" then returns "Done."
  run help(question: "q", who: "ana") as owner
  expect result == "Done."
}
"#,
    ))
    .unwrap();
    let said = p.test();
    let why = said[0].failures.join("\n");
    assert!(
        why.contains("cannot go from `triage` to `billing`: there it goes only to `tech`"),
        "{why}"
    );
}

#[test]
fn whoever_stands_in_for_the_first_hands_on_as_it_would() {
    all_pass(&shop(
        r#"
agent boss { provider: anthropic  model: "m" }
workflow twice(q: Text) -> Text {
  on fail { escalate to boss then notify owner "it failed" }
  task look -> note: Text {
    by: triage
    goal: "Look at {q}."
    handoffs: [triage -> tech, tech -> triage]
    ensure note.len > 3 else "say something"
  }
  say "by {work(look).by}"
  return note
}
test "the one above has the arrows of the first" {
  task look returns "no" then hands over to tech "a fault" then returns "It is up."
  run twice(q: "web") as owner
  expect said "by tech"
}
"#,
    ));
}

#[test]
fn what_arrows_are_refused_for() {
    let of = |links: &str| {
        linked(links)
            .replace("PROVIDER", "anthropic")
            .replace("PORT", "9")
    };
    for (links, why) in [
        (
            "triage -> triage",
            "`triage -> triage` hands the task to who has it",
        ),
        (
            "triage -> tech, triage -> tech",
            "says `triage -> tech` twice",
        ),
        (
            "triage -> tech, billing -> tech",
            "the task never comes to `billing`",
        ),
        (
            "triage -> tech, triage(x: 1) -> billing",
            "before an arrow it is named alone",
        ),
        (
            "triage -> tech -> billing",
            "one arrow says who may hand the task to whom: `triage -> tech, tech -> ...`",
        ),
        ("triage -> nobody", "nobody"),
        ("triage -> owner", "this is a role"),
        ("nobody -> tech", "nobody"),
    ] {
        refused(&of(links), why);
    }
    let talk = of("triage -> tech").replace("handoffs:", "speakers:");
    refused(&talk, "only the one who leads gives the floor");
}
