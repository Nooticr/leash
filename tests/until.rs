//! `wait until desk.free > 0 timeout 3d -> held`: a run waits until the notes
//! or the figures are as a condition says, whoever changes them. `wait for
//! signal x from now`: what was said before the wait began is not heard.

mod support_port;

use leash::{Program, Value};
use serde_json::json;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const HEAD: &str = r#"
use roles { owner }
team { goal: "sound loans"  metric margin: Int = 97 }
notes desk { free: Int = 0 }
signal kick: Text
lock seats
type Fix { id: Text, what: Text }
queue fixes: Fix by id
workflow repair(f: Fix) -> Text {
  add fixes f
  wait until fixes.status(f.id).state == "done" || fixes.status(f.id).state == "blocked" timeout 3d -> over
  let how = fixes.status(f.id)
  return if over { how.state } else { "still open" }
}
workflow quiet() -> Text {
  wait until fixes.figures().open == 0 timeout 1d
  return "quiet"
}
workflow mend(id: Text) -> Text {
  for f in fixes.ready {
    if f.id == id { close fixes f done } else { defer fixes f for 1m }
  }
  return id
}
workflow set_margin(to: Int) -> Int { post margin = to  return to }
workflow give(n: Int) -> Int { note desk.free += n  return desk.free }
workflow rebalance(least: Int) -> Text {
  wait until margin < least timeout 7d -> held
  return if held { "re-balanced at {margin}" } else { "never low" }
}
workflow seat() -> Text {
  let had = repeat up to 50 until mine {
    wait until desk.free > 0 timeout 1h
    let mine = hold seats {
      let there = desk.free > 0
      if there { note desk.free = desk.free - 1 }
      yield there
    }
    yield mine
  }
  return "{had}"
}
workflow beside() -> Text {
  parallel {
    wait until desk.free > 2 timeout 1d -> held
    let a = "{held} {desk.free}"
  } and {
    note desk.free = 3
    let b = "b"
  }
  return "{a} {b}"
}
"#;

fn plays(src: &str) {
    let src = format!("{HEAD}{src}");
    let p = Program::parse(&src).unwrap_or_else(|e| panic!("refused:\n{}", e.join("\n")));
    let reports = p.test();
    assert!(!reports.is_empty());
    for r in reports {
        let said = r.failures.join("\n");
        assert!(r.failures.is_empty(), "test \"{}\":\n{said}", r.name);
    }
}

fn refused(steps: &str, why: &str) {
    let src = format!("{HEAD}main(n: Int = 1) -> Text {{\n  {steps}\n  return \"x\"\n}}\n");
    match Program::parse(&src) {
        Ok(_) => panic!("accepted, but should be refused for `{why}`: {steps}"),
        Err(e) => {
            let e = e.join("\n");
            assert!(
                e.contains(why),
                "{steps}: refused, but not for `{why}`:\n{e}"
            );
        }
    }
}

#[test]
fn a_run_waits_until_what_the_program_keeps_is_as_it_says() {
    plays(
        r#"
test "not yet, and then" {
  run rebalance(least: 85) as owner
  expect waiting
  run set_margin(to: 90) as owner
  expect event until.held 0 times
  run set_margin(to: 80) as owner
  expect event until.held 1 times
}
test "as it stands already" {
  given margin = 60
  run rebalance(least: 85) as owner
  expect result == "re-balanced at 60"
  expect event until.waiting 0 times
}
test "never" {
  run rebalance(least: 85) as owner
  later 8d
  expect result == "never low"
  expect event until.timeout
}
test "with nobody to tell, it fails" {
  run seat() as owner
  later 2h
  expect failed "it did not hold within 1h"
}
test "one waits for what the other does" {
  run beside() as owner
  expect result == "true 3 b"
}
"#,
    );
}

