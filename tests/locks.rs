//! `lock account(id: Text)` and `hold account(id) { ... }`: what one run does
//! at a time. Played on a real board file, with real journals, by several
//! runs at once, as the command line and the server do.

#[cfg(unix)]
mod support_port;

use leash::board::{Board, FileBoard};
use leash::host::{open_spec, Call, Host, Stopper, ToolSpec, Turn, TurnRequest};
use leash::{Engine, Outcome, Program};
use serde_json::{json, Map, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const PROGRAM: &str = r#"
use roles { owner }

api bank {
  url: "http://bank.invalid"
  tool enter(place: Text) -> Text  once post "/enter"  "Goes in, works, and comes out."
}

lock account(id: Text)
lock prices
lock gpu at most 2

workflow pay(id: Text) -> Text {
  hold account(id) {
    call enter(place: id) -> said: Text
  }
  return said
}

workflow pay_twice(id: Text) -> Text {
  hold account(id) {
    call enter(place: id) -> once: Text
    call enter(place: id) -> said: Text
  }
  return said
}

workflow move_money(from: Text, to: Text) -> Text {
  hold account(from), account(to) {
    call enter(place: "both") -> said: Text
  }
  return said
}

workflow read_prices() -> Text {
  hold prices shared {
    call enter(place: "readers") -> said: Text
  }
  return said
}

workflow write_prices() -> Text {
  hold prices {
    call enter(place: "writer") -> said: Text
  }
  return said
}

workflow train() -> Text {
  hold gpu {
    call enter(place: "gpu") -> said: Text
  }
  return said
}

workflow try_pay(id: Text) -> Text {
  notes { last: Text = "" }
  hold account(id) within 0s {
    call enter(place: id) -> said: Text
    note last = "paid"
  } else {
    note last = "busy"
  }
  return last
}

workflow now_or_not(id: Text) -> Text {
  let said = hold account(id) within 0s {
    call enter(place: id) -> answer: Text
    yield "{answer}, now"
  } else {
    yield "not now"
  }
  return said
}

workflow soon(id: Text) -> Text {
  hold account(id) within 1s {
    call enter(place: id) -> said: Text
  }
  return said
}

workflow asks(id: Text) -> Text {
  hold account(id) {
    ask owner -> ok: Approval { label: "Pay?" }
    call enter(place: id) -> said: Text
  }
  return said
}

workflow first(ids: List<Text>) -> List<Text> {
  paid = for id in ids {
    hold account(id) {
      call enter(place: id) -> said: Text
      yield said
      break
    }
  }
  return paid
}

workflow aside(ids: List<Text>) -> List<Text> {
  let paid = for id in ids isolated as apart {
    hold account(id) within 0s {
      ensure id != "bad" else "a bad one"
      call enter(place: id) -> said: Text
      yield said
    }
  }
  ask owner -> ok: Approval { label: "On?" }
  return paid + apart.map(x => "{x.0}: {x.1}")
}

workflow every(ids: List<Text>) -> List<Text> {
  paid = for id in ids parallel 8 {
    hold account(id) {
      call enter(place: id) -> said: Text
      yield said
    }
  }
  return paid
}
"#;

/// Where the runs go in: how many are in each place now, and the most there
/// ever were at once.
#[derive(Clone, Default)]
struct Bank {
    inside: Arc<Mutex<std::collections::HashMap<String, (usize, usize)>>>,
    entered: Arc<AtomicUsize>,
    stays_ms: u64,
    fails: Arc<Mutex<bool>>,
    stops: Option<Stopper>,
    /// Held up inside until this many are in the place at once.
    together: usize,
}

impl Bank {
    fn most(&self, place: &str) -> usize {
        self.inside.lock().unwrap().get(place).map_or(0, |p| p.1)
    }
    fn now(&self, place: &str) -> usize {
        self.inside.lock().unwrap().get(place).map_or(0, |p| p.0)
    }
}

impl Host for Bank {
    fn turn(&mut self, _: &TurnRequest) -> Result<Turn, String> {
        Err("no model in this test".into())
    }
    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        open_spec(full)
    }
    fn tool(&mut self, _: &str, args: &Value) -> Result<Value, String> {
        let place = args["place"].as_str().unwrap_or("").to_string();
        self.entered.fetch_add(1, Ordering::SeqCst);
        {
            let mut all = self.inside.lock().unwrap();
            let p = all.entry(place.clone()).or_default();
            p.0 += 1;
            p.1 = p.1.max(p.0);
        }
        if let Some(s) = &self.stops {
            s.stop("owner", "enough");
        }
        let began = Instant::now();
        while self.most(&place) < self.together && began.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(2));
        }
        std::thread::sleep(Duration::from_millis(self.stays_ms));
        self.inside.lock().unwrap().get_mut(&place).unwrap().0 -= 1;
        if *self.fails.lock().unwrap() {
            return Err("the bank is shut".into());
        }
        Ok(json!(format!("in {place}")))
    }
    fn judge(&mut self, _: &leash::ast::AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        None
    }
    fn handler(&mut self, _: &Call) -> Result<(), String> {
        Ok(())
    }
    fn fork(&self) -> Option<Box<dyn Host + '_>> {
        Some(Box::new(self.clone()))
    }
}

/// The board of the runs, counting what is asked of it.
struct Counted(FileBoard, Arc<AtomicUsize>);

impl Board for Counted {
    fn read(&self) -> Result<Map<String, Value>, String> {
        self.0.read()
    }
    fn post(
        &self,
        key: &str,
        name: &str,
        add: bool,
        v: &Value,
        from: &Value,
    ) -> Result<Value, String> {
        self.0.post(key, name, add, v, from)
    }
    fn keep(
        &self,
        f: &mut dyn FnMut(&mut Value) -> Result<Value, String>,
    ) -> Result<Value, String> {
        self.1.fetch_add(1, Ordering::SeqCst);
        self.0.keep(f)
    }
}

struct Office {
    dir: PathBuf,
    program: Program,
    asked: Arc<AtomicUsize>,
}

impl Office {
    fn new(name: &str) -> Office {
        Office::of(name, PROGRAM)
    }
    fn of(name: &str, src: &str) -> Office {
        let dir = std::env::temp_dir().join(format!("leash-locks-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Office {
            dir,
            program: Program::parse(src).unwrap_or_else(|e| panic!("{}", e.join("\n"))),
            asked: Default::default(),
        }
    }
    fn journal(&self, run: &str) -> String {
        self.dir
            .join(format!("{run}.jsonl"))
            .to_string_lossy()
            .into()
    }
    fn engine(&self, bank: &Bank, run: &str) -> Engine<'_> {
        let mut e = Engine::new(&self.program, bank.clone())
            .journal(&self.journal(run))
            .board(Counted(
                FileBoard(self.dir.join("board.json")),
                self.asked.clone(),
            ));
        if let Some(s) = &bank.stops {
            e = e.stopper(s);
        }
        e
    }
    fn go(&self, bank: &Bank, run: &str, workflow: &str, inputs: Value) -> Outcome {
        self.played(self.engine(bank, run), workflow, inputs)
    }
    fn played(&self, e: Engine<'_>, workflow: &str, inputs: Value) -> Outcome {
        e.run(Some(workflow), &inputs, &json!({}), "owner")
            .unwrap()
            .outcome
    }
    /// The runs, each in a thread of its own, all at once.
    fn at_once(&self, bank: &Bank, runs: &[(&str, Value)]) -> Vec<Outcome> {
        std::thread::scope(|s| {
            let all: Vec<_> = runs
                .iter()
                .enumerate()
                .map(|(i, (w, v))| s.spawn(move || self.go(bank, &format!("{w}{i}"), w, v.clone())))
                .collect();
            all.into_iter().map(|h| h.join().unwrap()).collect()
        })
    }
    fn events(&self, run: &str, kind: &str) -> Vec<Value> {
        std::fs::read_to_string(self.journal(run))
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str::<Value>(l).unwrap())
            .filter(|e| e["kind"].as_str().unwrap().starts_with(kind))
            .collect()
    }
    fn kinds(&self, run: &str) -> Vec<String> {
        let all = self.events(run, "lock.");
        all.iter()
            .map(|e| e["kind"].as_str().unwrap()[5..].to_string())
            .collect()
    }
    fn notes(&self, of: &str) -> Value {
        let op = leash::keep::Op::Notes {
            workflow: of.into(),
        };
        leash::board::kept(&FileBoard(self.dir.join("board.json")), "", &op, 0).unwrap()
    }
    fn held(&self) -> Value {
        leash::keep_admin::locks(&FileBoard(self.dir.join("board.json"))).unwrap()
    }
    fn whole(&self, run: &str) {
        let a = self.program.audit(&self.journal(run)).unwrap();
        assert!(
            a.problems.is_empty() && a.remaining.is_empty(),
            "{:?} {:?}",
            a.problems,
            a.remaining
        );
    }
}

