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

/// A workflow takes the locks it needs, whoever begins it: played by a run
/// that holds them, it goes straight on.
#[test]
fn a_lock_held_around_a_workflow_is_had_in_it() {
    let program = |body: &str| {
        format!(
            r#"
use roles {{ owner }}
type Client {{ number: Text, details: Text }}
memory clients: Client by number
lock first_
lock client(number: Text) guards clients
workflow prepare(number: Text) -> Text {{
  r = hold client(number) shared {{ recall clients(number) -> c  yield c?.details ?? "none" }}
  return r
}}
workflow change(number: Text) -> Text {{
  hold client(number) {{ recall clients(number) -> c  remember clients(number) {{ details: "{{c?.details ?? ""}}y" }}  wait 1h }}
  return "changed"
}}
workflow both(number: Text) -> Text {{ parallel a {{ run change(number) -> _a }} and b {{ wait 1h }}  return "" }}
workflow early(number: Text) -> Text {{ hold first_ {{ run change(number) -> _a }}  return "" }}
{body}
"#
        )
    };
    all_pass(&program(
        r#"
workflow allocate(number: Text) -> Text {
  doc = hold client(number) {
    remember clients(number) { details: "x" }
    run change(number) -> _c
    parallel a { run prepare(number) -> d } and b { run prepare(number) -> e }
    yield "{d} {e}"
  }
  run prepare(number) -> after
  return "{doc} {after}"
}
workflow of_another(a: Text, b: Text) -> Text {
  hold client(a) { run change(b) -> _d }
  return "x"
}
test "it goes straight on" { run allocate(number: "7") as owner  later 1h  expect result == "xy xy xy" }
test "by itself it waits for its turn" {
  given client("7") held for 5m
  run change(number: "7") as owner
  later 2h
  expect result == "changed"
}
test "nobody else has it before it ends" {
  run allocate(number: "7") as owner
  run prepare(number: "7") as owner
  later 1h
  expect result == "xy"
}
test "the same key" { run of_another(a: "7", b: "7") as owner  later 1h  expect result == "x" }
test "another key" { run of_another(a: "7", b: "8") as owner  expect failed "while this run holds `client(\"7\")`" }
"#,
    ));
    for (hold, why) in [
        (
            "hold client(n) shared { run change(n) -> _a }",
            "leave `shared` out",
        ),
        (
            "hold client(n) { parallel a { run change(n) -> _a } and b { run change(n) -> _b } }",
            "nothing would keep them apart",
        ),
        (
            "hold client(n) { run both(n) -> _a }",
            "nothing would keep them apart",
        ),
        (
            "hold client(one of [n]) -> w { run change(w) -> _a }",
            "one of a list",
        ),
        (
            "hold client(n) { run early(n) -> _a }",
            "`first_` is declared before",
        ),
        (
            "hold client(n) { hold client(n) { say \"x\" } }",
            "wait for itself",
        ),
    ] {
        refused(
            &program(&format!(
                "workflow w(n: Text) -> Text {{ {hold}  return \"\" }}"
            )),
            why,
        );
    }
}

const LOANS: &str = r#"
use roles { owner }
type Loan { id: Text, margin: Int }
memory loans: Loan by id
workflow w(id: Text) -> Text {
  wait until (loans(id)?.margin ?? 100) < 85 timeout 3d
  recall loans(id) -> l
  notify owner "it is {l?.margin ?? 0}"
  return "margin {l?.margin ?? 0}"
}
workflow set_(id: Text, m: Int) -> Int { remember loans(id) { margin: m }  return m }
"#;

