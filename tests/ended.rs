//! `wait until !archive.status(id).alive timeout 1d -> over`: a run waits for
//! another to end, and reads how it did, whoever plays that one: the same
//! server, another program over the same folder, or `leash run` alone.

mod support_port;

use leash::{Program, Value};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const RUNS: &str = r#"
use roles { owner, clerk }

type Kept { id: Text, ok: Bool }
type Told { state: Text, why: Text }

tools shelf {
  url: SHELF_URL
  tool store(id: Text) -> Text once "Puts it on the shelf"
}

workflow archive(id: Text) -> Kept {
  call store(id: id) -> _s: Text
  return Kept { id: id, ok: true }
}

main(id: Text) -> Told {
  spawn archive(id) -> kept
  wait until !archive.status(kept).alive timeout 1d -> over
  let a = archive.status(kept)
  if !over { return Told { state: "late", why: "" } }
  return Told { state: a.state, why: a.error ?? "" }
}

test "it is waited for, and what it gave is read" {
  run main(id: "a-1") as owner
  tool store returns "ok"
  run begun archive
  run above main
  expect result.state == "done"
}

test "one that fails is heard of" {
  run main(id: "a-1") as owner
  tool store fails "disk full"
  run begun archive
  expect failed "disk full"
  run above main
  expect result.state == "failed"
  expect result.why.contains("disk full")
}

test "nobody plays it: it stands at the wait" {
  run main(id: "a-1") as owner
  expect waiting
  later 25h
  expect result.state == "late"
}

test "the test says when it ends" {
  given archive("r-9") failed after 2h "disk full"
  run watch(kept: "r-9") as owner
  expect waiting
  later 1h
  expect waiting
  later 90m
  expect result == "failed: disk full"
}

test "in one stretch of time" {
  given archive("r-9") failed after 2h "disk full"
  run watch(kept: "r-9") as owner
  later 1d
  expect result == "failed: disk full"
}

test "for each of several" {
  run many(ids: ["a", "b", "c"]) as owner
  run begun archive(id: "a")
  tool store returns "ok"
  run begun archive(id: "b")
  tool store fails "full"
  expect failed "full"
  run begun archive(id: "c")
  tool store returns "ok"
  run above many
  expect result == "a done, b failed, c done"
}

test "one per subject" {
  given account("ana") done after 3h shows Money { n: 7 } returns "closed"
  run follow(who: "ana") as owner
  later 1d
  expect result == "done with 7"
}

workflow watch(kept: Text) -> Text {
  wait until ["done", "failed"].contains(archive.status(kept).state) timeout 1d
  let a = archive.status(kept)
  return "{a.state}: {a.error ?? ""}"
}

workflow many(ids: List<Text>) -> Text {
  all = for i in ids parallel 10 {
    spawn archive(i) -> kept
    wait until !archive.status(kept).alive timeout 1d
    let a = archive.status(kept)
    yield "{i} {a.state}"
  }
  return all.join(", ")
}

type Money { n: Int }
workflow account(who: Text) -> Text {
  one per who
  shows Money
  show Money { n: 1 }
  wait for signal shut where got.who == who timeout 9d -> got
  return "closed"
}
signal shut: Shut
type Shut { who: Text }

workflow follow(who: Text) -> Text {
  wait until !account.status(who).alive timeout 1d
  let a = account.status(who)
  return "{a.state} with {if a.shown != none { a.shown.n } else { 0 }}"
}
"#;

fn refused(src: &str) -> String {
    match Program::parse(src) {
        Ok(_) => panic!("taken:\n{src}"),
        Err(e) => e.join("\n"),
    }
}

#[test]
fn its_tests_hold_plain_with_crashes_and_in_other_orders() {
    let p = Program::parse(RUNS).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    for r in p.test() {
        assert!(
            r.failures.is_empty(),
            "{}: {}",
            r.name,
            r.failures.join("\n")
        );
    }
    let mut crashes = 0;
    p.crashed(&|_| true, &mut |c| {
        let c = c.unwrap_or_else(|r| panic!("{}: {}", r.name, r.failures.join("\n")));
        assert!(c.broken.is_empty(), "{:?}", c.broken);
        crashes += c.lines;
    });
    assert!(crashes > 100, "{crashes}");
    p.ordered(&|_| true, &mut |o| {
        let o = o.unwrap_or_else(|r| panic!("{}: {}", r.name, r.failures.join("\n")));
        assert!(o.broken.is_empty(), "{:?}", o.broken);
    });
}

