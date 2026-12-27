//! Waiting runs move to a new version by themselves when the compiler proves
//! it safe and the policy says so (`migrate waiting runs auto`); the others
//! stay, with the reason; a deployment says `version_deployed` once.

mod support_port;

use leash::deploy::{self, Mode, Options, State};
use leash::host::{open_spec, Call, Host, ToolSpec, Turn, TurnRequest};
use leash::{Engine, Outcome, Program, Value};
use serde_json::json;
use std::io::Read;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Default)]
struct Rec {
    turns: Arc<Mutex<usize>>,
}

impl Host for Rec {
    fn turn(&mut self, _: &TurnRequest) -> Result<Turn, String> {
        *self.turns.lock().unwrap() += 1;
        Err("no model in this test".into())
    }
    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        open_spec(full)
    }
    fn tool(&mut self, _: &str, _: &Value) -> Result<Value, String> {
        Err("no tool in this test".into())
    }
    fn judge(&mut self, _: &leash::ast::AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        Some(true)
    }
    fn handler(&mut self, _: &Call) -> Result<(), String> {
        Ok(())
    }
}

struct Place {
    prog: std::path::PathBuf,
    runs: std::path::PathBuf,
}

fn place(name: &str) -> Place {
    let dir = std::env::temp_dir().join(format!("leash-deploy-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("prog")).unwrap();
    std::fs::create_dir_all(dir.join("runs")).unwrap();
    Place {
        prog: dir.join("prog"),
        runs: dir.join("runs"),
    }
}

impl Place {
    fn write(&self, src: &str) {
        std::fs::write(self.prog.join("main.leash"), src).unwrap();
    }
    fn load(&self) -> Program {
        Program::load(&self.prog.to_string_lossy())
            .unwrap_or_else(|e| panic!("refused:\n{}", e.join("\n")))
    }
    fn journal(&self, id: &str) -> String {
        self.runs
            .join(format!("{id}.jsonl"))
            .to_string_lossy()
            .to_string()
    }
}

/// Two questions in a row, then an answer: a run parked at the second has
/// played the first.
fn src(policy: &str, first: &str, second: &str, ret: &str, extra: &str) -> String {
    format!(
        r#"
use roles {{ owner }}
{policy}
workflow main() -> Text {{
  access {{ run: [owner] decide: [owner] }}
  ask owner -> a: Approval {{ label: "{first}" }}
  ask owner -> b: Approval {{ label: "{second}" }}
  return "{ret}"
}}
{extra}
"#
    )
}

const AUTO: &str = "policy { migrate waiting runs auto }";

fn v1(policy: &str) -> String {
    src(policy, "first?", "second?", "ONE", "")
}

fn play(p: &Program, j: &str) -> Outcome {
    Engine::new(p, Rec::default())
        .journal(j)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap_or_else(|e| panic!("{e}"))
        .outcome
}

/// A run parked at its second question, on `p`.
fn parked(p: &Program, at: &Place, id: &str) -> String {
    let j = at.journal(id);
    assert!(matches!(play(p, &j), Outcome::Waiting));
    leash::answer(&j, "1.1", "approve", None, "owner").unwrap();
    assert!(matches!(play(p, &j), Outcome::Waiting));
    j
}

fn events(j: &str) -> Vec<Value> {
    std::fs::read_to_string(j)
        .unwrap()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

fn plan_of(j: &str) -> String {
    leash::versions::plan_of(&std::fs::read_to_string(j).unwrap()).unwrap()
}

fn auto_opts() -> Options {
    Options {
        auto: true,
        by: "auto".into(),
        ..Options::default()
    }
}

fn kept(at: &Place) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(at.runs.join(".versions"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    v.sort();
    v
}

#[test]
fn a_run_whose_played_steps_are_unchanged_moves_by_itself_and_is_audited_on_the_new_version() {
    let at = place("moves");
    at.write(&v1(AUTO));
    let p1 = at.load();
    let j = parked(&p1, &at, "r1");

    // Only what has not been reached yet changed: the second question's text
    // and what comes after.
    at.write(&src(AUTO, "first?", "second, reworded?", "TWO", ""));
    let p2 = at.load();
    let out = deploy::deploy(&p2, &at.runs, "", &auto_opts()).unwrap();
    assert_eq!(out.pass.moved.len(), 1, "{:?}", out.pass);
    assert!(out.pass.stayed.is_empty());
    assert_eq!(plan_of(&j), p2.plan);

    // Journaled, with who and the proof, before the run goes on.
    let m = events(&j)
        .into_iter()
        .find(|e| e["kind"] == "run.migrated")
        .unwrap();
    assert_eq!(m["data"]["by"], "auto");
    assert_eq!(m["data"]["policy"], "auto");
    assert_eq!(m["data"]["from"], json!(p1.plan));
    assert_eq!(m["data"]["to"], json!(p2.plan));
    assert_eq!(m["data"]["deployment"], json!(p2.plan));
    assert!(m["data"]["proof"]["played"].as_u64().unwrap() >= 1);
    assert!(m["data"]["proof"]["compared"]
        .to_string()
        .contains("played"));
    assert!(m["data"]["proof"]["waiting"].to_string().contains("1.2"));

    // The new version is kept, so the run can be read on it later.
    assert!(kept(&at).contains(&p2.plan));

    // It finishes on the new version; replay and audit hold.
    leash::answer(&j, "1.2", "approve", None, "owner").unwrap();
    let host = Rec::default();
    let done = Engine::new(&p2, host.clone())
        .journal(&j)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap()
        .outcome;
    assert!(matches!(&done, Outcome::Done(v) if v == "TWO"), "{done:?}");
    assert_eq!(*host.turns.lock().unwrap(), 0);
    let audit = p2.audit(&j).unwrap();
    assert!(
        audit.problems.is_empty() && audit.remaining.is_empty(),
        "{:?}",
        audit.problems
    );
    assert_eq!(audit.done, audit.planned);
    let chain = leash::chain::verify_file(&j, None).unwrap();
    assert!(chain.intact(), "{chain:?}");
}

#[test]
fn a_run_whose_played_step_changed_stays_and_the_reason_is_said() {
    let at = place("stays");
    at.write(&v1(AUTO));
    let p1 = at.load();
    let j = parked(&p1, &at, "r1");
    let before = events(&j).len();

    // The first question was played, and it is another question now.
    at.write(&src(AUTO, "first, but different?", "second?", "TWO", ""));
    let p2 = at.load();
    let out = deploy::deploy(&p2, &at.runs, "", &auto_opts()).unwrap();
    assert!(out.pass.moved.is_empty());
    assert_eq!(out.pass.stayed.len(), 1);
    let State::Stays(why) = &out.pass.stayed[0].state else {
        panic!("it should stay")
    };
    let why = why.join(" | ");
    assert!(why.contains("was played, and has changed since"), "{why}");
    assert_eq!(events(&j).len(), before, "nothing was written to the run");
    assert_eq!(plan_of(&j), p1.plan);
    // The version it finishes on is not removed.
    assert!(kept(&at).contains(&p1.plan));
    // And the signal says so.
    let said = out.announce.unwrap().value;
    assert_eq!(said["moved"], 0);
    assert_eq!(said["stayed"], 1);
    assert!(
        said["reasons"][0].as_str().unwrap().contains("r1"),
        "{said}"
    );
    // It finishes where it was, on version one.
    leash::answer(&j, "1.2", "approve", None, "owner").unwrap();
    assert!(matches!(play(&p1, &j), Outcome::Done(v) if v == "ONE"));
}

#[test]
fn a_move_cut_short_by_a_crash_leaves_the_run_whole_on_one_version() {
    let at = place("crash");
    at.write(&v1(AUTO));
    let p1 = at.load();
    let j = parked(&p1, &at, "r1");
    at.write(&src(AUTO, "first?", "second?", "TWO", ""));
    let p2 = at.load();

    // A crash after the new version is kept and before the line is written.
    leash::versions::keep(&p2, &j).unwrap();
    assert_eq!(plan_of(&j), p1.plan);
    // A crash in the middle of the line: half of it is on the disk.
    let out = deploy::pass(&p2, &at.runs, &auto_opts());
    assert_eq!(out.moved.len(), 1);
    let text = std::fs::read_to_string(&j).unwrap();
    let last = text.trim_end().rfind('\n').unwrap() + 1;
    let half = last + (text.len() - last) / 2;
    std::fs::write(&j, &text.as_bytes()[..half]).unwrap();
    assert_eq!(plan_of(&j), p1.plan, "a half line is not a move");

    // The run is on version one, whole: it can be answered and played there.
    let s = leash::status(&j).unwrap();
    assert_eq!(s["state"], "waiting", "{s}");
    // Looked at again, the move is made, once.
    let out = deploy::pass(&p2, &at.runs, &auto_opts());
    assert_eq!(out.moved.len(), 1, "{out:?}");
    assert_eq!(plan_of(&j), p2.plan);
    let n = events(&j)
        .iter()
        .filter(|e| e["kind"] == "run.migrated")
        .count();
    assert_eq!(n, 1);
    // And a third look finds nothing to do.
    let out = deploy::pass(&p2, &at.runs, &auto_opts());
    assert!(out.moved.is_empty() && out.stayed.is_empty() && out.proposed.is_empty());
    let chain = leash::chain::verify_file(&j, None).unwrap();
    assert!(chain.intact(), "{chain:?}");
}

#[test]
fn a_run_being_played_is_not_moved() {
    let at = place("playing");
    at.write(&v1(AUTO));
    let p1 = at.load();
    let j = parked(&p1, &at, "r1");
    at.write(&src(AUTO, "first?", "second?", "TWO", ""));
    let p2 = at.load();
    // Someone holds the run's mark.
    let held = leash::journal::Journal::play(Some(&j), &p1.plan, false).unwrap();
    let out = deploy::pass(&p2, &at.runs, &auto_opts());
    assert!(out.moved.is_empty());
    let State::Stays(why) = &out.stayed[0].state else {
        panic!()
    };
    assert!(why.join(" ").contains("being played"), "{why:?}");
    drop(held);
    let out = deploy::pass(&p2, &at.runs, &auto_opts());
    assert_eq!(out.moved.len(), 1);
}

#[test]
fn a_dry_run_changes_nothing() {
    let at = place("dry");
    at.write(&v1(AUTO));
    let p1 = at.load();
    let j = parked(&p1, &at, "r1");
    at.write(&src(AUTO, "first?", "second?", "TWO", ""));
    let p2 = at.load();
    let before = std::fs::read(&j).unwrap();
    let versions_before = kept(&at);
    let out = deploy::pass(
        &p2,
        &at.runs,
        &Options {
            dry: true,
            ..auto_opts()
        },
    );
    assert_eq!(out.moved.len(), 1, "it says what it would do");
    assert_eq!(std::fs::read(&j).unwrap(), before);
    assert_eq!(kept(&at), versions_before);
    // The same through the command line, and `plan` writes nothing either.
    let prog = at.prog.to_string_lossy().to_string();
    let runs = at.runs.to_string_lossy().to_string();
    let (code, said) = leash_cmd(&[
        "versions",
        "migrate",
        &prog,
        "--runs",
        &runs,
        "--dry-run",
        "yes",
    ]);
    assert_eq!(code, 0, "{said}");
    assert!(said.contains("would move r1"), "{said}");
    assert_eq!(std::fs::read(&j).unwrap(), before);
    let (code, said) = leash_cmd(&["versions", "plan", &prog, "--runs", &runs, "--check", "yes"]);
    assert_eq!(code, 0, "{said}");
    assert!(said.contains("1 can move, 0 would stay"), "{said}");
    assert_eq!(std::fs::read(&j).unwrap(), before);
    assert!(!at.runs.join(".versions").join("deployments.jsonl").exists());
}

fn leash_cmd(args: &[&str]) -> (i32, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(args)
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.code().unwrap_or(-1), text)
}

#[test]
fn the_policy_never_and_ask_leave_the_decision_to_the_owner() {
    for (word, mode) in [("never", Mode::Never), ("ask", Mode::Ask)] {
        let at = place(word);
        let policy = format!("policy {{ migrate waiting runs {word} }}");
        at.write(&v1(&policy));
        let p1 = at.load();
        let j = parked(&p1, &at, "r1");
        let j2 = parked(&p1, &at, "r2");
        at.write(&src(&policy, "first?", "second?", "TWO", ""));
        let p2 = at.load();
        assert_eq!(deploy::general(&p2.file), mode);
        let out = deploy::deploy(&p2, &at.runs, "", &auto_opts()).unwrap();
        assert!(out.pass.moved.is_empty(), "{word}: nothing moves by itself");
        assert_eq!(out.pass.proposed.len(), 2, "{word}");
        assert_eq!(plan_of(&j), p1.plan);
        assert_eq!(out.announce.as_ref().unwrap().value["proposed"], 2);
        assert_eq!(out.announce.as_ref().unwrap().value["policy"], word);

        // The owner approves one run.
        let one = deploy::pass(
            &p2,
            &at.runs,
            &Options {
                only: Some("r1".into()),
                by: "owner".into(),
                ..Options::default()
            },
        );
        assert_eq!(one.moved.len(), 1);
        assert_eq!(plan_of(&j), p2.plan);
        assert_eq!(plan_of(&j2), p1.plan);
        let m = events(&j)
            .into_iter()
            .find(|e| e["kind"] == "run.migrated")
            .unwrap();
        assert_eq!(m["data"]["by"], "owner");
        assert_eq!(m["data"]["policy"], "approved");
        // And the rest, in bulk, from the command line.
        let prog = at.prog.to_string_lossy().to_string();
        let runs = at.runs.to_string_lossy().to_string();
        let (code, said) = leash_cmd(&["versions", "migrate", &prog, "--runs", &runs]);
        assert_eq!(code, 0, "{said}");
        assert!(said.contains("waits for the owner"), "{said}");
        assert_eq!(plan_of(&j2), p1.plan);
        let (code, said) = leash_cmd(&[
            "versions",
            "migrate",
            &prog,
            "--runs",
            &runs,
            "--approve",
            "yes",
        ]);
        assert_eq!(code, 0, "{said}");
        assert_eq!(plan_of(&j2), p2.plan);
        // The version nobody is on any more is gone.
        assert_eq!(kept(&at), vec![p2.plan.clone()]);
        assert!(said.contains("removed version"), "{said}");
    }
}

#[test]
fn a_line_naming_workflows_beats_the_general_one() {
    let at = place("per-workflow");
    at.write(&format!(
        "{}\n{}",
        src(
            "policy {\n migrate waiting runs never\n migrate waiting runs auto for main\n}",
            "a?",
            "b?",
            "x",
            ""
        ),
        "workflow other() -> Text { access { run: [owner] }\n return \"o\" }"
    ));
    let p = at.load();
    assert_eq!(deploy::mode_for(&p.file, "main"), Mode::Auto);
    assert_eq!(deploy::mode_for(&p.file, "other"), Mode::Never);
    assert_eq!(deploy::general(&p.file), Mode::Never);
    // A workflow that is not there is an error, said with its line.
    at.write(&src(
        "policy { migrate waiting runs auto for nope }",
        "a?",
        "b?",
        "x",
        "",
    ));
    let e = Program::load(&at.prog.to_string_lossy())
        .err()
        .unwrap()
        .join("\n");
    assert!(e.contains("no workflow of that name"), "{e}");
}

#[test]
fn the_policy_is_not_part_of_what_a_run_is_carried_over_on() {
    // A program with no policy at all gains one: its waiting runs move.
    let at = place("adopt");
    at.write(&v1(""));
    let p1 = at.load();
    let j = parked(&p1, &at, "r1");
    at.write(&v1(AUTO));
    let p2 = at.load();
    assert_ne!(p1.plan, p2.plan);
    let out = deploy::pass(&p2, &at.runs, &auto_opts());
    assert_eq!(out.moved.len(), 1, "{out:?}");
    assert_eq!(plan_of(&j), p2.plan);
}

#[test]
fn the_plan_for_ci_says_how_many_would_move_and_fails_on_a_stranded_run() {
    let at = place("plan");
    at.write(&v1(AUTO));
    let p1 = at.load();
    let _ = parked(&p1, &at, "r1");
    let prog = at.prog.to_string_lossy().to_string();
    let runs = at.runs.to_string_lossy().to_string();
    at.write(&src(AUTO, "first, changed?", "second?", "TWO", ""));
    let (code, said) = leash_cmd(&["versions", "plan", &prog, "--runs", &runs]);
    assert_eq!(code, 0, "{said}");
    assert!(said.contains("0 can move, 1 would stay"), "{said}");
    assert!(said.contains("was played, and has changed since"), "{said}");
    let (code, _) = leash_cmd(&["versions", "plan", &prog, "--runs", &runs, "--check", "yes"]);
    assert_eq!(code, 1);
    let (_, json) = leash_cmd(&["versions", "plan", &prog, "--runs", &runs, "--json", "yes"]);
    let v: Value = serde_json::from_str(json.trim()).unwrap();
    assert_eq!(v["would_stay"], 1);
    assert_eq!(v["runs"][0]["can_move"], false);
}

#[test]
fn a_deployment_is_said_once_however_often_the_server_starts() {
    let at = place("once");
    at.write(&v1(AUTO));
    let p1 = at.load();
    let _ = parked(&p1, &at, "r1");
    // The first start of this program here: nothing was deployed before.
    let out = deploy::deploy(&p1, &at.runs, "", &auto_opts()).unwrap();
    assert!(out.announce.is_none());

    at.write(&src(AUTO, "first?", "second?", "TWO", ""));
    let p2 = at.load();
    let out = deploy::deploy(&p2, &at.runs, "", &auto_opts()).unwrap();
    let a = out.announce.expect("a new version is announced");
    assert_eq!(a.value["moved"], 1);
    assert_eq!(a.value["previous"], json!(p1.plan));
    assert_eq!(a.value["plan"], json!(p2.plan));
    // Killed before it was handed over: the next start says it again, the
    // same one (same id).
    let again = deploy::deploy(&p2, &at.runs, "", &auto_opts()).unwrap();
    let b = again.announce.expect("not handed over yet");
    assert_eq!(b.id, a.id);
    assert_eq!(b.value, a.value);
    deploy::delivered(&at.runs, &p2.plan).unwrap();
    // Two restarts later: nothing.
    for _ in 0..2 {
        let out = deploy::deploy(&p2, &at.runs, "", &auto_opts()).unwrap();
        assert!(out.announce.is_none());
    }
    // Back to version one is a deployment of its own.
    let out = deploy::deploy(&p1, &at.runs, "", &auto_opts()).unwrap();
    assert_eq!(out.announce.unwrap().value["previous"], json!(p2.plan));
}

// ----------------------------------------------------------------- serving

fn call(method: &str, url: &str, body: Option<Value>) -> (u16, Value) {
    let req = ureq::request(method, url).timeout(std::time::Duration::from_secs(20));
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
    let mut text = String::new();
    resp.into_reader().read_to_string(&mut text).unwrap();
    (status, serde_json::from_str(&text).unwrap_or(Value::Null))
}

fn serve(src: &str, at: &Place) -> String {
    std::fs::write(at.prog.join("main.leash"), src).unwrap();
    let program =
        Program::load(&at.prog.to_string_lossy()).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let port = support_port::free_port();
    let runs = at.runs.to_string_lossy().to_string();
    std::thread::spawn(move || {
        let _ = leash::serve::serve(program, &runs, &format!("127.0.0.1:{port}"));
    });
    for _ in 0..200 {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    format!("http://127.0.0.1:{port}")
}

fn state_of(base: &str, id: &str) -> Value {
    for _ in 0..200 {
        let (_, s) = call("GET", &format!("{base}/runs/{id}"), None);
        if s["state"] != "running" && s["state"] != "starting" {
            return s;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    panic!("{id} did not stop running");
}

const LISTEN: &str = r#"
workflow note_deploy(d: VersionDeployed) -> Text {
  on signal version_deployed as owner
  access { run: [owner] }
  return "{d.member} moved {d.moved} stayed {d.stayed}"
}
"#;

fn listening(at: &Place) -> Vec<String> {
    let mut ids: Vec<String> = std::fs::read_dir(&at.runs)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.starts_with("sig-version_deployed") && n.ends_with(".jsonl"))
        .collect();
    ids.sort();
    ids
}

#[test]
fn the_server_moves_waiting_runs_at_start_and_says_version_deployed_once() {
    let at = place("server");
    let one = serve(&src(AUTO, "first?", "second?", "ONE", LISTEN), &at);
    let (code, started) = call("POST", &format!("{one}/runs"), Some(json!({"as": "owner"})));
    assert_eq!(code, 201, "{started}");
    let id = started["id"].as_str().unwrap().to_string();
    assert_eq!(state_of(&one, &id)["state"], "waiting");
    let (code, _) = call(
        "POST",
        &format!("{one}/runs/{id}/answers"),
        Some(json!({"ask": "1.1", "answer": "approve", "as": "owner"})),
    );
    assert_eq!(code, 200);
    let s = state_of(&one, &id);
    assert_eq!(s["state"], "waiting");
    let plan1 = s["plan"].as_str().unwrap().to_string();
    // The first start of the program here is no deployment.
    assert!(listening(&at).is_empty());

    // Its question is on record a moment before the first server lets go of
    // the run; one still played is moved by a later pass, not at the start.
    let journal = at.runs.join(format!("{id}.jsonl"));
    while leash::journal::playing(journal.to_str().unwrap()).is_some() {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    // The program is edited and the server started again.
    let two = serve(
        &src(AUTO, "first?", "second, reworded?", "TWO", LISTEN),
        &at,
    );
    let s = state_of(&two, &id);
    assert_eq!(s["newest"], true, "the waiting run moved: {s}");
    assert_ne!(s["plan"], json!(plan1));
    // The signal began a run of the workflow that listens, once.
    for _ in 0..200 {
        if !listening(&at).is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    let heard = listening(&at);
    assert_eq!(heard.len(), 1, "{heard:?}");
    let run = heard[0].trim_end_matches(".jsonl").to_string();
    let s = state_of(&two, &run);
    assert_eq!(s["output"], "server moved 1 stayed 0", "{s}");

    // Started twice more on the same version: nothing more is said. (The
    // log says it was handed over before they begin.)
    for _ in 0..200 {
        let log = std::fs::read_to_string(at.runs.join(".versions/deployments.jsonl"))
            .unwrap_or_default();
        if log.contains("\"delivered\"") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    let _three = serve(
        &src(AUTO, "first?", "second, reworded?", "TWO", LISTEN),
        &at,
    );
    let _four = serve(
        &src(AUTO, "first?", "second, reworded?", "TWO", LISTEN),
        &at,
    );
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert_eq!(listening(&at).len(), 1);

    // The run answered at the new server finishes on the new version.
    let (code, _) = call(
        "POST",
        &format!("{two}/runs/{id}/answers"),
        Some(json!({"ask": "1.2", "answer": "approve", "as": "owner"})),
    );
    assert_eq!(code, 200);
    let s = state_of(&two, &id);
    assert_eq!(s["output"], "TWO", "{s}");
    // The old version was removed, since nothing is on it.
    assert!(!kept(&at).contains(&plan1), "{:?}", kept(&at));
    let _ = Path::new("");
}

// ------------------------------------------------- across the workspace

#[path = "support_transport/mod.rs"]
mod support;

#[test]
fn another_member_hears_the_deployment_over_the_transport_once() {
    use leash::transport::{MemoryTransport, Transport};
    use support::{dir, journals, member, s, until, WS};
    let a_src = |second: &str, ret: &str| {
        format!(
            r#"
use roles {{ owner }}
policy {{ migrate waiting runs auto }}
public type Note {{ text: Text }}
signal ping: Note
workflow main() -> Text {{
  access {{ run: [owner] decide: [owner] }}
  ask owner -> a: Approval {{ label: "first?" }}
  ask owner -> b: Approval {{ label: "{second}" }}
  return "{ret}"
}}
"#
        )
    };
    let b_src = r#"
use roles { owner }
signal go: Note
type Note { text: Text }
workflow learn(d: VersionDeployed) -> Text {
  on signal version_deployed as owner
  access { run: [owner] }
  return "{d.member} moved {d.moved}"
}
"#;
    let d = dir("deploy-pair");
    for (rel, text) in [
        ("workspace.leash", WS.to_string()),
        ("a/main.leash", a_src("second?", "ONE")),
        ("b/main.leash", b_src.to_string()),
    ] {
        let p = d.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    let (ra, rb) = (dir("deploy-a"), dir("deploy-b"));
    let log = MemoryTransport::new();
    let dynlog = |l: &Arc<MemoryTransport>| -> Arc<dyn Transport> { l.clone() };
    let _b = member(&d, "b", &rb, &dynlog(&log), "pair");
    let a1 = member(&d, "a", &ra, &dynlog(&log), "pair");
    let (code, started) =
        support::call("POST", &format!("{a1}/runs"), Some(json!({"as": "owner"})));
    assert_eq!(code, 201, "{started}");
    let id = started["id"].as_str().unwrap().to_string();
    until("parked", || {
        (support::call("GET", &format!("{a1}/runs/{id}"), None).1["state"] == "waiting")
            .then_some(())
    });
    support::call(
        "POST",
        &format!("{a1}/runs/{id}/answers"),
        Some(json!({"ask": "1.1", "answer": "approve", "as": "owner"})),
    );
    until("parked at the second", || {
        let s = support::call("GET", &format!("{a1}/runs/{id}"), None).1;
        (s["state"] == "waiting" && s["pending"][0]["id"] == "1.2").then_some(())
    });
    // The question is on the journal a moment before the walk that wrote it
    // lets the run go, and a run being played is not moved.
    until("let go by the walk", || {
        (!ra.join(format!("{id}.jsonl.playing")).exists()).then_some(())
    });
    assert!(journals(&rb).is_empty(), "the first start is no deployment");

    // Version two of member a, started: its waiting run moves, and b hears.
    std::fs::write(d.join("a/main.leash"), a_src("second, reworded?", "TWO")).unwrap();
    let a2 = member(&d, "a", &ra, &dynlog(&log), "pair");
    let heard = until("b took the deployment", || journals(&rb).first().cloned());
    let st = until("b's run done", || {
        let st = leash::status(&s(&heard)).ok()?;
        (st["state"] == "done").then_some(st)
    });
    assert_eq!(st["output"], "a moved 1", "{st}");
    let s2 = support::call("GET", &format!("{a2}/runs/{id}"), None).1;
    assert_eq!(s2["newest"], true, "{s2}");
    // On the log once, under the id of the deployment.
    let said = log.messages("leash.pair.signal.version_deployed");
    assert_eq!(said.len(), 1, "{said:?}");

    // Started again twice: nothing more is said, nothing more is taken.
    until("handed over", || {
        std::fs::read_to_string(ra.join(".versions/deployments.jsonl"))
            .ok()
            .filter(|t| t.contains("\"delivered\""))
    });
    let _a3 = member(&d, "a", &ra, &dynlog(&log), "pair");
    let _a4 = member(&d, "a", &ra, &dynlog(&log), "pair");
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(log.messages("leash.pair.signal.version_deployed").len(), 1);
    assert_eq!(journals(&rb).len(), 1);
}

#[test]
fn the_plan_for_ci_fails_on_runs_the_policy_never_leaves_behind() {
    // `never`: the runs could move, and the deployment leaves them on the
    // earlier version all the same; `ask`: they are put to the owner.
    for (word, code_wanted) in [("never", 1), ("ask", 0)] {
        let at = place(&format!("plan-{word}"));
        let policy = format!("policy {{ migrate waiting runs {word} }}");
        at.write(&v1(&policy));
        let p1 = at.load();
        parked(&p1, &at, "r1");
        at.write(&src(&policy, "first?", "second?", "TWO", ""));
        let prog = at.prog.to_string_lossy().to_string();
        let runs = at.runs.to_string_lossy().to_string();
        let (code, said) =
            leash_cmd(&["versions", "plan", &prog, "--runs", &runs, "--check", "yes"]);
        assert_eq!(code, code_wanted, "{word}: {said}");
        if word == "never" {
            assert!(
                said.contains("1 run(s) would finish on an earlier version"),
                "{said}"
            );
        }
        let (code, said) = leash_cmd(&[
            "versions", "plan", &prog, "--runs", &runs, "--check", "yes", "--json", "yes",
        ]);
        assert_eq!(code, code_wanted, "{word}: {said}");
        let v: Value = serde_json::from_str(said.trim()).unwrap();
        assert_eq!(v["left_behind"], if word == "never" { 1 } else { 0 });
    }
}

/// A program that has read, reckoned and noted before it waits for `last`.
fn many(factor: &str, note: &str, said: &str, last: &str) -> String {
    format!(
        r#"
use roles {{ owner }}
{AUTO}
signal paid: Int
workflow main() -> Text {{
  access {{ run: [owner] decide: [owner] }}
  notes {{ seen: Int = 0 }}
  let factor = {factor}
  let id = uuid()
  note seen += {note}
  say "{said}"
  {last}
  let late = 1
  return "{{factor}} {{late}} {{id.len}}"
}}
"#
    )
}

#[test]
fn a_run_is_moved_only_when_all_it_has_read_and_done_is_the_same() {
    let ask = "ask owner -> ok: Approval { label: \"go on?\" }";
    let from = many("1", "1", "begun", ask);
    let tries = [
        (
            "same",
            many("1", "1", "begun", &format!("{ask}\n  say \"new\"")),
            None,
        ),
        // What was said is past; nothing after reads it.
        ("said", many("1", "1", "begun, in other words", ask), None),
        (
            "value",
            many("2", "1", "begun", ask),
            Some("`let factor`, which was worked out before it, has changed"),
        ),
        (
            "more",
            many("1\n  let more = 2", "1", "begun", ask),
            Some("`let more` now stands before it"),
        ),
        (
            "note",
            many("1", "2", "begun", ask),
            Some("was played, and has changed since"),
        ),
        (
            "kind",
            many("1", "1", "begun", ask).replace("  say \"begun\"", "  let n = now()"),
            Some("the program now has `let n` at that place"),
        ),
    ];
    for (name, to, stays) in tries {
        let at = place(&format!("all-{name}"));
        at.write(&from);
        let j = at.journal("r1");
        assert!(matches!(play(&at.load(), &j), Outcome::Waiting));
        at.write(&to);
        let p2 = at.load();
        let out = deploy::deploy(&p2, &at.runs, "", &auto_opts()).unwrap();
        match stays {
            None => {
                assert_eq!(out.pass.moved.len(), 1, "{name}: {:?}", out.pass);
                // `let id`, the note, the line said.
                assert_eq!(out.pass.moved[0].1.played, 3, "{name}: {:?}", out.pass);
            }
            Some(why) => {
                let said = out.pass.reasons().join("\n");
                assert!(
                    out.pass.moved.is_empty() && said.contains(why),
                    "{name}: {said}"
                );
            }
        }
    }
}

#[test]
fn a_run_that_waits_for_a_signal_is_moved_like_any_other() {
    let wait = "wait for signal paid timeout 3d -> p";
    let from = many("1", "1", "begun", wait);
    let later = from.replace("let late = 1", "let late = 2");
    let other = later.replace("timeout 3d", "timeout 4d");
    for (to, moves) in [(&later, true), (&other, false)] {
        let at = place(&format!("signal-{moves}"));
        at.write(&from);
        let j = at.journal("r1");
        assert!(matches!(play(&at.load(), &j), Outcome::Waiting));
        at.write(to);
        let p2 = at.load();
        let out = deploy::deploy(&p2, &at.runs, "", &auto_opts()).unwrap();
        let said = out.pass.reasons().join("\n");
        assert_eq!(out.pass.moved.len(), usize::from(moves), "{:?}", out.pass);
        if moves {
            assert_eq!(plan_of(&j), p2.plan);
            assert!(
                out.pass.moved[0].1.waiting[0].contains("main/p"),
                "{:?}",
                out.pass
            );
        } else {
            assert!(said.contains("was begun, and has changed since"), "{said}");
        }
    }
}
