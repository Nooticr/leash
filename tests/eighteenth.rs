//! What came to light in the seventeenth outside round: what its readers found
//! wrong, and the messages that led them astray.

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
        .join(format!("leash-eighteenth-{}", std::process::id()))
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
}

/// Everything `leash check` has to say, warnings with it.
fn checked(name: &str, src: &str) -> String {
    said(&leash(&folder(name, src), &["check", "."]))
}

// ---- who said no ----

#[test]
fn a_no_is_of_whoever_gave_it() {
    all_pass(
        r#"use roles { owner, clerk, manager }
signal ill: Text
workflow passed(id: Text) -> Text {
  race {
    ask clerk("ana") -> paid: Approval { label: "Pay?"  show: id }
    return "ok by {work(paid).who} as {work(paid).role}"
  } or {
    wait for signal ill -> who
    pass paid to manager
    wait 9d
  }
  return "nothing"
}
workflow both(id: Text) -> Text {
  ask clerk("ana"), manager -> paid: Approval { label: "Pay?"  show: id }
  return "ok"
}
workflow later_on(id: Text) -> Text {
  ask clerk("ana") -> paid: Approval { label: "Pay?"  show: id  pass to manager after 1d }
  return "ok"
}
test "put to both: a manager's no is a manager's" {
  run both(id: "1") as owner
  answer paid with reject as manager who mo
  expect failed "rejected by manager"
}
test "passed on by the program: work().role says manager" {
  run passed(id: "1") as owner
  signal ill("ana")
  answer paid with approve as manager who mo
  expect result == "ok by mo as manager"
}
test "passed on by the program: a manager's no is a manager's" {
  run passed(id: "1") as owner
  signal ill("ana")
  answer paid with reject as manager who mo
  expect failed "rejected by manager"
}
test "passed on by the clock: a manager's no is a manager's" {
  run later_on(id: "1") as owner
  later 1d
  answer paid with reject as manager who mo
  expect failed "rejected by manager"
}"#,
    );
}

// ---- in tests, as in a run ----

#[test]
fn a_watch_remembers_between_the_runs_of_a_test() {
    all_pass(
        r#"use roles { shop }
type Customer { id: Text, name: Text }
signal customer_new: Customer
api app { url: "http://127.0.0.1:1"  tool customers() -> List<Customer>  get "/customers"  "All." }
watch c: Customer in customers() every 1m as shop by c.id from start emit customer_new(c)
test "two looks" {
  tool customers returns [Customer { id: "c1", name: "Ana" }]
    then returns [Customer { id: "c1", name: "Ana" }, Customer { id: "c2", name: "Bo" }]
  run watch_customer_new() as shop
  expect emitted customer_new 1 times
  run watch_customer_new() as shop
  expect emitted customer_new 1 times
}
test "the same answer twice" {
  tool customers returns [Customer { id: "c1", name: "Ana" }]
  run watch_customer_new() as shop
  run watch_customer_new() as shop
  expect emitted customer_new 0 times
}
"#,
    );
}

#[test]
fn a_test_reads_the_json_of_an_item_as_a_workflow_does() {
    all_pass(
        r#"use roles { owner }
type Bad { key: Text, message: Json }
queue invalid: Bad by key

workflow keep(j: Json) -> Text {
  add invalid Bad { key: "k", message: j }
  return "kept"
}
workflow look() -> Text {
  seen = for m in invalid.ready { close invalid m done  yield m.message.at("colour")?.text ?? "none" }
  return seen.first ?? "nothing"
}
test "at in a workflow works" {
  run keep(j: { colour: "red" }) as owner
  run look() as owner
  expect result == "red"
}
test "at in an expect does not" {
  run keep(j: { colour: "red" }) as owner
  expect invalid.first.message.at("colour")?.text == "red"
}
test "get" {
  run keep(j: { colour: "red" }) as owner
  expect invalid.first.message.get("colour")?.text == "red"
}
test "the same of a result" {
  run back(j: { colour: "red" }) as owner
  expect result.at("colour")?.text == "red"
}
workflow back(j: Json) -> Json { return j }"#,
    );
}

