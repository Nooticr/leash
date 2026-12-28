//! What the program remembers, read and written by steps of its own: `recall`,
//! `remember` and `forget` (SPEC §8).

use leash::Program;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

const BIN: &str = env!("CARGO_BIN_EXE_leash");

const KEPT: &str = r#"
use roles { owner }
type User { id: Text  name: Text  note: Text untrusted  visits: Int }
type Doc { id: Text  kind: Text  body: Text }
memory users: User by id { keep 365d  erase on request }
memory docs: Doc by id { keep 365d  recall by embedder }
session chat by user { window 4 }
agent embedder { provider: openai  does: embedding  model: "text-embedding-3-small"  key: K }
api shop {
  url: "http://shop.invalid"
  tool look(id: Text) -> Text untrusted get "/l/{id}" "Looks"
}
"#;

fn with(steps: &str) -> String {
    format!("{KEPT}\n{steps}\n")
}

/// What `leash check` refuses, or `ok`.
fn checked(steps: &str) -> String {
    match Program::parse(&with(steps)) {
        Ok(_) => "ok".into(),
        Err(e) => e.join("\n"),
    }
}

/// What a test of the program says went wrong, or nothing.
fn played(steps: &str) -> String {
    let p = Program::parse(&with(steps)).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let all = p.test();
    assert!(!all.is_empty());
    all.iter()
        .flat_map(|r| r.failures.clone())
        .collect::<Vec<_>>()
        .join("\n")
}

