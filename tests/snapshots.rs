//! `expect snapshot` and `leash test --snapshots accept`: a value kept in a
//! file of the program's `snapshots/`, a new one that fails until it is
//! accepted, a change shown line by line, and files no test keeps.

use std::path::{Path, PathBuf};
use std::process::Command;

/// A folder of its own with the program in `main.leash`.
fn program(name: &str, src: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("leash-snapshots-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("main.leash"), src).unwrap();
    d
}

/// `leash ARGS` in `dir`: the exit code, stdout, stderr.
fn leash_in(dir: &Path, args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).to_string(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    )
}

fn snaps(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir.join("snapshots"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    v.sort();
    v
}

/// The program, its test handing the task `summary`.
fn plan(summary: &str) -> String {
    format!(
        r#"agent a {{ provider: http url: "http://agent.invalid" }}
use roles {{ owner }}

type Triage {{ kind: Text, summary: Text, score: Int }}

workflow main(subject: Text) -> Triage {{
  agent: a
  task sort -> t: Triage {{ goal: "Sort {{subject}}"  ensure t.score >= 0 else "a score" }}
  return t
}}

test "Sorts a bill!" {{
  run main(subject: "a bill") as owner
  task sort returns Triage {{ summary: "{summary}", score: 3, kind: "billing" }}
  expect done
  expect snapshot
  expect snapshot "summary" of result.summary
}}
"#
    )
}

#[test]
fn a_new_snapshot_fails_until_accepted_then_holds_and_shows_a_change() {
    let d = program("cycle", &plan("Charged twice"));
    // First run: nothing is kept, so the test fails and says what it saw.
    let (code, out, _) = leash_in(&d, &["test", "."]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("new snapshot, not yet accepted"), "{out}");
    assert!(out.contains("snapshots: 2 checked, 2 new"), "{out}");
    assert_eq!(
        snaps(&d),
        vec!["sorts-a-bill-summary.snap.new", "sorts-a-bill.snap.new"]
    );

    // Accepted: written, and the `.snap.new` gone.
    let (code, out, _) = leash_in(&d, &["test", ".", "--snapshots", "accept"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("snapshots: 2 checked, 2 accepted"), "{out}");
    assert_eq!(
        snaps(&d),
        vec!["sorts-a-bill-summary.snap", "sorts-a-bill.snap"]
    );
    let whole = std::fs::read_to_string(d.join("snapshots/sorts-a-bill.snap")).unwrap();
    assert!(
        whole.starts_with("test: Sorts a bill!\nof: result\nplan: "),
        "{whole}"
    );
    // Keys in order, whatever order the test wrote them in.
    assert!(
        whole.ends_with(
            "---\n{\n  \"kind\": \"billing\",\n  \"score\": 3,\n  \"summary\": \"Charged twice\"\n}\n"
        ),
        "{whole}"
    );
    let field = std::fs::read_to_string(d.join("snapshots/sorts-a-bill-summary.snap")).unwrap();
    assert!(field.contains("of: result.summary\n"), "{field}");
    assert!(field.ends_with("---\n\"Charged twice\"\n"), "{field}");

    // Played again: the same.
    let (code, out, _) = leash_in(&d, &["test", "."]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("snapshots: 2 checked\n"), "{out}");

    // A change fails, with what changed line by line.
    std::fs::write(d.join("main.leash"), plan("Charged three times")).unwrap();
    let (code, out, _) = leash_in(&d, &["test", "."]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("snapshot snapshots/sorts-a-bill.snap changed"),
        "{out}"
    );
    assert!(out.contains("-  \"summary\": \"Charged twice\""), "{out}");
    assert!(
        out.contains("+  \"summary\": \"Charged three times\""),
        "{out}"
    );
    assert!(out.contains("-\"Charged twice\""), "{out}");
    assert!(out.contains("snapshots: 2 checked, 2 changed"), "{out}");
    assert!(snaps(&d).contains(&"sorts-a-bill.snap.new".to_string()));
    // The line is the test's, in its file.
    assert!(out.contains("main.leash:16: snapshot"), "{out}");

    // Accepted again: updated, and holds.
    let (code, out, _) = leash_in(&d, &["test", ".", "--snapshots", "accept"]);
    assert_eq!(code, 0, "{out}");
    let whole = std::fs::read_to_string(d.join("snapshots/sorts-a-bill.snap")).unwrap();
    assert!(whole.contains("Charged three times"), "{whole}");
    assert_eq!(
        snaps(&d),
        vec!["sorts-a-bill-summary.snap", "sorts-a-bill.snap"]
    );
    let (code, _, _) = leash_in(&d, &["test", "."]);
    assert_eq!(code, 0);

    // A `.snap.new` left over goes once the value matches again.
    std::fs::write(d.join("snapshots/sorts-a-bill.snap.new"), "stale").unwrap();
    let (code, _, _) = leash_in(&d, &["test", "."]);
    assert_eq!(code, 0);
    assert!(!d.join("snapshots/sorts-a-bill.snap.new").exists());
}

#[test]
fn a_snapshot_no_test_keeps_is_said_and_removed_on_accept() {
    let d = program("orphan", &plan("Charged twice"));
    let (code, _, _) = leash_in(&d, &["test", ".", "--snapshots", "accept"]);
    assert_eq!(code, 0);
    std::fs::write(d.join("snapshots/an-old-test.snap"), "test: old\n---\n1\n").unwrap();
    // A file that is not a snapshot is left alone.
    std::fs::write(d.join("snapshots/README.md"), "notes").unwrap();
    let (code, out, _) = leash_in(&d, &["test", "."]);
    assert_eq!(code, 0, "an unused snapshot warns, it does not fail: {out}");
    assert!(
        out.contains("warning: snapshots/an-old-test.snap is kept by no test"),
        "{out}"
    );
    assert!(out.contains("1 unused"), "{out}");
    let (code, out, _) = leash_in(&d, &["test", ".", "--snapshots", "accept"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("removed snapshots/an-old-test.snap"), "{out}");
    assert!(!d.join("snapshots/an-old-test.snap").exists());
    assert!(d.join("snapshots/README.md").exists());
}

#[test]
fn a_failing_test_does_not_accept_its_snapshot() {
    let src = plan("Charged twice").replace("expect done", "expect failed");
    let d = program("failing", &src);
    let (code, out, _) = leash_in(&d, &["test", ".", "--snapshots", "accept"]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("is not accepted while the test fails"),
        "{out}"
    );
    assert!(!d.join("snapshots/sorts-a-bill.snap").exists());
}

#[test]
fn the_flag_takes_check_or_accept() {
    let d = program("flag", &plan("x"));
    let (code, _, err) = leash_in(&d, &["test", ".", "--snapshots", "yes"]);
    assert_ne!(code, 0);
    assert!(err.contains("--snapshots takes `check`"), "{err}");
}

#[test]
fn check_reads_the_expression_and_refuses_two_snapshots_in_one_file() {
    let bad = plan("x").replace("of result.summary", "of nowhere.summary");
    let d = program("bad-expr", &bad);
    let (code, out, err) = leash_in(&d, &["check", "."]);
    assert_ne!(code, 0, "{out}");
    assert!(err.contains("nowhere"), "{err}");

    let twice = plan("x").replace(
        "expect snapshot \"summary\" of result.summary",
        "expect snapshot \"a\" of result.kind\n  expect snapshot \"A!\" of result.summary",
    );
    let d = program("twice", &twice);
    let (code, _, err) = leash_in(&d, &["check", "."]);
    assert_ne!(code, 0);
    assert!(
        err.contains("would be kept in `snapshots/sorts-a-bill-a.snap`"),
        "{err}"
    );
}

#[test]
fn the_formatter_keeps_each_form() {
    let d = program("fmt", &plan("x"));
    let (code, out, err) = leash_in(&d, &["fmt", ".", "--check", "yes"]);
    assert_eq!(code, 0, "{out}{err}");
}
