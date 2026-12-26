//! The breaker of an `isolated` loop: failures enough to be the loop's, not
//! an item's, stop it before the rest of the list is paid for, and fail the
//! run. A service down for every item is the case it is for: without it, a
//! loop of a hundred prospects pays a hundred failed turns and ends "done"
//! with nothing done. A loop asks for one (`trip 5`); one that says nothing
//! sets every failure aside, as before.

use leash::host::{open_spec, Call, Host, Stopper, ToolCall, ToolSpec, Turn, TurnRequest};
use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

const HEAD: &str = r#"
agent a { provider: http url: "http://agent.invalid" }
use roles { owner, member }
"#;

/// A loop over `items` threads, each handled by one turn; `how` is what
/// follows `isolated as lost` (`trip 2`, `trip never`, ...) and `par` is
/// `parallel N` or nothing.
fn program(items: usize, par: &str, how: &str) -> Program {
    program_asking(items, par, how, "")
}

/// The same loop, whose item `asks` (if any) first waits on the owner's
/// approval.
fn program_asking(items: usize, par: &str, how: &str, asks: &str) -> Program {
    let list: Vec<String> = (1..=items).map(|i| format!("\"t{i}\"")).collect();
    let ask = if asks.is_empty() {
        String::new()
    } else {
        format!(
            r#"    if t == "{asks}" {{
      ask owner -> ok: Approval {{ label: "Send it?" }}
    }}
"#
        )
    };
    let src = format!(
        r#"{HEAD}
workflow main() -> Text {{
  agent: a
  access {{ run: [owner] decide: [owner] }}
  let handled = for t in [{}] {par} isolated as lost {how} {{
{ask}    task reply -> text: Text {{
      goal: "Answer {{t}}."
      tools: []
      ensure text != "boom"
      on fail {{ notify owner "lost" abort }}
    }}
    yield text
  }}
  return "{{handled.len}} handled, {{lost.len}} lost"
}}
"#,
        list.join(", ")
    );
    Program::parse(&src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")))
}

/// Hands in "boom" for the items `bad` names (by number, from 1), "ok" for
/// the others, and counts the turns it was asked for.
#[derive(Clone)]
struct Service {
    bad: fn(usize) -> bool,
    /// How long each item's turn takes, in milliseconds: what orders the
    /// items of a parallel loop as they end.
    slow: fn(usize) -> u64,
    turns: Arc<AtomicUsize>,
    /// The run's cancel button, for the tests that press it.
    stopper: Stopper,
    /// The item whose turn presses it (0: none).
    stop_on: usize,
    /// The item whose turn lasts until it is pressed (0: none): what keeps
    /// the front of the list where it is while the rest wait behind it.
    hold: usize,
    /// A host that cannot be in two places at once: the loop's items run
    /// one after the other whatever its `parallel` says.
    solo: bool,
    /// The item whose turn panics (0: none), as a host with a bug would.
    panic_on: usize,
}

impl Host for Service {
    fn turn(&mut self, req: &TurnRequest) -> Result<Turn, String> {
        self.turns.fetch_add(1, Ordering::SeqCst);
        let n: usize = req
            .goal
            .split("Answer t")
            .nth(1)
            .and_then(|r| r.split('.').next())
            .and_then(|d| d.parse().ok())
            .unwrap_or_else(|| panic!("no item in {:?}", req.goal));
        std::thread::sleep(std::time::Duration::from_millis((self.slow)(n)));
        if n == self.panic_on {
            panic!("the host fell over on t{n}");
        }
        if n == self.stop_on {
            self.stopper.stop("owner", "cancelled from the board");
        }
        if n == self.hold {
            let pressed = self.stopper.halt();
            let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while pressed.asked().is_none() && std::time::Instant::now() < until {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }
        let value = if (self.bad)(n) { "boom" } else { "ok" };
        Ok(Turn {
            calls: vec![ToolCall {
                id: "s".into(),
                name: "submit".into(),
                args: json!({"text": value}),
            }],
            ..Default::default()
        })
    }
    fn fork(&self) -> Option<Box<dyn Host + '_>> {
        if self.solo {
            return None;
        }
        Some(Box::new(self.clone()))
    }
    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        open_spec(full)
    }
    fn tool(&mut self, _: &str, _: &Value) -> Result<Value, String> {
        Ok(json!(null))
    }
    fn judge(&mut self, _: &leash::ast::AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        Some(true)
    }
    fn handler(&mut self, _: &Call) -> Result<(), String> {
        Ok(())
    }
}

