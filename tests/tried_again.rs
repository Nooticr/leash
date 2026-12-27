//! `leash fork --failed`: a new run goes on from what failed in another. What
//! had ended is kept, wherever it stands; what had not is tried again, under
//! the names its tools were asked by if they may have done their work.

mod support_port;

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// In tests: tasks, loops, locks, races, questions, and what was gone on
/// without.
const PLAYED: &str = r#"use roles { owner }
agent writer { provider: anthropic  model: "claude-haiku-5-5" }
api shop {
  url: "http://127.0.0.1:9"
  tool book(name: Text) -> Text once post "/book/{name}" "Books"
  tool look(name: Text) -> Text get "/look/{name}" "Looks"
}
lock desk(name: Text)
notes seen { n: Int = 0 }

workflow retried(topic: Text) -> Text {
  agent: writer
  on fail { retry 1  notify owner "no text"  abort }
  parallel {
    task plan -> outline: Text { goal: "Plan {topic}"  ensure outline.exists }
    task title -> name: Text { goal: "Name {topic}"  tools: [book]  ensure name.words <= 3 else "short" }
  }
  return "{name}: {outline}"
}
test "the task that failed has its attempts anew, and its sibling is not asked again" {
  run retried(topic: "tea") as owner
  task plan returns "leaves"
  task title calls book(name: "tea") then returns "far too long a name"
  tool book returns "done"
  expect failed
  expect notified owner
  expect event task.attempt_failed 2 times
  fork failed
  task title calls book(name: "tea") then returns "far too long a name" then returns "Tea"
  expect result == "Tea: leaves"
  expect told title "attempt 1: "
  expect told title "attempt 2: "
  expect event task.started in title 4 times
  expect event task.started in plan 1 times
  expect event tool.called 1 times
}

workflow asides(names: List<Text>) -> Text {
  on error { notify owner "it failed" }
  got = for n in names parallel 3 isolated as lost {
    call look(name: n) -> x: Text
    yield x
  }
  call book(name: "end") -> b: Text
  return "{got.join(",")} {lost.len} {b}"
}
test "what a loop set aside stays aside" {
  run asides(names: ["a", "b", "c"]) as owner
  tool look when name == "b" fails "gone"
  tool look returns "ok"
  tool book fails "closed"
  expect failed
  fork failed
  tool book returns "open"
  expect result == "ok,ok 1 open"
  expect event tool.called 5 times
}

workflow tripped(names: List<Text>) -> Int {
  on error { notify owner "it failed" }
  got = for n in names isolated as lost trip 2 {
    call look(name: n) -> x: Text
    yield x
  }
  if lost.len > 0 { say "lost {lost.len}" }
  return got.len
}
test "a loop that gave up begins again with the items that failed" {
  run tripped(names: ["a", "b", "c", "d"]) as owner
  tool look when name == "b" fails "down"
  tool look when name == "c" fails "down"
  tool look returns "ok"
  expect failed
  expect event tool.called 3 times
  fork failed
  tool look returns "ok"
  expect result == 4
  expect event tool.called 6 times
}

workflow locked(name: Text) -> Text {
  on error { notify owner "it failed" }
  hold desk(name) {
    note seen.n += 1
    call book(name: name) -> b: Text
    call look(name: b) -> l: Text
  }
  return "{l} {seen.n}"
}
test "a lock is held again for what is left to do under it" {
  run locked(name: "a") as owner
  tool book returns "x"
  tool look fails "down"
  expect failed
  fork failed
  tool look returns "seen"
  expect result == "seen 1"
  expect event lock.taken 2 times
  expect event lock.released 2 times
}

workflow quickest(name: Text) -> Text {
  on error { notify owner "it failed" }
  first = race isolated as out {
    call book(name: "r") -> r: Text
    yield r
  } or {
    call look(name: "l") -> l: Text
    yield l
  }
  if out.len > 0 { say "one way was shut" }
  call book(name: "last") -> b: Text
  return "{first} {b}"
}
test "a race that was won is not run again" {
  run quickest(name: "a") as owner
  tool look returns "left"
  tool book fails "no"
  expect failed
  fork failed
  tool book returns "done"
  expect result == "left done"
}

