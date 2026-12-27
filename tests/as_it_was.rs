//! A test shows what a run does, a run's record says what was sent and what
//! came back, and what failed is said where somebody looks. Found by readers
//! who wrote programs from the book alone.

mod support_port;

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_leash");

fn folder(name: &str, src: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("leash-was-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("main.leash"), src).unwrap();
    d
}

/// The failures of each test of a program, by its name.
fn played(src: &str) -> Vec<(String, String)> {
    let p = leash::Program::parse(src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let all = p.test().into_iter();
    all.map(|r| (r.name, r.failures.join(" "))).collect()
}

fn passes(src: &str) {
    for (name, failures) in played(src) {
        assert!(failures.is_empty(), "{name}: {failures}");
    }
}

// ---- tests of a program ----

/// Before, the holds of a race's way passed by at once and the clock stood
/// still: thirty seconds between two tries were none.
#[test]
fn the_clock_of_a_test_counts_the_time_between_two_tries() {
    passes(
        r#"use roles { owner }
api shop {
  url: "https://shop.example"
  tool ask_it(id: Text) -> Text  reads  get "/{id}"  "Ask."
}
workflow raced(id: Text) -> Text {
  let began = now()
  answer = race {
    call ask_it(id: id) -> said: Text { on fail { retry unlimited backoff 30s by 1 } }
    let at = now()
    yield "{said} after {began.seconds_until(at)}s"
  } or {
    wait 2m
    yield "breached"
  }
  return answer
}
test "an answer after a minute" {
  clock "2027-01-10T09:00:00Z"
  run raced(id: "1") as owner
  tool ask_it fails "503" then fails "503" then returns "yes"
  expect result == "yes after 60s"
}
test "an answer that would come after three" {
  clock "2027-01-10T09:00:00Z"
  run raced(id: "1") as owner
  tool ask_it fails "503" then fails "503" then fails "503" then fails "503" then fails "503"
  later 5m
  expect result == "breached"
}
test "still trying" {
  run raced(id: "1") as owner
  tool ask_it fails "503"
  later 1m
  expect waiting
}
"#,
    );
}

/// A call cut by its time is one call, as one that was answered is.
#[test]
fn a_call_cut_by_its_time_is_counted_like_the_others() {
    passes(
        r#"use roles { payments }
api psp {
  url: "https://psp.example"  tries: 1
  tool authorize(id: Text) -> Text  once by id  post "/authorize/{id}"  "Authorize."
}
workflow pay(id: Text) -> Text {
  answer = race {
    call authorize(id: id) -> said: Text { within: 30s  on fail { retry unlimited backoff 5s } }
    yield said
  } or {
    wait 2m
    yield "breached"
  }
  return answer
}
test "a slow one, then one in time" {
  run pay(id: "t1") as payments
  tool authorize takes 45s returns "late" then returns "A-1"
  later 2m
  expect result == "A-1"
  expect called authorize 1 times
}
test "a refusal, then one in time" {
  run pay(id: "t1") as payments
  tool authorize fails "503" then returns "A-1"
  later 2m
  expect result == "A-1"
  expect called authorize 1 times
}
"#,
    );
}

const MEMORY: &str = r#"use roles { owner }
type Kept { id: Text, status: Text?, seen: Int? }
memory kept: Kept by id
workflow pause(id: Text) -> Text { remember kept(id) { status: "paused" }  return "paused" }
workflow look() -> Text {
  recall kept where (kept.status ?? "active") == "active" top 5 -> all
  wait WAIT
  for g in all { remember kept(g.id) { status: g.status, seen: (g.seen ?? 0) + 1 } }
  return "{all.len}"
}
"#;

/// What was read with `where` is held to as what was read by its key is: a
/// run that changed it meanwhile is not written over.
#[test]
fn what_was_found_and_changed_meanwhile_is_not_written_over() {
    let src = MEMORY.replace("WAIT", "4s");
    let line = |last: &str| {
        format!(
            r#"{src}test "paused while it is looked at" {{
  given kept("a") = {{ id: "a", status: "active", seen: 0 }}
  run look() as owner
  later 1s
  run pause(id: "a") as owner
  later 1m
  expect (kept.first.status ?? "none") == "paused"
  {last}
}}"#
        )
    };
    // The earlier run failed, and the test has to say so.
    let said = played(&line("expect done"));
    assert!(said[0].1.contains("no line of the test says"), "{said:?}");
    assert!(said[0].1.contains("a"), "{said:?}");
    passes(&line("expect event workflow.failed"));
}