fn journal(name: &str) -> String {
    let dir = std::env::temp_dir().join(format!("leash-breaker-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name).to_string_lossy().to_string();
    let _ = std::fs::remove_file(&p);
    p
}

/// Plays `p` once: what it ended as, the turns paid, and its journal.
fn play(p: &Program, name: &str, bad: fn(usize) -> bool) -> (Outcome, usize, String) {
    let j = journal(name);
    let (out, turns) = play_on(p, &j, bad);
    (out, turns, std::fs::read_to_string(&j).unwrap())
}

fn play_on(p: &Program, j: &str, bad: fn(usize) -> bool) -> (Outcome, usize) {
    play_slow(p, j, bad, |_| 0)
}

fn play_slow(
    p: &Program,
    j: &str,
    bad: fn(usize) -> bool,
    slow: fn(usize) -> u64,
) -> (Outcome, usize) {
    let host = Service {
        bad,
        slow,
        turns: Arc::new(AtomicUsize::new(0)),
        stopper: Stopper::new(),
        stop_on: 0,
        hold: 0,
        solo: false,
        panic_on: 0,
    };
    play_with(p, j, host)
}

fn service(bad: fn(usize) -> bool) -> Service {
    Service {
        bad,
        slow: |_| 0,
        turns: Arc::new(AtomicUsize::new(0)),
        stopper: Stopper::new(),
        stop_on: 0,
        hold: 0,
        solo: false,
        panic_on: 0,
    }
}

fn play_with(p: &Program, j: &str, host: Service) -> (Outcome, usize) {
    let turns = host.turns.clone();
    let stopper = host.stopper.clone();
    let r = Engine::new(p, host)
        .stopper(&stopper)
        .journal(j)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap();
    (r.outcome, turns.load(Ordering::SeqCst))
}

fn tripped(journal: &str) -> Vec<Value> {
    journal
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|e| e["kind"] == "loop.tripped")
        .map(|e| e["data"].clone())
        .collect()
}

fn failed(out: Outcome) -> String {
    match out {
        Outcome::Failed(why) => why,
        other => panic!("the run should have failed, it is {other:?}"),
    }
}

fn done(out: Outcome) -> Value {
    match out {
        Outcome::Done(v) => v,
        other => panic!("the run should be done, it is {other:?}"),
    }
}

#[test]
fn by_default_a_loop_sets_every_failure_aside() {
    // Programs written before the breaker lean on this (a reply that could
    // not be read left with the owner, a refused suppression deferred to a
    // retry): a loop that says nothing never trips.
    let p = program(20, "", "");
    let (out, turns, j) = play(&p, "default.jsonl", |_| true);
    assert_eq!(done(out), "0 handled, 20 lost");
    assert_eq!(turns, 20);
    assert!(tripped(&j).is_empty());
    assert_eq!(j.matches("\"kind\":\"item.failed\"").count(), 20);
}

#[test]
fn five_failures_in_a_row_stop_the_loop_and_fail_the_run() {
    let p = program(20, "", "trip 5");
    let (out, turns, j) = play(&p, "five.jsonl", |_| true);
    let why = failed(out);
    assert!(why.contains("stopped by its breaker (`trip 5`)"), "{why}");
    assert!(why.contains("5 items failed in a row"), "{why}");
    assert!(why.contains("15 of 20 items were not begun"), "{why}");
    assert!(why.contains("boom") || why.contains("ensure"), "{why}");
    // The five that failed were paid for, and nothing after them.
    assert_eq!(turns, 5);
    let t = tripped(&j);
    assert_eq!(t.len(), 1, "{j}");
    assert_eq!(t[0]["of"], 20);
    assert_eq!(t[0]["ended"], 5);
    assert_eq!(t[0]["failed"], 5);
    assert_eq!(t[0]["trip"], "trip 5");
    assert_eq!(j.matches("\"kind\":\"item.failed\"").count(), 5);
}

#[test]
fn failures_that_are_not_in_a_row_are_each_items_own() {
    // Four of every five fail, never five in a row: each is set aside.
    let p = program(20, "", "trip 5");
    let (out, turns, j) = play(&p, "scattered.jsonl", |n| n % 5 != 0);
    assert_eq!(done(out), "4 handled, 16 lost");
    assert_eq!(turns, 20);
    assert!(tripped(&j).is_empty());
}

#[test]
fn a_loop_shorter_than_its_count_never_trips() {
    for n in 1..=4 {
        let p = program(n, "", "trip 5");
        let (out, _, j) = play(&p, "short.jsonl", |_| true);
        assert_eq!(done(out), format!("0 handled, {n} lost"));
        assert!(tripped(&j).is_empty());
    }
}

#[test]
fn a_loop_says_how_many_failures_in_a_row_stop_it() {
    let p = program(10, "", "trip 2");
    // One failure, a success, then two in a row.
    let (out, turns, j) = play(&p, "two.jsonl", |n| n != 2 && n <= 4);
    let why = failed(out);
    assert!(why.contains("(`trip 2`)"), "{why}");
    assert!(why.contains("6 of 10 items were not begun"), "{why}");
    assert_eq!(turns, 4);
    assert_eq!(tripped(&j)[0]["in_a_row"], 2);

    // `trip 1`: the first failure is the loop's.
    let p = program(10, "", "trip 1");
    let (out, turns, _) = play(&p, "one.jsonl", |n| n == 3);
    failed(out);
    assert_eq!(turns, 3);
}

#[test]
fn a_loop_says_what_share_of_its_items_failing_stops_it() {
    let p = program(10, "", "trip 50%");
    // Four pass, then every one fails: at the eighth, half of what ended failed.
    let (out, turns, j) = play(&p, "share.jsonl", |n| n > 4);
    let why = failed(out);
    assert!(why.contains("(`trip 50%`)"), "{why}");
    assert!(why.contains("4 of the 8 items that ended failed"), "{why}");
    assert_eq!(turns, 8);
    assert_eq!(tripped(&j)[0]["trip"], "trip 50%");

    // A share is not read before five items have ended: two failures of the
    // first three is no evidence yet, and what passes after keeps it under.
    let (out, _, _) = play(&p, "share-early.jsonl", |n| n <= 2);
    assert_eq!(done(out), "8 handled, 2 lost");
}

/// The share is read as soon as five have ended, whether the fifth failed.
#[test]
fn a_share_is_read_when_the_fifth_item_passed_too() {
    for par in ["", "parallel 2"] {
        let p = program(10, par, "trip 40%");
        let (out, _, j) = play(&p, "share5.jsonl", |n| n <= 3);
        let why = failed(out);
        assert!(why.contains("3 of the 5 items that ended failed"), "{why}");
        assert!(why.contains("The last said:"), "{why}");
        assert_eq!(tripped(&j)[0]["ended"], 5);
        // Fewer than that: all are played, and later the share only falls.
        let (out, turns, j) = play(&p, "share1.jsonl", |n| n == 1);
        assert_eq!(done(out), "9 handled, 1 lost");
        assert_eq!((turns, tripped(&j).len()), (10, 0));
    }
    // A run of 2.8.0, which looked only where an item failed, goes on as it
    // did: its record says of no item that the share was read.
    let p = program(10, "", "trip 40%");
    let (_, _, whole) = play(&p, "share-then.jsonl", |n| n <= 3);
    let before = whole.lines().take_while(|l| !l.contains("loop.tripped"));
    let before: Vec<String> = before.map(|l| l.replace(",\"read\":true", "")).collect();
    let j = journal("share-now.jsonl");
    std::fs::write(&j, before.join("\n") + "\n").unwrap();
    let (out, turns) = play_on(&p, &j, |n| n <= 3);
    assert_eq!(done(out), "7 handled, 3 lost");
    assert_eq!(turns, 5, "the items that had not begun");
}

#[test]
fn a_loop_that_says_trip_never_sets_every_failure_aside() {
    let p = program(20, "", "trip never");
    let (out, turns, j) = play(&p, "never.jsonl", |_| true);
    assert_eq!(done(out), "0 handled, 20 lost");
    assert_eq!(turns, 20);
    assert!(tripped(&j).is_empty());
}

#[test]
fn a_parallel_loop_trips_too_and_begins_nothing_after() {
    let p = program(30, "parallel 3", "trip 5");
    let (out, turns, j) = play(&p, "parallel.jsonl", |_| true);
    let why = failed(out);
    assert!(why.contains("stopped by its breaker (`trip 5`)"), "{why}");
    // The fifth failure from the front of the list stops the loop. No item
    // is begun more than 3 + 5 past the first not counted yet.
    assert!((5..=13).contains(&turns), "{turns} turns");
    let t = tripped(&j);
    assert_eq!(t.len(), 1);
    assert_eq!(t[0]["of"], 30);
}

#[test]
fn a_tripped_run_played_again_pays_for_nothing() {
    let p = program(20, "", "trip 5");
    let j = journal("again.jsonl");
    let (first, turns) = play_on(&p, &j, |_| true);
    let why = failed(first);
    assert_eq!(turns, 5);
    let before = std::fs::read_to_string(&j).unwrap().lines().count();
    let (again, turns) = play_on(&p, &j, |_| true);
    assert_eq!(failed(again), why);
    assert_eq!(turns, 0);
    assert_eq!(std::fs::read_to_string(&j).unwrap().lines().count(), before);
}

#[test]
fn a_trip_is_said_with_a_count_of_one_or_more_or_a_share() {
    for (how, why) in [
        (
            "trip 0",
            "is how many failures in a row stop the loop, 1 or more",
        ),
        ("trip 0%", "is a share of the items, from 1% to 100%"),
        ("trip 101%", "is a share of the items, from 1% to 100%"),
    ] {
        let src = format!(
            r#"{HEAD}
workflow main() -> Int {{
  agent: a
  access {{ run: [owner] }}
  let r = for t in ["x"] isolated as lost {how} {{
    yield t
  }}
  return r.len
}}
"#
        );
        match Program::parse(&src) {
            Ok(_) => panic!("`{how}` accepted"),
            Err(errs) => assert!(
                errs.iter().any(|e| e.contains(why)),
                "`{how}` refused, but not for `{why}`:\n{}",
                errs.join("\n")
            ),
        }
    }
    // Every form that is right is accepted.
    for how in [
        "",
        "trip 1",
        "trip 12",
        "trip 1%",
        "trip 100%",
        "trip never",
    ] {
        program(3, "", how);
        program(3, "parallel 2", how);
    }
}

#[test]
fn a_test_block_can_say_a_loop_tripped() {
    let src = format!(
        r#"{HEAD}
workflow main() -> Int {{
  agent: a
  access {{ run: [owner] decide: [owner] }}
  let handled = for t in ["t1", "t2", "t3"] isolated as lost trip 2 {{
    task reply -> text: Text {{
      goal: "Answer {{t}}."
      tools: []
      ensure text != "boom"
      on fail {{ notify owner "lost" abort }}
    }}
    yield text
  }}
  return handled.len
}}
test "the service is down" {{
  run main() as owner
  task reply returns "boom"
  expect failed
  expect event loop.tripped in main
}}
test "one item fails" {{
  run main() as owner
  task reply when t == "t2" returns "boom"
  task reply returns "ok"
  expect done
  expect result == 2
}}
"#
    );
    let p = Program::parse(&src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    for r in p.test() {
        assert!(
            r.failures.is_empty(),
            "{}: {}",
            r.name,
            r.failures.join("\n")
        );
    }
}

#[test]
fn a_parallel_loop_counts_in_the_order_of_the_list_not_of_the_ending() {
    // In the list, never three failures in a row: t3 passes between. But
    // t3 is slow, so t1, t2 and t4 end first. Counted as they end, that is
    // three in a row and a trip that the replay, where every item ends at
    // once from the journal, would not see.
    let p = program(6, "parallel 3", "trip 3");
    let bad: fn(usize) -> bool = |n| n != 3 && n != 6;
    let slow: fn(usize) -> u64 = |n| if n == 3 { 400 } else { 0 };
    let j = journal("order.jsonl");
    let (first, turns) = play_slow(&p, &j, bad, slow);
    assert_eq!(done(first), "2 handled, 4 lost");
    assert_eq!(turns, 6);
    assert!(tripped(&std::fs::read_to_string(&j).unwrap()).is_empty());
    // Played again, in another order: the same.
    let (again, turns) = play_slow(&p, &j, bad, |n| if n == 1 { 300 } else { 0 });
    assert_eq!(done(again), "2 handled, 4 lost");
    assert_eq!(turns, 0);

    // And a trip is at the same item whatever order the items end in.
    let bad: fn(usize) -> bool = |n| n >= 2;
    let j = journal("order-trip.jsonl");
    let (first, _) = play_slow(&p, &j, bad, |n| if n == 1 { 400 } else { 0 });
    let why = failed(first);
    assert!(why.contains("3 items failed in a row"), "{why}");
    let t = tripped(&std::fs::read_to_string(&j).unwrap());
    // t1 passed, then t2, t3, t4 failed: the fourth item ended is the trip,
    // counted only once t1 had ended.
    assert_eq!(t[0]["ended"], 4, "{t:?}");
}

#[test]
fn a_tripped_parallel_run_played_again_begins_nothing_new() {
    let p = program(40, "parallel 4", "trip 2");
    let j = journal("again-parallel.jsonl");
    let (first, turns) = play_slow(&p, &j, |_| true, |n| (n as u64 % 3) * 20);
    let why = failed(first);
    assert!((2..40).contains(&turns), "{turns} turns");
    let begun = tripped(&std::fs::read_to_string(&j).unwrap())[0]["begun"]
        .as_array()
        .unwrap()
        .len();
    assert_eq!(begun, turns);
    let before = std::fs::read_to_string(&j).unwrap().lines().count();
    // Played again with no delay at all, the workers race ahead: still
    // nothing is begun that was not begun then.
    let (again, turns) = play_slow(&p, &j, |_| true, |_| 0);
    assert_eq!(failed(again), why);
    assert_eq!(turns, 0);
    assert_eq!(std::fs::read_to_string(&j).unwrap().lines().count(), before);
}

#[test]
fn leash_explain_says_whether_a_failure_can_stop_the_loop() {
    let said = |how: &str| leash::unsaid::unsaid(&program(3, "parallel 2", how).file).join("\n");
    let s = said("");
    assert!(s.contains("however many fail, each is set aside"), "{s}");
    let s = said("trip 4");
    assert!(s.contains("isolated as lost trip 4"), "{s}");
    assert!(
        s.contains("but 4 failing in a row, counted in the order of the list, stop it"),
        "{s}"
    );
    assert!(!s.contains("however many fail"), "{s}");
    let s = said("trip 30%");
    assert!(s.contains("30% of them failing"), "{s}");
}

#[test]
fn an_item_waiting_on_a_person_does_not_keep_the_breaker_from_tripping() {
    // The first item waits on an approval; then the mail service is down
    // for every item after it. The waiting item is not counted either way,
    // and the five failures after it trip the loop.
    let p = program_asking(40, "parallel 4", "trip 5", "t1");
    let j = journal("waits.jsonl");
    let (out, turns) = play_on(&p, &j, |_| true);
    let why = failed(out);
    assert!(why.contains("5 items failed in a row"), "{why}");
    assert!(turns <= 5 + 4 + 5, "{turns} turns");
    let t = tripped(&std::fs::read_to_string(&j).unwrap());
    assert_eq!(
        (t[0]["ended"].clone(), t[0]["failed"].clone()),
        (json!(5), json!(5))
    );
    // Played again: the same item trips it, and nothing is paid twice.
    let (again, turns) = play_on(&p, &j, |_| true);
    assert_eq!(failed(again), why);
    assert_eq!(turns, 0);
    // Without `trip`, as before: every item is begun, each failure set
    // aside, and the run waits on the person.
    let p = program_asking(12, "parallel 4", "", "t1");
    let (out, turns, j) = play(&p, "waits-never.jsonl", |_| true);
    assert!(matches!(out, Outcome::Waiting), "{out:?}");
    assert_eq!(turns, 11);
    assert!(tripped(&j).is_empty());
}

#[test]
fn a_slow_item_at_the_front_lets_only_so_many_begin_behind_it() {
    // t1 passes, slowly; every item behind it fails at once. Counted only
    // once t1 has ended, the breaker would otherwise find the whole list
    // begun and paid for.
    let p = program(40, "parallel 3", "trip 3");
    let j = journal("slow-front.jsonl");
    let (out, turns) = play_slow(&p, &j, |n| n != 1, |n| if n == 1 { 600 } else { 0 });
    let j = std::fs::read_to_string(&j).unwrap();
    let why = failed(out);
    assert!(why.contains("3 items failed in a row"), "{why}");
    // Width 3 and `trip 3`: six past the front at most.
    assert!(turns <= 6, "{turns} turns");
    assert_eq!(tripped(&j)[0]["ended"], 4);
}

#[test]
fn a_run_that_died_after_its_trip_was_written_begins_nothing_new() {
    let p = program(40, "parallel 4", "trip 2");
    let j = journal("died.jsonl");
    let (first, turns) = play_slow(&p, &j, |_| true, |n| (n as u64 % 3) * 15);
    let why = failed(first);
    let text = std::fs::read_to_string(&j).unwrap();
    // The journal as a crash right after the trip leaves it: no run.failed.
    let cut: Vec<&str> = text
        .lines()
        .take_while(|l| !l.contains("\"kind\":\"loop.tripped\""))
        .chain(
            text.lines()
                .filter(|l| l.contains("\"kind\":\"loop.tripped\"")),
        )
        .collect();
    assert!(!cut.iter().any(|l| l.contains("run.failed")));
    std::fs::write(&j, cut.join("\n") + "\n").unwrap();
    let begun = tripped(&std::fs::read_to_string(&j).unwrap())[0]["begun"]
        .as_array()
        .unwrap()
        .len();
    assert_eq!(begun, turns);
    let (again, turns) = play_slow(&p, &j, |_| true, |_| 0);
    assert_eq!(failed(again), why);
    assert_eq!(turns, 0);
}

/// Plays `p` on its own thread, `press` ms after it began (if any) pressing
/// cancel from outside: what it ended as, or a panic if it has not ended
/// within ten seconds, which is what a cancelled loop hanging looks like.
fn cancelled_in_time(p: Program, name: &str, host: Service, press: Option<u64>) -> Outcome {
    let j = journal(name);
    let stopper = host.stopper.clone();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(play_with(&p, &j, host).0);
    });
    if let Some(ms) = press {
        std::thread::sleep(std::time::Duration::from_millis(ms));
        stopper.stop("owner", "cancelled from the board");
    }
    rx.recv_timeout(std::time::Duration::from_secs(10))
        .expect("a cancelled loop should end, it hangs")
}