workflow person(name: Text) -> Text {
  on error { notify owner "it failed" }
  ask owner -> word: Text { label: "A word?"  timeout 1h then abort }
  return word
}
test "a question nobody answered in time is asked again" {
  run person(name: "a") as owner
  later 2h
  expect failed
  fork failed
  answer word with provide "yes!"
  expect result == "yes!"
}

workflow skipper(name: Text) -> Text {
  agent: writer
  on error { notify owner "it failed" }
  task title -> t: Text? { goal: "Name {name}"  ensure (t ?? "").words < 3  on fail { retry 1  notify owner "no title"  skip } }
  task text -> b: Text { goal: "Write {name}"  ensure b.words < 3  on fail { retry 1  notify owner "no text"  abort } }
  return "{t ?? "none"}/{b}"
}
test "what it went on without stays so" {
  run skipper(name: "a") as owner
  task title returns "a b c d"
  task text returns "a b c d"
  expect failed
  expect event notify.sent 3 times
  fork failed
  task text returns "fine"
  expect result == "none/fine"
  expect event notify.sent 1 times
  expect event task.started in title 2 times
}

"#;

#[test]
fn what_ended_is_kept_and_what_failed_is_tried_again() {
    let all = leash::Program::parse(PLAYED).unwrap().test();
    assert_eq!(all.len(), 7);
    for r in all {
        assert_eq!(r.failures, Vec::<String>::new(), "{}", r.name);
    }
}

/// A test made of such a run plays it as it would have gone had nothing
/// failed: the tries that did are not in it.
#[test]
fn a_test_is_made_of_a_run_that_was_tried_again() {
    let dir = folder("recorded");
    let main = dir.join("main.leash");
    std::fs::write(&main, PLAYED).unwrap();
    let path = main.to_str().unwrap();
    for r in leash::Program::parse(PLAYED).unwrap().test() {
        // The last of its runs, taken up a day after the one above it failed.
        let last = (r.journal.iter().rposition(|e| e["kind"] == "run.started")).unwrap();
        let mut run = r.journal[last..].to_vec();
        let forked = run.iter().position(|e| e["kind"] == "run.forked").unwrap();
        for e in &mut run[forked..] {
            e["ts"] = json!(e["ts"].as_u64().unwrap() + 86_400_000);
        }
        let test = leash::recorded::written(path, &run, Some("again"), None).unwrap();
        let (text, notes) = (&test.text, test.notes.join(" "));
        assert_eq!(
            test.failures,
            Vec::<String>::new(),
            "{}\n{text}\n{notes}",
            r.name
        );
        assert!(notes.contains("had nothing failed"), "{notes}");
        // One refusal is of the run that was taken up, two are of the other.
        assert!(text.matches("too long a name").count() <= 1, "{text}");
    }
    // A `once` tool that a second attempt asks again was not done before the run.
    let src = format!(
        "{PLAYED}{}",
        r#"
test "asked twice" {
  run retried(topic: "tea") as owner
  task plan returns "leaves"
  task title calls book(name: "tea") then returns "far too long a name"
    then calls book(name: "tea") then returns "Tea"
  tool book returns "done"
  expect result == "Tea: leaves"
}
"#
    );
    let r = leash::Program::parse(&src).unwrap().test().pop().unwrap();
    assert_eq!(r.failures, Vec::<String>::new());
    let test = leash::recorded::written(path, &r.journal, Some("twice"), None).unwrap();
    assert_eq!(test.failures, Vec::<String>::new(), "{}", test.text);
    assert!(!test.text.contains("given"), "{}", test.text);
}