/// `wait until loans(id)…`: a run goes on when what is remembered of a
/// subject is as it says, whoever wrote it.
#[test]
fn a_run_waits_for_what_is_remembered() {
    all_pass(&format!(
        r#"{LOANS}
workflow written(id: Text) -> Text {{
  wait until loans(id) != none && loans(id).margin < 85 timeout 3d -> held
  return "{{held}}"
}}
workflow many(ids: List<Text>) -> Int {{
  ns = for i in ids parallel 5 {{ wait until (loans(i)?.margin ?? 100) < 85 timeout 3d  yield i }}
  return ns.len
}}
test "it falls" {{
  run w(id: "A") as owner
  run set_(id: "B", m: 3) as owner
  run set_(id: "A", m: 90) as owner
  run set_(id: "A", m: 80) as owner
  expect notified owner "it is 80"
}}
test "it does not" {{ run w(id: "A") as owner  expect waiting }}
test "it was so already" {{ given loans("A") = {{ margin: 80 }}  run w(id: "A") as owner  expect result == "margin 80" }}
test "not in time" {{ given loans("A") = {{ margin: 90 }}  run written(id: "A") as owner  later 3d  expect result == "false" }}
test "each of several" {{ given loans("A") = {{ margin: 80 }}  given loans("B") = {{ margin: 80 }}  run many(ids: ["A", "B"]) as owner  expect result == 2 }}
"#
    ));
    let one = |step: &str| {
        format!("use roles {{ owner }}\ntype Loan {{ id: Text, margin: Int }}\nmemory loans: Loan by id\nworkflow w() -> Text {{\n  {step}\n  return \"x\"\n}}\n")
    };
    for (step, why) in [
        (
            "when loans(\"A\").margin < 85 as owner",
            "`on change loans as owner`",
        ),
        (
            "when loans.margin < 85 as owner",
            "`on change loans as owner`",
        ),
        (
            "wait until loans(\"A\").margin < 85 timeout 3d",
            "which may be none",
        ),
        (
            "wait until loans(3 == 3) != none timeout 3d",
            "a text or a number",
        ),
        (
            "wait until [\"A\"].all(x => loans(x) != none) timeout 3d",
            "one of a list",
        ),
        ("wait until 3 > 4 timeout 3d", "a record of a memory"),
    ] {
        refused(&one(step), why);
    }
}

#[test]
fn a_server_goes_on_with_it_once_it_is_written() {
    let d = folder("remembered", LOANS);
    let srv = serve(&d);
    let run = srv.begin("w", json!({"id": "A"}), "owner", "olga");
    srv.begin("set_", json!({"id": "A", "m": 90}), "owner", "olga");
    let (mut s, began) = (Value::Null, std::time::Instant::now());
    while s["state"] != "waiting" && began.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(100));
        s = srv.ask("GET", &format!("/runs/{run}?as=owner"), None).1;
    }
    assert_eq!(s["state"], "waiting", "{s}");
    assert_eq!(
        s["waits_until"][0]["reads"]["subjects"],
        json!([["loans", "A"]]),
        "{s}"
    );
    srv.begin("set_", json!({"id": "A", "m": 80}), "owner", "olga");
    assert_eq!(srv.output(&run), "margin 80");
}

/// `ask clerk, manager -> x`: put to several roles from the start, and one
/// answer, whoever of them gives it, is the answer.
#[test]
fn a_question_for_several_roles() {
    all_pass(
        r#"
use roles { owner, clerk, manager, director }
workflow w(who: Text, amount: Int) -> Text {
  ask clerk(who), manager -> fine: Approval { label: "Pay?"  show: amount  else director after 4h }
  return "by {work(fine).role} {work(fine).who}"
}
workflow parted() -> Text {
  ask clerk(not starter), manager(not starter) -> fine: Approval { label: "Pay?" }
  return "by {work(fine).who}"
}
workflow both(a: Text, b: Text) -> Text {
  ask clerk(a), manager(b) -> fine: Approval { label: "Pay?" }
  return "by {work(fine).who}"
}
test "the clerk named" { run w(who: "ana", amount: 3) as owner  answer fine with approve as clerk who ana  expect result == "by clerk ana" }
test "any manager" { run w(who: "ana", amount: 3) as owner  answer fine with approve as manager who mia  expect result == "by manager mia" }
test "no other clerk" { run w(who: "ana", amount: 3) as owner  answer fine with approve as clerk who bo refused "this question is for ana" }
test "no other role" { run w(who: "ana", amount: 3) as owner  answer fine with approve as director who dee refused "clerk" }
test "that one later" { run w(who: "ana", amount: 3) as owner  later 5h  answer fine with approve as director who dee  expect result == "by director dee" }
test "who said no" { run w(who: "ana", amount: 3) as owner  answer fine with reject as manager who mia  expect failed "rejected by manager" }
test "never whoever began it" { run parted() as clerk who ana  answer fine with approve as manager who ana refused "began this run" }
test "but another" { run parted() as clerk who ana  answer fine with approve as manager who mia  expect result == "by mia" }
test "each has its own" { run both(a: "ana", b: "mia") as owner  answer fine with approve as clerk who bo refused "for ana, mia" }
"#,
    );
    let one = |ask: &str| {
        format!("use roles {{ owner, clerk, manager }}\nworkflow w() -> Text {{\n  ask {ask} -> x: Text {{ label: \"x\" }}\n  return x\n}}\n")
    };
    refused(&one("clerk, clerk(\"ana\")"), "`clerk` is asked twice here");
    refused(&one("clerk, manger"), "manger");
    refused(
        &one("clerk, manager").replace("\"x\" }", "\"x\"  else manager after 4h }"),
        "the backup is another role than the one asked first",
    );
}