#[test]
fn a_test_says_the_work_of_several_people() {
    all_pass(
        r#"use roles { owner, surgeon }
workflow bypass(patient: Text, surgeons: List<Text>) -> Text {
  let past = worked(surgeons)
  return "{past.len} {past.sort_by(p => 0 - p.done).first()?.who ?? "nobody"}"
}
test "as the book writes it, one person" {
  given past = [PersonWork { who: "ana", open: 0, done: 3, failed: 0, minutes: 90, last: none, steps: {} }]
  run bypass(patient: "P-1", surgeons: ["ana"]) as owner
  expect result == "1 ana"
}
test "two people" {
  given past = [PersonWork { who: "ana", open: 0, done: 3, failed: 0, minutes: 90, last: none, steps: {} }, PersonWork { who: "bo", open: 0, done: 7, failed: 0, minutes: 90, last: none, steps: {} }]
  run bypass(patient: "P-1", surgeons: ["ana", "bo"]) as owner
  expect result == "2 bo"
}"#,
    );
}

#[test]
fn of_two_tasks_with_one_name_one_may_hand_over() {
    all_pass(
        r#"use roles { owner }
agent junior { provider: openai  url: "http://127.0.0.1:1/v1"  key: STANDIN_KEY  model: "m" }
agent senior { provider: openai  url: "http://127.0.0.1:1/v1"  key: STANDIN_KEY  model: "m" }
workflow late(id: Text) -> Text {
  agent: junior
  on fail { retry 0  escalate to senior  notify owner "late"  abort }
  task audit -> x: Text { goal: "Audit {id}"  within: 2m  ensure x.words >= 1 }
  return "{x}, by {work(audit).by?.name ?? "?"}"
}
workflow handed(id: Text) -> Text {
  agent: junior
  on fail { notify owner "late"  abort }
  task audit -> x: Text { goal: "Audit {id}"  handoffs: [senior] up to 2  ensure x.words >= 1 }
  return "{x}, by {work(audit).by?.name ?? "?"}"
}
test "an agent out of time: another has it" {
  run late(id: "A") as owner
  task audit takes 5m returns "too late" then returns "done"
  later 6m
  expect result == "done, by senior"
}
test "an agent hands it over, with the conversation" {
  run handed(id: "A") as owner
  task audit hands over to senior "too hard" then returns "done"
  expect result == "done, by senior"
}"#,
    );
}

// ---- a run goes on, or another in its place ----

#[test]
fn a_run_with_an_item_set_aside_moves_to_a_new_version() {
    let v1 = r#"use roles { owner }
workflow look(n: Int) -> Int { ensure n > 1 else "too small"  return n }
main() -> Text {
  views = for n in [1, 2, 3] isolated as lost {
    run look(n) -> v
    yield v
  }
  ask owner -> ok: Approval { label: "Go on?"  show: lost.len }
  return "first words"
}"#;
    let d = folder("migrate-aside", v1);
    leash(&d, &["run", ".", "--as", "owner", "--journal", "a.jsonl"]);
    std::fs::write(d.join("main.leash"), v1.replace("first words", "others")).unwrap();
    let o = leash(&d, &["migrate", ".", "a.jsonl", "--as", "owner"]);
    assert!(o.status.success(), "{}", said(&o));
    // What was played is still held to what it was.
    std::fs::write(d.join("main.leash"), v1.replace("n > 1", "n > 2")).unwrap();
    leash(&d, &["run", ".", "--as", "owner", "--journal", "b.jsonl"]);
    std::fs::write(d.join("main.leash"), v1).unwrap();
    let o = leash(&d, &["migrate", ".", "b.jsonl", "--as", "owner"]);
    assert!(!o.status.success(), "{}", said(&o));
}

