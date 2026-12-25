//! What the readers of the fifteenth outside round found wrong: what two
//! branches of a run write in one note, whose a question is where a name is
//! somebody else's or nobody's, who may take it from another and stop its
//! clock, a run paused in its last question, and several runs in one test.

mod support_port;

use leash::Program;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_leash");

fn refused(src: &str, why: &str) {
    let said = match Program::parse(src) {
        Ok(_) => panic!("accepted:\n{src}"),
        Err(e) => e.join("\n"),
    };
    assert!(said.contains(why), "{said}\n--- does not say\n{why}");
}

fn accepted(src: &str) {
    if let Err(e) = Program::parse(src) {
        panic!("{}\n{src}", e.join("\n"));
    }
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

fn folder(name: &str, src: &str) -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!("leash-sixteenth-{}", std::process::id()))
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

/// The people of these programs.
const PEOPLE: &str = r#"[
  {"name": "ana", "role": "clerk"}, {"name": "bo", "role": "clerk"}, {"name": "cy", "role": "clerk"},
  {"name": "max", "role": "manager"}, {"name": "eng", "role": "engineer"}, {"name": "olga", "role": "owner"}
]"#;
const STAFF: &str = r#"use roles { owner, clerk, manager, engineer }
type Staff { name: Text, role: Text }
import "staff.json" as staff: List<Staff>
people: staff
"#;

fn folder_of(name: &str) -> PathBuf {
    std::env::temp_dir()
        .join(format!("leash-sixteenth-{}", std::process::id()))
        .join(name)
}

fn staffed(name: &str, src: &str) -> PathBuf {
    let d = folder(name, &format!("{STAFF}{src}"));
    std::fs::write(d.join("staff.json"), PEOPLE).unwrap();
    d
}

/// The tests of a program with people hold.
fn staff_pass(name: &str, src: &str) {
    let d = staffed(name, src);
    let o = leash(&d, &["test", "."]);
    assert!(o.status.success(), "{}", said(&o));
}

/// Two branches of one run are two writers: the second is told, and works it
/// out again.
#[test]
fn a_branch_does_not_write_over_what_another_wrote() {
    all_pass(
        r#"
use roles { owner }
notes sh { total: Int = 0 }
workflow lost() -> Int {
  parallel p { note sh.total = 5 } and q { wait 2s  note sh.total = sh.total + 1 }
  return sh.total
}
workflow again() -> Int {
  parallel p { note sh.total = 5 }
  and q { wait 2s  note sh.total += 1 }
  return sh.total
}
workflow each() -> Int {
  for i in range(1, 6) parallel 6 { note sh.total += i }
  return sh.total
}
test "not in silence" { run lost() as owner  later 2s  expect failed "another branch of this run wrote `total`" }
test "what is added is added" { run again() as owner  later 2s  expect result == 6 }
test "by many" { run each() as owner  expect result == 21 }
"#,
    );
}

/// What waited reads a note as it is by then, and not as it was when the run
/// began to wait.
#[test]
fn whoever_waited_reads_the_note_as_it_is() {
    all_pass(
        r#"
use roles { office }
notes bank { margin: Int = 90  n: Int = 0 }
workflow in_a_race() -> Text {
  race { wait 5d } or { wait until bank.margin < 85 }
  notify office "goes on at {bank.margin}"
  return "done"
}
workflow falls(to: Int) -> Int { note bank.margin = to  return to }
workflow mounted() -> Text {
  parallel up { wait 1h  run falls(to: 3) -> _n }
  and q { ask office -> a: Text { label: "Mount it?"  ensure bank.margin < 85 else "still {bank.margin}" } }
  return a
}
test "a race" {
  run in_a_race() as office
  run falls(to: 80) as office
  expect notified office "goes on at 80"
}
test "what an answer is held to" {
  run mounted() as office
  later 2h
  answer a with provide "now" as office
  expect result == "now"
}
"#,
    );
}

#[test]
fn whom_a_question_leaves_out_and_whom_it_does_not() {
    all_pass(
        r#"
use roles { cashier }
workflow w() -> Text {
  race { ask cashier -> first: Text { label: "First" } } or { wait 1d }
  ask cashier(not work(first).who) -> second: Text { label: "Second" }
  return work(second).who
}
workflow several(lines: List<Text>) -> Text {
  did = for l in lines {
    ask cashier -> part: Text { label: "Prepare one line"  show: l }
    yield work(part).who
  }
  ask cashier(not did) -> signed: Bool { label: "Countersign them all" }
  return work(signed).who
}
test "nobody answered the first: nobody is left out" {
  run w() as cashier
  later 1d
  answer second with provide "x" as cashier who pam
  expect result == "pam"
}
test "nobody did any" {
  run several(lines: []) as cashier
  answer signed with provide true as cashier who pam
  expect result == "pam"
}
test "whoever did one" {
  run several(lines: ["a"]) as cashier
  answer part with provide "x" as cashier who quin
  answer signed with provide true as cashier who quin refused "quin"
  answer signed with note "it is all there" as cashier who quin refused
  answer signed with note "it is all there" as cashier who pam
  answer signed with provide true as cashier who pam
  expect result == "pam"
}
"#,
    );
    refused(
        r#"
use roles { cashier }
workflow cheque(payee: Text) -> Text {
  ask cashier -> prepared: Text { label: "Prepare the cheque"  show: payee }
  ask cashier(not work(prepared).who) -> signed: Bool { label: "Countersign"  early: yes }
  return work(signed).who
}
"#,
        "early",
    );
}

