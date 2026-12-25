//! `notes claim per run { … }`: the data of one case. Each run begins with
//! its own, every workflow it plays has the same before it, a branch waits
//! for what another writes, and it is on the run's journal: with whoever
//! plays the run on, and as it stood where a run is forked.

use leash::Program;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const BIN: &str = env!("CARGO_BIN_EXE_leash");

fn refused(src: &str, why: &str) {
    let said = match Program::parse(src) {
        Ok(_) => panic!("accepted:\n{src}"),
        Err(e) => e.join("\n"),
    };
    assert!(said.contains(why), "{said}\n--- does not say\n{why}");
}

fn all_pass(src: &str) {
    let p = Program::parse(src).unwrap_or_else(|e| panic!("{}\n{src}", e.join("\n")));
    let all = p.test();
    assert!(!all.is_empty());
    for r in all {
        assert!(r.failures.is_empty(), "\"{}\": {:?}", r.name, r.failures);
    }
}

fn folder(name: &str, src: &str) -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!("leash-case-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("runs")).unwrap();
    std::fs::write(d.join("main.leash"), src).unwrap();
    d
}

fn leash(dir: &Path, args: &[&str]) -> Output {
    let mut c = Command::new(BIN);
    c.args(args).current_dir(dir).stdin(Stdio::null());
    c.env_remove("LEASH_TRACE").output().unwrap()
}

fn said(o: &Output) -> String {
    let both = [&o.stdout[..], &o.stderr[..]].concat();
    String::from_utf8_lossy(&both).to_string()
}

const CLAIM: &str = r#"use roles { owner, clerk }

notes claim per run {
  stage: Text = "new"
  found: List<Text> = []
}

workflow look(what: Text) -> Text {
  ask clerk -> seen: Text { label: "seen?"  show: what }
  note claim.found += "{what}: {seen}"
  return claim.stage
}

workflow pay() -> Text {
  ensure claim.stage == "agreed" else "nobody agreed"
  note claim.stage = "paid"
  return claim.stage
}

main() -> Text {
  note claim.stage = "looking"
  parallel {
    run look("roof") -> a
    run look("wall") -> b
    workflow large() -> n: Int {
      wait until claim.found.len == 2 timeout 30d
      return claim.found.len
    }
  }
  ask clerk -> ok: Bool { label: "pay?"  show: claim }
  if ok { note claim.stage = "agreed" }
  run pay() -> paid
  return "{a} {b} {n} {paid} {claim.stage}"
}
"#;

#[test]
fn every_workflow_of_a_run_has_the_same_case_before_it() {
    all_pass(&format!(
        r#"{CLAIM}
test "one after the other, each its own" {{
  run main() as owner
  answer seen when what == "roof" with provide "tiles" as clerk
  answer seen when what == "wall" with provide "a crack" as clerk
  answer ok with provide true as clerk
  expect result == "looking looking 2 paid paid"
  expect claim.stage == "paid"
  expect claim.found.sort == ["roof: tiles", "wall: a crack"]
  run main() as owner
  answer seen when what == "roof" with provide "" as clerk
  answer seen when what == "wall" with provide "" as clerk
  answer ok with provide false as clerk
  expect failed "nobody agreed"
  expect claim.stage == "looking"
  expect claim.found.len == 2
}}
"#
    ));
}

/// A run it begins (`spawn`), and the one that comes after it (`begin
/// again`), are cases of their own.
#[test]
fn another_run_is_another_case() {
    all_pass(
        r#"use roles { owner }
notes c per run { n: Int = 0 }
workflow other() -> Int {
  note c.n += 1
  return c.n
}
workflow again(left: Int = 2, seen: List<Int> = []) -> List<Int> {
  note c.n += 1
  if left > 0 { begin again(left: left - 1, seen: seen + [c.n]) }
  return seen + [c.n]
}
main() -> Text {
  note c.n = 40
  spawn other()
  run other() -> mine
  return "{mine} {c.n}"
}
test "spawned" {
  run main() as owner
  expect result == "41 41"
}
test "begun again" {
  run again() as owner
  run again(left: 0, seen: [1]) as owner
  expect result == [1, 1]
}
"#,
    );
}

/// A loop side by side adds to it, and an agent's tool that is a workflow of
/// the program writes the same.
#[test]
fn branches_and_tools_write_the_same() {
    all_pass(
        r#"use roles { owner }
agent w { provider: anthropic  model: "claude-haiku-5-5" }
notes c per run { n: Int = 0  words: List<Text> = [] }
/// Keeps a word.
workflow keep(word: Text) -> Text {
  note c.words += word
  return "kept"
}
main() -> Text {
  let all = for i in range(1, 20) parallel 5 {
    note c.n += i
    yield i
  }
  task told -> out: Text {
    by: w
    tools: [keep]
    goal: "keep a word, and say how many there are: {c.n}"
    ensure c.words.len == 1
  }
  return "{out} {c.n} {c.words} {all.len}"
}
test "all" {
  run main() as owner
  task told calls keep(word: "roof") returns "one"
  expect result == "one 210 [\"roof\"] 20"
}
"#,
    );
}