#[test]
fn a_run_waits_until_a_queue_stands_as_it_says() {
    plays(
        r#"
test "until its item is closed" {
  run repair(f: Fix { id: "a", what: "tap" }) as owner
  expect waiting
  run mend(id: "b") as owner
  expect event until.held 0 times
  later 5m
  run mend(id: "a") as owner
  expect event until.held 1 times
}
test "nobody closes it" {
  run repair(f: Fix { id: "a", what: "tap" }) as owner
  later 3d
  expect result == "still open"
}
test "nothing is open" {
  run quiet() as owner
  expect result == "quiet"
  expect event until.waiting 0 times
}
test "until all are closed" {
  given queue fixes has [{ id: "a", what: "tap" }, { id: "b", what: "sink" }]
  run quiet() as owner
  expect waiting
  run mend(id: "a") as owner
  expect event until.held 0 times
  later 5m
  run mend(id: "b") as owner
  expect event until.held 1 times
}
workflow each(ids: List<Text>) -> Text {
  let all = for id in ids parallel 5 {
    wait until fixes.status(id).state == "done" timeout 1d -> ok
    yield ok
  }
  return "{all.filter(x => x).len} of {all.len}"
}
test "several items, each in its own time" {
  given queue fixes has [{ id: "a", what: "tap" }, { id: "b", what: "sink" }]
  run each(ids: ["a", "b"]) as owner
  run mend(id: "a") as owner
  later 2d
  expect event until.held 1 times
  expect event until.timeout 1 times
}
"#,
    );
}

#[test]
fn one_way_of_a_race_waits_until_something_holds() {
    plays(
        r#"
workflow either() -> Text {
  let w = race { wait until margin < 50 yield "low" } or { wait 2h yield "time" }
  return w
}
test "the time" { run either() as owner  later 2h  expect result == "time" }
test "the figure" {
  given margin = 20
  run either() as owner
  expect result == "low"
}
workflow each() -> List<Text> {
  let all = for n in [1, 3, 2] parallel 3 {
    wait until desk.free >= n timeout 1d -> held
    yield "{n} {held}"
  }
  return all
}
test "each of a loop" {
  run each() as owner
  run give(n: 1) as owner
  expect event until.held 1 times
  run give(n: 2) as owner
  expect event until.held 2 times
}
"#,
    );
}

#[test]
fn a_signal_of_before_the_wait_is_not_heard() {
    let program = |from: &str| {
        format!(
            r#"
workflow late() -> Text {{
  wait 1h
  wait for signal kick {from} timeout 1h -> k
  return k ?? "nothing"
}}
"#
        )
    };
    let before = r#"
test "before" {
  run late() as owner
  signal kick("early")
  later 3h
"#;
    plays(&format!(
        "{}{before}  expect result == \"nothing\"\n}}\ntest \"while\" {{\n  run late() as owner\n  \
         signal kick(\"early\")\n  later 1h\n  signal kick(\"now\")\n  expect result == \"now\"\n}}",
        program("from now")
    ));
    // Without it, one that came first is what it waited for.
    plays(&format!(
        "{}{before}  expect result == \"early\"\n}}",
        program("")
    ));
}

#[test]
fn what_cannot_be_waited_for_is_said_when_it_is_written() {
    refused(
        "wait until margin < 85",
        "`wait until margin < 85 timeout 3d -> held`",
    );
    refused(
        "wait until n < 85 timeout 3d",
        "nothing it reads changes while the run waits",
    );
    refused(
        "wait until [\"a\"].all(id => fixes.status(id).state == \"done\") timeout 3d",
        "its key cannot be `id`, one of a list: wait for each",
    );
    refused(
        "wait until fixes.status(n).state == \"done\" timeout 3d",
        "the key `fixes.status` is given (its `id`) is an Int, where a Text is expected",
    );
    refused(
        "wait until fixes.status(who).state == \"done\" timeout 3d",
        "`who` is read before anything produces it",
    );
    refused(
        "wait until fixes.figures().opn == 0 timeout 3d",
        "has no field `opn`",
    );
    refused(
        "wait until fixes.ready.len == 0 timeout 3d",
        "`fixes` is a queue, not a value",
    );
    refused(
        "wait until margin timeout 3d",
        "`wait until margin` is an Int: it must be true or false",
    );
    refused(
        "wait until marjin < 85 timeout 3d",
        "`marjin` is read before anything produces it",
    );
    refused(
        "undo { wait until margin < 85 timeout 3d }",
        "waits for something to happen, and an `undo` is played as the run ends",
    );
    refused(
        "race { wait until margin < 85 } or { wait until desk.free > 0 }",
        "every way of this `race` waits for what may never come: give one of them an end, `wait until margin < 85 timeout 3d`",
    );
    refused(
        "wait until margin < 85 timeout 9000d",
        "`timeout` takes from 1s to 10 years",
    );
}

/// The program in a folder of its own.
fn project(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("leash-until-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.leash"), HEAD).unwrap();
    dir
}

