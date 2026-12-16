//! `leash test --filter` and `leash test --coverage`: which tests are
//! played, and what of the plan they played, step by step and branch by
//! branch, each never played at its file and line.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

/// A folder of its own with the program in `main.leash`.
fn program(name: &str, src: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("leash-coverage-{}-{name}", std::process::id()));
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

/// The line of `src` that holds `text` (from 1), the first such.
fn line_of(src: &str, text: &str) -> usize {
    src.lines()
        .position(|l| l.contains(text))
        .unwrap_or_else(|| panic!("no line holds `{text}`"))
        + 1
}

const PLAN: &str = r#"agent a { provider: http url: "http://agent.invalid" }
use roles { owner }

workflow main(n: Int, kind: Text, items: List<Text>) -> Text {
  agent: a
  on fail {
    retry 2
    notify owner "the note did not come"
  }
  task draft -> note: Text { goal: "A note" ensure note.words >= 2 else "two words" }
  if n > 3 {
    say "big"
  } else {
    say "small"
  }
  match kind {
    "bug" => { say "a bug" }
    "question" => { say "a question" }
    _ => { say "something else" }
  }
  let seen = for i in items {
    if i == "stop" { break }
    yield i
  }
  ask owner -> ok: Approval { label: "Send?" show: note }
  return note
}

test "big bug" {
  run main(n: 5, kind: "bug", items: []) as owner
  task draft returns "hello there"
  answer ok with approve
  expect done
}

test "big other" {
  run main(n: 7, kind: "feature", items: ["a"]) as owner
  task draft returns "hello there"
  answer ok with approve
  expect done
}

test "small bug" {
  run main(n: 1, kind: "bug", items: []) as owner
  task draft returns "hello there"
  answer ok with approve
  expect done
}
"#;

/// What the three tests above leave: played by more tests, every step and
/// every branch.
const THE_REST: &str = r#"
test "a question, refused once, stopped, and answered no" {
  run main(n: 2, kind: "question", items: ["a", "stop", "b"]) as owner
  task draft returns "short" then returns "hello there"
  answer ok with reject
  expect failed
}
"#;

#[test]
fn filter_plays_only_the_tests_whose_name_holds_the_text_and_counts_the_rest() {
    let d = program("filter", PLAN);
    let (code, out, err) = leash_in(&d, &["test", ".", "--filter", "big", "--holes", "off"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("ok    big bug"), "{out}");
    assert!(out.contains("ok    big other"), "{out}");
    assert!(!out.contains("small bug"), "{out}");
    assert!(out.contains("2 test(s), 0 failed, 1 filtered out"), "{out}");

    // Repeated, or with commas: any of them.
    for args in [
        vec!["test", ".", "--filter", "other", "--filter", "small"],
        vec!["test", ".", "--filter", "other,small"],
    ] {
        let (code, out, _) = leash_in(&d, &args);
        assert_eq!(code, 0, "{out}");
        assert!(
            out.contains("ok    big other") && out.contains("ok    small bug"),
            "{out}"
        );
        assert!(!out.contains("big bug"), "{out}");
        assert!(out.contains("2 test(s), 0 failed, 1 filtered out"), "{out}");
    }

    // None: said, and no failure.
    let (code, out, _) = leash_in(&d, &["test", ".", "--filter", "nothing like it"]);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("no test's name holds `nothing like it`"),
        "{out}"
    );
    assert!(out.contains("0 test(s), 0 failed, 3 filtered out"), "{out}");

    // With no filter, nothing is said of one.
    let (_, out, _) = leash_in(&d, &["test", ".", "--holes", "off"]);
    assert!(out.contains("3 test(s), 0 failed\n"), "{out}");
}