/// The name of a role is not that of a person, and one of another role cannot
/// do what is asked of this one.
#[test]
fn a_question_goes_to_a_person_of_its_role() {
    staff_pass(
        "persons",
        r#"
workflow one(who: Text) -> Text {
  ask clerk(who) -> a: Text { label: "Assess it" }
  return work(a).who
}
workflow several(names: List<Text>) -> Text {
  ask clerk(names) -> a: Text { label: "Assess it" }
  return work(a).who
}
workflow furnace(id: Text) -> Text {
  access { run: [owner] }
  ask clerk -> x: Text { label: "Prepare the alloy"  show: id }
  return "{x} by {work(x).who}"
}
test "another role" { run one(who: "manager") as owner who olga  expect failed "manager" }
test "one of several" { run several(names: ["ana", "manager"]) as owner who olga  expect failed "manager" }
test "one of another role" { run one(who: "max") as owner who olga  expect failed "max" }
test "one of the role" {
  run one(who: "ana") as owner who olga
  answer a with provide "x" as clerk who bo refused "ana"
  answer a with provide "x" as clerk who ana
  expect result == "ana"
}
test "handed on" {
  run furnace(id: "F") as owner who olga
  answer x with claim as clerk who ana
  answer x with pass "eng" as clerk who ana refused "engineer"
  answer x with pass "clerk" as clerk who ana refused "release"
  answer x with pass "nemo" as clerk who ana refused
  answer x with pass "bo" as clerk who ana
  answer x with provide "ok" as clerk who bo
  expect result == "ok by bo"
}
test "helped by one of another role" {
  run furnace(id: "F") as owner who olga
  answer x with begin as clerk who ana
  answer x with note "gas is here" as engineer who eng refused
  answer x with share "eng" as clerk who ana
  answer x with note "gas is here" as engineer who eng
  answer x with draft "half" as engineer who eng
  answer x with provide "ok" as clerk who ana
  expect result == "ok by ana"
}
"#,
    );
    let d = staffed(
        "written",
        "workflow w() -> Text { ask clerk(\"manager\") -> a: Text { label: \"x\" }  return a }\n",
    );
    let o = leash(&d, &["check", "."]);
    assert!(
        !o.status.success() && said(&o).contains("manager"),
        "{}",
        said(&o)
    );
    // The next thing to do is somebody's.
    let o = leash(
        &folder_of("persons"),
        &["next", ".", "--as", "clerk", "--who", "nemo"],
    );
    assert!(
        !o.status.success() && said(&o).contains("nemo"),
        "{}",
        said(&o)
    );
}

/// `access { pass: … release: … suspend: … }`, of the workflow that asks or
/// of the one that plays it.
#[test]
fn who_takes_a_question_from_another_is_said_apart() {
    let rights = r#"
workflow main() -> Text {
  access { run: [owner]  pass: [holder, manager]  release: [manager]  suspend: [manager] }
  ask clerk -> x: Text { label: "x?"  timeout 2d then abort }
  return x
}
workflow outer() -> Text {
  access { run: [owner]  pass: [manager] }
  run inner() -> y
  return y
}
workflow inner() -> Text {
  ask clerk -> z: Text { label: "z?" }
  return z
}
test "whoever has it hands it on" {
  run main() as owner who olga
  answer x with begin as clerk who ana
  answer x with pass "bo" as clerk who cy refused
  answer x with pass "bo" as clerk who ana
  answer x with provide "ok" as clerk who bo
  expect result == "ok"
}
test "a manager takes it from them" {
  run main() as owner who olga
  answer x with begin as clerk who ana
  answer x with release as clerk who bo refused "manager"
  answer x with release as manager who max
  answer x with provide "ok" as clerk who bo
  expect result == "ok"
}
test "a manager stops its clock, for as long as they say" {
  run main() as owner who olga
  answer x with suspend as clerk who ana refused "manager"
  answer x with suspend as manager who max
  later 9d
  answer x with resume as clerk who ana refused
  answer x with resume as manager who max
  answer x with provide "ok" as clerk who bo
  expect result == "ok"
}
test "the rule of the workflow that plays it" {
  run outer() as owner who olga
  answer z with claim as clerk who ana
  answer z with pass "bo" as clerk who ana refused "manager"
  answer z with pass "bo" as manager who max
  answer z with provide "ok" as clerk who bo
  expect result == "ok"
}
"#;
    staff_pass("rights", rights);
    refused(
        "use roles { owner }\nworkflow w() -> Text { access { run: [owner]  release: [holder] }  ask owner -> x: Text { label: \"x\" }  return x }",
        "holder",
    );
    refused(
        "use roles { owner }\nworkflow w() -> Text { access { run: [owner]  run: [owner] }  return \"x\" }",
        "twice",
    );
}