/// Two processes, for real: the later one is told, and nothing is lost.
#[test]
fn two_runs_that_change_one_memory_do_not_lose_a_change() {
    let d = folder("lost", &MEMORY.replace("WAIT", "3s"));
    let run = |args: &[&str]| {
        let mut c = Command::new(BIN);
        c.current_dir(&d).arg("run").arg(".").args(args);
        c.args(["--as", "owner", "--quiet", "yes"]);
        c.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        c.spawn().unwrap()
    };
    std::fs::write(
        d.join("main.leash"),
        MEMORY.replace("WAIT", "3s")
            + "workflow start(id: Text) -> Text { remember kept(id) { status: \"active\", seen: 0 }  return \"on\" }\n\
               workflow show(id: Text) -> Text { recall kept(id) -> g  return \"{g?.status ?? \"none\"}\" }\n",
    )
    .unwrap();
    assert!(run(&["start", "id=a"]).wait().unwrap().success());
    let looking = run(&["look"]);
    std::thread::sleep(Duration::from_millis(1200));
    assert!(run(&["pause", "id=a"]).wait().unwrap().success());
    let out = looking.wait_with_output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(!out.status.success(), "{said}");
    let shown = run(&["show", "id=a"]).wait_with_output().unwrap();
    assert_eq!(String::from_utf8_lossy(&shown.stdout).trim(), "paused");
    let _ = std::fs::remove_dir_all(d);
}

/// A line that answers nobody is a line that is wrong about the program.
#[test]
fn a_judge_line_nobody_asked_for_fails_the_test() {
    let src = |lines: &str| {
        format!(
            r#"agent writer {{ provider: anthropic  model: "claude-haiku-5-5" }}
agent grader {{ provider: anthropic  model: "claude-haiku-5-5" }}
main(topic: Text = "tides") {{
  agent: writer
  task draft -> line: Text {{
    goal: "One line on {{topic}}"
    ensure line.words >= 2
    ensure judge by grader "it is about {{topic}}"
  }}
  return line
}}
test "judged" {{
  run main()
  task draft returns "Tides rise and fall."
  {lines}
  expect done
}}"#
        )
    };
    passes(&src("judge draft by grader returns true"));
    let said = played(&src(
        "judge draft by grader returns true\n  judge draft by grader returns false \"no\"",
    ));
    assert!(said[0].1.contains("the 2nd `judge draft` line"), "{said:?}");
}

/// A call that had left when its run was told to stop was made, in a test as
/// in a run; and a run has one name, wherever it asks for it.
#[test]
fn a_call_that_was_out_when_the_run_was_stopped_was_made() {
    passes(
        r#"use roles { owner }
api app { url: "https://app.example"  tool slow(n: Int) -> Text  acts  post "/slow"  "Slow." }
workflow job() -> Text {
  for n in [1, 2, 3] { call slow(n: n) -> _r: Text }
  return "done"
}
workflow other() -> Text { let me = run_id()  return me }
main() -> Text {
  let a = run_id()
  let b = run_id()
  run other() -> c
  return if a == b && b == c { "same" } else { "{a} {b} {c}" }
}
test "two calls, not three" {
  run job() as owner
  tool slow when n == 2 takes 1m returns "ok"
  tool slow returns "ok"
  later 10s
  cancel as owner "why"
  expect cancelled
  expect called slow 2 times
}
test "one name" { run main() as owner  expect result == "same" }
"#,
    );
    // A wait that went by at once: the test is told what it lacks.
    let said = played(
        r#"use roles { owner }
main() -> Text { wait 1h  return "done" }
test "stopped" { run main() as owner  cancel as owner "why"  expect cancelled }"#,
    );
    assert!(said[0].1.contains("with a `later 10s` before"), "{said:?}");
}

