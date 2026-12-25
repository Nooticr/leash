//! A program that moves work people have: a question that is open beside the
//! step, or an item of a queue, given back (`release`), handed to somebody
//! else (`pass ... to`), or begun again from the start (`restart`); and the
//! same moves by time, with the draft dropped (`fresh`).

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const BIN: &str = env!("CARGO_BIN_EXE_leash");

const STAFF: &str = r#"[{"name":"ana","role":"clerk","under":"max"},{"name":"ben","role":"clerk","under":"max"},{"name":"cy","role":"clerk","under":"max"},{"name":"max","role":"manager","under":""},{"name":"olga","role":"owner","under":""}]"#;

const ONE: &str = r##"use roles { owner, clerk, manager }
type Staff { name: Text, role: Text, under: Text? }
import "staff.json" as staff: List<Staff>
people: staff
type Job { id: Text, what: Text }
queue jobs: Job by id for clerk, manager
queue timed: Job by id for clerk release fresh after 2h
type Change { id: Text, how: Text }
signal changed: Change

workflow check(id: Text) -> Text {
  race {
    ask clerk -> fine: Text { label: "Fine?"  show: id }
    return "{fine} by {work(fine).who}"
  } or {
    repeat up to 100 until over {
      wait for signal changed where c.id == id -> c
      if c.how == "release" { release fine "the case has changed" -> moved  notify owner "released {moved}" }
      if c.how == "fresh" { release fine fresh -> moved  notify owner "fresh {moved}" }
      if c.how == "restart" { restart fine "from the start" -> moved  notify owner "restart {moved}" }
      if c.how == "manager" { pass fine to manager fresh "yours" -> moved  notify owner "manager {moved}" }
      if c.how == "max" { pass fine to manager("max") -> moved  notify owner "max {moved}" }
      if c.how == "ben" { pass fine to "ben" "you know them" -> moved  notify owner "ben {moved}" }
      if c.how == "nobody" { pass fine to "zed" -> moved }
      let over = c.how == "over"
    }
    return "never"
  }
}
workflow put(id: Text) -> Text { let j = Job { id: id, what: "x" }  add jobs j "to do"  add timed j "to do"  return "put" }
workflow act(id: Text, how: Text) -> Text {
  let j = Job { id: id, what: "x" }
  if how == "release" { release jobs j "the store called" -> m  return "{m}" }
  if how == "fresh" { release jobs j fresh -> m  return "{m}" }
  if how == "restart" { restart jobs j -> m  return "{m}" }
  if how == "manager" { pass jobs j to manager -> m  return "{m}" }
  if how == "ben" { pass jobs j to "ben" "yours" -> m  return "{m}" }
  if how == "close" { close jobs j done "seen to" anyway }
  if how == "strict" { close jobs j done "seen to" }
  return "closed"
}

test "given back, whoever has it" {
  run check(id: "1") as owner who olga
  answer fine with claim as clerk who ana
  signal changed(Change { id: "1", how: "release" })
  expect notified owner "released true"
  answer fine with provide "yes" as clerk who ben
  expect result == "yes by ben"
  expect event ask.released
  expect event work.moved
}
test "nothing to give back" {
  run check(id: "1") as owner who olga
  signal changed(Change { id: "1", how: "release" })
  expect notified owner "released false"
  expect !event ask.released
}
test "to somebody else" {
  run check(id: "1") as owner who olga
  answer fine with claim as clerk who ana
  signal changed(Change { id: "1", how: "ben" })
  answer fine with provide "yes" as clerk who ana refused "ben has this question in hand"
  answer fine with provide "yes" as clerk who ben
  expect result == "yes by ben"
}
test "to a manager" {
  run check(id: "1") as owner who olga
  answer fine with claim as clerk who ana
  signal changed(Change { id: "1", how: "manager" })
  answer fine with provide "yes" as clerk who ana refused "manager"
  answer fine with provide "yes" as manager who max
  expect result == "yes by max"
}
test "to the one manager" {
  run check(id: "1") as owner who olga
  signal changed(Change { id: "1", how: "max" })
  answer fine with provide "yes" as manager who mia refused "max"
  answer fine with provide "yes" as manager who max
  expect result == "yes by max"
}
test "again from the start" {
  run check(id: "1") as owner who olga
  answer fine with claim as clerk who ana
  answer fine with draft "half" as clerk who ana
  signal changed(Change { id: "1", how: "restart" })
  answer fine with provide "yes" as clerk who ben refused "ana has this question in hand"
  answer fine with provide "yes" as clerk who ana
  expect result == "yes by ana"
  expect event ask.begun
}
test "to nobody there is" {
  run check(id: "1") as owner who olga
  signal changed(Change { id: "1", how: "nobody" })
  expect failed "nobody called `zed`"
}