#[test]
fn time_stands_still_for_as_long_as_it_may() {
    all_pass(
        r#"
use roles { clerk }
workflow w() -> Text {
  ask clerk -> x: Text { label: "x?"  suspend up to 2d  timeout 3d then abort }
  return x
}
test "and no longer" {
  run w() as clerk
  answer x with claim as clerk who ana
  answer x with suspend as clerk who ana
  later 2d
  answer x with suspend as clerk who ana refused "2d"
  later 1d
  answer x with provide "ok" as clerk who ana
  expect result == "ok"
}
test "then its time is up" {
  run w() as clerk
  answer x with claim as clerk who ana
  answer x with suspend as clerk who ana
  later 6d
  expect failed
}
"#,
    );
}

#[test]
fn several_runs_of_a_test_are_several() {
    all_pass(
        r#"
use roles { office, clerk }
notes log_ { all: List<Text> = [] }
workflow order(id: Text) -> Text {
  on cancel { notify office "put back {id}" }
  ask clerk -> x: Text { label: "Pack"  show: id }
  return x
}
workflow stop_all() -> Text {
  cancel every order "recalled" -> n
  return "{n} stopped"
}
workflow named() -> Text {
  let me = run_id()
  let id = uuid()
  note log_.all += [me, id]
  return me
}
workflow count() -> Int { return log_.all.unique.len }
test "both are stopped, and put right" {
  run order(id: "a") as office
  run order(id: "b") as office
  run stop_all() as office
  expect result == "2 stopped"
  expect notified office "put back a"
  expect notified office "put back b"
}
test "each has a name of its own" {
  run named() as office
  run named() as office
  run count() as office
  expect result == 4
}
"#,
    );
}

#[test]
fn a_run_shows_one_thing() {
    let two = |inner: &str| {
        format!(
            r#"
use roles {{ owner }}
workflow deep(items: List<Int>) -> Int {{ shows {inner}  show {}  return items.sum }}
workflow mid() -> Int {{ run deep([1, 2]) -> n  return n }}
workflow main() -> Int {{ shows Text  show "main"  run mid() -> n  return n }}
"#,
            if inner == "Text" { "\"deep\"" } else { "3" }
        )
    };
    accepted(&two("Text"));
    refused(&two("Int"), "a run shows one thing");
}

/// Under a server: a run paused in its last question goes on when it is let,
/// whoever does it is of the role they say, and the worklist says what may be
/// answered early.
#[test]
fn a_paused_run_ends_once_it_goes_on() {
    let d = staffed(
        "paused",
        r#"
workflow main() -> Text {
  access { run: [owner]  decide: [clerk] }
  ask clerk -> x: Text { label: "x?" }
  ask clerk -> y: Text { label: "y?"  early: yes }
  return "{x}{y}"
}
"#,
    );
    let srv = serve(&d);
    let run = srv.begin("main", json!({}), "owner", "olga");
    let list = srv.list("as=clerk&who=ana", 2);
    let of = |label: &str| {
        let all = list["questions"].as_array().unwrap().iter();
        let q = all.clone().find(|q| q["message"] == label).unwrap();
        q.clone()
    };
    assert_eq!(of("y?")["early"], true, "{list}");
    assert_ne!(of("x?")["early"], true, "{list}");
    let does = |what: &str, role: &str, who: &str| {
        srv.post(
            &format!("/runs/{run}/{what}"),
            json!({"as": role, "who": who}),
        )
    };
    for what in ["pause", "resume", "cancel", "fork", "tell"] {
        let (code, r) = does(what, "owner", "ana");
        assert_eq!(code, 403, "{what}: {r}");
        assert!(r["error"].as_str().unwrap().contains("ana"), "{r}");
    }
    assert_eq!(does("pause", "owner", "olga").0, 200);
    for (label, value) in [("x?", "a"), ("y?", "b")] {
        let b = json!({"ask": of(label)["ask"], "answer": "provide", "value": value, "as": "clerk", "who": "ana"});
        let (code, r) = srv.post(&format!("/runs/{run}/answers"), b);
        assert_eq!(code, 200, "{r}");
    }
    std::thread::sleep(Duration::from_millis(700));
    let (_, s) = srv.ask("GET", &format!("/runs/{run}?as=owner"), None);
    assert!(s["output"].is_null() && s["state"] == "paused", "{s}");
    assert_eq!(does("resume", "owner", "olga").0, 200);
    assert_eq!(srv.output(&run), "ab");
}