#[test]
fn a_loop_with_a_breaker_cancelled_mid_way_ends() {
    // Cancelled during t2's turn, while t1 is still being answered: the
    // workers behind t1 wait for the front to move, and t1 never moves it.
    let mut host = service(|n| n.is_multiple_of(7));
    host.slow = |n| if n == 1 { 300 } else { 0 };
    host.stop_on = 2;
    let p = program(60, "parallel 4", "trip 5");
    let out = cancelled_in_time(p, "cancel-mid.jsonl", host, None);
    assert!(matches!(out, Outcome::Cancelled(_)), "{out:?}");
}

#[test]
fn a_cancel_reaches_workers_waiting_for_the_front_of_the_list() {
    // t1 lasts until cancel is pressed; every item behind it passes at once,
    // so all the other workers are parked waiting for t1 when it comes.
    let mut host = service(|_| false);
    host.hold = 1;
    let p = program(60, "parallel 4", "trip 3");
    let turns = host.turns.clone();
    let out = cancelled_in_time(p, "cancel-parked.jsonl", host, Some(500));
    assert!(matches!(out, Outcome::Cancelled(_)), "{out:?}");
    // Width 4 and `trip 3`: no further than seven past the front.
    assert!(turns.load(Ordering::SeqCst) <= 8, "{turns:?}");
}

