//! What the readers of the fourteenth outside round still called missing in
//! what a program does with its data and its cases: a condition on a task, a
//! run that begins when something changes, a signal kept for longer than two
//! days, values of the whole program with their types, a step that stops
//! every run of a workflow, a lock that says what it is for, what a run has so
//! far, and a step redone in a run that goes on in the place of the old one.

mod support_port;

use leash::Program;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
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
        .join(format!("leash-fifteenth-{}", std::process::id()))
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

// ---- `cancel every`

const OFFICE: &str = r#"
use roles { owner, clerk }

workflow claim(id: Text) -> Text {
  ask clerk -> fine: Bool { label: "Is it in order?"  show: id }
  return "{id}: {fine}"
}

workflow account(user: Text) -> Text {
  one per user
  ask clerk -> go: Bool { label: "Go on?"  show: user }
  return user
}

workflow close_office(why: Text) -> Text {
  cancel every claim why -> stopped
  cancel every account "closed"
  return "{stopped} stopped"
}

test "each run that goes on is stopped" {
  given claim("c-1") waiting
  given claim("c-2") running
  given claim("c-3") done returns "fine"
  given account("ana") running
  run close_office(why: "flood") as owner
  expect result == "2 stopped"
  expect cancelled claim("c-1") "flood"
  expect cancelled claim("c-2")
  expect !cancelled claim("c-3")
  expect cancelled account("ana") "closed"
}
"#;

#[test]
fn one_step_stops_every_run_of_a_workflow() {
    all_pass(OFFICE);
    refused(
        &OFFICE.replace("cancel every claim why", "cancel every clam why"),
        "clam",
    );
}

#[test]
fn every_run_stops_under_a_server() {
    let d = folder("every", OFFICE);
    let s = serve(&d);
    let ids: Vec<String> = ["c-1", "c-2"]
        .iter()
        .map(|id| s.begin("claim", json!({"id": id}), "owner", "o"))
        .collect();
    s.list("as=clerk", 2);
    let by = s.begin("close_office", json!({"why": "flood"}), "owner", "o");
    assert_eq!(s.output(&by), "2 stopped");
    for id in ids {
        s.output(&id);
        let (_, r) = s.ask("GET", &format!("/runs/{id}?as=owner"), None);
        assert_eq!(r["state"], "cancelled", "{r}");
    }
}

// ---- a signal that is kept

const PALLETS: &str = r#"
use roles { owner, yard }

type Pallet { id: Text }
signal pallet: Pallet kept 30d
signal bell: Pallet

workflow load(truck: Text) -> Text {
  ask yard -> ready: Bool { label: "Is the truck there?"  show: truck }
  wait for signal pallet timeout 1h -> p
  return p?.id ?? "none"
}

test "a pallet that came twenty days early is there" {
  run load(truck: "T-1") as owner
  signal pallet(Pallet { id: "P-1" })
  later 20d
  answer ready with provide true as yard
  expect result == "P-1"
}
"#;

#[test]
fn a_signal_says_how_long_it_is_kept() {
    all_pass(PALLETS);
    let short = PALLETS.replace("kept 30d", "kept 1h");
    let p = Program::parse(&short).unwrap();
    assert!(p.test().iter().all(|r| !r.failures.is_empty()));
    refused(&PALLETS.replace("kept 30d", "kept 4000d"), "kept");
}

// ---- `use context` with types

const CONTEXT: &str = r#"
use roles { owner }
use context { quota: Int, plan: Plan, note: Text? }

type Plan = "free" | "paid"

workflow part(n: Int) -> Text {
  return match plan { "free" => "free {n + quota}"  "paid" => "paid" }
}

workflow whole(n: Int) -> Text {
  run part(n: n) -> a
  return "{a} {note ?? "-"}"
}

test "both read it" {
  given quota = 2
  given plan = "free"
  run whole(n: 1) as owner
  expect result == "free 3 -"
}
test "of its type" {
  given quota = "two"
  given plan = "free"
  run whole(n: 1) as owner
  expect refused "expected Int"
}
"#;

#[test]
fn a_value_of_the_whole_program_has_its_type() {
    all_pass(CONTEXT);
    refused(&CONTEXT.replace("{n + quota}", "{quota.upper}"), "upper");
    refused(&CONTEXT.replace("plan: Plan", "plan: Plans"), "Plans");
    let d = folder("context", CONTEXT);
    let run = |context: &str| {
        said(&leash(
            &d,
            &[
                "run",
                "main.leash",
                "--workflow",
                "whole",
                "--as",
                "owner",
                "--input",
                "{\"n\":1}",
                "--context",
                context,
            ],
        ))
    };
    let good = run("{\"quota\":2,\"plan\":\"free\"}");
    assert!(good.contains("free 3 -"), "{good}");
    let bad = run("{\"quota\":\"two\",\"plan\":\"free\"}");
    assert!(bad.contains("quota") && bad.contains("Int"), "{bad}");
    let none = run("{\"plan\":\"free\"}");
    assert!(none.contains("quota"), "{none}");
}