fn done(o: Outcome) -> Value {
    match o {
        Outcome::Done(v) => v,
        other => panic!("{other:?}"),
    }
}

fn failed(o: Outcome) -> String {
    match o {
        Outcome::Failed(m) => m,
        other => panic!("{other:?}"),
    }
}

fn bank(stays_ms: u64) -> Bank {
    Bank {
        stays_ms,
        ..Default::default()
    }
}

#[test]
fn one_run_at_a_time_for_each_key() {
    let o = Office::new("mutex");
    let b = bank(20);
    let mut runs: Vec<(&str, Value)> = vec![("pay", json!({"id": "A"})); 6];
    runs.extend(vec![("pay", json!({"id": "B"})); 3]);
    for out in o.at_once(&b, &runs) {
        done(out);
    }
    assert_eq!((b.most("A"), b.most("B")), (1, 1));
    assert_eq!(b.entered.load(Ordering::SeqCst), 9);
    assert_eq!(o.held(), json!([]));
    o.whole("pay3");
}

/// The next in line begins when the one before it ends, however long it has
/// waited: it is woken, and does not only look again from time to time.
#[test]
fn the_next_in_line_begins_at_once() {
    let o = Office::new("handover");
    let b = bank(1600);
    std::thread::scope(|s| {
        s.spawn(|| done(o.go(&b, "first", "pay", json!({"id": "A"}))));
        std::thread::sleep(Duration::from_millis(100));
        s.spawn(|| done(o.go(&b, "second", "pay", json!({"id": "A"}))));
    });
    let at = |run: &str, kind: &str| {
        let e = o.events(run, "lock.");
        let e = e.iter().find(|e| e["kind"] == kind).unwrap();
        e["ts"].as_i64().unwrap()
    };
    let gap = at("second", "lock.taken") - at("first", "lock.released");
    assert!(gap < 300, "{gap} ms");
}

/// `both` holds A and B; a run for A, and one for B, wait for it. It is told
/// the two in either order, and nobody waits for ever.
#[test]
fn two_locks_are_taken_together() {
    let o = Office::new("both");
    let b = bank(5);
    let mut runs = vec![];
    for _ in 0..4 {
        runs.push(("move_money", json!({"from": "A", "to": "B"})));
        runs.push(("move_money", json!({"from": "B", "to": "A"})));
        runs.push(("pay", json!({"id": "A"})));
    }
    // One account twice is one lock.
    runs.push(("move_money", json!({"from": "A", "to": "A"})));
    for out in o.at_once(&b, &runs) {
        done(out);
    }
    assert_eq!((b.most("both"), b.most("A")), (1, 1));
    assert_eq!(o.held(), json!([]));
}

#[test]
fn readers_read_together_and_a_writer_writes_alone() {
    let o = Office::new("rw");
    let mut readers = bank(30);
    // Each reader stays until three are in at once: one at a time, they
    // would never leave.
    readers.together = 3;
    let writers = bank(10);
    std::thread::scope(|s| {
        let (o, readers, writers) = (&o, &readers, &writers);
        for i in 0..3 {
            s.spawn(move || done(o.go(readers, &format!("r{i}"), "read_prices", json!({}))));
        }
        for i in 0..3 {
            s.spawn(move || {
                while readers.most("readers") < 3 {
                    std::thread::sleep(Duration::from_millis(1));
                }
                done(o.go(writers, &format!("w{i}"), "write_prices", json!({})));
                assert_eq!(readers.now("readers"), 0);
            });
        }
    });
    assert_eq!(readers.most("readers"), 3);
    assert_eq!(writers.most("writer"), 1);
}

#[test]
fn so_many_at_once_and_no_more() {
    let o = Office::new("gpu");
    let mut b = bank(10);
    b.together = 2;
    for out in o.at_once(&b, &vec![("train", json!({})); 6]) {
        done(out);
    }
    assert_eq!(b.most("gpu"), 2);
}

#[test]
fn not_had_in_time() {
    let o = Office::new("late");
    let b = bank(0);
    // A run that asks a person while it holds the account.
    assert!(matches!(
        o.go(&b, "asks", "asks", json!({"id": "A"})),
        Outcome::Waiting
    ));
    assert_eq!(o.held()[0]["lock"], "account(\"A\")");
    assert_eq!(o.held()[0]["held"][0]["by"], "asks");
    // With an `else`, that is what is played; played again, the same.
    assert_eq!(done(o.go(&b, "try", "try_pay", json!({"id": "A"}))), "busy");
    assert_eq!(o.kinds("try"), ["timeout"]);
    o.whole("try");
    assert_eq!(done(o.go(&b, "try", "try_pay", json!({"id": "A"}))), "busy");
    for _ in 0..2 {
        let said = o.go(&b, "now", "now_or_not", json!({"id": "A"}));
        assert_eq!(done(said), "not now");
    }
    // Another account is not the same lock.
    assert_eq!(
        done(o.go(&b, "tryB", "try_pay", json!({"id": "B"}))),
        "paid"
    );
    for _ in 0..2 {
        let said = o.go(&b, "nowB", "now_or_not", json!({"id": "B"}));
        assert_eq!(done(said), "in B, now");
    }
    // Without one, the step fails, and says who has it.
    let m = failed(o.go(&b, "soon", "soon", json!({"id": "A"})));
    assert!(
        m.contains("not had within 1s: run ")
            && m.contains("(`asks`) holds `account(\"A\")` since"),
        "{m}"
    );
    assert_eq!(o.kinds("soon"), ["waiting", "timeout"]);
    // Nobody is left in line, and the run that asked still has it.
    assert_eq!(o.held()[0]["waiting"], json!([]));
    leash::answer(&o.journal("asks"), "1.2", "approve", None, "owner").unwrap();
    assert_eq!(done(o.go(&b, "asks", "asks", json!({}))), "in A");
    assert_eq!(o.kinds("asks"), ["taken", "released"]);
    assert_eq!(o.held(), json!([]));
    // Freed, the run that failed has still failed, for the same reason.
    assert_eq!(failed(o.go(&b, "soon", "soon", json!({}))), m);
    assert_eq!(o.kinds("soon"), ["waiting", "timeout"]);
}

#[test]
fn whichever_way_the_block_ends_it_is_let_go_of() {
    let o = Office::new("ends");
    let b = bank(0);
    // `break` leaves the loop around it.
    assert_eq!(
        done(o.go(&b, "first", "first", json!({"ids": ["A", "B"]}))),
        json!(["in A"])
    );
    assert_eq!(o.held(), json!([]));
    // It fails.
    *b.fails.lock().unwrap() = true;
    failed(o.go(&b, "fails", "pay", json!({"id": "A"})));
    assert_eq!(o.kinds("fails"), ["taken", "released"]);
    assert_eq!(o.held(), json!([]));
    // Played again it fails the same way, and takes nothing for it.
    *b.fails.lock().unwrap() = false;
    let m = failed(o.go(&b, "fails", "pay", json!({})));
    assert!(m.contains("the bank is shut"), "{m}");
    assert_eq!(o.kinds("fails"), ["taken", "released"]);
    // It is told to stop while it holds it.
    let mut stopped = bank(0);
    stopped.stops = Some(Stopper::new());
    let out = o.go(&stopped, "stopped", "pay_twice", json!({"id": "A"}));
    assert!(matches!(out, Outcome::Cancelled(_)), "{out:?}");
    assert_eq!(o.held(), json!([]));
    let out = o.go(&b, "stopped", "pay_twice", json!({}));
    assert!(matches!(out, Outcome::Cancelled(_)), "{out:?}");
    assert_eq!(o.kinds("stopped"), ["taken", "released"]);
}

