//! Which items of a queue are taken, and until when they are for anybody:
//! `for j in jobs.ready where ...`, `on ready jobs as clerk skip j when ...`,
//! `add jobs j expires in 30m else ...`, `queue jobs: Job by id expires in
//! 30m to dead`.

use leash::board::FileBoard;
use leash::Program;
use serde_json::{json, Value};
use std::path::PathBuf;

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

/// Every test of the program passes.
fn passes(src: &str) {
    let p = Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")));
    assert!(!p.file.tests.is_empty());
    for t in &p.file.tests {
        let got = leash::testing::run_test(&p.file, &p.plan, t);
        assert!(got.failures.is_empty(), "{}: {:?}", t.name, got.failures);
    }
}

const PRINTS: &str = r#"
use roles { owner, clerk }

type Job {
  id: Text
  kind: Text
  size: Int
}

queue jobs: Job by id expires in 30m to dead
queue dead: Job by id
queue offers: Job by id
queue plain: Job by id

signal gone: Job

main(want: Text, most: Int = 9) -> Text {
  access { run: [owner, clerk] }
  done = for j in jobs.ready limit 2 where j.kind == want && j.size <= most {
    close jobs j done "printed"
    yield "{j.id}:{j.attempts}:{j.expires}"
  }
  return done.join(" ")
}

workflow offer(id: Text) -> Text {
  access { run: [owner, clerk] }
  let o = Job { id: id  kind: "offer"  size: 1 }
  add offers o expires in 10m else notify owner "{id} was taken by nobody" emit gone(o)
  add jobs o priority high
  add plain o
  return id
}

workflow longer() -> Text {
  access { run: [owner, clerk] }
  add offers Job { id: "x"  kind: "offer"  size: 1 } expires in 10m
  mark offers Job { id: "x"  kind: "offer"  size: 1 } expires in 2h
  let s = offers.status("x")
  return s.expires
}

workflow lapsed(j: Job) -> Text {
  access { run: [owner, clerk] }
  on signal gone as owner
  return "{j.id} is gone"
}

workflow fill() -> Text {
  access { run: [owner, clerk] }
  on ready offers as clerk skip o when o.size < 5
  ids = for o in offers.ready where o.size >= 5 {
    close offers o done
    yield o.id
  }
  return ids.join(",")
}

test "only what is asked for is taken" {
  clock "2027-01-04T09:00:00Z"
  given queue jobs has [
    { id: "a", kind: "letter", size: 1 },
    { id: "b", kind: "parcel", size: 1 },
    { id: "c", kind: "letter", size: 10 },
    { id: "d", kind: "letter", size: 1, state: "deferred", until: "2027-01-05T09:00:00Z" },
    { id: "e", kind: "letter", size: 1, expires: "2027-01-04T10:00:00Z" },
    { id: "f", kind: "letter", size: 1 }
  ]
  run main(want: "letter") as owner
  expect result == "a:1:2027-01-04T09:30:00Z e:1:2027-01-04T10:00:00Z"
  expect jobs.filter(j => j.id == "b").first.state == "ready"
  expect jobs.filter(j => j.id == "b").first.attempts == 0
  expect jobs.filter(j => j.id == "c").first.attempts == 0
  expect jobs.filter(j => j.id == "f").first.state == "ready"
}

test "an item nobody took expires" {
  clock "2027-01-04T09:00:00Z"
  run offer(id: "o1") as owner
  later 11m
  expect offers.first.state == "blocked"
  expect offers.first.reason == "expired"
  expect offers.first.history == ["added", "expired"]
  expect emitted gone 1 times
  expect jobs.first.state == "ready"
  expect jobs.first.expires == "2027-01-04T09:30:00Z"
  expect dead.len == 0
}

test "and goes where its queue says" {
  clock "2027-01-04T09:00:00Z"
  run offer(id: "o1") as owner
  later 31m
  expect jobs.first.state == "blocked"
  expect dead.first.state == "ready"
  expect dead.first.priority == "high"
  expect dead.first.reason == "expired in `jobs`"
  expect plain.first.state == "ready"
  expect plain.first.expires == ""
}

test "another time stands in its place" {
  clock "2027-01-04T09:00:00Z"
  run longer() as owner
  later 1h
  expect result == "2027-01-04T11:00:00Z"
  expect offers.first.state == "ready"
}
"#;

#[test]
fn a_loop_takes_what_it_asks_for_and_an_item_is_for_so_long() {
    passes(PRINTS);
}