/// With `people: staff`, a question none of them can answer is not left open
/// for ever: the check says so where it can be known, and the step fails.
#[test]
fn a_question_nobody_can_answer_is_not_put() {
    staff_pass(
        "nobody",
        r#"
workflow w(who: List<Text>) -> Text {
  on fail { notify owner "nobody: {failure_reason}" }
  ask manager(not who, not starter) -> fine: Approval { label: "Pay?" }
  return "ok"
}
workflow later_on() -> Text {
  ask manager(not starter) -> fine: Approval { label: "Pay?"  else clerk after 1h }
  return "ok"
}
test "one is left" { run w(who: []) as owner  expect waiting }
test "none is" { run w(who: ["max"]) as owner  expect failed "nobody can answer it"  expect notified owner "nobody can answer it" }
test "it goes to another in time" { run later_on() as manager who max  expect waiting }
"#,
    );
    let d = staffed(
        "nobody-of-it",
        "workflow w() -> Text {\n  ask manager -> x: Text { label: \"x\" }\n  return x\n}\n",
    );
    let few = PEOPLE.replace("\"manager\"", "\"clerk\"");
    std::fs::write(d.join("staff.json"), few).unwrap();
    let out = leash(&d, &["check", "."]);
    let text = said(&out);
    assert!(
        text.contains(
            "`ask manager`: nobody can answer it: no one of the program's people is a `manager`"
        ),
        "{text}"
    );
}

/// One mistake is said once.
#[test]
fn a_mistake_is_not_said_again_of_what_follows_it() {
    let count = |src: &str| {
        let d = folder("once", src);
        let text = said(&leash(&d, &["check", "."]));
        let n = text.lines().last().unwrap_or("").to_string();
        assert!(n.starts_with("1 error(s)"), "{text}");
        text
    };
    let text = count("use roles { owner }\nworkflow w() -> Text {\n  parallel a after b { say \"a\" }\n  and b after a { say \"b\" }\n  and c after b { say \"c\" }\n  return \"end\"\n}\n");
    assert!(
        text.contains("no branch above this one is named `b`"),
        "{text}"
    );
    let text = count("use roles { owner }\nworkflow w() -> Text {\n  parallel a { ask owner -> x: Text { label: \"x\" } }\n  and b { wait 48h  if work(x).at != none { say \"b\" } }\n  return \"end\"\n}\n");
    assert!(
        text.contains("`work(x)` is what was done for `x`"),
        "{text}"
    );
}