// ---- a condition on a task

const PACK: &str = r#"
use roles { owner }

type Order { id: Text  lines: List<Text>  note: Text? }

notes desk { free: Int = 0 }

agent clerk { provider: anthropic  model: "claude-haiku-5-5" }

workflow pack(order: Order) -> Text {
  agent: clerk
  task greet -> card: Text? {
    require order.note != none else skip
    goal: "Write a card from {order.note.upper}"
    ensure card.exists
  }
  task list -> out: Text {
    require order.lines.len > 0 else "order {order.id} is empty"
    require desk.free > 0 else wait timeout 3d
    goal: "Pack {order.lines.join(", ")}"
    ensure out.words > 0
  }
  return "{card ?? "no card"} / {out}"
}

workflow open() -> Int {
  note desk.free += 1
  return desk.free
}

test "no note: no card, no model asked" {
  given desk.free = 1
  task list returns "packed"
  run pack(order: Order { id: "o1", lines: ["a"], note: none }) as owner
  expect result == "no card / packed"
}
test "all of it" {
  given desk.free = 1
  task greet returns "Hello"
  task list returns "packed"
  run pack(order: Order { id: "o1", lines: ["a"], note: "hi" }) as owner
  expect result == "Hello / packed"
}
test "empty" {
  given desk.free = 1
  run pack(order: Order { id: "o1", lines: [], note: none }) as owner
  expect failed "order o1 is empty"
}
test "waits" {
  run pack(order: Order { id: "o1", lines: ["a"], note: none }) as owner
  expect waiting
}
test "too long" {
  run pack(order: Order { id: "o1", lines: ["a"], note: none }) as owner
  later 4d
  expect failed "did not hold within 3d"
}
"#;

#[test]
fn a_task_says_what_must_hold_before_it() {
    all_pass(PACK);
    // What is asked is known inside the task, and nowhere else.
    refused(
        &PACK.replace(
            "return \"{card ??",
            "say order.note.upper  return \"{card ??",
        ),
        "may be none",
    );
    // One that may be left out gives nothing then.
    refused(
        &PACK.replace("card: Text?", "card: Text"),
        "make its type `Text?`",
    );
    refused(
        &PACK.replace("order.lines.len > 0 else", "order.lines.len else"),
        "true or false",
    );
}

/// A stand-in for a model: hands in `packed`, and counts what it was asked.
fn model() -> (u16, Arc<AtomicUsize>) {
    let at = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = at.local_addr().unwrap().port();
    let asked = Arc::new(AtomicUsize::new(0));
    let count = asked.clone();
    std::thread::spawn(move || {
        for stream in at.incoming().flatten() {
            let mut reader = BufReader::new(&stream);
            let (mut line, mut length) = (String::new(), 0);
            while reader.read_line(&mut line).unwrap_or(0) > 2 {
                if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
                    length = n.trim().parse().unwrap();
                }
                line.clear();
            }
            let mut body = vec![0u8; length];
            let _ = reader.read_exact(&mut body);
            count.fetch_add(1, Ordering::SeqCst);
            let said = json!({"out": "packed"}).to_string();
            let reply = json!({"content": [{"type": "text", "text": said}],
                "stop_reason": "end_turn", "usage": {"input_tokens": 9, "output_tokens": 4}})
            .to_string();
            let _ = write!(
                &stream,
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}",
                reply.len()
            );
        }
    });
    (port, asked)
}

/// Under a server the run waits and asks no model; it goes on as soon as the
/// condition holds, also when the server was another one meanwhile.
#[test]
fn a_task_waits_for_its_condition_and_asks_no_model_until_then() {
    let (port, asked) = model();
    let src = PACK.replace(
        "model: \"claude-haiku-5-5\"",
        &format!("model: \"m\"  url: \"http://127.0.0.1:{port}\"  key: K"),
    );
    let d = folder("waits", &src);
    let order = json!({"order": {"id": "o1", "lines": ["a"], "note": null}});
    let first = serve(&d);
    let run = first.begin("pack", order, "owner", "o");
    let waits = |s: &Served| {
        let (_, l) = s.ask("GET", &format!("/runs/{run}?as=owner"), None);
        l["state"] == "waiting"
    };
    until(|| waits(&first), || journals(&d));
    drop(first);
    let second = serve(&d);
    std::thread::sleep(Duration::from_millis(1500));
    assert!(waits(&second), "{}", journals(&d));
    assert_eq!(asked.load(Ordering::SeqCst), 0);
    second.begin("open", json!({}), "owner", "o");
    assert_eq!(second.output(&run), "no card / packed", "{}", journals(&d));
    // The one that was left out asked nothing.
    assert_eq!(asked.load(Ordering::SeqCst), 1);
}

