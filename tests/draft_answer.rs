//! `ask clerk -> after: Customer { draft: before }`: an answer that starts as
//! what there is already. The person says what is another, and the rest stays.

use leash::Program;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

mod support_port;

const BIN: &str = env!("CARGO_BIN_EXE_leash");

const DESK: &str = r#"
use roles { owner, clerk, client }

type Tone = "warm" | "formal"
type Customer { id: Text, name: Text, phone: Text?, tone: Tone?, tags: List<Text> }

memory customers: Customer by id { keep 365d }

workflow correct(id: Text) -> Text {
  recall customers(id) -> before
  if before == none { return "nobody is kept as {id}" }
  ask clerk -> after: Customer {
    draft: before
    label: "Is this still right?"
    ensure after.id == id else "the id stays {id}"
  }
  remember customers(id) { name: after.name  phone: after.phone  tone: after.tone  tags: after.tags }
  let tone = if after.tone == none { "no tone" } else { "{after.tone}" }
  return "{after.name}, {after.phone ?? "no phone"}, {tone}, {after.tags.join("+")}"
}

type Letter { to: Text, body: Text, copies: Int, note: Text? }

workflow letter(to: Text) -> Text {
  ask clerk -> sent: Letter { draft: Letter { to: to, body: "Thank you.", copies: 1, note: "by hand" }  label: "Send this?" }
  return "{sent.to}: {sent.body} x{sent.copies}, {sent.note ?? "no note"}"
}

workflow line(to: Text) -> Text {
  expose "/line" as client { open: yes }
  ask client, clerk -> text: Text { draft: "Dear {to}, thank you."  label: "Send this?" }
  return text
}

workflow form(to: Text) -> Text {
  expose "/form" as client { open: yes }
  ask client -> sent: Letter { draft: Letter { to: to, body: "Thank you.", copies: 1, note: none }  label: "Send this?" }
  return "{sent.to}: {sent.body} x{sent.copies}"
}
"#;

fn refused(src: &str, why: &str) {
    let said = match Program::parse(src) {
        Ok(_) => panic!("accepted:\n{src}"),
        Err(e) => e.join("\n"),
    };
    assert!(said.contains(why), "{said}\n--- does not say\n{why}");
}

fn all_pass(src: &str) {
    let p = Program::parse(src).unwrap_or_else(|e| panic!("{}\n{src}", e.join("\n")));
    let all = p.test();
    assert!(!all.is_empty());
    for r in all {
        assert!(r.failures.is_empty(), "\"{}\": {:?}", r.name, r.failures);
    }
}

fn folder(name: &str, src: &str) -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!("leash-draft-answer-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("runs")).unwrap();
    std::fs::write(d.join("main.leash"), src).unwrap();
    d
}

fn leash(dir: &Path, args: &[&str]) -> Output {
    Command::new(BIN)
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .env_remove("LEASH_TOKEN")
        .output()
        .unwrap()
}

fn said(o: &Output) -> String {
    let err = String::from_utf8_lossy(&o.stderr);
    format!("{}{err}", String::from_utf8_lossy(&o.stdout))
}

fn answered(dir: &Path, journal: &str) -> Vec<Value> {
    let text = std::fs::read_to_string(dir.join(journal)).unwrap();
    let all = text.lines().map(|l| serde_json::from_str(l).unwrap());
    all.filter(|e: &Value| e["kind"] == "ask.answered")
        .map(|e| e["data"].clone())
        .collect()
}

struct Server(std::process::Child, String);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn serve(dir: &Path) -> Server {
    let port = support_port::free_port().to_string();
    let child = Command::new(BIN)
        .args(["serve", ".", "--port", &port, "--runs", "runs"])
        .current_dir(dir)
        .env_remove("LEASH_TOKEN")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let s = Server(child, format!("http://127.0.0.1:{port}"));
    let began = Instant::now();
    while ureq::get(&format!("{}/worklist?as=clerk", s.1))
        .call()
        .is_err()
    {
        assert!(began.elapsed().as_secs() < 30, "the server never listened");
        std::thread::sleep(Duration::from_millis(20));
    }
    s
}

