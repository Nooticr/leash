//! Somebody is away: what they have in hand goes to whoever stands in for
//! them, or back to all it is for; nothing is put to them; and it is over
//! when they are back.

mod support_port;

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_leash");

const PEOPLE: &str = r#"
use roles { owner, clerk, manager }
type Staff { name: Text, role: Text, under: Text? }
import "staff.json" as staff: List<Staff>
people: staff
type Job { id: Text, what: Text }
queue jobs: Job by id for clerk

workflow check(id: Text) -> Text {
  ask clerk -> fine: Text { label: "Fine?"  show: id }
  return "{fine} by {work(fine).who}"
}
workflow own(id: Text, who: Text) -> Text {
  ask clerk(who) -> fine: Text { label: "Fine?"  show: id }
  return "{fine} by {work(fine).who}"
}
workflow second(id: Text) -> Text {
  ask clerk -> first: Text { label: "First"  show: id }
  ask clerk(not work(first).who) -> again: Text { label: "Again"  show: id }
  return "{work(first).who} {work(again).who}"
}
workflow kept(id: Text) -> Text {
  access { pass: [manager] }
  ask clerk -> fine: Text { label: "Fine?"  show: id }
  return "{fine} by {work(fine).who}"
}
workflow least(id: Text) -> Text {
  let here = present(["ana", "ben"])
  let who = least_busy(["ana", "ben"])
  let turn = in_turn(["ana", "ben"])
  return "{here.join(",")} {who} {turn}"
}
workflow put(id: Text) -> Text { let j = Job { id: id, what: "x" }  add jobs j "to do"  return "put" }

"#;

fn folder(name: &str, src: &str) -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!("leash-away-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("main.leash"), src).unwrap();
    d
}

fn leash(dir: &Path, args: &[&str]) -> Output {
    let mut c = Command::new(BIN);
    c.args(args).current_dir(dir).env("K", "k");
    c.env_remove("LEASH_TRACE").stdin(Stdio::null());
    c.output().unwrap()
}

fn said(o: &Output) -> String {
    let both = [&o.stdout[..], &o.stderr[..]].concat();
    String::from_utf8_lossy(&both).to_string()
}

struct Served(Child, String);

impl Drop for Served {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn serve(dir: &Path) -> Served {
    let port = support_port::free_port();
    let child = Command::new(BIN)
        .args(["serve", ".", "--port", &port.to_string(), "--runs", "runs"])
        .current_dir(dir)
        .env("K", "k")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    for _ in 0..400 {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    Served(child, format!("http://127.0.0.1:{port}"))
}

impl Served {
    fn ask(&self, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
        let req = ureq::request(method, &format!("{}{path}", self.1));
        let got = match body {
            Some(b) => req
                .set("content-type", "application/json")
                .send_string(&b.to_string()),
            None => req.call(),
        };
        match got {
            Ok(r) | Err(ureq::Error::Status(_, r)) => {
                let code = r.status();
                let text = r.into_string().unwrap_or_default();
                (code, serde_json::from_str(&text).unwrap_or(json!(text)))
            }
            Err(e) => panic!("{path}: {e}"),
        }
    }

    fn post(&self, path: &str, body: Value) -> (u16, Value) {
        self.ask("POST", path, Some(body))
    }

    fn begin(&self, workflow: &str, inputs: Value, role: &str, who: &str) -> String {
        let (code, r) = self.post(
            "/runs",
            json!({"workflow": workflow, "inputs": inputs, "as": role, "who": who}),
        );
        assert_eq!(code, 201, "{r}");
        r["id"].as_str().unwrap().to_string()
    }