#[test]
fn what_nothing_puts_right_is_said_where_another_goes_on() {
    let d = folder(
        "stands",
        r#"use roles { owner, clerk }
notes stock { mugs: Int = 5, log: List<Text> = [] }
notes case per run { done: List<Text> = [] }
main(id: Text) -> Text {
  note stock.mugs -= 1
  undo { note stock.mugs += 1 }
  ask clerk -> address: Text { label: "Where to?" }
  note stock.mugs -= 1
  undo { note stock.mugs += 1 }
  note stock.log += "{id}: label {address}"
  note case.done += "labelled {address}"
  ask clerk -> sent: Bool { label: "Is it on its way?" }
  return address
}"#,
    );
    let run = ["run", ".", "id=o1", "--as", "owner", "--journal", "a.jsonl"];
    let o = said(&leash(&d, &run));
    let id = o.rsplit("  clerk: Where to?").nth(1).unwrap();
    let id = id.split_whitespace().last().unwrap().to_string();
    let o = leash(
        &d,
        &[
            "answer",
            "a.jsonl",
            &id,
            "provide",
            "--as",
            "clerk",
            "--value",
            "\"Paris\"",
        ],
    );
    assert!(o.status.success(), "{}", said(&o));
    leash(&d, &run);
    let o = said(&leash(
        &d,
        &[
            "fork",
            ".",
            "a.jsonl",
            "--before",
            "address",
            "--instead",
            "yes",
            "--as",
            "owner",
            "--to",
            "b.jsonl",
        ],
    ));
    assert!(
        o.contains("not undone: main/note_stock.log: wrote `stock.log`"),
        "{o}"
    );
    assert_eq!(o.matches("not undone").count(), 1, "{o}");
}

#[test]
fn work_that_came_while_paused_is_begun_soon_after() {
    let d = folder(
        "paused",
        r#"use roles { owner, ops }
type Msg { id: Text }
queue slow: Msg by id
workflow consumer() -> Int {
  on ready slow as ops
  n = for m in slow.ready { close slow m done  yield 1 }
  return n.len
}"#,
    );
    let s = serve(&d);
    let ok = |(code, r): (u16, Value)| assert!(code < 300, "{r}");
    ok(s.post(
        "/pause",
        json!({"as": "owner", "workflow": "consumer", "reason": "x"}),
    ));
    ok(s.post("/carried/slow", json!({"item": {"id": "s1"}, "as": "ops"})));
    std::thread::sleep(Duration::from_secs(3));
    let state = || s.ask("GET", "/carried/slow", None).1.to_string();
    assert!(state().contains("\"ready\""), "{}", state());
    ok(s.post("/resume", json!({"as": "owner", "workflow": "consumer"})));
    let from = Instant::now();
    while state().contains("\"state\":\"ready\"") {
        assert!(from.elapsed() < Duration::from_secs(25), "{}", state());
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// A model that says back the number after "Say", for the agents of these
/// programs.
fn echo() -> u16 {
    use std::io::{Read, Write};
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let mut s = s.unwrap();
            let (mut all, mut buf) = (vec![], [0; 4096]);
            let body = loop {
                let n = s.read(&mut buf).unwrap_or(0);
                all.extend(&buf[..n]);
                let text = String::from_utf8_lossy(&all).to_string();
                if let Some((head, body)) = text.split_once("\r\n\r\n") {
                    let head = head.to_ascii_lowercase();
                    let long = head.split("content-length: ").nth(1);
                    let long = long.and_then(|l| l.split("\r\n").next()?.parse().ok());
                    if body.len() >= long.unwrap_or(0) || n == 0 {
                        break body.to_string();
                    }
                }
                if n == 0 {
                    break String::new();
                }
            };
            let said = body.rsplit("Say ").next().unwrap_or("");
            let n: String = said.chars().take_while(char::is_ascii_digit).collect();
            let r = json!({"choices": [{"index": 0, "finish_reason": "stop",
                "message": {"role": "assistant", "content": n}}]})
            .to_string();
            let _ = write!(
                s,
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{r}",
                r.len()
            );
        }
    });
    port
}