#[allow(clippy::result_large_err)]
fn read(got: Result<ureq::Response, ureq::Error>) -> (u16, Value) {
    let r = match got {
        Ok(r) | Err(ureq::Error::Status(_, r)) => r,
        Err(e) => panic!("{e}"),
    };
    let code = r.status();
    let text = r.into_string().unwrap();
    (code, serde_json::from_str(&text).unwrap())
}

impl Server {
    fn get(&self, path: &str) -> (u16, Value) {
        read(ureq::get(&format!("{}{path}", self.1)).call())
    }

    fn post(&self, path: &str, body: Value) -> (u16, Value) {
        read(ureq::post(&format!("{}{path}", self.1)).send_string(&body.to_string()))
    }

    fn until(&self, path: &str, holds: impl Fn(&Value) -> bool) -> Value {
        let began = Instant::now();
        loop {
            let (_, v) = self.get(path);
            if holds(&v) {
                return v;
            }
            assert!(began.elapsed().as_secs() < 30, "it never came to: {v}");
            std::thread::sleep(Duration::from_millis(30));
        }
    }
}

const KEPT: &str = r#"
  given customers("c-1") = Customer { id: "c-1", name: "Ana", phone: "1", tone: "warm", tags: ["vip", "eu"] }
  run correct(id: "c-1") as owner
"#;

#[test]
fn what_is_not_said_stays_as_it_was() {
    all_pass(&format!(
        r#"{DESK}
test "one field is another" {{{KEPT}
  answer after with provide {{ phone: "2" }} as clerk
  expect result == "Ana, 2, warm, vip+eu"
  expect customers.first.phone == "2"
  expect customers.first.tags == ["vip", "eu"]
}}
test "as it is" {{{KEPT}
  answer after with provide as clerk
  expect result == "Ana, 1, warm, vip+eu"
}}
test "one that may be none is taken out" {{{KEPT}
  answer after with provide {{ phone: none  tone: none }} as clerk
  expect result == "Ana, no phone, no tone, vip+eu"
}}
test "a list is replaced, and may be empty" {{{KEPT}
  answer after with provide {{ tags: [] }} as clerk
  expect result == "Ana, 1, warm, "
}}
test "the whole of it" {{{KEPT}
  answer after with provide Customer {{ id: "c-1", name: "Bo", phone: none, tone: "formal", tags: ["x"] }} as clerk
  expect result == "Bo, no phone, formal, x"
}}
test "asked again, they go on from what they wrote" {{{KEPT}
  answer after with provide {{ id: "c-2"  name: "Anna" }} as clerk
  expect waiting
  answer after with provide {{ id: "c-1" }} as clerk
  expect result == "Anna, 1, warm, vip+eu"
}}
test "what somebody wrote so far stands over it" {{{KEPT}
  answer after with draft {{ name: "Anna" }} as clerk who bo
  answer after with provide {{ phone: "2" }} as clerk who bo
  expect result == "Anna, 2, warm, vip+eu"
}}
test "a text is all of it or none" {{
  run line(to: "Bo") as owner
  answer text with provide as clerk
  expect result == "Dear Bo, thank you."
}}
test "a text of their own" {{
  run line(to: "Bo") as owner
  answer text with provide "Hi Bo" as clerk
  expect result == "Hi Bo"
}}
"#
    ));
}

/// Where there may be no answer, `none` is one, and nothing said is the draft.
#[test]
fn an_answer_that_may_be_none() {
    let of = |answer: &str, result: &str| {
        all_pass(&format!(
            r#"
use roles {{ clerk }}
type Plan {{ days: Int, where: Text }}
workflow plan(days: Int?) -> Text {{
  let before = if days == none {{ none }} else {{ Plan {{ days: days, where: "Rome" }} }}
  ask clerk -> after: Plan? {{ draft: before  label: "When?" }}
  if after == none {{ return "none" }}
  return "{{after.days}} in {{after.where}}"
}}
test "it" {{
  run plan(days: 3) as clerk
  answer after with {answer}
  expect result == "{result}"
}}
test "with nothing to start from" {{
  run plan(days: none) as clerk
  answer after with provide Plan {{ days: 1, where: "Oslo" }}
  expect result == "1 in Oslo"
}}
"#
        ))
    };
    of("provide", "3 in Rome");
    of("provide none", "none");
    of("provide { days: 5 }", "5 in Rome");
}

