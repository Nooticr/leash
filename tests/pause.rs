//! Pausing: what a run does and does not do once told, who may tell it, what
//! goes on when it is let go, for one run, a workflow and a whole program.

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

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir()
        .join(format!("leash-pause-of-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn journal(dir: &Path, name: &str) -> String {
    dir.join(format!("{name}.jsonl"))
        .to_string_lossy()
        .to_string()
}

fn events(journal: &str) -> Vec<Value> {
    std::fs::read_to_string(journal)
        .unwrap()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

fn count(journal: &str, kind: &str) -> usize {
    events(journal).iter().filter(|e| e["kind"] == kind).count()
}

const PROGRAM: &str = r#"
agent a { provider: http url: "http://agent.invalid" }
use roles { owner, member, guest }

tools desk {
  url: "http://tools.invalid/mcp"
  tool look(what: Text) -> Text  reads  "Look at one thing."
  tool send(what: Text) -> Text  acts   "Send one thing."
  tool pay(what: Text)  -> Text  acts   "Pay for one thing."
}

policy { approve tool_call desk.pay by owner }

main() {
  agent: a
  access { run: [owner, member]  decide: [owner] }
  task first -> x: Text { goal: "g" tools: [look] ensure x.len > 0 }
  task second -> y: Text { goal: "{x}" tools: [] ensure y.len > 0 }
  return y
}

workflow pays() -> Text {
  access { run: [owner]  decide: [owner] }
  agent: a
  task sends -> x: Text { goal: "g" tools: [look, send, pay]  ensure x.len > 0 }
  return x
}

workflow asks() -> Text {
  access { run: [owner]  decide: [owner] }
  agent: a
  ask owner -> ok: Approval { label: "go?" }
  ensure ok.exists
  task after -> x: Text { goal: "g" tools: [] ensure x.len > 0 }
  return x
}

workflow both() -> Text {
  access { run: [owner]  decide: [owner] }
  agent: a
  parallel {
    task left -> x: Text { goal: "g" tools: [] ensure x.len > 0 }
    task right -> y: Text { goal: "g" tools: [] ensure y.len > 0 }
  }
  task then -> z: Text { goal: "{x} {y}" tools: [] ensure z.len > 0 }
  return z
}
"#;

/// Agents that hand in `"ok"`. `first` looks at two things before it does.
/// `at`: the turn of a task, counted from 0, in the middle of which the run is
/// paused.
#[derive(Clone)]
struct Stage {
    program: Arc<Program>,
    journal: String,
    at: Option<(&'static str, usize)>,
    turns: Arc<Mutex<Vec<String>>>,
    looked: Arc<Mutex<Vec<String>>>,
}

fn stage(program: &Arc<Program>, journal: &str, at: Option<(&'static str, usize)>) -> Stage {
    Stage {
        program: program.clone(),
        journal: journal.to_string(),
        at,
        turns: Arc::default(),
        looked: Arc::default(),
    }
}

impl Stage {
    fn turns(&self) -> Vec<String> {
        self.turns.lock().unwrap().clone()
    }
}

impl Host for Stage {
    fn fork(&self) -> Option<Box<dyn Host + '_>> {
        Some(Box::new(self.clone()))
    }
    fn turn(&mut self, req: &TurnRequest) -> Result<Turn, String> {
        let nth = {
            let mut turns = self.turns.lock().unwrap();
            turns.push(req.task.to_string());
            turns.iter().filter(|t| *t == req.task).count() - 1
        };
        if self.at == Some((req.task, nth)) {
            leash::pause_run(
                &self.program,
                &self.journal,
                "owner",
                "the prices are wrong",
            )
            .unwrap();
        }
        // What it has seen is in what it is shown, whoever played the turns.
        let seen = req.messages.len();
        let call = |name: &str, args: Value| ToolCall {
            id: format!("c{seen}"),
            name: name.into(),
            args,
        };
        let submit = req.tools.iter().find(|t| t.name == "submit").unwrap();
        let out = submit.schema["required"][0].as_str().unwrap();
        let calls = match (req.task, seen) {
            ("first", 0 | 1) => vec![call("look", json!({"what": "one"}))],
            ("first", 2 | 3) => vec![call("look", json!({"what": "two"}))],
            // Twice the same in a turn, on purpose: two things.
            ("sends", 0 | 1) => vec![
                call("look", json!({"what": "one"})),
                call("send", json!({"what": "two"})),
                call("send", json!({"what": "two"})),
                call("send", json!({"what": "bad"})),
            ],
            ("sends", 2 | 3) => vec![
                call("send", json!({"what": "three"})),
                call("pay", json!({"what": "four"})),
                call("send", json!({"what": "five"})),
            ],
            _ => vec![call("submit", json!({out: "ok"}))],
        };
        Ok(Turn {
            calls,
            ..Default::default()
        })
    }
    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        open_spec(full)
    }
    fn tool(&mut self, _: &str, args: &Value) -> Result<Value, String> {
        let what = args["what"].as_str().unwrap_or("").to_string();
        self.looked.lock().unwrap().push(what.clone());
        if what == "bad" {
            return Err("there is no such thing".into());
        }
        Ok(json!(format!("seen {what}")))
    }
    fn judge(&mut self, _: &leash::ast::AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        Some(true)
    }
    fn handler(&mut self, _: &leash::Call) -> Result<(), String> {
        Ok(())
    }
}

fn play(p: &Program, host: &Stage, workflow: Option<&str>) -> Outcome {
    Engine::new(p, host.clone())
        .journal(&host.journal)
        .run(workflow, &json!({}), &json!({}), "owner")
        .unwrap()
        .outcome
}

#[test]
fn a_run_paused_in_a_turn_goes_on_from_there_and_does_nothing_twice() {
    let p = Arc::new(accepted(PROGRAM));
    let whole = {
        let host = stage(&p, &journal(&scratch("whole"), "r"), None);
        assert!(matches!(play(&p, &host, None), Outcome::Done(_)));
        let looked = host.looked.lock().unwrap().clone();
        (host.turns(), looked)
    };
    // Whichever turn it is paused in: the first, one between two calls, the
    // one that hands in, or that of the last task.
    for (task, nth) in [("first", 0), ("first", 1), ("first", 2), ("second", 0)] {
        let j = journal(&scratch(&format!("turn-{task}-{nth}")), "r");
        let host = stage(&p, &j, Some((task, nth)));
        let out = play(&p, &host, None);
        if task == "second" {
            // Nothing was left to do but to end: it may have ended.
            assert!(
                matches!(out, Outcome::Done(_) | Outcome::Waiting),
                "{out:?}"
            );
        } else {
            assert!(matches!(out, Outcome::Waiting), "{task} {nth}: {out:?}");
            assert_eq!(host.turns().len(), nth + 1, "{task} {nth}");
            let s = leash::status(&j).unwrap();
            assert_eq!(s["state"], "paused");
            assert_eq!(s["reason"], "the prices are wrong");
            assert_eq!(s["paused"]["by"], "owner");
            // Played again while it is paused, it does nothing more.
            let before = events(&j).len();
            assert!(matches!(play(&p, &host, None), Outcome::Waiting));
            assert_eq!(host.turns().len(), nth + 1);
            assert_eq!(count(&j, "run.paused"), 1);
            assert!(events(&j).len() <= before + 1, "{:?}", events(&j).last());
        }
        match leash::resume_run(&p, &j, "member") {
            Err(why) if task == "second" => assert_eq!(why, "the run has already ended"),
            other => assert!(other.is_ok(), "{other:?}"),
        }
        let s = leash::status(&j).unwrap();
        assert_eq!(s["paused"], json!(null));
        match play(&p, &host, None) {
            Outcome::Done(v) => assert_eq!(v, "ok"),
            other => panic!("{task} {nth}: {other:?}"),
        }
        assert_eq!(host.turns(), whole.0, "{task} {nth}");
        assert_eq!(*host.looked.lock().unwrap(), whole.1, "{task} {nth}");
        assert_eq!(count(&j, "task.rejected"), 0);
        if task == "first" {
            assert_eq!(count(&j, "run.paused"), 1);
            let evs = events(&j);
            let on = evs.iter().find(|e| e["kind"] == "run.resumed").unwrap();
            assert_eq!(on["data"]["by"], "member");
        }
        assert_eq!(leash::status(&j).unwrap()["state"], "done");
    }
}

/// Found while pausing was written: once a person had approved a call, the
/// calls the agent had made before it were made again.
#[test]
fn what_an_agent_did_before_it_waited_for_a_person_is_not_done_again() {
    let p = Arc::new(accepted(PROGRAM));
    let j = journal(&scratch("pays"), "r");
    let host = stage(&p, &j, None);
    assert!(matches!(play(&p, &host, Some("pays")), Outcome::Waiting));
    let looked = |h: &Stage| h.looked.lock().unwrap().join(" ");
    assert_eq!(looked(&host), "one two two bad three");
    let id = leash::pending(&j).unwrap()[0]["data"]["id"].clone();
    leash::answer(&j, id.as_str().unwrap(), "approve", None, "owner").unwrap();
    assert!(matches!(play(&p, &host, Some("pays")), Outcome::Done(_)));
    assert_eq!(looked(&host), "one two two bad three four five");
    assert_eq!(host.turns().len(), 3, "a turn was asked again");
    assert_eq!(count(&j, "tool.called"), 7);
    assert_eq!(count(&j, "tool.returned"), 7);
}

#[test]
fn every_branch_stops_and_what_they_did_is_kept() {
    let p = Arc::new(accepted(PROGRAM));
    let j = journal(&scratch("both"), "r");
    let host = stage(&p, &j, Some(("left", 0)));
    assert!(matches!(play(&p, &host, Some("both")), Outcome::Waiting));
    assert!(!host.turns().contains(&"then".to_string()));
    leash::resume_run(&p, &j, "owner").unwrap();
    assert!(matches!(play(&p, &host, Some("both")), Outcome::Done(_)));
    let mut turns = host.turns();
    turns.sort();
    assert_eq!(turns, ["left", "right", "then"]);
    assert_eq!(count(&j, "run.paused"), 1);
    assert_eq!(count(&j, "run.resumed"), 1);
}

#[test]
fn a_paused_run_may_be_answered_and_does_nothing_with_it_until_it_goes_on() {
    let p = Arc::new(accepted(PROGRAM));
    let j = journal(&scratch("asks"), "r");
    let host = stage(&p, &j, None);
    assert!(matches!(play(&p, &host, Some("asks")), Outcome::Waiting));
    assert_eq!(leash::status(&j).unwrap()["state"], "waiting");

    // Who may: whoever may stop it.
    let no = leash::pause_run(&p, &j, "guest", "").unwrap_err();
    assert!(no.contains("role `guest` may not pause `asks`"), "{no}");
    let s = leash::pause_run(&p, &j, "owner", "").unwrap();
    assert_eq!(s["paused"]["of"], "run");
    // It waits for its answer still, and may have it.
    assert_eq!(s["state"], "waiting");
    let id = leash::pending(&j).unwrap()[0]["data"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    leash::answer(&j, &id, "approve", None, "owner").unwrap();
    assert!(matches!(play(&p, &host, Some("asks")), Outcome::Waiting));
    assert_eq!(host.turns(), Vec::<String>::new());
    assert_eq!(leash::status(&j).unwrap()["state"], "paused");
    leash::resume_run(&p, &j, "owner").unwrap();
    assert!(matches!(play(&p, &host, Some("asks")), Outcome::Done(_)));
    assert_eq!(host.turns(), ["after"]);
    // Ended, there is nothing to pause.
    let no = leash::pause_run(&p, &j, "owner", "").unwrap_err();
    assert_eq!(no, "the run has already ended");
}

/// A run that was accepted and has written nothing yet: who asks right after
/// pausing it is told that it is.
#[test]
fn a_run_that_has_not_begun_says_that_it_is_paused() {
    let dir = scratch("early");
    let j = journal(&dir, "r");
    std::fs::write(&j, "").unwrap();
    assert_eq!(leash::status(&j).unwrap()["paused"], json!(null));
    let by = leash::pause::Of::Run("r".into());
    leash::pause::pause(&dir, &by, "owner", "a look first").unwrap();
    let s = leash::status(&j).unwrap();
    assert_eq!(
        (&s["state"], &s["paused"]["by"]),
        (&json!("starting"), &json!("owner"))
    );
}

#[test]
fn a_paused_run_is_stopped_at_once_when_told() {
    let p = Arc::new(accepted(PROGRAM));
    let j = journal(&scratch("stop"), "r");
    let host = stage(&p, &j, Some(("first", 1)));
    assert!(matches!(play(&p, &host, None), Outcome::Waiting));
    leash::cancel(&p, &j, "owner", "no longer needed").unwrap();
    match play(&p, &host, None) {
        Outcome::Cancelled(who) => assert_eq!(who.by, "owner"),
        other => panic!("{other:?}"),
    }
    assert_eq!(host.turns().len(), 2);
    let s = leash::status(&j).unwrap();
    assert_eq!(s["state"], "cancelled");
    assert_eq!(s["paused"], json!(null));
}

#[test]
fn a_workflow_or_the_whole_program_is_paused_by_who_may_stop_them() {
    let p = Arc::new(accepted(PROGRAM));
    let dir = scratch("all");
    // `member` may run `main`, and has no say in the others.
    let no = leash::pause_all(&p, &dir, None, "member", "").unwrap_err();
    assert!(no.contains("role `member` may not"), "{no}");
    let no = leash::pause_all(&p, &dir, Some("nope"), "owner", "").unwrap_err();
    assert!(no.contains("nope"), "{no}");
    assert_eq!(
        leash::pause_all(&p, &dir, Some("main"), "member", "costs too much"),
        Ok(true)
    );
    // One of that workflow begins, and waits at its first step.
    let one = stage(&p, &journal(&dir, "one"), None);
    assert!(matches!(play(&p, &one, None), Outcome::Waiting));
    assert_eq!(one.turns().len(), 0);
    let s = leash::status(&one.journal).unwrap();
    assert_eq!(s["state"], "paused");
    assert_eq!(s["paused"]["name"], "main");
    // Another goes on.
    let two = stage(&p, &journal(&dir, "two"), None);
    assert!(matches!(play(&p, &two, Some("both")), Outcome::Done(_)));
    // The run's own pause and the program's both hold it.
    leash::pause_run(&p, &one.journal, "owner", "").unwrap();
    assert_eq!(leash::pause_all(&p, &dir, None, "owner", ""), Ok(true));
    leash::resume_all(&p, &dir, Some("main"), "owner").unwrap();
    leash::resume_run(&p, &one.journal, "owner").unwrap();
    assert!(matches!(play(&p, &one, None), Outcome::Waiting));
    assert_eq!(leash::resume_all(&p, &dir, None, "owner"), Ok(true));
    assert_eq!(leash::resume_all(&p, &dir, None, "owner"), Ok(false));
    assert!(matches!(play(&p, &one, None), Outcome::Done(_)));
}

// ---- a server -------------------------------------------------------------------

const SERVED: &str = r#"
use roles { owner, guest }

workflow quick(n: Int) -> Int {
  access { run: [owner]  decide: [owner] }
  say "one"
  return n + 1
}

workflow asks() -> Text {
  access { run: [owner]  decide: [owner] }
  ask owner -> ok: Approval { label: "go?" }
  ensure ok.exists
  say "went on"
  return "went"
}

workflow ticks() -> Text {
  schedule every 1m as owner
  access { run: [owner]  decide: [owner] }
  say "tick"
  return "ticked"
}
"#;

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
        assert!(began.elapsed().as_secs() < 20, "never {state}: {v}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// `leash serve` in its own process, stopped when this is dropped.
struct Served {
    child: std::process::Child,
    url: String,
}

impl Drop for Served {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn serve(program: &Path, runs: &Path) -> Served {
    let port = support_port::free_port();
    let child = std::process::Command::new(env!("CARGO_BIN_EXE_leash"))
        .arg("serve")
        .arg(program)
        .args(["--port", &port.to_string(), "--host", "127.0.0.1", "--runs"])
        .arg(runs)
        .env_remove("LEASH_TOKEN")
        .env("LEASH_SWEEP_SECS", "1")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let served = Served {
        child,
        url: format!("http://127.0.0.1:{port}"),
    };
    let began = Instant::now();
    while std::net::TcpStream::connect(("127.0.0.1", port)).is_err() {
        assert!(began.elapsed().as_secs() < 20, "the server never listened");
        std::thread::sleep(Duration::from_millis(20));
    }
    served
}

fn begin(url: &str, workflow: &str, inputs: Value) -> String {
    let (code, run) = call(
        "POST",
        &format!("{url}/runs"),
        Some(json!({"workflow": workflow, "as": "owner", "inputs": inputs})),
    );
    assert_eq!(code, 201, "{run}");
    run["id"].as_str().unwrap().to_string()
}

#[test]
fn a_server_pauses_its_program_and_loses_nothing_that_comes_meanwhile() {
    let dir = scratch("served");
    std::fs::write(dir.join("main.leash"), SERVED).unwrap();
    let runs = dir.join("runs");
    let s = serve(&dir.join("main.leash"), &runs);
    let url = &s.url;
    let asks = begin(url, "asks", json!({}));
    let asks_at = format!("{url}/runs/{asks}?as=owner");
    until(&asks_at, "waiting");

    let (code, v) = call(
        "POST",
        &format!("{url}/pause"),
        Some(json!({"reason": "x"})),
    );
    assert_eq!(code, 400, "{v}");
    let (code, v) = call(
        "POST",
        &format!("{url}/pause"),
        Some(json!({"as": "guest"})),
    );
    assert_eq!(code, 403, "{v}");
    let (code, v) = call(
        "POST",
        &format!("{url}/pause"),
        Some(json!({"as": "owner", "reason": "the supplier is down"})),
    );
    assert_eq!((code, &v["changed"]), (200, &json!(true)), "{v}");
    assert_eq!(v["paused"][0]["reason"], "the supplier is down");
    assert_eq!(
        call("GET", &format!("{url}/pause"), None).1["paused"],
        v["paused"]
    );

    // What is asked for meanwhile is taken, and waits.
    let quick = begin(url, "quick", json!({"n": 1}));
    let quick_at = format!("{url}/runs/{quick}?as=owner");
    let held = until(&quick_at, "paused");
    assert_eq!(held["paused"]["by"], "owner");
    let ask = call("GET", &asks_at, None).1["pending"][0]["id"].clone();
    let (code, v) = call(
        "POST",
        &format!("{url}/runs/{asks}/answers"),
        Some(json!({"as": "owner", "ask": ask, "answer": "approve"})),
    );
    assert_eq!(code, 200, "{v}");
    until(&asks_at, "paused");
    // Its sweeps, one a second here, play none of them.
    std::thread::sleep(Duration::from_millis(2500));
    for at in [&asks_at, &quick_at] {
        assert_eq!(call("GET", at, None).1["state"], "paused");
    }
    let (_, list) = call("GET", &format!("{url}/runs?as=owner&state=paused"), None);
    assert_eq!(list["runs"].as_array().unwrap().len(), 2, "{list}");

    let (code, v) = call(
        "POST",
        &format!("{url}/resume"),
        Some(json!({"as": "owner"})),
    );
    assert_eq!((code, &v["paused"]), (200, &json!([])), "{v}");
    assert_eq!(until(&quick_at, "done")["output"], 2);
    assert_eq!(until(&asks_at, "done")["output"], "went");

    // One run, over the server; let go of from the command line, whose word
    // the next sweep hears.
    let one = begin(url, "asks", json!({}));
    let one_at = format!("{url}/runs/{one}");
    until(&format!("{one_at}?as=owner"), "waiting");
    let (code, v) = call(
        "POST",
        &format!("{one_at}/pause"),
        Some(json!({"as": "guest"})),
    );
    assert_eq!(code, 403, "{v}");
    let (code, v) = call(
        "POST",
        &format!("{one_at}/pause"),
        Some(json!({"as": "owner"})),
    );
    assert_eq!((code, &v["paused"]["of"]), (200, &json!("run")), "{v}");
    let ask = v["pending"][0]["id"].clone();
    call(
        "POST",
        &format!("{one_at}/answers"),
        Some(json!({"as": "owner", "ask": ask, "answer": "approve"})),
    );
    until(&format!("{one_at}?as=owner"), "paused");
    let program = dir.join("main.leash").to_string_lossy().to_string();
    let path = runs.join(format!("{one}.jsonl"));
    let (code, out) = leash(&["resume", &program, &path.to_string_lossy(), "--as", "owner"]);
    assert_eq!(code, 0, "{out}");
    until(&format!("{one_at}?as=owner"), "done");
    let (code, _) = call(
        "POST",
        &format!("{url}/runs/nope/pause"),
        Some(json!({"as": "owner"})),
    );
    assert_eq!(code, 404);
}

#[test]
fn a_workspace_is_paused_whole_or_by_a_workflow_of_one_member() {
    let dir = scratch("space");
    std::fs::write(
        dir.join("workspace.leash"),
        "workspace shop {\n  goal: \"Customers are helped\"\n  members: [\"care\", \"sales\"]\n}\n",
    )
    .unwrap();
    for (member, workflow) in [("care", "help"), ("sales", "sell")] {
        std::fs::create_dir_all(dir.join(member)).unwrap();
        std::fs::write(
            dir.join(member).join("main.leash"),
            format!(
                "use roles {{ owner, guest }}\nworkflow {workflow}() -> Text {{\n  access {{ run: [owner]  decide: [owner] }}\n  say \"on\"\n  return \"done\"\n}}\n"
            ),
        )
        .unwrap();
    }
    let s = serve(&dir, &dir.join("runs"));
    let url = &s.url;
    let post = |path: &str, body: Value| call("POST", &format!("{url}{path}"), Some(body));
    assert_eq!(post("/pause", json!({"as": "guest"})).0, 403);
    assert_eq!(post("/pause", json!({"as": "owner"})).0, 200);
    let care = begin(&format!("{url}/members/care"), "help", json!({}));
    let sales = begin(&format!("{url}/members/sales"), "sell", json!({}));
    let care = format!("{url}/members/care/runs/{care}?as=owner");
    let sales = format!("{url}/members/sales/runs/{sales}?as=owner");
    until(&care, "paused");
    until(&sales, "paused");
    assert_eq!(post("/resume", json!({"as": "owner"})).0, 200);
    until(&care, "done");
    until(&sales, "done");

    let (code, v) = post("/pause", json!({"as": "owner", "workflow": "sell"}));
    assert_eq!(code, 200, "{v}");
    assert_eq!(
        post("/pause", json!({"as": "owner", "workflow": "nope"})).0,
        400
    );
    let care = begin(&format!("{url}/members/care"), "help", json!({}));
    let sales = begin(&format!("{url}/members/sales"), "sell", json!({}));
    until(&format!("{url}/members/care/runs/{care}?as=owner"), "done");
    until(
        &format!("{url}/members/sales/runs/{sales}?as=owner"),
        "paused",
    );
}

// ---- the command line -----------------------------------------------------------

fn leash(args: &[&str]) -> (i32, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(args)
        .env_remove("LEASH_TOKEN")
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr),
    )
}

#[test]
fn a_program_and_a_run_are_paused_from_the_command_line() {
    let dir = scratch("cli");
    let at = |p: &str| dir.join(p).to_string_lossy().to_string();
    std::fs::write(at("main.leash"), SERVED).unwrap();
    let (p, runs, j) = (at("main.leash"), at("runs"), at("runs/r.jsonl"));
    let run = || leash(&["run", &p, "quick", "n=1", "--journal", &j, "--as", "owner"]);
    let (code, out) = leash(&["pause", &p, "--runs", &runs]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("nothing is paused"), "{out}");
    let (code, out) = leash(&["pause", &p, "--runs", &runs, "--as", "guest"]);
    assert_eq!(code, 1, "{out}");
    let (code, out) = leash(&[
        "pause",
        &p,
        "--runs",
        &runs,
        "--as",
        "owner",
        "--reason",
        "look first",
    ]);
    assert_eq!(code, 0, "{out}");
    let (_, out) = leash(&["pause", &p, "--runs", &runs]);
    assert!(
        out.contains("paused: everything, by owner: look first"),
        "{out}"
    );
    let (code, out) = run();
    assert_eq!(code, 2, "{out}");
    assert!(
        out.contains("owner (the whole program): look first"),
        "{out}"
    );
    let (_, out) = leash(&["status", &j]);
    assert!(out.contains("run: paused"), "{out}");
    assert!(out.contains("paused by: owner"), "{out}");
    // The run's own is another pause: letting go of one leaves the other.
    let (code, out) = leash(&["pause", &p, &j, "--as", "owner"]);
    assert_eq!(code, 0, "{out}");
    let (code, out) = leash(&["resume", &p, "--runs", &runs, "--as", "owner"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("paused: run r, by owner"), "{out}");
    assert_eq!(run().0, 2);
    let (code, out) = leash(&["resume", &p, &j, "--as", "owner"]);
    assert_eq!(code, 0, "{out}");
    let (_, out) = leash(&["status", &j]);
    assert!(out.contains("no longer paused"), "{out}");
    let (code, out) = run();
    assert_eq!(code, 0, "{out}");
    let (code, out) = leash(&["audit", &p, &j]);
    assert_eq!(code, 0, "{out}");
}

#[test]
fn resuming_a_run_that_was_cut_off_says_how_it_goes_on() {
    let dir = scratch("cut-off");
    let at = |p: &str| dir.join(p).to_string_lossy().to_string();
    std::fs::write(at("main.leash"), SERVED).unwrap();
    let (p, j) = (at("main.leash"), at("runs/r.jsonl"));
    let run = || leash(&["run", &p, "quick", "n=1", "--journal", &j, "--as", "owner"]);
    assert_eq!(run().0, 0);
    // As a process killed after its second event leaves it.
    let all = std::fs::read_to_string(&j).unwrap();
    let begun: String = all.split_inclusive('\n').take(2).collect();
    std::fs::write(&j, begun).unwrap();
    let (code, out) = leash(&["resume", &p, &j, "--as", "owner"]);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains(&format!("run again as it was begun, with `--journal {j}`")),
        "{out}"
    );
    let (code, out) = run();
    assert_eq!(code, 0, "{out}");
}

#[test]
fn one_tenant_is_paused_in_its_own_folder() {
    let dir = scratch("tenant");
    let at = |p: &str| dir.join(p).to_string_lossy().to_string();
    std::fs::write(at("main.leash"), SERVED).unwrap();
    let (p, runs) = (at("main.leash"), at("runs"));
    let args = ["pause", &p, "--runs", &runs, "--tenant", "acme"];
    let (code, out) = leash(&[&args[..], &["--as", "owner"]].concat());
    assert_eq!(code, 0, "{out}");
    let theirs = Path::new(&runs).join("tenants/acme");
    assert_eq!(leash::pause::in_force(&theirs).unwrap().len(), 1);
    assert_eq!(leash::pause::in_force(Path::new(&runs)).unwrap().len(), 0);
    let play = |name: &str| {
        let j = at(name);
        leash(&["run", &p, "quick", "n=1", "--journal", &j, "--as", "owner"]).0
    };
    assert_eq!(play("runs/tenants/acme/r.jsonl"), 2);
    assert_eq!(play("runs/tenants/other/r.jsonl"), 0);
    let (_, out) = leash(&args);
    assert!(out.contains("paused: everything, by owner"), "{out}");
}

// ---- every run of a workflow is stopped -----------------------------------------

const DESK: &str = r#"
use roles { owner, clerk, guest }

workflow claim(id: Text) -> Text {
  access { run: [owner]  decide: [clerk] }
  on cancel { notify owner "{id} was stopped" }
  ask clerk -> fine: Bool { label: "In order?"  show: id }
  return "{id}: {fine}"
}

workflow letter(id: Text) -> Text {
  ask clerk -> fine: Bool { label: "In order?"  show: id }
  return "{id}: {fine}"
}
"#;

#[test]
fn every_run_of_a_workflow_is_stopped_on_a_server() {
    let dir = scratch("every-served");
    std::fs::write(dir.join("main.leash"), DESK).unwrap();
    let runs = dir.join("runs");
    let served = serve(&dir, &runs);
    let url = &served.url;
    let claims: Vec<String> = (0..12)
        .map(|n| begin(url, "claim", json!({"id": format!("C-{n}")})))
        .collect();
    let letter = begin(url, "letter", json!({"id": "L-1"}));
    for id in claims.iter().chain([&letter]) {
        until(&format!("{url}/runs/{id}"), "waiting");
    }
    // One has ended, and stays as it ended.
    let first = until(&format!("{url}/runs/{}?as=clerk", claims[0]), "waiting");
    let ask = &first["pending"][0]["id"];
    let one = format!("{url}/runs/{}/answers", claims[0]);
    let yes = json!({"ask": ask, "answer": "provide", "value": true, "as": "clerk"});
    let (code, said) = call("POST", &one, Some(yes));
    assert!(code == 200 || code == 202, "{first} {said}");
    until(&format!("{url}/runs/{}", claims[0]), "done");
    let stop = |body: Value| call("POST", &format!("{url}/runs/cancel"), Some(body));
    let (code, said) = stop(json!({"as": "owner"}));
    assert_eq!(code, 400, "{said}");
    let (code, said) = stop(json!({"workflow": "claim", "as": "guest"}));
    assert_eq!(code, 403, "{said}");
    assert_eq!(said["refused"].as_array().unwrap().len(), 11, "{said}");
    let (code, said) =
        stop(json!({"workflow": "claim", "as": "owner", "reason": "a fault in the form"}));
    assert!(code == 200 || code == 202, "{said}");
    let told = [&said["cancelled"], &said["cancelling"]];
    let told: usize = told.iter().map(|t| t.as_array().unwrap().len()).sum();
    assert_eq!(told, 11, "{said}");
    for id in &claims[1..] {
        let s = until(&format!("{url}/runs/{id}"), "cancelled");
        assert_eq!(s["cancelled"]["reason"], "a fault in the form", "{s}");
        let j = runs.join(format!("{id}.jsonl"));
        assert_eq!(count(&j.to_string_lossy(), "notify.sent"), 1);
    }
    until(&format!("{url}/runs/{}", claims[0]), "done");
    until(&format!("{url}/runs/{letter}"), "waiting");
    // Said again, there is nothing left to stop.
    let (code, said) = stop(json!({"workflow": "claim", "as": "owner"}));
    assert_eq!((code, &said["cancelled"]), (200, &json!([])), "{said}");
}

#[test]
fn every_run_of_a_workflow_is_stopped_from_the_command_line() {
    let dir = scratch("every-cli");
    let at = |p: &str| dir.join(p).to_string_lossy().to_string();
    std::fs::write(at("main.leash"), DESK).unwrap();
    let (p, runs) = (at("main.leash"), at("runs"));
    for (wf, id) in [("claim", "C-1"), ("claim", "C-2"), ("letter", "L-1")] {
        let (j, id_in) = (at(&format!("runs/{id}.jsonl")), format!("id={id}"));
        let (code, out) = leash(&["run", &p, wf, &id_in, "--journal", &j, "--as", "owner"]);
        assert_eq!(code, 2, "{out}");
    }
    let stop = |more: &[&str]| {
        let all = ["cancel", &p, "--runs", &runs];
        leash(&[&all[..], more].concat())
    };
    let (code, out) = stop(&["--as", "owner"]);
    assert!(code == 1 && out.contains("--workflow NAME"), "{out}");
    let (code, out) = stop(&["--as", "owner", "--workflow", "clam"]);
    assert!(code == 1 && out.contains("claim"), "{out}");
    let (code, out) = stop(&["--as", "guest", "--workflow", "claim"]);
    assert_eq!(code, 1, "{out}");
    let state =
        |id: &str| leash::status(&at(&format!("runs/{id}.jsonl"))).unwrap()["state"].clone();
    assert_eq!(state("C-1"), "waiting");
    let (code, out) = stop(&["--as", "owner", "--workflow", "claim"]);
    assert_eq!(code, 0, "{out}");
    assert_eq!(out.matches("cancelled: ").count(), 2, "{out}");
    assert_eq!(
        (state("C-1"), state("C-2")),
        (json!("cancelled"), json!("cancelled"))
    );
    assert_eq!(state("L-1"), "waiting");
    let (code, out) = stop(&["--as", "owner", "--workflow", "claim"]);
    assert!(code == 0 && out.contains("no run of `claim`"), "{out}");
}