test "an item given back" {
  run put(id: "1") as owner who olga
  take jobs "1" as clerk who ana
  run act(id: "1", how: "release") as owner who olga
  expect result == "true"
  take jobs "1" as clerk who ben
  run act(id: "1", how: "ben") as owner who olga
  expect result == "false"
}
test "an item for somebody else" {
  run put(id: "1") as owner who olga
  take jobs "1" as clerk who ana
  run act(id: "1", how: "ben") as owner who olga
  expect result == "true"
  close jobs "1" done "x" as clerk who ana refused "ben"
  close jobs "1" done "x" as clerk who ben
}
test "an item for the managers" {
  run put(id: "1") as owner who olga
  take jobs "1" as clerk who ana
  run act(id: "1", how: "manager") as owner who olga
  expect result == "true"
  take jobs "1" as clerk who ana refused "manager"
  take jobs "1" as manager who max
}
test "an item begun again" {
  run put(id: "1") as owner who olga
  run act(id: "1", how: "restart") as owner who olga
  expect result == "false"
  take jobs "1" as clerk who ana
  draft jobs "1" { state: "half" } as clerk who ana
  run act(id: "1", how: "restart") as owner who olga
  expect result == "true"
}
test "an item closed though ana has it" {
  run put(id: "1") as owner who olga
  take jobs "1" as clerk who ana
  run act(id: "1", how: "strict") as owner who olga
  expect failed "held by ana"
  run act(id: "1", how: "close") as owner who olga
  expect jobs.first.state == "done"
}
test "an item nobody has any more" {
  run act(id: "9", how: "release") as owner who olga
  expect result == "false"
}
test "two hours, and it is anybody's" {
  run put(id: "1") as owner who olga
  take timed "1" as clerk who ana
  later 1h
  take timed "1" as clerk who ben refused "ana"
  later 2h
  take timed "1" as clerk who ben
}
"##;

const TWO: &str = r##"use roles { owner, clerk, manager }
type Staff { name: Text, role: Text, under: Text? }
import "staff.json" as staff: List<Staff>
people: staff
type Change { id: Text, how: Text }
signal changed: Change

workflow many(ids: List<Text>) -> Text {
  let all = for id in ids parallel 4 {
    race {
      ask clerk -> fine: Text { label: "Fine?"  show: id }
      yield "{fine} by {work(fine).who}"
    } or {
      wait for signal changed where c.id == id timeout 30d -> c
      release fine "changed" -> moved
      notify owner "{id} {moved}"
      wait 9d
      yield "never"
    }
  }
  return all.join(", ")
}
workflow ahead(id: Text) -> Text {
  release fine -> none
  wait for signal changed where c.id == id timeout 30d -> c
  release fine "news" -> moved
  ask clerk("ana") -> fine: Text { label: "Fine?"  show: id  early: yes }
  return "{none} {moved} {fine} by {work(fine).who}"
}
workflow beside(id: Text) -> Text {
  parallel {
    ask clerk("ana") -> one: Text { label: "One"  show: id }
  } and {
    ask clerk("ana") -> two: Text { label: "Two"  show: id }
  } and {
      wait for signal changed where c.id == id timeout 30d -> c
      pass one to "ben"
      pass two to manager
  }
  return "{one} {work(one).who} {two} {work(two).who}"
}
workflow timed(id: Text) -> Text {
  ask clerk -> fine: Text { label: "Fine?"  show: id  release fresh after 2h  pass to manager fresh after 1d }
  return "{fine} by {work(fine).who}"
}
test "one of many" {
  run many(ids: ["a", "b"]) as owner who olga
  answer fine when id == "a" with claim as clerk who ana
  answer fine when id == "b" with claim as clerk who ana
  signal changed(Change { id: "b", how: "" })
  answer fine when id == "a" with provide "x" as clerk who ben refused "ana has this question in hand"
  answer fine when id == "b" with provide "y" as clerk who ben
  answer fine when id == "a" with provide "x" as clerk who ana
  expect result == "x by ana, y by ben"
  expect notified owner "b true"
}
test "one that is put early" {
  run ahead(id: "1") as owner who olga
  signal changed(Change { id: "1", how: "" })
  answer fine with provide "x" as clerk who ben
  expect result == "true false x by ben"
}
test "two beside" {
  run beside(id: "1") as owner who olga
  signal changed(Change { id: "1", how: "" })
  answer one with provide "x" as clerk who ben
  answer two with provide "y" as manager who max
  expect result == "x ben y max"
}
test "in time" {
  run timed(id: "1") as owner who olga
  answer fine with claim as clerk who ana
  answer fine with draft "half" as clerk who ana
  later 3h
  answer fine with provide "y" as clerk who ben
  expect result == "y by ben"
}
test "in more time" {
  run timed(id: "1") as owner who olga
  later 25h
  answer fine with provide "y" as manager who max
  expect result == "y by max"
}
"##;