/// An answer that is one of the program's own names is the answer, where the
/// message is the person's and not the engine's.
#[test]
fn an_answer_that_is_a_name_of_the_program_is_the_answer() {
    passes(
        r#"agent writer { provider: anthropic  model: "claude-haiku-5-5" }
main(message: Text = "One word for 'reply', please.") -> Text {
  task reply -> answer: Text { by: writer  prompt: "{message}"  ensure answer.exists }
  return answer
}
test "the model's word" { run main()  task reply returns "answer"  expect result == "answer" }
"#,
    );
}

#[test]
fn a_list_begun_empty_has_the_type_of_what_is_added() {
    let src = r#"type Note { source: Text, text: Text }
main(notes: List<Note>) -> Text {
  last = repeat up to 2 until round == 2 {
    let all = (previous(all) ?? []) + notes
    let names = all.map(n => n.FIELD)
    yield names
  }
  return last.join(", ")
}"#;
    assert!(leash::Program::parse(&src.replace("FIELD", "source")).is_ok());
    let said = leash::Program::parse(&src.replace("FIELD", "sorce")).err();
    let said = said.unwrap().join(" ");
    assert!(said.contains("sorce"), "{said}");
}

#[test]
fn a_page_is_read_in_whole_paragraphs() {
    passes(
        r#"main() -> Text {
  let words = "word ".repeat(400).trim
  return "<h1>T</h1><p>{words}</p><ul><li>{words}</li></ul>".from_html
}
test "as long as they are" {
  run main()
  expect result.lines.len == 4
  expect result.contains("word ".repeat(400).trim)
}
"#,
    );
}

#[test]
fn an_event_that_is_none_is_answered_with_those_there_are() {
    let said = |event: &str| {
        let src = format!(
            "main() -> Text {{ return \"x\" }}\ntest \"a\" {{ run main()  expect event {event} }}"
        );
        leash::Program::parse(&src).err().unwrap().join(" ")
    };
    assert!(said("tool.failed").contains("`tool.returned`"));
    assert!(said("tool.retry").contains("`tool.resent`"));
    assert!(said("shown").contains("`run.shown`"));
    assert!(said("task.faild").contains("did you mean `task.failed`"));
    assert!(said("flying.saucer").contains("as in `task.failed`"));
}

#[test]
fn an_agent_takes_its_words_from_a_text_with_inputs() {
    let d = folder(
        "voice",
        r#"import "voice.md" as voice(who: Text)
agent a(who: Text) { provider: anthropic  model: "claude-haiku-5-5"  system: voice(who) }
main(q: Text = "x") -> Text { task t -> r: Text { by: a("Ana")  prompt: "{q}"  ensure r.exists }  return r }"#,
    );
    std::fs::write(d.join("voice.md"), "You speak as {who}.\n").unwrap();
    leash::Program::load(d.to_str().unwrap()).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    // A fault further down is said where it is, and not at the import.
    let src = std::fs::read_to_string(d.join("main.leash")).unwrap() + "\nfn f() -> Text = #\n";
    std::fs::write(d.join("main.leash"), src).unwrap();
    let said = leash::Program::load(d.to_str().unwrap()).err().unwrap();
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("main.leash:4:"), "{said:?}");
    let _ = std::fs::remove_dir_all(d);
}