#[test]
fn a_resumed_run_reads_a_memory_as_one_that_never_stopped() {
    let port = echo();
    let d = folder(
        "read-once",
        &format!(
            r#"use roles {{ owner }}
agent helper {{ provider: openai  url: "http://127.0.0.1:{port}/v1"  key: K  model: "m" }}
type Folder {{ id: Text, reserves: Int }}
memory folder: Folder by id
main(budget: Text) -> Text {{
  agent: helper
  on fail {{ notify owner "no" abort }}
  task one -> x: Text {{ goal: "Say {{folder.reserves}}"  reads: [folder(budget)]  ensure x.words >= 1 }}
  ask owner -> ok: Approval {{ label: "Go on?" }}
  task two -> y: Text {{ goal: "Say {{folder.reserves}}"  reads: [folder(budget)]  ensure y.words >= 1 }}
  return "{{x}} then {{y}}"
}}
workflow keep(budget: Text, most: Int) -> Int {{ remember folder(budget) {{ reserves: most }}  return most }}
"#
        ),
    );
    let keep = |most: &str| {
        let o = leash(
            &d,
            &[
                "run", ".", "keep", "budget=A", most, "--as", "owner", "--runs", "runs",
            ],
        );
        assert!(o.status.success(), "{}", said(&o));
    };
    keep("most=1000");
    let run = [
        "run",
        ".",
        "budget=A",
        "--as",
        "owner",
        "--journal",
        "runs/a.jsonl",
    ];
    let o = said(&leash(&d, &run));
    assert!(o.contains("Go on?"), "{o}");
    let id = o.rsplit("  owner: Go on?").nth(1).unwrap();
    let id = id.split_whitespace().last().unwrap().to_string();
    keep("most=600");
    leash(
        &d,
        &["answer", "runs/a.jsonl", &id, "approve", "--as", "owner"],
    );
    let o = said(&leash(&d, &run));
    assert!(o.contains("1000 then 1000"), "{o}");
}

// ---- a hook says a signal ----

#[test]
fn a_workflow_that_fails_says_a_signal() {
    all_pass(
        r#"use roles { system, owner }
type Bad { text: Text  why: Text }
signal errors: Bad
signal ended: Text
workflow route(m: Text) -> Text {
  on error { emit errors(Bad { text: m, why: failure_reason }) }
  on finalize { emit ended(if stopped { "stopped" } else { "over" }) }
  ensure m != "" else "empty"
  return m
}
workflow listens() -> Text {
  wait for signal errors timeout 1d -> b
  return b?.why ?? "nothing"
}
test "a failure is said" {
  run route(m: "") as owner
  expect failed "empty"
  expect emitted errors 1 times
  expect emitted ended("over")
}
test "nothing failed" {
  run route(m: "x") as owner
  expect result == "x"
  expect !emitted errors
  expect emitted ended("over")
}
"#,
    );
    let of = |act: &str| {
        format!(
            r#"use roles {{ owner }}
signal errors: Text
api far {{ url: "https://a.example"  tool f() -> Text untrusted get "/f" "F." }}
workflow heard(e: Text) -> Text {{ on signal errors as owner  return e }}
main() -> Text {{ {act}  call f() -> t: Text  fail "no: {{t}}" }}"#
        )
    };
    accepted(&of("on error { emit errors(\"x\") }"));
    refused(
        &of("on error { emit erors(\"x\") }"),
        "no signal of that name (did you mean `errors`?)",
    );
    refused(
        &of("on error { emit errors(1) }"),
        "what `emit errors` sends is an Int",
    );
    refused(
        &of("on error { emit errors(nothing) }"),
        "`emit errors`: what it sends reads `nothing`",
    );
    refused(
        &of("on fail { emit errors(\"x\") abort }"),
        "`emit` does not belong in `on fail`",
    );
}