#[test]
fn an_else_never_taken_is_said_at_its_line() {
    let d = program("else", PLAN);
    let (code, out, err) = leash_in(
        &d,
        &[
            "test",
            ".",
            "--filter",
            "big",
            "--coverage",
            "yes",
            "--holes",
            "off",
        ],
    );
    assert_eq!(code, 0, "{out}{err}");
    let at = line_of(PLAN, "} else {");
    assert!(
        out.contains(&format!(
            "main.leash:{at}  branch `else` of `if n > 3`: never taken"
        )),
        "{out}"
    );
    // The step in it was never played either.
    let small = line_of(PLAN, "say \"small\"");
    assert!(
        out.contains(&format!("main.leash:{small}  step   say: never played")),
        "{out}"
    );
    // A test with a small number takes it: it is not said any more.
    let (_, out, _) = leash_in(&d, &["test", ".", "--coverage", "yes", "--holes", "off"]);
    assert!(!out.contains("`else` of `if n > 3`"), "{out}");
}

#[test]
fn a_match_arm_never_matched_and_an_on_fail_never_played_are_said() {
    let d = program("match", PLAN);
    let (code, out, err) = leash_in(&d, &["test", ".", "--coverage", "yes", "--holes", "off"]);
    assert_eq!(code, 0, "{out}{err}");
    let arm = line_of(PLAN, "\"question\" =>");
    assert!(
        out.contains(&format!(
            "main.leash:{arm}  branch `match` arm `kind is \"question\"`: never matched"
        )),
        "{out}"
    );
    // The arms the tests took are not said.
    assert!(!out.contains("kind is \"bug\""), "{out}");
    assert!(!out.contains("kind is _"), "{out}");
    let task = line_of(PLAN, "task draft");
    assert!(
        out.contains(&format!(
            "main.leash:{task}  branch `on fail` of task `draft`: no attempt was refused or failed"
        )),
        "{out}"
    );
    let ask = line_of(PLAN, "ask owner");
    assert!(
        out.contains(&format!(
            "main.leash:{ask}  branch ask `ok`: never answered no"
        )),
        "{out}"
    );
    let stop = line_of(PLAN, "if i == \"stop\"");
    assert!(
        out.contains(&format!("main.leash:{stop}  branch `break`: never hit")),
        "{out}"
    );
    // A loop entered by one test is not said.
    assert!(!out.contains("never had an item"), "{out}");
    // Seven steps (task, two `say` of the `if`, three of the `match`, the
    // ask), six played; eleven branches, six taken.
    assert!(
        out.contains("main  steps 6/7  branches 6/11  66.6%"),
        "{out}"
    );
    assert!(
        out.contains("total: steps 6/7, branches 6/11, 66.6% of the plan"),
        "{out}"
    );
}

#[test]
fn a_loop_never_entered_is_said() {
    let d = program("loop", PLAN);
    let (_, out, _) = leash_in(
        &d,
        &[
            "test",
            ".",
            "--filter",
            "big bug",
            "--coverage",
            "yes",
            "--holes",
            "off",
        ],
    );
    let at = line_of(PLAN, "for i in items");
    assert!(
        out.contains(&format!(
            "main.leash:{at}  branch `for i in ...`: never had an item"
        )),
        "{out}"
    );
}

#[test]
fn every_step_and_branch_played_is_the_whole_plan() {
    let src = format!("{PLAN}{THE_REST}");
    let d = program("whole", &src);
    let (code, out, err) = leash_in(
        &d,
        &[
            "test",
            ".",
            "--coverage",
            "yes",
            "--coverage-min",
            "100",
            "--holes",
            "off",
        ],
    );
    assert_eq!(code, 0, "{out}{err}");
    assert!(
        out.contains("main  steps 7/7  branches 11/11  100.0%"),
        "{out}"
    );
    assert!(
        out.contains("total: steps 7/7, branches 11/11, 100.0% of the plan"),
        "{out}"
    );
    assert!(!out.contains("never"), "{out}");
}