// ---- a run that begins because something changed

const SHOP: &str = r#"
use roles { owner, clerk }
notes shop { mugs: Int = 5, bowls: Int = 5 }
type Customer { id: Text  tier: Text }
memory customers: Customer by id
queue jobs: Job by id
type Job { id: Text }

team { goal: "x"  metric margin: Int = 50 }

workflow set_mugs(to: Int) -> Int { note shop.mugs = to  return shop.mugs }
workflow set_bowls(to: Int) -> Int { note shop.bowls = to  return shop.bowls }
workflow margins(to: Int) -> Int { post margin = to  return margin }
workflow write(id: Text, tier: Text) -> Text { remember customers(id) { tier: tier }  return tier }
workflow add(id: Text) -> Text { let j = Job { id: id }  add jobs j  return id }

workflow restock() -> Text {
  when shop.mugs < 3 as owner
  return "ordered at {shop.mugs}"
}
workflow tell(now: Int) -> Text {
  on change shop.mugs as clerk
  return "mugs {now}"
}
workflow alarm() -> Text {
  when margin > 85 || shop.bowls == 0 as owner
  return "alarm"
}
workflow greet(who: Customer) -> Text {
  on change customers as clerk
  return "hello {who.id} {who.tier}"
}
workflow busy() -> Text {
  when jobs.figures().ready > 1 as owner
  return "busy"
}

test "falls under" {
  run set_mugs(to: 2) as owner
  expect begun restock 1 times
  expect begun tell(now: 2) 1 times
  expect begun alarm 0 times
  run set_mugs(to: 1) as owner
  expect begun restock 0 times
  expect begun tell(now: 1) 1 times
  run set_mugs(to: 4) as owner
  expect begun restock 0 times
  run set_mugs(to: 0) as owner
  expect begun restock 1 times
}
test "as given it is nothing new" {
  given shop.mugs = 1
  run set_mugs(to: 2) as owner
  expect begun restock 0 times
  expect begun tell(now: 2)
}
test "a figure" {
  run margins(to: 90) as owner
  expect begun alarm 1 times
  run set_bowls(to: 0) as owner
  expect begun alarm 0 times
}
test "a record" {
  run write(id: "ana", tier: "gold") as owner
  expect begun greet(who: Customer { id: "ana", tier: "gold" }) 1 times
}
test "a queue" {
  run add(id: "a") as owner
  expect begun busy 0 times
  run add(id: "b") as owner
  expect begun busy 1 times
}
"#;

#[test]
fn a_run_begins_when_what_is_kept_changes() {
    all_pass(SHOP);
}

#[test]
fn what_may_begin_a_run_is_checked() {
    let of = |settings: &str, inputs: &str| {
        format!(
            r#"
use roles {{ owner, clerk }}
notes shop {{ mugs: Int = 5 }}
type Customer {{ id: Text  tier: Text }}
memory customers: Customer by id
workflow a({inputs}) -> Text {{
  {settings}
  return "a"
}}
"#
        )
    };
    accepted(&of("when shop.mugs < 3 as owner", ""));
    accepted(&of("when shop.mugs < 3 as owner", "x: Int = 2"));
    accepted(&of("on change shop.mugs as owner", ""));
    accepted(&of("on change shop.mugs as owner", "n: Int, more: Int = 1"));
    accepted(&of("on change customers as clerk", "c: Customer"));
    refused(
        &of("when shop.mugs < 3 as owner", "x: Int"),
        "needs a default",
    );
    refused(&of("when 1 < 3 as owner", ""), "nothing it reads changes");
    refused(&of("when shop.mugs as owner", ""), "true or false");
    refused(&of("when shop.mugs < 3 as nobody", ""), "not declared");
    refused(&of("when shop.mugs < 3", ""), "as whom");
    refused(&of("when x < 3 as owner", "x: Int"), "is an input of a run");
    refused(
        &of("on change shop.mugs as clerk", "n: Text"),
        "what changed",
    );
    refused(
        &of("on change customers as clerk", "c: Customer, n: Int"),
        "needs a default",
    );
    refused(
        &of(
            "access { run: [owner] }\n  on change shop.mugs as clerk",
            "",
        ),
        "may not run",
    );
    refused(
        &of("notes { left: Int = 0 }\n  when left > 3 as owner", ""),
        "a note of `a` itself",
    );
}

