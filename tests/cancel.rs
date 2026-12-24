//! Stopping a run from outside: what it does and does not do once told,
//! who may tell it, what is wound up, and what a caller of an endpoint and
//! a task handed to a remote agent each see of it.

mod support_port;

use leash::host::{open_spec, Call, Host, Stopper, ToolCall, ToolSpec, Turn, TurnRequest};
use leash::{Engine, Outcome, Program, Value};
use serde_json::json;
use std::sync::{Arc, Condvar, Mutex};

const HEAD: &str = r#"
agent a { provider: http url: "http://agent.invalid" }
handlers app { use: [on_end, on_err, on_stop] }
use roles { owner, member, guest }
"#;

fn accepted(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")))
}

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

fn plays(src: &str) {
    let p = accepted(src);
    let reports = p.test();
    assert!(!reports.is_empty(), "no test block in:\n{src}");
    for r in reports {
        assert!(
            r.failures.is_empty(),
            "test \"{}\":\n{}",
            r.name,
            r.failures.join("\n")
        );
    }
}

fn scratch(name: &str) -> String {
    let dir = std::env::temp_dir().join(format!("leash-cancel-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name);
    for ext in ["", ".stop", ".playing", ".answering"] {
        let _ = std::fs::remove_file(format!("{}{ext}", p.to_string_lossy()));
    }
    p.to_string_lossy().to_string()
}

fn events(journal: &str) -> Vec<Value> {
    std::fs::read_to_string(journal)
        .unwrap()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

fn kinds(journal: &str) -> Vec<String> {
    events(journal)
        .iter()
        .map(|e| e["kind"].as_str().unwrap_or("").to_string())
        .collect()
}

fn count(journal: &str, kind: &str) -> usize {
    kinds(journal).iter().filter(|k| *k == kind).count()
}

/// A handler that was called: which, of what, with what, and why.
type Called = (String, String, String, String);

/// What the stage is told to do when a task's turn comes.
#[derive(Clone)]
enum When {
    /// The run is told to stop while the model works; the turn then fails.
    StopAndFail,
    /// The run is told to stop while the model works; the turn hands in.
    StopAndHandIn,
}

/// Every agent hands in `"ok"`, but for the task named: there, the run is
/// told to stop in the middle of the turn. Keeps the turns taken and the
/// handlers called.
#[derive(Clone)]
struct Stage {
    stopper: Stopper,
    at: Option<(&'static str, When)>,
    turns: Arc<Mutex<Vec<String>>>,
    called: Arc<Mutex<Vec<Called>>>,
    forks: bool,
    /// When set, the turn that stops the run first waits until this is
    /// opened: what must be under way beside it is, before the word comes.
    gate: Option<Gate>,
}

/// Shut until something has happened elsewhere in the run.
type Gate = Arc<(Mutex<bool>, Condvar)>;

fn open(gate: &Gate) {
    *gate.0.lock().unwrap() = true;
    gate.1.notify_all();
}

fn stage(at: Option<(&'static str, When)>) -> Stage {
    Stage {
        stopper: Stopper::new(),
        at,
        turns: Arc::default(),
        called: Arc::default(),
        forks: false,
        gate: None,
    }
}

impl Host for Stage {
    fn fork(&self) -> Option<Box<dyn Host + '_>> {
        self.forks.then(|| Box::new(self.clone()) as Box<dyn Host>)
    }
    fn turn(&mut self, req: &TurnRequest) -> Result<Turn, String> {
        self.turns.lock().unwrap().push(req.task.to_string());
        let out = req
            .tools
            .iter()
            .find(|t| t.name == "submit")
            .unwrap()
            .schema["required"][0]
            .as_str()
            .unwrap()
            .to_string();
        if self.forks && req.task == "first" {
            // Side by side with the turn that stops the run: it hands in
            // once the word is out, so what follows it is never begun.
            for _ in 0..500 {
                if req.halt.asked().is_some() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
        if let Some((task, when)) = &self.at {
            if *task == req.task {
                if let Some(gate) = &self.gate {
                    let shut = gate.0.lock().unwrap();
                    drop(gate.1.wait_while(shut, |open| !*open).unwrap());
                }
                // Whoever waits long on the outside looks at this.
                assert!(req.halt.asked().is_none(), "told before anyone told");
                self.stopper.stop("owner", "no longer needed");
                assert_eq!(req.halt.asked().unwrap().by, "owner");
                if matches!(when, When::StopAndFail) {
                    return Err("the line was cut".into());
                }
            }
        }
        Ok(Turn {
            calls: vec![ToolCall {
                id: "s".into(),
                name: "submit".into(),
                args: json!({out: "ok"}),
            }],
            ..Default::default()
        })
    }
    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        open_spec(full)
    }
    fn tool(&mut self, _: &str, _: &Value) -> Result<Value, String> {
        Ok(json!("fetched"))
    }
    fn judge(&mut self, _: &leash::ast::AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        Some(true)
    }
    fn handler(&mut self, c: &Call) -> Result<(), String> {
        self.called.lock().unwrap().push((
            c.handler.clone(),
            c.hook.clone(),
            c.status.clone(),
            c.reason.clone().unwrap_or_default(),
        ));
        Ok(())
    }
}

const TWO_TASKS: &str = r#"
workflow main() -> Text {
  agent: a
  access { run: [owner, member] decide: [owner] }
  on fail { retry 2 then ask owner "help" { retry | abort } }
  on error    { call on_err }
  on cancel   { call on_stop  notify owner "the run was stopped" }
  on finalize { call on_end }
  task first -> one: Text { goal: "g" tools: [] ensure one.len > 0 }
  task second -> two: Text { goal: "{one}" tools: [] ensure two.len > 0 }
  ensure two.exists
  return two
}
"#;

#[test]
fn told_to_stop_while_a_model_works_it_tries_nothing_again_and_asks_nobody() {
    let p = accepted(&(HEAD.to_string() + TWO_TASKS));
    let j = scratch("midturn.jsonl");
    let host = stage(Some(("first", When::StopAndFail)));
    let r = Engine::new(&p, host.clone())
        .journal(&j)
        .stopper(&host.stopper)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap();
    match &r.outcome {
        Outcome::Cancelled(who) => {
            assert_eq!(who.by, "owner");
            assert_eq!(who.reason, "no longer needed");
            assert_eq!(who.told(), "cancelled by owner: no longer needed");
        }
        other => panic!("{other:?}"),
    }
    // One turn, and no more: a turn cut by the stop is not a failure of the
    // agent, so `retry 2` does not play and nobody is asked for help.
    assert_eq!(*host.turns.lock().unwrap(), vec!["first"]);
    assert!(r.pending.is_empty());
    let all = kinds(&j);
    for never in [
        "task.attempt_failed",
        "task.failed",
        "ask.waiting",
        "run.failed",
        "workflow.failed",
    ] {
        assert!(!all.iter().any(|k| k == never), "{never} in {all:?}");
    }
    assert_eq!(count(&j, "workflow.cancelled"), 1);
    assert_eq!(all.last().unwrap(), "run.cancelled");
    let last = events(&j).pop().unwrap();
    assert_eq!(last["data"]["by"], "owner");
    assert_eq!(last["data"]["reason"], "no longer needed");
    // Wound up: `on cancel` and `on finalize` each once, `on error` never.
    let called = host.called.lock().unwrap().clone();
    assert_eq!(
        called,
        vec![
            (
                "on_stop".into(),
                "on cancel".into(),
                "cancelled".into(),
                "no longer needed".into()
            ),
            (
                "on_end".into(),
                "on finalize".into(),
                "cancelled".into(),
                "no longer needed".into()
            ),
        ]
    );
    assert_eq!(count(&j, "notify.sent"), 1);
    // The word is spent, and the run stays ended however often it is played.
    let s = leash::status(&j).unwrap();
    assert_eq!(s["state"], "cancelled");
    assert_eq!(s["cancelling"], false);
    assert_eq!(s["cancelled"]["by"], "owner");
    let before = events(&j).len();
    let again = Engine::new(&p, stage(None))
        .journal(&j)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap();
    assert!(
        matches!(again.outcome, Outcome::Cancelled(_)),
        "{:?}",
        again.outcome
    );
    assert_eq!(events(&j).len(), before);
    assert_eq!(host.called.lock().unwrap().len(), 2);
}

#[test]
fn what_a_model_finished_is_kept_and_nothing_after_it_begins() {
    let p = accepted(&(HEAD.to_string() + TWO_TASKS));
    let j = scratch("handin.jsonl");
    let host = stage(Some(("first", When::StopAndHandIn)));
    let r = Engine::new(&p, host.clone())
        .journal(&j)
        .stopper(&host.stopper)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap();
    assert!(
        matches!(r.outcome, Outcome::Cancelled(_)),
        "{:?}",
        r.outcome
    );
    // The turn was paid for: its result is on record. The second task is not begun.
    assert_eq!(*host.turns.lock().unwrap(), vec!["first"]);
    assert_eq!(count(&j, "task.done"), 1);
    assert_eq!(count(&j, "task.started"), 1);
    assert_eq!(kinds(&j).last().unwrap(), "run.cancelled");
}

const WAITS: &str = r#"
workflow main() -> Text {
  agent: a
  access { run: [owner, member] decide: [owner] }
  on fail { retry 0 then notify owner "x" then abort }
  on cancel { notify owner "stopped while it waited" }
  task first -> one: Text { goal: "g" tools: [] ensure one.len > 0 }
  ask owner -> ok: Approval { label: "send it?" }
  task second -> two: Text { goal: "{one}" tools: [] ensure two.len > 0 }
  ensure two.exists
  return two
}
"#;

#[test]
fn a_run_that_waits_on_a_person_is_stopped_from_outside_its_player() {
    let p = accepted(&(HEAD.to_string() + WAITS));
    let j = scratch("waiting.jsonl");
    let r = Engine::new(&p, stage(None))
        .journal(&j)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap();
    assert!(matches!(r.outcome, Outcome::Waiting), "{:?}", r.outcome);
    assert_eq!(leash::pending(&j).unwrap().len(), 1);

    // Who may: whoever began it, runs the workflow or decides in it.
    let no = leash::cancel(&p, &j, "guest", "").unwrap_err();
    assert!(no.contains("role `guest` may not stop `main`"), "{no}");
    assert!(!std::path::Path::new(&format!("{j}.stop")).exists());

    let s = leash::cancel(&p, &j, "member", "the customer left").unwrap();
    assert_eq!(s["state"], "waiting");
    assert_eq!(s["cancelling"], true);
    // Told twice: the first word stands, and it is no error.
    let s = leash::cancel(&p, &j, "owner", "another reason").unwrap();
    assert_eq!(s["cancelling"], true);

    // Played again by anyone, it is wound up: nothing new is done.
    let host = stage(None);
    let r = Engine::new(&p, host.clone())
        .journal(&j)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap();
    match &r.outcome {
        Outcome::Cancelled(who) => {
            assert_eq!(who.by, "member");
            assert_eq!(who.reason, "the customer left");
        }
        other => panic!("{other:?}"),
    }
    assert!(host.turns.lock().unwrap().is_empty());
    assert!(!std::path::Path::new(&format!("{j}.stop")).exists());
    let s = leash::status(&j).unwrap();
    assert_eq!(s["state"], "cancelled");
    assert_eq!(s["reason"], "the customer left");
    assert_eq!(s["pending"], json!([]));
    assert_eq!(count(&j, "notify.sent"), 1);
    // The question it had asked is closed with it.
    let late = leash::answer(&j, "1.2", "approve", None, "owner").unwrap_err();
    assert!(late.contains("nothing is waiting"), "{late}");
    // Cancelled is cancelled: told again, it says so and changes nothing.
    let before = events(&j).len();
    let s = leash::cancel(&p, &j, "owner", "again").unwrap();
    assert_eq!(s["state"], "cancelled");
    assert_eq!(s["cancelled"]["reason"], "the customer left");
    assert_eq!(events(&j).len(), before);
    assert!(!std::path::Path::new(&format!("{j}.stop")).exists());
}

#[test]
fn a_run_that_ended_is_not_stopped() {
    let p = accepted(&(HEAD.to_string() + TWO_TASKS));
    let j = scratch("done.jsonl");
    let r = Engine::new(&p, stage(None))
        .journal(&j)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap();
    assert!(matches!(r.outcome, Outcome::Done(_)), "{:?}", r.outcome);
    let no = leash::cancel(&p, &j, "owner", "too late").unwrap_err();
    assert_eq!(no, "the run has already ended: done");
    assert_eq!(leash::status(&j).unwrap()["state"], "done");
    assert!(!std::path::Path::new(&format!("{j}.stop")).exists());
}

const SIDE_BY_SIDE: &str = r#"
workflow main() -> Text {
  agent: a
  access { run: [owner] decide: [owner] }
  on fail { retry 0 then notify owner "x" then abort }
  on cancel { log outer_stopped }
  parallel {
    workflow asks -> ok: Approval {
      on cancel { log asks_stopped }
      ask owner -> ok: Approval { label: "go?" }
      ensure ok.exists
    }
    workflow works -> w: Text {
      on cancel { log works_stopped }
      task slow -> w: Text { goal: "g" tools: [] ensure w.len > 0 }
      ensure w.exists
    }
    workflow later -> l: Text {
      on cancel { log later_stopped }
      task first -> f: Text { goal: "g" tools: [] ensure f.len > 0 }
      task never -> l: Text { goal: "{f}" tools: [] ensure l.len > 0 }
      ensure l.exists
    }
  }
  ensure w.exists
  return w
}
"#;

fn logs(journal: &str) -> Vec<String> {
    events(journal)
        .iter()
        .filter(|e| e["kind"] == "hook.fired")
        .filter_map(|e| e["data"]["log"].as_str().map(String::from))
        .collect()
}

#[test]
fn every_workflow_under_way_is_wound_up_once_whatever_it_was_doing() {
    // One after the other (a host that cannot fork), then truly side by side.
    for forks in [false, true] {
        let p = accepted(&(HEAD.to_string() + SIDE_BY_SIDE));
        let j = scratch(if forks {
            "side-forked.jsonl"
        } else {
            "side.jsonl"
        });
        let mut host = stage(Some(("slow", When::StopAndFail)));
        host.forks = forks;
        // Side by side, nothing says the branch that asks has got to its
        // question before the one that works is told to stop; if it has
        // not begun, it never begins and has nothing to wind up. So the
        // word comes only once the question is on record.
        let asked: Gate = Arc::default();
        if forks {
            host.gate = Some(asked.clone());
        }
        let r = Engine::new(&p, host.clone())
            .journal(&j)
            .stopper(&host.stopper)
            .on_event(move |ev| {
                if ev["kind"] == "ask.waiting" {
                    open(&asked);
                }
            })
            .run(None, &json!({}), &json!({}), "owner")
            .unwrap();
        assert!(
            matches!(r.outcome, Outcome::Cancelled(_)),
            "forks {forks}: {:?}",
            r.outcome
        );
        let mut seen = logs(&j);
        seen.sort();
        // The branch that was asking a person before the word came, the one
        // that was working, the one beside them, and the workflow around
        // them: each once.
        let mut want = vec!["asks_stopped", "outer_stopped", "works_stopped"];
        // The third branch: begun (its first task may have run) or not,
        // depending on who got there first. Never its second task.
        if seen.iter().any(|l| l == "later_stopped") {
            want.push("later_stopped");
            want.sort();
        }
        assert_eq!(seen, want, "forks {forks}");
        assert!(!host.turns.lock().unwrap().iter().any(|t| t == "never"));
        assert!(r.pending.is_empty());
        assert_eq!(leash::pending(&j).unwrap().len(), 0);
        assert_eq!(kinds(&j).last().unwrap(), "run.cancelled");
        // Played again: nothing more is written, no hook plays twice.
        let before = events(&j).len();
        let again = Engine::new(&p, stage(None))
            .journal(&j)
            .run(None, &json!({}), &json!({}), "owner")
            .unwrap();
        assert!(matches!(again.outcome, Outcome::Cancelled(_)));
        assert_eq!(events(&j).len(), before);
    }
}

#[test]
fn a_wait_is_let_go_of_at_once() {
    let src = HEAD.to_string()
        + r#"
workflow main() -> Text {
  access { run: [owner] decide: [owner] }
  wait 1h
  return "woke"
}
"#;
    let p = accepted(&src);
    let j = scratch("wait.jsonl");
    let began = std::time::Instant::now();
    let outcome = std::thread::scope(|sc| {
        let (p, j) = (&p, &j);
        let run = sc.spawn(move || {
            Engine::new(p, stage(None))
                .journal(j)
                .run(None, &json!({}), &json!({}), "owner")
                .unwrap()
                .outcome
        });
        // From outside its player, as another process would.
        loop {
            std::thread::sleep(std::time::Duration::from_millis(50));
            if kinds(j).iter().any(|k| k == "wait.started") {
                break;
            }
            assert!(began.elapsed().as_secs() < 10, "the wait never began");
        }
        let s = leash::cancel(p, j, "owner", "not worth the hour").unwrap();
        assert_eq!(s["cancelling"], true);
        run.join().unwrap()
    });
    assert!(matches!(outcome, Outcome::Cancelled(_)), "{outcome:?}");
    assert!(began.elapsed().as_secs() < 10, "took {:?}", began.elapsed());
    assert!(!kinds(&j).iter().any(|k| k == "wait.done"));
    assert_eq!(leash::status(&j).unwrap()["state"], "cancelled");
}

#[test]
fn a_test_block_stops_a_run_that_waits() {
    plays(
        &(HEAD.to_string()
            + WAITS
            + r#"
test "stopped while it waits for a yes" {
  run main() as owner
  task first returns "draft"
  cancel as member "the customer left"
  expect cancelled
  expect event run.cancelled
  expect event workflow.cancelled
  expect event notify.sent
}
test "answered, it goes on and is never stopped" {
  run main() as owner
  task first returns "draft"
  task second returns "sent"
  answer ok with approve
  expect done
}
"#),
    );
    // A `cancel` the run never got to is a test that says nothing.
    let p = accepted(
        &(HEAD.to_string()
            + TWO_TASKS
            + r#"
test "never waits" {
  run main() as owner
  task first returns "a"
  task second returns "b"
  cancel as owner
  expect done
}
"#),
    );
    let r = &p.test()[0];
    assert!(
        r.failures
            .iter()
            .any(|f| f.contains("`cancel as owner` was never reached")),
        "{:?}",
        r.failures
    );
}

#[test]
fn what_the_compiler_says_of_stopping() {
    let wf = |hooks: &str, test: &str| {
        format!(
            "{HEAD}\nworkflow main() -> Text {{\n  agent: a\n  access {{ run: [owner] decide: [owner] }}\n  on fail {{ retry 0 then notify owner \"x\" then abort }}\n{hooks}\n  task t -> out: Text {{ goal: \"g\" tools: [] ensure out.len > 0 }}\n  ask owner -> ok: Approval {{ label: \"ok?\" }}\n  ensure out.exists\n  return out\n}}\n{test}"
        )
    };
    refused(
        &wf("  on cancel { retry 1 }", ""),
        "a `on cancel` hook may only `log`, `notify` and `call`",
    );
    refused(
        &wf("  on cancel { call missing }", ""),
        "handler is not declared",
    );
    refused(
        &wf("  on event run.cancelled { log x }", ""),
        "`on event run.cancelled` would never fire: use `on cancel`",
    );
    refused(
        &wf("  on event workflow.cancelled { log x }", ""),
        "use `on cancel`",
    );
    refused(
        &wf(
            "",
            "test \"t\" {\n  run main() as owner\n  task t returns \"x\"\n  cancel as nobody\n  expect cancelled\n}\n",
        ),
        "role `nobody` is not declared",
    );
    refused(
        &wf(
            "",
            "test \"t\" {\n  run main() as owner\n  task t returns \"x\"\n  cancel as guest\n  expect cancelled\n}\n",
        ),
        "role `guest` may not stop `main`",
    );
    accepted(&wf(
        "  on cancel { log stopped  notify owner \"stopped\"  call on_stop }",
        "",
    ));
}

// ------------------------------------------------------------ over the wire

use leash::live::LiveHost;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

/// What the other side serves: runs that wait an hour, ask their caller,
/// ask their own people, or begin a run of their own.
const FAR: &str = r#"
use roles { owner, visitor, guest }

workflow sleeps(goal: Text = "rest") -> Text {
  expose "/sleeps" as visitor { open: yes  wait: 1s  origins: ["https://app.example.com"] }
  access { run: [owner, visitor]  decide: [owner] }
  on cancel { log sleeps_stopped }
  say "resting on {goal.len} letters"
  wait 1h
  return "rested"
}

workflow asks(goal: Text = "anything") -> Text {
  expose "/asks" as visitor { open: yes  wait: 1s }
  access { run: [owner, visitor]  decide: [owner] }
  on cancel { log asks_stopped }
  ask visitor -> sure: Approval { label: "Are you sure?" }
  ensure sure.exists
  return "sure"
}

workflow echo(word: Text = "x") -> Text {
  expose "/echo" as visitor { open: yes }
  access { run: [owner, visitor]  decide: [owner] }
  let out = "echo {word}"
  ensure out.exists
  return out
}

workflow parent() -> Text {
  access { run: [owner]  decide: [owner] }
  spawn sleeps("child") -> child
  wait 1h
  ensure child.exists
  return child
}
"#;

fn far_runs() -> String {
    static DIR: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("leash-cancel-far-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.to_string_lossy().to_string()
    })
    .clone()
}

fn far() -> String {
    static URL: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    URL.get_or_init(|| {
        std::env::remove_var("LEASH_TOKEN");
        let port = support_port::free_port();
        let runs = far_runs();
        let program = accepted(FAR);
        std::thread::spawn(move || {
            leash::serve::serve(program, &runs, &format!("127.0.0.1:{port}")).unwrap();
        });
        for _ in 0..200 {
            if TcpStream::connect(("127.0.0.1", port)).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        format!("http://127.0.0.1:{port}")
    })
    .clone()
}

fn call(
    method: &str,
    url: &str,
    headers: &[(&str, &str)],
    body: Option<Value>,
) -> (u16, Value, String) {
    let mut req = ureq::request(method, url).timeout(Duration::from_secs(20));
    for (k, v) in headers {
        req = req.set(k, v);
    }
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
    let heads: String = resp
        .headers_names()
        .iter()
        .map(|h| format!("{h}: {}\n", resp.header(h).unwrap_or("")))
        .collect();
    let text = resp.into_string().unwrap_or_default();
    (
        status,
        serde_json::from_str(&text).unwrap_or(Value::String(text)),
        heads,
    )
}

/// The run as its caller sees it, once it is no longer what it was.
fn until(url: &str, state: &str) -> Value {
    let began = std::time::Instant::now();
    loop {
        let (_, v, _) = call("GET", url, &[], None);
        if v["state"] == state {
            return v;
        }
        assert!(began.elapsed().as_secs() < 15, "never {state}: {v}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn far_journal(id: &str) -> String {
    format!("{}/{id}.jsonl", far_runs())
}

/// The runs of the other side that are of this workflow, with their status.
fn far_runs_of(workflow: &str) -> Vec<Value> {
    let mut out = vec![];
    for entry in std::fs::read_dir(far_runs()).unwrap().flatten() {
        let p = entry.path();
        if p.extension().is_none_or(|x| x != "jsonl") {
            continue;
        }
        if let Ok(s) = leash::status(&p.to_string_lossy()) {
            if s["workflow"] == workflow {
                out.push(s);
            }
        }
    }
    out
}

#[test]
fn a_caller_stops_the_run_it_began() {
    let base = far();
    // The card and the OpenAPI document say how.
    let (_, card, _) = call("GET", &format!("{base}/asks"), &[], None);
    assert_eq!(
        card["calls"]["cancel"],
        json!({"method": "POST", "path": "/asks/runs/{id}/cancel"})
    );
    let (_, doc, _) = call("GET", &format!("{base}/asks/openapi.json"), &[], None);
    assert!(doc["paths"]["/asks/runs/{id}/cancel"]["post"].is_object());
    assert!(doc["paths"]["/asks/runs/{id}"]["delete"].is_object());
    let states = &doc["components"]["schemas"]["Run"]["properties"]["state"]["enum"];
    assert!(
        states.as_array().unwrap().contains(&json!("cancelled")),
        "{states}"
    );

    // A run that asks its caller, stopped by its caller.
    let (code, run, _) = call(
        "POST",
        &format!("{base}/asks?wait=5"),
        &[("idempotency-key", "one")],
        Some(json!({"inputs": {}})),
    );
    assert_eq!(code, 201, "{run}");
    assert_eq!(run["state"], "waiting");
    let id = run["id"].as_str().unwrap().to_string();
    let at = format!("{base}/asks/runs/{id}");
    let (code, v, _) = call(
        "POST",
        &format!("{at}/cancel"),
        &[],
        Some(json!({"reason": "changed my mind"})),
    );
    assert_eq!(code, 200, "{v}");
    assert_eq!(v["state"], "cancelled");
    assert_eq!(
        v["cancelled"],
        json!({"by": "visitor", "reason": "changed my mind"})
    );
    assert_eq!(v["asks"], json!([]));
    assert!(v["cancelling"].is_null());
    // It stays so, for whoever looks, follows, answers or asks again.
    let (_, v, _) = call("GET", &at, &[], None);
    assert_eq!(v["state"], "cancelled");
    let (code, feed, _) = call("GET", &format!("{at}/events"), &[], None);
    assert_eq!(code, 200);
    let feed = feed.as_str().unwrap_or("").to_string();
    assert!(
        feed.trim_end()
            .lines()
            .rev()
            .nth(1)
            .unwrap()
            .starts_with("event: cancelled"),
        "{feed}"
    );
    assert!(feed.contains(r#""reason":"changed my mind""#), "{feed}");
    let (code, v, _) = call(
        "POST",
        &format!("{at}/answers"),
        &[],
        Some(json!({"ask": "1.1", "answer": "approve"})),
    );
    assert_eq!(code, 400, "{v}");
    let (code, v, _) = call(
        "POST",
        &format!("{at}/cancel"),
        &[],
        Some(json!({"reason": "again"})),
    );
    assert_eq!(code, 200);
    assert_eq!(v["cancelled"]["reason"], "changed my mind");
    let (code, v, _) = call("DELETE", &at, &[], None);
    assert_eq!(code, 200);
    assert_eq!(v["state"], "cancelled");
    // Asked again under the same key, it is that run, as it ended.
    let (code, again, _) = call(
        "POST",
        &format!("{base}/asks"),
        &[("idempotency-key", "one")],
        Some(json!({"inputs": {}})),
    );
    assert_eq!(code, 200);
    assert_eq!(again["id"], id.as_str());
    assert_eq!(again["state"], "cancelled");
    // Its workflow was wound up, once.
    let wound: Vec<String> = logs(&far_journal(&id));
    assert_eq!(wound, ["asks_stopped"]);

    // A run in the middle of something (a wait of an hour), stopped with
    // the other verb. It may take a moment: the answer says which.
    let (code, run, _) = call(
        "POST",
        &format!("{base}/sleeps"),
        &[],
        Some(json!({"inputs": {"goal": "abc"}})),
    );
    assert_eq!(code, 201, "{run}");
    let id = run["id"].as_str().unwrap().to_string();
    let at = format!("{base}/sleeps/runs/{id}");
    let began = std::time::Instant::now();
    loop {
        if kinds(&far_journal(&id)).iter().any(|k| k == "wait.started") {
            break;
        }
        assert!(began.elapsed().as_secs() < 10);
        std::thread::sleep(Duration::from_millis(20));
    }
    let (code, v, _) = call("DELETE", &format!("{at}?wait=5"), &[], None);
    assert!(code == 200 || code == 202, "{code} {v}");
    if code == 202 {
        assert_eq!(v["cancelling"], true, "{v}");
    }
    let v = until(&at, "cancelled");
    assert_eq!(v["cancelled"]["by"], "visitor");
    assert_eq!(v["said"], json!(["resting on 3 letters"]));
    assert_eq!(logs(&far_journal(&id)), ["sleeps_stopped"]);
    assert!(!kinds(&far_journal(&id)).iter().any(|k| k == "wait.done"));

    // One that ended is not stopped: the caller is told, and shown the run.
    let (_, run, _) = call(
        "POST",
        &format!("{base}/echo?wait=5"),
        &[],
        Some(json!({"inputs": {}})),
    );
    assert_eq!(run["state"], "done", "{run}");
    let at = format!("{base}/echo/runs/{}", run["id"].as_str().unwrap());
    let (code, v, _) = call("POST", &format!("{at}/cancel"), &[], None);
    assert_eq!(code, 409, "{v}");
    assert_eq!(v["error"], "the run has already ended: done");
    assert_eq!(v["run"]["result"], "echo x");
    // No such run, a run of another endpoint, a verb that is not one.
    let (code, _, _) = call("POST", &format!("{base}/echo/runs/nope/cancel"), &[], None);
    assert_eq!(code, 404);
    let (code, _, _) = call("POST", &format!("{base}/echo/runs/{id}/cancel"), &[], None);
    assert_eq!(code, 404);
    let (code, _, _) = call("PUT", &format!("{at}/cancel"), &[], Some(json!({})));
    assert_eq!(code, 405);
    // A page asks first whether it may use the verb.
    let (code, _, heads) = call(
        "OPTIONS",
        &format!("{base}/sleeps/runs/{id}"),
        &[
            ("origin", "https://app.example.com"),
            ("access-control-request-method", "DELETE"),
        ],
        None,
    );
    assert_eq!(code, 204);
    assert!(heads.to_lowercase().contains("delete"), "{heads}");
}

#[test]
fn the_owner_stops_a_run_and_the_runs_it_began() {
    let base = far();
    let (code, run, _) = call(
        "POST",
        &format!("{base}/runs"),
        &[],
        Some(json!({"workflow": "parent", "as": "owner"})),
    );
    assert_eq!(code, 201, "{run}");
    let id = run["id"].as_str().unwrap().to_string();
    // Until it has begun its child and waits.
    let began = std::time::Instant::now();
    let child = loop {
        let evs = events(&far_journal(&id));
        let child = evs
            .iter()
            .find(|e| e["kind"] == "run.spawned")
            .and_then(|e| e["data"]["child"].as_str().map(String::from));
        if let (Some(c), true) = (child, evs.iter().any(|e| e["kind"] == "wait.started")) {
            if kinds(&far_journal(&c)).iter().any(|k| k == "wait.started") {
                break c;
            }
        }
        assert!(began.elapsed().as_secs() < 10, "{evs:?}");
        std::thread::sleep(Duration::from_millis(20));
    };
    // Not for anyone: whoever began it, runs it or decides in it.
    let (code, v, _) = call(
        "POST",
        &format!("{base}/runs/{id}/cancel"),
        &[],
        Some(json!({"as": "guest"})),
    );
    assert_eq!(code, 403, "{v}");
    assert!(
        v["error"]
            .as_str()
            .unwrap()
            .contains("role `guest` may not stop `parent`"),
        "{v}"
    );
    let (code, _, _) = call(
        "POST",
        &format!("{base}/runs/nope/cancel"),
        &[],
        Some(json!({"as": "owner"})),
    );
    assert_eq!(code, 404);
    // With the runs it began, when asked.
    let (code, v, _) = call(
        "POST",
        &format!("{base}/runs/{id}/cancel"),
        &[],
        Some(json!({"as": "owner", "reason": "wrong customer", "spawned": true})),
    );
    assert!(code == 200 || code == 202, "{code} {v}");
    assert_eq!(v["spawned"], json!([child]));
    for run in [&id, &child] {
        let s = until_status(run, "cancelled");
        assert_eq!(
            s["cancelled"],
            json!({"by": "owner", "reason": "wrong customer"})
        );
        assert_eq!(s["cancelling"], false);
    }
    assert_eq!(logs(&far_journal(&child)), ["sleeps_stopped"]);
    // Listed as what they are.
    let (_, list, _) = call(
        "GET",
        &format!("{base}/runs?state=cancelled&as=owner"),
        &[],
        None,
    );
    let ids: Vec<&str> = list["runs"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|r| r["id"].as_str())
        .collect();
    assert!(
        ids.contains(&id.as_str()) && ids.contains(&child.as_str()),
        "{list}"
    );
    // The owner's feed of the run ends with it.
    let (_, feed, _) = call(
        "GET",
        &format!("{base}/runs/{id}/events?as=owner"),
        &[],
        None,
    );
    assert!(
        feed.as_str().unwrap_or("").contains("run.cancelled"),
        "{feed}"
    );

    // The other verb, with who and why in the address. Its child goes on:
    // a spawned run is a run of its own unless asked for.
    let (_, run, _) = call(
        "POST",
        &format!("{base}/runs"),
        &[],
        Some(json!({"workflow": "parent", "as": "owner"})),
    );
    let id = run["id"].as_str().unwrap().to_string();
    let began = std::time::Instant::now();
    let child = loop {
        let child = events(&far_journal(&id))
            .iter()
            .find(|e| e["kind"] == "run.spawned")
            .and_then(|e| e["data"]["child"].as_str().map(String::from));
        if let Some(c) = child {
            if std::path::Path::new(&far_journal(&c)).exists()
                && kinds(&far_journal(&c)).iter().any(|k| k == "wait.started")
            {
                break c;
            }
        }
        assert!(began.elapsed().as_secs() < 10);
        std::thread::sleep(Duration::from_millis(20));
    };
    let (code, v, _) = call(
        "DELETE",
        &format!("{base}/runs/{id}?as=owner&reason=too%20slow+today"),
        &[],
        None,
    );
    assert!(code == 200 || code == 202, "{code} {v}");
    let s = until_status(&id, "cancelled");
    assert_eq!(s["cancelled"]["reason"], "too slow today");
    // (Asleep in its `wait`, it holds no place of the server's.)
    assert_eq!(
        leash::status(&far_journal(&child)).unwrap()["state"],
        "waiting"
    );
    // Tidied: it would otherwise wait its hour.
    let (code, _, _) = call(
        "DELETE",
        &format!("{base}/runs/{child}?as=owner"),
        &[],
        None,
    );
    assert!(code == 200 || code == 202);
    until_status(&child, "cancelled");
}

fn until_status(id: &str, state: &str) -> Value {
    let began = std::time::Instant::now();
    loop {
        let s = leash::status(&far_journal(id)).unwrap();
        if s["state"] == state {
            return s;
        }
        assert!(began.elapsed().as_secs() < 15, "never {state}: {s}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

struct Socket(TcpStream);

impl Socket {
    fn open(base: &str, path: &str) -> Socket {
        let addr = base.trim_start_matches("http://");
        let mut s = TcpStream::connect(addr).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        write!(
            s,
            "GET {path} HTTP/1.1\r\nHost: {addr}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n"
        )
        .unwrap();
        let mut head = vec![];
        let mut byte = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            if s.read(&mut byte).unwrap() == 0 {
                break;
            }
            head.push(byte[0]);
        }
        assert!(String::from_utf8_lossy(&head).starts_with("HTTP/1.1 101"));
        Socket(s)
    }

    fn send(&mut self, v: Value) {
        let data = v.to_string().into_bytes();
        let mask = [3u8, 5, 7, 11];
        let mut frame = vec![0x81, 0x80 | data.len() as u8];
        assert!(data.len() < 126);
        frame.extend_from_slice(&mask);
        frame.extend(data.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
        self.0.write_all(&frame).unwrap();
    }

    fn recv(&mut self) -> Value {
        loop {
            let mut head = [0u8; 2];
            self.0.read_exact(&mut head).unwrap();
            let len = match head[1] & 0x7f {
                126 => {
                    let mut n = [0u8; 2];
                    self.0.read_exact(&mut n).unwrap();
                    u16::from_be_bytes(n) as usize
                }
                n => n as usize,
            };
            let mut payload = vec![0u8; len];
            self.0.read_exact(&mut payload).unwrap();
            if head[0] & 0x0f == 0x1 {
                return serde_json::from_slice(&payload).unwrap();
            }
        }
    }

    /// The next message of this kind; what comes before it is let by.
    fn next(&mut self, kind: &str) -> Value {
        for _ in 0..50 {
            let m = self.recv();
            if m["type"] == kind {
                return m;
            }
            assert_ne!(m["type"], "error", "{m}");
        }
        panic!("no `{kind}` came");
    }
}

#[test]
fn a_run_is_stopped_over_the_socket() {
    let base = far();
    let mut s = Socket::open(&base, "/asks/socket");
    s.send(json!({"type": "start", "inputs": {}}));
    let run = s.next("started")["run"].as_str().unwrap().to_string();
    s.next("ask");
    s.send(json!({"type": "cancel", "run": run, "reason": "the tab was closed"}));
    assert_eq!(s.next("cancelling")["run"], run.as_str());
    let end = s.next("cancelled");
    assert_eq!(end["run"], run.as_str());
    assert_eq!(end["by"], "visitor");
    assert_eq!(end["reason"], "the tab was closed");
    // A run this line did not follow is followed from where it was told.
    let (_, other, _) = call(
        "POST",
        &format!("{base}/asks?wait=5"),
        &[],
        Some(json!({"inputs": {}})),
    );
    let other = other["id"].as_str().unwrap().to_string();
    s.send(json!({"type": "cancel", "run": other}));
    s.next("cancelling");
    assert_eq!(s.next("cancelled")["run"], other.as_str());
    // One that is not there, and one that has ended.
    s.send(json!({"type": "cancel", "run": "nope"}));
    let m = s.recv();
    assert_eq!(m["type"], "error");
    assert_eq!(m["message"], "no such run");
}

/// A program that hands a task to the other side.
fn hands_over(base: &str, path: &str, timeout: &str) -> String {
    format!(
        r#"
agent far {{
  provider: remote
  url:      "{base}{path}"
  timeout:  {timeout}
  on fail {{ retry 0  notify owner "the other side gave nothing"  abort }}
}}
use roles {{ owner }}
main(topic: Text = "lamps") {{
  access {{ decide: [owner] }}
  on cancel {{ log near_stopped }}
  task hand -> heard: Text {{
    by: far
    goal: "{{topic}}"
    ensure heard.exists
  }}
  ensure heard.exists
  return heard
}}"#
    )
}

#[test]
fn a_task_handed_over_lets_go_of_the_run_it_began() {
    let base = far();
    let reason_of = |workflow: &str, has: &str| -> Option<Value> {
        far_runs_of(workflow).into_iter().find(|s| {
            s["cancelled"]["reason"]
                .as_str()
                .is_some_and(|r| r.contains(has))
        })
    };

    // It waits two seconds and no more: the run there is told to stop,
    // not left to wait its hour for nobody.
    let p = accepted(&hands_over(&base, "/sleeps", "2s"));
    let j = scratch("timeout.jsonl");
    let out = Engine::live(&p)
        .journal(&j)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap()
        .outcome;
    assert!(matches!(&out, Outcome::Failed(_)), "{out:?}");
    let why = events(&j)
        .iter()
        .filter(|e| e["kind"] == "task.attempt_failed")
        .map(|e| e["data"]["reason"].as_str().unwrap_or("").to_string())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(why.contains("after 2s: it was told to stop"), "{why}");
    let began = std::time::Instant::now();
    let there = loop {
        if let Some(s) = reason_of("sleeps", "waited 2s for it and stopped waiting") {
            break s;
        }
        assert!(
            began.elapsed().as_secs() < 10,
            "{:?}",
            far_runs_of("sleeps")
        );
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(there["cancelled"]["by"], "visitor");

    // It asks its caller, and its caller is a task: told to stop as well.
    let p = accepted(&hands_over(&base, "/asks", "20s"));
    let j = scratch("asking.jsonl");
    let out = Engine::live(&p)
        .journal(&j)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap()
        .outcome;
    assert!(matches!(&out, Outcome::Failed(_)), "{out:?}");
    let began = std::time::Instant::now();
    while reason_of("asks", "which cannot answer").is_none() {
        assert!(began.elapsed().as_secs() < 10, "{:?}", far_runs_of("asks"));
        std::thread::sleep(Duration::from_millis(50));
    }

    // This side is told to stop while it waits for the other: both stop.
    let p = accepted(&hands_over(&base, "/sleeps", "5m").replace("lamps", "a topic of its own"));
    let j = scratch("both.jsonl");
    let stopper = Stopper::new();
    let began = std::time::Instant::now();
    let out = std::thread::scope(|sc| {
        let (p, j, stopper) = (&p, &j, &stopper);
        let run = sc.spawn(move || {
            Engine::live(p)
                .journal(j)
                .stopper(stopper)
                .run(None, &json!({}), &json!({}), "owner")
                .unwrap()
                .outcome
        });
        // Until the other side has the run and rests on it.
        loop {
            let resting = far_runs_of("sleeps")
                .iter()
                .any(|s| s["state"] == "waiting" && s["cancelling"] == false);
            if resting {
                break;
            }
            assert!(began.elapsed().as_secs() < 10);
            std::thread::sleep(Duration::from_millis(50));
        }
        std::thread::sleep(Duration::from_millis(200));
        stopper.stop("owner", "the customer hung up");
        run.join().unwrap()
    });
    match &out {
        Outcome::Cancelled(who) => {
            assert_eq!(who.told(), "cancelled by owner: the customer hung up")
        }
        other => panic!("{other:?}"),
    }
    assert!(began.elapsed().as_secs() < 20, "{:?}", began.elapsed());
    // Not a failure of the agent: nothing tried again, nobody told of one.
    let all = kinds(&j);
    assert!(
        !all.iter()
            .any(|k| k == "task.attempt_failed" || k == "notify.sent"),
        "{all:?}"
    );
    assert_eq!(logs(&j), ["near_stopped"]);
    let began = std::time::Instant::now();
    while reason_of(
        "sleeps",
        "the run that asked for it was cancelled by owner: the customer hung up",
    )
    .is_none()
    {
        assert!(
            began.elapsed().as_secs() < 10,
            "{:?}",
            far_runs_of("sleeps")
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = LiveHost::new(&p.file);
}

// ------------------------------------------------------- from the command line

fn leash(args: &[&str]) -> (i32, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(args)
        .env_remove("LEASH_TOKEN")
        .output()
        .unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr),
    )
}

#[test]
fn a_run_is_stopped_from_the_command_line() {
    let dir = std::env::temp_dir().join(format!("leash-cancel-cli-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("asks")).unwrap();
    std::fs::create_dir_all(dir.join("waits")).unwrap();
    let at = |p: &str| dir.join(p).to_string_lossy().to_string();

    // A run that waits on a person, and the run it began on its own.
    std::fs::write(
        at("asks/p.leash"),
        r#"use roles { owner, guest }

workflow child(goal: Text = "rest") -> Text {
  access { run: [owner]  decide: [owner] }
  on cancel { log child_stopped }
  ask owner -> sure: Approval { label: "Are you sure?" }
  ensure sure.exists
  return "sure"
}

main() {
  access { run: [owner]  decide: [owner] }
  on cancel { log main_stopped }
  spawn child("x") -> c
  ask owner -> ok: Approval { label: "Go on?" }
  ensure ok.exists
  return c
}
"#,
    )
    .unwrap();
    let (p, j) = (at("asks/p.leash"), at("asks/r.jsonl"));
    let (code, out) = leash(&["run", &p, "--journal", &j, "--as", "owner"]);
    assert_eq!(code, 2, "{out}");
    let child = events(&j)
        .iter()
        .find(|e| e["kind"] == "run.spawned")
        .map(|e| {
            at(&format!(
                "asks/{}.jsonl",
                e["data"]["child"].as_str().unwrap()
            ))
        })
        .unwrap();
    let began = std::time::Instant::now();
    while !std::path::Path::new(&child).exists()
        || !kinds(&child).iter().any(|k| k == "ask.waiting")
    {
        assert!(began.elapsed().as_secs() < 10);
        std::thread::sleep(Duration::from_millis(20));
    }
    let (code, out) = leash(&["cancel", &p, &j, "--as", "guest"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("role `guest` may not stop `main`"), "{out}");
    let (code, out) = leash(&["cancel", &p, &j]);
    assert_eq!(code, 1, "{out}");
    let (code, out) = leash(&[
        "cancel",
        &p,
        &j,
        "--as",
        "owner",
        "--reason",
        "no longer needed",
        "--spawned",
        "yes",
    ]);
    assert_eq!(code, 0, "{out}");
    assert_eq!(out.matches("cancelled: ").count(), 2, "{out}");
    assert_eq!(logs(&j), ["main_stopped"]);
    assert_eq!(logs(&child), ["child_stopped"]);
    let (_, out) = leash(&["status", &j]);
    assert!(out.contains("run: cancelled"), "{out}");
    assert!(
        out.contains("stopped by: owner (no longer needed)"),
        "{out}"
    );
    assert!(!out.contains("waiting"), "{out}");
    // Told twice is told once; played again, it is what it was.
    let before = events(&j).len();
    assert_eq!(leash(&["cancel", &p, &j, "--as", "owner"]).0, 0);
    let (code, out) = leash(&["run", &p, "--journal", &j, "--as", "owner"]);
    assert_eq!(code, 3, "{out}");
    assert!(
        out.contains("cancelled by owner: no longer needed"),
        "{out}"
    );
    assert_eq!(events(&j).len(), before);
    let (code, out) = leash(&["answer", &j, "1.2", "approve", "--as", "owner"]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("cancelled by owner: no longer needed"),
        "{out}"
    );

    // A run another process is playing: it is that process that stops.
    std::fs::write(
        at("waits/w.leash"),
        r#"use roles { owner }
main() {
  access { run: [owner]  decide: [owner] }
  on cancel { log main_stopped }
  wait 1h
  let x = "woke"
  ensure x.exists
  return x
}
"#,
    )
    .unwrap();
    let (p, j) = (at("waits/w.leash"), at("waits/w.jsonl"));
    let player = std::process::Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(["run", &p, "--journal", &j, "--as", "owner"])
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let began = std::time::Instant::now();
    while !std::path::Path::new(&j).exists() || !kinds(&j).iter().any(|k| k == "wait.started") {
        assert!(began.elapsed().as_secs() < 10);
        std::thread::sleep(Duration::from_millis(20));
    }
    let (code, out) = leash(&["cancel", &p, &j, "--as", "owner", "--reason", "enough"]);
    assert_eq!(code, 0, "{out}");
    let done = player.wait_with_output().unwrap();
    assert_eq!(done.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&done.stdout).contains("cancelled by owner: enough"));
    assert!(began.elapsed().as_secs() < 10);
    assert_eq!(logs(&j), ["main_stopped"]);
    assert!(!std::path::Path::new(&format!("{j}.stop")).exists());
    // One that ended is not stopped.
    let (code, out) = leash(&["cancel", &p, &j, "--as", "owner"]);
    assert_eq!(code, 0, "{out}");
}

/// Wherever a workflow under way stands: in a round of a `repeat`, in the
/// look of a `follow`, in a way of a `race`, or called by an agent.
#[test]
fn a_workflow_under_way_is_wound_up_wherever_it_stands() {
    let p = Program::parse(UNDER_WAY).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let reports = p.test();
    assert_eq!(reports.len(), 5);
    for r in reports {
        assert!(r.failures.is_empty(), "{}: {:?}", r.name, r.failures);
    }
}

const UNDER_WAY: &str = r#"
use roles { owner }
agent clerk { provider: anthropic  model: "claude-haiku-5-5" }
api s { url: "https://s.example"  tool look() -> Text get "/x" "Looks." }

/// Books a hotel in a city.
workflow booked(city: Text) -> Text {
  agent: clerk
  access { run: [owner]  decide: [owner] }
  say "Booked {city}"
  undo { say "Let go of {city}" }
  on cancel { notify owner "stopped in {city}" }
  ask owner -> ok: Text { label: "Go on?" }
  return ok
}
workflow in_second_round() -> Text {
  access { run: [owner]  decide: [owner] }
  last = repeat up to 5 until round == 4 {
    if round == 2 { run booked(city: "Lyon") -> ok }
    yield "x"
  }
  return last
}
workflow nested() -> Text {
  access { run: [owner]  decide: [owner] }
  last = repeat up to 3 until round == 3 {
    all = for c in ["a", "b"] {
      in_it = repeat up to 2 until round == 2 { run booked(city: c) -> ok  yield ok }
      yield in_it
    }
    yield all.join(" ")
  }
  return last
}
workflow as_a_tool() -> Text {
  agent: clerk
  access { run: [owner]  decide: [owner] }
  task plan -> answer: Text { goal: "Book Porto."  tools: [booked]  ensure answer.exists }
  return answer
}
workflow raced() -> Text {
  access { run: [owner]  decide: [owner] }
  got = race { run booked(city: "Oslo") -> ok  yield ok } or { wait 3d  yield "late" }
  return got
}
workflow followed() -> Text {
  access { run: [owner]  decide: [owner] }
  follow look() -> seen: Text every 1m for 1d until seen == "z" {
    run booked(city: "Bern") -> ok
  }
  return seen
}
test "second round" { run in_second_round() as owner cancel as owner expect cancelled expect said "Let go of Lyon" expect notified owner "stopped in Lyon" 1 time }
test "nested" { run nested() as owner cancel as owner expect cancelled expect said "Let go of a" expect !said "Booked b" }
test "as a tool" { run as_a_tool() as owner task plan calls booked(city: "Porto") then returns "ok" cancel as owner expect cancelled expect said "Let go of Porto" expect notified owner "stopped in Porto" 1 time }
test "raced" { run raced() as owner cancel as owner expect cancelled expect said "Let go of Oslo" expect notified owner "stopped in Oslo" 1 time }
test "followed" { run followed() as owner tool look returns "x" cancel as owner expect cancelled expect said "Let go of Bern" expect notified owner "stopped in Bern" 1 time }
"#;
