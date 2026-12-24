//! What the thirteenth outside check found: readers who had never seen Leash
//! rated it by the published criteria of the workflow patterns, and met this
//! on the way. Each is played as it was met. The work of people (questions,
//! items of a queue) is what they missed most.

mod support_port;

use leash::Program;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_leash");

fn refused(src: &str, why: &str) {
    let said = match Program::parse(src) {
        Ok(_) => panic!("accepted:\n{src}"),
        Err(e) => e.join("\n"),
    };
    assert!(said.contains(why), "{said}\n--- does not say\n{why}");
}

/// What `leash test` says went wrong with each test of a program.
fn failing(src: &str) -> Vec<String> {
    let p = Program::parse(src).unwrap_or_else(|e| panic!("{}\n{src}", e.join("\n")));
    let all = p.test();
    assert!(!all.is_empty());
    all.iter().map(|r| r.failures.join("\n")).collect()
}

fn all_pass(src: &str) {
    let failed = failing(src);
    assert!(failed.iter().all(String::is_empty), "{failed:#?}");
}

/// The tests pass, but for these, which fail with those words in them.
fn passes_but(src: &str, but: &[(usize, &str)]) {
    for (i, said) in failing(src).iter().enumerate() {
        match but.iter().find(|(n, _)| *n == i) {
            Some((_, why)) => assert!(said.contains(why), "test {i}: {said:?}"),
            None => assert!(said.is_empty(), "test {i}: {said}"),
        }
    }
}

fn folder(name: &str, src: &str) -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!("leash-thirteenth-{}", std::process::id()))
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

fn events(at: &Path, kind: &str) -> Vec<Value> {
    let text = std::fs::read_to_string(at).unwrap_or_default();
    let all = text.lines().filter_map(|l| serde_json::from_str(l).ok());
    all.filter(|e: &Value| e["kind"] == kind).collect()
}

struct Service {
    url: String,
    got: Arc<Mutex<Vec<(String, String)>>>,
}

/// A service that answers each connection on a thread of its own. `says` is
/// given the path and the body, and what it answers may take its time.
fn service(says: impl Fn(&str, &str) -> String + Send + Sync + 'static) -> Service {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let got = Arc::new(Mutex::new(vec![]));
    let (seen, says) = (got.clone(), Arc::new(says));
    std::thread::spawn(move || {
        for conn in listener.incoming() {
            let mut conn = conn.unwrap();
            let (seen, says) = (seen.clone(), says.clone());
            std::thread::spawn(move || {
                let mut r = BufReader::new(conn.try_clone().unwrap());
                let mut head = String::new();
                while r.read_line(&mut head).unwrap_or(0) > 2 {}
                let len = head.lines().find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    (k.eq_ignore_ascii_case("content-length")).then(|| v.trim().parse().ok())?
                });
                let mut body = vec![0; len.unwrap_or(0)];
                let _ = r.read_exact(&mut body);
                let body = String::from_utf8_lossy(&body).to_string();
                let path = head.split(' ').nth(1).unwrap_or("").to_string();
                let text = says(&path, &body);
                seen.lock().unwrap().push((path, body));
                let _ = write!(
                    conn,
                    "HTTP/1.1 200 X\r\ncontent-type: application/json\r\nconnection: close\r\n\r\n{text}"
                );
            });
        }
    });
    Service { url, got }
}

