//! What a loop sends again and again is sent once: how the calls of a loop
//! are laid out for the provider to keep what they share (SPEC §11, *What a
//! call costs to read*). Nothing here changes what the model is told.

use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// One request: when it came, when it was answered, what it held.
struct Heard {
    came: Instant,
    answered: Option<Instant>,
    body: Value,
}

/// A model server that takes its time and answers several calls at once,
/// each with what `reply` makes of it.
fn server(
    takes: Duration,
    reply: impl Fn(&Value) -> Value + Send + Sync + 'static,
) -> (String, Arc<Mutex<Vec<Heard>>>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let heard: Arc<Mutex<Vec<Heard>>> = Default::default();
    let (sink, reply) = (heard.clone(), Arc::new(reply));
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (sink, reply) = (sink.clone(), reply.clone());
            std::thread::spawn(move || {
                let mut reader = BufReader::new(&stream);
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 {
                        return;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = v.trim().parse().unwrap();
                    }
                    if line.trim().is_empty() {
                        break;
                    }
                }
                let mut body = vec![0u8; length];
                reader.read_exact(&mut body).unwrap();
                let body: Value = serde_json::from_slice(&body).unwrap();
                let at = {
                    let mut all = sink.lock().unwrap();
                    all.push(Heard {
                        came: Instant::now(),
                        answered: None,
                        body: body.clone(),
                    });
                    all.len() - 1
                };
                std::thread::sleep(takes);
                let text = reply(&body).to_string();
                sink.lock().unwrap()[at].answered = Some(Instant::now());
                let _ = write!(&stream, "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{text}", text.len());
            });
        }
    });
    (url, heard)
}

fn answer(v: Value) -> Value {
    json!({"content": [{"type": "text", "text": v.to_string()}], "stop_reason": "end_turn",
        "usage": {"input_tokens": 100, "output_tokens": 10}})
}

/// The words of a request's first message, whatever blocks they are in.
fn message(body: &Value) -> String {
    match &body["messages"][0]["content"] {
        Value::String(s) => s.clone(),
        blocks => blocks
            .as_array()
            .unwrap()
            .iter()
            .map(|b| b["text"].as_str().unwrap())
            .collect(),
    }
}

fn run(src: &str) -> Value {
    let p = Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")));
    let r = Engine::live(&p)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap();
    match r.outcome {
        Outcome::Done(v) => v,
        other => panic!("{other:?}"),
    }
}

fn agent(url: &str) -> String {
    format!(
        r#"agent claude {{ provider: anthropic url: "{url}" model: "claude-haiku-5-5" system: "You read carefully." }}
use roles {{ owner }}"#
    )
}

const RULES: &str = "Read this letter and say what it asks for. A letter that asks for money back is a refund; one that asks when a parcel comes is a delivery; one that asks for nothing is other. Never guess: what the letter does not say is left out.";

