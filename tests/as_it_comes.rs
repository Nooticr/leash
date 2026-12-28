//! `for s in answer.sentences as it comes`: a loop that begins on an answer
//! while its model is still writing it.

use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn request(s: &std::net::TcpStream) -> (String, Value) {
    let mut r = BufReader::new(s);
    let (mut first, mut length) = (String::new(), 0);
    r.read_line(&mut first).unwrap_or(0);
    loop {
        let mut line = String::new();
        if r.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
            break;
        }
        if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            length = v.trim().parse().unwrap();
        }
    }
    let mut body = vec![0u8; length];
    let _ = r.read_exact(&mut body);
    let path = first.split(' ').nth(1).unwrap_or("").to_string();
    (path, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

/// What happened, in the order it did: `asked`, `wrote ...`, `told ...`.
type Said = Arc<Mutex<Vec<String>>>;

/// A model that hands in each of these answers in turn, a piece at a time,
/// and beside it a service that is told things.
fn world(answers: &[&[&str]]) -> (u16, Said) {
    let at = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = at.local_addr().unwrap().port();
    let said: Said = Arc::default();
    let left: Vec<Vec<String>> = answers
        .iter()
        .map(|a| a.iter().map(|p| p.to_string()).collect())
        .collect();
    let left = Arc::new(Mutex::new(left));
    let kept = said.clone();
    std::thread::spawn(move || {
        for s in at.incoming().flatten() {
            let (said, left) = (kept.clone(), left.clone());
            std::thread::spawn(move || answered(&s, &said, &left));
        }
    });
    (port, said)
}

fn answered(s: &std::net::TcpStream, said: &Said, left: &Mutex<Vec<Vec<String>>>) {
    let (path, body) = request(s);
    let mut out = s;
    let note = |what: String| said.lock().unwrap().push(what);
    if path == "/tell" {
        note(format!("told {}", body["what"].as_str().unwrap_or("?")));
        let (code, text) = match body["what"].as_str() {
            Some(w) if w.contains("refuse me") => ("400 Bad Request", "\"no\""),
            _ => ("200 OK", "\"ok\""),
        };
        let _ = out.write_all(
            format!(
                "HTTP/1.1 {code}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{text}",
                text.len()
            )
            .as_bytes(),
        );
        return;
    }
    let mut say = |v: &Value| {
        out.write_all(format!("data: {v}\n\n").as_bytes())
            .and_then(|_| out.flush())
            .is_ok()
    };
    note("asked".into());
    let answer = {
        let mut left = left.lock().unwrap();
        match left.len() {
            0 | 1 => left.first().cloned().unwrap_or_default(),
            _ => left.remove(0),
        }
    };
    let _ = { s }.write_all(
        b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n",
    );
    let anthropic = path.contains("messages");
    let shaped = body["output_config"].is_object() || body["output_format"].is_object();
    let tools = body["tools"].is_array();
    if anthropic {
        let block = match shaped {
            true => json!({"type": "text", "text": ""}),
            false => json!({"type": "tool_use", "id": "a", "name": "submit", "input": {}}),
        };
        say(&json!({"type": "message_start", "message": {"usage": {"input_tokens": 9}}}));
        say(&json!({"type": "content_block_start", "index": 0, "content_block": block}));
    } else if tools {
        say(
            &json!({"choices": [{"delta": {"tool_calls": [{"index": 0, "id": "a", "function": {"name": "submit", "arguments": ""}}]}}]}),
        );
    }
    for t in answer {
        std::thread::sleep(Duration::from_millis(250));
        let v = match (anthropic, shaped, tools) {
            (true, true, _) => {
                json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": t}})
            }
            (true, ..) => {
                json!({"type": "content_block_delta", "index": 0, "delta": {"type": "input_json_delta", "partial_json": t}})
            }
            (_, _, true) => {
                json!({"choices": [{"delta": {"tool_calls": [{"index": 0, "function": {"arguments": t}}]}}]})
            }
            _ => json!({"choices": [{"delta": {"content": t}}]}),
        };
        if !say(&v) {
            return note("hung up".into());
        }
        note(format!("wrote {t}"));
    }
    std::thread::sleep(Duration::from_millis(100));
    if anthropic {
        say(&json!({"type": "content_block_stop", "index": 0}));
        let why = if shaped { "end_turn" } else { "tool_use" };
        say(
            &json!({"type": "message_delta", "delta": {"stop_reason": why}, "usage": {"output_tokens": 5}}),
        );
        say(&json!({"type": "message_stop"}));
    } else {
        let why = if tools { "tool_calls" } else { "stop" };
        say(&json!({"choices": [{"delta": {}, "finish_reason": why}]}));
        let _ = { s }.write_all(b"data: [DONE]\n\n");
    }
}

fn journal(name: &str) -> String {
    let dir = std::env::temp_dir().join(format!("leash-coming-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let at = dir.join(format!("{name}.jsonl"));
    let _ = std::fs::remove_file(&at);
    at.to_string_lossy().to_string()
}

const TOP: &str = r#"
agent writer { provider: openai model: "m" url: "http://127.0.0.1:PORT/v1" key: COMING_KEY }
type Step { name: Text  days: Int }
type Plan { title: Text  steps: List<Step>  note: Text }
api desk {
  url: "http://127.0.0.1:PORT"
  tool tell(what: Text) -> Text  post "/tell"  "Tells it."
  tool pay(what: Text) -> Text  once post "/tell"  "Pays."
}
"#;

fn program(src: &str, port: u16) -> Program {
    let src = format!("{TOP}{src}").replace("PORT", &port.to_string());
    Program::parse(&src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")))
}

fn play(p: &Program, at: &str) -> Outcome {
    std::env::set_var("COMING_KEY", "k");
    Engine::live(p)
        .without_sleeping()
        .journal(at)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap()
        .outcome
}

fn done(out: Outcome) -> Value {
    match out {
        Outcome::Done(v) => v,
        other => panic!("{other:?}"),
    }
}

fn told(said: &Said) -> Vec<String> {
    let said = said.lock().unwrap();
    let told = said.iter().filter_map(|s| s.strip_prefix("told "));
    told.map(String::from).collect()
}

/// Whether the desk was told `what` before the model wrote `piece`.
fn before(said: &Said, what: &str, piece: &str) -> bool {
    let said = said.lock().unwrap();
    let at = |x: String| said.iter().position(|s| *s == x);
    let (told, wrote) = (at(format!("told {what}")), at(format!("wrote {piece}")));
    told.unwrap_or_else(|| panic!("{said:?}")) < wrote.unwrap_or(usize::MAX)
}

const SPOKEN: &str = r#"
main() -> List<Text> {
  agent: writer
  task answer -> reply: Text { goal: "Say why." ensure !reply.contains("Bad") ensure !reply.is_blank }
  out = for s in reply.sentences as it comes {
    call tell(what: s) -> heard: Text
    yield s.upper
  }
  return out
}
"#;

#[test]
fn each_sentence_is_told_while_the_rest_is_written() {
    let answer: &[&str] = &[
        "{\"reply\": \"It is so. Dr.",
        " Smith said",
        " it! Is it",
        " 3.5?\"}",
    ];
    let agents = [
        r#"provider: openai model: "m" url: "http://127.0.0.1:PORT/v1" key: COMING_KEY"#,
        r#"provider: openai model: "m" url: "http://127.0.0.1:PORT/v1" key: COMING_KEY tool_calls: json"#,
        r#"provider: anthropic model: "claude-x" url: "http://127.0.0.1:PORT" key: COMING_KEY"#,
    ];
    for (i, agent) in agents.iter().enumerate() {
        let (port, said) = world(&[answer]);
        let src = SPOKEN.replace("agent: writer", "agent: other");
        let p = program(&format!("agent other {{ {agent} }}\n{src}"), port);
        let at = journal(&format!("spoken-{i}"));
        let v = done(play(&p, &at));
        assert_eq!(v, json!(["IT IS SO.", "DR. SMITH SAID IT!", "IS IT 3.5?"]));
        assert_eq!(
            told(&said),
            ["It is so.", "Dr. Smith said it!", "Is it 3.5?"]
        );
        assert!(
            before(&said, "It is so.", " it! Is it"),
            "{agent}: {said:?}"
        );
        assert!(
            before(&said, "Dr. Smith said it!", " 3.5?\"}"),
            "{agent}: {said:?}"
        );
        // Played again from its record: nobody is told twice.
        assert_eq!(done(play(&p, &at)), v);
        assert_eq!(told(&said).len(), 3);
    }
}

#[test]
fn an_answer_that_is_refused_leaves_what_the_next_one_says_too() {
    let (port, said) = world(&[
        &["{\"reply\": \"One. Bad", " two. Three.", " Four.\"}"],
        &["{\"reply\": \"One. Good", " two. Three.", " Five.\"}"],
    ]);
    let p = program(SPOKEN, port);
    let at = journal("refused");
    let v = done(play(&p, &at));
    assert_eq!(v, json!(["ONE.", "GOOD TWO.", "THREE.", "FIVE."]));
    let all = told(&said);
    assert_eq!(all.iter().filter(|t| *t == "One.").count(), 1, "{all:?}");
    assert!(all.contains(&"Bad two.".to_string()), "{all:?}");
    assert_eq!(all.iter().filter(|t| *t == "Good two.").count(), 1);
    let j = std::fs::read_to_string(&at).unwrap();
    let events: Vec<Value> = j
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let enough = events.iter().find(|e| e["kind"] == "loop.enough").unwrap();
    let kept = enough["data"]["items"].as_array().unwrap();
    assert_eq!((kept.len(), &kept[0]), (4, &json!(0)));
    assert!(enough["data"]["of"].as_u64().unwrap() > 4);
    // The same when it is played again.
    let n = all.len();
    assert_eq!(done(play(&p, &at)), v);
    assert_eq!(told(&said).len(), n);
}

#[test]
fn a_run_taken_up_in_the_middle_tells_nothing_twice() {
    let answer: &[&str] = &["{\"reply\": \"One. Two.", " Three. Four.", " Five.\"}"];
    let (port, said) = world(&[answer]);
    let p = program(SPOKEN, port);
    let at = journal("cut");
    let v = done(play(&p, &at));
    let whole = std::fs::read_to_string(&at).unwrap();
    // The process died once the first two were told, and the model is asked
    // again for the whole; or as the answer to the third had come, before the
    // step was done.
    let cuts = [
        (false, &["Three.", "Four.", "Five."][..]),
        (true, &["Four.", "Five."][..]),
    ];
    for (heard, left) in cuts {
        let mut n = 0;
        let mut kept: Vec<&str> = vec![];
        for l in whole.lines() {
            n += usize::from(l.contains("\"kind\":\"tool.returned\""));
            assert!(!l.contains("\"kind\":\"agent.turn\""), "{whole}");
            if n < 3 || heard {
                kept.push(l);
            }
            if n == 3 {
                break;
            }
        }
        assert_eq!(n, 3, "{whole}");
        std::fs::write(&at, format!("{}\n", kept.join("\n"))).unwrap();
        said.lock().unwrap().clear();
        assert_eq!(done(play(&p, &at)), v);
        assert_eq!(told(&said), left, "{kept:?}");
    }
}

#[test]
fn a_list_is_gone_through_as_its_items_are_whole() {
    let (port, said) = world(&[&[
        "{\"plan\": {\"title\": \"Move\", \"steps\": [{\"name\": \"pack\", \"da",
        "ys\": 2}, {\"name\": \"dri",
        "ve\", \"days\": 1}], \"note",
        "\": \"Mind the",
        " cat\"}}",
    ]]);
    let p = program(
        r#"
main() -> List<Text> {
  agent: writer
  task think -> plan: Plan { goal: "Plan it." ensure plan.steps.len > 0 ensure plan.title != "" }
  let all = plan.title
  days = for step in plan.steps {
    yield "{step.days}"
  }
  return days
}
workflow early() -> List<Text> {
  agent: writer
  task think -> plan: Plan { goal: "Plan it." ensure plan.steps.len > 0 ensure plan.title != "" }
  out = for step in plan.steps as it comes {
    call tell(what: step.name) -> heard: Text
    let n = step.days + (previous(n) ?? 0)
    yield "{step.name} {n}"
  }
  return out + [plan.note]
}
"#,
        port,
    );
    std::env::set_var("COMING_KEY", "k");
    let out = Engine::live(&p)
        .journal(&journal("list"))
        .run(Some("early"), &json!({}), &json!({}), "owner")
        .unwrap()
        .outcome;
    assert_eq!(done(out), json!(["pack 2", "drive 3", "Mind the cat"]));
    assert_eq!(told(&said), ["pack", "drive"]);
    assert!(
        before(&said, "pack", "ve\", \"days\": 1}], \"note"),
        "{said:?}"
    );
    // The list is closed, and its last item with it: the note is not waited for.
    assert!(before(&said, "drive", " cat\"}}"), "{said:?}");
}

#[test]
fn a_piece_that_fails_stops_the_model() {
    let (port, said) = world(&[&[
        "{\"reply\": \"One. Now refuse me.",
        " And",
        " on",
        " and",
        " on",
        " and",
        " on.\"}",
    ]]);
    let p = program(SPOKEN, port);
    match play(&p, &journal("fails")) {
        Outcome::Failed(why) => assert!(why.contains("tell"), "{why}"),
        other => panic!("{other:?}"),
    }
    std::thread::sleep(Duration::from_millis(600));
    let all = said.lock().unwrap().clone();
    assert!(!all.iter().any(|s| s == "wrote  on.\"}"), "{all:?}");
}

#[test]
fn a_break_ends_the_loop_and_not_the_answer() {
    let (port, said) = world(&[&["{\"reply\": \"One. Stop.", " Three.", " Four.\"}"]]);
    let p = program(
        r#"
main() -> Text {
  agent: writer
  task answer -> reply: Text { goal: "Say why." ensure !reply.is_blank }
  out = for s in reply.sentences as it comes {
    if s == "Stop." { break }
    call tell(what: s) -> heard: Text
    yield s
  }
  return "{out.len} of {reply}"
}
"#,
        port,
    );
    let v = done(play(&p, &journal("break")));
    assert_eq!(v, json!("1 of One. Stop. Three. Four."));
    assert_eq!(told(&said), ["One."]);
}

#[test]
fn a_test_plays_it_after_the_task() {
    let src = format!(
        "{TOP}use roles {{ owner }}\n{SPOKEN}{}",
        r#"
test "each is told" {
  run main() as owner
  task answer returns "One. Mr. Two, e.g. him! Three"
  tool tell returns "ok"
  expect result == ["ONE.", "MR. TWO, E.G. HIM!", "THREE"]
  expect called tell 3 times
}
"#
    );
    let out = Program::parse(&src).unwrap().test();
    assert_eq!(out.len(), 1);
    assert!(out[0].failures.is_empty(), "{:?}", out[0].failures);
}

fn refused(body: &str, why: &str) {
    let src = format!("{TOP}main() -> Text {{\n  agent: writer\n{body}\n  return \"x\"\n}}\n");
    let said = match Program::parse(&src) {
        Ok(_) => panic!("accepted:\n{src}"),
        Err(e) => e.join("\n"),
    };
    assert!(said.contains(why), "{said}\n--- does not say\n{why}");
}

#[test]
fn what_cannot_be_done_with_an_unfinished_answer_is_refused() {
    let task = r#"  task answer -> reply: Text { goal: "Say why." ensure !reply.is_blank }"#;
    let with = |rest: &str| format!("{task}\n  {rest}");
    let tell = "{ call tell(what: s) -> heard: Text }";
    for (body, why) in [
        (
            with(&format!("let n = 1\n  for s in reply.sentences as it comes {tell}")),
            "the loop stands right after the task that gives it, `write(question) -> reply`",
        ),
        (
            with(&format!("for s in reply.sentences.sort as it comes {tell}")),
            "`.sort`",
        ),
        (
            with(&format!("for s in reply.split(\",\") as it comes {tell}")),
            "with nothing worked out of it",
        ),
        (
            with("for s in reply.sentences as it comes { call tell(what: reply) -> heard: Text }"),
            "`reply` is still being written here",
        ),
        (
            with("for s in reply.sentences as it comes { call pay(what: s) -> heard: Text }"),
            "`pay` is done `once`, and what comes has passed no check yet",
        ),
        (
            with(&format!("for s in reply.sentences as it comes parallel 3 {tell}")),
            "it takes no `parallel`",
        ),
        (
            with(&format!("for s in reply.sentences as it arrives {tell}")),
            "this is written `as it comes`",
        ),
        (
            with(&format!("for s in reply.sentences as they come {tell}")),
            "says `as it comes`",
        ),
        (
            format!("  task answer -> reply: Text {{ goal: \"Say why.\" fix: reply.trim ensure !reply.is_blank }}\n  for s in reply.sentences as it comes {tell}"),
            "changes the answer of `answer` once it is whole",
        ),
    ] {
        refused(&body, why);
    }
}