#[test]
fn a_cancel_reaches_a_loop_with_a_breaker_inside_another() {
    let list: Vec<String> = (1..=30).map(|i| format!("\"t{i}\"")).collect();
    let src = format!(
        r#"{HEAD}
workflow main() -> Text {{
  agent: a
  access {{ run: [owner] decide: [owner] }}
  let rounds = for g in ["g1", "g2", "g3"] parallel 2 isolated as gone trip 2 {{
    let handled = for t in [{}] parallel 3 isolated as lost trip 3 {{
      task reply -> text: Text {{
        goal: "Answer {{t}}."
        tools: []
        ensure text != "boom"
        on fail {{ notify owner "lost" abort }}
      }}
      yield text
    }}
    yield handled.len
  }}
  return "{{rounds.len}} rounds"
}}
"#,
        list.join(", ")
    );
    let p = Program::parse(&src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")));
    let mut host = service(|_| false);
    host.hold = 1;
    let out = cancelled_in_time(p, "cancel-nested.jsonl", host, Some(500));
    assert!(matches!(out, Outcome::Cancelled(_)), "{out:?}");
}

#[test]
fn an_item_waiting_on_a_person_ends_a_streak_of_failures() {
    // A failure, an item waiting on its approval, a failure: not two in a
    // row, as they would be if the waiting item were skipped over.
    let p = program_asking(3, "parallel 4", "trip 2", "t2");
    let (out, turns, j) = play(&p, "wait-streak.jsonl", |n| n != 2);
    assert!(matches!(out, Outcome::Waiting), "{out:?}");
    assert_eq!(turns, 2);
    assert!(tripped(&j).is_empty());
    // The same one after the other.
    let mut host = service(|n| n != 2);
    host.solo = true;
    let j = journal("wait-streak-solo.jsonl");
    let (out, _) = play_with(&p, &j, host);
    assert!(matches!(out, Outcome::Waiting), "{out:?}");
}

static T1_FAILS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[test]
fn a_trip_after_an_answer_counts_the_items_begun_before_it() {
    // First pass: t1 waits on its approval and the rest alternate, so
    // nothing trips and every item is begun. Approved, t1 fails, and with
    // t2's failure on record the replay trips at once: every item was
    // begun, on the first pass.
    let p = program_asking(20, "parallel 4", "trip 2", "t1");
    let j = journal("answer-trip.jsonl");
    let bad = |n: usize| (n == 1 && T1_FAILS.load(Ordering::SeqCst)) || n.is_multiple_of(2);
    let (out, turns) = play_on(&p, &j, bad);
    assert!(matches!(out, Outcome::Waiting), "{out:?}");
    assert_eq!(turns, 19);
    let id = leash::pending(&j).unwrap()[0]["data"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    leash::answer(&j, &id, "approve", None, "owner").unwrap();
    T1_FAILS.store(true, Ordering::SeqCst);
    let (out, _) = play_on(&p, &j, bad);
    let why = failed(out);
    assert!(why.contains("2 items failed in a row"), "{why}");
    assert!(why.contains("0 of 20 items were not begun"), "{why}");
}

#[test]
fn one_after_the_other_a_waiting_item_counts_as_begun() {
    // W, F, F with `trip 2` on a host that runs one item at a time: three
    // begun, seven not, the waiting one among the begun.
    let p = program_asking(10, "parallel 4", "trip 2", "t1");
    let mut host = service(|n| n != 1);
    host.solo = true;
    let j = journal("solo-not-begun.jsonl");
    let (out, turns) = play_with(&p, &j, host);
    let why = failed(out);
    assert!(why.contains("7 of 10 items were not begun"), "{why}");
    assert_eq!(turns, 2);
}

#[test]
fn a_worker_that_panics_at_the_front_does_not_leave_the_others_waiting() {
    // t1's turn panics after the items behind it have run as far as the
    // breaker lets them: they wait for a front that will never move.
    let mut host = service(|_| false);
    host.slow = |n| if n == 1 { 200 } else { 0 };
    host.panic_on = 1;
    let p = program(60, "parallel 4", "trip 3");
    let j = journal("panic-front.jsonl");
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(play_with(&p, &j, host).0);
    });
    match rx.recv_timeout(std::time::Duration::from_secs(10)) {
        // The panic is heard (the thread is gone), or the run failed.
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {}
        Ok(Outcome::Failed(_)) => {}
        Ok(other) => panic!("the run should not have gone on: {other:?}"),
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
            panic!("a loop whose front item panicked hangs")
        }
    }
}