/// The items of a `parallel` loop leave together, and each would write what
/// the others are writing. One goes ahead; the rest read it back.
#[test]
fn the_items_of_a_loop_share_all_that_does_not_change() {
    let (url, heard) = server(Duration::from_millis(250), |body| {
        let said = message(body);
        let n = (1..=6)
            .find(|n| said.contains(&format!("letter number {n} ")))
            .unwrap();
        answer(json!({"seen": {"about": format!("letter {n}"), "number": n}}))
    });
    let src = format!(
        r#"
{agent}
type Seen {{ about: Text, number: Int }}
workflow main() -> Text {{
  agent: claude
  on fail {{ retry 0 then notify owner "x" then abort }}
  let policy = "Refunds are paid within 30 days."
  let most = 12
  let all = for n in [1, 2, 3, 4, 5, 6] parallel 3 {{
    let letter = "This is letter number {{n}} of the day."
    let sums = [n, n + 1, n + 2]
    let room = n * 100
    seen: Seen = task look {{
      goal: "{RULES} The house's policy: {{policy}} The letter: {{letter}}"
      reads: [sums]
      ensure seen.about.words <= most           else "at most {{most}} words"
      ensure letter.contains("{{seen.number}}")  else "the number the letter gives"
      ensure seen.number == n                   else "it is number {{n}}"
      should seen.about.words <= 200            else "short"
      should seen.about.words <= room           else "what fits on its card"
    }}
    yield seen.about
  }}
  return all.join(", ")
}}"#,
        agent = agent(&url)
    );
    assert_eq!(
        run(&src),
        "letter 1, letter 2, letter 3, letter 4, letter 5, letter 6"
    );
    let heard = heard.lock().unwrap();
    assert_eq!(heard.len(), 6);
    // The first call was answered before any other left; then they left
    // side by side.
    let first = heard[0].answered.unwrap();
    assert!(heard[1..].iter().all(|h| h.came >= first));
    assert!(heard[2].came < heard[1].answered.unwrap());

    let kept = json!({"type": "ephemeral"});
    let start = |h: &Heard| {
        json!([
            h.body["tools"],
            h.body["system"],
            h.body["output_config"],
            h.body["messages"][0]["content"][0]
        ])
    };
    for h in heard.iter() {
        assert_eq!(start(h), start(&heard[0]), "what is kept is the same text");
        // The checks that read the same for every item are kept: those with
        // a value from outside the loop in their words, and those that show
        // a value of the result, which nobody has yet.
        let system = h.body["system"][0]["text"].as_str().unwrap();
        assert_eq!(h.body["system"][0]["cache_control"], kept);
        assert!(system.contains("seen.about.words <= most: at most 12 words"));
        assert!(system.contains(r#"letter.contains("{seen.number}")"#));
        assert!(!system.contains("it is number"), "{system}");
        // And so is what it should be, with the length to aim at.
        let wished = "\n\nAnd `seen` should be so:\n- seen.about.words <= 200: short (write about 160 words)";
        assert!(system.contains(wished), "{system}");
        assert!(!system.contains("its card"), "{system}");
        // How the task begins is kept too, up to the first value that is
        // this item's: the policy read outside the loop is in it.
        let blocks = h.body["messages"][0]["content"].as_array().unwrap();
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0]["cache_control"], kept);
        let opening = blocks[0]["text"].as_str().unwrap();
        assert!(opening.starts_with(RULES) && opening.ends_with("30 days. The letter: "));
        assert!(blocks[1].get("cache_control").is_none());
        // What is this item's own is in the message, its check included.
        let rest = blocks[1]["text"].as_str().unwrap();
        assert!(rest.starts_with("This is letter number "), "{rest}");
        let own = "\n\nAnd here `seen` is accepted only if these hold too:\n- seen.number == n: it is number ";
        assert!(rest.contains(own), "{rest}");
        let wished = "\n\nAnd `seen` should be so:\n- seen.about.words <= room: what fits on its card (write about ";
        assert!(rest.contains(wished), "{rest}");
        // A list of plain values takes one line.
        let read = rest.split("What you can read:\n").nth(1).unwrap();
        assert!(
            read.lines()
                .any(|l| l.starts_with("  \"sums\": [") && l.trim_end_matches(',').ends_with(']')),
            "{read}"
        );
        let json = &read[..read.find("\n}").unwrap() + 2];
        let read: Value = serde_json::from_str(json).unwrap();
        let n = read["n"].as_i64().unwrap();
        assert_eq!(read["sums"], json!([n, n + 1, n + 2]));
        assert!(h.body.to_string().matches("cache_control").count() <= 4);
    }
}

/// A loop of one call after the other waits for nobody, and the turns of one
/// conversation send its first message in the same pieces.
#[test]
fn a_conversation_is_sent_again_as_it_was_sent() {
    let (url, heard) = server(Duration::ZERO, |body| {
        if body["messages"].as_array().unwrap().len() == 1 {
            return json!({"content": [{"type": "tool_use", "id": "c1", "name": "calc", "input": {"expression": "2 * 3"}}],
                "stop_reason": "tool_use", "usage": {"input_tokens": 100, "output_tokens": 10}});
        }
        answer(json!({"total": "6"}))
    });
    let src = format!(
        r#"
{agent}
workflow main() -> Text {{
  agent: claude
  on fail {{ retry 0 then notify owner "x" then abort }}
  let all = for n in ["a", "b"] {{
    total: Text = task add {{
      goal: "{RULES} The letter: {{n}}"
      ensure total.is_digits
    }}
    yield total
  }}
  return all.join(" ")
}}"#,
        agent = agent(&url)
    );
    assert_eq!(run(&src), "6 6");
    let heard = heard.lock().unwrap();
    assert_eq!(heard.len(), 4);
    let texts = |h: &Heard| -> Vec<Value> {
        h.body["messages"][0]["content"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| b["text"].clone())
            .collect()
    };
    for turn in heard.chunks(2) {
        assert_eq!(texts(&turn[0]), texts(&turn[1]));
        assert_eq!(texts(&turn[0])[0].as_str().unwrap().len(), RULES.len() + 13);
        for h in turn {
            assert!(h.body.to_string().matches("cache_control").count() <= 4);
        }
    }
}