#[test]
fn coverage_min_fails_the_command_under_the_threshold() {
    let d = program("min", PLAN);
    let (code, out, err) = leash_in(&d, &["test", ".", "--coverage-min", "90", "--holes", "off"]);
    assert_eq!(code, 1, "{out}{err}");
    assert!(
        err.contains("coverage 66.6% is under --coverage-min 90"),
        "{err}"
    );
    // The coverage is said, without `--coverage yes`.
    assert!(out.contains("total: steps 6/7"), "{out}");

    let (code, out, err) = leash_in(&d, &["test", ".", "--coverage-min", "60", "--holes", "off"]);
    assert_eq!(code, 0, "{out}{err}");
    let (code, _, _) = leash_in(&d, &["test", ".", "--coverage-min", "0", "--holes", "off"]);
    assert_eq!(code, 0);

    // Not a percentage: refused, and nothing is played.
    for bad in ["101", "ninety", "-3"] {
        let (code, out, err) = leash_in(&d, &["test", ".", "--coverage-min", bad]);
        assert_ne!(code, 0, "{bad}: {out}");
        assert!(
            err.contains("--coverage-min takes a percentage from 0 to 100"),
            "{bad}: {err}"
        );
    }
    let (code, _, err) = leash_in(&d, &["test", ".", "--coverage", "lines"]);
    assert_ne!(code, 0);
    assert!(
        err.contains("--coverage takes `yes`, `json` or `no`"),
        "{err}"
    );

    // A failed test fails the command whatever the coverage.
    let broken = program(
        "min-broken",
        &PLAN.replace(
            "expect done\n}\n\ntest \"big other\"",
            "expect failed\n}\n\ntest \"big other\"",
        ),
    );
    let (code, out, _) = leash_in(
        &broken,
        &["test", ".", "--coverage-min", "0", "--holes", "off"],
    );
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("FAIL  big bug"), "{out}");
}

#[test]
fn the_json_report_is_alone_on_stdout_with_numbers_for_each_workflow() {
    let d = program("json", PLAN);
    let (code, out, err) = leash_in(&d, &["test", ".", "--coverage", "json"]);
    assert_eq!(code, 0, "{out}{err}");
    // The tests are said on stderr; stdout is the report alone.
    assert!(err.contains("3 test(s), 0 failed"), "{err}");
    let report: Value = serde_json::from_str(&out).unwrap_or_else(|e| panic!("{e}:\n{out}"));
    let wf = &report["workflows"][0];
    assert_eq!(wf["workflow"], "main");
    assert_eq!(
        wf["file"].as_str().unwrap().rsplit('/').next(),
        Some("main.leash")
    );
    assert_eq!(wf["line"], line_of(PLAN, "workflow main"));
    assert_eq!(wf["played"], true);
    assert_eq!(wf["steps"]["covered"], 6);
    assert_eq!(wf["steps"]["total"], 7);
    assert_eq!(wf["branches"]["covered"], 6);
    assert_eq!(wf["branches"]["total"], 11);
    assert_eq!(wf["percent"], 66.6);
    let missed = wf["missed"].as_array().unwrap();
    assert_eq!(missed.len(), 1 + 5);
    assert!(missed.iter().any(|m| m["kind"] == "branch"
        && m["line"] == line_of(PLAN, "\"question\" =>")
        && m["what"].as_str().unwrap().contains("never matched")));
    assert_eq!(report["total"]["percent"], 66.6);
    assert_eq!(report["total"]["steps"]["total"], 7);
    assert_eq!(report["program"], ".");
    assert_eq!(report["tests"], 3);

    // The same, twice: nothing in it changes from one run to the next.
    let (_, again, _) = leash_in(&d, &["test", ".", "--coverage", "json"]);
    assert_eq!(out, again);

    // To a file, with the text on stdout as `--coverage yes` says it.
    let (code, out, err) = leash_in(
        &d,
        &["test", ".", "--coverage-out", "cov.json", "--holes", "off"],
    );
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("total: steps 6/7"), "{out}");
    let file: Value =
        serde_json::from_str(&std::fs::read_to_string(d.join("cov.json")).unwrap()).unwrap();
    assert_eq!(file["workflows"][0]["steps"]["total"], 7);
}