#[test]
fn what_cannot_be_waited_for_is_said_with_the_way_to_write_it() {
    let src = |step: &str, access: &str| {
        format!(
            r#"
use roles {{ owner, clerk, guest }}
workflow archive(id: Text) -> Text {{
  access {{ run: [owner, clerk]  watch: [owner] }}
  return id
}}
workflow asks(id: Text, ids: List<Text>) -> Text {{
  access {{ run: [{access}] }}
  {step}
  return "x"
}}
"#
        )
    };
    let wait = "wait until !archive.status(id).alive timeout 1d";
    Program::parse(&src(wait, "owner")).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    for (step, access, why) in [
        // Who may not see how it stands waits for nothing of it.
        (wait, "guest", "may see how it stands"),
        (
            "wait until ids.all(x => !archive.status(x).alive) timeout 1d",
            "owner",
            "wait for each, `for x in ... parallel 10 { wait until !archive.status(x).alive timeout 3d }`",
        ),
        (
            "wait until !archive.status(3).alive timeout 1d",
            "owner",
            "what says which run of `archive`",
        ),
        (
            "wait until archive.status(id).gone timeout 1d",
            "owner",
            "gone",
        ),
        (
            "wait until id == \"x\" timeout 1d",
            "owner",
            "another run (`archive.status(id).alive`)",
        ),
    ] {
        let said = refused(&src(step, access));
        assert!(said.contains(why), "{step}: {said}");
    }
    let begins = r#"
use roles { owner }
workflow archive(id: Text) -> Text { return id }
workflow after() -> Text {
  when archive.status("r-1").alive as owner
  return "x"
}
"#;
    let said = refused(begins);
    assert!(said.contains("begins no other run"), "{said}");
}

// ---- played by programs --------------------------------------------------------

const SERVED: &str = r#"
use roles { owner }
workflow child(n: Int) -> Int {
  ask owner -> good: Bool { label: "Is it good?"  show: n  timeout 1h then abort }
  ensure good else "{n} went wrong"
  return n * 2
}
main(n: Int) -> Text {
  spawn child(n) -> kid
  wait until child.status(kid).asks != [] timeout 1h -> asked
  wait until !child.status(kid).alive timeout 1h -> over
  let c = child.status(kid)
  return "{asked} {over} {c.state} {c.result ?? 0} {c.error ?? "-"}"
}
workflow desk(who: Text) -> Text {
  one per who
  wait 3s
  return "{who} is served"
}
workflow next(who: Text) -> Text {
  wait until !desk.status(who).alive timeout 1h
  let d = desk.status(who)
  return d.result ?? "nobody"
}
workflow short(n: Int) -> Int {
  wait 2s
  ensure n < 5 else "too many"
  return n
}
workflow alone(n: Int) -> Text {
  spawn short(n) -> kid
  wait until !short.status(kid).alive timeout 1h
  let c = short.status(kid)
  return "{c.state} {c.result ?? 0} {c.error ?? "-"}"
}
"#;

struct Killed(Child);