#[test]
fn a_run_with_nothing_to_go_on_from_says_why() {
    let src = r#"
use roles { owner }
api shop {
  url: "http://127.0.0.1:9"
  tool book(name: Text) -> Text once post "/book/{name}" "Books"
  tool unbook(name: Text) -> Text once post "/unbook/{name}" "Lets go"
}
workflow ask_first(n: Int) -> Int {
  on error { notify owner "it failed" }
  ask owner -> ok: Approval { label: "Do it?" }
  ensure n > 3 else "too small"
  return n
}
workflow undoes(name: Text) -> Text {
  on error { notify owner "it failed" }
  call book(name: name) -> a: Text
  undo { call unbook(name: name) -> gone: Text }
  call book(name: "last") -> b: Text
  return "{a} {b}"
}
test "a no stays a no" {
  run ask_first(n: 5) as owner
  answer ok with reject
  expect failed
  fork failed
}
test "what the program says itself" {
  run ask_first(n: 1) as owner
  answer ok with approve
  expect failed
  fork failed
}
test "one that is done" {
  run ask_first(n: 5) as owner
  answer ok with approve
  expect result == 5
  fork failed
}
test "one that waits" {
  run ask_first(n: 5) as owner
  expect waiting
  fork failed
}
test "one that was stopped" {
  run ask_first(n: 5) as owner
  cancel as owner
  expect cancelled
  fork failed
}
test "one that undid its work" {
  run undoes(name: "a") as owner
  tool book when name == "last" fails "422 no"
  tool book returns "ok"
  tool unbook returns "ok"
  expect failed
  fork failed
}
test "and what else it cannot take" {
  run undoes(name: "a") as owner
  tool book fails "down"
  expect failed
  fork failed before book
}
"#;
    let whys = [
        "for what the program itself says, not for a step that could be tried again",
        "ensure failed: n > 3",
        "is done: nothing failed in it",
        "has not ended",
        "was stopped by a person",
        "what undoes had done was undone when it failed",
        "says by itself where the new run goes on from",
    ];
    let all = leash::Program::parse(src).unwrap().test();
    assert_eq!(all.len(), whys.len());
    for (r, why) in all.iter().zip(whys) {
        assert!(
            r.failures.join(" ").contains(why),
            "{}: {:?}",
            r.name,
            r.failures
        );
    }
}

const TRIP: &str = r#"
use roles { owner, guest }
api shop {
  url: SHOP_URL
  tries: 1
  tool book(name: Text) -> Text once post "/book/{name}" "Books"
  tool ask(name: Text) -> Text once post "/ask/{name}" "Asks"
}
workflow leg(name: Text) -> Text {
  on fail { notify owner "a leg failed"  abort }
  call book(name: name) -> a: Text
  call ask(name: name) -> b: Text
  return "{a}+{b}"
}
workflow trip(names: List<Text>) -> Text {
  access { run: [owner]  watch: [owner, guest]  decide: [owner] }
  on fail { retry 1  notify owner "it failed"  abort }
  call book(name: "first") -> f: Text
  for n in names parallel 3 { run leg(name: n) -> r }
  parallel {
    call ask(name: "left") -> p: Text
    call ask(name: "right") -> q: Text
  }
  return "{f} {p} {q}"
}
"#;