/// Outside a loop nobody knows whether a start will be read again: it is
/// marked once this process has seen it come back, as a served program does.
#[test]
fn a_task_played_once_marks_its_opening_when_it_comes_back() {
    let (url, heard) = server(Duration::ZERO, |_| answer(json!({"about": "a refund"})));
    let src = format!(
        r#"
{agent}
workflow main() -> Text {{
  agent: claude
  on fail {{ retry 0 then notify owner "x" then abort }}
  let letter = "Where is my money?"
  about: Text = task look {{
    goal: "{RULES} The letter: {{letter}}"
    ensure about.words <= 5
    ensure !about.contains(letter) else "not the letter itself, {{letter}}"
  }}
  return about
}}"#,
        agent = agent(&url)
    );
    run(&src);
    run(&src);
    let heard = heard.lock().unwrap();
    let opening = |i: usize| &heard[i].body["messages"][0]["content"][0];
    assert_eq!(opening(0)["text"], opening(1)["text"]);
    assert!(opening(0).get("cache_control").is_none());
    assert_eq!(opening(1)["cache_control"], json!({"type": "ephemeral"}));
    let system = heard[0].body["system"][0]["text"].as_str().unwrap();
    assert!(system.contains("about.words <= 5") && !system.contains("not the letter itself"));
}

/// A workflow called for an item is given that item's values: none of them
/// is taken for one that stays. And a system text with a value of the item
/// in it is not marked: no other item would read it.
#[test]
fn what_is_an_items_own_is_not_kept() {
    let (url, heard) = server(Duration::ZERO, |body| {
        let name = if body.to_string().contains("\"about\"") {
            "about"
        } else {
            "note"
        };
        answer(json!({ name: "fine" }))
    });
    let src = format!(
        r#"
{agent}
workflow one(letter: Text) -> Text {{
  on fail {{ retry 0 then notify owner "x" then abort }}
  about: Text = task look {{
    goal: "{RULES} The letter: {{letter}} It ends here."
    ensure about.words <= 5 else "a word or two on {{letter}}"
  }}
  return about
}}
workflow main() -> Text {{
  agent: claude
  on fail {{ retry 0 then notify owner "x" then abort }}
  let all = for n in ["first", "second"] {{
    run one("the {{n}} letter") -> about
    note: Text = task write {{
      system: "You answer the {{n}} customer."
      goal: "Write a word."
      ensure note.words <= 5
    }}
    yield about
  }}
  return all.join(" ")
}}"#,
        agent = agent(&url)
    );
    assert_eq!(run(&src), "fine fine");
    let heard = heard.lock().unwrap();
    assert_eq!(heard.len(), 4);
    for h in heard.iter() {
        let system = &h.body["system"][0];
        if system["text"].as_str().unwrap().contains("You answer the ") {
            assert!(system.get("cache_control").is_none(), "{system}");
            continue;
        }
        assert_eq!(system["cache_control"], json!({"type": "ephemeral"}));
        assert!(!system["text"].as_str().unwrap().contains("a word or two"));
        let opening = h.body["messages"][0]["content"][0]["text"]
            .as_str()
            .unwrap();
        assert!(opening.ends_with("The letter: "), "{opening}");
        assert!(message(&h.body).contains("a word or two on the "));
    }
}

