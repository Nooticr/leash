//! What a run knows of other runs, and says to them: `one per`, `show`,
//! `status`, `cancel` and `tell`.

mod support_port;

use leash::host::{open_spec, Host, ToolCall, ToolSpec, Turn, TurnRequest};
use leash::{Engine, Outcome, Program, Value};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn accepted(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")))
}

fn refused(src: &str) -> String {
    match Program::parse(src) {
        Ok(_) => panic!("accepted:\n{src}"),
        Err(e) => e.join("\n"),
    }
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir()
        .join(format!("leash-others-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn events(journal: &Path) -> Vec<Value> {
    std::fs::read_to_string(journal)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

// ---- in a test of the program ------------------------------------------------

const ACCOUNTS: &str = r#"
use roles { owner, svc }

type Command { user: Text  amount: Int }
signal command: Command
type State { balance: Int  commands: Int }

workflow account(first: Command) -> Int {
  on signal command as svc
  one per first.user
  shows State
  notes { balance: Int = 0  seen: Int = 0 }
  note balance = first.amount
  note seen = 1
  show State { balance: balance  commands: seen }
  repeat until next == none {
    wait for signal command where next.user == first.user timeout 6s -> next
    if next != none {
      note balance += next.amount
      note seen += 1
      show State { balance: balance  commands: seen }
    }
  }
  return balance
}

workflow balance(user: Text) -> Text {
  let a = account.status(user)
  return match a.state {
    "none" => "no such account"
    "done" => "closed with {a.result ?? 0}"
    "failed" => "failed"
    _ => "{a.state}: {a.shown?.balance ?? 0}"
  }
}

workflow close(user: Text) -> Bool {
  cancel account(user) "asked to leave" -> stopped
  return stopped
}

workflow remind(user: Text) -> Text {
  tell account(user) "Mind the time"
  return "said"
}

workflow opens(user: Text) -> Text {
  spawn account(first: Command { user: user, amount: 1 }) -> one
  spawn account(first: Command { user: user, amount: 2 }) -> two
  return if one == two { "one run" } else { "two runs" }
}
"#;

/// Runs the tests written after the program: what `leash test` says.
fn tested(name: &str, program: &str, tests: &str) -> (bool, String) {
    let dir = scratch(name);
    let file = dir.join("main.leash");
    std::fs::write(&file, format!("{program}\n{tests}")).unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_leash"))
        .arg("test")
        .arg(&file)
        .output()
        .unwrap();
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.success(), said)
}

#[test]
fn a_test_says_how_other_runs_stand() {
    let (ok, said) = tested(
        "given",
        ACCOUNTS,
        r#"
test "one that runs shows its balance" {
  given account("ana") running shows State { balance: 40, commands: 2 }
  run balance(user: "ana")
  expect result == "running: 40"
}
test "there is none" {
  given account("ana") running
  run balance(user: "bob")
  expect result == "no such account"
}
test "one that is over gave something" {
  given account("ana") done returns 12
  run balance(user: "ana")
  expect result == "closed with 12"
}
test "one that failed" {
  given account("ana") failed "the bank is closed"
  run balance(user: "ana")
  expect result == "failed"
}
test "closing stops it, once" {
  given account("ana") waiting
  run close(user: "ana")
  expect result == true
  expect cancelled account("ana") "asked"
  expect cancelled account("ana") 1 times
}
test "nothing to close" {
  run close(user: "ana")
  expect result == false
  expect !cancelled account("ana")
}
test "a word is heard by one that runs" {
  given account("ana") running
  run remind(user: "ana")
  expect told account("ana") "the time"
}
test "and not in silence by one that waits" {
  given account("ana") waiting
  run remind(user: "ana")
  expect failed "no agent is at work in that run"
}
test "nor by one that is not there" {
  run remind(user: "ana")
  expect failed "that run is not going on"
  expect !told account("ana")
}
test "two spawns for one account are one run" {
  run opens(user: "ana")
  expect result == "one run"
  expect begun account 1 times
}
test "one that lives is the one" {
  given account("ana") running
  run opens(user: "ana")
  expect result == "one run"
  expect !begun account
}
test "a second run for the same is not begun" {
  given account("ana") running
  run account(first: Command { user: "ana", amount: 3 })
  expect failed "has one run at a time for each `first.user`"
}
"#,
    );
    assert!(ok, "{said}");
    assert!(said.contains("12 test(s), 0 failed"), "{said}");
}

#[test]
fn what_a_test_expected_of_another_run_and_did_not_see_is_said() {
    let (ok, said) = tested(
        "said",
        ACCOUNTS,
        r#"
test "told something else" {
  given account("ana") running
  run remind(user: "ana")
  expect told account("ana") "the place"
}
test "not told to stop" {
  given account("ana") running
  run remind(user: "ana")
  expect cancelled account("ana")
}
"#,
    );
    assert!(!ok, "{said}");
    assert!(
        said.contains(
            "`account(\"ana\")` was never told \"the place\" (it was said: \"Mind the time\")"
        ) || said.contains("Mind the time"),
        "{said}"
    );
    assert!(said.contains("never cancelled"), "{said}");
}

#[test]
fn a_run_begun_without_a_subject_is_named_by_its_id() {
    let (ok, said) = tested(
        "ids",
        r#"
use roles { owner }
workflow research(topic: Text) -> Text {
  wait 1h
  return "about {topic}"
}
main() {
  spawn research(topic: "wine") -> a
  spawn research(topic: "cheese") -> b
  wait 10m
  let first = research.status(a)
  let second = research.status(b)
  return "{first.state}, {second.state}: {first.result ?? "nothing"}"
}
"#,
        r#"
test "in the order they are begun" {
  given research("r1") done after 5m returns "red"
  given research("r2") done after 20m returns "blue"
  run main()
  expect result == "done, running: red"
}
test "with nothing said of them they run" {
  run main()
  expect result == "running, running: nothing"
}
"#,
    );
    assert!(ok, "{said}");
}

// ---- what the checker refuses --------------------------------------------------

#[test]
fn what_makes_no_sense_of_another_run_is_refused() {
    let with = |steps: &str| {
        refused(&format!(
            "{ACCOUNTS}\nworkflow other(user: Text) -> Text {{\n{steps}\n  return \"x\"\n}}\n"
        ))
    };
    for (steps, why) in [
        (
            "  let a = accuont.status(user)",
            "`accuont` is no workflow, nor a queue",
        ),
        (
            "  let a = account.status(3)",
            "which run of `account` is meant",
        ),
        ("  cancel nobody(user)", "`nobody` is no workflow"),
        ("  tell account(user) user.len", "what is told"),
        (
            "  tell account(user)",
            "says something to the agents at work",
        ),
        (
            "  let a = account.status(user)\n  say \"{a.balance}\"",
            "balance",
        ),
        (
            "  let a = account.status(user)\n  say \"{a.shown.balance}\"",
            "may be none",
        ),
        (
            "  show \"here\"",
            "say of what type, in the settings of `other`",
        ),
    ] {
        let said = with(steps);
        assert!(said.contains(why), "{steps}\n---\n{said}");
    }
    for (src, why) in [
        (
            "main(a: Text) {\n  one per today\n  return a\n}",
            "it reads no input of `main`",
        ),
        (
            "main(a: List<Text>) {\n  one per a\n  return \"x\"\n}",
            "what a run is of is a text, a whole number",
        ),
        (
            "main(a: Text) {\n  shows Text\n  return a\n}",
            "never shows it",
        ),
        (
            "main(a: Text) {\n  shows Int\n  show \"three\"\n  return a\n}",
            "what is shown",
        ),
        (
            "main(a: Text) {\n  workflow inner() -> Text {\n    one per a\n    return a\n  }\n  return a\n}",
            "has no run of its own",
        ),
    ] {
        let said = refused(src);
        assert!(said.contains(why), "{src}\n---\n{said}");
    }
}

#[test]
fn who_may_see_stop_and_tell_a_run_is_held_to_its_workflow() {
    let src = |step: &str, access: &str| {
        format!(
            r#"
use roles {{ owner, clerk, guest }}
workflow account(user: Text) -> Text {{
  access {{ run: [owner, clerk]  decide: [owner]  watch: [clerk] }}
  one per user
  wait 1h
  return user
}}
workflow asks(user: Text) -> Text {{
  access {{ run: [{access}] }}
  {step}
  return "x"
}}
"#
        )
    };
    accepted(&src("let a = account.status(user)", "clerk"));
    accepted(&src("cancel account(user)", "clerk"));
    accepted(&src("tell account(user) \"x\"", "owner"));
    for (step, access, why) in [
        (
            "let a = account.status(user)",
            "guest",
            "may see how it stands",
        ),
        ("cancel account(user)", "guest", "may stop it"),
        (
            "tell account(user) \"x\"",
            "clerk",
            "may speak to its agents",
        ),
    ] {
        let said = refused(&src(step, access));
        assert!(said.contains(why), "{step}: {said}");
    }
}

#[test]
fn what_a_run_shows_of_the_outside_is_marked_where_it_is_read() {
    let src = |tail: &str| {
        format!(
            r#"
use roles {{ owner }}
agent a {{ provider: http url: "http://agent.invalid" }}
tools desk {{
  url: "http://tools.invalid/mcp"
  tool pay(to: Text) -> Text  acts  "Pay."
}}
policy {{ approve tool_call desk.pay by owner }}
workflow reads(letter: Text untrusted) -> Text {{
  one per letter.len
  shows Text
  show letter
  return "x"
}}
main() {{
  agent: a
  on fail {{ notify owner "it failed"  abort }}
  let r = reads.status(3)
  {tail}
  return "x"
}}
"#
        )
    };
    accepted(&src("say r.state"));
    let said = refused(&src("tell reads(3) r.shown ?? \"\""));
    assert!(said.contains("says untrusted text to its agents"), "{said}");
}

// ---- played on journals ----------------------------------------------------------

const WRITERS: &str = r#"
agent a { provider: http url: "http://agent.invalid" }
use roles { owner }
workflow writer(topic: Text) -> Text {
  agent: a
  one per topic
  on fail { notify owner "it failed"  abort }
  task write -> x: Text { goal: "Write of {topic}." tools: [] ensure x.len > 0 }
  return x
}
workflow steer(topic: Text) -> Bool {
  tell writer(topic) "Look in France only" -> heard
  return heard
}
workflow stop(topic: Text) -> Bool {
  cancel writer(topic) "too long" -> stopped
  return stopped
}
"#;

/// An agent that hands in "ok"; at its first turn another run speaks to it.
#[derive(Clone)]
struct Desk {
    program: Arc<Program>,
    dir: PathBuf,
    first: Option<&'static str>,
    turns: Arc<Mutex<Vec<String>>>,
}

impl Host for Desk {
    fn fork(&self) -> Option<Box<dyn Host + '_>> {
        Some(Box::new(self.clone()))
    }
    fn turn(&mut self, req: &TurnRequest) -> Result<Turn, String> {
        let nth = {
            let mut t = self.turns.lock().unwrap();
            t.push(format!("{:?}", req.messages));
            t.len()
        };
        if let (Some(wf), 1) = (self.first, nth) {
            assert_eq!(self.play(wf, "wine"), json!(true));
        }
        let submit = req.tools.iter().find(|t| t.name == "submit").unwrap();
        let out = submit.schema["required"][0].as_str().unwrap();
        Ok(Turn {
            calls: vec![ToolCall {
                id: format!("c{nth}"),
                name: "submit".into(),
                args: json!({out: "ok"}),
            }],
            ..Turn::default()
        })
    }
    fn tool_spec(&mut self, name: &str) -> ToolSpec {
        open_spec(name)
    }
    fn tool(&mut self, tool: &str, _: &Value) -> Result<Value, String> {
        Err(format!("no tool {tool}"))
    }
    fn judge(&mut self, _: &leash::ast::AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        None
    }
    fn handler(&mut self, _: &leash::Call) -> Result<(), String> {
        Ok(())
    }
}

impl Desk {
    /// What a run of `wf` gives, played on its own journal.
    fn play(&self, wf: &str, topic: &str) -> Value {
        let mut host = self.clone();
        host.first = None;
        let path = self.dir.join(format!("{wf}-1.jsonl"));
        let run = Engine::new(&self.program, host)
            .journal(&path.to_string_lossy())
            .run(Some(wf), &json!({"topic": topic}), &json!({}), "owner")
            .unwrap();
        match run.outcome {
            Outcome::Done(v) => v,
            other => panic!("{other:?}"),
        }
    }
}

fn desk(name: &str, first: &'static str) -> Desk {
    Desk {
        program: Arc::new(accepted(WRITERS)),
        dir: scratch(name),
        first: Some(first),
        turns: Arc::default(),
    }
}

fn write(d: &Desk) -> Outcome {
    Engine::new(&d.program, d.clone())
        .journal(&d.dir.join("w1.jsonl").to_string_lossy())
        .run(
            Some("writer"),
            &json!({"topic": "wine"}),
            &json!({}),
            "owner",
        )
        .unwrap()
        .outcome
}

#[test]
fn a_word_from_another_run_is_read_by_the_agent_at_work() {
    let d = desk("tell", "steer");
    assert!(matches!(write(&d), Outcome::Done(_)));
    let told: Vec<Value> = events(&d.dir.join("w1.jsonl"))
        .into_iter()
        .filter(|e| e["kind"] == "task.told")
        .collect();
    assert_eq!(told.len(), 1, "{told:?}");
    let turns = d.turns.lock().unwrap().clone();
    assert!(turns[1].contains("Look in France only"), "{turns:?}");
    // Said once it is over, nobody hears it; and that is known.
    let _ = std::fs::remove_file(d.dir.join("steer-1.jsonl"));
    assert_eq!(d.play("steer", "wine"), json!(false));
}

#[test]
fn a_run_told_to_stop_by_another_stops() {
    let d = desk("stop", "stop");
    let out = write(&d);
    let Outcome::Cancelled(by) = &out else {
        panic!("{out:?}")
    };
    assert_eq!((by.by.as_str(), by.reason.as_str()), ("owner", "too long"));
    // Its place is free again.
    let mut host = d.clone();
    host.first = None;
    let again = Engine::new(&d.program, host)
        .journal(&d.dir.join("w2.jsonl").to_string_lossy())
        .run(
            Some("writer"),
            &json!({"topic": "wine"}),
            &json!({}),
            "owner",
        )
        .unwrap();
    assert!(matches!(again.outcome, Outcome::Done(_)));
}

#[test]
fn a_second_run_for_the_same_is_refused_while_one_lives() {
    let src = r#"
use roles { owner }
workflow account(user: Text) -> Text {
  one per user
  ask owner -> ok: Approval { label: "go?" }
  return if ok.exists { user } else { "no" }
}
"#;
    let p = accepted(src);
    let dir = scratch("second");
    let play = |id: &str, user: &str| {
        Engine::live(&p)
            .journal(&dir.join(format!("{id}.jsonl")).to_string_lossy())
            .run(Some("account"), &json!({"user": user}), &json!({}), "owner")
            .unwrap()
            .outcome
    };
    assert!(matches!(play("a1", "ana"), Outcome::Waiting));
    assert!(matches!(play("b1", "bob"), Outcome::Waiting));
    let Outcome::Failed(why) = play("a2", "ana") else {
        panic!("begun twice")
    };
    assert!(why.contains("run `a1` lives for this one"), "{why}");
    assert!(events(&dir.join("a2.jsonl")).is_empty());
    // The one that lives is played again as ever.
    assert!(matches!(play("a1", "ana"), Outcome::Waiting));
}

// ---- a server ----------------------------------------------------------------------

fn call(method: &str, url: &str, body: Option<Value>) -> (u16, Value) {
    let req = ureq::request(method, url).timeout(Duration::from_secs(20));
    let resp = match body {
        Some(b) => req.send_string(&b.to_string()),
        None => req.call(),
    };
    let resp = match resp {
        Ok(r) => r,
        Err(ureq::Error::Status(_, r)) => r,
        Err(e) => panic!("{url}: {e}"),
    };
    let status = resp.status();
    let text = resp.into_string().unwrap_or_default();
    (
        status,
        serde_json::from_str(&text).unwrap_or(Value::String(text)),
    )
}

fn until(url: &str, state: &str) -> Value {
    let began = Instant::now();
    loop {
        let (_, v) = call("GET", url, None);
        if v["state"] == state {
            return v;
        }
        assert!(began.elapsed().as_secs() < 30, "never {state}: {v}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// `leash serve` in its own process, stopped when this is dropped.
struct Served {
    child: std::process::Child,
    url: String,
    said: PathBuf,
}

impl Drop for Served {
    fn drop(&mut self) {
        if std::thread::panicking() {
            let said = std::fs::read_to_string(&self.said).unwrap_or_default();
            eprintln!("the server ({:?}) said: {said}", self.child.try_wait());
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn serve(src: &str, dir: &Path) -> Served {
    std::fs::write(dir.join("main.leash"), src).unwrap();
    let port = support_port::free_port();
    let said = dir.join("server.err");
    let child = std::process::Command::new(env!("CARGO_BIN_EXE_leash"))
        .arg("serve")
        .arg(dir.join("main.leash"))
        .args(["--port", &port.to_string(), "--host", "127.0.0.1", "--runs"])
        .arg(dir.join("runs"))
        .env_remove("LEASH_TOKEN")
        .env("LEASH_SWEEP_SECS", "1")
        .stdout(std::process::Stdio::null())
        .stderr(std::fs::File::create(&said).unwrap())
        .spawn()
        .unwrap();
    let served = Served {
        child,
        url: format!("http://127.0.0.1:{port}"),
        said,
    };
    let began = Instant::now();
    while std::net::TcpStream::connect(("127.0.0.1", port)).is_err() {
        assert!(
            began.elapsed().as_secs() < 20,
            "the server never listened: {:?}",
            Program::parse(src).err()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    served
}

fn command(url: &str, user: &str, amount: i64, id: &str) -> Value {
    let (code, v) = call(
        "POST",
        &format!("{url}/signals"),
        Some(
            json!({"signal": "command", "value": {"user": user, "amount": amount}, "as": "svc", "id": id}),
        ),
    );
    assert!(code == 201 || code == 200, "{code} {v}");
    v
}

fn result(url: &str, workflow: &str, inputs: Value) -> Value {
    let (code, run) = call(
        "POST",
        &format!("{url}/runs"),
        Some(json!({"workflow": workflow, "as": "owner", "inputs": inputs})),
    );
    assert_eq!(code, 201, "{run}");
    let id = run["id"].as_str().unwrap();
    until(&format!("{url}/runs/{id}?as=owner"), "done")["output"].clone()
}

#[test]
fn a_server_keeps_one_run_for_each_and_loses_no_signal() {
    let dir = scratch("one");
    let s = serve(ACCOUNTS, &dir);
    let url = &s.url;
    let first = command(url, "ana", 10, "c1");
    let ana = first["begun"][0]["id"].as_str().unwrap().to_string();
    let bob = command(url, "bob", 5, "c2");
    assert_ne!(bob["begun"][0]["id"], json!(ana));
    // It lives: it hears the next one, and none is begun.
    for (i, amount) in [7, 8, 9].into_iter().enumerate() {
        let v = command(url, "ana", amount, &format!("more{i}"));
        assert_eq!(v["begun"], json!([]), "{v}");
        assert_eq!(v["lives"][0]["id"], json!(ana), "{v}");
    }
    let end = until(&format!("{url}/runs/{ana}?as=owner"), "done");
    assert_eq!(end["output"], 34, "{end}");
    assert_eq!(end["shown"], json!({"balance": 34, "commands": 4}));
    assert_eq!(
        result(url, "balance", json!({"user": "ana"})),
        "closed with 34"
    );
    // Named by what it is of, as the application knows it.
    let of = |which: &str| call("GET", &format!("{url}/runs/{which}?as=owner"), None);
    let (code, named) = of("account(%22ana%22)");
    assert_eq!((code, &named["output"]), (200, &json!(34)), "{named}");
    assert_eq!(of("account(%22eve%22)").0, 404);
    let (code, why) = of("close(%22ana%22)");
    assert_eq!(code, 400, "{why}");
    assert!(why.to_string().contains("not `one per` anything"), "{why}");
    // Its notes are its own, and there for a person to read.
    let notes = |of: &str| call("GET", &format!("{url}/notes/{of}"), None).1["notes"].clone();
    let all = notes("account");
    assert_eq!(all["account(\"ana\")"]["balance"]["value"], 34, "{all}");
    assert_eq!(all["account(\"bob\")"]["balance"]["value"], 5, "{all}");
    let one = notes("account(%22bob%22)");
    assert_eq!(one.as_object().unwrap().len(), 1, "{one}");
    // Over, it is in nobody's way.
    let v = command(url, "ana", 1, "c3");
    assert_eq!(v["begun"].as_array().unwrap().len(), 1, "{v}");
    assert_ne!(v["begun"][0]["id"], json!(ana));
    // Asked for by hand, it is the one that lives.
    let (code, v2) = call(
        "POST",
        &format!("{url}/runs"),
        Some(
            json!({"workflow": "account", "as": "svc", "inputs": {"first": {"user": "ana", "amount": 50}}}),
        ),
    );
    assert_eq!(code, 200, "{v2}");
    assert_eq!(
        (&v2["id"], &v2["new"]),
        (&v["begun"][0]["id"], &json!(false))
    );
    let (code, v3) = call(
        "POST",
        &format!("{url}/runs/account(%22ana%22)/pause"),
        Some(json!({"as": "owner"})),
    );
    assert_eq!(code, 200, "{v3}");
    assert_eq!(of("account(%22ana%22)").1["paused"]["by"], "owner");
    let resumed = call(
        "POST",
        &format!("{url}/runs/account(%22ana%22)/resume"),
        Some(json!({"as": "owner"})),
    );
    assert_eq!(resumed.0, 200, "{}", resumed.1);
    assert_eq!(result(url, "close", json!({"user": "ana"})), true);
    let id = v["begun"][0]["id"].as_str().unwrap();
    let end = until(&format!("{url}/runs/{id}?as=owner"), "cancelled");
    assert_eq!(end["cancelled"]["reason"], "asked to leave");
}

/// A run that hears nothing while it works: what comes for the same is done
/// after it, one at a time and in order.
const ONE_BY_ONE: &str = r#"
use roles { owner, svc }
type Job { who: Text  n: Int }
signal command: Job
notes done { order: List<Text> = [] }
workflow work(job: Job) -> Int {
  on signal command as svc
  one per job.who
  note done.order += "begin {job.who}{job.n}"
  wait 1s
  note done.order += "end {job.who}{job.n}"
  return job.n
}
workflow order() -> List<Text> { return done.order }
"#;

#[test]
fn signals_a_run_did_not_take_are_played_after_it_in_order() {
    let dir = scratch("serial");
    let s = serve(ONE_BY_ONE, &dir);
    let url = &s.url;
    for n in 1..=5 {
        for who in ["a", "b"] {
            call(
                "POST",
                &format!("{url}/signals"),
                Some(
                    json!({"signal": "command", "value": {"who": who, "n": n}, "as": "svc", "id": format!("{who}{n}")}),
                ),
            );
        }
    }
    let began = Instant::now();
    let order = loop {
        let got = result(url, "order", json!({}));
        if got.as_array().is_some_and(|a| a.len() >= 20) {
            break got;
        }
        assert!(began.elapsed().as_secs() < 40, "{got}");
        std::thread::sleep(Duration::from_millis(200));
    };
    for who in ["a", "b"] {
        let its: Vec<String> = order
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|l| l.as_str())
            .filter(|l| l.contains(&format!(" {who}")))
            .map(String::from)
            .collect();
        let want: Vec<String> = (1..=5)
            .flat_map(|n| [format!("begin {who}{n}"), format!("end {who}{n}")])
            .collect();
        assert_eq!(its, want);
    }
}

#[test]
fn many_starts_at_once_are_one_run() {
    let dir = scratch("race");
    let s = serve(ACCOUNTS, &dir);
    let url = s.url.clone();
    let ids: Vec<String> = std::thread::scope(|scope| {
        let all: Vec<_> = (0..12)
            .map(|n| {
                let url = &url;
                scope.spawn(move || {
                    let (_, v) = call(
                        "POST",
                        &format!("{url}/runs"),
                        Some(json!({"workflow": "account", "as": "svc", "inputs": {"first": {"user": "ana", "amount": n}}})),
                    );
                    v["id"].as_str().unwrap_or_else(|| panic!("{v}")).to_string()
                })
            })
            .collect();
        all.into_iter().map(|t| t.join().unwrap()).collect()
    });
    assert!(ids.iter().all(|i| i == &ids[0]), "{ids:?}");
}

/// A desk that takes three seconds to answer.
fn slow_desk() -> String {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for s in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let mut s = s;
                let mut buf = [0u8; 4096];
                let _ = s.read(&mut buf);
                std::thread::sleep(Duration::from_secs(3));
                let _ = s.write_all(
                    b"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 4\r\nconnection: close\r\n\r\n\"ok\"",
                );
            });
        }
    });
    url
}

#[test]
fn a_run_is_asked_about_while_it_is_busy() {
    let dir = scratch("busy");
    let src = format!(
        r#"
use roles {{ owner, svc }}
api bank {{
  url: "{}"
  tool move_money(user: Text) -> Text  acts post "/move"  "Slow."
}}
workflow account(user: Text) -> Text {{
  one per user
  shows Text
  show "moving the money"
  call move_money(user: user) -> said: Text
  show "moved"
  return said
}}
workflow look(user: Text) -> Text {{
  let a = account.status(user)
  return "{{a.state}}: {{a.shown ?? "nothing"}}"
}}
"#,
        slow_desk()
    );
    let s = serve(&src, &dir);
    let url = &s.url;
    let (code, run) = call(
        "POST",
        &format!("{url}/runs"),
        Some(json!({"workflow": "account", "as": "owner", "inputs": {"user": "ana"}})),
    );
    assert_eq!(code, 201, "{run}");
    std::thread::sleep(Duration::from_millis(700));
    let asked = Instant::now();
    assert_eq!(
        result(url, "look", json!({"user": "ana"})),
        "running: moving the money"
    );
    assert!(asked.elapsed() < Duration::from_secs(2), "{asked:?}");
    let id = run["id"].as_str().unwrap();
    until(&format!("{url}/runs/{id}?as=owner"), "done");
    assert_eq!(result(url, "look", json!({"user": "ana"})), "done: moved");
}

// ---- a recorded run, as a test -----------------------------------------------

/// `leash test --from` writes how the other runs stood when this one asked,
/// and what it did to them, and the test passes with nothing added to it.
#[test]
fn a_recorded_run_says_how_the_others_stood() {
    let dir = scratch("recorded");
    let main = dir.join("main.leash");
    std::fs::write(
        &main,
        r#"use roles { owner }
type State { at: Text }
workflow import(file: Text) -> Int {
  one per file
  shows State
  show State { at: "row 7 of {file}" }
  wait 40s
  return 3
}
workflow hurry(file: Text) -> Text {
  let i = import.status(file)
  if !i.alive { return "nothing to hurry" }
  cancel import(file) "taking too long" -> stopped
  return "{i.shown?.at ?? "?"}: {if stopped { "stopped" } else { "over" }}"
}
"#,
    )
    .unwrap();
    let runs = dir.join("runs");
    let leash = |args: &[&str]| {
        let mut c = std::process::Command::new(env!("CARGO_BIN_EXE_leash"));
        c.args(args).current_dir(&dir);
        c
    };
    // An input written as a flag is told how it is written.
    let o = leash(&["run", "main.leash", "import", "--file", "a.csv"])
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&o.stderr).to_string();
    assert!(
        err.contains("written without dashes, `file=a.csv`"),
        "{err}"
    );
    let mut busy = leash(&[
        "run",
        "main.leash",
        "import",
        "file=a.csv",
        "--runs",
        "runs",
    ])
    .stdout(std::process::Stdio::null())
    .stderr(std::process::Stdio::null())
    .spawn()
    .unwrap();
    let began = Instant::now();
    let shown = || {
        std::fs::read_dir(&runs)
            .into_iter()
            .flatten()
            .flatten()
            .any(|f| std::fs::read_to_string(f.path()).is_ok_and(|t| t.contains("run.shown")))
    };
    while !shown() {
        assert!(began.elapsed() < Duration::from_secs(60), "it never began");
        std::thread::sleep(Duration::from_millis(50));
    }
    let asked = leash(&[
        "run",
        "main.leash",
        "hurry",
        "file=a.csv",
        "--runs",
        "runs",
        "--journal",
        "runs/asked.jsonl",
    ])
    .output()
    .unwrap();
    assert!(
        asked.status.success(),
        "{}",
        String::from_utf8_lossy(&asked.stderr)
    );
    let _ = busy.wait();
    let o = leash(&["test", "main.leash", "--from", "runs/asked.jsonl"])
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&o.stdout).to_string();
    let err = String::from_utf8_lossy(&o.stderr).to_string();
    for want in [
        "given import(\"a.csv\") running shows { at: \"row 7 of a.csv\" }",
        "expect cancelled import(\"a.csv\") \"taking too long\"",
        "expect result == \"row 7 of a.csv: stopped\"",
    ] {
        assert!(said.contains(want), "{want}\n---\n{said}\n{err}");
    }
    assert!(
        err.contains("it passes") || said.contains("it passes"),
        "{said}\n{err}"
    );
}

/// Hears what comes for a moment, and ends: signals find it about to begin,
/// at work, and about to end.
const SHORT_LIVES: &str = r#"
use roles { owner, svc }
type Job { who: Text  n: Int }
signal command: Job
notes done { seen: List<Int> = [] }
workflow work(job: Job) -> Int {
  on signal command as svc
  one per job.who
  note done.seen += job.n
  for _i in range(1, 2) {
    wait for signal command where c.who == job.who timeout 1s -> c
    if c != none { note done.seen += c.n }
  }
  return job.n
}
workflow seen() -> List<Int> { return done.seen }
"#;

#[test]
fn signals_that_arrive_at_one_instant_are_each_handled_once() {
    // One hears nothing while it lives, and the other hears some.
    for (name, src, rounds) in [("burst", ONE_BY_ONE, 1), ("bursts", SHORT_LIVES, 4)] {
        let dir = scratch(name);
        let s = serve(src, &dir);
        let (keys, each) = (6, 5);
        for round in 0..rounds {
            std::thread::scope(|scope| {
                for n in 0..keys * each {
                    let url = &s.url;
                    scope.spawn(move || {
                        let n = round * keys * each + n;
                        let job = json!({"who": format!("k{}-", n % keys), "n": n});
                        let sent = json!({"signal": "command", "value": job, "as": "svc"});
                        let (code, v) = call("POST", &format!("{url}/signals"), Some(sent));
                        assert_eq!(code, 201, "{v}");
                    });
                }
            });
            std::thread::sleep(Duration::from_millis(700));
        }
        let all = keys * rounds * each;
        let began = Instant::now();
        let mut seen: Vec<usize> = loop {
            let got = match name {
                "burst" => {
                    let lines = result(&s.url, "order", json!({}));
                    let lines: Vec<String> = serde_json::from_value(lines).unwrap();
                    let ended = lines.iter().filter_map(|l| l.strip_prefix("end "));
                    ended
                        .map(|l| l.split_once('-').unwrap().1.parse().unwrap())
                        .collect()
                }
                _ => serde_json::from_value(result(&s.url, "seen", json!({}))).unwrap(),
            };
            if Vec::len(&got) >= all || began.elapsed().as_secs() > 60 {
                break got;
            }
            std::thread::sleep(Duration::from_millis(300));
        };
        seen.sort();
        assert_eq!(seen, (0..all).collect::<Vec<_>>(), "{name}");
    }
}

/// Waits for a person, and hears nothing.
const ASKS: &str = r#"
use roles { owner, svc }
type Job { who: Text  n: Int }
signal command: Job
workflow work(job: Job) -> Int {
  on signal command as svc
  one per job.who
  ask owner -> ok: Bool { label: "Go on?"  show: "{job.n}" }
  return if ok { job.n } else { 0 }
}
"#;

#[test]
fn a_run_stopped_where_nothing_serves_leaves_the_next_to_a_server() {
    let dir = scratch("stopped");
    let runs = dir.join("runs");
    let begun = {
        let s = serve(ASKS, &dir);
        let send = |n: i64| {
            let job = json!({"who": "a", "n": n});
            let sent = json!({"signal": "command", "value": job, "as": "svc"});
            call("POST", &format!("{}/signals", s.url), Some(sent)).1
        };
        let id = send(1)["begun"][0]["id"].as_str().unwrap().to_string();
        until(&format!("{}/runs/{id}?as=owner", s.url), "waiting");
        assert_eq!(send(2)["lives"][0]["id"], json!(id));
        id
    };
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_leash"))
        .arg("cancel")
        .arg(dir.join("main.leash"))
        .arg(runs.join(format!("{begun}.jsonl")))
        .args(["--as", "svc", "--reason", "enough"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    // Stopping it said nothing of the other: it is not lost, and begins here.
    let s = serve(ASKS, &dir);
    let began = Instant::now();
    loop {
        let (_, all) = call("GET", &format!("{}/runs?as=owner", s.url), None);
        let waits = |r: &Value| r["state"] == "waiting" && r["id"] != json!(begun);
        if all["runs"].as_array().is_some_and(|a| a.iter().any(waits)) {
            break;
        }
        assert!(began.elapsed().as_secs() < 20, "{all}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Each round of the keeper is a run of its own (`begin again`). Between two
/// of them the next is there already, and shows what the last one showed; and
/// a word that arrives as it hands over is heard by the next.
#[test]
fn a_run_that_hands_over_is_always_there() {
    let dir = scratch("handover");
    let s = serve(
        r#"
use roles { app }
signal poke: Text
workflow keeper(k: Text, n: Int = 0) -> Int {
  access { run: [app]  watch: [app]  decide: [app] }
  one per k
  shows Int
  show n
  wait for signal poke where p == k timeout 30d -> p
  begin again(k: k, n: n + 1)
}
workflow ask(k: Text) -> Text {
  access { run: [app]  watch: [app]  decide: [app] }
  route get "/ask/{k}" as app { open: yes  limit: 10000 per minute }
  let there = keeper.status(k)
  emit poke(k)
  return "{there.state} {there.alive} {there.shown ?? -1}"
}
"#,
        &dir,
    );
    let (code, v) = call(
        "POST",
        &format!("{}/runs", s.url),
        Some(json!({"workflow": "keeper", "as": "app", "inputs": {"k": "a"}})),
    );
    assert_eq!(code, 201, "{v}");
    let id = v["id"].as_str().unwrap().to_string();
    until(&format!("{}/runs/{id}?as=app", s.url), "waiting");
    let mut most = 0;
    for _ in 0..40 {
        let (code, said) = call("GET", &format!("{}/ask/a", s.url), None);
        let said = said.as_str().unwrap_or("").to_string();
        assert_eq!(code, 200, "{said}");
        let mut words = said.split(' ');
        let state = words.next().unwrap();
        assert!(
            ["waiting", "running", "starting"].contains(&state),
            "{said}"
        );
        assert_eq!(words.next(), Some("true"), "{said}");
        // What it shows may be a round behind, never one back.
        let n: i64 = words.next().unwrap().parse().unwrap();
        assert!(n >= most && (0..=40).contains(&n), "{said} after {most}");
        most = n;
    }
    let began = Instant::now();
    loop {
        let (_, said) = call("GET", &format!("{}/ask/b", s.url), None);
        assert_eq!(said, "none false -1");
        let all = std::fs::read_dir(dir.join("runs")).unwrap().flatten();
        let handed = all
            .filter(|f| f.path().extension().is_some_and(|x| x == "jsonl"))
            .filter(|f| {
                let first = &events(&f.path())[0]["data"];
                first["workflow"] == "keeper" && first["inputs"]["n"] == 40
            });
        if handed.count() == 1 {
            return;
        }
        assert!(began.elapsed().as_secs() < 30, "a word was lost");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Three workflows listen, and one of them cannot begin with what came: the
/// two others do.
#[test]
fn a_listener_that_cannot_begin_leaves_the_others_their_signal() {
    let dir = scratch("listeners");
    let s = serve(
        r#"
use roles { app }
type Order { id: Text }
signal order: Order
workflow a_logs(x: Order) -> Text { on signal order as app  return "a '{x.id}'" }
workflow b_each(x: Order) -> Text { on signal order as app  one per x.id  return "b '{x.id}'" }
workflow c_logs(x: Order) -> Text { on signal order as app  return "c '{x.id}'" }
"#,
        &dir,
    );
    let send = |id: &str, n: &str| {
        let body = json!({"signal": "order", "value": {"id": id}, "as": "app", "id": n});
        call("POST", &format!("{}/signals", s.url), Some(body))
    };
    let (code, v) = send("", "n-1");
    assert_eq!(code, 201, "{v}");
    assert_eq!(v["begun"].as_array().map(Vec::len), Some(2), "{v}");
    assert_eq!(v["refused"][0]["workflow"], "b_each", "{v}");
    assert!(
        v["refused"][0]["why"]
            .as_str()
            .unwrap_or("")
            .contains("one per"),
        "{v}"
    );
    let (code, v) = send("o-1", "n-2");
    assert_eq!(code, 201, "{v}");
    assert_eq!(v["begun"].as_array().map(Vec::len), Some(3), "{v}");
    assert!(v.get("refused").is_none(), "{v}");
}