/// What a shop was asked: the path and the key of each call, in order.
#[derive(Clone, Default)]
struct Shop {
    calls: Arc<Mutex<Vec<(String, String)>>>,
    /// The names it says no to, each with the status it answers.
    bad: Arc<Mutex<Vec<(&'static str, u16)>>>,
}

impl Shop {
    fn open(&self) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let me = self.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let me = me.clone();
                std::thread::spawn(move || me.answer(stream));
            }
        });
        url
    }

    fn answer(&self, mut stream: std::net::TcpStream) {
        let mut r = BufReader::new(stream.try_clone().unwrap());
        let (mut first, mut key, mut long) = (String::new(), String::new(), 0);
        r.read_line(&mut first).unwrap();
        loop {
            let mut line = String::new();
            r.read_line(&mut line).unwrap();
            let line = line.trim();
            if line.is_empty() {
                break;
            }
            let (name, value) = line.split_once(':').unwrap();
            match name.to_ascii_lowercase().as_str() {
                "idempotency-key" => key = value.trim().to_string(),
                "content-length" => long = value.trim().parse().unwrap(),
                _ => {}
            }
        }
        r.read_exact(&mut vec![0; long]).unwrap();
        let path = first.split(' ').nth(1).unwrap_or("").to_string();
        let name = path.rsplit('/').next().unwrap().to_string();
        self.calls.lock().unwrap().push((path, key));
        let bad = self
            .bad
            .lock()
            .unwrap()
            .iter()
            .find(|b| b.0 == name)
            .copied();
        let (status, said) = match bad {
            Some((_, status)) => {
                // Those beside it have ended by then: a run that fails stops
                // what it is doing elsewhere.
                std::thread::sleep(Duration::from_millis(400));
                (status, format!("no {name}"))
            }
            None => (200, format!("did {name}")),
        };
        let body = json!(said).to_string();
        let _ = write!(
            stream,
            "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        );
    }

    fn says_no_to(&self, names: &[(&'static str, u16)]) {
        *self.bad.lock().unwrap() = names.to_vec();
    }

    /// What it was asked since the last time this was read.
    fn asked(&self) -> Vec<(String, String)> {
        let mut all = std::mem::take(&mut *self.calls.lock().unwrap());
        all.sort();
        all
    }
}

fn paths(asked: &[(String, String)]) -> Vec<&str> {
    asked.iter().map(|(p, _)| p.as_str()).collect()
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir()
        .join(format!("leash-tried-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.leash"), TRIP).unwrap();
    dir
}

#[test]
fn a_failed_run_is_taken_up_on_the_command_line_as_often_as_it_fails() {
    let shop = Shop::default();
    let url = shop.open();
    let dir = folder("cli");
    let leash = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_leash"))
            .args(args)
            .current_dir(&dir)
            .env("SHOP_URL", &url)
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr)
    };
    let play = |file: &str| leash(&["run", ".", "trip", "--as", "owner", "--journal", file]);
    let fork = |a: &str, b: &str| leash(&["fork", ".", "--failed", a, "--to", b]);

    // One leg of three is refused for good.
    shop.says_no_to(&[("b", 422)]);
    let said = leash(&[
        "run",
        ".",
        "trip",
        "--as",
        "owner",
        "--journal",
        "1.jsonl",
        "--input",
        r#"{"names": ["a", "b", "c"]}"#,
    ]);
    assert!(said.contains("no b"), "{said}");
    let first = shop.asked();
    assert_eq!(
        paths(&first),
        [
            "/ask/a",
            "/ask/c",
            "/book/a",
            "/book/b",
            "/book/c",
            "/book/first"
        ]
    );
    // It is again: nothing else is asked, and under another key, since what
    // was refused was not done.
    let said = fork("1.jsonl", "2.jsonl");
    assert!(
        said.contains("tried again: main/leg[1]/a") || said.contains("trip/leg[1]/a"),
        "{said}"
    );
    assert!(play("2.jsonl").contains("no b"));
    let second = shop.asked();
    assert_eq!(paths(&second), ["/book/b"]);
    assert_ne!(second[0].1, first[3].1);

    // The leg goes on, and further down a call fails that may have been done.
    shop.says_no_to(&[("right", 503)]);
    fork("2.jsonl", "3.jsonl");
    assert!(play("3.jsonl").contains("no right"));
    let third = shop.asked();
    assert_eq!(paths(&third)[..3], ["/ask/b", "/ask/left", "/ask/right"]);
    assert_eq!(paths(&third).last(), Some(&"/book/b"));
    // It is asked again under the key it had, however often the run is
    // taken up.
    for (from, to) in [("3.jsonl", "4.jsonl"), ("4.jsonl", "5.jsonl")] {
        fork(from, to);
        assert!(play(to).contains("no right"));
        for (path, key) in shop.asked() {
            assert_eq!((path.as_str(), &key), ("/ask/right", &third[2].1));
        }
    }
    shop.says_no_to(&[]);
    fork("5.jsonl", "6.jsonl");
    let said = play("6.jsonl");
    assert!(said.contains("did first did left did right"), "{said}");
    assert_eq!(shop.asked(), [third[2].clone()]);
    // The run it came from is as it was, and what is done has nothing left.
    assert!(play("5.jsonl").contains("no right"));
    let said = fork("6.jsonl", "7.jsonl");
    assert!(said.contains("6.jsonl is done"), "{said}");
    let said = leash(&[
        "fork", ".", "5.jsonl", "--failed", "--at", "3", "--to", "7.jsonl",
    ]);
    assert!(said.contains("says by itself where"), "{said}");
    // Its record says so, and holds together.
    let said = leash(&["history", "6.jsonl"]);
    assert!(
        said.contains("goes on from what failed in 5.jsonl"),
        "{said}"
    );
    let said = leash(&["audit", ".", "6.jsonl"]);
    assert!(
        !said.contains("BROKEN") && !said.contains("does not"),
        "{said}"
    );
}

