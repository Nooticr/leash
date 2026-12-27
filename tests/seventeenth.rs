//! What came to light in the sixteenth outside round: what its readers found
//! wrong, and what was found beside them while they read.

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
        .join(format!("leash-seventeenth-{}", std::process::id()))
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

/// Somebody is asked for and forgotten by the name they have, however an
/// address writes it. It answered 200 and forgot nobody.
#[test]
fn somebody_is_forgotten_by_the_name_an_address_gives() {
    let d = folder(
        "forgotten",
        r#"use roles { owner }
type Loan { who: Text  state: Text }
memory loans: Loan by who { erase on request }
workflow keep(who: Text) -> Text { remember loans(who) { state: "open" }  return who }
"#,
    );
    let srv = serve(&d);
    for (who, path) in [
        ("ana@shop.com", "ana%40shop.com"),
        ("José Núñez", "Jos%C3%A9%20N%C3%BA%C3%B1ez"),
        ("a+b/c", "a+b%2Fc"),
    ] {
        let run = srv.begin("keep", json!({"who": who}), "owner", "olga");
        assert_eq!(srv.output(&run), who);
        let at = format!("/memory/loans/{path}");
        let (code, one) = srv.ask("GET", &at, None);
        assert_eq!(
            (code, &one["value"]["state"]),
            (200, &json!("open")),
            "{one}"
        );
        let (code, gone) = srv.ask("DELETE", &at, None);
        assert_eq!(code, 200, "{gone}");
        let (_, one) = srv.ask("GET", &at, None);
        assert_eq!(one["value"], Value::Null, "{one}");
        let kept = std::fs::read_to_string(d.join("runs/board.json")).unwrap_or_default();
        assert!(!kept.contains("\"open\""), "{kept}");
    }
}

/// A stand-in for a model's service, and for a proxy: what each connection
/// first says is kept, and a judge is answered yes.
fn listens(answers: bool) -> (u16, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    use std::io::{Read, Write};
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let seen: std::sync::Arc<std::sync::Mutex<Vec<String>>> = Default::default();
    let kept = seen.clone();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let mut s = s;
            let mut got = vec![];
            let mut buf = [0u8; 8192];
            let whole = |got: &[u8]| {
                let t = String::from_utf8_lossy(got).to_lowercase();
                let Some(end) = t.find("\r\n\r\n") else {
                    return false;
                };
                let long = t.split("content-length:").nth(1);
                let long = long.and_then(|l| l.lines().next()?.trim().parse().ok());
                got.len() >= end + 4 + long.unwrap_or(0)
            };
            while !whole(&got) {
                match s.read(&mut buf) {
                    Ok(n) if n > 0 => got.extend_from_slice(&buf[..n]),
                    _ => break,
                }
            }
            let text = String::from_utf8_lossy(&got).to_string();
            kept.lock().unwrap().push(text);
            let call = json!({"id": "1", "type": "function",
                "function": {"name": "verdict", "arguments": "{\"pass\": true, \"why\": \"\"}"}});
            let body = json!({"choices": [{"message": {"role": "assistant", "tool_calls": [call]},
                "finish_reason": "stop"}], "usage": {"prompt_tokens": 5, "completion_tokens": 2}});
            let (code, body) = match answers {
                true => ("200 OK", body.to_string()),
                false => ("403 Forbidden", String::new()),
            };
            let _ = write!(
                s,
                "HTTP/1.1 {code}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    (port, seen)
}

const JUDGED: &str = r#"
use roles { owner }
agent referee { provider: openai  url: OAI_URL  model: "m"  key: OAI_KEY }
workflow main(name: Text) -> Text { return "Welcome {name}" }
eval live "tone" sample 100% { workflow main  judge referee  score "polite": "The sentence is polite" at least 90% }
"#;

/// The judge of an `eval live` is asked at the address its program names, a
/// variable's too, and nowhere else.
#[test]
fn a_judge_is_asked_where_the_program_says() {
    let dir = folder("judged", JUDGED);
    let o = leash(
        &dir,
        &["run", ".", "name=Ana", "--as", "owner", "--runs", "runs"],
    );
    assert!(o.status.success(), "{}", said(&o));
    let (outside, went_out) = listens(false);
    let (port, asked) = listens(true);
    let with = |args: &[&str], url: String| {
        let mut c = Command::new(BIN);
        c.args(args).current_dir(&dir).stdin(Stdio::null());
        for v in ["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy"] {
            c.env(v, format!("http://127.0.0.1:{outside}"));
        }
        c.env("OAI_KEY", "k-of-another").env("OAI_URL", url);
        c.output().unwrap()
    };
    // Nobody is there: it is said, and the run is not taken for scored.
    let nobody = support_port::free_port();
    let o = with(
        &["score", ".", "--runs", "runs"],
        format!("http://127.0.0.1:{nobody}/v1"),
    );
    assert_eq!(o.status.code(), Some(1), "{}", said(&o));
    assert!(
        said(&o).contains("the judge `referee` did not answer"),
        "{}",
        said(&o)
    );
    let here = || format!("http://127.0.0.1:{port}/v1");
    let o = with(&["score", ".", "--runs", "runs"], here());
    assert!(said(&o).contains("1 of 1 held"), "{}", said(&o));
    let o = with(&["scores", ".", "--runs", "runs"], here());
    assert!(said(&o).contains("(at least 90%: held)"), "{}", said(&o));
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 1);
    assert!(asked[0].contains("k-of-another"), "{}", asked[0]);
    let went_out = went_out.lock().unwrap();
    assert!(went_out.is_empty(), "{went_out:?}");
}