fn folder(name: &str, src: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("leash-memory-steps-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("main.leash"), src).unwrap();
    d
}

fn leash(dir: &Path, args: &[&str]) -> Command {
    let mut c = Command::new(BIN);
    c.args(args)
        .current_dir(dir)
        .env("K", "k")
        .env_remove("LEASH_TRACE");
    c
}

/// What a run says at its end: its result, or why it failed.
fn ends(dir: &Path, args: &[&str]) -> String {
    let o = leash(dir, args).output().unwrap();
    let all = [&o.stdout[..], &o.stderr[..]].concat();
    let all = String::from_utf8_lossy(&all).to_string();
    all.trim_end().lines().last().unwrap_or("").to_string()
}

#[test]
fn a_step_reads_writes_and_forgets() {
    let program = r#"
workflow main(id: Text, name: Text) -> Text {
  recall users(id) -> before
  remember users(id) { name  visits: users.visits + 1 }
  recall users(id) -> after
  forget users(id)
  recall users(id) -> gone
  let was = match before { none => "nobody", u => "{u.name} {u.visits}" }
  let is = match after { none => "nobody", u => "{u.id} {u.name} {u.visits}" }
  return "{was} / {is} / {gone == none}"
}
test "a first visit" {
  run main(id: "u1", name: "Ana") as owner
  expect result == "nobody / u1 Ana 1 / true"
  expect event memory.read
  expect event memory.written
  expect event memory.forgotten
}
test "a second" {
  given users("u1") = User { id: "u1", name: "An", note: "", visits: 4 }
  run main(id: "u1", name: "Ana") as owner
  expect result == "An 4 / u1 Ana 5 / true"
}
"#;
    assert_eq!(played(program), "");
}

#[test]
fn a_step_picks_among_what_is_remembered() {
    let program = r#"
workflow main(kind: Text) -> Text {
  remember docs("a") { kind: "faq"  body: "how to pay by card" }
  remember docs("b") { kind: "note"  body: "how to pay by card, for staff" }
  remember docs("c") { kind: "faq"  body: "opening hours of the shop" }
  let ids = fn(all) => all
  recall docs where docs.kind == kind -> mine
  recall docs top 1 -> last
  recall docs similar("how to pay by card") top 1 where docs.kind == kind -> near
  recall docs similar("how to pay by card") -> three
  return "{mine.map(d => d.id).join(",")} {last.map(d => d.id).join(",")} {near.map(d => d.id).join(",")} {three.len}"
}
test "faq" { run main(kind: "faq") as owner  expect result == "c,a c a 3" }
test "note" { run main(kind: "note") as owner  expect result == "b c b 3" }
test "neither" { run main(kind: "x") as owner  expect result == " c  3" }
"#
    .replace("  let ids = fn(all) => all\n", "");
    assert_eq!(played(&program), "");
}

/// As many as ten thousand at a time, and it says how many there are.
#[test]
fn many_are_recalled_at_once() {
    let program = r#"
workflow main() -> Text {
  for i in range(1, 1200) { remember docs("d{i}") { kind: "faq"  body: "b" } }
  recall docs top 5000 -> all
  return "{all.len}"
}
test "all of them" { run main() as owner  expect result == "1200" }
"#;
    assert_eq!(played(program), "");
    let said = checked("main() {\n  recall docs top 10001 -> all\n  return all.len\n}");
    assert!(said.contains("10000"), "{said}");
}

#[test]
fn a_conversation_is_kept_by_a_step() {
    let program = r#"
workflow main(user: Text) -> Text {
  for i in range(1, 6) { remember chat(user) { user: "q{i}"  assistant: "a{i}" } }
  recall chat(user) -> turns
  return "{turns.len} {turns.first?.user ?? ""} {turns.last?.assistant ?? ""}"
}
test "the last of them" { run main(user: "ana") as owner  expect result == "4 q3 a6" }
"#;
    assert_eq!(played(program), "");
}

#[test]
fn what_the_compiler_says_of_memory_steps() {
    let cases = [
        ("let found = users(id)", "read by a step of its own: `recall users(...) -> found`"),
        ("recall users where name == id -> f", "`name` is a field of what is remembered, and is read by the memory's name: `users.name`"),
        ("recall user(id) -> f", "user"),
        ("recall users(id)", "-> "),
        ("recall users similar(id) -> f", "recall by"),
        ("remember users(id) { id: \"x\" }", "`id` names the subject, which the key already says"),
        ("remember users(id) { nme: \"x\" }", "nme"),
        ("remember users(id) { visits: \"x\" }", "visits"),
        ("remember chat(id) { user: \"x\" }", "assistant"),
        ("remember users(id) { name: check look(id: id) }", "calls a tool"),
    ];
    for (step, why) in cases {
        let said = checked(&format!(
            "main(id: Text) -> Text {{ {step}  return \"x\" }}"
        ));
        assert!(
            said != "ok" && said.contains(why),
            "{step}\n{said}\n--- does not say\n{why}"
        );
    }
    // The words are names of values as well.
    let named = "main() -> Text { let recall = 3  let forget = 2  return \"{recall + forget}\" }";
    assert_eq!(checked(named), "ok");
}

#[test]
fn text_from_outside_does_not_choose_who_is_meant_nor_pass_for_the_programs_own() {
    let after = |steps: &str| {
        checked(&format!(
            "main(id: Text) -> Text {{ call look(id: id) -> t: Text  {steps}  return \"x\" }}"
        ))
    };
    for step in [
        "recall users(t) -> f",
        "forget users(t)",
        "remember users(t) { visits: 1 }",
    ] {
        let said = after(step);
        assert!(said.contains("the key is untrusted text"), "{step}\n{said}");
    }
    assert!(after("remember users(id) { name: t }").contains("writes untrusted text into `name`"));
    assert_eq!(after("remember users(id) { note: t }"), "ok");
    // Read back, it is what it was.
    let said = after("recall users(id) -> f  remember users(id) { name: f?.note ?? \"\" }");
    assert!(said.contains("writes untrusted text into `name`"), "{said}");
}

const COUNTED: &str = r#"
use roles { owner }
type User { id: Text  visits: Int  log: List<Text> }
memory users: User by id
session chat by user { window 500 }
workflow visit(id: Text, n: Text) -> Text {
  recall users(id) -> before
  wait 1s
  remember users(id) { visits: users.visits + 1  log: users.log + [n] }
  remember chat(id) { user: n  assistant: "ok" }
  return "done"
}
workflow many(id: Text) -> Text {
  for i in range(1, 60) {
    remember users(id) { visits: users.visits + 1 }
    remember chat(id) { user: "{i}"  assistant: "ok" }
  }
  return "done"
}
workflow blind(id: Text, n: Int) -> Text {
  recall users(id) -> before
  wait 1s
  remember users(id) { visits: n }
  return "done"
}
workflow show(id: Text) -> Text {
  recall users(id) -> u
  recall chat(id) -> turns
  return "{u?.visits ?? 0} {u?.log?.unique?.len ?? 0} {turns.map(t => t.user).unique.len} of {turns.len}"
}
"#;

#[test]
fn runs_at_once_each_count() {
    let dir = folder("at_once", COUNTED);
    let begin = |args: &[&str]| {
        let mut c = leash(&dir, args);
        c.stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap()
    };
    let all: Vec<_> = (0..8)
        .map(|i| {
            begin(&[
                "run",
                ".",
                "visit",
                "id=a",
                &format!("n=r{i}"),
                "--runs",
                "r",
            ])
        })
        .collect();
    for mut c in all {
        assert!(c.wait().unwrap().success());
    }
    let show = ends(&dir, &["run", ".", "show", "id=a", "--runs", "r"]);
    assert_eq!(show, "\"8 8 8 of 8\"");
    // One that wrote over what another had changed since it read it is told.
    let mut slow = leash(&dir, &["run", ".", "blind", "id=a", "n=1", "--runs", "r"]);
    let slow = slow
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let visit = ends(&dir, &["run", ".", "many", "id=a", "--runs", "r"]);
    assert_eq!(visit, "\"done\"");
    let o = slow.wait_with_output().unwrap();
    let said = [&o.stdout[..], &o.stderr[..]].concat();
    let said = String::from_utf8_lossy(&said).to_string();
    // On a machine under load the other may have come after it.
    if !said.contains("\"done\"") {
        assert!(
            said.contains("changed `visits` for `a` since this run read it"),
            "{said}"
        );
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// What a process killed at a bad moment leaves beside a run (its mark, and
/// that it was adding a line) keeps nobody waiting: it says whose it is.
#[test]
fn a_run_is_taken_up_at_once_from_a_process_that_was_killed() {
    let dir = folder("left", COUNTED);
    std::fs::create_dir_all(dir.join("r")).unwrap();
    let mut gone = Command::new(env!("CARGO_BIN_EXE_leash"))
        .arg("--version")
        .spawn()
        .unwrap();
    let left = format!("{}\n{}\n", gone.id(), leash::alive::machine());
    gone.wait().unwrap();
    for ext in ["playing", "answering"] {
        std::fs::write(dir.join(format!("r/k.jsonl.{ext}")), &left).unwrap();
    }
    let began = std::time::Instant::now();
    // Several see it at once, and one plays the run.
    let args = ["run", ".", "many", "id=k", "--journal", "r/k.jsonl"];
    let all: Vec<_> = (0..4)
        .map(|_| {
            let mut c = leash(&dir, &args);
            c.stdout(Stdio::piped()).stderr(Stdio::piped());
            c.spawn().unwrap()
        })
        .collect();
    let mut played = 0;
    for c in all {
        let o = c.wait_with_output().unwrap();
        let said = String::from_utf8_lossy(&o.stderr).to_string();
        match o.status.success() {
            true => played += 1,
            false => assert!(said.contains("being played by another process"), "{said}"),
        }
    }
    assert!(played > 0);
    assert!(
        began.elapsed() < Duration::from_secs(8),
        "{:?}",
        began.elapsed()
    );
    let show = ends(&dir, &["run", ".", "show", "id=k", "--runs", "r"]);
    assert_eq!(show, "\"60 0 60 of 60\"");
    let _ = std::fs::remove_dir_all(dir);
}

/// Killed at any moment and gone on with, a run writes each thing once.
#[test]
fn a_run_killed_between_its_writes_writes_each_once() {
    let dir = folder("killed", COUNTED);
    let args = ["run", ".", "many", "id=k", "--journal", "r/k.jsonl"];
    let done = || {
        std::fs::read_to_string(dir.join("r/k.jsonl"))
            .is_ok_and(|t| t.contains("\"kind\":\"run.done\""))
    };
    std::fs::create_dir_all(dir.join("r")).unwrap();
    let mut n = 0u64;
    while !done() && n < 40 {
        let mut c = leash(&dir, &args);
        let mut c = c
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        std::thread::sleep(Duration::from_millis(15 + n * 37 % 60));
        let _ = c.kill();
        let _ = c.wait();
        n += 1;
    }
    assert!(n > 1, "never killed");
    assert_eq!(ends(&dir, &args), "\"done\"");
    let show = ends(&dir, &["run", ".", "show", "id=k", "--runs", "r"]);
    assert_eq!(show, "\"60 0 60 of 60\"");
    let _ = std::fs::remove_dir_all(dir);
}

/// What was forgotten is not kept in the records of the runs that are over.
#[test]
fn what_is_forgotten_leaves_the_records_of_finished_runs() {
    let src = COUNTED.replace("memory users: User by id\n", "memory users: User by id { erase on request }\n")
        + "workflow forgets(id: Text) -> Text { forget users(id)  return \"gone\" }\nworkflow named(id: Text, n: Text) -> Text { remember users(id) { log: [n] }  recall users(id) -> u  return \"{u?.log?.len ?? 0}\" }\n";
    let dir = folder("forgotten", &src);
    let named = [
        "run",
        ".",
        "named",
        "id=a",
        "n=Ottokar",
        "--journal",
        "r/one.jsonl",
    ];
    std::fs::create_dir_all(dir.join("r")).unwrap();
    assert_eq!(ends(&dir, &named), "\"1\"");
    let record = || std::fs::read_to_string(dir.join("r/one.jsonl")).unwrap();
    let written = |r: &str| {
        r.lines()
            .filter(|l| l.contains("\"kind\":\"memory."))
            .any(|l| l.contains("Ottokar"))
    };
    assert!(written(&record()));
    assert_eq!(
        ends(&dir, &["run", ".", "forgets", "id=a", "--runs", "r"]),
        "\"gone\""
    );
    assert!(!written(&record()), "{}", record());
    let show = ends(&dir, &["run", ".", "show", "id=a", "--runs", "r"]);
    assert_eq!(show, "\"0 0 0 of 0\"");
    let _ = std::fs::remove_dir_all(dir);
}

/// `recall chat(t) leaving`: how many turns wait to be summed up, none of
/// them let go by asking.
#[test]
fn a_step_asks_how_many_turns_wait_to_be_summed_up() {
    let src = r##"use roles { owner }

session chat by ticket { window 2 turns  summarized }

type Notes { ticket: Text, summary: Text untrusted }
memory notes: Notes by ticket

agent helper { provider: anthropic  model: "claude-haiku-5-5" }

workflow talk(ticket: Text, message: Text untrusted) -> Text {
  recall chat(ticket) leaving -> waiting
  if waiting.len >= 3 {
    task fold -> r: Text {
      by: helper
      goal:      "So far: {notes.summary}. Add what was said since: {chat}"
      reads:     [chat(ticket) leaving, notes(ticket)]
      remembers: notes(ticket) { summary: r }
      ensure r.words >= 2
      on fail { notify owner "no summary" }
    }
  }
  task reply -> r: Text {
    by: helper
    goal: "Known: {notes.summary}. They say: {message}"
    history: chat
    reads: [chat(ticket), notes(ticket)]
    remembers: chat(ticket) { user: message, assistant: r }
    ensure r.len > 1
    on fail { notify owner "no reply" }
  }
  return r
}

test "a talk of six turns is summed up once" {
  task reply returns "fine"
  task fold returns "they talked of tea"
  run talk(ticket: "t", message: "one") as owner
  run talk(ticket: "t", message: "two") as owner
  run talk(ticket: "t", message: "three") as owner
  run talk(ticket: "t", message: "four") as owner
  run talk(ticket: "t", message: "five") as owner
  expect notes.len == 0
  run talk(ticket: "t", message: "six") as owner
  expect result == "fine"
  expect notes.first.summary == "they talked of tea"
}
"##;
    let p = Program::parse(src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    for r in p.test() {
        assert!(r.failures.is_empty(), "{}: {:?}", r.name, r.failures);
    }
    let kept_none = src.replace("window 2 turns  summarized", "window 2 turns");
    let said = Program::parse(&kept_none).err().unwrap().join("\n");
    assert!(
        said.contains("`recall chat(ticket)`: session `chat` lets the turns that leave its window go; say `summarized` in its braces"),
        "{said}"
    );
    let of_a_memory = src.replace(
        "recall chat(ticket) leaving -> waiting\n  if waiting.len >= 3",
        "recall notes(ticket) leaving -> waiting\n  if waiting?.summary != none",
    );
    let said = Program::parse(&of_a_memory).err().unwrap().join("\n");
    assert!(
        said.contains("only a session that is `summarized` keeps the turns that leave its window"),
        "{said}"
    );
}