/// `person: clerk(handler)` is of the whole case: of what the workflow plays
/// by `run` too, however deep, where that says nothing itself.
#[test]
fn one_person_for_a_whole_case() {
    all_pass(
        r#"
use roles { owner, clerk, manager }
workflow case(handler: Text) -> Text {
  person: clerk(handler)
  run papers() -> a
  workflow here() -> b: Text {
    ask clerk -> said: Text { label: "b" }
    return said
  }
  run another() -> c
  run anyone() -> d
  run other_role() -> e
  return "{a} {b} {c} {d} {e}"
}
workflow papers() -> Text { run deeper() -> x  return x }
workflow deeper() -> Text { ask clerk -> x: Text { label: "x" }  return "{x} by {work(x).who}" }
workflow another() -> Text { person: clerk("bo")  run deeper() -> x  return x }
workflow anyone() -> Text { ask clerk("clerk") -> y: Text { label: "y" }  return "{y} by {work(y).who}" }
workflow other_role() -> Text { ask manager -> z: Text { label: "z" }  return z }
test "the whole of it" {
  run case(handler: "ana") as owner
  answer x with provide "0" as clerk who bo refused "this question is for ana"
  answer x with provide "1" as clerk who ana
  answer said with provide "2" as clerk who bo refused "this question is for ana"
  answer said with provide "2" as clerk who ana
  answer x with provide "3" as clerk who ana refused "this question is for bo"
  answer x with provide "3" as clerk who bo
  answer y with provide "4" as clerk who cy
  answer z with provide "5" as manager
  expect result == "1 by ana 2 3 by bo 4 by cy 5"
}
"#,
    );
    let one = |settings: &str, steps: &str| {
        format!("use roles {{ owner, clerk }}\nworkflow w(h: Text untrusted, n: Int) -> Text {{\n  {settings}\n  {steps}\n  return \"x\"\n}}\nworkflow asks() -> Text {{ ask clerk -> x: Text {{ label: \"x\" }}  return x }}\nworkflow none_() -> Text {{ return \"x\" }}\n")
    };
    refused(
        &one("person: clerk(h)", "run asks() -> a"),
        "named by untrusted text",
    );
    refused(
        &one("person: clerk(n)", "run asks() -> a"),
        "who is asked is a name",
    );
    refused(&one("person: clerk(nobody)", "run asks() -> a"), "nobody");
    refused(
        &one(
            "person: clerk(\"ana\")  person: clerk(\"bo\")",
            "run asks() -> a",
        ),
        "is said twice",
    );
    refused(
        &one("person: clerk(\"ana\")", "let who = \"ana\"\n  workflow t(z: Text = who) -> Text {\n    person: clerk(z)\n    workflow u(z: Text = who) -> Text { ask clerk -> a: Text { label: \"a\" }  return a }\n    return \"x\"\n  }"),
        "this one has an input of that name",
    );
    // Nothing is asked of a clerk there.
    accepted(&one("person: clerk(h)", "run none_() -> a"));
}

/// `ensure` with its reason, as other languages write it.
#[test]
fn an_ensure_says_how_its_reason_is_written() {
    let of = |ensure: &str| {
        format!("use roles {{ owner }}\nmain(paid: Bool = true) -> Int {{\n  {ensure}\n  return 1\n}}\n")
    };
    accepted(&of("ensure paid else \"not paid\""));
    for wrong in [
        "ensure paid \"not paid\"",
        "ensure paid, \"not paid\"",
        "ensure paid else fail \"not paid\"",
    ] {
        refused(
            &of(wrong),
            "`ensure` says why with `else`, and a text: `ensure <condition> else \"why it does not do\"`",
        );
    }
}

/// Words for what the readers wrote and could not see was wrong.
#[test]
fn what_is_meant_is_said_where_it_was_written() {
    refused(
        r#"use roles { clerk }
api tank { url: "https://tank.example"  tool volume() -> Int get "/v" "how full it is" }
workflow fill() -> Int {
  ask clerk -> n: Int { label: "How much?"  ensure check tank.volume() -> v: v > n else "too much" }
  return n
}
"#,
        "a check calls a tool by its own name: `check volume(...)`",
    );
    let list = |import: &str, people: &str| {
        let d = folder(
            "typed",
            &format!(
                "use roles {{ clerk, manager, engineer, owner }}\ntype Staff {{ name: Text, role: Text }}\n{import}\n{people}\nworkflow w() -> Text {{ return \"x\" }}\n"
            ),
        );
        std::fs::write(d.join("staff.json"), PEOPLE).unwrap();
        said(&leash(&d, &["check", "."]))
    };
    let typed = "import \"staff.json\" as staff: List<Staff>";
    for people in ["people: staff", "people: staff()"] {
        let text = list("import \"staff.json\" as staff", people);
        assert!(text.contains(typed), "{people}: {text}");
    }
    let text = list(typed, "people: staff");
    assert!(text.starts_with("ok"), "{text}");
}

