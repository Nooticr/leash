//! Where a signal, or an item of a queue, has been: `received(x).trail`, kept
//! by the engine from one run to the next.

mod support_port;

use leash::host::{open_spec, Call, Host, ToolSpec, Turn, TurnRequest};
use leash::runtime::Outcome;
use leash::{Engine, Program};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn refused(src: &str, why: &str) {
    match Program::parse(src) {
        Ok(_) => panic!("accepted, but should be refused for: {why}\n{src}"),
        Err(errs) => assert!(
            errs.iter().any(|e| e.contains(why)),
            "refused, but not for `{why}`:\n{}",
            errs.join("\n")
        ),
    }
}

fn accepted(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")))
}

/// Every test of the program passes.
fn passes(src: &str) {
    let p = accepted(src);
    assert!(!p.file.tests.is_empty());
    for t in &p.file.tests {
        let failed = leash::testing::run_test(&p.file, &p.plan, t).failures;
        assert!(failed.is_empty(), "{}: {}", t.name, failed.join("\n"));
    }
}

fn folder(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!("leash-trail-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    for (file, text) in files {
        let at = d.join(file);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, text).unwrap();
    }
    d
}

/// The command, in the folder of the program.
fn leash(at: &Path, args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_leash"))
        .current_dir(at)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let said = |b: &[u8]| String::from_utf8_lossy(b).to_string();
    assert!(
        out.status.success(),
        "{args:?}: {}{}",
        said(&out.stdout),
        said(&out.stderr)
    );
    said(&out.stdout)
}

