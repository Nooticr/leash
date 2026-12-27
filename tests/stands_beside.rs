//! A run that goes back to a step inside a `parallel` keeps what the other
//! branches had done: nothing there is asked of a model, a tool or a person
//! a second time.

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const BIN: &str = env!("CARGO_BIN_EXE_leash");

const HEAD: &str = r#"
use roles { clerk, owner }
notes log { lines: List<Text> = [] }
workflow put(x: Text) -> Text { note log.lines += [x]  return x }
"#;

fn folder(name: &str, src: &str) -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!("leash-beside-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("main.leash"), format!("{HEAD}{src}")).unwrap();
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

fn begin(d: &Path, inputs: &str) {
    let mut args = vec!["run", ".", "--input", inputs, "--as", "clerk"];
    args.extend(["--runs", "runs", "--journal", "runs/a.jsonl"]);
    let o = leash(d, &args);
    assert!(d.join("runs/a.jsonl").exists(), "{}", said(&o));
}

fn play(d: &Path, run: &str) -> String {
    let args = ["run", ".", "--journal", run, "--as", "clerk"];
    said(&leash(d, &[&args[..], &["--runs", "runs"]].concat()))
}

fn status(d: &Path, run: &str) -> Value {
    let o = leash(d, &["status", run, "--format", "json"]);
    serde_json::from_slice(&o.stdout).unwrap_or_else(|_| panic!("{}", said(&o)))
}

/// What waits, by what it asks.
fn open(d: &Path, run: &str) -> Vec<String> {
    let s = status(d, run);
    let all = s["pending"].as_array().into_iter().flatten();
    let mut all: Vec<String> = all
        .map(|q| q["message"].as_str().unwrap_or("").to_string())
        .collect();
    all.sort();
    all
}

fn answer(d: &Path, run: &str, asks: &str, value: &str) {
    let s = status(d, run);
    let mut all = s["pending"].as_array().unwrap().iter();
    let q = all.find(|q| q["message"] == asks);
    let id = q.unwrap_or_else(|| panic!("{s}"))["id"].as_str().unwrap();
    let args = ["answer", run, id, "provide", "--as", "clerk"];
    let o = leash(d, &[&args[..], &["--value", value]].concat());
    assert!(o.status.success(), "{}", said(&o));
    play(d, run);
}

fn fork(d: &Path, more: &[&str]) -> String {
    let args = ["fork", ".", "runs/a.jsonl", "--to", "runs/b.jsonl"];
    let o = leash(d, &[&args[..], more, &["--as", "clerk"]].concat());
    assert!(o.status.success(), "{}", said(&o));
    play(d, "runs/b.jsonl");
    said(&o)
}

/// What was done, in order of its name: two branches are at it at once.
fn log(d: &Path) -> Vec<String> {
    let all = said(&leash(d, &["notes", ".", "log", "--runs", "runs"]));
    let (from, to) = (all.find('[').unwrap(), all.find(']').unwrap());
    let mut all: Vec<String> = serde_json::from_str(&all[from..=to]).unwrap();
    all.sort();
    all
}

const TWO: &str = r#"
main() -> Text {
  parallel sent {
    ask clerk -> address: Text { label: "Where to?" }
    run put("ship to {address}") -> c
    undo { run put("recall from {address}") -> d }
  } and paid {
    ask clerk -> card: Text { label: "Which card?" }
    run put("pay by {card}") -> a
    undo { run put("pay back {card}") -> b }
    ask clerk -> bill: Text { label: "Bill to?" }
  }
  ask clerk -> fine: Bool { label: "All well?" }
  return "{address}; {card}, {bill}"
}
"#;

fn two(name: &str) -> PathBuf {
    let d = folder(name, TWO);
    begin(&d, "{}");
    let run = "runs/a.jsonl";
    answer(&d, run, "Where to?", "Paris");
    answer(&d, run, "Which card?", "visa");
    d
}

#[test]
fn what_another_branch_did_stands() {
    // While it waits, and once it is over.
    for ended in [false, true] {
        let d = two(&format!("two-{ended}"));
        if ended {
            answer(&d, "runs/a.jsonl", "Bill to?", "Ada");
            answer(&d, "runs/a.jsonl", "All well?", "true");
            assert_eq!(status(&d, "runs/a.jsonl")["state"], "done");
        }
        let s = fork(&d, &["--before", "address"]);
        assert!(s.contains("event(s) of runs/a.jsonl kept"), "{s}");
        let left: &[&str] = if ended {
            &["Where to?"]
        } else {
            &["Bill to?", "Where to?"]
        };
        assert_eq!(open(&d, "runs/b.jsonl"), left);
        let h = said(&leash(&d, &["history", "runs/b.jsonl"]));
        assert!(h.contains("more of what was done beside that step"), "{h}");
        answer(&d, "runs/b.jsonl", "Where to?", "Oslo");
        if !ended {
            answer(&d, "runs/b.jsonl", "Bill to?", "Ada");
        }
        answer(&d, "runs/b.jsonl", "All well?", "true");
        assert_eq!(status(&d, "runs/b.jsonl")["output"], "Oslo; visa, Ada");
        assert_eq!(log(&d), ["pay by visa", "ship to Oslo", "ship to Paris"]);
        let o = leash(&d, &["audit", ".", "runs/b.jsonl"]);
        assert!(o.status.success(), "{}", said(&o));
    }
}

#[test]
fn the_run_that_goes_on_in_its_place_has_it_to_put_right() {
    let d = two("instead");
    fork(&d, &["--before", "address", "--instead", "yes"]);
    assert_eq!(status(&d, "runs/a.jsonl")["state"], "cancelled");
    assert_eq!(open(&d, "runs/b.jsonl"), ["Bill to?", "Where to?"]);
    let so_far = ["pay by visa", "recall from Paris", "ship to Paris"];
    assert_eq!(log(&d), so_far);
    let o = leash(&d, &["cancel", ".", "runs/b.jsonl", "--as", "clerk"]);
    assert!(o.status.success(), "{}", said(&o));
    assert_eq!(log(&d).iter().filter(|l| *l == "pay back visa").count(), 1);
}

#[test]
fn as_it_stood_at_a_moment_is_all_of_it() {
    let d = two("moment");
    let h = said(&leash(&d, &["history", "runs/a.jsonl"]));
    let line = h.lines().find(|l| l.contains("ask.waiting")).unwrap();
    let n: String = (line.trim_start().chars())
        .take_while(char::is_ascii_digit)
        .collect();
    fork(&d, &["--at", &n]);
    assert_eq!(open(&d, "runs/b.jsonl"), ["Where to?", "Which card?"]);
}

#[test]
fn a_branch_that_came_after_it_is_played_again() {
    let d = folder(
        "after",
        r#"
workflow sent() -> Text {
  ask clerk -> address: Text { label: "Where to?" }
  return address
}
main() -> Text {
  parallel sent { run sent() -> to }
  and paid { run put("pay") -> p }
  and told after sent { run put("tell {to}") -> t }
  and billed after paid { run put("bill") -> b }
  ask clerk -> fine: Bool { label: "All well?" }
  return "{to}"
}
"#,
    );
    begin(&d, "{}");
    answer(&d, "runs/a.jsonl", "Where to?", "Paris");
    fork(&d, &["--before", "address"]);
    answer(&d, "runs/b.jsonl", "Where to?", "Oslo");
    assert_eq!(open(&d, "runs/b.jsonl"), ["All well?"]);
    assert_eq!(log(&d), ["bill", "pay", "tell Oslo", "tell Paris"]);
}

#[test]
fn so_do_the_other_items_of_a_loop_played_side_by_side() {
    let src = r#"
main(all: List<Text>) -> List<Text> {
  let got = for x in all parallel 3 {
    ask clerk -> say: Text { label: "How many?"  show: x }
    run put("{x} {say}") -> a
    yield a
  }
  return got
}
"#;
    let begun = |name: &str, src: &str| {
        let d = folder(name, src);
        begin(&d, r#"{"all":["a","b","c"]}"#);
        for _ in 0..3 {
            answer(&d, "runs/a.jsonl", "How many?", "1");
        }
        assert_eq!(status(&d, "runs/a.jsonl")["state"], "done");
        d
    };
    let d = begun("items", src);
    fork(&d, &["--before", "say[1]"]);
    assert_eq!(open(&d, "runs/b.jsonl"), ["How many?"]);
    answer(&d, "runs/b.jsonl", "How many?", "2");
    assert_eq!(
        status(&d, "runs/b.jsonl")["output"],
        json!(["a 1", "b 2", "c 1"])
    );
    assert_eq!(log(&d), ["a 1", "b 1", "b 2", "c 1"]);
    // One after the other, what came after is played again.
    let d = begun("in-order", &src.replace(" parallel 3", ""));
    fork(&d, &["--before", "say[1]"]);
    answer(&d, "runs/b.jsonl", "How many?", "2");
    answer(&d, "runs/b.jsonl", "How many?", "3");
    assert_eq!(
        status(&d, "runs/b.jsonl")["output"],
        json!(["a 1", "b 2", "c 3"])
    );
}

#[test]
fn a_result_changed_changes_nothing_beside_it() {
    let d = two("set");
    fork(&d, &["--set", "c=\"other\""]);
    assert_eq!(open(&d, "runs/b.jsonl"), ["Bill to?"]);
}

#[test]
fn what_failed_beside_it_is_tried_again() {
    let d = folder(
        "failed",
        r#"
api bank { url: "http://127.0.0.1:9"  tool bill(n: Int) -> Int post "/bill" "bills it" }
// The bank fails at once, and what fails stops the branch beside it: that one is to have asked by then.
workflow paid() -> Int {
  run put("pay") -> a
  wait 1s
  call bill(n: 1) -> n: Int
  return n
}
workflow sent() -> Text {
  ask clerk -> address: Text { label: "Where to?" }
  return address
}
main() -> Text {
  parallel {
    run sent() -> to
    run paid() -> by
  }
  return "{to}; {by}"
}
"#,
    );
    begin(&d, "{}");
    assert_eq!(status(&d, "runs/a.jsonl")["state"], "failed");
    fork(&d, &["--before", "address"]);
    // The bank is asked again, and still there is none: it was paid once.
    assert_eq!(status(&d, "runs/b.jsonl")["state"], "failed");
    let lines = std::fs::read_to_string(d.join("runs/b.jsonl")).unwrap();
    let forked = lines.find("run.forked").unwrap();
    assert!(lines[forked..].contains("call.failed"), "{lines}");
    assert!(!lines[..forked].contains("call.failed"), "{lines}");
    assert_eq!(log(&d), ["pay"]);
}

// ---- What it held goes with it

const HELD: &str = r#"
type Job { id: Text, n: Int }
queue jobs: Job by id
lock desk(n: Int)
lock bench(n: Int)
workflow add_one(id: Text) -> Text { add jobs Job { id: id, n: 1 }  return id }
main() -> List<Text> {
  let got = for job in jobs.ready limit 1 {
    ask clerk -> first: Text { label: "First?" }
    let done = hold desk(1) {
      ask clerk -> address: Text { label: "Where to?" }
      hold bench(2) { run put("did {job.id} {address}") -> d  ask clerk -> fine: Bool { label: "Fine?" } }
      yield address
    }
    yield "{job.id} {done}"
  }
  return got
}
"#;

fn held(name: &str) -> PathBuf {
    let d = folder(name, HELD);
    for id in ["j1", "j2"] {
        let inputs = json!({ "id": id }).to_string();
        let args = ["run", ".", "--workflow", "add_one", "--input", &inputs];
        let o = leash(
            &d,
            &[&args[..], &["--as", "clerk", "--runs", "runs"]].concat(),
        );
        assert!(o.status.success(), "{}", said(&o));
    }
    begin(&d, "{}");
    answer(&d, "runs/a.jsonl", "First?", "x");
    answer(&d, "runs/a.jsonl", "Where to?", "Paris");
    assert_eq!(open(&d, "runs/a.jsonl"), ["Fine?"]);
    d
}

/// Whose the item is, and who holds the locks.
fn whose(d: &Path) -> (String, String) {
    let carried = said(&leash(d, &["carried", ".", "jobs", "--runs", "runs"]));
    let j1 = carried.split("j2").next().unwrap().to_string();
    (j1, said(&leash(d, &["locks", ".", "--runs", "runs"])))
}

#[test]
fn what_it_had_taken_and_held_goes_with_it() {
    let d = held("held");
    let instead = ["--before", "address", "--instead", "yes"];
    let args = ["fork", ".", "runs/a.jsonl", "--to", "runs/b.jsonl"];
    let redo = || leash(&d, &[&args[..], &instead[..], &["--as", "clerk"]].concat());
    let o = redo();
    assert!(o.status.success(), "{}", said(&o));
    let first = |p: &str| -> Value {
        let all = std::fs::read_to_string(d.join(p)).unwrap();
        serde_json::from_str(all.lines().next().unwrap()).unwrap()
    };
    let id = |p: &str| first(p)["data"]["id"].as_str().unwrap().to_string();
    let (a, b) = (id("runs/a.jsonl"), id("runs/b.jsonl"));
    // Nobody could have taken it, or the lock, in between.
    let (item, locks) = whose(&d);
    assert!(
        item.contains("taken") && !item.contains("released"),
        "{item}"
    );
    assert!(
        item.contains(&format!("goes on in the place of {a}")),
        "{item}"
    );
    assert!(locks.contains("desk(1)") && locks.contains(&b), "{locks}");
    assert!(!locks.contains("bench"), "{locks}");
    // Cut short before the new one was written: the same one, asked again.
    std::fs::remove_file(d.join("runs/b.jsonl")).unwrap();
    let o = redo();
    assert!(o.status.success(), "{}", said(&o));
    assert_eq!(id("runs/b.jsonl"), b);
    play(&d, "runs/b.jsonl");
    assert_eq!(open(&d, "runs/b.jsonl"), ["Where to?"]);
    let lines = std::fs::read_to_string(d.join("runs/b.jsonl")).unwrap();
    assert!(!lines.contains(r#""lost":true"#), "{lines}");
    answer(&d, "runs/b.jsonl", "Where to?", "Oslo");
    answer(&d, "runs/b.jsonl", "Fine?", "true");
    assert_eq!(status(&d, "runs/b.jsonl")["output"], json!(["j1 Oslo"]));
    let (_, locks) = whose(&d);
    assert!(!locks.contains("desk"), "{locks}");
}

#[test]
fn what_it_took_after_the_point_goes_back() {
    let d = held("after-point");
    let args = ["fork", ".", "runs/a.jsonl", "--to", "runs/b.jsonl"];
    let o = leash(
        &d,
        &[
            &args[..],
            &["--at", "1", "--instead", "yes", "--as", "clerk"],
        ]
        .concat(),
    );
    assert!(o.status.success(), "{}", said(&o));
    let (item, locks) = whose(&d);
    assert!(
        item.contains("ready") && item.contains("released"),
        "{item}"
    );
    assert!(!locks.contains("desk"), "{locks}");
}