/// What was said before is sent as the messages it was, once: not again
/// among the values, and marked, for the next turn of the conversation
/// begins with the same words.
#[test]
fn what_was_said_before_is_sent_as_messages() {
    let (url, heard) = server(Duration::from_millis(1), |body| {
        let n = body["messages"].as_array().unwrap().len();
        answer(json!({"answer": format!("Answer {n}.")}))
    });
    let src = format!(
        r#"
{agent}
session chat by id {{ window 10 turns }}
workflow one(text: Text) -> Text {{
  agent: claude
  on fail {{ retry 0 then notify owner "x" then abort }}
  task reply -> answer: Text {{
    history:   chat
    goal:      "{{text}}"
    reads:     [chat("c-1")]
    remembers: chat("c-1") {{ user: text, assistant: answer }}
    ensure answer.words < 20
  }}
  return answer
}}
workflow main() -> Text {{
  run one(text: "Where is my parcel?") -> a
  run one(text: "And my refund?") -> b
  run one(text: "Thanks.") -> c
  return "{{a}} {{b}} {{c}}"
}}"#,
        agent = agent(&url)
    );
    assert_eq!(run(&src), "Answer 1. Answer 3. Answer 5.");
    let heard = heard.lock().unwrap();
    let last = heard[2].body["messages"].as_array().unwrap();
    let said = |m: &Value| match &m["content"] {
        Value::String(s) => (m["role"].clone(), s.clone()),
        blocks => (
            m["role"].clone(),
            blocks[0]["text"].as_str().unwrap().to_string(),
        ),
    };
    let sides: Vec<(Value, String)> = last[..4].iter().map(said).collect();
    let want = [
        ("user", "Where is my parcel?"),
        ("assistant", "Answer 1."),
        ("user", "And my refund?"),
        ("assistant", "Answer 3."),
    ];
    assert_eq!(
        sides,
        want.map(|(who, what)| (json!(who), what.to_string()))
    );
    let (who, own) = said(&last[4]);
    assert_eq!(who, "user");
    assert!(
        own.starts_with("Thanks.") && !own.contains("parcel"),
        "{own}"
    );
    let kept = json!({"type": "ephemeral"});
    assert_eq!(last[3]["content"][0]["cache_control"], kept);
    assert!(
        last[..3].iter().all(|m| m["content"].is_string()),
        "{last:?}"
    );
}

/// A program behind `http` is told which messages are from before; what the
/// user said last, not answered, stands at the head of the task's own; and a
/// list that is no conversation is refused.
#[test]
fn a_history_is_a_list_of_what_two_sides_said() {
    let (url, heard) = server(
        Duration::from_millis(1),
        |_| json!({"calls": [{"id": "1", "name": "submit", "args": {"answer": "Fine."}}]}),
    );
    let src = r#"
agent own { provider: http  url: "URL" }
use roles { owner }
type Side = "user" | "assistant"
type Said { role: Side, text: Text, at: Int }
main() -> Text {
  agent: own
  on fail { retry 0 then notify owner "x" then abort }
  let said = [
    Said { role: "assistant", text: "Welcome.", at: 1 },
    Said { role: "user", text: "Hello.", at: 2 },
    Said { role: "assistant", text: "What is it?", at: 3 },
    Said { role: "user", text: "It broke.", at: 4 },
  ]
  task reply -> answer: Text {
    history: said
    goal: "Answer them."
    ensure answer.words < 20
  }
  return answer
}"#
    .replace("URL", &url);
    assert_eq!(run(&src), "Fine.");
    let body = heard.lock().unwrap()[0].body.clone();
    let all = body["messages"].as_array().unwrap();
    assert_eq!(all.len(), 5, "{all:?}");
    assert_eq!(
        all[1],
        json!({"role": "assistant", "text": "Welcome.", "earlier": true})
    );
    let own = all[4]["text"].as_str().unwrap();
    assert!(own.starts_with("It broke.\n\nAnswer them."), "{own}");
    assert!(all[4]["earlier"].is_null());

    for (from, to, says) in [
        (
            "history: said",
            "history: \"a\"",
            "it takes a list of what was said, oldest first",
        ),
        (
            "history: said",
            "history: said.map(s => s.text)",
            "it takes a list of what was said",
        ),
        (
            "role: Side",
            "role: Text",
            "the `role` of `Said` may be something else",
        ),
        (
            "history: said",
            "history: said  history: said",
            "says `history:` once",
        ),
        (
            "history: said",
            "history: said.last(2)",
            "so many of them are `.take_last(20)`",
        ),
    ] {
        let why = match Program::parse(&src.replace(from, to)) {
            Ok(_) => panic!("accepted: {to}"),
            Err(e) => e.join("\n"),
        };
        assert!(why.contains(says), "{why}\n--- {says}");
    }
}