/// `refused` is of who may not answer. An answer an `ensure` does not hold
/// for was taken from somebody who may.
#[test]
fn an_answer_that_is_asked_for_again_was_not_refused() {
    let src = r#"use roles { clerk }
workflow fill() -> Int {
  ask clerk -> n: Int { label: "How much?"  ensure n < 10 else "too much" }
  return n
}
test "again" {
  run fill() as clerk
  answer n with provide 20 as clerk refused
  answer n with provide 5 as clerk
  expect result == 5
}
"#;
    let p = Program::parse(src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let said = p.test()[0].failures.join("\n");
    assert!(said.contains("the next `answer` line gives it"), "{said}");
    all_pass(&src.replace(" as clerk refused", " as clerk"));
}

/// The same condition in a task's `require … else wait`, and over a memory
/// that another file of the program declares.
#[test]
fn a_task_waits_for_what_is_remembered_elsewhere() {
    let d = folder(
        "elsewhere",
        r#"use roles { owner }
agent w { provider: http  url: "http://agent.invalid"  on fail { notify owner "x" } }
workflow plain(id: Text) -> Text {
  wait until (bank::loans(id)?.margin ?? 100) < 85 timeout 3d
  recall loans(id) -> l
  notify owner "it is {l?.margin ?? 0}"
  return "low"
}
workflow told(id: Text) -> Text {
  task write -> note: Text {
    require (bank::loans(id)?.margin ?? 100) < 85 else wait timeout 3d
    by: w
    goal: "Tell {id}"
    ensure note.len > 0 else "empty"
  }
  notify owner "{note}"
  return note
}
test "a wait" { run plain(id: "A") as owner  run bank::loans::set_(id: "A", m: 80) as owner  expect notified owner "it is 80" }
test "a task" { run told(id: "A") as owner  expect waiting }
test "a task goes on" {
  run told(id: "A") as owner
  task write returns "sold"
  run bank::loans::set_(id: "A", m: 80) as owner
  expect notified owner "sold"
}
"#,
    );
    std::fs::create_dir_all(d.join("bank")).unwrap();
    std::fs::write(
        d.join("bank/loans.leash"),
        "public type Loan { id: Text, margin: Int }\nmemory loans: Loan by id\npublic workflow set_(id: Text, m: Int) -> Int { remember loans(id) { margin: m }  return m }\n",
    )
    .unwrap();
    let o = leash(&d, &["test", "."]);
    assert!(o.status.success(), "{}", said(&o));
}

/// `notes claim per run`: every run of a server has its own, also when it is
/// played on after an answer.
#[test]
fn a_server_keeps_the_notes_of_each_run_apart() {
    let d = folder(
        "apart",
        r#"use roles { owner, clerk }
notes claim per run { found: List<Text> = [] }
workflow look(part: Text) -> Text {
  ask clerk -> seen: Text { label: "What of it?"  show: part }
  note claim.found += "{part}: {seen}"
  return seen
}
workflow handle(parts: List<Text>) -> Text {
  for p in parts { run look(p) -> seen }
  return claim.found.join(", ")
}
"#,
    );
    let srv = serve(&d);
    let runs: Vec<String> = ["a", "b"]
        .map(|x| {
            let parts = json!({"parts": [format!("{x}1"), format!("{x}2")]});
            srv.begin("handle", parts, "owner", "olga")
        })
        .to_vec();
    for _ in 0..2 {
        for q in srv.list("as=clerk&who=ana", 2)["questions"]
            .as_array()
            .unwrap()
        {
            let (run, id) = (q["run"].as_str().unwrap(), q["ask"].as_str().unwrap());
            let (code, r) = srv.post(
                &format!("/runs/{run}/answers"),
                json!({"ask": id, "answer": "provide", "value": "fine", "as": "clerk", "who": "ana"}),
            );
            assert!(code < 300, "{code} {r}");
        }
        std::thread::sleep(Duration::from_millis(700));
    }
    assert_eq!(srv.output(&runs[0]), "a1: fine, a2: fine");
    assert_eq!(srv.output(&runs[1]), "b1: fine, b2: fine");
}