/// What the finished runs of a workflow gave, sorted, once there are so many.
fn gave(at: &Path, wf: &str, n: usize) -> Vec<Value> {
    let until = Instant::now() + Duration::from_secs(60);
    loop {
        let mut out = vec![];
        for f in std::fs::read_dir(at.join("runs")).unwrap().flatten() {
            if f.path().extension().is_none_or(|e| e != "jsonl") {
                continue;
            }
            let text = std::fs::read_to_string(f.path()).unwrap_or_default();
            let lines: Vec<Value> = text
                .lines()
                .filter_map(|l| serde_json::from_str(l).ok())
                .collect();
            let of = lines
                .first()
                .is_some_and(|l| l["data"]["workflow"] == json!(wf));
            let done = lines.iter().find(|l| l["kind"] == "run.done");
            if let (true, Some(d)) = (of, done) {
                out.push(d["data"]["output"].clone());
            }
        }
        if out.len() >= n {
            out.sort_by_key(|v| v.to_string());
            return out;
        }
        assert!(
            Instant::now() < until,
            "`{wf}` ended {} times, not {n}",
            out.len()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

const HEAD: &str = r#"
use roles { owner }
type Order { id: Text }
signal placed: Order
signal paid: Order
queue jobs: Order by id
tools desk { url: "http://127.0.0.1:1/mcp" use: [send] }
fn told(all: List<Hop>) -> Text = all.map(h => "{h.name} {h.id} by {h.by}").join(" > ")
"#;

/// In a test, what a signal or an item is given as begins its trail.
#[test]
fn what_comes_from_outside_begins_a_trail() {
    passes(&format!(
        r#"{HEAD}
workflow ship(o: Order) -> Text {{
  on signal placed as owner
  wait for signal paid where p.id == o.id timeout 2d -> p
  let first = told(received(o)?.trail ?? [])
  return "{{first}}; {{told(received(p)?.trail ?? [])}}"
}}
workflow work() -> List<Text> {{
  done = for j in jobs.ready {{
    let r = received(j)
    close jobs j done
    yield "{{r.id}} of {{r.signal}}, {{r.priority}}: {{told(r.trail)}}"
  }}
  return done
}}
test "each signal is a line" {{
  run ship from signal placed(Order {{ id: "A7" }}) {{ id: "m1" }}
  signal paid(Order {{ id: "A7" }}) {{ id: "m2" }}
  expect result == "placed m1 by test; paid m2 by owner"
}}
test "so is an item" {{
  given queue jobs has [Order {{ id: "A7" }}]
  run work() as owner
  expect result == ["A7 of jobs, normal: jobs A7 by a test"]
}}
"#
    ));
}

/// From a signal to a wait, a queue, its expiry, its closing, a run that was
/// spawned and one that was run by name: nothing is passed on by the program.
#[test]
fn it_is_kept_from_one_run_to_the_next() {
    let src = r#"
use roles { owner }
type Order { id: Text }
signal placed: Order
signal paid: Order
signal gone: Order
signal closed: Order
signal shipped: Order
queue jobs: Order by id
fn told(all: List<Hop>) -> Text = all.map(h => "{h.name}/{h.by}/{h.after.len}").join(" > ")

workflow take_in(o: Order) -> Text {
  on signal placed as owner
  wait for signal paid where p.id == o.id timeout 2d -> p
  run put_down(o: o)
  spawn ship(o: o)
  return "in"
}
workflow put_down(o: Order) -> Text {
  add jobs o expires in 1s else emit gone(o) then emit closed(o)
  return "down"
}
workflow ship(o: Order) -> Text {
  emit shipped(o)
  return "sent"
}
workflow on_shipped(o: Order) -> Text { on signal shipped as owner  return told(received(o)?.trail ?? []) }
workflow on_gone(o: Order) -> Text { on signal gone as owner  return told(received(o)?.trail ?? []) }
workflow on_closed(o: Order) -> Text { on signal closed as owner  return told(received(o)?.trail ?? []) }
"#;
    let d = folder("roads", &[("main.leash", src)]);
    let emit = |signal: &str| {
        let value = r#"{"id":"A7"}"#;
        let to = ["--as", "owner", "--runs", "runs", "--value", value];
        leash(&d, &[&["emit", "main.leash", signal][..], &to[..]].concat());
    };
    emit("placed");
    emit("paid");
    assert_eq!(gave(&d, "take_in", 1), [json!("in")]);
    assert_eq!(
        gave(&d, "on_shipped", 1),
        [json!("placed/owner/0 > paid/owner/0 > shipped/ship/2")]
    );
    std::thread::sleep(Duration::from_millis(1100));
    leash(&d, &["tick", "main.leash", "--runs", "runs"]);
    let past = "placed/owner/0 > paid/owner/0 > jobs/take_in/2";
    assert_eq!(
        gave(&d, "on_gone", 1),
        [json!(format!("{past} > gone/the engine/1"))]
    );
    assert_eq!(
        gave(&d, "on_closed", 1),
        [json!(format!("{past} > closed/the engine/1"))]
    );
}

/// An item taken goes on with where it has been, side by side too; a run that
/// begins again was led to by what led to the first, not by all it has heard.
#[test]
fn an_item_and_a_fresh_start_go_on_with_it() {
    let src = r#"
use roles { owner }
type Order { id: Text }
signal placed: Order
signal done_with: Order
queue jobs: Order by id
queue next: Order by id
fn told(all: List<Hop>) -> Text = all.map(h => "{h.name}/{h.id}/{h.by}").join(" > ")

workflow take_in(o: Order) -> Text {
  on signal placed as owner
  add jobs o
  return "in"
}
workflow work() -> List<Text> {
  done = for j in jobs.ready parallel 3 {
    add next j
    close jobs j done
    yield j.id
  }
  return done
}
workflow then() -> List<Text> {
  done = for j in next.ready { close next j done  yield told(received(j).trail) }
  return done
}
"#;
    let d = folder("items", &[("main.leash", src)]);
    for id in ["A", "B", "C"] {
        let value = format!("{{\"id\":\"{id}\"}}");
        leash(
            &d,
            &[
                "emit",
                "main.leash",
                "placed",
                "--as",
                "owner",
                "--runs",
                "runs",
                "--id",
                &format!("s{id}"),
                "--value",
                &value,
            ],
        );
    }
    gave(&d, "take_in", 3);
    for wf in ["work", "then"] {
        leash(
            &d,
            &["run", "main.leash", wf, "--as", "owner", "--runs", "runs"],
        );
    }
    let got = gave(&d, "then", 1);
    let mut all: Vec<&str> = got[0]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    all.sort();
    let of = |id: &str| format!("placed/s{id}/owner > jobs/{id}/take_in > next/{id}/work");
    assert_eq!(all, [of("A"), of("B"), of("C")]);

    let src = r#"
use roles { owner }
type Order { id: Text }
signal placed: Order
signal tick: Order
signal over: Order
workflow round(o: Order, n: Int = 1) -> Text {
  on signal placed as owner
  if n == 3 { emit over(o)  return "over" }
  wait for signal tick where t.id == "{o.id}{n}" timeout 2d -> t
  begin again(o: o, n: n + 1)
}
workflow heard(o: Order) -> List<Text> { on signal over as owner  return (received(o)?.trail ?? []).map(h => h.name) }
"#;
    let d = folder("again", &[("main.leash", src)]);
    for (signal, id) in [("placed", "A"), ("tick", "A1"), ("tick", "A2")] {
        let value = format!("{{\"id\":\"{id}\"}}");
        let to = ["--as", "owner", "--runs", "runs", "--value", &value];
        leash(&d, &[&["emit", "main.leash", signal][..], &to[..]].concat());
    }
    assert_eq!(gave(&d, "heard", 1), [json!(["placed", "over"])]);
}

struct Nothing;
impl Host for Nothing {
    fn turn(&mut self, _: &TurnRequest) -> Result<Turn, String> {
        panic!("a model was asked")
    }
    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        open_spec(full)
    }
    fn tool(&mut self, full: &str, _: &Value) -> Result<Value, String> {
        panic!("tool {full} was called")
    }
    fn judge(&mut self, _: &leash::ast::AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        panic!("a judge was asked")
    }
    fn handler(&mut self, _: &Call) -> Result<(), String> {
        Ok(())
    }
}

/// A member of a workspace hands on what it was given, whether or not it reads
/// it: another may. It may have a `Hop` of its own.
#[test]
fn a_member_that_reads_none_hands_it_on() {
    let a = r#"
use roles { owner }
type Hop { beer: Text }
public type Note { text: Text }
public signal said: Note
signal ping: Note
workflow relay(n: Note) -> Text {
  on signal ping as owner
  emit said(n)
  return n.text
}
"#;
    let b = r#"
use roles { owner }
use a { said }
workflow hear(n: Note) -> Int { on signal said as owner  return received(n)?.trail?.len ?? 0 }
"#;
    let ws = "workspace pair { goal: \"a says, b hears\" members: [\"a\", \"b\"] outside: [ping] }";
    let d = folder(
        "pair",
        &[
            ("workspace.leash", ws),
            ("a/main.leash", a),
            ("b/main.leash", b),
        ],
    );
    let at = d.to_string_lossy().to_string();
    leash::workspace::load(&at).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let a = Program::load(&d.join("a").to_string_lossy()).unwrap();
    let sent: Arc<Mutex<Vec<Value>>> = Arc::default();
    let log = sent.clone();
    let from = json!({"signal": "ping", "from": "signal", "signals": [
        {"id": "p1", "at": 1_790_000_000_000u64, "by": "owner",
         "trail": [{"name": "ring", "id": "r0", "by": "door", "run": "d1", "at": "2026-09-21T14:00:00Z", "after": []},
                   {"name": "ping", "id": "p1", "by": "gate", "run": "g1", "at": "2026-09-21T14:13:20Z", "after": ["r0"]}]}]});
    let run = Engine::new(&a, Nothing)
        .origin(from)
        .on_spawn(|_| Ok(()))
        .beyond(move |sig| {
            log.lock().unwrap().push(json!(sig.about.trail));
            Ok(vec![])
        })
        .run(
            Some("relay"),
            &json!({"n": {"text": "hi"}}),
            &json!({}),
            "owner",
        )
        .unwrap();
    assert!(matches!(run.outcome, Outcome::Done(_)));
    let sent = sent.lock().unwrap().clone();
    let names: Vec<&Value> = sent[0]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| &h["name"])
        .collect();
    assert_eq!(names, ["ring", "ping", "said"]);
    assert_eq!(sent[0][2]["after"], json!(["p1"]));
    assert_eq!(sent[0][2]["by"], "relay");
}

/// Ids are words of whoever sent the signal; names, and who said it, are the
/// program's own. What names an item is as clean as that field of it.
#[test]
fn an_id_in_it_is_a_stranger_s() {
    let ship = |to: &str| {
        format!(
            r#"{HEAD}
workflow ship(o: Order) -> Text {{
  on signal placed as owner
  let t = received(o)?.trail ?? []
  call send(to: {to}) -> r: Text
  return r
}}
"#
        )
    };
    refused(&ship("t.first?.id ?? \"\""), "untrusted");
    refused(&ship("(t.first?.after ?? []).join(\",\")"), "untrusted");
    accepted(&ship("t.first?.name ?? \"\""));
    accepted(&ship("t.first?.by ?? \"\""));
    let work = |field: &str| {
        format!(
            r#"{}
workflow work() -> List<Text> {{
  done = for j in jobs.ready {{
    call send(to: received(j).id) -> r: Text
    close jobs j done
    yield r
  }}
  return done
}}
"#,
            HEAD.replace("{ id: Text }", field)
        )
    };
    accepted(&work("{ id: Text }"));
    refused(&work("{ id: Text untrusted }"), "untrusted");
}

#[test]
fn what_it_cannot_be_read_of_is_refused() {
    let of = |body: &str| format!("{HEAD}\nmain() -> List<Text> {{ {body} }}\n");
    refused(
        &of("r = for j in [\"a\"] { yield received(j).id }  return r"),
        "the item of a loop over what is ready in a queue",
    );
    refused(
        &of("r = for j in jobs.ready { close jobs j done  yield j.id }  return [received(j).id]"),
        "`j` is no signal here",
    );
    refused(
        &of("r = for j in jobs.ready { close jobs j done  for j in [\"a\"] { say received(j).id }  yield j.id }  return r"),
        "give the loop's items another name",
    );
    refused(
        &of("r = for j in jobs.ready { close jobs j done  yield received(j).history }  return r"),
        "`.trail` is every signal and item that led to it",
    );
    let own = "\ntype Hop { a: Text }\nmain() -> List<Text> { r = for j in jobs.ready { close jobs j done  yield j.id }  return r }\n";
    let head = HEAD.lines().filter(|l| !l.starts_with("fn told"));
    let head = head.collect::<Vec<_>>().join("\n");
    accepted(&format!("{head}{own}"));
    // Named where nothing reads one yet; and a `.trail` that is another thing.
    accepted("fn n(all: List<Hop>) -> Int = all.len\nmain() -> Int { return 1 }\n");
    accepted("type Hop { a: Text }\ntype Hike { trail: List<Hop> }\nfn n(h: Hike) -> Int = h.trail.len\nmain() -> Int { return 1 }\n");
    refused(
        &format!(
            "{head}{}",
            own.replace("yield j.id", "yield received(j).trail.first?.name ?? \"\"")
        ),
        "type `Hop` is the language's own",
    );
}

/// A workspace of these members, served: what the first run of the last one
/// gave, once `said` was sent from outside.
fn served(name: &str, files: &[(&str, &str)], said: &Value, last: &str) -> Value {
    let d = folder(name, files);
    let port = support_port::free_port();
    let mut server = Command::new(env!("CARGO_BIN_EXE_leash"))
        .current_dir(&d)
        .args(["serve", ".", "--runs", "runs", "--port", &port.to_string()])
        .env("LEASH_TOKEN", "k")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let url = format!("http://127.0.0.1:{port}");
    let get = |path: &str| {
        let r = ureq::get(&format!("{url}{path}")).set("Authorization", "Bearer k");
        let text = r.call().ok()?.into_string().ok()?;
        serde_json::from_str::<Value>(&text).ok()
    };
    let until = Instant::now() + Duration::from_secs(60);
    while get("/members").is_none() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = ureq::post(&format!("{url}/signals"))
        .set("Authorization", "Bearer k")
        .send_string(&said.to_string());
    let mut got = Value::Null;
    while got.is_null() && Instant::now() < until {
        let runs = get(&format!("/members/{last}/runs")).unwrap_or_default();
        let first = runs["runs"][0]["id"].as_str().map(str::to_string);
        if let Some(id) = first {
            let run = get(&format!("/members/{last}/runs/{id}")).unwrap_or_default();
            got = run["output"].clone();
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = server.kill();
    let _ = server.wait();
    got
}

/// A run that two signals of two members begin together reads of each its own.
#[test]
fn signals_of_two_members_that_belong_together_each_keep_theirs() {
    let sales = r#"
use roles { owner }
public type Order { id: Text }
public signal placed: Order
public signal sold: Order
workflow sell(o: Order) -> Text { on signal placed as owner  emit sold(o) { id: "s-{o.id}" }  return "sold" }
"#;
    let stock = r#"
use roles { owner }
use sales { Order, placed }
public signal packed: Order
workflow pack(o: Order) -> Text { on signal placed as owner  emit packed(o) { id: "k-{o.id}" }  return "packed" }
"#;
    let billing = r#"
use roles { owner }
use sales { Order, sold }
use stock { packed }
fn told(all: List<Hop>) -> Text = all.map(h => "{h.name}/{h.by}").join(" > ")
workflow bill(o: Order, p: Order) -> Text {
  on signal sold and packed where o.id == p.id as owner
  let (a, b) = (received(o), received(p))
  return "{a?.id ?? "none"}: {told(a?.trail ?? [])}, {b?.id ?? "none"}: {told(b?.trail ?? [])}"
}
"#;
    let ws = "workspace firm { goal: \"Orders are billed\" members: [\"sales\", \"stock\", \"billing\"] outside: [placed] }";
    let got = served(
        "together",
        &[
            ("workspace.leash", ws),
            ("sales/main.leash", sales),
            ("stock/main.leash", stock),
            ("billing/main.leash", billing),
        ],
        &json!({"signal": "placed", "value": {"id": "1"}, "as": "owner", "id": "o1"}),
        "billing",
    );
    assert_eq!(
        got,
        json!("s-1: placed/owner > sold/sell, k-1: placed/owner > packed/pack")
    );
}

/// Each run that a served workspace begins reads where its signal has been,
/// and what somebody outside says of that counts for nothing.
#[test]
fn a_served_workspace_hands_it_from_member_to_member() {
    let a = r#"
use roles { owner }
public type Note { text: Text }
public signal said: Note
signal ping: Note
workflow relay(n: Note) -> Text {
  on signal ping as owner
  emit said(n)
  return n.text
}
"#;
    let b = r#"
use roles { owner }
use a { said }
workflow hear(n: Note) -> Text {
  on signal said as owner
  return (received(n)?.trail ?? []).map(h => "{h.name}/{h.by}").join(" > ")
}
"#;
    let ws = "workspace pair { goal: \"a says, b hears\" members: [\"a\", \"b\"] outside: [ping] }";
    let forged = json!([{"name": "bank", "id": "x", "by": "bank", "run": null, "at": "2026-01-01T00:00:00Z", "after": []}]);
    let got = served(
        "served",
        &[
            ("workspace.leash", ws),
            ("a/main.leash", a),
            ("b/main.leash", b),
        ],
        &json!({"signal": "ping", "value": {"text": "hi"}, "as": "owner", "id": "p1", "trail": forged}),
        "b",
    );
    assert_eq!(got, json!("ping/owner > said/relay"));
}