#[test]
fn the_welcome_example_is_covered_but_for_a_no_to_its_question() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let (code, out, err) = leash_in(root, &["test", "examples/welcome", "--coverage", "yes"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("1 test(s), 0 failed"), "{out}");
    assert!(
        out.contains("welcome  steps 3/3  branches 1/2  80.0%  (examples/welcome/main.leash:14)"),
        "{out}"
    );
    assert!(
        out.contains("examples/welcome/main.leash:28  branch ask `ok`: never answered no"),
        "{out}"
    );
    let (code, _, err) = leash_in(root, &["test", "examples/welcome", "--coverage-min", "80"]);
    assert_eq!(code, 0, "{err}");
    let (code, _, err) = leash_in(root, &["test", "examples/welcome", "--coverage-min", "81"]);
    assert_eq!(code, 1, "{err}");
}

#[test]
fn a_workflow_no_test_plays_counts_against_the_total() {
    let src = format!(
        "{PLAN}\nworkflow spare() -> Text {{\n  agent: a\n  task idle -> t: Text {{ goal: \"x\" ensure t.len > 0 }}\n  return t\n}}\n"
    );
    let d = program("spare", &src);
    let (_, out, _) = leash_in(&d, &["test", ".", "--coverage", "yes", "--holes", "off"]);
    assert!(out.contains("spare  steps 0/1"), "{out}");
    assert!(out.contains("no test plays it"), "{out}");
    assert!(out.contains("total: steps 6/8"), "{out}");
}

#[test]
fn a_continue_hit_and_a_workflow_run_from_another_are_covered() {
    let src = r#"agent a { provider: http url: "http://agent.invalid" }
use roles { owner }

workflow inner(x: Int) -> Int {
  agent: a
  if x > 1 { say "more than one" }
  return x
}

workflow main() -> Text {
  agent: a
  let out = for n in [1, 2, 3] {
    if n == 2 { continue }
    run inner(x: n) -> got
    yield got
  }
  return "{out}"
}

test "the second is passed over" {
  run main() as owner
  expect result == "[1,3]"
}
"#;
    let d = program("continue", src);
    let (code, out, err) = leash_in(&d, &["test", ".", "--coverage", "yes", "--holes", "off"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(
        out.contains("inner  steps 1/1  branches 2/2  100.0%"),
        "{out}"
    );
    assert!(
        out.contains("main   steps 1/1  branches 4/4  100.0%"),
        "{out}"
    );
}

#[test]
fn a_workspace_is_filtered_and_covered_member_by_member() {
    let base = std::env::temp_dir().join(format!("leash-coverage-{}-ws", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let (code, out, err) = leash_in(&base, &["new", "--workspace", "shop"]);
    assert_eq!(code, 0, "{out}{err}");
    let (code, out, err) = leash_in(
        &base,
        &["test", "shop", "--coverage", "yes", "--filter", "review"],
    );
    assert_eq!(code, 0, "{out}{err}");
    assert!(
        out.contains("1 test(s) in 2 member(s), 0 failed, 1 filtered out"),
        "{out}"
    );
    assert!(out.contains("editor: coverage of the plan"), "{out}");
    assert!(out.contains("the whole workspace: "), "{out}");
    let (code, out, err) = leash_in(&base, &["test", "shop", "--coverage", "json"]);
    assert_eq!(code, 0, "{out}{err}");
    let report: Value = serde_json::from_str(&out).unwrap_or_else(|e| panic!("{e}:\n{out}"));
    assert_eq!(report["members"].as_array().map(Vec::len), Some(2));
    assert!(report["total"]["percent"].is_number(), "{report}");
}