fn folder(name: &str, src: &str) -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!("leash-moves-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("main.leash"), src).unwrap();
    std::fs::write(d.join("staff.json"), STAFF).unwrap();
    d
}

fn leash(dir: &Path, whole: bool, args: &[&str]) -> Output {
    let mut c = Command::new(BIN);
    c.args(args).current_dir(dir);
    if !whole {
        c.env("LEASH_BOARD_WHOLE", "0");
    }
    c.env_remove("LEASH_TRACE").stdin(Stdio::null());
    c.output().unwrap()
}

fn said(o: &Output) -> String {
    let both = [&o.stdout[..], &o.stderr[..]].concat();
    String::from_utf8_lossy(&both).to_string()
}

#[test]
fn work_goes_where_the_program_says() {
    for (name, src) in [("one", ONE), ("two", TWO)] {
        for whole in [true, false] {
            let d = folder(name, src);
            let o = leash(&d, whole, &["test", "."]);
            assert!(o.status.success(), "{}", said(&o));
        }
    }
}

/// What would never find the question, or anybody to give it to, is said
/// before the program runs.
#[test]
fn a_step_that_would_move_nothing_is_refused() {
    let program = |line: &str| {
        format!(
            r#"use roles {{ owner, clerk, manager }}
type Job {{ id: Text, what: Text }}
queue jobs: Job by id for clerk
queue own: Job by id
lock desk(id: Text)
signal s: Text
workflow a(id: Text, manager: Text, who: Text untrusted) -> Text {{
  ask clerk -> before: Text {{ label: "x" }}
  let j = Job {{ id: id, what: "x" }}
  race {{ ask clerk -> fine: Text {{ label: "x" }} return fine }}
  or {{
    wait for signal s timeout 3d -> w
    {line}
    return "x"
  }}
}}
"#
        )
    };
    let check = |line: &str| {
        let d = folder("wrong", &program(line));
        said(&leash(&d, true, &["check", "."]))
    };
    for (line, why) in [
        (
            "release before",
            "`before` is asked before it or after it: it stands beside the question",
        ),
        (
            "release fien",
            "no question that `a` asks (did you mean `fine`?)",
        ),
        (
            "release desk",
            "a lock is let go of where the block of its `hold` ends",
        ),
        ("release", "there is no `release`: a lock is let go of"),
        (
            "release fine to \"ben\"",
            "`pass fine to ...` names whoever is to do it",
        ),
        (
            "restart fine fresh",
            "what is begun again is always `fresh`",
        ),
        ("pass fine", "`pass` says to whom: `pass fine to \"ben\"`"),
        (
            "pass fine to manager",
            "`manager` is a role, and a name here too",
        ),
        ("pass fine to boss", "there is no role `boss`"),
        ("pass fine to boss(\"x\")", "role `boss` is not declared"),
        ("pass fine to 3", "whom it is passed on to is an Int"),
        ("pass fine to who", "named by untrusted text"),
        ("pass fine to clerk(who)", "named by untrusted text"),
        ("pass jobs j to owner", "`jobs` is for clerk"),
        (
            "pass jobs j to clerk(\"ana\")",
            "an item goes to one person",
        ),
        ("release own j", "`own` is worked by the program alone"),
        ("release jobs 3.5", "3.5"),
        ("release jobs j -> w", "`w` is already defined"),
    ] {
        let s = check(line);
        assert!(s.contains(why), "{line}: {s}");
    }
    for line in [
        "release fine \"changed\" -> m",
        "pass fine to clerk fresh",
        "pass fine to clerk(\"ana\")",
        "restart fine",
        "release jobs j -> m",
        "pass jobs j to \"ana\" \"yours\"",
        "restart jobs j",
        "close jobs j done \"x\" anyway",
    ] {
        let s = check(line);
        assert!(s.starts_with("ok:"), "{line}: {s}");
    }
    let d = folder(
        "nobody",
        "use roles { owner }\ntype Job { id: Text }\nqueue jobs: Job by id release after 2h\n",
    );
    let s = said(&leash(&d, true, &["check", "."]));
    assert!(s.contains("is said of work that people take"), "{s}");
}