/// What goes round for ever is refused; what puts right what it waits for is
/// not, and has an end all the same.
#[test]
fn runs_that_begin_one_another_by_what_they_change_have_an_end() {
    let round = r#"
use roles { owner }
notes shop { mugs: Int = 5, bowls: Int = 5 }
workflow a(n: Int) -> Text {
  on change shop.mugs as owner
  if n > 0 { note shop.bowls = n - 1 }
  return "a"
}
workflow b(n: Int) -> Text {
  on change shop.bowls as owner
  if n > 0 { note shop.mugs = n - 1 }
  return "b"
}
"#;
    refused(round, "begins itself by what it changes");
    accepted(&round.replacen("as owner", "as owner\n  depth: 4", 1));
    // Another note of the same set is not what it is told of.
    accepted(
        &round
            .replace("note shop.mugs = n - 1", "note shop.bowls = 1")
            .replacen("on change shop.bowls", "on change shop.mugs", 1),
    );
    let d = folder(
        "rounds",
        r#"
use roles { owner }
notes shop { sold: Int = 0 }
workflow silly() -> Int {
  when shop.sold > 3 as owner
  note shop.sold = 0
  note shop.sold = 10
  return 1
}
workflow start() -> Int { note shop.sold = 9  return 1 }
"#,
    );
    let o = leash(
        &d,
        &[
            "run",
            "main.leash",
            "--workflow",
            "start",
            "--as",
            "owner",
            "--runs",
            "runs",
        ],
    );
    assert!(o.status.success(), "{}", said(&o));
    let last = |all: &str| all.contains("is not played once more: 32 of it");
    until(|| last(&journals(&d)), || journals(&d));
}

fn journals(d: &Path) -> String {
    let all = std::fs::read_dir(d.join("runs")).into_iter().flatten();
    let all = all.flatten().map(|f| f.path());
    all.filter(|p| p.extension().is_some_and(|e| e == "jsonl"))
        .map(|p| std::fs::read_to_string(p).unwrap_or_default())
        .collect()
}