/// An item set aside for a failure under a lock, or for the lock itself, is
/// set aside the same way when the run goes on another day.
#[test]
fn an_item_that_failed_fails_the_same_way_again() {
    let o = Office::new("aside");
    let b = bank(0);
    assert!(matches!(
        o.go(&b, "asks", "asks", json!({"id": "B"})),
        Outcome::Waiting
    ));
    let ids = json!({"ids": ["A", "bad", "B"]});
    assert!(matches!(o.go(&b, "aside", "aside", ids), Outcome::Waiting));
    let lock = |k: &str| o.events("aside", k).len();
    let was = (
        lock("lock.taken"),
        lock("lock.released"),
        lock("lock.timeout"),
    );
    assert_eq!(was, (2, 2, 1));
    // `B` is free by now, and the item that did not have it still did not.
    leash::answer(&o.journal("asks"), "1.2", "approve", None, "owner").unwrap();
    done(o.go(&b, "asks", "asks", json!({})));
    let ask = leash::pending(&o.journal("aside")).unwrap()[0]["data"]["id"].clone();
    leash::answer(
        &o.journal("aside"),
        ask.as_str().unwrap(),
        "approve",
        None,
        "owner",
    )
    .unwrap();
    let went_in = b.entered.load(Ordering::SeqCst);
    let out = done(o.go(&b, "aside", "aside", json!({})));
    assert_eq!(out[0], "in A");
    assert!(out[1].as_str().unwrap().contains("a bad one"), "{out}");
    assert!(
        out[2].as_str().unwrap().contains("not had within 0s"),
        "{out}"
    );
    assert_eq!(b.entered.load(Ordering::SeqCst), went_in);
    assert_eq!(
        was,
        (
            lock("lock.taken"),
            lock("lock.released"),
            lock("lock.timeout")
        )
    );
}

/// The process died inside the block: the lock is still its own. Nobody else
/// has it, and played again the run goes on where it was.
#[test]
fn a_run_cut_short_holds_what_it_held() {
    let o = Office::new("crash");
    let b = bank(0);
    done(o.go(&b, "a", "pay", json!({"id": "A"})));
    let text = std::fs::read_to_string(o.journal("a")).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    let cut = lines.iter().position(|l| l.contains("lock.taken")).unwrap() + 1;
    std::fs::write(o.journal("a"), lines[..cut].join("\n") + "\n").unwrap();
    let run = o.events("a", "run.started")[0]["data"]["id"].clone();
    let addr = o.events("a", "lock.taken")[0]["addr"].clone();
    let held = json!({"id": format!("{}:{}", run.as_str().unwrap(), addr.as_str().unwrap()), "run": run, "by": "pay", "shared": false, "at": 1});
    let mut board: Value =
        serde_json::from_str(&std::fs::read_to_string(o.dir.join("board.json")).unwrap()).unwrap();
    board["kept"]["locks"]["held"] = json!({"account(\"A\")": [held]});
    std::fs::write(o.dir.join("board.json"), board.to_string()).unwrap();

    assert_eq!(done(o.go(&b, "b", "try_pay", json!({"id": "A"}))), "busy");
    assert_eq!(done(o.go(&b, "a", "pay", json!({}))), "in A");
    assert_eq!(o.kinds("a"), ["taken", "released"]);
    assert_eq!(o.held(), json!([]));

    // Freed by a person meanwhile, it takes it again: on record.
    std::fs::write(o.journal("a"), lines[..cut].join("\n") + "\n").unwrap();
    std::fs::write(o.dir.join("board.json"), board.to_string()).unwrap();
    let keyed = |k: &str| {
        leash::keep_admin::lock_free(
            &o.program.file,
            &FileBoard(o.dir.join("board.json")),
            "account",
            &[k.to_string()],
        )
        .unwrap()
    };
    assert_eq!(keyed("B")["released"], 0);
    assert_eq!(keyed("A")["runs"], json!([run]));
    assert_eq!(done(o.go(&b, "a", "pay", json!({}))), "in A");
    assert_eq!(o.kinds("a"), ["taken", "released", "taken", "released"]);
    assert_eq!(o.events("a", "lock.released")[0]["data"]["lost"], true);
}

/// A run that has ended is read back, and the board is asked nothing of its
/// locks: another run may hold them by now.
#[test]
fn a_run_that_has_ended_takes_nothing_again() {
    let o = Office::new("replay");
    let b = bank(0);
    done(o.go(&b, "a", "pay", json!({"id": "A"})));
    assert!(matches!(
        o.go(&b, "asks", "asks", json!({"id": "A"})),
        Outcome::Waiting
    ));
    let (before, went_in) = (o.held(), b.entered.load(Ordering::SeqCst));
    let began = Instant::now();
    assert_eq!(done(o.go(&b, "a", "pay", json!({}))), "in A");
    assert!(began.elapsed() < Duration::from_secs(5));
    assert_eq!(o.held(), before);
    assert_eq!(b.entered.load(Ordering::SeqCst), went_in);
}

/// Told not to stay, a run that waits is parked: its journal says for what,
/// its place in the line is kept, and played again it goes on.
#[test]
fn a_run_that_waits_long_is_parked() {
    let o = Office::new("parked");
    let b = bank(0);
    assert!(matches!(
        o.go(&b, "asks", "asks", json!({"id": "A"})),
        Outcome::Waiting
    ));
    let parked = || o.played(o.engine(&b, "p").parked_after(0), "pay", json!({"id": "A"}));
    assert!(matches!(parked(), Outcome::Waiting));
    let s = leash::status(&o.journal("p")).unwrap();
    assert_eq!(s["state"], "waiting");
    assert_eq!(s["waits_lock"][0]["locks"], json!(["account(\"A\")"]));
    assert_eq!(s["waits_lock"][0]["by"][0]["by"], "asks");
    assert!(s["wakes_at"].is_u64());
    // It came first: the lock is free, and one that comes now waits.
    leash::answer(&o.journal("asks"), "1.2", "approve", None, "owner").unwrap();
    done(o.go(&b, "asks", "asks", json!({})));
    assert_eq!(done(o.go(&b, "try", "try_pay", json!({"id": "A"}))), "busy");
    assert_eq!(done(parked()), "in A");
    assert_eq!(o.kinds("p"), ["waiting", "taken", "released"]);
    let s = leash::status(&o.journal("p")).unwrap();
    assert_eq!(
        (&s["state"], &s["waits_lock"]),
        (&json!("done"), &json!([]))
    );
    // The wait is a span of the trace, from when it began to when it was over.
    let trace = leash::trace::otlp(&leash::trace::read(&o.journal("p")).unwrap(), "leash").unwrap();
    let spans = trace["resourceSpans"][0]["scopeSpans"][0]["spans"]
        .as_array()
        .unwrap()
        .clone();
    let wait = spans
        .iter()
        .find(|s| s["name"] == "lock account(\"A\")")
        .unwrap();
    let held_by = json!({"key": "leash.lock.taken", "value": {"boolValue": true}});
    assert!(
        wait["attributes"].as_array().unwrap().contains(&held_by),
        "{wait}"
    );
    assert!(wait["endTimeUnixNano"].as_str() > wait["startTimeUnixNano"].as_str());
}