impl Drop for Killed {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn project(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("leash-ended-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("runs")).unwrap();
    std::fs::write(dir.join("main.leash"), SERVED).unwrap();
    dir
}

fn leash(dir: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_leash"));
    c.current_dir(dir)
        .env_remove("LEASH_TOKEN")
        // Half a minute between two sweeps: what is quicker was told.
        .env("LEASH_SWEEP_SECS", "30")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    c
}

fn until<T>(secs: u64, what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let began = Instant::now();
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(began.elapsed() < Duration::from_secs(secs), "never {what}");
        std::thread::sleep(Duration::from_millis(30));
    }
}

struct Served {
    base: String,
    _child: Killed,
}

impl Served {
    fn new(dir: &Path) -> Served {
        let port = support_port::free_port().to_string();
        let args = ["serve", ".", "--runs", "runs", "--port", &port];
        let child = Killed(leash(dir).args(args).spawn().unwrap());
        let base = format!("http://127.0.0.1:{port}");
        until(20, "up", || {
            ureq::get(&format!("{base}/health")).call().ok().map(|_| ())
        });
        Served {
            base,
            _child: child,
        }
    }
    fn begin(&self, workflow: &str, inputs: Value) -> String {
        let said: Value = ureq::post(&format!("{}/runs", self.base))
            .send_json(json!({"workflow": workflow, "inputs": inputs, "as": "owner"}))
            .unwrap()
            .into_json()
            .unwrap();
        said["id"].as_str().unwrap().to_string()
    }
    fn is(&self, run: &str, state: &str, secs: u64) -> Value {
        until(secs, &format!("{run} {state}"), || {
            let said = ureq::get(&format!("{}/runs/{run}", self.base))
                .call()
                .ok()?;
            let said: Value = said.into_json().unwrap();
            Some(said).filter(|s| s["state"] == state)
        })
    }
    fn answers(&self, run: &str, how: &str) {
        let url = format!("{}/runs/{run}/answers", self.base);
        let asked = self.is(run, "waiting", 10);
        let id = &asked["pending"][0]["id"];
        let body = json!({"ask": id, "answer": "provide", "value": how == "yes", "as": "owner"});
        ureq::post(&url).send_json(body).unwrap();
    }
}

/// The run that this one began, once it has.
fn its_child(dir: &Path, run: &str) -> String {
    let journal = dir.join("runs").join(format!("{run}.jsonl"));
    until(10, "a child", || {
        leash::spawned(&journal.to_string_lossy()).ok()?.pop()
    })
}

#[test]
fn a_server_goes_on_with_a_run_as_the_one_it_began_asks_and_ends() {
    let dir = project("served");
    let s = Served::new(&dir);
    for (n, how, ends, last) in [
        (4, "yes", "done", "true true done 8 -"),
        (
            5,
            "no",
            "failed",
            "true true failed 0 ensure failed: good: 5 went wrong",
        ),
    ] {
        let run = s.begin("main", json!({"n": n}));
        let kid = its_child(&dir, &run);
        // It waits for the end now: the question was heard of.
        until(10, "the second wait", || {
            let of = s.is(&run, "waiting", 10);
            let cond = of["waits_until"][0]["cond"].as_str()?.to_string();
            cond.contains("alive").then_some(())
        });
        s.answers(&kid, how);
        s.is(&kid, ends, 10);
        assert_eq!(s.is(&run, "done", 10)["output"], last);
    }
    drop(s);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The one waited for is of another program over the same folder; a server
/// that starts after it ended goes on with who waited, too.
#[test]
fn one_that_another_program_plays_is_waited_for() {
    let dir = project("beside");
    let desk = |who: &str| {
        let inputs = json!({"who": who}).to_string();
        let args = [
            "run",
            ".",
            "--workflow",
            "desk",
            "--as",
            "owner",
            "--runs",
            "runs",
        ];
        let mut c = leash(&dir);
        Killed(c.args(args).args(["--input", &inputs]).spawn().unwrap())
    };
    let s = Served::new(&dir);
    let _ana = desk("ana");
    std::thread::sleep(Duration::from_millis(500));
    let next = s.begin("next", json!({"who": "ana"}));
    s.is(&next, "waiting", 3);
    assert_eq!(s.is(&next, "done", 15)["output"], "ana is served");
    // And one that nobody began is over already.
    let none = s.begin("next", json!({"who": "eve"}));
    assert_eq!(s.is(&none, "done", 10)["output"], "nobody");
    let mut bob = desk("bob");
    std::thread::sleep(Duration::from_millis(500));
    let next = s.begin("next", json!({"who": "bob"}));
    s.is(&next, "waiting", 3);
    drop(s);
    bob.0.wait().unwrap();
    let s = Served::new(&dir);
    assert_eq!(s.is(&next, "done", 15)["output"], "bob is served");
    drop(s);
    let _ = std::fs::remove_dir_all(&dir);
}

/// With no server, the run that ends goes on with those that wait for it.
#[test]
fn with_no_server_who_waits_goes_on_as_the_other_ends() {
    let dir = project("alone");
    let ends = |n: i64, how: &str| {
        let journal = format!("runs/a{n}.jsonl");
        let inputs = json!({ "n": n }).to_string();
        let mut c = leash(&dir);
        c.stdout(Stdio::piped());
        c.args(["run", ".", "--workflow", "alone", "--as", "owner"]);
        let said = c.args(["--input", &inputs, "--journal", &journal]).output();
        let said = String::from_utf8_lossy(&said.unwrap().stdout).to_string();
        assert!(
            said.contains("goes on by itself as the run it waits for ends"),
            "{said}"
        );
        let path = dir.join(&journal).to_string_lossy().to_string();
        let end = until(20, "the end", || {
            let s = leash::status(&path).ok()?;
            (s["state"] == "done").then(|| s["output"].clone())
        });
        assert_eq!(end, how);
        // Its record is a test of the program, which holds.
        let mut c = leash(&dir);
        c.args(["test", ".", "--from", &journal]);
        c.stderr(Stdio::piped()).stdout(Stdio::piped());
        let out = c.output().unwrap();
        let told = String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr);
        assert!(told.contains("it passes"), "{told}");
        assert!(told.contains("given short("), "{told}");
    };
    ends(3, "done 3 -");
    ends(7, "failed 0 ensure failed: n < 5: too many");
    let _ = std::fs::remove_dir_all(&dir);
}
