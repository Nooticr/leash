//! The calls of one turn that only read go out side by side; what acts, what a
//! person is asked about and what a limit counts keep their place.

use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

fn request(s: &std::net::TcpStream) -> (String, Value) {
    let mut r = BufReader::new(s);
    let (mut first, mut length) = (String::new(), 0);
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
    }
    let mut body = vec![0u8; length];
    r.read_exact(&mut body).unwrap();
    let path = first.split(' ').nth(1).unwrap_or("").to_string();
    (path, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

/// What the service was asked, in the order it was, and how many of the slow
/// requests it held at once at most.
#[derive(Default)]
struct Met {
    asked: Mutex<Vec<String>>,
    held: Mutex<(usize, usize)>,
    more: Condvar,
}

impl Met {
    /// Answers when `n` are here together, or after a while without them.
    fn wait_for(&self, n: usize) {
        let mut h = self.held.lock().unwrap();
        h.0 += 1;
        h.1 = h.1.max(h.0);
        self.more.notify_all();
        let enough = |h: &mut (usize, usize)| h.1 < n;
        let until = Duration::from_millis(1500);
        let (mut h, _) = self.more.wait_timeout_while(h, until, enough).unwrap();
        h.0 -= 1;
    }
    fn most(&self) -> usize {
        self.held.lock().unwrap().1
    }
    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

/// A model whose first answer makes these calls at once and whose second hands
/// in all they were answered; asked by a sub-agent (its task says `SUB`), it
/// hands in what follows. `together`: how many requests the service waits for.
fn service(calls: &[(&str, Value)], together: usize) -> (u16, Arc<Met>) {
    let at = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = at.local_addr().unwrap().port();
    let met: Arc<Met> = Arc::default();
    let kept = met.clone();
    let calls: Vec<(String, Value)> = calls
        .iter()
        .map(|(n, v)| (n.to_string(), v.clone()))
        .collect();
    std::thread::spawn(move || {
        for s in at.incoming().flatten() {
            let (met, calls) = (met.clone(), calls.clone());
            std::thread::spawn(move || {
                let (path, body) = request(&s);
                let say = |v: Value| {
                    let v = v.to_string();
                    let _ = (&s).write_all(format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{v}", v.len()).as_bytes());
                };
                if !path.contains("completions") {
                    met.asked.lock().unwrap().push(path.clone());
                    if !path.starts_with("/note") {
                        met.wait_for(together);
                    }
                    return say(json!(path));
                }
                let answer = |calls: Vec<(String, Value)>| {
                    let calls: Vec<Value> = calls
                        .iter()
                        .enumerate()
                        .map(|(i, (n, v))| {
                            json!({"id": format!("c{i}"), "type": "function",
                                "function": {"name": n, "arguments": v.to_string()}})
                        })
                        .collect();
                    json!({"choices": [{"message": {"content": null, "tool_calls": calls}}],
                        "usage": {"prompt_tokens": 10, "completion_tokens": 5}})
                };
                let said = body["messages"].as_array().unwrap();
                let first = said.iter().find(|m| m["role"] == "user").unwrap();
                let first = first["content"].to_string();
                if let Some((_, topic)) = first.split_once("SUB ") {
                    let topic: String = topic.chars().take(1).collect();
                    met.asked.lock().unwrap().push(format!("sub {topic}"));
                    met.wait_for(together);
                    return say(answer(vec![(
                        "submit".into(),
                        json!({"r": format!("read {topic}")}),
                    )]));
                }
                let told: Vec<String> = said
                    .iter()
                    .filter(|m| m["role"] == "tool")
                    .map(|m| m["content"].as_str().unwrap_or("").to_string())
                    .collect();
                say(match told.is_empty() {
                    true => answer(calls),
                    false => answer(vec![("submit".into(), json!({"r": told.join(" | ")}))]),
                });
            });
        }
    });
    (port, kept)
}

fn journal() -> String {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("leash-together-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let at = dir.join(format!("{n}.jsonl")).to_string_lossy().to_string();
    let _ = std::fs::remove_file(&at);
    at
}

fn source(port: u16, rules: &str, tools: &str) -> String {
    format!(
        r#"use roles {{ owner }}
agent a {{ provider: openai  url: "http://127.0.0.1:{port}/v1"  model: "m"  key: NONE }}
api house {{
  url: "http://127.0.0.1:{port}"
  tool look(q: Text) -> Text get "/look" "Looks for a thing."
  tool note(text: Text) -> Text once post "/note" "Writes a note."
}}
{rules}
/// Studies one topic.
workflow study(topic: Text) -> Text {{
  agent: a
  task s -> r: Text {{ prompt: "SUB {{topic}}"  ensure r.exists }}
  return r
}}
/// Studies one topic, once a person said so.
workflow asks(topic: Text) -> Text {{
  agent: a
  ask owner -> yes: Bool {{ label: "Study it?"  show: topic }}
  if !yes {{ return "left {{topic}}" }}
  return "read {{topic}}"
}}
main(who: Text = "me") -> Text {{
  agent: a
  task t -> r: Text {{ prompt: "Lead"  tools: [{tools}]  ensure r.exists }}
  return r
}}
"#
    )
}

fn parse(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")))
}

fn play(src: &str) -> (Outcome, Vec<Value>) {
    let p = parse(src);
    let at = journal();
    let out = Engine::live(&p)
        .journal(&at)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap()
        .outcome;
    (out, lines(&at))
}

fn lines(at: &str) -> Vec<Value> {
    let text = std::fs::read_to_string(at).unwrap();
    text.lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn done(out: &Outcome) -> String {
    match out {
        Outcome::Done(v) => v.as_str().unwrap_or("").to_string(),
        other => panic!("{other:?}"),
    }
}

fn kinds<'a>(events: &'a [Value], of: &str) -> Vec<&'a Value> {
    events
        .iter()
        .filter(|e| e["kind"].as_str().unwrap_or("").starts_with(of))
        .collect()
}

fn look(q: &str) -> (&'static str, Value) {
    ("look", json!({"q": q}))
}

#[test]
fn three_searches_of_one_turn_are_made_at_once() {
    let (port, met) = service(&[look("a"), look("b"), look("c")], 3);
    let (out, events) = play(&source(port, "", "look"));
    assert_eq!(met.most(), 3, "{:?}", met.asked());
    assert_eq!(done(&out), "/look?q=a | /look?q=b | /look?q=c");
    // On record as ever: each call and its answer, in the order of the turn.
    let told: Vec<String> = kinds(&events, "tool.")
        .iter()
        .map(|e| format!("{} {}", e["kind"], e["data"]["args"]["q"]))
        .collect();
    let one = |q: &str| {
        [
            format!("\"tool.called\" \"{q}\""),
            "\"tool.returned\" null".into(),
        ]
    };
    assert_eq!(told, [one("a"), one("b"), one("c")].concat());
    assert_eq!(kinds(&events, "tools.together").len(), 1);
}

#[test]
fn what_is_read_after_a_write_waits_for_it() {
    let note = ("note", json!({"text": "x"}));
    let calls = [look("a"), look("b"), note, look("c"), look("d")];
    let (port, met) = service(&calls, 2);
    let (out, _) = play(&source(port, "", "look, note"));
    assert_eq!(done(&out).matches(" | ").count(), 4);
    let asked = met.asked();
    assert_eq!(asked.len(), 5, "{asked:?}");
    assert_eq!(asked[2], "/note", "{asked:?}");
    assert_eq!(met.most(), 2);
}

#[test]
fn a_limit_a_question_and_the_same_call_twice_keep_their_place() {
    // The third is over the limit: it is never sent.
    let (port, met) = service(&[look("a"), look("b"), look("c")], 2);
    let limit = "policy { limit tool_call house.look to 2 }";
    let (out, _) = play(&source(port, limit, "look"));
    assert_eq!(met.asked().len(), 2, "{:?}", met.asked());
    assert!(done(&out).contains("was not called"), "{out:?}");
    // One that a person is asked about is not made before the yes.
    let (port, met) = service(&[look("a"), look("b")], 1);
    let asks = "policy { approve tool_call house.look by owner }";
    let (out, _) = play(&source(port, asks, "look"));
    assert!(matches!(out, Outcome::Waiting), "{out:?}");
    assert_eq!(met.asked().len(), 0, "{:?}", met.asked());
    // The same call twice: two calls, as ever.
    let (port, met) = service(&[look("a"), look("a"), look("b")], 2);
    let (out, _) = play(&source(port, "", "look"));
    assert_eq!(done(&out), "/look?q=a | /look?q=a | /look?q=b");
    assert_eq!(met.asked().len(), 3, "{:?}", met.asked());
}

#[test]
fn an_input_the_program_gives_is_in_the_calls_sent_together() {
    let (port, met) = service(&[look("x"), look("y")], 1);
    let src = source(port, "", "look(q: who)");
    let (out, _) = play(&src);
    // The two are one and the same now.
    assert_eq!(done(&out), "/look?q=me | /look?q=me");
    assert_eq!(met.asked(), ["/look?q=me", "/look?q=me"]);
}

#[test]
fn sub_agents_that_only_read_work_side_by_side() {
    let study = |t: &str| ("study", json!({"topic": t}));
    let (port, met) = service(&[study("a"), study("b"), study("c")], 3);
    let (out, events) = play(&source(port, "", "study"));
    assert_eq!(met.most(), 3, "{:?}", met.asked());
    assert_eq!(done(&out), "read a | read b | read c");
    // Each is begun once, at the place its order gives it.
    let begun: Vec<String> = kinds(&events, "workflow.called")
        .iter()
        .map(|e| format!("{} {}", e["data"]["child"], e["data"]["args"]["topic"]))
        .collect();
    let at = |n: usize, t: &str| format!("\"1.1.tool{n}\" \"{t}\"");
    assert_eq!(begun, [at(1, "a"), at(2, "b"), at(3, "c")]);
    assert_eq!(kinds(&events, "workflow.returned").len(), 3);
}

#[test]
fn the_questions_of_sub_agents_are_put_at_once() {
    let asks = |t: &str| ("asks", json!({"topic": t}));
    let (port, _) = service(&[asks("a"), asks("b")], 1);
    let p = parse(&source(port, "", "asks"));
    let at = journal();
    let e = Engine::live(&p).journal(&at);
    let out = e.run(None, &json!({}), &json!({}), "owner").unwrap();
    assert!(matches!(out.outcome, Outcome::Waiting), "{:?}", out.outcome);
    let events = lines(&at);
    let open: Vec<&Value> = kinds(&events, "ask.waiting");
    let mut ids: Vec<&str> = open
        .iter()
        .map(|e| e["data"]["id"].as_str().unwrap())
        .collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 2, "{open:#?}");
}

/// In a test the clock stands still: what takes its time begins together.
#[test]
fn in_a_test_the_waits_of_one_turn_begin_together() {
    let src = r#"use roles { owner }
agent a { provider: openai  model: "m"  key: NONE }
api house {
  url: "http://127.0.0.1:1"
  tool look(q: Text) -> Text get "/look" "Looks for a thing."
}
main() -> Text {
  agent: a
  task t -> r: Text { prompt: "Lead"  tools: [look]  ensure r.exists }
  return r
}
test "both at once" {
  run main() as owner
  task t calls look(q: "a") calls look(q: "b") then returns "both"
  tool look when q == "a" takes 5s returns "A"
  tool look when q == "b" takes 8s returns "B"
  later 8s
  expect result == "both"
  expect called look 2 times
}
"#;
    let p = parse(src);
    let wrong: Vec<String> = p.test().iter().flat_map(|t| t.failures.clone()).collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}