/// `worked`: of one step, no longer ago than so many days, what was declined
/// apart from what was done, and of agents by the tasks they did and failed.
#[test]
fn what_each_did_is_counted_by_step_and_by_day() {
    all_pass(DID);
    let asked = |what: &str| {
        format!(
            r#"
use roles {{ owner, clerk }}
workflow audit() -> Text {{
  ask clerk("ana") -> found: Text {{ label: "x" }}
  let a = {what}
  return found
}}
"#
        )
    };
    accepted(&asked(r#"worked(["ana"], within: 7d)"#));
    refused(
        &asked(r#"worked(["ana"], of: "claim.found")"#),
        "no step is \"claim.found\": did you mean \"audit.found\"?",
    );
    refused(
        &asked(r#"worked(["ana"], within: 90m)"#),
        "a number of whole days, of 1d to 366d",
    );
    refused(
        &asked(r#"worked(["ana"], since: 90d)"#),
        "`within: 90d`, how far back",
    );
}

const DID: &str = r#"
use roles { owner, clerk }
type Fix { store: Text }
queue fixes: Fix by store for clerk
agent quick { provider: anthropic  model: "claude-haiku-5-5"  on fail { notify owner "x" } }
agent deep  { provider: anthropic  model: "claude-opus-5-6"  on fail { notify owner "x" } }

workflow audit(firm: Text, by: Text) -> Text {
  ask clerk(by) -> found: Text { label: "What did you find?"  show: firm }
  return found
}
workflow second(firm: Text) -> Text {
  ask clerk("bo") -> fine: Bool { label: "Fine?"  show: firm }
  return "{fine}"
}
workflow figures(step: Text) -> Text {
  let all = worked(["ana", "bo"])
  let audits = worked(["ana", "bo"], of: "audit.found")
  let late = worked(["ana", "bo"], within: 30d, of: step)
  return "{all.map(p => "{p.who} {p.done}/{p.failed} {p.minutes}").join(", ")} | {audits.map(p => "{p.done}/{p.failed}").join(", ")} | {late.map(p => "{p.done}/{p.failed}").join(", ")}"
}
workflow write(topic: Text, who: Agent) -> Text {
  task draft -> note: Text { by: who  goal: "On {topic}"  ensure note.len > 3 else "too short" }
  return note
}
workflow best(topic: Text) -> Text {
  let all = worked([quick, deep], of: "write.draft", within: 90d)
  return all.map(p => "{p.who} {p.done}/{p.failed} {p.steps.get("write.draft") ?? 0}").join(", ")
}
test "a refusal is no success, and what is long ago is not counted" {
  run audit(firm: "A", by: "ana") as owner
  later 20m
  answer found with provide "ok" as clerk who ana
  expect result == "ok"
  run audit(firm: "B", by: "ana") as owner
  answer found with reject as clerk who ana
  expect failed "declined"
  run second(firm: "A") as owner
  answer fine with provide true as clerk who bo
  expect result == "true"
  run figures(step: "audit.found") as owner
  expect result == "ana 1/1 20, bo 1/0 0 | 1/1, 0/0 | 1/1, 0/0"
  later 40d
  run figures(step: "audit.found") as owner
  expect result == "ana 1/1 20, bo 1/0 0 | 1/1, 0/0 | 0/0, 0/0"
}
test "agents" {
  task draft returns "a long note"
  run write(topic: "tea", who: quick) as owner
  expect result == "a long note"
  run best(topic: "x") as owner
  expect result == "quick 1/0 1, deep 0/0 0"
}
test "an agent that fails" {
  task draft returns "a"
  run write(topic: "tea", who: deep) as owner
  expect failed "too short"
  run best(topic: "x") as owner
  expect result == "quick 0/0 0, deep 0/1 0"
}
"#;

// `given report("r1") done after 15m`: until then it is at work, and hears
// what is said to it.
#[test]
fn a_run_that_ends_later_hears_what_is_said_to_it() {
    all_pass(
        r#"
use roles { owner }
workflow report(topic: Text) -> Text { return topic }
workflow desk(minutes: Int) -> Text {
  spawn report(topic: "tides") -> id
  wait minutes * 1m
  tell report(id) "Half a page is enough" -> heard
  return "{heard}"
}
test "in time" {
  given report("r1") done after 15m returns "Tides."
  run desk(minutes: 10) as owner
  expect told report("r1") "Half a page"
  expect result == "true"
}
test "too late" {
  given report("r1") done after 15m returns "Tides."
  run desk(minutes: 20) as owner
  expect !told report("r1")
  expect result == "false"
}
"#,
    );
}

// An agent whose service failed too often is not asked, by the next run
// either; when its rest is over, one task tries it. On both kinds of board.
#[test]
fn an_agent_whose_service_is_down_is_left_alone() {
    all_pass(
        r#"
use roles { owner }
agent quick { provider: anthropic  model: "m"  rest: 10m after 2 failures }
agent spare { provider: anthropic  model: "m" }
workflow hello(name: Text) -> Text {
  task greet -> line: Text {
    by: quick
    goal: "Greet {name}"
    ensure line.len > 0 else "it says something"
    on fail { retry 1  escalate to spare  notify owner "{failure_reason}"  abort }
  }
  return line
}
workflow patient(name: Text) -> Text {
  task greet -> line: Text {
    by: quick
    goal: "Greet {name}"
    ensure line.len > 0 else "it says something"
    on fail unavailable { retry 3 wait 5m }
    on fail { notify owner "{failure_reason}"  abort }
  }
  return line
}
test "left alone, then tried again" {
  task greet when name == "Ana" fails "503 busy" then fails "503 busy" then returns "Hello"
  task greet returns "Hello"
  run hello(name: "Ana") as owner
  expect event agent.rests
  expect event task.escalated
  run hello(name: "Ben") as owner
  expect !asked quick
  expect asked spare
  later 11m
  run hello(name: "Cem") as owner
  expect asked quick
  expect !asked spare
}
test "one waits for it" {
  task greet when name == "Ana" fails "503 busy" then fails "503 busy" then returns "Hello"
  task greet returns "Hello"
  run hello(name: "Ana") as owner
  run patient(name: "Ben") as owner
  later 20m
  expect result == "Hello"
  expect asked quick 1 times
}
"#,
    );
    refused(
        "agent a { provider: anthropic  model: \"m\"  rest: 10m }\nmain() { say \"x\" }",
        "`rest: 10m after 5 failures`",
    );
}

// Nobody answered a question that may be gone on without.
#[test]
fn a_question_may_be_gone_on_without() {
    all_pass(
        r#"
use roles { owner, clerk, boss }
workflow a(id: Text) -> Text {
  ask clerk -> word: Text? { label: "What do they say?"  show: id  timeout 2d then notify boss "no word on {id}" skip }
  return "{id}: {word ?? "no word"}"
}
test "in time" {
  run a(id: "1") as owner
  later 1d
  answer word with provide "yes" as clerk
  expect result == "1: yes"
}
test "late" {
  run a(id: "1") as owner
  later 3d
  expect result == "1: no word"
  expect notified boss "no word on 1" 1 times
}
test "and an answer that comes later is refused" {
  run a(id: "1") as owner
  later 3d
  answer word with provide "yes" as clerk refused
}
"#,
    );
    refused(
        r#"use roles { owner }
main() -> Text { ask owner -> word: Text { label: "Yes?"  timeout 2d then skip }  return word }"#,
        "Text?",
    );
}

// A tool done once for each number of the bill it takes, and a signal that
// is a text.
#[test]
fn once_by_a_field_and_a_signal_that_is_a_text() {
    all_pass(
        r#"
use roles { owner }
type Bill { number: Text, cents: Int }
tools bank {
  url: "http://127.0.0.1:9/mcp"
  tool pay(bill: Bill) -> Text once by bill.number "Pays a bill."
}
signal closed: Text
workflow settle(bill: Bill) -> Text {
  call pay(bill: bill) -> how: Text
  emit closed("till {bill.number}")
  return how
}
test "the second run pays nothing" {
  tool pay returns "paid"
  run settle(bill: { number: "7", cents: 100 }) as owner
  expect called pay
  expect emitted closed("till 7")
  expect !emitted closed("till 8")
  run settle(bill: { number: "7", cents: 120 }) as owner
  expect !called pay
  expect result == "paid"
}
"#,
    );
}

// Several tabs of one person ask for the next piece of work at once: each is
// given another. Two could be given the same one.
#[test]
fn the_next_piece_is_given_once() {
    let d = staffed(
        "next",
        "workflow check(id: Text) -> Text { ask clerk -> fine: Bool { label: \"Fine?\"  show: id }  return \"{fine}\" }",
    );
    let s = serve(&d);
    for i in 0..6 {
        s.begin("check", json!({"id": format!("c{i}")}), "owner", "olga");
    }
    s.list("as=clerk&who=ana", 6);
    let mut had: Vec<String> = std::thread::scope(|t| {
        let ask = || s.post("/worklist/next", json!({"as": "clerk", "who": "ana"}));
        let all: Vec<_> = (0..6).map(|_| t.spawn(ask)).collect();
        all.into_iter()
            .map(|h| {
                let (code, r) = h.join().unwrap();
                assert_eq!(code, 200, "{r}");
                r.to_string()
            })
            .collect()
    });
    let runs = |v: &String| {
        let v: Value = serde_json::from_str(v).unwrap();
        v.pointer("/question/run")
            .or(v.get("run"))
            .unwrap_or(&v)
            .to_string()
    };
    had = had.iter().map(runs).collect();
    had.sort();
    had.dedup();
    assert_eq!(had.len(), 6, "{had:?}");
}

// Whom a question is put to, and who may answer it.
#[test]
fn a_clerk_prepares_what_a_manager_answers() {
    let d = staffed(
        "rights",
        r#"
workflow report(topic: Text) -> Text {
  access { run: [owner]  answer finalise: [manager] }
  ask clerk, manager -> finalise: Text { label: "The final text?"  show: topic }
  return finalise
}
"#,
    );
    let s = serve(&d);
    let run = s.begin("report", json!({"topic": "2026"}), "owner", "olga");
    let l = s.list("as=clerk&who=ana", 1);
    let ask = l["questions"][0]["ask"].clone();
    let answer = |body: Value| s.post(&format!("/runs/{run}/answers"), body);
    let (code, r) = answer(json!({"ask": ask, "answer": "claim", "as": "clerk", "who": "ana"}));
    assert_eq!(code, 200, "{r}");
    let (code, r) = answer(
        json!({"ask": ask, "answer": "provide", "value": "Up.", "as": "clerk", "who": "ana"}),
    );
    assert!(
        code == 400 && r.to_string().contains("manager"),
        "{code} {r}"
    );
    let (code, r) =
        answer(json!({"ask": ask, "answer": "pass", "to": "max", "as": "clerk", "who": "ana"}));
    assert_eq!(code, 200, "{r}");
    let (code, r) = answer(
        json!({"ask": ask, "answer": "provide", "value": "Up.", "as": "manager", "who": "max"}),
    );
    assert_eq!(code, 200, "{r}");
    assert_eq!(s.output(&run), "Up.");
    refused(
        "use roles { owner, clerk }\nmain() -> Text { access { answer wrong: [owner] }  ask clerk -> x: Text { label: \"a\" }  return x }",
        "wrong",
    );
}

// A question put before its turn is early until its run has come to it.
#[test]
fn a_question_is_early_until_its_turn() {
    let d = staffed(
        "early",
        r#"
workflow trip(to: Text) -> Text {
  ask manager -> budget: Bool { label: "Is there money?"  show: to }
  ask clerk -> visa: Text { label: "What does a visa need?"  show: to  early: yes }
  return "{budget} {visa}"
}
"#,
    );
    let s = serve(&d);
    let run = s.begin("trip", json!({"to": "Lima"}), "owner", "olga");
    let l = s.list("as=clerk&who=ana", 1);
    assert_eq!(l["questions"][0]["early"], true, "{l}");
    let m = s.list("as=manager&who=max", 1);
    let ask = m["questions"][0]["ask"].clone();
    // A clerk is shown no manager's question, and a name on no list nothing.
    for (whose, why) in [
        ("as=manager&who=ana", "`ana` is no `manager`, but clerk"),
        (
            "as=manager&who=nobody",
            "nobody called `nobody` is a `manager`",
        ),
        ("who=nobody", "is one of the program's people"),
    ] {
        let (code, l) = s.ask("GET", &format!("/worklist?{whose}"), None);
        assert_eq!(code, 400, "{l}");
        assert!(l["error"].as_str().unwrap().contains(why), "{l}");
    }
    let one = s.list("who=max", 1);
    assert_eq!(n(&one, "questions"), 1, "{one}");
    let yes =
        json!({"ask": ask, "answer": "provide", "value": true, "as": "manager", "who": "max"});
    let (code, r) = s.post(&format!("/runs/{run}/answers"), yes);
    assert_eq!(code, 200, "{r}");
    let from = Instant::now();
    loop {
        let l = s.list("as=clerk&who=ana", 1);
        if l["questions"][0]["early"] != true {
            break;
        }
        assert!(from.elapsed() < Duration::from_secs(20), "{l}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

// Two workflows of one name, one of which asks somebody: said, and not
// looked at for ever.
#[test]
fn two_workflows_of_one_name_are_said_at_once() {
    let d = staffed(
        "twice",
        r#"
workflow part(id: Text) -> Text { ask clerk -> x: Text { label: "a"  show: id }  return x }
workflow part(id: Text) -> Text { run part(id) -> y  return y }
workflow whole(id: Text) -> Text { run part(id) -> y  return y }
"#,
    );
    let from = Instant::now();
    let o = leash(&d, &["check", "."]);
    assert!(
        !o.status.success() && said(&o).contains("part"),
        "{}",
        said(&o)
    );
    assert!(from.elapsed() < Duration::from_secs(20));
}

// What somebody declined counts apart from what they did.
#[test]
fn what_was_declined_is_no_work_done() {
    staff_pass(
        "declined",
        r#"
workflow check(id: Text) -> Text? { ask clerk -> x: Text? { label: "a"  show: id }  return x }
workflow figures() -> Text {
  let all = worked(["ana"], of: "check.x", within: 7d)
  return all.map(p => "{p.done}/{p.failed}").join(",")
}
test "one of two" {
  run check(id: "1") as owner who olga
  answer x with provide "yes" as clerk who ana
  run check(id: "2") as owner who olga
  answer x with reject as clerk who ana
  run figures() as owner who olga
  expect result == "1/1"
}
"#,
    );
}