/// A person who sends a book is answered, and so is the message after it.
#[test]
fn a_conversation_is_never_refused_for_being_long() {
    let src = r#"use roles { owner }
agent a { provider: anthropic  model: "claude-haiku-5-5" }
session chat by who { window 4 turns  calls }
workflow talk(who: Text, many: Int) -> Text {
  agent: a
  let words = "word ".repeat(many)
  task reply -> answer: Text {
    prompt: "{words}"
    history: chat
    reads: [chat(who)]
    remembers: chat(who) { user: words  assistant: answer }
    ensure answer.exists
  }
  recall chat(who) -> turns
  return "{turns.len} {(turns.last?.user ?? "").contains("cut: it was")}"
}
test "long ones" {
  run talk(who: "ana", many: 60000) as owner
  task reply returns "one"
  expect result == "1 false"
  run talk(who: "ana", many: 60000) as owner
  task reply returns "two"
  expect result == "1 false"
  run talk(who: "ana", many: 200000) as owner
  task reply returns "three"
  expect result == "1 true"
  run talk(who: "ana", many: 1) as owner
  task reply returns "four"
  expect done
}
"#;
    passes(src);
}

// ---- what a service said ----

type Seen = Arc<Mutex<Vec<String>>>;
type Events = Arc<Mutex<Vec<Value>>>;