#[test]
fn a_failed_run_is_taken_up_over_http() {
    let shop = Shop::default();
    shop.says_no_to(&[("left", 422)]);
    let dir = folder("http");
    let port = support_port::free_port();
    let mut child = Command::new(env!("CARGO_BIN_EXE_leash"))
        .arg("serve")
        .arg(&dir)
        .args(["--port", &port.to_string(), "--runs"])
        .arg(dir.join("runs"))
        .env_remove("LEASH_TOKEN")
        .env_remove("LEASH_PUBLIC_URL")
        .env("SHOP_URL", shop.open())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let at = |path: &str| format!("http://127.0.0.1:{port}{path}");
    let read = |r: Result<ureq::Response, ureq::Error>| match r {
        Ok(r) | Err(ureq::Error::Status(_, r)) => {
            let code = r.status();
            let v: Value = serde_json::from_str(&r.into_string().unwrap()).unwrap_or(Value::Null);
            (code, v)
        }
        Err(e) => panic!("{e}"),
    };
    let post = |path: &str, body: Value| {
        let r = ureq::post(&at(path)).set("content-type", "application/json");
        read(r.send_string(&body.to_string()))
    };
    let mut tries = 0;
    while ureq::get(&at("/health")).call().is_err() {
        tries += 1;
        assert!(tries < 400, "the server never listened");
        std::thread::sleep(Duration::from_millis(25));
    }
    let rest = |id: &str| {
        for _ in 0..400 {
            let (_, v) = read(ureq::get(&at(&format!("/runs/{id}?as=owner"))).call());
            if v["state"] == "done" || v["state"] == "failed" {
                return v;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        panic!("run {id} never came to rest");
    };
    let (_, v) = post(
        "/runs",
        json!({"workflow": "trip", "inputs": {"names": ["a"]}, "as": "owner"}),
    );
    let first = v["id"].as_str().unwrap().to_string();
    assert_eq!(rest(&first)["state"], "failed");
    // On a machine with much to do, `left` may have failed the run before
    // `right` was begun: it is asked then for the first time.
    let begun = paths(&shop.asked()).contains(&"/ask/right");
    shop.says_no_to(&[]);
    let fork = |body: Value| post(&format!("/runs/{first}/fork"), body);
    let (code, v) = fork(json!({"failed": true, "as": "guest"}));
    assert_eq!(code, 403, "{v}");
    for (body, why) in [
        (json!({"failed": "yes", "as": "owner"}), "`failed` is true"),
        (
            json!({"failed": true, "before": "p", "as": "owner"}),
            "says by itself",
        ),
        (
            json!({"failed": false, "as": "owner"}),
            "where to go back to",
        ),
    ] {
        let (code, v) = fork(body);
        assert_eq!(code, 400, "{v}");
        assert!(v["error"].as_str().unwrap().contains(why), "{v}");
    }
    let (code, v) = fork(json!({"failed": true, "as": "owner"}));
    assert_eq!(code, 201, "{v}");
    assert_eq!(v["again"], json!(["trip/p"]), "{v}");
    let run = rest(v["id"].as_str().unwrap());
    assert_eq!(run["output"], "did first did left did right", "{run}");
    let now = shop.asked();
    match begun {
        true => assert_eq!(paths(&now), ["/ask/left"]),
        false => assert_eq!(paths(&now), ["/ask/left", "/ask/right"]),
    }
    let _ = child.kill();
    let _ = child.wait();
}