    /// What it gave, once it has ended.
    fn output(&self, run: &str) -> Value {
        let from = Instant::now();
        loop {
            let (_, s) = self.ask("GET", &format!("/runs/{run}?as=owner"), None);
            if ["done", "failed", "cancelled"]
                .iter()
                .any(|k| s["state"] == *k)
            {
                return s["output"].clone();
            }
            assert!(from.elapsed() < Duration::from_secs(40), "{s}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// The list of a person, once there is so much on it.
    fn list(&self, of: &str, many: usize) -> Value {
        let from = Instant::now();
        loop {
            let (code, l) = self.ask("GET", &format!("/worklist?{of}"), None);
            if n(&l, "questions") + n(&l, "items") >= many || code != 200 {
                return l;
            }
            assert!(from.elapsed() < Duration::from_secs(40), "{l}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

fn n(v: &Value, k: &str) -> usize {
    v[k].as_array().map_or(0, Vec::len)
}

const STAFF: &str = r#"[{"name":"ana","role":"clerk","under":"max"},{"name":"ben","role":"clerk","under":"max"},{"name":"cy","role":"clerk","under":"max"},{"name":"max","role":"manager","under":""},{"name":"olga","role":"owner","under":""}]"#;

fn staffed(name: &str, tests: &str) -> PathBuf {
    let d = folder(name, &format!("{PEOPLE}{tests}"));
    std::fs::write(d.join("staff.json"), STAFF).unwrap();
    d
}

#[test]
fn what_they_had_goes_on_and_nothing_is_put_to_them() {
    let tests = r#"
test "what one has in hand goes to who stands in" {
  run check(id: "1") as owner who olga
  answer fine with claim as clerk who ana
  away "ana" until "2030-01-05" cover "ben"
  answer fine with provide "yes" as clerk who ana refused "ben has this question in hand"
  answer fine with provide "yes" as clerk who ben
  expect result == "yes by ben"
  expect event ask.passed
}
test "with nobody who stands in, it is given back" {
  run check(id: "1") as owner who olga
  answer fine with claim as clerk who ana
  away ana for 3d
  answer fine with provide "yes" as clerk who cy
  expect result == "yes by cy"
  expect event ask.released
}
test "what is put to one who is away goes the same way" {
  away ana cover ben
  run own(id: "1", who: "ana") as owner who olga
  answer fine with provide "yes" as clerk who ben
  expect result == "yes by ben"
}
test "with nobody who stands in, anyone may" {
  away ana
  run own(id: "1", who: "ana") as owner who olga
  answer fine with provide "yes" as clerk who cy
  expect result == "yes by cy"
}
test "back before it is put" {
  away ana cover ben
  back ana
  run own(id: "1", who: "ana") as owner who olga
  answer fine with provide "yes" as clerk who ben refused "ana"
  answer fine with provide "yes" as clerk who ana
  expect result == "yes by ana"
}
test "whoever did the first does not stand in for the second" {
  run second(id: "1") as owner who olga
  answer first with provide "a" as clerk who ben
  answer again with claim as clerk who ana
  away ana cover ben
  answer again with provide "b" as clerk who ben refused "ben"
  answer again with provide "b" as clerk who cy
  expect result == "ben cy"
}
test "who may not pass it on gives it back" {
  run kept(id: "1") as owner who olga
  answer fine with claim as clerk who ana
  away ana cover ben as clerk who ana
  expect event ask.released
  expect !event ask.passed
  answer fine with provide "yes" as clerk who cy
  expect result == "yes by cy"
}
test "a manager who may does" {
  run kept(id: "1") as owner who olga
  answer fine with claim as clerk who ana
  away ana cover ben as manager who max
  answer fine with provide "yes" as clerk who ben
  expect result == "yes by ben"
}
test "somebody else may not say so" {
  away ana cover ben as clerk who ben refused "that is for ana, or max"
  run least(id: "1") as owner who olga
  expect result == "ana,ben ana ana"
}
test "nothing is given to who is away" {
  away ana
  run least(id: "1") as owner who olga
  expect result == "ben ben ben"
}
test "where nobody is there" {
  away ana
  away ben
  run least(id: "1") as owner who olga
  expect result == " ana ana"
}
test "items too" {
  run put(id: "1") as owner who olga
  take jobs "1" as clerk who ana
  away ana cover ben
  close jobs "1" done "x" as clerk who ben
  expect jobs.first.state == "done"
  expect jobs.first.by == "ben"
}
test "what is passed to who is away" {
  away ana cover ben
  run check(id: "1") as owner who olga
  answer fine with claim as clerk who cy
  answer fine with pass "ana" as clerk who cy refused "ben stands in for them"
  answer fine with provide "yes" as clerk who cy
  expect result == "yes by cy"
}
test "it is over by itself" {
  away ana for 1h cover ben
  run check(id: "1") as owner who olga
  later 2h
  answer fine with claim as clerk who cy
  answer fine with pass "ana" as clerk who cy
  answer fine with provide "yes" as clerk who ana
  expect result == "yes by ana"
}
"#;
    let d = staffed("tests", tests);
    // The board kept whole, and in parts.
    for whole in ["1", "0"] {
        let mut c = Command::new(BIN);
        c.args(["test", "."])
            .current_dir(&d)
            .env("LEASH_BOARD_WHOLE", whole);
        let o = c.output().unwrap();
        assert!(o.status.success(), "{}", said(&o));
    }
}

#[test]
fn a_test_says_who_is_away() {
    let wrong = |line: &str, why: &str| {
        let d = staffed(
            "wrong",
            &format!("test \"x\" {{\n  {line}\n  run check(id: \"1\") as owner who olga\n  expect !event ask.passed\n}}\n"),
        );
        let o = leash(&d, &["check", "."]);
        assert!(
            !o.status.success() && said(&o).contains(why),
            "{line}: {}",
            said(&o)
        );
    };
    wrong("away anna", "did you mean `ana`?");
    wrong("away ana cover bo", "bo");
    wrong("back bo", "bo");
    // A program that lists no people takes the names as they are said.
    let d = folder(
        "nobody",
        r#"use roles { owner, clerk }
workflow w() -> Text { let here = present(["ana", "ben"])  return here.join(",") }
workflow q() -> Text { ask clerk("ana") -> x: Text { label: "x" }  return x }
test "x" { away ana  run w() as owner  expect result == "ben" }
test "y" {
  away ana cover ben
  run q() as owner
  answer x with provide "1" as clerk who ben
  expect result == "1"
}
"#,
    );
    let o = leash(&d, &["test", "."]);
    assert!(o.status.success(), "{}", said(&o));
}

/// `leash away` and `leash back`, of runs that nobody plays now.
#[test]
fn it_is_said_on_the_command_line() {
    let d = staffed("line", "");
    let run = |wf: &[&str], to: &str| {
        let mut all = vec!["run", "."];
        all.extend(wf);
        all.extend(["--as", "owner", "--who", "olga", "--journal", to]);
        said(&leash(&d, &all))
    };
    std::fs::create_dir_all(d.join("runs")).unwrap();
    run(&["check", "id=1"], "runs/a.jsonl");
    run(&["own", "id=2", "who=ana"], "runs/b.jsonl");
    run(&["put", "id=J1"], "runs/c.jsonl");
    let is = |args: &[&str], ok: bool, has: &str| {
        let o = leash(&d, args);
        let s = said(&o);
        assert!(o.status.success() == ok && s.contains(has), "{args:?}: {s}");
        s
    };
    let ana = ["--as", "clerk", "--who", "ana"];
    let with = |a: &[&'static str], b: &[&'static str]| -> Vec<&'static str> { [a, b].concat() };
    is(
        &with(&["answer", "runs/a.jsonl", "1.1", "claim"], &ana),
        true,
        "ana has 1.1 in hand",
    );
    is(
        &with(&["carried", ".", "jobs", "take", "J1"], &ana),
        true,
        "take done",
    );
    is(&["away", "."], true, "nobody is away");
    is(
        &["away", ".", "ana", "--until", "2020-01-05"],
        false,
        "is over",
    );
    is(
        &["away", ".", "ana", "--cover", "ana"],
        false,
        "for themselves",
    );
    is(&["away", ".", "anna"], false, "did you mean `ana`?");
    is(
        &["away", ".", "ana", "--as", "clerk", "--who", "cy"],
        false,
        "that is for ana, or max, whom ana answers to",
    );
    let s = is(
        &with(&["away", ".", "ana", "--for", "3d", "--cover", "ben"], &ana),
        true,
        "ana is away until",
    );
    for has in ["check/fine: to ben", "own/fine: to ben", "jobs J1: to ben"] {
        assert!(s.contains(has), "{has}: {s}");
    }
    is(&["away", "."], true, "ben stands in");
    let ben = ["--as", "clerk", "--who", "ben"];
    let pass = with(&["answer", "runs/a.jsonl", "1.1", "pass", "ana"], &ben);
    is(&pass, false, "ben stands in for them");
    is(&["back", ".", "ana"], true, "ana is back");
    is(&["back", ".", "ana"], true, "was not away");
    is(&pass, true, "passed on to ana");
}

/// The same of a server, whose runs go on.
#[test]
fn it_is_said_to_a_server() {
    let d = staffed("served", "");
    let s = serve(&d);
    let held = |who: &str, many: usize| -> Vec<String> {
        let l = s.list(&format!("as=clerk&who={who}"), many);
        let all = l["questions"].as_array().unwrap().iter();
        let mine = all.filter(|q| q["claimed"]["who"] == who);
        mine.map(|q| q["run"].as_str().unwrap().to_string())
            .collect()
    };
    let a = s.begin("check", json!({"id": "1"}), "owner", "olga");
    let b = s.begin("own", json!({"id": "2", "who": "ana"}), "owner", "olga");
    s.list("as=clerk&who=ana", 2);
    let to = |run: &str, answer: Value| s.post(&format!("/runs/{run}/answers"), answer);
    let (code, r) = to(
        &a,
        json!({"ask": "1.1", "answer": "claim", "as": "clerk", "who": "ana"}),
    );
    assert_eq!(code, 200, "{r}");
    let (code, r) = s.post("/worklist/away", json!({"name": "ana"}));
    assert!(code == 400 && r.to_string().contains("who says so"), "{r}");
    let (code, r) = s.post(
        "/worklist/away",
        json!({"name": "ana", "as": "clerk", "who": "ben"}),
    );
    assert!(
        code == 400 && r.to_string().contains("that is for ana"),
        "{r}"
    );
    let (code, r) = s.post(
        "/worklist/away",
        json!({"name": "ana", "for": "3d", "cover": "ben", "as": "manager", "who": "max"}),
    );
    assert_eq!(code, 200, "{r}");
    assert_eq!((n(&r, "moved"), n(&r, "left")), (2, 0), "{r}");
    let mut both = [a.clone(), b.clone()];
    both.sort();
    let mut now = held("ben", 2);
    now.sort();
    assert_eq!(now, both);
    // One put to them from now on, by a run that began meanwhile.
    let c = s.begin("own", json!({"id": "3", "who": "ana"}), "owner", "olga");
    s.list("as=clerk&who=ben", 3);
    assert!(held("ben", 3).contains(&c));
    let yes =
        json!({"ask": "1.1", "answer": "provide", "value": "yes", "as": "clerk", "who": "ben"});
    assert_eq!(to(&c, yes.clone()).0, 200);
    assert_eq!(s.output(&c), "yes by ben");
    let (_, r) = s.ask("GET", "/worklist/away", None);
    assert_eq!(r["away"][0]["cover"], "ben", "{r}");
    let (code, r) = s.post(
        "/worklist/back",
        json!({"name": "ana", "as": "clerk", "who": "ana"}),
    );
    assert!(code == 200 && r["was_away"] == true, "{r}");
    assert_eq!(to(&a, yes).0, 200);
    assert_eq!(s.output(&a), "yes by ben");
}