struct Served(Child, String, PathBuf);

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
    Served(child, format!("http://127.0.0.1:{port}"), dir.to_path_buf())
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

    fn journal(&self, run: &str) -> PathBuf {
        self.2.join("runs").join(format!("{run}.jsonl"))
    }

    /// The events of a kind in a run, once there are so many of them.
    fn until(&self, run: &str, kind: &str, many: usize) -> Vec<Value> {
        let from = Instant::now();
        loop {
            let all = events(&self.journal(run), kind);
            if all.len() >= many {
                return all;
            }
            assert!(
                from.elapsed() < Duration::from_secs(40),
                "no {many} `{kind}` in {}",
                std::fs::read_to_string(self.journal(run)).unwrap_or_default()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn output(&self, run: &str) -> Value {
        self.until(run, "run.done", 1)[0]["data"]["output"].clone()
    }
}

// ---- workflows nested in place ----

/// What a workflow requires is looked at wherever it is written.
#[test]
fn what_a_workflow_nested_in_place_requires_is_looked_at() {
    all_pass(
        r#"
use roles { owner }
workflow outer(tape: Text?) -> Text {
  workflow backup -> r: Text {
    require tape != none else "a tape is loaded"
    let r = "backed up to {tape ?? "nothing"}"
  }
  return r
}
workflow counted(n: Int) -> Int {
  workflow launch(countdown: Int = n) -> r: Int {
    require countdown == 2 else "countdown is 2, not {countdown}"
    let r = countdown
  }
  return r
}
test "unmet" { run outer(tape: none) as owner  expect failed "a tape is loaded" }
test "met" { run outer(tape: "T1") as owner  expect result == "backed up to T1" }
test "of its own input" { run counted(n: 5) as owner  expect failed "countdown is 2, not 5" }
"#,
    );
    refused(
        r#"
use roles { owner }
type J { id: Text }
queue jobs: J by id
workflow outer() -> Text {
  workflow inner -> r: Text {
    on ready jobs as owner
    let r = "x"
  }
  return r
}
"#,
        "on ready",
    );
}

// ---- side by side ----

const BESIDE: &str = r#"
use roles { owner, clerk }
type Ended { run: Text, what: Text }
signal ended: Ended
api world {
  url: "@"
  timeout: 60s
  tool acts(what: Text, secs: Int) -> Text post "/acts" "Does something for so long."
}
main() -> Text {
  parallel {
    ask clerk -> a: Text { label: "Say something" }
    call acts(what: "after", secs: 0) -> x: Text
  } and {
    call acts(what: "long", secs: 6) -> b: Text
  }
  return a
}
workflow triage() -> Text {
  let me = run_id()
  parallel {
    call acts(what: "breathing", secs: 0) -> a: Text
    emit ended(Ended { run: me, what: "breathing" })
  } and {
    call acts(what: "long", secs: 6) -> b: Text
  } and {
    wait for signal ended where e.run == me timeout 30d -> e
    call acts(what: "triage", secs: 0) -> c: Text
  }
  return c
}
"#;

/// A branch that was answered, or that heard its signal, goes on at once: it
/// does not wait for the one beside it, which is busy.
#[test]
fn a_branch_goes_on_while_the_one_beside_it_is_busy() {
    let s = service(|_, body| {
        let v: Value = serde_json::from_str(body).unwrap();
        std::thread::sleep(Duration::from_secs(v["secs"].as_u64().unwrap()));
        "\"ok\"".into()
    });
    let dir = folder("beside", &BESIDE.replace('@', &s.url));
    let srv = serve(&dir);
    let run = srv.begin("main", json!({}), "owner", "ola");
    srv.until(&run, "ask.waiting", 1);
    let (code, r) = srv.post(
        &format!("/runs/{run}/answers"),
        json!({"ask": "1.1", "answer": "provide", "value": "yes", "as": "clerk"}),
    );
    assert_eq!(code, 200, "{r}");
    let heard = srv.begin("triage", json!({}), "owner", "ola");
    for run in [run, heard] {
        srv.until(&run, "run.done", 1);
        let order: Vec<String> = events(&srv.journal(&run), "tool.returned")
            .iter()
            .map(|e| e["addr"].as_str().unwrap().to_string())
            .collect();
        let calls = events(&srv.journal(&run), "tool.called");
        let long = (calls.iter())
            .find(|e| e["data"]["args"]["what"] == "long")
            .unwrap();
        assert_eq!(
            order.last().map(String::as_str),
            long["addr"].as_str(),
            "the long call ended last: {order:?}"
        );
    }
}

/// A question that was withdrawn is not waiting: another way came in first.
#[test]
fn a_question_that_was_withdrawn_is_not_waiting() {
    let src = r#"
use roles { owner, clerk, clerk_b }
main() -> Text {
  how = race {
    ask clerk -> a: Text { label: "First" }
    yield a
  } or {
    ask clerk_b -> b: Text { label: "Second" }
    yield b
  }
  return how
}
"#;
    let dir = folder("withdrawn", src);
    let on = ["--journal", "r.jsonl", "--as", "owner"];
    leash(&dir, &[&["run", "main.leash"], &on[..]].concat());
    // The two ways ask in no order.
    let asked = events(&dir.join("r.jsonl"), "ask.waiting");
    let first = asked.iter().find(|e| e["data"]["roles"][0] == "clerk");
    let id = first.unwrap()["data"]["id"].clone();
    let yes = ["provide", "--value", "\"x\"", "--as", "clerk"];
    let o = leash(
        &dir,
        &[&["answer", "r.jsonl", id.as_str().unwrap()], &yes[..]].concat(),
    );
    assert!(o.status.success(), "{}", said(&o));
    let o = leash(&dir, &[&["run", "main.leash"], &on[..]].concat());
    assert!(o.status.success(), "{}", said(&o));
    let status = said(&leash(&dir, &["status", "r.jsonl"]));
    assert!(status.contains("cancelled"), "{status}");
    assert!(!status.contains("waiting"), "{status}");
}

/// Answers to questions that are open at once are given in the order written.
#[test]
fn rival_answers_are_given_in_the_order_written() {
    all_pass(
        r#"
use roles { owner, clerk, student }
main(course: Text = "C") -> Text {
  race {
    ask clerk -> stop: Text { label: "Close the enrolment"  show: course }
  } or {
    repeat until 1 == 2 {
      ask student -> name: Text { label: "Enrol"  show: course }
      say "enrolled {name}"
    }
  }
  return "closed"
}
test "two enrol, then it is closed" {
  run main() as owner
  answer name with provide "Ana"
  answer name with provide "Bo"
  answer stop with provide "now"
  expect done
  expect event said 2 times
}
test "closed at once" {
  run main() as owner
  answer stop with provide "now"
  expect done
}
test "nobody closes" {
  run main() as owner
  answer name with provide "Ana"
  expect waiting
  expect event said 1 times
}
"#,
    );
}

/// A call that lost its race, in a test as in a run: one that reads was given
/// up, one that acts is waited for.
#[test]
fn a_call_that_lost_its_race_ends_in_a_test_as_it_does_in_a_run() {
    let src = r#"
use roles { owner }
api world {
  url: "http://127.0.0.1:9"
  tool reads(what: Text) -> Text get "/reads" reads "Looks."
  tool acts(what: Text) -> Text post "/acts" "Does something."
}
main() -> Text {
  how = race { call reads(what: "a page") -> page: Text  yield page } or { wait 3s  yield "too slow" }
  return how
}
workflow both() -> Text {
  who = race { call acts(what: "north") -> a: Text  yield "north" } or { call acts(what: "south") -> b: Text  yield "south" }
  call acts(what: "review {who}") -> c: Text
  return who
}
test "given up" {
  run main() as owner
  tool reads takes 20s returns "the page"
  later 3s
  expect result == "too slow"
  expect !event call.done
}
test "waited for" {
  run both() as owner
  tool acts when what == "north" takes 2m returns "ok"
  tool acts when what == "south" takes 10m returns "ok"
  tool acts returns "ok"
  later 12m
  expect called acts(what: "review north") 1 times
  expect result == "north"
}
test "and not before" {
  run both() as owner
  tool acts when what == "north" takes 2m returns "ok"
  tool acts when what == "south" takes 10m returns "ok"
  later 3m
  expect waiting
  expect !called acts(what: "review north")
}
"#;
    all_pass(src);
}

// ---- time in a test ----

/// What the clock of a test passes over, and where it stops.
#[test]
fn the_clock_of_a_test_stops_at_each_moment_of_the_run() {
    let src = r#"
use roles { owner }
signal go: Text
lock l
api shop { url: "http://127.0.0.1:9"  tool service(what: Int) -> Text post "/service" "One step." }
workflow w() -> Text { wait for signal go timeout 5m -> g  wait 2s  return "ok" }
workflow h() -> Text { hold l { say "x" } wait 2s  return "ok" }
workflow h2() -> Text { hold l { say "x" } wait 2h  return "ok" }
main() {
  parallel {
    hold l within 30d { call service(what: 1) -> a: Text }
    hold l within 30d { call service(what: 2) -> b: Text }
    hold l within 30d { call service(what: 3) -> c: Text }
    hold l within 30d { call service(what: 4) -> d: Text }
  }
  return "all four"
}
agent a { provider: anthropic  model: "m" }
workflow slow() -> Text {
  task fix -> done: Text { by: a  goal: "Fix it"  ensure done.words >= 2 }
  return done
}
test "a signal that never came, then a short wait" { run w() as owner  later 10m  expect result == "ok" }
test "a lock, then a short wait" { run h() as owner  given l held for 5m  later 10m  expect result == "ok" }
test "a lock, then a long wait" { run h2() as owner  given l held for 5m  later 3h  expect result == "ok" }
test "four hours for four steps of an hour" {
  run main() as owner
  tool service takes 1h returns "ok"
  later 4h
  expect called service 4 times
  expect result == "all four"
}
test "an attempt began once, however often time goes by" {
  run slow() as owner
  task fix takes 2h returns "tap fixed"
  later 1h
  later 1h
  expect result == "tap fixed"
  expect event task.started 1 times
}
"#;
    for _ in 0..4 {
        all_pass(src);
    }
}

// ---- what a handler of the application is told ----

/// `on event note.written { call h }`: the handler is sent what was written.
#[test]
fn a_handler_is_sent_the_event_it_was_called_for() {
    let s = service(|_, _| "{}".into());
    let src = r#"
use roles { owner }
handlers wh { url: "@/hooks" use: [changed] }
notes tax { data: Int = 0 }
main() -> Int {
  on event note.written { call changed }
  note tax.data = 5
  note tax.data = 6
  return tax.data
}
"#;
    let dir = folder("told", &src.replace('@', &s.url));
    let o = leash(&dir, &["run", "main.leash", "--as", "owner"]);
    assert!(o.status.success(), "{}", said(&o));
    let got = s.got.lock().unwrap().clone();
    let told: Vec<Value> = got
        .iter()
        .map(|(_, b)| serde_json::from_str::<Value>(b).unwrap()["event"].clone())
        .collect();
    assert_eq!(told.len(), 2, "{told:?}");
    assert!(told.iter().all(|e| e["kind"] == "note.written"), "{told:?}");
    assert_eq!(told[0]["data"]["value"], 5, "{told:?}");
    assert_eq!(told[1]["data"]["value"], 6, "{told:?}");
}

// ---- handed over, with terms ----

const LATE: &str = r#"
use roles { owner, office, clerk }
type Fix { id: Text, what: Text }
queue fixes: Fix by id
queue pricing: Fix by id
signal late: Fix
main() -> Text {
  let f = Fix { id: "f1", what: "roof" }
  hand fixes f to pricing within WITHIN done within DONE else notify office "pricing has not done {f.id}" emit late(f)
  wait for signal late where l.id == f.id timeout 10d -> l
  return "late: {l?.what ?? "none"}"
}
workflow heard(f: Fix) -> Text {
  on signal late as owner
  return "began for {f.id}"
}
workflow chase() -> Text {
  add fixes Fix { id: "f2", what: "door" } "wanted" due in 2d else emit late(Fix { id: "f2", what: "door" })
  return "ok"
}
workflow slow() -> Text {
  let f = Fix { id: "f3", what: "gate" }
  hand fixes f to pricing within 1h done within 3h else notify office "late {f.id}"
  let did = for j in pricing.ready limit 1 { wait 1d  close pricing j done  yield j.id }
  return did.join("")
}
"#;

/// Work handed over that nobody took, or that was not done in time: those it
/// names are told, and the signal is said, in a test.
#[test]
fn work_handed_over_is_followed_up_in_a_test() {
    let src = LATE.replace("WITHIN", "1d").replace("DONE", "3d")
        + r#"
test "nobody takes it" {
  run main() as owner
  expect waiting
  later 1d
  expect result == "late: roof"
  expect notified office "pricing has not done f1"
  expect begun heard
}
test "not yet due" { run chase() as owner  later 1d  expect done  expect emitted late 0 times }
test "due passes" { run chase() as owner  later 3d  expect done  expect emitted late 1 times }
test "taken, and not done in time" {
  run slow() as owner
  later 5h
  expect waiting
  expect pricing.first.escalated
  expect notified office "late f3"
}
"#;
    all_pass(&src);
}

/// And by `leash serve`, in a program none of whose workflows begins `on ready`.
#[test]
fn work_handed_over_is_followed_up_by_a_server() {
    let src = LATE.replace("WITHIN", "2s").replace("DONE", "60s");
    let dir = folder("late", &src);
    let srv = serve(&dir);
    let run = srv.begin("main", json!({}), "owner", "ola");
    assert_eq!(srv.output(&run), "late: roof");
    let (_, all) = srv.ask("GET", "/runs", None);
    let all = all["runs"].as_array().unwrap().clone();
    assert!(all.iter().any(|r| r["workflow"] == "heard"), "{all:?}");
}

// ---- questions for people ----

const BANK: &str = r#"
use roles { clerk, manager }
main(handler: Text) -> Text {
  ask clerk(handler) -> first: Approval { label: "File it"  timeout 2d then abort }
  let by = work(first)
  ask clerk(not by.who, not starter) -> second: Approval { label: "Check it"  else manager after 4h }
  let two = work(second)
  ask clerk(by.who) -> words: Text { label: "Say why" }
  return "{by.who}/{by.role}, {two.who}, {words}"
}
"#;

/// Whom a question is for: one named by the program, not whoever began the
/// run, not whoever answered another one. Names are the same however cased.
#[test]
fn a_question_is_for_the_person_the_program_names() {
    let src = BANK.to_string()
        + r#"
test "each by the right one" {
  run main(handler: "ana") as clerk who cy
  answer first with approve as clerk who ana
  answer second with approve as clerk who bo
  answer words with provide "done" as clerk who Ana
  expect result == "ana/clerk, bo, done"
}
test "not by the same" {
  run main(handler: "ana") as clerk who cy
  answer first with approve as clerk who ana
  answer second with approve as clerk who ana
  expect waiting
}
test "not by the starter" {
  run main(handler: "ana") as clerk who cy
  answer first with approve as clerk who ana
  answer second with approve as clerk who cy
  expect waiting
}
test "not with no name" { run main(handler: "ana") as clerk who cy  answer first with approve as clerk  expect waiting }
test "not by another" { run main(handler: "ana") as clerk who cy  answer first with approve as clerk who bo  expect waiting }
test "a backup may, whoever it is" {
  run main(handler: "ana") as clerk who cy
  answer first with approve as clerk who ana
  later 5h
  answer second with approve as manager who dee
  expect waiting
}
"#;
    passes_but(&src, &[(1, "ana"), (2, "cy"), (3, "who"), (4, "ana")]);
}

/// A question is taken in hand, passed on, given back and written about; while
/// one person has it, no other answers.
#[test]
fn a_question_is_taken_in_hand_and_passed_on() {
    let src = BANK.to_string()
        + r#"
test "claimed, noted, passed on" {
  run main(handler: "ana") as clerk who cy
  answer first with claim as clerk who ana
  answer first with note "asked the bank" as clerk who bo
  answer first with pass "dee" as clerk who ana
  answer first with approve as clerk who dee
  answer second with approve as clerk who ana
  answer words with provide "done" as clerk who dee
  expect result == "dee/clerk, ana, done"
}
test "in the hand of another" {
  run main(handler: "clerk") as clerk who cy
  answer first with claim as clerk who ana
  answer first with approve as clerk who bo
  expect waiting
}
test "given back" {
  run main(handler: "clerk") as clerk who cy
  answer first with claim as clerk who ana
  answer first with release as clerk who ana
  answer first with approve as clerk who bo
  expect waiting
}
"#;
    passes_but(&src, &[(1, "ana")]);
}

/// What a stranger wrote does not say who decides.
#[test]
fn who_decides_is_not_read_from_a_stranger() {
    refused(
        r#"
use roles { clerk, visitor }
workflow w(handler: Text untrusted) -> Text {
  ask clerk(handler) -> ok: Approval { label: "Pay"  timeout 2d then abort }
  return "x"
}
"#,
        "handler",
    );
}

/// `not starter` holds only where both are known by name.
#[test]
fn a_yes_with_no_name_does_not_pass_for_another_persons() {
    let src = r#"
use roles { clerk }
api bank { url: "http://127.0.0.1:9"  tool issue(cents: Int) -> Text once post "/cheques" "Issue a cheque." }
policy { approve tool_call bank.issue by clerk, not starter }
main() -> Text {
  call issue(cents: 900) -> receipt: Text
  return receipt
}
test "nameless" { run main() as clerk who ana  answer receipt with approve as clerk  tool issue returns "cheque 7"  expect waiting }
test "begun by nobody named" { run main() as clerk  answer receipt with approve as clerk who bo  tool issue returns "cheque 7"  expect waiting }
test "the same, written otherwise" { run main() as clerk who ana  answer receipt with approve as clerk who ANA  tool issue returns "cheque 7"  expect waiting }
test "another" {
  run main() as clerk who ana
  answer receipt with approve as clerk who bo
  tool issue returns "cheque 7"
  expect result == "cheque 7"
}
"#;
    passes_but(src, &[(0, "who"), (1, "name"), (2, "starter")]);
}

// ---- items worked by people ----

const FIXES: &str = r#"
use roles { clerk, manager, visitor }
type Fix { id: Text, what: Text }
type Receipt { photo: Text, minutes: Int }
queue fixes: Fix by id for clerk, manager at most 2 taken evidence Receipt
signal mended: Fix
signal late: Fix
main(what: Text) -> Text {
  let f = Fix { id: "A-1", what: what }
  add fixes f "found" priority high due in 2d else emit late(f) then emit mended(f)
  wait for signal mended where m.id == f.id timeout 10d -> m
  if m == none { return "nobody" }
  let s = fixes.status(f.id)
  return "{s.state} by {s.by}: {s.reason}"
}
workflow plain() -> Text {
  add fixes Fix { id: "B-1", what: "roof" }
  return "left"
}
workflow heard(m: Fix) -> Text {
  on signal mended as clerk
  notify manager "mended {m.id}"
  return "ok"
}
workflow pay(handler: Text) -> Text {
  ask clerk(handler, not starter) -> ok: Approval { label: "Pay the bill"  timeout 2d then abort }
  ask manager -> also: Approval { label: "And you?" }
  return "{work(ok).who}, {work(also).role}"
}
"#;

/// A queue whose items people work, in a test: taken, passed on, given back,
/// written about, closed; and the run that added it hears of its end.
#[test]
fn people_work_the_items_of_a_queue() {
    let src = FIXES.to_string()
        + r#"
test "a person mends it" {
  run main(what: "door") as clerk who cy
  take fixes "A-1" as clerk who ana
  note fixes "A-1" "hinge ordered" as manager who mo
  later 3d
  close fixes "A-1" done "new hinge" evidence Receipt { photo: "p.jpg", minutes: 20 } as clerk who ana
  expect result == "done by ana: new hinge"
  expect emitted mended 1 times
  expect emitted late 1 times
  expect begun heard
}
test "passed on, and given back" {
  run main(what: "door") as clerk who cy
  take fixes "A-1" as clerk who ana
  pass fixes "A-1" to "bo" as clerk who ana
  release fixes "A-1" as manager who mo
  take fixes "A-1" as clerk who dee
  close fixes "A-1" blocked "no part" as clerk who dee
  expect result == "blocked by dee: no part"
}
test "not by another" {
  run main(what: "door") as clerk who cy
  take fixes "A-1" as clerk who ana
  close fixes "A-1" done as clerk who bo
  expect waiting
}
test "not by a role it is not for" {
  run main(what: "door") as clerk who cy
  take fixes "A-1" as visitor who vi
  expect waiting
}
test "after the run" {
  run plain() as clerk
  close fixes "B-1" done evidence Receipt { photo: "p", minutes: 1 } as clerk who ana
  expect done
}
"#;
    passes_but(&src, &[(2, "ana"), (3, "visitor")]);
}

fn n(v: &Value, k: &str) -> usize {
    v[k].as_array().map_or(0, Vec::len)
}

/// The same over the API: what waits for a person, a question and an item in
/// their hand, and what is told to those it is not for.
#[test]
fn a_worklist_shows_a_person_what_is_theirs() {
    let dir = folder("worklist", FIXES);
    let srv = serve(&dir);
    let run = srv.begin("pay", json!({"handler": "ana"}), "clerk", "cy");
    let item = srv.begin("main", json!({"what": "door"}), "clerk", "cy");
    srv.until(&run, "ask.waiting", 1);
    srv.until(&item, "signal.waiting", 1);
    let list = |q: &str| srv.ask("GET", &format!("/worklist?{q}"), None).1;
    let ana = list("as=clerk&who=ana");
    assert_eq!((n(&ana, "questions"), n(&ana, "items")), (1, 1), "{ana}");
    let bo = list("as=clerk&who=bo");
    assert_eq!((n(&bo, "questions"), n(&bo, "items")), (0, 1), "{bo}");

    let answer = |mut b: Value, who: &str| {
        (b["ask"], b["as"]) = (json!("1.1"), json!("clerk"));
        if !who.is_empty() {
            b["who"] = json!(who);
        }
        srv.post(&format!("/runs/{run}/answers"), b)
    };
    let (code, r) = answer(json!({"answer": "claim"}), "");
    assert!(code >= 400, "{r}");
    let (code, r) = answer(json!({"answer": "claim"}), "bo");
    assert!(code >= 400 && r.to_string().contains("ana"), "{r}");
    assert_eq!(answer(json!({"answer": "claim"}), "ana").0, 200);
    let note = json!({"answer": "note", "note": "asked the bank"});
    assert_eq!(answer(note, "bo").0, 200);
    assert_eq!(answer(json!({"answer": "pass", "to": "dee"}), "ana").0, 200);
    let (code, r) = answer(json!({"answer": "approve"}), "ana");
    assert!(code >= 400 && r.to_string().contains("dee"), "{r}");
    let dee = list("as=clerk&who=dee");
    assert_eq!(n(&dee, "questions"), 1, "{dee}");
    assert_eq!(answer(json!({"answer": "approve"}), "dee").0, 200);
    // Said again by the same person: it is on record. By another: it is not
    // theirs that is.
    let (code, r) = answer(json!({"answer": "approve"}), "dee");
    assert_eq!((code, &r["again"]), (200, &json!(true)), "{r}");
    let (code, r) = answer(json!({"answer": "approve"}), "ana");
    assert!(code == 409 && r.to_string().contains("dee"), "{code} {r}");
    srv.until(&run, "ask.waiting", 2);
    let b = json!({"ask": "1.2", "answer": "approve", "as": "manager"});
    assert_eq!(srv.post(&format!("/runs/{run}/answers"), b).0, 200);
    assert_eq!(srv.output(&run), "dee, manager");

    let on = |what: &str, b: Value| srv.post(&format!("/carried/fixes/A-1/{what}"), b);
    assert!(on("take", json!({})).0 >= 400);
    assert!(on("take", json!({"as": "visitor", "who": "ana"})).0 >= 400);
    assert_eq!(on("take", json!({"as": "clerk", "who": "ana"})).0, 200);
    let short = json!({"as": "clerk", "who": "ana", "evidence": {"photo": "p"}});
    let (code, r) = on("close", short);
    assert!(code >= 400 && r.to_string().contains("minutes"), "{r}");
    let whole = json!({"as": "clerk", "who": "ana", "reason": "mended",
        "evidence": {"photo": "p", "minutes": 4}});
    assert_eq!(on("close", whole).0, 200);
    assert_eq!(srv.output(&item), "done by ana: mended");
}

/// And on the command line, on a folder of runs.
#[test]
fn a_person_works_from_the_command_line() {
    let dir = folder("by-hand", FIXES);
    let o = leash(
        &dir,
        &[
            "run",
            "main.leash",
            "plain",
            "--as",
            "clerk",
            "--who",
            "cy",
            "--runs",
            "runs",
        ],
    );
    assert!(o.status.success(), "{}", said(&o));
    let cmd = |args: &[&str]| {
        let o = leash(&dir, args);
        (o.status.success(), said(&o))
    };
    let as_ana = ["--as", "clerk", "--who", "ana"];
    let (ok, text) = cmd(&[&["worklist", "main.leash", "--runs", "runs"], &as_ana[..]].concat());
    assert!(ok && text.contains("B-1"), "{text}");
    let item = |what: &str, more: &[&str]| {
        let on = ["carried", "main.leash", "fixes", what, "B-1"];
        cmd(&[&on[..], &["--runs", "runs"], more].concat())
    };
    let (ok, text) = item("take", &as_ana);
    assert!(ok, "{text}");
    let (ok, text) = item("close", &["done", "--as", "clerk", "--who", "bo"]);
    assert!(!ok && text.contains("ana"), "{text}");
    let (ok, text) = item("release", &as_ana);
    assert!(ok, "{text}");
}

/// An item that was taken from a run is no longer the run's to close.
#[test]
fn a_run_does_not_close_what_was_taken_from_it() {
    let src = r#"
use roles { owner, clerk }
type Fix { id: Text }
queue fixes: Fix by id for clerk
main() -> Text {
  add fixes Fix { id: "A" }
  for f in fixes.ready {
    wait 2h
    close fixes f done "by the run"
  }
  return "over"
}
test "released, and taken by a person" {
  run main() as owner
  release fixes "A" as clerk who ana
  take fixes "A" as clerk who ana
  later 3h
  expect failed "held by ana"
  expect fixes.first.state == "taken"
  expect fixes.first.by == "ana"
}
"#;
    all_pass(src);
}

// ---- what a mistake is told ----

fn body(steps: &str) -> String {
    format!(
        r#"use roles {{ clerk, manager }}
type Fix {{ id: Text, what: Text }}
queue fixes: Fix by id
agent a {{ provider: anthropic  model: "m" }}
api shop {{ url: "http://127.0.0.1:9"  tool slow(s: Int) -> Text get "/x" "Looks." }}
main(n: Int) -> Text {{
  {steps}
  return "x"
}}
"#
    )
}

#[test]
fn a_mistake_is_told_the_form_that_was_meant() {
    let of = |steps: &str, why: &str| refused(&body(steps), why);
    of(
        "if n > 1 { call slow(s: 1) -> x: Text }\n  say x",
        "`x` is given inside an `if`, and stays there",
    );
    of(
        "for i in [1, 2] { call slow(s: i) -> x: Text }\n  say x",
        "`x` is given inside a loop, and stays there",
    );
    of(
        "task go -> x: Text { by: a  goal: \"go\"  let z = 2 }",
        "`let` is a step, and a task holds none",
    );
    of(
        "task go -> x: Text { by: a  goal \"go\" }",
        "`goal` is followed by `:`",
    );
    of(
        "wait until n < 85",
        "a wait until something holds has an end",
    );
    of(
        "wait until n < 85 timeout 3d",
        "nothing it reads changes while the run waits",
    );
    of(
        "parallel if n > 1 { call slow(s: 1) -> x: Text }",
        "this `parallel` has one branch",
    );
    of(
        "parallel { { call slow(s: 1) -> x: Text  say x } { call slow(s: 2) -> y: Text } }",
        "`parallel { a  b } and { c }`",
    );
    of(
        "add nowhere Fix { id: \"a\", what: \"b\" }",
        "there is no queue `nowhere`",
    );
    of(
        "ask clerk -> x: Approval { label: \"a\"  show n }",
        "`show` is followed by `:`",
    );
    of(
        "ask clerk -> x: Approval { label: \"a\"  timeout 2h then skip }",
        "To go on without an answer: `race { ask ... } or { wait 2h }`",
    );
    of(
        "ask clerk -> x: Approval { label: \"a\"  else manager after 6s timeout 1d then abort }",
        "a minute or more: 30m, 4h, 1d, found 6s",
    );
    of(
        "add fixes Fix { id: \"a\", what: \"b\" } assign nobody",
        "`assign nobody`: no agent and no role of that name",
    );
    let with = |test: &str, why: &str| refused(&(body("say \"hi\"") + test), why);
    let run = "run main(n: 1) as clerk";
    with(
        &format!("test \"t\" {{ {run}  expect completed }}"),
        "`expect done`, not `completed`",
    );
    with(
        &format!("test \"t\" {{ {run}  expect began main }}"),
        "`expect begun main`",
    );
    refused(
        "use roles { clerk, manager includes clerk clerk }\nmain() -> Text { return \"x\" }\n",
        "names stand apart by a comma",
    );
    refused("plain() -> Text { return \"x\" }\n", "workflow plain");
    refused(
        r#"use roles { clerk }
api shop { url: "http://127.0.0.1:9"  tool pay(sum: Int) -> Text post "/x" "Pays" }
main(n: Int) -> Text {
  gate tool_call shop.pay { require checked }
  let checked = n > 2
  call pay(sum: n) -> x: Text
  return x
}
"#,
        "`checked` is not known to `gate tool_call shop.pay`",
    );
}

/// A lock a run holds around a step that asks for it again is its own.
#[test]
fn a_lock_held_by_the_run_itself_says_so() {
    let src = r#"
use roles { owner }
lock l
workflow inner() -> Text { hold l within 1m { say "in" } return "x" }
main() -> Text {
  parallel {
    hold l { wait 1h }
  } and {
    wait 1m
    hold l within 5m { say "x" }
  }
  return "x"
}
test "beside itself" { run main() as owner  later 2h  expect failed "this run holds it itself" }
"#;
    all_pass(src);
}

#[test]
fn a_test_says_that_somebody_is_refused() {
    let program = |lines: &str| {
        format!(
            r#"
use roles {{ clerk, manager }}
type Fix {{ id: Text }}
queue fixes: Fix by id for clerk
api bank {{ url: "https://b.example"  tool pay(n: Int) -> Text once post "/p" "Pays." }}
policy {{ approve tool_call bank.pay by manager, not starter }}
workflow w() -> Text {{
  access {{ run: [clerk, manager] }}
  add fixes Fix {{ id: "A" }}
  ask clerk(not starter) -> ok: Approval {{ label: "Go?"  timeout 2d then abort }}
  call pay(n: 1) -> r: Text
  return r
}}
test "of the two" {{
  run w() as clerk who ana
{lines}
}}
"#
        )
    };
    let failures = |lines: &str| {
        let p = Program::parse(&program(lines)).unwrap_or_else(|e| panic!("{}", e.join("\n")));
        p.test().remove(0).failures.join("\n")
    };
    // The question waits for the next: who may, answers it.
    let all = r#"  answer ok with approve as clerk refused "who"
  answer ok with approve as clerk who ana refused
  take fixes "A" as manager who bo refused "clerk"
  answer ok with approve as clerk who bo
  answer r with approve as manager who ana refused "began this run"
  answer r with approve as manager who mo
  take fixes "A" as clerk who bo
  take fixes "A" as clerk who cy refused "bo"
  tool pay returns "paid"
  expect result == "paid""#;
    assert_eq!(failures(all), "");
    let taken = failures("  answer ok with approve as clerk who bo refused\n  expect waiting");
    assert!(
        taken.contains("expected to be refused, and it was taken"),
        "{taken}"
    );
    let other = failures(
        "  answer ok with approve as clerk who ana refused \"too late\"\n  expect waiting",
    );
    assert!(
        other.contains("expected to be refused for \"too late\"")
            && other.contains("began this run"),
        "{other}"
    );
}