/// Nothing was there to start from, and what they wrote was not taken: they
/// go on from that, one field at a time.
#[test]
fn asked_again_it_starts_from_what_was_written() {
    all_pass(
        r#"
use roles { clerk }
type Card { name: Text, year: Int }
main(kept: Card? = none) -> Text {
  ask clerk -> card: Card { draft: kept  label: "Who is it?"  ensure card.year > 1900 else "a year of four digits" }
  return "{card.name} {card.year}"
}
test "nothing kept" {
  run main() as clerk
  answer card with provide { name: "Ana", year: 80 }
  answer card with provide { year: 1980 }
  expect result == "Ana 1980"
}
test "something kept" {
  run main(kept: Card { name: "Bo", year: 1970 }) as clerk
  answer card with provide { year: 81 }
  answer card with provide { name: "Bea", year: 1981 }
  expect result == "Bea 1981"
}
"#,
    );
}

#[test]
fn a_draft_is_what_the_answer_may_be() {
    let of = |ask: &str| {
        format!(
            r#"
use roles {{ clerk }}
type Letter {{ to: Text, copies: Int }}
workflow a(f: File) -> Text {{
  let one = Letter {{ to: "Bo", copies: 1 }}
  {ask}
  return "x"
}}"#
        )
    };
    refused(
        &of(r#"ask clerk -> ok: Approval { draft: one  label: "?" }"#),
        "`ok: Approval` is a yes or a no: what it is about goes in `show`",
    );
    refused(
        &of(r#"ask clerk -> g: File { draft: f  label: "?" }"#),
        "holds a file, which is sent: `show` shows the one there is",
    );
    refused(
        &of(r#"ask clerk -> t: Text { draft: one  label: "?" }"#),
        "the `draft` of `t` is a Letter, where",
    );
    refused(
        &of(r#"ask clerk -> t: Letter { draft: Letter { to: "x" }  label: "?" }"#),
        "copies",
    );
    refused(
        &of(r#"ask clerk -> t: Text { draft: nobody  label: "?" }"#),
        "`nobody` is read before anything produces it",
    );
}

/// What a person let stand is still what a stranger wrote.
#[test]
fn a_draft_from_outside_leaves_its_mark_on_the_answer() {
    let of = |how: &str| {
        format!(
            r#"
use roles {{ clerk }}
tools mail {{
  url: MAIL_URL
  tool latest() -> Text untrusted "the newest mail"
  tool send(body: Text) -> Text once "send it"
}}
agent doer {{ provider: anthropic  model: "m"  key: K  tools: [send]  on fail {{ notify clerk "x" }} }}
workflow a() -> Text {{
  call latest() -> m: Text
  ask clerk -> text: Text {{ {how}: m  label: "What is wanted?" }}
  task go -> done: Text {{ by: doer  reads: [text]  goal: "do it"  ensure done != "" }}
  return done
}}"#
        )
    };
    let shown = Program::parse(&of("show"));
    assert!(shown.is_ok(), "{:?}", shown.err());
    refused(&of("draft"), "task `go` reads untrusted text");
}

#[test]
fn from_the_command_line() {
    let d = folder("cli", DESK);
    let begin = |j: &str| {
        let o = leash(
            &d,
            &[
                "run",
                ".",
                "--workflow",
                "letter",
                "--journal",
                j,
                "--as",
                "owner",
                "to=Bo",
            ],
        );
        assert_eq!(o.status.code(), Some(2), "{}", said(&o));
        said(&o)
    };
    begin("a.jsonl");
    let with = |j: &str, more: &[&str]| {
        let mut args = vec!["answer", j, "1.1", "provide", "--as", "clerk"];
        args.extend(more);
        leash(&d, &args)
    };
    let o = with("a.jsonl", &["--value", r#"{"copies": 2}"#]);
    assert!(o.status.success(), "{}", said(&o));
    let o = leash(&d, &["run", ".", "--journal", "a.jsonl"]);
    assert!(
        said(&o).contains("Bo: Thank you. x2, by hand"),
        "{}",
        said(&o)
    );
    // The record has the whole answer, and what was said of it.
    let on_record = answered(&d, "a.jsonl");
    assert_eq!(
        on_record[0]["value"],
        json!({"to": "Bo", "body": "Thank you.", "copies": 2, "note": "by hand"})
    );
    assert_eq!(on_record[0]["given"], json!({"copies": 2}));

    begin("b.jsonl");
    let o = with("b.jsonl", &[]);
    assert!(o.status.success(), "{}", said(&o));
    let o = leash(&d, &["run", ".", "--journal", "b.jsonl"]);
    assert!(
        said(&o).contains("Bo: Thank you. x1, by hand"),
        "{}",
        said(&o)
    );
    // Made into a test, it says the whole of it, and passes.
    let o = leash(&d, &["test", ".", "--from", "a.jsonl"]);
    assert!(said(&o).contains("it passes"), "{}", said(&o));
}

#[test]
fn over_http() {
    let d = folder("http", DESK);
    let s = serve(&d);
    let body = json!({"workflow": "letter", "inputs": {"to": "Bo"}, "as": "owner"});
    let (_, v) = s.post("/runs", body);
    let id = v["id"].as_str().unwrap().to_string();
    let run = format!("/runs/{id}");
    let v = s.until("/worklist?as=clerk", |v| {
        v["questions"].as_array().is_some_and(|q| q.len() == 1)
    });
    let q = &v["questions"][0];
    assert_eq!(q["show"]["body"], "Thank you.", "{q}");
    let ask = q["ask"].as_str().unwrap();
    let give = |value: Value| {
        let body = json!({"ask": ask, "answer": "provide", "value": value, "as": "clerk"});
        s.post(&format!("{run}/answers"), body)
    };
    // What is said is held to its type at once, the rest to nothing.
    let (code, v) = give(json!({"copies": "two"}));
    assert_eq!(code, 400, "{v}");
    assert!(v["error"].as_str().unwrap().contains("copies"), "{v}");
    let (code, v) = give(json!({"copy": 2}));
    assert_eq!(code, 400, "{v}");
    let why = "`copy` is no field of the answer, which has to, body, copies, note";
    assert!(v["error"].as_str().unwrap().contains(why), "{v}");
    let (code, v) = give(json!({"copies": 2, "note": null}));
    assert_eq!(code, 200, "{v}");
    // Sent again after a lost answer, it is the same one.
    let (code, v) = give(json!({"copies": 2, "note": null}));
    assert_eq!((code, &v["again"]), (200, &json!(true)), "{v}");
    let (code, v) = give(json!({"copies": 3}));
    assert_eq!(code, 409, "{v}");
    let v = s.until(&format!("{run}?as=owner"), |v| v["state"] == "done");
    assert!(v.to_string().contains("Bo: Thank you. x2, no note"), "{v}");
}

#[test]
fn a_caller_is_told_what_the_answer_starts_as() {
    let d = folder("door", DESK);
    let s = serve(&d);
    let (_, v) = s.post("/form", json!({"inputs": {"to": "Bo"}}));
    let id = v["id"]
        .as_str()
        .unwrap_or_else(|| panic!("{v}"))
        .to_string();
    let at = format!("/form/runs/{id}");
    let v = s.until(&at, |v| v["asks"].as_array().is_some_and(|a| !a.is_empty()));
    let q = &v["asks"][0];
    let whole = json!({"to": "Bo", "body": "Thank you.", "copies": 1, "note": null});
    assert_eq!(q["context"]["draft"], whole, "{q}");
    assert_eq!(q["schema"]["default"], whole, "{q}");
    let body = json!({"ask": q["ask"], "n": q["n"], "answer": "provide", "value": {"to": "Cy"}});
    for again in [Value::Null, json!(true)] {
        let (code, v) = s.post(&format!("{at}/answers"), body.clone());
        assert_eq!((code, &v["again"]), (200, &again), "{v}");
    }
    let v = s.until(&at, |v| v["state"] == "done");
    assert_eq!(v["result"], "Cy: Thank you. x1", "{v}");
}

const PLACES: &str = r#"
use roles { clerk }
type Address { street: Text, zip: Text, floor: Int?, by: Address? }
type Customer { id: Text, name: Text, address: Address, other: Address?, tags: List<Text>, limits: Map<Text, Int> }
fn ana() -> Customer = Customer {
  id: "c1", name: "Ana", address: Address { street: "Main 1", zip: "100", floor: 2, by: none }, other: none, tags: ["vip"], limits: Map { "day": 5, "week": 9 }
}
workflow correct(id: Text) -> Customer {
  ask clerk -> after: Customer {
    label: "Is this still right?"
    draft: ana()
    ensure after.id == id else "the id stays {id}"
    ensure after.address.zip.len == 3 else "a zip has three digits"
  }
  return after
}
"#;

/// A record inside a record is corrected field by field too; a list and a map
/// are given whole.
#[test]
fn a_record_inside_a_record() {
    all_pass(&format!(
        r#"{PLACES}
test "one field of it, and the rest of it" {{
  run correct(id: "c1") as clerk
  answer after with provide {{ address: {{ zip: "999" }}, limits: {{ "day": 1 }}, tags: [] }}
  expect result.address == Address {{ street: "Main 1", zip: "999", floor: 2, by: none }}
  expect result.limits == Map {{ "day": 1 }}
  expect result.tags == []
  expect result.name == "Ana"
}}
test "taken out" {{
  run correct(id: "c1") as clerk
  answer after with provide {{ address: {{ floor: none }} }}
  expect result.address.floor == none
  expect result.address.street == "Main 1"
}}
test "where none was, it is a whole one" {{
  run correct(id: "c1") as clerk
  answer after with provide {{ other: {{ zip: "999" }} }}
  answer after with provide {{ other: {{ street: "Side 2", zip: "999" }} }}
  expect result.other?.street == "Side 2"
  expect event output.rejected 1 times
}}
test "a name that is none of its fields" {{
  run correct(id: "c1") as clerk
  answer after with provide {{ address: {{ zp: "999" }} }} refused "`zp` is no field of `address`, which has street, zip, floor, by"
  answer after with draft {{ address: {{ zp: "999" }} }} as clerk who ana refused "`zp` is no field of `address`"
  answer after with provide
  expect result.address.zip == "100"
}}
test "half an answer of it, and the rest by another" {{
  run correct(id: "c1") as clerk
  answer after with draft {{ address: {{ zip: "999" }} }} as clerk who ana
  answer after with pass "bo" as clerk who ana
  answer after with provide {{ address: {{ floor: 7 }} }} as clerk who bo
  expect result.address == Address {{ street: "Main 1", zip: "999", floor: 7, by: none }}
}}
test "refused, and on from there" {{
  run correct(id: "c1") as clerk
  answer after with provide {{ name: "Anna", address: {{ zip: "12" }} }}
  answer after with provide {{ address: {{ zip: "222" }} }}
  expect result.name == "Anna"
  expect result.address == Address {{ street: "Main 1", zip: "222", floor: 2, by: none }}
}}
"#
    ));
}

/// Asked again, a question is open: what is wrong with an answer is said, and
/// not that there was one before it.
#[test]
fn asked_again_over_http() {
    let d = folder("again", PLACES);
    let s = serve(&d);
    let body = json!({"workflow": "correct", "inputs": {"id": "c1"}, "as": "clerk"});
    let (_, v) = s.post("/runs", body);
    let run = format!("/runs/{}", v["id"].as_str().unwrap());
    let asked = |n: u64| {
        let what = format!("{run}?as=clerk");
        s.until(&what, |v| v["pending"][0]["n"] == n)["pending"][0]["id"].clone()
    };
    let ask = asked(0);
    let give = |value: Value| {
        let body = json!({"ask": ask, "answer": "provide", "value": value, "as": "clerk"});
        s.post(&format!("{run}/answers"), body)
    };
    let wrong = || {
        for (value, why) in [
            (json!([]), "the question wants Customer"),
            (json!({"nam": 1}), "`nam` is no field of the answer"),
            (json!({"address": {"zip": 1}}), "zip"),
        ] {
            let (code, v) = give(value);
            assert_eq!(code, 400, "{v}");
            assert!(v["error"].as_str().unwrap().contains(why), "{v}");
        }
    };
    wrong();
    assert_eq!(give(json!({"address": {"zip": "12"}})).0, 200);
    asked(1);
    wrong();
    let last = json!({"address": {"zip": "123"}});
    assert_eq!(give(last.clone()).0, 200);
    s.until(&format!("{run}?as=clerk"), |v| v["state"] == "done");
    let (code, v) = give(last);
    assert_eq!((code, &v["again"]), (200, &json!(true)), "{v}");
    assert_eq!(give(json!({"name": "Bo"})).0, 409);
}