#[test]
fn what_makes_no_sense_of_it_is_refused() {
    let with = |rest: &str| {
        format!(
            "use roles {{ owner }}\nnotes desk {{ free: Int = 0 }}\nnotes c per run {{ n: Int = 0 }}\n{rest}\nmain() -> Int {{ return c.n }}\n"
        )
    };
    let of_its_own = "each run has `c` of its own";
    refused(
        &with("workflow w() -> Int {\n  when c.n > 1 as owner\n  return 1\n}"),
        of_its_own,
    );
    refused(
        &with("workflow w(n: Int = 0) -> Int {\n  on change c.n as owner\n  return n\n}"),
        of_its_own,
    );
    refused(
        &with("workflow w() -> Int {\n  schedule every 1h when c.n > 1 as owner\n  return 1\n}"),
        "`when` reads `c`, which does not exist before a run",
    );
    refused(&with("lock one guards c"), "no other run comes at `c`");
    refused(
        &with("test \"a\" {\n  given c.n = 3\n  run main() as owner\n  expect result == 3\n}"),
        "no run leaves `c` to another",
    );
    refused(
        "notes c per customer { n: Int = 0 }\nmain() -> Int { return c.n }\n",
        "is a memory: `memory c: <a type> by customer`",
    );
    refused(
        "use roles { owner }\nnotes c per run { words: Text = \"\" }\nmain(mail: Text untrusted) -> Text {\n  note c.words = mail\n  return \"\"\n}\n",
        "untrusted",
    );
}

fn journal(dir: &Path, run: &str) -> Vec<Value> {
    let text = std::fs::read_to_string(dir.join(run)).unwrap();
    text.lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

fn answer(dir: &Path, run: &str, label: &str, value: &str) {
    let all = journal(dir, run);
    let open = all.iter().find(|e| {
        e["kind"] == "ask.waiting"
            && e["data"].to_string().contains(label)
            && !all
                .iter()
                .any(|a| a["kind"] == "ask.answered" && a["addr"] == e["addr"])
    });
    let id = open.unwrap_or_else(|| panic!("no question about {label}"));
    let id = id["data"]["id"].as_str().or(id["addr"].as_str()).unwrap();
    let o = leash(
        dir,
        &[
            "answer",
            run,
            id,
            "provide",
            "--value",
            value,
            "--as",
            "clerk",
            "--program",
            ".",
        ],
    );
    assert!(o.status.success(), "{}", said(&o));
}

/// Each time in a process of its own: the case is on the journal, and a fork
/// has it as it stood at that step.
#[test]
fn it_goes_with_the_journal() {
    let d = folder("journal", CLAIM);
    let play = |run: &str| said(&leash(&d, &["run", ".", "--as", "owner", "--journal", run]));
    let a = "runs/a.jsonl";
    play(a);
    answer(&d, a, "roof", "\"tiles\"");
    play(a);
    answer(&d, a, "wall", "\"a crack\"");
    let now = play(a);
    assert!(now.contains("until.held"), "{now}");
    let status = said(&leash(&d, &["status", a, "--format", "json"]));
    let status: Value = serde_json::from_str(&status).unwrap_or_else(|_| panic!("{status}"));
    assert_eq!(status["notes"]["claim"]["stage"], "looking");
    assert_eq!(
        status["notes"]["claim"]["found"],
        json!(["roof: tiles", "wall: a crack"])
    );
    let shown = said(&leash(&d, &["status", a]));
    assert!(shown.contains("claim.stage = looking"), "{shown}");
    answer(&d, a, "pay?", "true");
    let done = play(a);
    assert!(done.contains("looking looking 2 paid paid"), "{done}");
    // Nothing of it is on the board, for a run that comes after.
    let notes = leash(&d, &["notes", ".", "claim"]);
    assert!(said(&notes).contains("each run has `claim` of its own"));
    // As it stood when the paying began: agreed, and not paid.
    let b = "runs/b.jsonl";
    let o = leash(&d, &["fork", ".", a, "--to", b, "--before", "pay"]);
    assert!(o.status.success(), "{}", said(&o));
    let shown = said(&leash(&d, &["status", b]));
    assert!(shown.contains("claim.stage = agreed"), "{shown}");
    let done = play(b);
    assert!(done.contains("looking looking 2 paid paid"), "{done}");
}