fn events(journal: &Path) -> Vec<Value> {
    let text = std::fs::read_to_string(journal).unwrap();
    text.lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

/// A process that stops between the move and the end of the step moves
/// nothing twice, and says that it moved it.
#[test]
fn a_run_that_stopped_there_moves_it_once() {
    let d = folder("line", ONE);
    let run = |args: &[&str]| {
        let o = leash(&d, true, args);
        assert!(o.status.success(), "{args:?}: {}", said(&o));
        said(&o)
    };
    std::fs::create_dir_all(d.join("runs")).unwrap();
    let begin = [
        "run", ".", "check", "id=7", "--as", "owner", "--who", "olga",
    ];
    leash(
        &d,
        true,
        &[&begin[..], &["--journal", "runs/a.jsonl"]].concat(),
    );
    let journal = d.join("runs/a.jsonl");
    let its = |kind: &str| -> Vec<Value> {
        let all = events(&journal).into_iter();
        all.filter(|e| e["kind"] == kind).collect()
    };
    let id = its("ask.waiting")[0]["data"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let hand = |what: &[&str], who: &str| {
        let at = ["answer", "runs/a.jsonl", &id];
        run(&[&at[..], what, &["--as", "clerk", "--who", who]].concat())
    };
    let tell = |how: &str| {
        let had = its("signal.received").len();
        let value = json!({"id": "7", "how": how}).to_string();
        let all = [
            "emit", ".", "changed", "--as", "owner", "--value", &value, "--runs", "runs",
        ];
        run(&all);
        let begun = std::time::Instant::now();
        // Heard, and at the next wait.
        let heard = || (its("signal.received").len(), its("signal.waiting").len());
        while heard() != (had + 1, had + 2) {
            assert!(begun.elapsed().as_secs() < 30, "{how} was never heard");
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    };
    let list = |who: &str, role: &str| -> Value {
        let all = [
            "worklist", ".", "--as", role, "--who", who, "--runs", "runs", "--json", "yes",
        ];
        let v: Value = serde_json::from_str(&run(&all)).unwrap();
        v["questions"][0].clone()
    };
    hand(&["claim"], "ana");
    hand(&["draft", "\"half\""], "ana");
    tell("ben");
    let q = list("ben", "clerk");
    assert_eq!(q["claimed"]["who"], "ben");
    assert_eq!(q["claimed"]["from"], "the program");
    assert_eq!(q["draft"]["value"], "half", "what ana wrote goes with it");
    assert_eq!(q["notes"][0]["note"], "you know them");
    tell("restart");
    let q = list("ben", "clerk");
    assert_eq!(
        (&q["claimed"]["who"], &q["draft"]),
        (&json!("ben"), &Value::Null)
    );

    // As if the process had stopped once the question was moved.
    let lines = std::fs::read_to_string(&journal).unwrap();
    let mut kept: Vec<&str> = lines.lines().collect();
    let last = |l: &&str| l.contains("\"work.moved\"");
    let last = kept.iter().rposition(last).unwrap();
    kept.truncate(last);
    std::fs::write(&journal, kept.join("\n") + "\n").unwrap();
    let begun = its("ask.begun").len();
    let again = [&begin[..], &["--journal", "runs/a.jsonl"]].concat();
    leash(&d, true, &again);
    assert_eq!(its("ask.begun").len(), begun, "moved once");
    let moved = its("work.moved");
    assert_eq!(moved.last().unwrap()["data"]["moved"], true);
    assert_eq!(moved.last().unwrap()["data"]["what"], "restart");

    tell("manager");
    assert_eq!(list("ben", "clerk"), Value::Null, "no longer the clerks'");
    assert_eq!(list("max", "manager")["claimed"], Value::Null);
}

#[test]
fn time_opens_what_was_one_persons_and_a_pass_says_who_has_it() {
    let d = folder(
        "time",
        r#"use roles { owner, clerk }

workflow alone(id: Text) -> Text {
  ask clerk("ana") -> x: Text { label: "?"  show: id  release after 2h  begin at once }
  return "{x} by {work(x).who}"
}

workflow several(id: Text) -> Text {
  ask clerk("ana", "cy") -> x: Text { label: "?"  show: id }
  return "{x} by {work(x).who}"
}

test "anybody of the role, once ana let it lie" {
  run alone(id: "1") as owner
  answer x with provide "a" as clerk who ben refused "ana"
  later 3h
  answer x with provide "b" as clerk who ben
  expect result == "b by ben"
}

test "it says who has it, and no longer whom it was put to" {
  run several(id: "1") as owner
  answer x with claim as clerk who ana
  answer x with pass "cy" as clerk who ana
  answer x with provide "a" as clerk who ana refused "cy has this question in hand"
  answer x with provide "c" as clerk who cy
  expect result == "c by cy"
}
"#,
    );
    for whole in [true, false] {
        let o = leash(&d, whole, &["test", "."]);
        assert!(o.status.success(), "{}", said(&o));
    }
}