fn leash(dir: &PathBuf) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_leash"));
    c.current_dir(dir)
        .env("NO_COLOR", "1")
        .env_remove("LEASH_TOKEN")
        .env_remove("LEASH_SWEEP_SECS")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    c
}

/// A run that waited for what its own other branch does goes on at once, and
/// one cut off anywhere ends the same way.
#[test]
fn a_run_goes_on_with_what_it_changed_itself() {
    let dir = project("own");
    let run = |journal: &str| {
        let args = ["run", ".", "--workflow", "beside", "--journal", journal];
        leash(&dir).args(args).status().unwrap()
    };
    assert!(run("whole/r.jsonl").success());
    let whole = std::fs::read_to_string(dir.join("whole/r.jsonl")).unwrap();
    let last = |text: &str| -> Value {
        let line = text.lines().last().unwrap();
        serde_json::from_str::<Value>(line).unwrap()["data"]["output"].clone()
    };
    assert_eq!(last(&whole), "true 3 b", "{whole}");
    let lines: Vec<&str> = whole.lines().collect();
    for cut in 1..lines.len() {
        let folder = dir.join(format!("cut{cut}"));
        std::fs::create_dir_all(&folder).unwrap();
        let had = lines[..cut].join("\n") + "\n";
        // The note is kept beside the journal: there if the run wrote it, which
        // the branch that waited for it may be the first to have on record.
        if had.contains("note.written") || had.contains("until.held") {
            std::fs::copy(dir.join("whole/board.json"), folder.join("board.json")).unwrap();
        }
        std::fs::write(folder.join("r.jsonl"), had).unwrap();
        assert!(run(&format!("cut{cut}/r.jsonl")).success(), "cut at {cut}");
        let after = std::fs::read_to_string(folder.join("r.jsonl")).unwrap();
        assert_eq!(last(&after), "true 3 b", "cut at {cut}: {after}");
        for kind in ["until.held", "note.written"] {
            let of = format!("\"kind\":\"{kind}\"");
            assert_eq!(after.matches(&of).count(), 1, "cut at {cut}: {after}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

struct Killed(Child);
impl Drop for Killed {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn until<T>(secs: u64, what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let began = Instant::now();
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(began.elapsed().as_secs() < secs, "never: {what}");
        std::thread::sleep(Duration::from_millis(30));
    }
}

struct Served {
    dir: PathBuf,
    base: String,
    _child: Killed,
}

impl Served {
    fn new(dir: &PathBuf) -> Served {
        let port = support_port::free_port();
        let port_said = port.to_string();
        let args = ["serve", ".", "--runs", "runs", "--port", &port_said];
        let child = Killed(leash(dir).args(args).spawn().unwrap());
        let base = format!("http://127.0.0.1:{port}");
        let up = || ureq::get(&format!("{base}/health")).call().ok().map(|_| ());
        until(20, "up", up);
        Served {
            dir: dir.clone(),
            base,
            _child: child,
        }
    }
    fn begin(&self, workflow: &str, inputs: Value) -> String {
        let said = ureq::post(&format!("{}/runs", self.base))
            .send_json(json!({"workflow": workflow, "inputs": inputs, "as": "owner"}))
            .unwrap()
            .into_json::<Value>()
            .unwrap();
        said["id"].as_str().unwrap().to_string()
    }
    fn state(&self, run: &str) -> Value {
        ureq::get(&format!("{}/runs/{run}", self.base))
            .call()
            .unwrap()
            .into_json()
            .unwrap()
    }
    fn is(&self, run: &str, state: &str, secs: u64) -> Value {
        until(secs, &format!("{run} {state}"), || {
            Some(self.state(run)).filter(|s| s["state"] == state)
        })
    }
    fn events(&self, run: &str) -> usize {
        let path = self.dir.join("runs").join(format!("{run}.jsonl"));
        std::fs::read_to_string(path).unwrap().lines().count()
    }
}

/// Runs that wait on a server go on as another run writes what they wait for,
/// not at its next sweep, half a minute away; and those for which nothing
/// changed are left alone.
#[test]
fn a_server_plays_a_run_as_what_it_waits_for_changes() {
    let dir = project("served");
    let s = Served::new(&dir);
    let low = s.begin("rebalance", json!({"least": 85}));
    let seats: Vec<String> = (0..4).map(|_| s.begin("seat", json!({}))).collect();
    let waits = s.is(&low, "waiting", 10);
    assert_eq!(waits["waits_until"][0]["cond"], "margin < least");
    for run in &seats {
        s.is(run, "waiting", 10);
    }
    let fix = |id: &str| json!({"f": {"id": id, "what": "tap"}});
    let (a, b) = (s.begin("repair", fix("a")), s.begin("repair", fix("b")));
    s.is(&a, "waiting", 10);
    let stands = s.is(&b, "waiting", 10);
    assert_eq!(
        stands["waits_until"][0]["reads"]["items"][0],
        json!(["fixes", "b"])
    );
    let began = Instant::now();
    // The item of one is closed by a run, that of the other by a person.
    s.begin("mend", json!({"id": "a"}));
    let mended = s.is(&a, "done", 15);
    assert_eq!(mended["output"], "done", "{mended}");
    assert_eq!(s.state(&b)["state"], "waiting");
    let by_hand = [
        "carried", ".", "fixes", "close", "b", "blocked", "no part", "--runs", "runs",
    ];
    assert!(leash(&dir).args(by_hand).status().unwrap().success());
    let blocked = s.is(&b, "done", 15);
    assert_eq!(blocked["output"], "blocked", "{blocked}");
    let first = s.begin("set_margin", json!({"to": 90}));
    s.is(&first, "done", 10);
    let then = s.begin("set_margin", json!({"to": 70}));
    s.is(&then, "done", 10);
    let done = s.is(&low, "done", 15);
    assert!(done.to_string().contains("re-balanced at 70"), "{done}");
    // Two seats, and four who wait: two have one, and the others go on
    // waiting.
    s.begin("give", json!({"n": 2}));
    let had = || {
        seats
            .iter()
            .filter(|r| s.state(r)["state"] == "done")
            .count()
    };
    until(15, "two seated", || (had() == 2).then_some(()));
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(had(), 2);
    s.begin("give", json!({"n": 2}));
    until(15, "all seated", || (had() == 4).then_some(()));
    assert!(began.elapsed() < Duration::from_secs(28), "at a sweep");
    drop(s);
    let _ = std::fs::remove_dir_all(&dir);
}

/// What changed while no server was there is news as one starts; where nothing
/// did, no run is played.
#[test]
fn a_server_that_starts_plays_those_for_which_something_changed() {
    let dir = project("again");
    let s = Served::new(&dir);
    let low = s.begin("rebalance", json!({"least": 85}));
    let seat = s.begin("seat", json!({}));
    s.is(&low, "waiting", 10);
    s.is(&seat, "waiting", 10);
    let had = (s.events(&low), s.events(&seat));
    drop(s);
    let set = ["notes", ".", "desk", "set", "free", "1", "--runs", "runs"];
    assert!(leash(&dir).args(set).status().unwrap().success());
    let s = Served::new(&dir);
    s.is(&seat, "done", 15);
    assert_eq!(s.state(&low)["state"], "waiting");
    assert_eq!(s.events(&low), had.0);
    drop(s);
    let _ = std::fs::remove_dir_all(&dir);
}