/// Who runs a workflow waits for what it takes: whether it is run, started
/// or offered to an agent as a tool.
#[test]
fn the_order_of_the_locks_is_held_through_what_a_block_plays() {
    let program = |first: &str, second: &str, steps: &str| {
        let src = format!(
            r#"lock {first}
lock {second}
agent a {{ provider: http url: "http://agent.invalid" }}

/// Pays an account.
public workflow pay(id: Text) -> Text {{
  hold account(id) {{ say "in" }}
  return "x"
}}

main {{
  agent: a
  hold deploy {{
    {steps}
  }}
  return "x"
}}
"#
        );
        match Program::parse(&src) {
            Ok(_) => "nothing".into(),
            Err(e) => e.join("\n"),
        }
    };
    let (account, deploy) = ("account(id: Text)", "deploy");
    for steps in [
        "run pay(\"a\") -> x",
        "start pay(\"a\") -> job\n await job -> x",
        "task t -> out: Text { goal: \"pay\" tools: [pay] ensure out != \"\" else \"empty\" }",
    ] {
        assert_eq!(program(deploy, account, steps), "nothing", "{steps}");
        let said = program(account, deploy, steps);
        let why = "`account` is taken by `pay`, played here, while `deploy` is held";
        assert!(said.contains(why), "{steps}\n  says: {said}");
    }
    // A run of its own: this one does not wait for it.
    assert_eq!(
        program(account, deploy, "spawn pay(\"a\") -> child"),
        "nothing"
    );
}

/// The items of one run are no less apart than two runs are.
#[test]
fn items_side_by_side_take_turns() {
    let o = Office::new("items");
    let b = bank(5);
    let ids = ["A", "A", "B", "A", "B", "A"];
    let out = done(o.go(&b, "every", "every", json!({ "ids": ids })));
    assert_eq!(out.as_array().unwrap().len(), 6);
    assert_eq!((b.most("A"), b.most("B")), (1, 1));
    assert_eq!(o.held(), json!([]));
    o.whole("every");
}

// ---- in the language: tests, and what the compiler refuses ----