static T1_FAILS_CUT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[test]
fn an_item_cut_off_before_it_ended_is_not_named_as_begun_by_a_trip() {
    // As the answer case above, but the first pass died in t15 (it has
    // its first steps and no `item.ended`). The replay trips before it reaches
    // t15: t15 is not begun, and a later replay does not begin it.
    let p = program_asking(20, "parallel 4", "trip 2", "t1");
    let j = journal("cut-trip.jsonl");
    let bad = |n: usize| (n == 1 && T1_FAILS_CUT.load(Ordering::SeqCst)) || n.is_multiple_of(2);
    let (out, _) = play_on(&p, &j, bad);
    assert!(matches!(out, Outcome::Waiting), "{out:?}");
    let text = std::fs::read_to_string(&j).unwrap();
    let kept: Vec<&str> = text
        .lines()
        .filter(|l| {
            let e: Value = serde_json::from_str(l).unwrap_or(json!({}));
            let cut_step = e["addr"].as_str().is_some_and(|a| a.contains("[14]"));
            let cut_end = e["kind"] == "item.ended" && e["data"]["item"] == 14;
            !cut_step && !cut_end
        })
        .collect();
    assert!(kept.len() < text.lines().count());
    std::fs::write(&j, kept.join("\n") + "\n").unwrap();
    let id = leash::pending(&j).unwrap()[0]["data"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    leash::answer(&j, &id, "approve", None, "owner").unwrap();
    T1_FAILS_CUT.store(true, Ordering::SeqCst);
    let (out, _) = play_on(&p, &j, bad);
    let why = failed(out);
    assert!(why.contains("1 of 20 items were not begun"), "{why}");
    let begun = &tripped(&std::fs::read_to_string(&j).unwrap())[0]["begun"];
    assert!(!begun.as_array().unwrap().contains(&json!(14)), "{begun}");
    let (again, turns) = play_on(&p, &j, bad);
    assert_eq!(failed(again), why);
    assert_eq!(turns, 0);
}

#[test]
fn a_loop_can_count_its_failures_in_all() {
    // Items 1, 4 and 7 fail: never two in a row, never half of them.
    let every_third: fn(usize) -> bool = |i| i % 3 == 1;
    for par in ["", "parallel 3"] {
        let p = program(12, par, "trip 5 or 3 in all");
        let (out, _, j) = play(&p, &format!("in-all-{}.jsonl", par.len()), every_third);
        let why = failed(out);
        assert!(
            why.contains(
                "(`trip 5 or 3 in all`): 3 items failed, as many as the loop puts up with; "
            ),
            "{why}"
        );
        let t = tripped(&j);
        assert_eq!(t[0]["trip"], "trip 5 or 3 in all");
        // The third to fail is the seventh item; no more than what could
        // still be needed was begun beside it.
        assert_eq!((&t[0]["failed"], &t[0]["ended"]), (&json!(3), &json!(7)));
    }
    // Fewer than that: each is its item's.
    let p = program(6, "", "trip 3 in all");
    let (out, _, j) = play(&p, "in-all-under.jsonl", every_third);
    assert_eq!(done(out), "4 handled, 2 lost");
    assert!(tripped(&j).is_empty());
}

#[test]
fn a_share_can_be_of_all_the_items_there_are() {
    // `trip 20%` would stop at the fifth, with two of five failed; two of
    // twenty are ten in a hundred of them all.
    let first_two: fn(usize) -> bool = |i| i <= 2;
    let p = program(20, "", "trip 20%");
    failed(play(&p, "share-ended.jsonl", first_two).0);
    let p = program(20, "", "trip 11% of all");
    let (out, _, _) = play(&p, "share-all-under.jsonl", first_two);
    assert_eq!(done(out), "18 handled, 2 lost");
    for par in ["", "parallel 4"] {
        let p = program(20, par, "trip 10% of all");
        let (out, _, _) = play(&p, &format!("share-all-{}.jsonl", par.len()), first_two);
        let why = failed(out);
        assert!(
            why.contains("2 of all 20 items failed, as many as the loop puts up with"),
            "{why}"
        );
    }
}

/// What a loop trips at may come with the run, and is held to what it is.
#[test]
fn what_a_loop_trips_at_may_be_worked_out() {
    let src = r#"
use roles { owner }
workflow main(most: Int = 2, share: Number = 100, oks: List<Bool> = [false, true, false, true]) -> Text {
  r = try {
    let done = for ok in oks isolated as lost trip most in all or share% of all {
      if !ok { fail "no" }
      yield 1
    }
    yield "{done.len} done, {lost.len} lost"
  } on fail { skip }
  return r ?? "{work(r).failure?.code ?? "no code"}: {work(r).failed ?? ""}"
}
test "two in all" { run main()  expect result.starts_with("tripped: ")  expect result.contains("(`trip 2 in all or 100% of all`): 2 items failed") }
test "three would be enough" { run main(most: 3)  expect result == "2 done, 2 lost" }
test "the other of the two" { run main(most: 3, share: 25.5)  expect result.contains("(`trip 3 in all or 25.5% of all`): 2 of all 4 items failed") }
test "not a count" { run main(most: 0)  expect result == "expression: `for ok in ... trip most in all`: it is a count of failures, 1 or more, not 0" }
test "not a share" { run main(share: 0)  expect result.contains("`for ok in ... trip share% of all`: it is a share of the items, more than 0% and no more than 100%, not 0") }
test "nothing to go through" { run main(most: 0, oks: [])  expect result == "0 done, 0 lost" }
"#;
    let p = Program::parse(src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    for t in p.test() {
        assert!(t.failures.is_empty(), "{}: {:?}", t.name, t.failures);
    }
    for (how, says) in [
        ("trip 3 or 5", "`trip 3 or 5` counts the same twice"),
        (
            "trip 0 in all",
            "`trip 0 in all` is how many failures in all stop the loop, 1 or more",
        ),
        (
            "trip 120% of all",
            "is a share of the items, from 1% to 100%",
        ),
        ("trip name", "how many failures `trip` counts to"),
        ("trip nowhere in all", "nowhere"),
    ] {
        let src = format!(
            "main(name: Text) -> Int {{ let done = for n in [1, 2] isolated as lost {how} {{ yield n }}  return done.len + lost.len }}"
        );
        let e = Program::parse(&src).err().unwrap_or_default().join("\n");
        assert!(e.contains(says), "{how}\nwanted: {says}\ngot: {e}");
    }
}