/// Answers each request by its path; the paths it was asked, in order.
fn service(answers: fn(&str, usize) -> (u16, &'static str, String)) -> (String, Seen) {
    let at = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", at.local_addr().unwrap());
    let seen: Seen = Arc::default();
    let asked = seen.clone();
    std::thread::spawn(move || {
        for mut s in at.incoming().flatten() {
            let mut r = BufReader::new(s.try_clone().unwrap());
            let mut head = String::new();
            let mut len = 0;
            loop {
                let mut line = String::new();
                if r.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                let low = line.to_ascii_lowercase();
                if let Some(n) = low.strip_prefix("content-length:") {
                    len = n.trim().parse().unwrap_or(0);
                }
                if head.is_empty() {
                    head = line.split(' ').nth(1).unwrap_or("").to_string();
                }
            }
            let mut body = vec![0; len];
            let _ = r.read_exact(&mut body);
            let nth = {
                let mut asked = asked.lock().unwrap();
                asked.push(head.clone());
                asked.iter().filter(|p| **p == head).count()
            };
            let (status, kind, body) = answers(&head, nth);
            let _ = write!(
                s,
                "HTTP/1.1 {status} X\r\ncontent-type: {kind}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                body.len()
            );
            let _ = s.write_all(body.as_bytes());
        }
    });
    (url, seen)
}

fn result(src: &str) -> (Value, Vec<Value>) {
    let p = leash::Program::parse(src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let events: Events = Arc::default();
    let kept = events.clone();
    let run = leash::Engine::live(&p)
        .on_event(move |e| kept.lock().unwrap().push(e.clone()))
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap();
    let out = match run.outcome {
        leash::Outcome::Done(v) => v,
        other => panic!("{other:?}"),
    };
    let events = events.lock().unwrap().clone();
    (out, events)
}

/// A text is the text the service sent, whatever it looks like.
#[test]
fn a_body_taken_as_a_text_is_as_it_came() {
    let (url, _) = service(|path, _| match path {
        "/spaces" => (
            200,
            "application/json",
            "{ \"b\" : 1,  \"a\": 2.50 }".into(),
        ),
        "/twice" => (200, "text/plain", "{\"a\":1,\"a\":2}".into()),
        "/number" => (200, "text/plain", "12345678901234567890123".into()),
        "/none" => (200, "application/json", "null".into()),
        _ => (200, "application/json", "\"said\\nso\"".into()),
    });
    let (out, _) = result(&format!(
        r#"use roles {{ owner }}
api web {{ url: "{url}"  tool as_text(p: Text) -> Text? get "/{{p}}" "The body." }}
main() -> List<Text> {{
  got = for p in ["spaces", "twice", "number", "said", "none"] {{
    call as_text(p: p) -> t: Text?
    yield t ?? "nothing"
  }}
  return got
}}"#
    ));
    assert_eq!(
        out,
        json!([
            "{ \"b\" : 1,  \"a\": 2.50 }",
            "{\"a\":1,\"a\":2}",
            "12345678901234567890123",
            "said\nso",
            "nothing"
        ])
    );
}

/// The first `fails` that speaks of a refusal decides; the words are looked
/// for in what the service said, and not in what the engine says of it.
#[test]
fn the_first_line_of_what_fails_decides() {
    let (url, _) = service(|path, _| match path {
        "/slow" => (429, "text/plain", "slow down".into()),
        "/long" => (500, "text/plain", "x".repeat(5000)),
        "/late" => {
            std::thread::sleep(Duration::from_secs(3));
            (200, "text/plain", "late".into())
        }
        _ => (404, "text/plain", "no such thing".into()),
    });
    let (out, _) = result(&format!(
        r#"use roles {{ owner }}
api web {{
  url: "{url}"  timeout: 1s  tries: 1
  tool busy() -> Text get "/slow" "Busy."
    fails 429 as quota
    fails "slow" as ok
  tool late() -> Text get "/late" "Late."
    fails "http" as ok
  tool gone() -> Text get "/gone" "Gone."
    fails "no such" as ok
  tool whole() -> HttpReply get "/long" "All of it."
    fails 500 as ok
}}
main() -> List<Text> {{
  call busy() -> a: Text? {{ on fail {{ skip }} }}
  call gone() -> c: Text? {{ on fail {{ skip }} }}
  call whole() -> d: HttpReply? {{ on fail {{ skip }} }}
  call late() -> b: Text? {{ on fail {{ skip }} }}
  return [a ?? "failed", b ?? "failed", c ?? "failed", "{{d?.status}} {{d?.body?.len}}"]
}}"#
    ));
    assert_eq!(
        out,
        json!(["failed", "failed", "no such thing", "500 5000"])
    );
}

/// A busy service is asked again under the same key: how often is on record.
#[test]
fn a_call_that_was_sent_again_says_so() {
    let (url, seen) = service(|_, nth| match nth {
        1 => (503, "text/plain", "busy".into()),
        _ => (200, "text/plain", "ok".into()),
    });
    let (out, events) = result(&format!(
        r#"use roles {{ owner }}
api web {{ url: "{url}"  tool send(n: Int) -> Text acts post "/send" "Sends." }}
main() -> Text {{ call send(n: 1) -> r: Text  return r }}"#
    ));
    assert_eq!(out, "ok");
    assert_eq!(seen.lock().unwrap().len(), 2);
    let again: Vec<&Value> = events
        .iter()
        .filter(|e| e["kind"] == "tool.resent")
        .collect();
    assert_eq!(again.len(), 1);
    assert_eq!(again[0]["data"]["times"], 2);
    assert_eq!(again[0]["data"]["why"], "HTTP 503");
    assert_eq!(
        events.iter().filter(|e| e["kind"] == "tool.called").count(),
        1
    );
}

/// The model hears of what was wrong with its answers, and not of its own
/// service's trouble, nor of the address it is asked at.
#[test]
fn a_failure_of_the_models_service_is_not_told_to_the_model() {
    passes(
        r#"use roles { owner }
agent a { provider: anthropic  model: "claude-haiku-5-5" }
main(q: Text = "hi") -> Text {
  agent: a
  on fail { retry 2  notify owner "no answer"  abort }
  task reply -> answer: Text { prompt: "{q}"  ensure answer.len > 3 else "too short" }
  return answer
}
test "a server error" {
  run main()
  task reply fails "HTTP 500 from http://10.0.0.7: boom" then returns "word"
  expect !told reply "10.0.0.7"
  expect !told reply "boom"
}
test "an answer that was refused" {
  run main()
  task reply returns "ok" then returns "word"
  expect told reply "too short"
}
"#,
    );
}

// ---- the command line ----

fn leash(dir: &Path, args: &[&str]) -> (i32, String) {
    let out = Command::new(BIN)
        .current_dir(dir)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stdout).to_string();
    let said = said + &String::from_utf8_lossy(&out.stderr);
    (out.status.code().unwrap_or(-1), said)
}

/// With no server: what the `undo` of a stopped run begins, begins.
#[test]
fn a_run_stopped_by_hand_begins_what_its_undo_spawns() {
    let d = folder(
        "stopped",
        r#"use roles { owner }
workflow job(id: Text) -> Text {
  undo { spawn cleanup(id: id) }
  wait 1h
  return "done"
}
workflow cleanup(id: Text) -> Text { return "cleaned {id}" }"#,
    );
    std::fs::create_dir(d.join("runs")).unwrap();
    let mut run = Command::new(BIN)
        .current_dir(&d)
        .args(["run", ".", "job", "id=x", "--as", "owner"])
        .args(["--journal", "runs/j.jsonl", "--quiet", "yes"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let until = Instant::now() + Duration::from_secs(20);
    let waits = || {
        std::fs::read_to_string(d.join("runs/j.jsonl")).is_ok_and(|t| t.contains("wait.started"))
    };
    while !waits() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(50));
    }
    run.kill().unwrap();
    run.wait().unwrap();
    let (code, said) = leash(&d, &["cancel", ".", "runs/j.jsonl", "--as", "owner"]);
    assert_eq!(code, 0, "{said}");
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        let (_, runs) = leash(&d, &["runs", "runs"]);
        if runs.contains("cleaned x") {
            break;
        }
        assert!(Instant::now() < until, "{runs}");
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_file_above_this_folder_is_the_one_checked() {
    let d = folder("above", "main() -> Text { return \"fine\" }");
    std::fs::create_dir_all(d.join("good")).unwrap();
    std::fs::create_dir_all(d.join("other")).unwrap();
    std::fs::rename(d.join("main.leash"), d.join("good/main.leash")).unwrap();
    std::fs::write(d.join("other/bad.leash"), "this is not leash\n").unwrap();
    let (code, said) = leash(&d.join("good"), &["check", "../other/bad.leash"]);
    assert_ne!(code, 0, "{said}");
    assert!(said.contains("bad.leash:1:"), "{said}");
    let _ = std::fs::remove_dir_all(d);
}

/// The log of a server says which run failed and where; its reason, which may
/// be of the person it works for, only where the runs' words are asked for.
#[test]
fn a_run_that_fails_is_in_the_log_of_the_server() {
    let d = folder(
        "log",
        r#"use roles { owner }
api shop { url: "http://127.0.0.1:9"  tries: 1  tool tell(what: Text) -> Text post "/tell" acts "Tells." }
main(q: Text) -> Text { call tell(what: q) -> t: Text  return t }"#,
    );
    for (says, more) in [(false, &[][..]), (true, &["--says", "yes"][..])] {
        let port = support_port::free_port();
        let mut server = Command::new(BIN)
            .current_dir(&d)
            .args(["serve", ".", "--port", &port.to_string(), "--log", "json"])
            .args(more)
            .env_remove("LEASH_TOKEN")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let url = format!("http://127.0.0.1:{port}/runs");
        let until = Instant::now() + Duration::from_secs(20);
        while ureq::post(&url)
            .send_string(&json!({"inputs": {"q": "x"}}).to_string())
            .is_err()
        {
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(100));
        }
        let mut log = BufReader::new(server.stderr.take().unwrap()).lines();
        let line = log.find_map(|l| l.ok().filter(|l| l.contains("run failed")));
        let line: Value = serde_json::from_str(&line.unwrap()).unwrap();
        server.kill().unwrap();
        server.wait().unwrap();
        assert_eq!(line["level"], "warn");
        assert_eq!(line["step"], "main/t");
        assert_eq!(line["kind"], "unavailable");
        assert_eq!(line["why"].is_string(), says, "{line}");
    }
    let _ = std::fs::remove_dir_all(d);
}