fn until(ok: impl Fn() -> bool, said: impl Fn() -> String) {
    let from = Instant::now();
    while !ok() {
        assert!(from.elapsed() < Duration::from_secs(60), "{}", said());
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The runs of one workflow in a folder, and what each gave.
fn gave(d: &Path, workflow: &str) -> Vec<String> {
    let all = std::fs::read_dir(d.join("runs")).into_iter().flatten();
    let mut out = vec![];
    for f in all.flatten().map(|f| f.path()) {
        let text = std::fs::read_to_string(&f).unwrap_or_default();
        let line = |kind: &str| {
            let at = format!("\"kind\":\"{kind}\"");
            let l = text.lines().find(|l| l.contains(&at))?;
            serde_json::from_str::<Value>(l).ok()
        };
        let (Some(from), Some(end)) = (line("run.started"), line("run.done")) else {
            continue;
        };
        if from["data"]["workflow"] == workflow {
            out.push(end["data"]["output"].as_str().unwrap_or("").to_string());
        }
    }
    out.sort();
    out
}

/// A write of a run, of a person with nobody there, and of a person while a
/// server runs: each begins it, and each once.
#[test]
fn whoever_writes_it_the_run_begins_once() {
    let d = folder("whoever", SHOP);
    let set = |to: &str| {
        let o = leash(
            &d,
            &["notes", ".", "shop", "set", "mugs", to, "--runs", "runs"],
        );
        assert!(o.status.success(), "{}", said(&o));
    };
    let o = leash(
        &d,
        &[
            "run",
            "main.leash",
            "--workflow",
            "set_mugs",
            "--input",
            "{\"to\":2}",
            "--as",
            "owner",
            "--runs",
            "runs",
        ],
    );
    assert!(o.status.success(), "{}", said(&o));
    until(|| gave(&d, "restock").len() == 1, || journals(&d));
    until(|| gave(&d, "tell").len() == 1, || journals(&d));
    // Nobody is there: whoever ticks sees it.
    set("6");
    let o = leash(&d, &["tick", ".", "--runs", "runs"]);
    assert!(said(&o).contains("tell"), "{}", said(&o));
    set("1");
    let o = leash(&d, &["tick", ".", "--runs", "runs"]);
    assert!(said(&o).contains("restock"), "{}", said(&o));
    let o = leash(&d, &["tick", ".", "--runs", "runs"]);
    assert!(said(&o).contains("nothing to begin"), "{}", said(&o));
    until(|| gave(&d, "restock").len() == 2, || journals(&d));
    let s = serve(&d);
    let (_, l) = s.ask("GET", "/listeners?as=owner", None);
    assert_eq!(l["changes"][0]["on"], "when shop.mugs < 3", "{l}");
    set("0");
    until(|| gave(&d, "tell").len() == 4, || journals(&d));
    set("8");
    until(|| gave(&d, "tell").len() == 5, || journals(&d));
    set("2");
    until(|| gave(&d, "restock").len() == 3, || journals(&d));
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(gave(&d, "restock").len(), 3);
}

/// A run stopped between the record it wrote and telling of it tells of it
/// when it goes on.
#[test]
fn a_record_written_before_a_stop_is_told_of_after_it() {
    let d = folder("stopped", SHOP);
    let run = |more: &[&str]| {
        let mut args = vec![
            "run",
            "main.leash",
            "--workflow",
            "write",
            "--input",
            "{\"id\":\"ana\",\"tier\":\"gold\"}",
            "--as",
            "owner",
            "--journal",
            "runs/w.jsonl",
        ];
        args.extend(more);
        leash(&d, &args)
    };
    assert!(run(&[]).status.success());
    until(|| gave(&d, "greet") == ["hello ana gold"], || journals(&d));
    // As it stood when the process died, and the run it begins never begun.
    let at = d.join("runs/w.jsonl");
    let text = std::fs::read_to_string(&at).unwrap();
    let cut: Vec<&str> = text
        .lines()
        .take_while(|l| !l.contains("\"when.began\""))
        .collect();
    assert!(cut.last().unwrap().contains("memory.written"));
    std::fs::write(&at, cut.join("\n") + "\n").unwrap();
    for f in std::fs::read_dir(d.join("runs")).unwrap().flatten() {
        if f.file_name().to_string_lossy().contains("greet") {
            std::fs::remove_file(f.path()).unwrap();
        }
    }
    let o = run(&[]);
    assert!(o.status.success(), "{}", said(&o));
    until(|| gave(&d, "greet") == ["hello ana gold"], || journals(&d));
    // Told once: a run that is over is played again and begins nothing.
    assert!(run(&[]).status.success());
    let told = std::fs::read_to_string(&at).unwrap();
    assert_eq!(told.matches("\"when.began\"").count(), 1);
}

/// What someone outside wrote is still theirs in the run it begins.
#[test]
fn what_changed_keeps_its_mark() {
    let of = |mark: &str| {
        format!(
            r#"
use roles {{ owner }}
notes shop {{ word: Text{mark} = "" }}
tools web {{
  tool post_note(text: Text) -> Text acts "Posts a note."
}}
workflow a(w: Text) -> Text {{
  on change shop.word as owner
  call post_note(text: w) -> r: Text
  return r
}}
"#
        )
    };
    refused(&of(" untrusted"), "note `shop.word`, marked untrusted");
    accepted(&of(""));
}

// ---- `lock ... guards ...`

const BANK: &str = r#"
use roles { owner }
type Balance { id: Text  cents: Int }
memory balances: Balance by id
notes shop { mugs: Int = 5 }
lock account(id: Text) guards balances
lock desk guards shop

workflow move(from: Text, to: Text, cents: Int) -> Int {
  left = hold account(from), account(to) {
    recall balances(from) -> a
    recall balances(to) -> b
    remember balances(from) { cents: (a?.cents ?? 0) - cents }
    remember balances(to) { cents: (b?.cents ?? 0) + cents }
    yield (a?.cents ?? 0) - cents
  }
  return left
}

workflow open(ids: List<Text>) -> Int {
  for id in ids { hold account(id) { remember balances(id) { cents: 0 } } }
  n = hold desk shared { yield shop.mugs }
  hold desk { note shop.mugs = n - 1 }
  return n
}

workflow watcher() -> Int {
  wait until shop.mugs > 1 timeout 1h -> ok
  return 1
}

test "moves" {
  given balances("a") = { id: "a", cents: 10 }
  run move(from: "a", to: "b", cents: 4) as owner
  expect result == 6
}
test "opens" { run open(ids: ["a", "b"]) as owner  expect result == 5 }
"#;

#[test]
fn what_a_lock_guards_is_used_where_it_is_held() {
    all_pass(BANK);
    let with = |steps: &str| {
        BANK.replace(
            "workflow watcher() -> Int {",
            &format!("workflow late(id: Text, ids: List<Text>) -> Int {{\n{steps}\n  return 1\n}}\nworkflow watcher() -> Int {{"),
        )
    };
    for (steps, why) in [
        (
            "  remember balances(id) { cents: 1 }",
            "`balances` is guarded by the lock `account`: change it inside `hold account(id) { ... }`",
        ),
        (
            "  recall balances(id) -> b",
            "inside `hold account(id) shared { ... }`",
        ),
        (
            "  hold account(id) { remember balances(\"x\") { cents: 1 } }",
            "Hold the one this step names, `hold account(\"x\") { ... }`",
        ),
        // The `id` of the loop is not the one that was held.
        (
            "  hold account(id) { for id in ids { remember balances(id) { cents: 1 } } }",
            "is of another key",
        ),
        (
            "  hold account(id) shared { remember balances(id) { cents: 1 } }",
            "`account` is held `shared` here, by others at the same time too",
        ),
        (
            "  note shop.mugs = 1",
            "change it inside `hold desk { ... }`",
        ),
        (
            "  if shop.mugs > 2 { say \"many\" }",
            "read it inside `hold desk shared { ... }`",
        ),
    ] {
        refused(&with(steps), why);
    }
    for steps in [
        "  hold account(id) shared { recall balances(id) -> b }",
        "  hold account(id) { if ids.len > 0 { remember balances(id) { cents: 1 } } }",
        "  hold desk { note shop.mugs += 1 }",
    ] {
        accepted(&with(steps));
    }
}

#[test]
fn what_a_lock_may_guard_is_checked() {
    for (line, why) in [
        ("lock two guards shop", "the lock `desk` guards it already"),
        ("lock two guards shp", "did you mean `shop`?"),
        (
            "notes till { cents: Int = 0 }\nlock two(id: Text) guards till",
            "What guards it has no key",
        ),
        (
            "notes till { cents: Int = 0 }\nlock two at most 2 guards till",
            "A lock that guards is held by one",
        ),
    ] {
        refused(&format!("{BANK}\n{line}\n"), why);
    }
}

// ---- `-=`

const TILL: &str = r#"
use roles { owner }
team { goal: "x"  metric margin: Int = 50 }
notes shop { mugs: Int = 5, till: Money = 10.00 EUR, rate: Number = 1.5, names: List<Text> = ["a"] }
main(n: Int) -> Text {
  notes { runs: Int = 3 }
  note shop.mugs -= n + 1
  note shop.till -= 2.50 EUR
  note shop.till += 0.10 EUR
  note shop.rate -= 0.25
  note runs -= 1
  post margin -= n * 2
  return "{shop.mugs} {shop.till} {shop.rate} {runs} {margin}"
}
test "less" { run main(n: 1) as owner  expect result == "3 7.60 EUR 1.25 2 48" }
"#;

#[test]
fn a_note_goes_down_as_it_goes_up() {
    all_pass(TILL);
    refused(
        &TILL.replace("shop.rate -= 0.25", "shop.names -= \"a\""),
        "is written anew: `note shop.names = shop.names.filter(x => x != gone)`",
    );
    accepted(&TILL.replace(
        "shop.rate -= 0.25",
        "shop.names = shop.names.filter(x => x != \"a\")",
    ));
}

// ---- What a run has so far

const ORDER: &str = r#"
use roles { clerk, owner }
use context { shop: Text }
notes log { lines: List<Text> = [] }

workflow put(x: Text) -> Text { note log.lines += [x]  return x }

workflow order(id: Text) -> Text {
  one per id
  on cancel { notify clerk "order {id} is off" }
  run put("reserve") -> a
  undo { run put("unreserve") -> b }
  ask clerk -> address: Text { label: "Where to?" }
  run put("ship to {address}") -> c
  undo { run put("recall from {address}") -> d }
  ask clerk -> fine: Bool { label: "All well?" }
  return "{address} {fine}"
}
"#;

fn answer(d: &Path, run: &str, id: &str, value: &str) {
    let o = leash(
        d,
        &[
            "answer", run, id, "provide", "--as", "clerk", "--value", value,
        ],
    );
    assert!(o.status.success(), "{}", said(&o));
    let o = leash(
        d,
        &[
            "run",
            ".",
            "--journal",
            run,
            "--as",
            "clerk",
            "--runs",
            "runs",
        ],
    );
    assert_ne!(o.status.code(), Some(1), "{}", said(&o));
}

fn status(d: &Path, run: &str, more: &[&str]) -> Value {
    let o = leash(d, &[&["status", run, "--format", "json"], more].concat());
    serde_json::from_slice(&o.stdout).unwrap_or_else(|_| panic!("{}", said(&o)))
}

fn asked(d: &Path, run: &str) -> String {
    let s = status(d, run, &[]);
    s["pending"][0]["id"].as_str().unwrap_or("").to_string()
}

fn log(d: &Path) -> String {
    said(&leash(d, &["notes", ".", "log", "--runs", "runs"]))
}

/// An order whose first question is answered, and that waits on the second.
fn ordered(name: &str) -> PathBuf {
    let d = folder(name, ORDER);
    let begun = [
        "run",
        ".",
        "--workflow",
        "order",
        "--input",
        r#"{"id":"o1"}"#,
        "--context",
        r#"{"shop":"s"}"#,
        "--as",
        "clerk",
        "--runs",
        "runs",
        "--journal",
        "runs/a.jsonl",
    ];
    let o = leash(&d, &begun);
    assert_ne!(o.status.code(), Some(1), "{}", said(&o));
    answer(&d, "runs/a.jsonl", &asked(&d, "runs/a.jsonl"), "Paris");
    d
}

#[test]
fn a_run_gives_the_values_it_has_when_asked() {
    let d = ordered("values");
    let s = status(&d, "runs/a.jsonl", &["--values", "yes"]);
    assert_eq!(s["inputs"], json!({"id": "o1"}));
    let of = |name: &str| {
        let steps = s["steps"].as_array().unwrap().iter();
        let mut its = steps.filter(|s| s["path"].as_str().unwrap().ends_with(name));
        its.next().map(|s| s["value"].clone())
    };
    assert_eq!(of("/address"), Some(json!("Paris")), "{s}");
    assert_eq!(of("/fine"), Some(Value::Null), "{s}");
    // Only when asked: a status is read by many, and values may be long.
    let s = status(&d, "runs/a.jsonl", &[]);
    assert!(
        s["inputs"].is_null() && !s.to_string().contains("\"value\""),
        "{s}"
    );
}

// ---- A step redone, and the run it was in ends

#[test]
fn a_run_redone_takes_the_place_of_the_old_one() {
    let d = ordered("redo");
    assert!(
        log(&d).contains(r#"["reserve","ship to Paris"]"#),
        "{}",
        log(&d)
    );
    let redo = |to: &str| {
        let args = [
            "fork",
            ".",
            "runs/a.jsonl",
            "--to",
            to,
            "--before",
            "address",
        ];
        leash(
            &d,
            &[&args[..], &["--instead", "yes", "--as", "clerk"]].concat(),
        )
    };
    // The new one is found from the old: beside it.
    let o = redo("b.jsonl");
    let to = said(&o).replace('\\', "/");
    assert!(to.contains("--to runs/b.jsonl"), "{to}");
    let o = redo("runs/b.jsonl");
    assert!(o.status.success(), "{}", said(&o));
    // Cut short between the two: asked again, it goes on where it was.
    std::fs::remove_file(d.join("runs/b.jsonl")).unwrap();
    let o = redo("runs/c.jsonl");
    assert!(
        said(&o).contains("ended for `b` to go on from event 7"),
        "{}",
        said(&o)
    );
    let o = redo("runs/b.jsonl");
    assert!(o.status.success(), "{}", said(&o));
    // What came after the point is undone, what came before is not: the new
    // run goes on with it.
    let now = r#"["reserve","ship to Paris","recall from Paris"]"#;
    assert!(log(&d).contains(now), "{}", log(&d));
    let old = status(&d, "runs/a.jsonl", &[]);
    assert_eq!(
        (&old["state"], &old["goes_on"]),
        (&json!("cancelled"), &json!("b"))
    );
    // Nobody is told that the order is off: it goes on.
    let lines = std::fs::read_to_string(d.join("runs/a.jsonl")).unwrap();
    assert!(!lines.contains("is off"), "{lines}");
    // It is done once, and says so.
    assert!(said(&redo("runs/c.jsonl")).contains("run `b` goes on in its place already"));
    // The new one asks again, and holds the place there is for the order.
    let play = [
        "run",
        ".",
        "--journal",
        "runs/b.jsonl",
        "--as",
        "clerk",
        "--runs",
        "runs",
    ];
    let o = leash(&d, &play);
    assert_ne!(o.status.code(), Some(1), "{}", said(&o));
    answer(&d, "runs/b.jsonl", &asked(&d, "runs/b.jsonl"), "Oslo");
    let place = std::fs::read_dir(d.join("runs/.one")).unwrap();
    let place = place
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().is_some_and(|x| x == "json"));
    let place = std::fs::read_to_string(place.unwrap()).unwrap();
    assert!(place.contains(r#""run":"b""#), "{place}");
    // Stopped now, it puts right all that was done in both.
    let o = leash(&d, &["cancel", ".", "runs/b.jsonl", "--as", "clerk"]);
    assert!(o.status.success(), "{}", said(&o));
    let all = r#""recall from Paris","ship to Oslo","recall from Oslo","unreserve"]"#;
    assert!(log(&d).contains(all), "{}", log(&d));
}

#[test]
fn a_run_that_has_ended_is_not_gone_on_in_the_place_of() {
    let d = ordered("redo-ended");
    let o = leash(&d, &["cancel", ".", "runs/a.jsonl", "--as", "clerk"]);
    assert!(o.status.success(), "{}", said(&o));
    let args = [
        "fork",
        ".",
        "runs/a.jsonl",
        "--to",
        "runs/b.jsonl",
        "--before",
        "address",
    ];
    let o = leash(&d, &[&args[..], &["--instead", "yes"]].concat());
    assert!(
        said(&o).contains("the run has ended (cancelled)"),
        "{}",
        said(&o)
    );
    assert!(!d.join("runs/b.jsonl").exists());
    let o = leash(&d, &args);
    assert!(o.status.success(), "{}", said(&o));
}

/// An `undo { … }` below a note answers for it only where it names it: what
/// else was kept above it stands, and is said.
#[test]
fn a_note_that_no_undo_names_is_said_to_stand() {
    let program = r#"
use roles { owner }
notes books { sold: Int = 0  plain: Int = 0  seen: Int = 0 }
type Guest { id: Text, at: Text }
memory guests: Guest by id
queue jobs: Guest by id

workflow order(id: Text) -> Text {
  one per id
  ask owner -> address: Text { label: "Where to?" }
  note books.plain += 1
  note books.sold += 1
  remember guests(id) { at: address }
  undo { note books.sold -= 1  forget guests(id) }
  note books.seen += 1
  undo
  add jobs { id: id, at: address }
  ask owner -> fine: Bool { label: "All well?" }
  return address
}
"#;
    let d = folder("redo-note", program);
    let begun = [
        "run",
        ".",
        "--input",
        r#"{"id":"o1"}"#,
        "--as",
        "owner",
        "--runs",
        "runs",
        "--journal",
        "runs/a.jsonl",
    ];
    let o = leash(&d, &begun);
    assert_ne!(o.status.code(), Some(1), "{}", said(&o));
    let id = asked(&d, "runs/a.jsonl");
    let o = leash(
        &d,
        &[
            "answer",
            "runs/a.jsonl",
            &id,
            "provide",
            "--as",
            "owner",
            "--value",
            "Paris",
        ],
    );
    assert!(o.status.success(), "{}", said(&o));
    let o = leash(&d, &begun);
    assert_ne!(o.status.code(), Some(1), "{}", said(&o));
    let o = leash(
        &d,
        &[
            "fork",
            ".",
            "runs/a.jsonl",
            "--to",
            "runs/b.jsonl",
            "--before",
            "address",
            "--instead",
            "yes",
        ],
    );
    let words = said(&o);
    assert_ne!(o.status.code(), Some(1), "{words}");
    let stand: Vec<&str> = (words.lines())
        .filter(|l| l.contains("no `undo` stands after it"))
        .collect();
    assert_eq!(stand.len(), 2, "{words}");
    assert!(stand[0].contains("wrote `books.plain`"), "{words}");
    assert!(stand[1].contains("added to `jobs`"), "{words}");
}

#[test]
fn a_server_redoes_a_step_in_the_place_of_the_old_run() {
    let d = folder("redo-served", ORDER);
    let s = serve(&d);
    let (code, v) = s.post(
        "/runs",
        json!({"workflow": "order", "as": "clerk", "inputs": {"id": "o1"}, "context": {"shop": "s"}}),
    );
    assert_eq!(code, 201, "{v}");
    let a = v["id"].as_str().unwrap().to_string();
    let next = |run: &str, label: &str| {
        let mut id = String::new();
        until_s(&format!("{label} of {run}"), || {
            let (_, v) = s.ask("GET", &format!("/runs/{run}?as=clerk"), None);
            let q = v["pending"][0].clone();
            id = q["id"].as_str().unwrap_or("").into();
            q["message"] == *label
        });
        id
    };
    let say = |run: &str, label: &str, value: Value| {
        let q = next(run, label);
        let (code, v) = s.post(
            &format!("/runs/{run}/answers"),
            json!({"ask": q, "answer": "provide", "value": value, "as": "clerk"}),
        );
        assert_eq!(code, 200, "{v}");
    };
    say(&a, "Where to?", json!("Paris"));
    next(&a, "All well?");
    let redo = json!({"before": "address", "instead": true, "as": "clerk"});
    let (code, v) = s.post(&format!("/runs/{a}/fork"), redo.clone());
    assert_eq!(code, 201, "{v}");
    assert_eq!(v["not_undone"], json!([]), "{v}");
    let b = v["id"].as_str().unwrap().to_string();
    let (_, old) = s.ask("GET", &format!("/runs/{a}?as=clerk"), None);
    assert_eq!(
        (&old["state"], &old["goes_on"]),
        (&json!("cancelled"), &json!(b))
    );
    let (code, v) = s.post(&format!("/runs/{a}/fork"), redo);
    assert_eq!(code, 409, "{v}");
    // The order has its run: the same one begun again is that one.
    let (_, v) = s.post(
        "/runs",
        json!({"workflow": "order", "as": "clerk", "inputs": {"id": "o1"}, "context": {"shop": "s"}}),
    );
    assert_eq!(v["id"], json!(b), "{v}");
    say(&b, "Where to?", json!("Oslo"));
    next(&b, "All well?");
    // Its values, over HTTP too.
    let (_, v) = s.ask("GET", &format!("/runs/{b}?as=clerk&values=yes"), None);
    assert!(v["steps"].to_string().contains(r#""value":"Oslo""#), "{v}");
    say(&b, "All well?", json!(true));
    assert_eq!(s.output(&b), json!("Oslo true"));
    let now = r#"["reserve","ship to Paris","recall from Paris","ship to Oslo"]"#;
    assert!(log(&d).contains(now), "{}", log(&d));
}

fn until_s(what: &str, mut ok: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(30);
    while !ok() {
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(25));
    }
}
