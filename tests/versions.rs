//! A run finishes on the program version it began on: the engine keeps each
//! version a run was played on, so a run parked while the program is edited
//! goes on, hooks and all, on its own version; new runs begin on the newest;
//! a person may carry a parked run to the newest when what it waits for is in
//! it; a version nobody needs is pruned.

mod support_port;

use leash::host::{open_spec, Call, Host, ToolSpec, Turn, TurnRequest};
use leash::{Engine, Outcome, Program, Value};
use serde_json::json;
use std::io::Read;
use std::sync::{Arc, Mutex};

/// Never asks a model: a turn would be a failure of the test.
#[derive(Clone, Default)]
struct Rec {
    handlers: Arc<Mutex<Vec<String>>>,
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
    fn handler(&mut self, c: &Call) -> Result<(), String> {
        self.handlers.lock().unwrap().push(c.handler.clone());
        Ok(())
    }
}

/// A folder for one test: the program in `prog/`, the runs in `runs/`.
struct Place {
    prog: std::path::PathBuf,
    runs: std::path::PathBuf,
}

fn place(name: &str) -> Place {
    let dir = std::env::temp_dir().join(format!("leash-versions-{}-{name}", std::process::id()));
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

/// A program whose pieces the tests change: the closing hook, the stop hook,
/// the question, and what comes after it.
fn src(handler: &str, closing: &str, stopped: &str, ask: &str, ret: &str) -> String {
    format!(
        r#"
use roles {{ owner, member }}
handlers app {{ use: [on_end, on_end2] }}
workflow main() -> Text {{
  access {{ run: [owner] decide: [owner] }}
  on finalize {{ call {handler}  notify owner "{closing}" }}
  on cancel {{ notify owner "{stopped}" }}
  {ask}
  return {ret}
}}
"#
    )
}

const ASK: &str = r#"ask owner -> ok: Approval { label: "go on?" }"#;

fn v1() -> String {
    src("on_end", "closing one", "stopped one", ASK, "\"ONE\"")
}

fn v2() -> String {
    src("on_end2", "closing two", "stopped two", ASK, "\"TWO\"")
}

fn play(p: &Program, j: &str, host: &Rec) -> Outcome {
    Engine::new(p, host.clone())
        .journal(j)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap_or_else(|e| panic!("{e}"))
        .outcome
}

fn events(j: &str) -> Vec<Value> {
    std::fs::read_to_string(j)
        .unwrap()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

fn notes(j: &str) -> Vec<String> {
    events(j)
        .iter()
        .filter(|e| e["kind"] == "notify.sent")
        .map(|e| e["data"]["message"].as_str().unwrap_or("").to_string())
        .collect()
}

fn kept(place: &Place) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(place.runs.join(".versions"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    v.sort();
    v
}

#[test]
fn a_parked_run_resumes_on_its_own_version_after_the_program_changes() {
    let at = place("resume");
    at.write(&v1());
    let p1 = at.load();
    let j = at.journal("r1");
    let host = Rec::default();
    assert!(matches!(play(&p1, &j, &host), Outcome::Waiting));
    // The version the run began on is kept beside its journal.
    assert_eq!(kept(&at), vec![p1.plan.clone()]);
    assert!(at
        .runs
        .join(".versions")
        .join(&p1.plan)
        .join("tree/main.leash")
        .is_file());

    // The program is edited and the engine started again.
    at.write(&v2());
    let p2 = at.load();
    assert_ne!(p1.plan, p2.plan);
    // Played on the new program, the engine refuses and says where the run is.
    let err = Engine::new(&p2, host.clone())
        .journal(&j)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap_err();
    assert!(
        err.contains("this run is on plan") && err.contains("That version is kept"),
        "{err}"
    );

    // The command line and the server read the version back.
    let old = leash::versions::on(&p2, &j).unwrap().expect("kept");
    assert_eq!(old.plan, p1.plan);
    assert_eq!(leash::status(&j).unwrap()["kept"], true);
    leash::answer(&j, "1.1", "approve", None, "owner").unwrap();
    let out = play(&old, &j, &host);
    assert!(matches!(&out, Outcome::Done(v) if v == "ONE"), "{out:?}");
    // The hooks are the old version's, not the new one's.
    assert_eq!(*host.handlers.lock().unwrap(), vec!["on_end"]);
    assert_eq!(notes(&j), vec!["closing one"]);
    assert_eq!(*host.turns.lock().unwrap(), 0, "no model was asked");

    // A new run begins on the newest.
    let j2 = at.journal("r2");
    assert!(matches!(play(&p2, &j2, &host), Outcome::Waiting));
    assert!(leash::versions::on(&p2, &j2).unwrap().is_none());
    leash::answer(&j2, "1.1", "approve", None, "owner").unwrap();
    let out = play(&p2, &j2, &host);
    assert!(matches!(&out, Outcome::Done(v) if v == "TWO"), "{out:?}");
    assert_eq!(*host.handlers.lock().unwrap(), vec!["on_end", "on_end2"]);
    assert_eq!(kept(&at).len(), 2);
}

#[test]
fn a_parked_wait_goes_on_when_its_moment_comes_on_the_version_it_began_on() {
    let at = place("wait");
    let waits = |ret: &str, time: &str| {
        format!(
            r#"
use roles {{ owner }}
workflow main() -> Text {{
  access {{ run: [owner] }}
  wait {time}
  return {ret}
}}
"#
        )
    };
    at.write(&waits("\"one\"", "3d"));
    let p1 = at.load();
    let j = at.journal("w1");
    let host = Rec::default();
    assert!(matches!(play(&p1, &j, &host), Outcome::Waiting));
    assert!(leash::status(&j).unwrap()["wakes_at"].is_u64());
    // The program changes, even the length of the wait.
    at.write(&waits("\"two\"", "5d"));
    let p2 = at.load();
    // Played before its moment, the run parks again, on its own version.
    let old = leash::versions::on(&p2, &j).unwrap().unwrap();
    assert!(matches!(play(&old, &j, &host), Outcome::Waiting));
    // Its moment comes: the time is on record, so this is that moment.
    let text = std::fs::read_to_string(&j).unwrap();
    let until = events(&j)
        .iter()
        .find(|e| e["kind"] == "wait.started")
        .and_then(|e| e["data"]["until"].as_u64())
        .unwrap();
    std::fs::write(
        &j,
        text.replace(&format!("\"until\":{until}"), "\"until\":1"),
    )
    .unwrap();
    let out = play(&old, &j, &host);
    assert!(matches!(&out, Outcome::Done(v) if v == "one"), "{out:?}");
}

#[test]
fn an_old_run_is_audited_and_read_on_its_version() {
    let at = place("replay");
    at.write(&v1());
    let p1 = at.load();
    let j = at.journal("r1");
    let host = Rec::default();
    assert!(matches!(play(&p1, &j, &host), Outcome::Waiting));
    leash::answer(&j, "1.1", "approve", None, "owner").unwrap();
    assert!(matches!(play(&p1, &j, &host), Outcome::Done(_)));
    // Later the program has no question there at all.
    at.write(&src("on_end2", "closing two", "stopped two", "", "\"TWO\""));
    let p2 = at.load();
    let audit = p2.audit(&j).unwrap();
    assert!(
        audit.problems.is_empty() && audit.remaining.is_empty(),
        "{:?}",
        audit.problems
    );
    assert_eq!(audit.done, audit.planned);
    // The run is not asked anything again, and no model is called.
    let before = events(&j).len();
    let old = leash::versions::on(&p2, &j).unwrap().unwrap();
    let out = play(&old, &j, &host);
    assert!(matches!(&out, Outcome::Done(v) if v == "ONE"));
    assert_eq!(events(&j).len(), before);
    assert_eq!(*host.turns.lock().unwrap(), 0);
}

#[test]
fn a_run_told_to_stop_plays_the_hooks_of_its_own_version() {
    let at = place("cancel");
    at.write(&v1());
    let p1 = at.load();
    let j = at.journal("r1");
    assert!(matches!(play(&p1, &j, &Rec::default()), Outcome::Waiting));
    at.write(&v2());
    let p2 = at.load();
    leash::cancel(&p2, &j, "owner", "no longer needed").unwrap();
    let s = leash::wind_up(&p2, &j).unwrap();
    assert_eq!(s["state"], "cancelled");
    // `on cancel` of version one, not of version two.
    assert_eq!(notes(&j), vec!["stopped one", "closing one"]);
    let last = events(&j).pop().unwrap();
    assert_eq!(last["kind"], "run.cancelled");
    assert!(last["data"]["hooks"].is_null(), "the hooks were played");
}

fn moved(at: &Place, j: &str, newer: &str, by: &str, dry: bool) -> Result<String, String> {
    at.write(newer);
    let p = at.load();
    leash::migrate::migrate_by(&p, j, by, dry).map_err(|e| e.join(" | "))
}

#[test]
fn a_parked_run_is_moved_to_the_newest_only_when_its_waiting_point_is_in_it() {
    let at = place("migrate");
    at.write(&v1());
    let p1 = at.load();
    let j = at.journal("r1");
    assert!(matches!(play(&p1, &j, &Rec::default()), Outcome::Waiting));
    let before = events(&j).len();

    // Refused: no question there any more.
    let why = moved(
        &at,
        &j,
        &src("on_end", "closing one", "stopped one", "", "\"X\""),
        "owner",
        false,
    )
    .unwrap_err();
    assert!(
        why.contains("the program has nothing there any more"),
        "{why}"
    );
    // Refused: another person is asked.
    let other = ASK.replace("ask owner", "ask member");
    let why = moved(
        &at,
        &j,
        &src("on_end", "closing one", "stopped one", &other, "\"X\""),
        "owner",
        false,
    )
    .unwrap_err();
    assert!(
        why.contains("is open to `owner`, and the program now asks `member`"),
        "{why}"
    );
    // Refused: the answer is now a value, not an approval.
    let value = r#"ask owner -> ok: Text { label: "go on?" }"#;
    let why = moved(
        &at,
        &j,
        &src("on_end", "closing one", "stopped one", value, "ok"),
        "owner",
        false,
    )
    .unwrap_err();
    assert!(
        why.contains("is open as an approval") || why.contains("is open as"),
        "{why}"
    );
    // Refused: it is a `wait` now.
    let why = moved(
        &at,
        &j,
        &src("on_end", "closing one", "stopped one", "wait 1m", "\"X\""),
        "owner",
        false,
    )
    .unwrap_err();
    assert!(why.contains("a `wait` at that place"), "{why}");
    // Refused: who is not allowed to move it.
    let ok = src("on_end", "closing one", "stopped one", ASK, "\"MORE\"");
    let why = moved(&at, &j, &ok, "member", false).unwrap_err();
    assert!(why.contains("may not carry over"), "{why}");
    // Nothing was written by any of these.
    assert_eq!(events(&j).len(), before);

    // Allowed: what comes after the question changed; it is said, then done.
    let said = moved(&at, &j, &ok, "owner", true).unwrap();
    assert!(said.contains("it can be carried over"), "{said}");
    assert_eq!(events(&j).len(), before, "a dry run writes nothing");
    moved(&at, &j, &ok, "owner", false).unwrap();
    let p2 = at.load();
    let status = leash::status(&j).unwrap();
    assert_eq!(status["plan"], json!(p2.plan));
    let m = events(&j)
        .into_iter()
        .find(|e| e["kind"] == "run.migrated")
        .unwrap();
    assert_eq!(m["data"]["by"], "owner");
    assert_eq!(m["data"]["from"], json!(p1.plan));
    // And it finishes on the new version, asked nothing again.
    leash::answer(&j, "1.1", "approve", None, "owner").unwrap();
    let out = play(&p2, &j, &Rec::default());
    assert!(matches!(&out, Outcome::Done(v) if v == "MORE"), "{out:?}");
}

#[test]
fn the_type_of_an_open_question_must_be_the_same_to_move() {
    let at = place("types");
    let ask = |ty: &str| format!(r#"ask owner -> n: {ty} {{ label: "how many?" }}"#);
    let with = |ty: &str, ret: &str| src("on_end", "c", "s", &ask(ty), ret);
    at.write(&with("Int", "\"A\""));
    let p1 = at.load();
    let j = at.journal("r1");
    assert!(matches!(play(&p1, &j, &Rec::default()), Outcome::Waiting));
    let why = moved(&at, &j, &with("Text", "\"A\""), "owner", false).unwrap_err();
    assert!(
        why.contains("an answer given to one is not always an answer to the other")
            || why.contains("An answer given to one"),
        "{why}"
    );
    let why = moved(
        &at,
        &j,
        &src(
            "on_end",
            "c",
            "s",
            &ask("Int").replace("n:", "count:"),
            "\"A\"",
        ),
        "owner",
        false,
    )
    .unwrap_err();
    assert!(why.contains("called `n`"), "{why}");
    // The same type, and a change after it: moved.
    moved(&at, &j, &with("Int", "\"B\""), "owner", false).unwrap();
}

#[test]
fn a_version_is_pruned_when_no_run_needs_it() {
    let at = place("prune");
    at.write(&v1());
    let p1 = at.load();
    let (j1, j2) = (at.journal("r1"), at.journal("r2"));
    let host = Rec::default();
    assert!(matches!(play(&p1, &j1, &host), Outcome::Waiting));
    at.write(&v2());
    let p2 = at.load();
    assert!(matches!(play(&p2, &j2, &host), Outcome::Waiting));

    let rows = leash::versions::list(&at.runs, Some(&p2.plan));
    assert_eq!(rows.len(), 2);
    assert!(rows[0].newest && rows[0].plan == p2.plan && rows[0].live == vec!["r2"]);
    assert_eq!(rows[1].plan, p1.plan);
    assert_eq!(rows[1].live, vec!["r1"]);

    // A run is on it: it stays. The newest stays.
    let r = leash::versions::prune(&at.runs, Some(&p2.plan), true, true);
    assert!(r.removed.is_empty(), "{r:?}");
    assert_eq!(r.kept.len(), 2);

    // Its run ends: the version is still the one the run is read on.
    let old = leash::versions::on(&p2, &j1).unwrap().unwrap();
    leash::answer(&j1, "1.1", "approve", None, "owner").unwrap();
    assert!(matches!(play(&old, &j1, &host), Outcome::Done(_)));
    let r = leash::versions::prune(&at.runs, Some(&p2.plan), false, false);
    assert!(r.removed.is_empty(), "{r:?}");
    assert!(
        r.kept
            .iter()
            .any(|(p, why)| p == &p1.plan && why.contains("ended")),
        "{r:?}"
    );
    // Unless it is said that ended runs need nothing.
    let r = leash::versions::prune(&at.runs, Some(&p2.plan), true, true);
    assert_eq!(r.removed, vec![p1.plan.clone()]);
    assert!(
        at.runs.join(".versions").join(&p1.plan).exists(),
        "a dry run removes nothing"
    );
    // With the journal gone (`keep journals`), no one is on it.
    std::fs::remove_file(&j1).unwrap();
    let r = leash::versions::prune(&at.runs, Some(&p2.plan), false, false);
    assert_eq!(r.removed, vec![p1.plan.clone()]);
    assert_eq!(kept(&at), vec![p2.plan.clone()]);
}

/// Two servers of one folder, one on each version, as while a new version is put in
/// service: the newer clears the versions no run is on while runs begin on the older.
/// Every run asked for begins, and the version it is on is there.
#[test]
fn a_version_is_not_cleared_away_under_a_run_that_begins() {
    let at = place("beginning");
    at.write(&v1());
    let p1 = at.load();
    let over = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|s| {
        for _ in 0..2 {
            s.spawn(|| {
                while !over.load(std::sync::atomic::Ordering::Relaxed) {
                    leash::versions::prune(&at.runs, Some("a newer one"), false, false);
                }
            });
        }
        let host = Rec::default();
        let mut wrong = vec![];
        for n in 0..150 {
            let j = at.journal(&format!("r{n}"));
            let began = Engine::new(&p1, host.clone()).journal(&j).run(
                None,
                &json!({}),
                &json!({}),
                "owner",
            );
            // It may be put aside for a moment, while the journals are read again.
            let there = || {
                (0..200).any(|_| {
                    leash::versions::is_kept(&j, &p1.plan) || {
                        std::thread::sleep(std::time::Duration::from_millis(5));
                        false
                    }
                })
            };
            match began {
                Err(e) => wrong.push(format!("run {n}: {e}")),
                Ok(_) if !there() => wrong.push(format!("run {n}: its version is gone")),
                Ok(_) => {}
            }
            // The next one begins on a version that no run is on.
            std::fs::remove_file(&j).unwrap_or_default();
        }
        over.store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(wrong.is_empty(), "{}: {}", wrong.len(), wrong.join("\n"));
    });
    // What a process that died left half written goes after an hour, not before.
    let half = at.runs.join(".versions/.keeping-1-2");
    std::fs::create_dir_all(&half).unwrap();
    leash::versions::prune(&at.runs, None, false, false);
    assert!(half.exists());
    if cfg!(windows) {
        return; // Where a folder's time is not set so easily.
    }
    let long_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(7200);
    std::fs::File::open(&half)
        .unwrap()
        .set_modified(long_ago)
        .unwrap();
    leash::versions::prune(&at.runs, None, false, false);
    assert!(!half.exists());
}

#[test]
fn a_kept_version_that_was_touched_is_refused() {
    let at = place("touched");
    at.write(&v1());
    let p1 = at.load();
    let j = at.journal("r1");
    assert!(matches!(play(&p1, &j, &Rec::default()), Outcome::Waiting));
    at.write(&v2());
    let p2 = at.load();
    let copy = at
        .runs
        .join(".versions")
        .join(&p1.plan)
        .join("tree/main.leash");
    let text = std::fs::read_to_string(&copy).unwrap();
    std::fs::write(&copy, text.replace("closing one", "closing nothing")).unwrap();
    let err = leash::versions::on(&p2, &j).err().expect("refused");
    assert!(err.contains("was changed"), "{err}");
}

#[test]
fn the_texts_a_program_imports_are_part_of_its_version() {
    let at = place("texts");
    std::fs::create_dir_all(at.prog.join("prompts")).unwrap();
    std::fs::write(at.prog.join("prompts/brief.md"), "Say hello to {who}.").unwrap();
    let main = |ret: &str| {
        format!(
            r#"
use roles {{ owner }}
import "prompts/brief.md" as brief(who: Text)
workflow main() -> Text {{
  access {{ run: [owner] decide: [owner] }}
  ask owner -> ok: Approval {{ label: "go" show: brief("Ana") }}
  return {ret}
}}
"#
        )
    };
    at.write(&main("\"a\""));
    let p1 = at.load();
    let j = at.journal("r1");
    assert!(matches!(play(&p1, &j, &Rec::default()), Outcome::Waiting));
    // The imported text changes: that is another version.
    std::fs::write(at.prog.join("prompts/brief.md"), "Say goodbye to {who}.").unwrap();
    let p2 = at.load();
    assert_ne!(p1.plan, p2.plan);
    assert!(at
        .runs
        .join(".versions")
        .join(&p1.plan)
        .join("tree/prompts/brief.md")
        .is_file());
    let old = leash::versions::on(&p2, &j).unwrap().unwrap();
    assert_eq!(old.plan, p1.plan);
    let copy = at
        .runs
        .join(".versions")
        .join(&p1.plan)
        .join("tree/prompts/brief.md");
    assert!(std::fs::read_to_string(copy).unwrap().contains("hello"));
    let q = leash::pending(&j).unwrap();
    assert!(q[0]["data"]["context"]["show"]
        .as_str()
        .unwrap()
        .contains("hello"));
}

// ---------------------------------------------------------------- the server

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

fn serve(src: &str, runs: &std::path::Path, prog: &std::path::Path) -> String {
    std::fs::write(prog.join("main.leash"), src).unwrap();
    let program =
        Program::load(&prog.to_string_lossy()).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let port = support_port::free_port();
    let runs = runs.to_string_lossy().to_string();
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

#[test]
fn the_server_after_a_restart_finishes_a_parked_run_on_its_own_version() {
    let at = place("server");
    let one = serve(&v1(), &at.runs, &at.prog);
    let (code, started) = call("POST", &format!("{one}/runs"), Some(json!({"as": "owner"})));
    assert_eq!(code, 201, "{started}");
    let id = started["id"].as_str().unwrap().to_string();
    let s = state_of(&one, &id);
    assert_eq!(s["state"], "waiting");
    let plan1 = s["plan"].as_str().unwrap().to_string();

    // The program is edited, the server started again (a second one, on the
    // same runs; the first is left to itself).
    let two = serve(&v2(), &at.runs, &at.prog);
    let (_, s) = call("GET", &format!("{two}/runs/{id}"), None);
    assert_eq!(s["plan"], json!(plan1));
    assert_eq!(s["newest"], false);
    assert_ne!(s["newest_plan"], s["plan"]);
    let (_, v) = call("GET", &format!("{two}/versions"), None);
    let rows = v["versions"].as_array().unwrap();
    assert_eq!(rows.len(), 1, "only the first version has a run: {v}");
    assert_eq!(rows[0]["live"], 1);
    assert_eq!(rows[0]["prunable"], false);

    // A new run begins on the newest.
    let (_, started) = call("POST", &format!("{two}/runs"), Some(json!({"as": "owner"})));
    let id2 = started["id"].as_str().unwrap().to_string();
    assert_eq!(started["plan"], v["newest"]);
    assert_eq!(state_of(&two, &id2)["newest"], true);

    // The parked one is answered at the new server and finishes on version one.
    let (code, _) = call(
        "POST",
        &format!("{two}/runs/{id}/answers"),
        Some(json!({"ask": "1.1", "answer": "approve", "as": "owner"})),
    );
    assert_eq!(code, 200);
    let s = state_of(&two, &id);
    assert_eq!(s["state"], "done", "{s}");
    assert_eq!(s["output"], "ONE");
    assert_eq!(s["plan"], json!(plan1));
    let j = at.journal(&id);
    assert_eq!(notes(&j), vec!["closing one"]);

    // And the other, on the new version.
    call(
        "POST",
        &format!("{two}/runs/{id2}/answers"),
        Some(json!({"ask": "1.1", "answer": "approve", "as": "owner"})),
    );
    let s = state_of(&two, &id2);
    assert_eq!(s["output"], "TWO");

    // The migrate route: a person says who they are, and it refuses what it
    // cannot prove.
    let (_, third) = call("POST", &format!("{one}/runs"), Some(json!({"as": "owner"})));
    let id3 = third["id"].as_str().unwrap().to_string();
    // (started on the first server, which is still version one's)
    assert_eq!(state_of(&one, &id3)["state"], "waiting");
    let (code, _) = call(
        "POST",
        &format!("{two}/runs/{id3}/migrate"),
        Some(json!({})),
    );
    assert_eq!(code, 400, "who moves it must be said");
    let (code, r) = call(
        "POST",
        &format!("{two}/runs/{id3}/migrate"),
        Some(json!({"as": "member"})),
    );
    assert_eq!(code, 403, "{r}");
    // Version two changed the hooks: what was in force when it began has
    // changed, so this one is refused, with the reason.
    let (code, r) = call(
        "POST",
        &format!("{two}/runs/{id3}/migrate"),
        Some(json!({"as": "owner"})),
    );
    assert_eq!(code, 409, "{r}");
    assert!(r["problems"].to_string().contains("settings"), "{r}");
    assert_eq!(state_of(&two, &id3)["newest"], false);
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
fn the_command_line_plays_lists_moves_and_prunes_versions() {
    let at = place("cli");
    at.write(&v1());
    let (prog, j) = (at.prog.to_string_lossy().to_string(), at.journal("r1"));
    let runs = at.runs.to_string_lossy().to_string();
    let (code, said) = leash_cmd(&[
        "run",
        &prog,
        "--journal",
        &j,
        "--as",
        "owner",
        "--view",
        "lines",
    ]);
    assert_eq!(code, 2, "{said}");
    at.write(&v2());
    // The run is on the earlier version; the command says so and plays it there.
    let (code, said) = leash_cmd(&["status", &j, &prog, "--view", "lines"]);
    assert_eq!(code, 0, "{said}");
    assert!(said.contains("version: an earlier one"), "{said}");
    let (_, said) = leash_cmd(&["versions", &prog, "--runs", &runs]);
    assert!(
        said.contains("1 live, 0 ended") && !said.contains("newest"),
        "{said}"
    );
    let (code, said) = leash_cmd(&["answer", &j, "1.1", "approve", "--as", "owner"]);
    assert_eq!(code, 0, "{said}");
    let (code, said) = leash_cmd(&["run", &prog, "--journal", &j, "--view", "lines"]);
    assert_eq!(code, 0, "{said}");
    assert!(
        said.contains("It finishes on its own version") && said.contains("\"ONE\""),
        "{said}"
    );
    // A new run is on the new version; nothing is a candidate for pruning
    // while a run that ended is on the old one, until it is said it need not be.
    let (code, _) = leash_cmd(&[
        "run",
        &prog,
        "--journal",
        &at.journal("r2"),
        "--as",
        "owner",
        "--view",
        "lines",
    ]);
    assert_eq!(code, 2);
    let (_, said) = leash_cmd(&["versions", "prune", &prog, "--runs", &runs]);
    assert!(
        said.contains("kept version") && said.contains("ended"),
        "{said}"
    );
    let (_, said) = leash_cmd(&[
        "versions", "prune", &prog, "--runs", &runs, "--ended", "yes",
    ]);
    assert!(said.contains("removed version"), "{said}");
    // Moving a run that waits for the question it still has.
    let (code, said) = leash_cmd(&[
        "migrate",
        &prog,
        &at.journal("r2"),
        "--as",
        "owner",
        "--dry-run",
        "yes",
    ]);
    assert_eq!(code, 0, "{said}");
    assert!(said.contains("already on this version"), "{said}");
}

/// `--model` (a rehearsal on a model of this machine, no paid key): a run
/// that resumes on the version it began on, after a restart, asks the model
/// the server was put on, not the provider its version names. Found live: a
/// run stopped mid-turn by a restart came back on its own version and asked
/// the paid provider, with no key (HTTP 401).
#[test]
fn a_run_resumed_on_its_own_version_is_on_the_model_the_server_was_put_on() {
    let with_agent = |ret: &str| {
        format!(
            "agent big {{ provider: anthropic  model: \"paid-model\" }}\n{}",
            src("on_end", "closing", "stopped", ASK, ret)
        )
    };
    let at = place("on-model");
    at.write(&with_agent("\"ONE\""));
    let p1 = at.load();
    let j = at.journal("r1");
    let host = Rec::default();
    assert!(matches!(play(&p1, &j, &host), Outcome::Waiting));
    // The program changes while the run waits; the server comes back on it,
    // put on a model of this network.
    at.write(&with_agent("\"TWO\""));
    let mut p2 = at.load();
    assert_ne!(p1.plan, p2.plan);
    leash::on_model::put_on(&mut p2, "http://127.0.0.1:9/v1").unwrap();
    let old = leash::versions::on(&p2, &j).unwrap().unwrap();
    assert_eq!(old.plan, p1.plan, "the run stays on its own version");
    let big = old.file.agents.iter().find(|a| a.name == "big").unwrap();
    assert_eq!(big.provider, "openai", "{big:?}");
    assert_eq!(big.url.as_deref(), Some("http://127.0.0.1:9/v1"));
    // Without --model, the version is as it was written.
    let p3 = at.load();
    let plain = leash::versions::on(&p3, &j).unwrap().unwrap();
    let big = plain.file.agents.iter().find(|a| a.name == "big").unwrap();
    assert_eq!(big.provider, "anthropic");
}

/// Puts `text` in a file of the kept copy, as if it had been kept so: what an
/// engine stricter than the one that kept it reads there.
fn kept_as(at: &Place, plan: &str, file: &str, text: &str) {
    use sha2::Digest;
    let dir = at.runs.join(".versions").join(plan);
    std::fs::write(dir.join("tree").join(file), text).unwrap();
    let path = dir.join("version.json");
    let mut m: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let sum = sha2::Sha256::digest(text.as_bytes());
    let hex: String = sum.iter().map(|b| format!("{b:02x}")).collect();
    m["files"][file] = json!(hex);
    std::fs::write(&path, m.to_string()).unwrap();
}

/// An engine refuses more than the one before it did. A test it refuses in an
/// earlier version keeps no run from going on: tests are nothing to a run.
#[test]
fn a_test_this_engine_refuses_does_not_stop_the_runs_of_an_earlier_version() {
    let at = place("stricter-test");
    let test = "test \"t\" {\n  run main() as owner\n  expect waiting\n}\n";
    let refused = test.replace("run main", "run gone");
    std::fs::write(at.prog.join("t.leash"), test).unwrap();
    at.write(&v1());
    let p1 = at.load();
    let plan = |test: &str| leash::plan::plan_hash_of(&[&v1(), test], &[]);
    assert_eq!(plan(test), p1.plan);
    let j = at.journal("r1");
    assert!(matches!(play(&p1, &j, &Rec::default()), Outcome::Waiting));
    at.write(&v2());
    let p2 = at.load();
    // As an engine that took this test would have kept it, and begun the run.
    kept_as(&at, &p1.plan, "t.leash", &refused);
    let versions = at.runs.join(".versions");
    std::fs::rename(versions.join(&p1.plan), versions.join(plan(&refused))).unwrap();
    let begun = std::fs::read_to_string(&j).unwrap();
    std::fs::write(&j, begun.replace(&p1.plan, &plan(&refused))).unwrap();
    let on = leash::versions::on(&p2, &j)
        .unwrap()
        .expect("its own version");
    assert_eq!(on.plan, plan(&refused));
}

/// A version whose steps this engine refuses is read once for all its runs,
/// and the server that has them answers all the same.
#[test]
fn a_version_this_engine_refuses_is_read_once_and_the_server_answers() {
    let at = place("refused");
    // Its own text: the versions held are this whole process's.
    at.write(&v1().replace("closing one", "closing refused"));
    let p1 = at.load();
    for n in 0..5 {
        let j = at.journal(&format!("r{n}"));
        assert!(matches!(play(&p1, &j, &Rec::default()), Outcome::Waiting));
    }
    at.write(&v2());
    let p2 = at.load();
    kept_as(
        &at,
        &p1.plan,
        "main.leash",
        "workflow main() { run gone() }\n",
    );
    let why = |n: usize| {
        let got = leash::versions::on_shared(&p2, &at.journal(&format!("r{n}")));
        got.err().expect("refused")
    };
    let first = why(0);
    assert!(
        first.contains("no longer reads with this engine"),
        "{first}"
    );
    // What it was refused for is held, and given to the others.
    (1..5).for_each(|n| assert_eq!(why(n), first));
    assert_eq!(leash::versions::held(&p1.plan), 1);
    let base = serve(&v2(), &at.runs, &at.prog);
    let (code, started) = call(
        "POST",
        &format!("{base}/runs"),
        Some(json!({"as": "owner"})),
    );
    assert_eq!(code, 201, "{started}");
    let (_, s) = call("GET", &format!("{base}/runs/r0"), None);
    assert_eq!(s["state"], "waiting", "{s}");
    // An answer that no run would take up is not said to be recorded: neither
    // on a version refused, nor on one that is gone.
    let ask = &s["pending"][0];
    let answer = json!({"ask": ask["id"], "n": ask["n"], "answer": "approve", "as": "owner"});
    let before = std::fs::read_to_string(at.journal("r0")).unwrap();
    let url = format!("{base}/runs/r0/answers");
    let (code, said) = call("POST", &url, Some(answer.clone()));
    assert_eq!(code, 410, "{said}");
    assert!(said
        .to_string()
        .contains("no longer reads with this engine"));
    std::fs::remove_dir_all(at.runs.join(".versions").join(&p1.plan)).unwrap();
    let (code, said) = call("POST", &url, Some(answer));
    assert_eq!(code, 410, "{said}");
    assert!(said.to_string().contains("was not kept"), "{said}");
    assert_eq!(std::fs::read_to_string(at.journal("r0")).unwrap(), before);
}

/// The caller of an exposed workflow is refused in the same way, and not told
/// why: that may quote the program.
#[test]
fn a_caller_is_told_that_its_answer_is_not_taken() {
    let at = place("refused-caller");
    let src = |said: &str| {
        format!(
            r#"
use roles {{ owner, visitor }}
main() -> Text {{
  expose "/quote" as visitor {{ open: yes }}
  say "{said}"
  ask visitor -> ok: Bool {{ label: "ok?" }}
  return "{said}"
}}
"#
        )
    };
    let one = serve(&src("one"), &at.runs, &at.prog);
    let (_, run) = call("POST", &format!("{one}/quote"), Some(json!({})));
    let id = run["id"].as_str().unwrap_or_else(|| panic!("{run}"));
    let (_, run) = call("GET", &format!("{one}/quote/runs/{id}?wait=5"), None);
    let answer = json!({"ask": run["asks"][0]["ask"], "answer": "provide", "value": true});
    let kept: Vec<_> = std::fs::read_dir(at.runs.join(".versions"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    let two = serve(&src("two"), &at.runs, &at.prog);
    for dir in &kept {
        std::fs::remove_dir_all(dir).unwrap();
    }
    let journal = || std::fs::read_to_string(at.journal(id)).unwrap();
    let before = journal();
    let url = format!("{two}/quote/runs/{id}/answers");
    let (code, said) = call("POST", &url, Some(answer));
    assert_eq!(code, 410, "{said}");
    let why = "this run can no longer go on, so the answer was not taken";
    assert_eq!(said, json!({"error": why}));
    assert_eq!(journal(), before);
}