const SMALL: &str = r#"
use roles { owner, clerk }
type Job { id: Text, kind: Text, size: Int }
api shop { url: "https://shop.example"  tool fits(id: Text) -> Bool reads get "/{id}" "Whether it fits." }
queue jobs: Job by id
signal gone: Job
main() -> Text {
  for j in jobs.ready where j.kind == "a" { close jobs j done }
  return "x"
}
workflow w() -> Text {
  on ready jobs as clerk skip j when j.kind != "a"
  return "x"
}
"#;

#[test]
fn a_condition_is_read_from_the_item() {
    Program::parse(SMALL).unwrap();
    let taking = |c: &str| SMALL.replace("where j.kind == \"a\"", c);
    refused(&taking("where j.knd == \"a\""), "no field `knd`");
    refused(
        &taking("where j.size"),
        "is an Int, where a Bool is expected",
    );
    refused(
        &taking("where kind == \"a\""),
        "`kind` is a field of the item, and is read by its name here: `j.kind`",
    );
    refused(&taking("where check fits(id: j.id)"), "calls a tool");
    refused(
        &taking("where j.size > 1 limit 2 where j.size < 9"),
        "join its conditions with `&&`",
    );
    let beginning = |c: &str| SMALL.replace("skip j when j.kind != \"a\"", c);
    refused(&beginning("skip j when j.knd == \"a\""), "no field `knd`");
    refused(&beginning("skip j when j.size"), "it must be true or false");
    refused(
        &beginning("skip j when check fits(id: j.id)"),
        "calls a tool",
    );
    refused(&beginning("skip j when kind == \"a\""), "`j.kind`");
    refused(
        &beginning("where j.kind == \"a\""),
        "`on ready jobs as clerk skip x when x.kind != \"letter\"`",
    );
}

#[test]
fn a_time_an_item_is_for_is_said_as_a_time() {
    let queue = |q: &str| SMALL.replace("queue jobs: Job by id", q);
    refused(
        &queue("queue jobs: Job by id expires 30m"),
        "expires in 30m",
    );
    refused(
        &queue("queue jobs: Job by id expires in 30m to dead"),
        "another queue of the same items (`queue dead: Job by id`)",
    );
    refused(
        &queue("queue jobs: Job by id expires in 30m to jobs"),
        "another queue of the same items",
    );
    refused(
        &queue("queue jobs: Job by id expires in 30m to b\nqueue b: Job by id expires in 1h"),
        "it would expire again",
    );
    let adding = |c: &str| {
        let add = format!("  add jobs Job {{ id: \"a\"  kind: \"b\"  size: 1 }} {c}\n  return \"x\"\n}}\nworkflow");
        SMALL.replacen("  return \"x\"\n}\nworkflow", &add, 1)
    };
    Program::parse(&adding(
        "expires in 5m due in 2m else notify owner \"late\"",
    ))
    .unwrap();
    refused(&adding("expires 4"), "is an Int, where a Text is expected");
    refused(
        &adding("expires in 5m else emit gne(4)"),
        "no signal of that name",
    );
    refused(
        &adding("expires in 5m else say \"x\""),
        "someone is told or a signal is said",
    );
}

fn folder(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("leash-queue-fit-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn load(board: &FileBoard, queue: &str, item: Value, now: u64) {
    let queue = queue.to_string();
    let op = leash::keep::Op::Load { queue, item };
    leash::board::kept(board, "", &op, now).unwrap();
}

/// What a server looks at: whether there is an item it begins a run for.
#[test]
fn an_item_that_is_skipped_or_has_expired_begins_no_run() {
    let p = Program::parse(SMALL).unwrap();
    let board = FileBoard(folder("begins").join("board.json"));
    let item = |id: &str, kind: &str, expires: Value| {
        json!({"id": id, "seq": 1, "state": "ready", "until": null, "attempts": 0,
            "value": {"id": id, "kind": kind, "size": 1}, "updated": 5, "expires": expires,
            "history": [{"at": 5, "run": "r", "event": "added", "reason": ""}]})
    };
    let began = |now: u64| leash::keep::ready_listeners(&p.file, &board, now).len();
    load(&board, "jobs", item("one", "b", Value::Null), 5);
    assert_eq!(began(10), 0, "skipped");
    load(&board, "jobs", item("two", "a", json!(100)), 5);
    assert_eq!(began(10), 1);
    assert_eq!(began(100), 0, "for nobody any more");
    // The next look is at that moment, and closes it.
    assert_eq!(leash::keep::next_term_of(&board, 10), Some(100));
    let said = leash::keep::escalate_now(&board, 100).unwrap();
    assert_eq!(said.len(), 1);
    assert_eq!(said[0]["late"], "expired");
    assert_eq!(leash::keep::next_term_of(&board, 100), None);
    assert!(leash::keep::escalate_now(&board, 101).unwrap().is_empty());
}
