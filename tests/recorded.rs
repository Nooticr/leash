//! A recorded run written as a test (`leash test PROGRAM --from RUN.jsonl`),
//! and the lines of a test that say what fails, and what is answered next.

use leash::Program;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

fn leash(args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(args)
        .output()
        .unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).to_string(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    )
}

/// The recorded run of `tests/fixtures/recorded`, with its program copied to
/// a folder of its own.
fn desk(name: &str) -> (PathBuf, String) {
    let dir = std::env::temp_dir().join(format!("leash-recorded-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let from = Path::new("tests/fixtures/recorded");
    std::fs::copy(from.join("main.leash"), dir.join("main.leash")).unwrap();
    (dir, from.join("run.jsonl").to_string_lossy().to_string())
}

fn passes(src: &str) {
    let p = Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")));
    let reports = p.test();
    assert!(!reports.is_empty());
    for r in reports {
        assert!(r.failures.is_empty(), "{}: {:?}", r.name, r.failures);
    }
}

fn refused(src: &str) -> String {
    match Program::parse(src) {
        Ok(_) => panic!("accepted:\n{src}"),
        Err(e) => e.join("\n"),
    }
}

/// Every run the examples' own tests play is written as a test from its
/// journal alone, and has to pass.
#[test]
fn the_runs_of_the_examples_are_written_as_tests() {
    let mut dirs: Vec<_> = std::fs::read_dir("examples")
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.join("main.leash").is_file())
        .collect();
    dirs.sort();
    let (mut runs, mut bad) = (0, vec![]);
    for dir in dirs {
        let path = dir.to_string_lossy().to_string();
        let Ok(program) = Program::load(&path) else {
            continue;
        };
        for report in program.test() {
            // A launch that was refused is no run.
            let mut journal = report.journal.clone();
            if !report.failures.is_empty() || !journal.iter().any(|e| e["kind"] == "run.started") {
                continue;
            }
            runs += 1;
            // Of a test that plays several runs one after the other, the
            // first: a journal is of one.
            let begun = |e: &&serde_json::Value| e["kind"] == "run.started";
            if journal.iter().filter(begun).count() > 1 {
                let mut seen = 0;
                journal.retain(|e| {
                    seen += usize::from(begun(&e));
                    seen < 2
                });
            }
            // A test's `clock` moves what the run reads, not when it was
            // written down: here the run began at that moment.
            let test = program.file.tests.iter().find(|t| t.name == report.name);
            let clock = test
                .into_iter()
                .flat_map(|t| &t.steps)
                .find_map(|s| match s {
                    leash::ast::TestStep::Clock(at, _) => {
                        chrono::DateTime::parse_from_rfc3339(at).ok()
                    }
                    _ => None,
                });
            if let Some(at) = clock {
                for e in &mut journal {
                    e["ts"] = at.timestamp_millis().into();
                }
            }
            match leash::recorded::written(&path, &journal, Some("again"), None) {
                Ok(w) if w.failures.is_empty() => {}
                Ok(w) => bad.push(format!(
                    "== {path}: {}\n{}\nnotes: {}\nFAILS: {}",
                    report.name,
                    w.text,
                    w.notes.join("\n  "),
                    w.failures.join("\n  ")
                )),
                Err(m) => bad.push(format!("== {path}: {}\nERROR: {m}", report.name)),
            }
        }
    }
    assert!(runs > 150, "{runs} runs only");
    assert!(
        bad.is_empty(),
        "{} of {runs}:\n{}",
        bad.len(),
        bad.join("\n\n")
    );
}

/// A run on a (stand-in) model and shop, over HTTP: the model was down for
/// one order, a person sorted it, a refund was refused, a summary too long.
#[test]
fn a_run_with_failures_and_a_person_is_written_as_it_went() {
    let (dir, run) = desk("printed");
    let (code, out, err) = leash(&["test", dir.to_str().unwrap(), "--from", &run]);
    assert_eq!(code, 0, "{out}{err}");
    let expected = r#"test "main as it went on 2026-12-22 at 23:32" {
  run main(day: "Tuesday") as clerk
  clock "2026-12-22T23:32:43Z"
  tool orders returns [
    { id: "A-1", cents: 1200, say: "It came broken" },
    { id: "A-2", cents: 900, say: "Never arrived" },
    { id: "A-3", cents: 4000, say: "Too small" }
  ]
  tool refund when order == "A-2"
    fails "HTTP 503 from POST http://127.0.0.1:9482/orders/A-2/refund: \{\"error\": \"the order is being packed\"\}"
    then returns "R-A-2"
  tool refund returns "R-A-1"
  tool state returns "refunded"
  task sort when o.id == "A-1" fails "HTTP 529 from http://127.0.0.1:9482/v1/messages: \{\"type\": \"error\", \"error\": \{\"type\": \"overloaded_error\", \"message\": \"Overloaded\"\}\}"
  task sort when o.id == "A-2" returns "lost"
  task sort returns "other"
  task settle when o.id == "A-1" calls refund(order: "A-1", cents: 1200) returns "Order A-1 is refunded."
  task settle
    calls refund(order: "A-2", cents: 900)
    then calls refund(order: "A-2", cents: 900) returns "Order A-2 is refunded."
  task sum
    returns "Three orders, and here is a very long story about every one of them that nobody will read to its end today"
    then returns "Two refunds, one question left."
  answer sort with provide "broken" as owner who omar
  answer ok with approve
  expect done
  expect result == "Two refunds, one question left. (refunded)"
  expect event task.attempt_failed in settle
  expect event tool.denied in settle
  expect event task.attempt_failed in sort
  expect event ensure.failed in sum
}
"#;
    assert_eq!(out, expected, "{out}");
    assert!(err.contains("it passes"), "{err}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn it_is_added_to_a_file_of_the_program_and_plays_there() {
    let (dir, run) = desk("added");
    let path = dir.to_str().unwrap();
    let before = std::fs::read_to_string(dir.join("main.leash")).unwrap();
    let add = ["test", path, "--from", &run, "--name", "Tuesday"];
    let (code, out, err) = leash(&[&add[..], &["--into", "main.leash"]].concat());
    assert_eq!((code, out.as_str()), (0, ""), "{err}");
    let after = std::fs::read_to_string(dir.join("main.leash")).unwrap();
    assert!(after.starts_with(before.trim_end()), "{after}");
    let (code, out, err) = leash(&["test", path]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("ok    Tuesday"), "{out}");
    let (code, out, _) = leash(&["fmt", path, "--check", "yes"]);
    assert_eq!(code, 0, "laid out otherwise: {out}");
    // The same name twice, a file nobody imports, a program that is another.
    let (code, _, err) = leash(&add);
    assert!(code != 0 && err.contains("already"), "{err}");
    let (code, _, err) = leash(&["test", path, "--from", &run, "--into", "elsewhere.leash"]);
    assert!(
        code != 0 && err.contains("import \"elsewhere.leash\""),
        "{err}"
    );
    let (code, _, err) = leash(&["test", path, "--into", "main.leash"]);
    assert!(code != 0 && err.contains("--from"), "{err}");
    let _ = std::fs::remove_dir_all(dir);
}

/// Played with a program that no longer does the same, or from a journal
/// that stops in the middle, it does not pass, and nothing is written.
#[test]
fn a_test_that_does_not_pass_is_not_kept() {
    let (dir, run) = desk("changed");
    let path = dir.to_str().unwrap();
    let main = dir.join("main.leash");
    let whole = std::fs::read_to_string(&run).unwrap();
    let cut = dir.join("cut.jsonl");
    let to = whole
        .find("\"kind\":\"tool.called\",\"k\":\"1.3[1]")
        .unwrap();
    let to = to + whole[to..].find('\n').unwrap() + 1;
    std::fs::write(&cut, &whole[..to]).unwrap();
    let was = std::fs::read_to_string(&main).unwrap();
    let args = ["test", path, "--into", "main.leash", "--from"];
    let (code, _, err) = leash(&[&args[..], &[cut.to_str().unwrap()]].concat());
    assert_eq!(code, 1, "{err}");
    assert!(err.contains("the run had not ended"), "{err}");
    assert_eq!(std::fs::read_to_string(&main).unwrap(), was);

    let now = was.replace("text.words <= 10", "text.words <= 4");
    assert_ne!(now, was);
    std::fs::write(&main, &now).unwrap();
    let (code, _, err) = leash(&[&args[..], &[&run]].concat());
    assert_eq!(code, 1, "{err}");
    assert!(err.contains("does not pass"), "{err}");
    assert!(
        err.contains("the program has changed since this run"),
        "{err}"
    );
    assert_eq!(std::fs::read_to_string(&main).unwrap(), now);
    let _ = std::fs::remove_dir_all(dir);
}

const JOBS: &str = r#"use roles { owner }
agent small { provider: local model: hub::text::qwen_0_5b }
agent big { provider: local model: hub::text::qwen_3b }
tools web {
  url: "https://tools.example/mcp"
  tool job(id: Text) -> Text "Where a job stands."
}
workflow main(n: Int = 2) -> Text {
  agent: small
  on fail transient { retry 3 backoff 2s  notify owner "down"  abort }
  on fail { retry 2  escalate to big  notify owner "x"  abort }
  for k in range(1, n) {
    repeat up to 5 until state == "done" {
      call job(id: "{k}") -> state: Text
    }
  }
  note: Text = task write { goal: "A note" ensure note.words >= 2 }
  return note
}
"#;

#[test]
fn a_tool_answers_in_turn_and_a_model_that_is_down_is_asked_again() {
    passes(&format!(
        r#"{JOBS}
test "each job is asked again until it is done" {{
  run main() as owner
  tool job when id == "1" returns "running" then returns "done"
  tool job returns "queued" then returns "running" then returns "done"
  task write fails "529 overloaded" then returns "two words"
  expect done
  expect result == "two words"
  expect event task.attempt_failed in write
}}
test "the last answer is given from then on" {{
  run main(n: 1) as owner
  tool job returns "queued" then returns "running"
  expect failed
}}
test "a tool that is down fails the step that calls it" {{
  run main() as owner
  tool job fails "503 service unavailable" then returns "done"
  expect failed
}}
test "a model that stays down is told to someone" {{
  run main(n: 1) as owner
  tool job returns "done"
  task write fails "529 overloaded"
  expect failed
  expect event notify.sent
}}
"#
    ));
}

#[test]
fn a_line_with_neither_an_answer_nor_a_failure_is_refused() {
    let said = refused(&format!(
        "{JOBS}\ntest \"x\" {{\n  run main() as owner\n  tool job \"done\"\n  expect done\n}}\n"
    ));
    assert!(said.contains("expected `returns` or `fails`"), "{said}");
    let said = refused(&format!(
        "{JOBS}\ntest \"x\" {{\n  run main() as owner\n  tool job returns \"a\" then fails nothing_here\n  expect done\n}}\n"
    ));
    assert!(said.contains("nothing_here"), "{said}");
}

/// The answers of a judge go on in turn after the run has waited.
#[test]
fn a_judge_goes_on_where_it_was_after_a_wait() {
    passes(
        r#"use roles { owner }
agent small { provider: local model: hub::text::qwen_0_5b }
agent critic { provider: local model: hub::text::qwen_3b }
workflow main() -> Text {
  agent: small
  first: Text = task one { goal: "One" ensure first.words >= 1 ensure judge by critic "fine" }
  ask owner -> ok: Approval { label: "Go on?" }
  second: Text = task two {
    goal: "Two"
    ensure second.words >= 1
    ensure judge by critic "fine"
    on fail { retry 1  notify owner "no"  abort }
  }
  return "{first} {second}"
}
test "refused once, after the wait" {
  run main() as owner
  task one returns "a"
  task two returns "b" then returns "c"
  judge one by critic returns true
  judge two by critic returns false "too short"
  judge two by critic returns true
  answer ok with approve
  expect done
  expect result == "a c"
}
"#,
    );
}

/// A journal with no run in it is told so.
#[test]
fn a_journal_with_no_run_is_refused() {
    let e = leash::recorded::written("tests/fixtures/recorded", &[] as &[Value], None, None);
    assert!(e.unwrap_err().contains("run.started"));
}

/// Two branches of a run want the same lock, and one waits for the other: no
/// other run held it, and the test does not say that one did.
#[test]
fn a_run_that_waited_for_itself_was_kept_waiting_by_nobody() {
    let dir = std::env::temp_dir().join(format!("leash-recorded-own-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("main.leash"),
        r#"
use roles { clerk }

lock parcel(order: Text)

workflow main(order: Text) -> Text {
  parallel {
    hold parcel(order) {
      wait 1s
      say "one"
    }
  } and {
    hold parcel(order) {
      wait 1s
      say "two"
    }
  }
  return "both"
}
"#,
    )
    .unwrap();
    let (path, run) = (dir.to_str().unwrap(), dir.join("r.jsonl"));
    let run = run.to_str().unwrap();
    let (code, out, err) = leash(&[
        "run",
        path,
        "main",
        "order=A-1",
        "--as",
        "clerk",
        "--journal",
        run,
    ]);
    assert_eq!(code, 0, "{out}{err}");
    let journal = std::fs::read_to_string(run).unwrap();
    assert!(journal.contains("lock.waiting"), "{journal}");
    let (code, out, err) = leash(&["test", path, "--from", run]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(!out.contains("held") && !out.contains("later"), "{out}");
    std::fs::remove_dir_all(dir).unwrap();
}

/// A workflow an agent was given as a tool, and used more than once: each
/// time is told from the others by what it was given, a line of it where it
/// is long.
#[test]
fn each_play_of_a_workflow_tool_has_its_own_answer() {
    let src = r##"
use roles { owner }
agent small { provider: anthropic model: "claude-haiku-5-5" }
api shelf {
  url: "https://shelf.example"
  tool page(n: Int) -> Text get "/pages/{n}" "One page."
}
/// Sums a page up.
workflow digest(page: Text) -> Text {
  task shorten -> s: Text { by: small goal: "{page}" ensure s.len < 200 on fail { notify owner "x" } }
  return s
}
main() -> Text {
  let long = "It is much too long to be written out in the line of a test, which is why a line of it is looked for."
  task ask -> r: Text {
    by: small
    tools: [digest]
    goal: "Sum up both. {long}"
    ensure r.len > 2
    on fail { notify owner "x" }
  }
  return r
}
test "both" {
  run main() as owner
  task ask
    calls digest(page: "About tea.\n\nGreen and black, and how each of them is made, in so many words that no one would write them all.")
    then calls digest(page: "About tea.\n\nWhat it costs, in every port it is sold in and in every year it was, in a very long table.")
    returns "It is made, and it costs."
  task shorten when page.contains("Green") returns "how it is made"
  task shorten returns "what it costs"
  expect result == "It is made, and it costs."
}
"##;
    let dir = std::env::temp_dir().join(format!("leash-recorded-{}-twice", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.leash"), src).unwrap();
    let path = dir.to_string_lossy().to_string();
    let program = Program::load(&path).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let reports = program.test();
    assert!(reports[0].failures.is_empty(), "{:?}", reports[0].failures);
    let said = leash::recorded::written(&path, &reports[0].journal, Some("again"), None).unwrap();
    assert!(said.failures.is_empty(), "{:?}", said.failures);
    let said = said.text;
    assert!(said.contains("task shorten when page.contains("), "{said}");
    assert!(
        said.contains("Green and black, and how each of them is made"),
        "{said}"
    );
    assert!(said.contains("what it costs"), "{said}");
}