fn tested(src: &str) {
    let p = Program::parse(src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    for t in p.test() {
        assert!(t.failures.is_empty(), "{}: {:?}", t.name, t.failures);
    }
}

#[test]
fn a_test_says_what_another_run_holds() {
    tested(
        r#"
type Side = "left" | "right"
lock account(id: Text)
lock belt(line: Int, side: Side)
lock deploy
lock gpu at most 2

workflow pay(id: Text) -> Text {
  hold account(id) within 10m {
    let said = "paid {id}"
  }
  return said
}

workflow turn(side: Side) -> Text {
  let line = 3
  said = if side == "left" {
    hold belt(line, side) within 0s { yield "turned" } else { yield "in use" }
  } else {
    yield "no"
  }
  return said
}

workflow look() -> Text {
  hold deploy shared { say "looks" }
  hold gpu { say "trains" }
  return "ok"
}

test "nobody holds it" {
  run pay(id: "A")
  expect result == "paid A"
  expect event lock.taken
  expect event lock.released
}

test "somebody does" {
  given account("A") held
  run pay(id: "A")
  expect waiting
  expect event lock.waiting
}

test "somebody holds another" {
  given account("B") held
  run pay(id: "A")
  expect result == "paid A"
}

test "for less time than it waits" {
  given account("A") held for 5m
  run pay(id: "A")
  later 5m
  expect result == "paid A"
}

test "for longer" {
  given account("A") held
  run pay(id: "A")
  later 10m
  expect failed
  expect event lock.timeout
}

test "its else" {
  given belt(3, "left") held
  run turn(side: "left")
  expect result == "in use"
}

test "the other side" {
  given belt(3, "right") held
  run turn(side: "left")
  expect result == "turned"
}

test "who reads reads with who reads, and one of two is free" {
  given deploy held shared
  given gpu held
  run look()
  expect result == "ok"
}

test "nobody reads while it is written" {
  given deploy held
  run look()
  expect waiting
}

test "none of two is free" {
  given gpu held
  given gpu held
  run look()
  expect waiting
}
"#,
    );
}

fn refused(steps: &str) -> String {
    let src = format!(
        r#"type Shop {{ name: Text }}
lock account(id: Text)
lock prices
lock gpu at most 2

workflow inner() -> Int {{
  hold account("x") {{ say "in" }}
  return 1
}}

workflow w(id: Text, n: Int) -> Text {{
{steps}
  return "b"
}}
"#
    );
    match Program::parse(&src) {
        Ok(_) => "nothing".into(),
        Err(e) => e.join("\n"),
    }
}

#[test]
fn what_would_wait_for_ever_or_hold_nothing_is_refused() {
    for (steps, says) in [
        ("hold account(id) { say \"x\" }", "nothing"),
        ("hold account(id) { hold prices { say \"x\" } }", "nothing"),
        ("hold account(id), account(\"b\") { say \"x\" }", "nothing"),
        (
            "hold acount(id) { say \"x\" }",
            "no lock `acount` (did you mean `account`?)",
        ),
        (
            "hold deploy { say \"x\" }",
            "it is declared at the top of a file, `lock deploy`",
        ),
        (
            "hold account { say \"x\" }",
            "held by its key (id): 1 value, and got 0",
        ),
        ("hold prices(id) { say \"x\" }", "lock `prices` has no key"),
        (
            "hold account(n) { say \"x\" }",
            "`id` of `account` is an Int, where a Text is expected",
        ),
        ("hold gpu shared { say \"x\" }", "held by up to 2 at once"),
        (
            "hold prices, prices { say \"x\" }",
            "it is one lock, named once",
        ),
        (
            "hold prices { hold account(id) { say \"x\" } }",
            "`account` is declared before `prices`",
        ),
        (
            "hold prices { run inner() -> k }",
            "`account` is taken by `inner`, played here",
        ),
        // An `undo` may be played while what is around it is held.
        (
            "hold prices { say \"x\" undo { hold account(id) { say \"y\" } } }",
            "`account` is taken by an `undo`, played where the work stops in here, while `prices` is held",
        ),
        (
            "hold prices { say \"x\" undo { run inner() -> k } }",
            "`account` is taken by `inner`, which an `undo` plays where the work stops in here, while `prices` is held",
        ),
        (
            "hold account(id) { say \"x\" undo { hold account(\"b\") { say \"y\" } } }",
            "`hold account(a), account(b) { ... }`",
        ),
        (
            "hold account(id) { say \"x\" undo { hold prices { say \"y\" } } }",
            "nothing",
        ),
        // What is held around it, it has.
        (
            "hold prices { say \"x\" undo { hold prices { say \"y\" } } }",
            "nothing",
        ),
        (
            "hold account(id) { say \"x\" undo { hold account(id) { say \"y\" } } }",
            "nothing",
        ),
        (
            "hold account(id) { hold account(\"b\") { say \"x\" } }",
            "`hold account(a), account(b) { ... }`",
        ),
        (
            "hold account(id) shared { run inner() -> k }",
            "it is held `shared` here, by others at the same time too",
        ),
        ("hold prices { return \"a\" }", "would never be played"),
        (
            "hold prices { yield 1 }",
            "give it a name (`name = hold ...`)",
        ),
        ("k = hold prices { yield 1 }\n say \"{k + 1}\"", "nothing"),
        (
            "let k = hold prices { yield 1 }\n say \"{k + 1}\"",
            "nothing",
        ),
        (
            "k = hold prices { yield id }\n say \"{k + 1}\"",
            "cannot add a Text and an Int",
        ),
        (
            "k = hold prices { say \"x\" }",
            "`k = hold ...` needs a `yield` among its steps",
        ),
        (
            "k = hold prices { yield 1 } else { say \"x\" }",
            "and one in its `else`",
        ),
        (
            "k = hold prices { yield 1 } else { yield id }\n say \"{k + 1}\"",
            "one `yield` of `k` gives an Int, another a Text",
        ),
        (
            "hold prices { let z = 1 } else { let z = 2 }\n say \"{z}\"",
            "`z` is read before",
        ),
        (
            "hold prices within soon { say \"x\" }",
            "`soon` is read before anything produces it",
        ),
        (
            "hold prices say \"x\"",
            "the steps played while the lock is held",
        ),
    ] {
        let got = refused(steps);
        assert!(got.contains(says), "{steps}\n  says: {got}\n  not:  {says}");
    }
    for (src, says) in [
        ("lock a\nlock a", "lock `a` is declared twice"),
        ("lock a at most 0", "nobody could ever hold `a`"),
        (
            "type S { n: Text }\nlock a(s: S)",
            "a Text, an Int, an Agent or one of a few texts, not S",
        ),
        ("lock a(x: Text, x: Text)", "two values named `x`"),
    ] {
        let e = Program::parse(src).map(|_| ()).unwrap_err().join("\n");
        assert!(e.contains(says), "{src}\n  says: {e}");
    }
}

/// `lock` and `hold` are words of their own only where they say so.
#[test]
fn both_words_are_still_names() {
    tested(
        r#"
fn lock(x: Int) -> Int = x + 1
workflow w(hold: Int) -> Int {
  let lock = lock(hold)
  return lock + hold
}
test "t" { run w(hold: 1)  expect result == 3 }
"#,
    );
}

// ---- uuid ----

#[test]
fn a_uuid_is_made_once() {
    let src = r#"
use roles { owner }
workflow w() -> Text {
  let id = uuid()
  ask owner -> ok: Approval { label: "?" }
  let other: Text = uuid()
  return "{id} {other}"
}
"#;
    let p = Program::parse(src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let dir = std::env::temp_dir().join(format!("leash-uuid-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let play = |run: &str| {
        let j = dir.join(run).to_string_lossy().to_string();
        let go = || {
            Engine::new(&p, Bank::default())
                .journal(&j)
                .run(None, &json!({}), &json!({}), "owner")
                .unwrap()
                .outcome
        };
        assert!(matches!(go(), Outcome::Waiting));
        let text = std::fs::read_to_string(&j).unwrap();
        let made = text.lines().find(|l| l.contains("uuid.made")).unwrap();
        let made: Value = serde_json::from_str(made).unwrap();
        leash::answer(&j, "1.2", "approve", None, "owner").unwrap();
        let out = done(go()).as_str().unwrap().to_string();
        assert!(
            out.starts_with(made["data"]["value"].as_str().unwrap()),
            "read back"
        );
        assert_eq!(done(go()), out.as_str());
        let a = p.audit(&j).unwrap();
        assert!(a.problems.is_empty() && a.remaining.is_empty());
        out
    };
    let (a, b) = (play("a.jsonl"), play("b.jsonl"));
    let mut all: Vec<&str> = a.split(' ').chain(b.split(' ')).collect();
    all.sort_unstable();
    all.dedup();
    assert_eq!(all.len(), 4, "{all:?}");
}

#[test]
fn in_a_test_a_uuid_is_the_same_each_time() {
    let src = r#"
workflow w() -> List<Text> {
  ids = for x in [1, 2] {
    let id = uuid()
    yield id
  }
  return ids
}
test "t" { run w()  expect result.unique.len == 2  expect result[0] == "nothing" }
"#;
    let said = || {
        let p = Program::parse(&src.replace("result[0]", "result.first")).unwrap();
        format!("{:?}", p.test()[0].failures)
    };
    assert_eq!(said(), said());
}

#[test]
fn a_program_with_a_uuid_of_its_own_keeps_it() {
    tested(
        r#"
fn uuid() -> Text = "mine"
workflow w() -> Text {
  let id = uuid()
  return id
}
test "t" { run w()  expect result == "mine" }
"#,
    );
}

// ---- `leash serve`, and processes that die ----

#[cfg(unix)]
mod served {
    use super::*;
    use std::process::{Child, Command, Stdio};

    const SERVED: &str = r#"
use roles { owner }
lock account(id: Text)

workflow pay(id: Text = "A") -> Text {
  access { run: [owner]  decide: [owner] }
  hold account(id) {
    wait 1s
    let said = "paid {id}"
  }
  return said
}

workflow asks(id: Text = "A") -> Text {
  access { run: [owner]  decide: [owner] }
  hold account(id) {
    ask owner -> ok: Approval { label: "Pay?" }
  }
  return "asked"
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
        let dir =
            std::env::temp_dir().join(format!("leash-lockserve-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("main.leash"), SERVED).unwrap();
        dir
    }

    fn leash(dir: &PathBuf) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_leash"));
        c.current_dir(dir)
            .env_remove("LEASH_TOKEN")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        c
    }

    fn call(method: &str, url: &str, body: Value) -> Value {
        let r = ureq::request(method, url)
            .timeout(Duration::from_secs(20))
            .send_string(&body.to_string());
        let r = match r {
            Ok(r) | Err(ureq::Error::Status(_, r)) => r,
            Err(e) => panic!("{url}: {e}"),
        };
        serde_json::from_str(&r.into_string().unwrap()).unwrap_or(Value::Null)
    }

    fn until<T>(secs: u64, what: &str, mut f: impl FnMut() -> Option<T>) -> T {
        let began = Instant::now();
        loop {
            if let Some(v) = f() {
                return v;
            }
            assert!(began.elapsed().as_secs() < secs, "never: {what}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// The project served, once it answers, and its address.
    fn serve(dir: &PathBuf, args: &[&str]) -> (Killed, String) {
        let port = support_port::free_port();
        let server = Killed(
            leash(dir)
                .args(["serve", ".", "--runs", "runs", "--port", &port.to_string()])
                .args(args)
                .spawn()
                .unwrap(),
        );
        let base = format!("http://127.0.0.1:{port}");
        until(20, "up", || {
            ureq::get(&format!("{base}/health"))
                .call()
                .is_ok()
                .then_some(())
        });
        (server, base)
    }

    /// Nine runs of one second each, for one account, at once: most are
    /// parked long before their turn, and each is woken as the one before it
    /// lets go, not at the server's next sweep, half a minute away.
    #[test]
    fn a_server_plays_the_next_as_the_lock_is_let_go_of() {
        let dir = project("next");
        let (_server, base) = serve(&dir, &[]);
        let url = |p: &str| format!("{base}{p}");
        let start = |w: &str| {
            let v = call("POST", &url("/runs"), json!({"workflow": w, "as": "owner"}));
            v["id"]
                .as_str()
                .unwrap_or_else(|| panic!("{v}"))
                .to_string()
        };
        let began = Instant::now();
        let runs: Vec<String> = (0..9).map(|_| start("pay")).collect();
        let state = |id: &String| {
            let v = call("GET", &url(&format!("/runs/{id}")), json!({}));
            v["state"].as_str().unwrap_or("").to_string()
        };
        until(25, "all paid", || {
            runs.iter().all(|r| state(r) == "done").then_some(())
        });
        assert!(began.elapsed() >= Duration::from_secs(9), "one at a time");
        let parked = runs.iter().filter(|r| {
            let text = std::fs::read_to_string(dir.join(format!("runs/{r}.jsonl"))).unwrap();
            text.contains("lock.waiting")
        });
        assert_eq!(parked.count(), 8);
        assert_eq!(call("GET", &url("/locks"), json!({}))["locks"], json!([]));

        // One that asks holds it until it is answered, or a person frees it.
        let asks = start("asks");
        until(10, "it asks", || (state(&asks) == "waiting").then_some(()));
        let next = start("pay");
        until(10, "it waits", || (state(&next) == "waiting").then_some(()));
        let locks = call("GET", &url("/locks"), json!({}));
        assert_eq!(locks["locks"][0]["held"][0]["by"], "asks", "{locks}");
        assert_eq!(locks["locks"][0]["waiting"][0]["by"], "pay", "{locks}");
        let v = call(
            "POST",
            &url("/locks/account/release"),
            json!({"key": ["A"]}),
        );
        assert_eq!(v["released"], 1, "{v}");
        until(15, "it is paid", || (state(&next) == "done").then_some(()));
    }

    /// Four hundred runs at four locks at once, small boards and large: each
    /// reads a count under its lock and writes it one higher, so a lock that
    /// let two in would lose one of them; and none is forgotten in the line.
    #[test]
    fn a_crowd_at_a_few_locks_is_served_one_by_one() {
        const CROWD: &str = r#"
use roles { owner }
lock till(n: Int)
notes book { a: Int = 0  b: Int = 0  c: Int = 0  d: Int = 0 }

workflow pay(n: Int) -> Text {
  access { run: [owner]  decide: [owner] }
  hold till(n % 4) {
    let seen = [book.a, book.b, book.c, book.d].at(n % 4 + 1)
    wait 5ms
    match n % 4 {
      0 => { note book.a = seen + 1 }
      1 => { note book.b = seen + 1 }
      2 => { note book.c = seen + 1 }
      _ => { note book.d = seen + 1 }
    }
  }
  return "paid"
}

workflow counts() -> List<Int> {
  access { run: [owner]  decide: [owner] }
  return [book.a, book.b, book.c, book.d]
}
"#;
        for (name, whole) in [("crowd", ""), ("crowd-log", "0")] {
            let dir = project(name);
            std::fs::write(dir.join("main.leash"), CROWD).unwrap();
            let port = support_port::free_port();
            let mut c = leash(&dir);
            c.args(["serve", ".", "--runs", "runs", "--port", &port.to_string()]);
            if !whole.is_empty() {
                c.env("LEASH_BOARD_WHOLE", whole);
            }
            let _server = Killed(c.spawn().unwrap());
            let base = format!("http://127.0.0.1:{port}");
            until(20, "up", || {
                let up = ureq::get(&format!("{base}/health")).call();
                up.is_ok().then_some(())
            });
            let url = |p: &str| format!("{base}{p}");
            let runs: Vec<String> = std::thread::scope(|s| {
                let each = |k: usize| {
                    let url = &url;
                    move || {
                        let one = |n: usize| {
                            let body =
                                json!({"workflow": "pay", "as": "owner", "inputs": {"n": n}});
                            let v = call("POST", &url("/runs"), body);
                            v["id"]
                                .as_str()
                                .unwrap_or_else(|| panic!("{v}"))
                                .to_string()
                        };
                        (k..400).step_by(20).map(one).collect::<Vec<_>>()
                    }
                };
                let asked: Vec<_> = (0..20).map(|k| s.spawn(each(k))).collect();
                asked.into_iter().flat_map(|t| t.join().unwrap()).collect()
            });
            let ended = |id: &String| {
                let text = std::fs::read_to_string(dir.join(format!("runs/{id}.jsonl")));
                let text = text.unwrap_or_default();
                assert!(!text.contains("\"run.failed\""), "{text}");
                text.contains("\"run.done\"")
            };
            until(120, "all paid", || runs.iter().all(ended).then_some(()));
            let v = call(
                "POST",
                &url("/runs"),
                json!({"workflow": "counts", "as": "owner"}),
            );
            let id = v["id"].as_str().unwrap().to_string();
            let out = until(20, "counted", || {
                let v = call("GET", &url(&format!("/runs/{id}")), json!({}));
                (v["state"] == "done").then(|| v["output"].clone())
            });
            assert_eq!(out, json!([100, 100, 100, 100]), "{name}");
            assert_eq!(call("GET", &url("/locks"), json!({}))["locks"], json!([]));
        }
    }

    /// Where only one run is played at a time, one that waits for a lock does
    /// not keep the place from those behind it: were each to stay its five
    /// seconds, the last of six would be played half a minute after the lock
    /// is free.
    #[test]
    fn a_run_that_waits_for_a_lock_gives_its_place_to_one_that_wants_it() {
        let quota = SERVED
            .replace("wait 1s", "")
            .replace("lock account", "quota { concurrent 1 }\nlock account");
        let plain = SERVED.replace("wait 1s", "");
        let cases = [
            ("quota", quota, vec![]),
            ("full", plain, vec!["--max-runs", "1"]),
        ];
        for (name, program, args) in cases {
            let dir = project(name);
            std::fs::write(dir.join("main.leash"), program).unwrap();
            let (_server, base) = serve(&dir, &args);
            let url = |p: &str| format!("{base}{p}");
            let state = |id: &str| {
                let v = call("GET", &url(&format!("/runs/{id}")), json!({}));
                v["state"].as_str().unwrap_or("").to_string()
            };
            let start = |w: &str| {
                let v = call("POST", &url("/runs"), json!({"workflow": w, "as": "owner"}));
                v["id"]
                    .as_str()
                    .unwrap_or_else(|| panic!("{v}"))
                    .to_string()
            };
            let asks = start("asks");
            until(10, "it asks", || (state(&asks) == "waiting").then_some(()));
            let runs: Vec<String> = (0..6).map(|_| start("pay")).collect();
            let v = call(
                "POST",
                &url(&format!("/runs/{asks}/answers")),
                json!({"ask": "1.2", "answer": "approve", "as": "owner"}),
            );
            assert_eq!(v["recorded"], true, "{name}: {v}");
            until(15, "all paid", || {
                runs.iter().all(|r| state(r) == "done").then_some(())
            });
        }
    }

    /// Killed while it holds the lock, a run holds it still: nobody goes in
    /// after half a payment. Played again, it ends and lets go.
    #[test]
    fn a_process_that_is_killed_keeps_its_lock_for_the_run() {
        let dir = project("killed");
        let run = |j: &str| {
            let mut c = leash(&dir);
            c.args([
                "run",
                ".",
                "--workflow",
                "pay",
                "--as",
                "owner",
                "--journal",
                j,
            ]);
            c
        };
        let journal = dir.join("runs/a.jsonl");
        std::fs::create_dir_all(dir.join("runs")).unwrap();
        let mut a = Killed(run("runs/a.jsonl").spawn().unwrap());
        until(20, "it holds it", || {
            let text = std::fs::read_to_string(&journal).unwrap_or_default();
            text.contains("wait.started").then_some(())
        });
        a.0.kill().unwrap();
        a.0.wait().unwrap();
        let locks = || {
            let out = leash(&dir)
                .args(["locks", ".", "--runs", "runs"])
                .stdout(Stdio::piped())
                .output()
                .unwrap();
            String::from_utf8_lossy(&out.stdout).to_string()
        };
        assert!(
            locks().contains("account(\"A\")\n    held by run "),
            "{}",
            locks()
        );
        let mut b = Killed(run("runs/b.jsonl").spawn().unwrap());
        std::thread::sleep(Duration::from_millis(1500));
        assert!(b.0.try_wait().unwrap().is_none(), "it waits");
        assert!(run("runs/a.jsonl").status().unwrap().success());
        let ended = until(20, "b has its turn", || b.0.try_wait().unwrap());
        assert!(ended.success());
        assert!(locks().contains("no lock is held"), "{}", locks());
    }
}

/// A branch that sees its lock held by another of its run, which lets go of
/// it at that very moment, takes it: it does not find that nobody is left to
/// let go of it, and leave the whole run waiting. Many branches, many times,
/// and more at once than the machine has places.
#[test]
fn a_branch_that_lets_go_as_another_looks_keeps_nobody_waiting() {
    let hold = |n: usize| format!("    hold desk {{ say \"{n}\" }}\n");
    let src = format!(
        "use roles {{ clerk }}\nlock desk\nworkflow main() -> Text {{\n  parallel {{\n{}  }}\n  return \"all\"\n}}\ntest \"all\" {{\n  run main() as clerk\n  expect done\n}}\n",
        (0..8).map(hold).collect::<String>()
    );
    let program = Program::parse(&src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let program = std::sync::Arc::new(program);
    let hands: Vec<_> = (0..8)
        .map(|_| {
            let program = program.clone();
            std::thread::spawn(move || {
                (0..150)
                    .flat_map(|_| program.test())
                    .flat_map(|r| r.failures)
                    .collect::<Vec<_>>()
            })
        })
        .collect();
    let failed: Vec<String> = hands.into_iter().flat_map(|h| h.join().unwrap()).collect();
    assert!(failed.is_empty(), "{} of 1200: {}", failed.len(), failed[0]);
}

// ------------------------------------------------- notes, under a lock

const KEEPERS: &str = r#"
use roles { owner }

lock  one(user: Text)
notes bank {
  n: Int = 0
  users: List<Text> = []
  cents: Map<Text, Int> = {}
}

api bank_desk {
  url: "http://bank.invalid"
  tool enter(place: Text) -> Text  once post "/enter"  "Goes in, works, and comes out."
}

// Read, then written from what was read: what a lock is for.
workflow take(user: Text, cents: Int) -> Text {
  how = hold one(user) {
    said = if bank.users.contains(user) { yield "known" } else {
      note bank.users += user
      yield "new"
    }
    call enter(place: user) -> been: Text
    note bank.cents = bank.cents.with(user, (bank.cents.get(user) ?? 0) + cents)
    yield said
  }
  return how
}

workflow later(user: Text) -> Text {
  let first = bank.cents.get(user) ?? 0
  ask owner -> ok: Approval { label: "On?" }
  hold one(user) { let then = bank.cents.get(user) ?? 0 }
  return "{first}, then {then}"
}

workflow beside() -> List<Text> {
  parallel { note bank.n = 5 } and { say "beside" }
  let one = bank.n
  note bank.n = bank.n + 1
  let two = bank.n
  let xs = for x in ["a", "b"] parallel 2 { note bank.users += x  yield x }
  let three = bank.users.len
  race { note bank.n = 9 } or { wait 1h }
  let won = bank.n
  let failed = for x in ["w"] parallel 2 isolated as lost {
    hold one(x) {
      note bank.cents = bank.cents.with(x, 1)
      ensure x == "no"
      yield x
    }
  }
  return ["{one}", "{two}", "{three}", "{won}", "{bank.cents.get("w") ?? 0}"]
}
"#;

/// A run reads its notes as it begins; under a lock it reads them again:
/// whoever held it before may have written them. (All eight begin while the
/// first of them is still inside.)
#[test]
fn under_a_lock_the_notes_are_those_of_that_moment() {
    let o = Office::of("notes", KEEPERS);
    let b = bank(60);
    let runs: Vec<(&str, Value)> = (1..=8)
        .map(|n| ("take", json!({"user": "ana", "cents": n})))
        .collect();
    let outs: Vec<Value> = o.at_once(&b, &runs).into_iter().map(done).collect();
    assert_eq!(outs.iter().filter(|o| *o == "new").count(), 1, "{outs:?}");
    let held = o.notes("bank");
    assert_eq!(held["users"]["value"], json!(["ana"]));
    assert_eq!(held["cents"]["value"], json!({"ana": 36}));
    for n in 0..8 {
        o.whole(&format!("take{n}"));
    }
}

/// What it read is on the line of the lock: played again, it reads that,
/// whatever others wrote since, and goes on from there.
#[test]
fn what_was_read_under_a_lock_is_on_record() {
    let o = Office::of("notes-again", KEEPERS);
    let b = bank(0);
    let take = |run: &str, cents: i64| {
        done(o.go(&b, run, "take", json!({"user": "ana", "cents": cents})));
    };
    take("before", 1);
    // Begun, and waiting for a person before it takes the lock.
    let given = json!({"user": "ana"});
    assert!(matches!(
        o.go(&b, "late", "later", given.clone()),
        Outcome::Waiting
    ));
    take("meanwhile", 5);
    let asked = o.events("late", "ask.waiting")[0]["data"]["id"].clone();
    leash::answer(
        &o.journal("late"),
        asked.as_str().unwrap(),
        "approve",
        None,
        "owner",
    )
    .unwrap();
    assert_eq!(done(o.go(&b, "late", "later", given.clone())), "1, then 6");
    let read = &o.events("late", "lock.taken")[0]["data"]["notes"];
    assert_eq!(read["bank.cents"]["value"], json!({"ana": 6}));
    assert!(read["bank.users"].is_null(), "{read}");
    take("after", 50);
    let whole = std::fs::read_to_string(o.journal("late")).unwrap();
    let cut = |after: &str| {
        let upto = whole.find(&format!("\"{after}\"")).unwrap();
        let upto = upto + whole[upto..].find('\n').unwrap() + 1;
        std::fs::write(o.journal("late"), &whole[..upto]).unwrap();
        done(o.go(&b, "late", "later", given.clone()))
    };
    // Cut short after the block: what it read there, not what is there now.
    assert_eq!(cut("lock.released"), "1, then 6");
    // Cut short in it, and the lock let go of since: it is had again, and
    // the notes are read again under it.
    assert_eq!(cut("lock.taken"), "1, then 56");
}

/// What a branch wrote is what the steps after the branches read, and write
/// from: none of it is lost.
#[test]
fn what_branches_wrote_is_read_after_them() {
    let o = Office::of("notes-branches", KEEPERS);
    let b = bank(0);
    for _ in 0..2 {
        // The second time from the journal.
        let out = o.go(&b, "beside", "beside", json!({}));
        assert_eq!(done(out), json!(["5", "6", "2", "9", "1"]));
    }
    let held = o.notes("bank");
    assert_eq!(held["n"]["value"], 9);
    assert_eq!(held["cents"]["value"], json!({"w": 1}));
    o.whole("beside");
    // And in a test, where branches are played one after the other, none
    // sees what the one before it wrote.
    let both = r#"
workflow blind() -> List<Int> {
  seen = for x in [1, 2, 3] parallel 3 { yield bank.n  note bank.n += 1 }
  return seen + [bank.n]
}
test "alike" { run blind() as owner  expect result == [0, 0, 0, 3] }
test "beside" { run beside() as owner  expect result.at(5) == "1" }
"#;
    // The same whoever plays an item: one worker may play several.
    for _ in 0..12 {
        tested(&format!("{KEEPERS}{both}"));
    }
}

const TEAM: &str = r#"
use roles { owner, clerk }

api bank {
  url: "http://bank.invalid"
  tool enter(place: Text) -> Text  reads get "/enter/{place}"  "Goes in, works, and comes out."
}

lock desk(who: Text) at most 2
lock till(who: Text)

workflow serve(team: List<Text>) -> Text {
  hold desk(one of team) -> who {
    call enter(place: who) -> said: Text
  }
  return "{who}: {said}"
}

workflow next(team: List<Text>) -> Text {
  let who = in_turn(team)
  return who
}

workflow both(team: List<Text>) -> Text {
  let first = in_turn(team)
  let lucky = random(team)
  said = hold till(one of team) -> who {
    call enter(place: who) -> said: Text
    ensure team.contains(lucky)
    yield "{first} {who}: {said}"
  } else {
    yield "{first} nobody"
  }
  return said
}

workflow at_the_till(id: Text) -> Text {
  hold till(id) {
    call enter(place: id) -> said: Text
  }
  return said
}

workflow asks(team: List<Text>) -> Text {
  hold till(one of team) -> who {
    ask clerk(who) -> fine: Approval { label: "Fine?" }
  }
  return who
}
"#;

/// Twelve runs at once for three people who do two things each: everybody is
/// as busy as they may be, nobody more, and all of it is done.
#[test]
fn one_of_several_fills_everybody_and_no_more() {
    let o = Office::of("team", TEAM);
    let b = Bank {
        stays_ms: 20,
        together: 2,
        ..Default::default()
    };
    let team = json!({"team": ["ana", "ben", "cy"]});
    let all: Vec<_> = (0..12).map(|_| ("serve", team.clone())).collect();
    for out in o.at_once(&b, &all) {
        done(out);
    }
    for who in ["ana", "ben", "cy"] {
        assert_eq!(b.most(who), 2, "{who}");
        assert_eq!(b.now(who), 0, "{who}");
    }
    assert_eq!(b.entered.load(Ordering::SeqCst), 12);
    assert_eq!(o.held(), json!([]));
    for i in 0..12 {
        let run = format!("serve{i}");
        o.whole(&run);
        let took = &o.events(&run, "lock.taken")[0]["data"];
        assert_eq!(
            took["locks"],
            json!([format!("desk({})", took["one"])]),
            "{took}"
        );
    }
}

/// Runs that come together are given out in turn too: each as often as the
/// others, and one new on the list is the next.
#[test]
fn each_in_turn_whoever_asks() {
    let o = Office::of("turns", TEAM);
    let b = bank(0);
    let team = json!({"team": ["ana", "ben", "cy"]});
    let all: Vec<_> = (0..12).map(|_| ("next", team.clone())).collect();
    let mut said: Vec<String> = o
        .at_once(&b, &all)
        .into_iter()
        .map(|out| done(out).as_str().unwrap().to_string())
        .collect();
    said.sort();
    assert_eq!(
        said,
        ["ana", "ana", "ana", "ana", "ben", "ben", "ben", "ben", "cy", "cy", "cy", "cy"]
    );
    let four = json!({"team": ["ana", "ben", "dan", "cy"]});
    assert_eq!(done(o.go(&b, "new", "next", four)), "dan");
    // Read back, it is the same one, and nobody loses their turn by it.
    let one = json!({"team": ["ana", "ben"]});
    let first = done(o.go(&b, "x", "next", one.clone()));
    assert_eq!(done(o.go(&b, "x", "next", one.clone())), first);
    assert_ne!(done(o.go(&b, "y", "next", one)), first);
}

/// Everybody is busy: whoever is free first is given to the one who waits,
/// and it is woken by whichever of them that is.
#[test]
fn the_first_of_them_to_be_free_is_the_one() {
    let o = Office::of("first-free", TEAM);
    let (long, short) = (bank(2500), bank(1200));
    std::thread::scope(|s| {
        s.spawn(|| done(o.go(&long, "ana", "at_the_till", json!({"id": "ana"}))));
        s.spawn(|| done(o.go(&short, "ben", "at_the_till", json!({"id": "ben"}))));
        std::thread::sleep(Duration::from_millis(150));
        let team = json!({"team": ["ana", "ben"]});
        let got = s.spawn(|| done(o.go(&bank(0), "c", "both", team)));
        assert_eq!(got.join().unwrap(), "ana ben: in ben");
    });
    let at = |run: &str, kind: &str| {
        let e = o.events(run, "lock.");
        let e = e.iter().find(|e| e["kind"] == kind).unwrap();
        e["ts"].as_i64().unwrap()
    };
    let gap = at("c", "lock.taken") - at("ben", "lock.released");
    assert!(gap < 300, "{gap} ms");
    let waited = &o.events("c", "lock.waiting")[0];
    assert_eq!(waited["data"]["any"], true, "{waited}");
    assert_eq!(
        waited["data"]["locks"],
        json!(["till(\"ana\")", "till(\"ben\")"])
    );
}

/// What a run was given stays its own while it waits for them, and when it is
/// taken up again; freed by a person meanwhile, it waits for the same one.
#[test]
fn who_was_chosen_is_not_chosen_again() {
    let o = Office::of("same", TEAM);
    let b = bank(0);
    let team = json!({"team": ["ana", "ben"]});
    assert!(matches!(
        o.go(&b, "a", "asks", team.clone()),
        Outcome::Waiting
    ));
    assert!(matches!(
        o.go(&b, "a", "asks", team.clone()),
        Outcome::Waiting
    ));
    assert_eq!(o.kinds("a"), ["taken"]);
    let board = FileBoard(o.dir.join("board.json"));
    let freed =
        leash::keep_admin::lock_free(&o.program.file, &board, "till", &["ana".into()]).unwrap();
    assert_eq!(freed["released"], 1);
    // Ben is free, and Ana is now with another: it is Ana that was asked.
    std::thread::scope(|s| {
        s.spawn(|| done(o.go(&bank(700), "other", "at_the_till", json!({"id": "ana"}))));
        std::thread::sleep(Duration::from_millis(200));
        assert!(matches!(
            o.go(&b, "a", "asks", team.clone()),
            Outcome::Waiting
        ));
    });
    assert_eq!(o.kinds("a"), ["taken", "released", "waiting", "taken"]);
    let who = &o.events("a", "ask.waiting")[0]["data"];
    assert_eq!(who["context"]["people"]["only"], json!(["ana"]), "{who}");
    leash::answer_as(
        &o.journal("a"),
        "1.2",
        "approve",
        None,
        "clerk",
        Some("ana"),
    )
    .unwrap();
    assert_eq!(done(o.go(&b, "a", "asks", team)), "ana");
}

/// The board as it stood after each thing asked of it, and how far the
/// journal had got.
struct Shots(FileBoard, PathBuf, Arc<Mutex<Vec<(usize, String)>>>);

impl Board for Shots {
    fn read(&self) -> Result<Map<String, Value>, String> {
        self.0.read()
    }
    fn post(&self, k: &str, n: &str, add: bool, v: &Value, from: &Value) -> Result<Value, String> {
        self.0.post(k, n, add, v, from)
    }
    fn keep(
        &self,
        f: &mut dyn FnMut(&mut Value) -> Result<Value, String>,
    ) -> Result<Value, String> {
        let out = self.0.keep(f);
        let lines = std::fs::read_to_string(&self.1).map_or(0, |t| t.lines().count());
        let now = std::fs::read_to_string(&self.0 .0).unwrap_or_default();
        self.2.lock().unwrap().push((lines, now));
        out
    }
}

/// The process dies after any line it wrote, with the board as it stood then:
/// taken up again, the run has whom it had, and gives nobody's turn away.
#[test]
fn cut_short_anywhere_it_goes_on_with_whom_it_had() {
    let o = Office::of("cut", TEAM);
    let b = bank(0);
    let team = json!({"team": ["ana", "ben", "cy"]});
    // Not the first to come: it is Ben's turn.
    assert_eq!(done(o.go(&b, "z", "both", team.clone())), "ana ana: in ana");
    let shots: Arc<Mutex<Vec<(usize, String)>>> = Default::default();
    let path = o.dir.join("board.json");
    let start = std::fs::read_to_string(&path).unwrap();
    let journal = o.journal("a");
    let e = Engine::new(&o.program, b.clone()).journal(&journal);
    let e = e.board(Shots(
        FileBoard(path.clone()),
        journal.clone().into(),
        shots.clone(),
    ));
    assert_eq!(done(o.played(e, "both", team.clone())), "ben ben: in ben");
    let text = std::fs::read_to_string(&journal).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    let mut shots = shots.lock().unwrap().clone();
    shots.insert(0, (1, start));
    let mut cuts = 0;
    for (i, (from, board)) in shots.iter().enumerate() {
        let to = shots.get(i + 1).map_or(lines.len(), |s| s.0);
        for cut in (*from).max(1)..=to {
            std::fs::write(&journal, lines[..cut].join("\n") + "\n").unwrap();
            std::fs::write(&path, board).unwrap();
            assert_eq!(
                done(o.go(&b, "a", "both", team.clone())),
                "ben ben: in ben",
                "cut after line {cut}, board {i}"
            );
            o.whole("a");
            assert_eq!(o.held(), json!([]), "line {cut}, board {i}");
            assert_eq!(o.events("a", "turn.given").len(), 1);
            assert_eq!(o.events("a", "random.drawn").len(), 1);
            // The next is Cy's turn, whatever was asked twice.
            let n = format!("n{cuts}");
            assert_eq!(
                done(o.go(&b, &n, "both", team.clone())),
                "cy cy: in cy",
                "after line {cut}, board {i}"
            );
            cuts += 1;
        }
    }
    assert!(cuts > lines.len(), "{cuts} of {}", lines.len());
}