#[test]
fn a_listener_is_begun_by_the_signal_of_a_hook() {
    let d = folder(
        "hook-signal",
        r#"use roles { owner, system }
signal errors: Text
notes seen { bad: List<Text> = [] }
workflow route(m: Text) -> Text {
  on error { emit errors(failure_reason) }
  ensure m != "" else "empty"
  return m
}
workflow heard(why: Text) -> Text { on signal errors as system  note seen.bad += why  return why }
"#,
    );
    let s = serve(&d);
    let run = s.begin("route", json!({"m": ""}), "owner", "ana");
    s.output(&run);
    let from = Instant::now();
    loop {
        let (_, notes) = s.ask("GET", "/notes/seen", None);
        if notes.to_string().contains("empty") {
            break;
        }
        assert!(from.elapsed() < Duration::from_secs(20), "{notes}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn what_a_queue_sets_aside_is_told_by_the_workflow_itself() {
    all_pass(
        r#"use roles { owner, admin }
type Order { id: Text }
signal dead: Text
queue outbox: Order by id at most 1 attempts
workflow put(o: Order) -> Text { add outbox o  return "put" }
workflow deliver() -> Int {
  on event queue.aside { notify admin "dead"  emit dead("one") }
  n = for o in outbox.ready { fail "cannot deliver {o.id}"  yield 1 }
  return n.len
}
test "the last failure is told" {
  run put(o: Order { id: "o1" }) as owner
  run deliver() as owner
  expect failed
  expect event queue.aside
  expect notified admin "dead"
  expect emitted dead 1 times
}"#,
    );
}

// ---- the whole of a reply ----

#[test]
fn a_reply_has_its_headers() {
    use std::io::{Read, Write};
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let mut s = s.unwrap();
            let mut buf = [0; 4096];
            let n = s.read(&mut buf).unwrap_or(0);
            let asked = String::from_utf8_lossy(&buf[..n]).to_string();
            let (method, _) = asked.split_once(' ').unwrap_or(("", ""));
            let body = if method == "GET" { "tea" } else { "" };
            let _ = write!(
                s,
                "HTTP/1.1 200 OK\r\nETag: \"v7\"\r\nX-Asked: {method}\r\nLink: <a>\r\nLink: <b>\r\nSet-Cookie: sid=secret\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    let src = format!(
        r#"use roles {{ owner }}
api store {{
  url: "http://127.0.0.1:{port}"
  tool h(id: Int) -> HttpReply head "/pets/{{id}}" "Is it there?"
  tool o() -> HttpReply options "/pets" "What may be asked."
  tool g() -> HttpReply get "/pets" "All."
}}
fn of(r: HttpReply, name: Text) -> Text = r.headers?.get(name) ?? "-"
main() -> Text {{
  call h(id: 3) -> a: HttpReply
  call o() -> b: HttpReply
  call g() -> c: HttpReply
  return "{{of(a, "x-asked")}} {{of(b, "x-asked")}} {{c.body}} {{of(c, "etag")}} {{of(c, "link")}} {{of(c, "set-cookie")}}"
}}
test "headers in a test" {{
  tool h returns HttpReply {{ status: 200, body: "", headers: Map {{ "x-asked": "H" }} }}
  tool o returns HttpReply {{ status: 204, body: "" }}
  tool g returns HttpReply {{ status: 200, body: "x" }}
  run main() as owner
  expect result == "H - x - - -"
}}"#
    );
    all_pass(&src);
    let d = folder("headers", &src);
    let o = said(&leash(&d, &["run", ".", "--as", "owner"]));
    assert!(o.contains("HEAD OPTIONS tea \\\"v7\\\" <a>, <b> -"), "{o}");
    let of = |tool: &str| {
        format!("api s {{ url: \"https://a.example\"  tool {tool} \"T.\" }}\nmain() -> Int {{ return 1 }}")
    };
    refused(
        &of("h() -> Text head \"/x\""),
        "a `head` is answered with no body",
    );
    refused(
        &of("h(a: Text) -> HttpReply head \"/x\" body a"),
        "a `head` has no body",
    );
    refused(
        &of("h(etag: Text) -> HttpReply get \"/x\" headers { \"If-Match\": etag }"),
        "tool h(etag: Text as header \"If-Match\")",
    );
}

#[test]
fn a_route_sends_the_headers_a_run_gives_it() {
    let d = folder(
        "route-headers",
        r#"use roles { owner }
main() -> HttpReply {
  route get "/doc" as owner { open: yes }
  return HttpReply { status: 200, body: "text", type: "text/plain",
    headers: Map { "ETag": "w1", "Retry-After": "3", "Content-Length": "999", "X-Frame-Options": "none", "Link": "a\nb: c" } }
}"#,
    );
    let s = serve(&d);
    let r = ureq::get(&format!("{}/doc", s.1)).call().unwrap();
    assert_eq!(r.header("etag"), Some("w1"));
    assert_eq!(r.header("retry-after"), Some("3"));
    assert_eq!(r.header("content-length"), Some("4"));
    assert_ne!(r.header("x-frame-options"), Some("none"));
    assert_eq!((r.header("link"), r.header("b")), (None, None));
    assert_eq!(r.into_string().unwrap(), "text");
}

// ---- lists of a few texts ----

#[test]
fn lists_of_choices_are_added_together() {
    all_pass(
        r#"use roles { owner }
type Step = "decrypt" | "check" | "store"
fn all(safe: Bool) -> List<Step> = (if safe { ["decrypt"] } else { [] }) + ["check"] + ["store"]
fn more(steps: List<Step>) -> List<Step> = steps + ["store"]
main() -> Text { return all(true).join(",") + "/" + more(["check"]).join(",") }
test "added" { run main() as owner  expect result == "decrypt,check,store/check,store" }"#,
    );
    refused(
        r#"type Step = "check" | "store"
fn all() -> List<Step> = ["check"] + ["sotre"]
main() -> Int { return all().len }"#,
        "\"sotre\" is not a Step",
    );
    refused(
        r#"type Step = "check" | "store"
fn all(xs: List<Text>) -> List<Step> = xs.filter(x => x != "")
main() -> Int { return all(["check"]).len }"#,
        "holds a text, where a Step is expected",
    );
}

// ---- what was said, and what is to be written ----

#[test]
fn a_question_takes_its_settings_in_any_order() {
    accepted(
        r#"use roles { owner, clerk, manager }
main() -> Text {
  ask clerk -> a: Approval {
    timeout 10d then notify owner "nobody" abort
    suspend up to 60d
    label: "Pay?"
    pass to manager after 2d
  }
  return "ok"
}"#,
    );
}

#[test]
fn a_message_names_what_was_meant() {
    let body = |steps: &str| {
        format!("use roles {{ owner, clerk }}\nsignal s: Text\nworkflow two(n: Int) -> Int {{ return n }}\nmain() -> Text {{\n  {steps}\n  return \"x\"\n}}")
    };
    let top = |line: &str| {
        format!("use roles {{ owner, clerk }}\napi shop {{ url: \"https://a.example\"  tool refund(id: Text) -> Text post \"/r\" \"R.\" }}\n{line}\nmain() -> Text {{ return \"x\" }}")
    };
    refused(
        &body("r = repeat up to 3 until r != none { run two(1) -> part { on fail { skip } }  yield part }"),
        "`until` is asked after each round, of what that round has made",
    );
    refused(&body("say run_version()"), "let version = run_version()");
    refused(
        &body("wait for signal s where s == \"a\" and s != \"b\" timeout 1h -> r"),
        "two conditions are joined by `&&`, not `and`",
    );
    refused(
        &body("notes per run { shut: Bool = false }"),
        "declared at the top of a file",
    );
    refused(
        &body("let xs = [1].map(x => x with { a: 2 })"),
        "a record with one field changed is written out from it",
    );
    refused(
        &top("policy { approve tool_call shop.refund by clerk timeout 1d suspend up to 5d }"),
        "`suspend` is a setting of a question",
    );
    accepted(&top("policy { limit tokens 200000 per run }"));
    refused(
        &top("policy { limit tokens 200000 per day }"),
        "tokens are counted for one run",
    );
    refused(
        &top("signal lit: Text from \"kafka://h/t\""),
        "POST /signals",
    );
    refused(&top("apis other { }"), "did you mean `api`?");
    refused(
        &top("test \"t\" { run two(1) as owner }\nworkflow two(many: Int) -> Int { return many }"),
        "`two(many: 1)`, not `two(1)`",
    );
    refused(
        &top("fn from_json(r: Text) -> Text = Json.from_json(r).text ?? \"\""),
        "give yours another",
    );
}

#[test]
fn a_call_that_nobody_is_asked_about_is_pointed_out() {
    let src = |steps: &str| {
        format!(
            r#"use roles {{ owner }}
api shop {{ url: "https://a.example"  tool refund(id: Text) -> Text post "/r" "R."  tool find(id: Text) -> Text get "/f" "F." }}
main() -> Text {{
  access {{ decide: [owner] }}
  autonomy: ask
  {steps}
}}"#
        )
    };
    let o = checked("asked", &src("call refund(id: \"1\") -> r: Text  return r"));
    assert!(o.contains("autonomy") && o.contains("refund"), "{o}");
    let o = checked("reads", &src("call find(id: \"1\") -> r: Text  return r"));
    assert!(!o.contains("autonomy"), "{o}");
}
