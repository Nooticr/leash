//! What a program keeps between runs: notes a workflow reads as it begins and
//! writes by name, and work carried to a later run. Each is played on a real
//! board file, with real journals, as the command line and the server do.

use leash::board::FileBoard;
use leash::host::{open_spec, Call, Host, ToolSpec, Turn, TurnRequest};
use leash::keep::Op;
use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::sync::{Arc, Barrier, Mutex};

const PROGRAM: &str = r#"
use roles { owner, ops }

api shop {
  url: "http://shop.invalid"
  tool store_status(store: Text) -> Text  get "/stores/{store}/status"  "Whether a store is connected."
  tool repair(store: Text, problem: Text) -> Text  once post "/stores/{store}/repair"  "Repair a store."
  tool pause() -> Text  get "/pause"  "Waits."
}

type Fix { store: Text, problem: Text }
queue fixes: Fix by store

rule connected(store: Text) = check store_status(store: store) == "connected"

policy {
  keep notes 30d
  keep carried 7d
  redact emails after 1d
}

workflow desk(scan: List<Fix> = [], hold: Bool = false, defer_for: Text = "") -> Text {
  on ready fixes as ops
  notes {
    last_run: Text = "never"
    runs:     Int = 0
    themes:   List<Text> = []
  }
  say "run {runs + 1}, after {last_run}"
  for f in scan {
    defer fixes f until connected(f.store) "waiting for the store"
  }
  for f in fixes.ready {
    if f.attempts > 2 {
      close fixes f blocked "tried {f.attempts - 1} times: {f.reason}"
    } else {
      call repair(store: f.store, problem: f.problem) -> out: Text
      close fixes f done "repaired: {out}"
    }
  }
  if hold {
    call pause() -> waited: Text
  }
  note last_run = today
  note runs += 1
  note themes += "r{runs}"
  return "{last_run}/{runs}"
}

workflow reader() -> Text {
  notes { last_run: Text = "never" }
  return last_run
}

workflow overwrite(v: Text = "x") -> Text {
  notes { last_run: Text = "never" }
  call pause() -> waited: Text
  note last_run = v anyway
  return last_run
}

workflow strict(v: Text = "x") -> Text {
  notes { last_run: Text = "never" }
  call pause() -> waited: Text
  note last_run = v
  return last_run
}

workflow add_only() -> Text {
  notes { runs: Int = 0 }
  call pause() -> waited: Text
  note runs += 10
  return "{runs}"
}
"#;

/// The same store, heard of again: what is said last is what is worked on.
const NEWEST: &str = r#"
use roles { ops }
type Fix { store: Text, problem: Text }
queue fixes: Fix by store

workflow hears(f: Fix, later: Bool = false) -> Text {
  if later {
    defer fixes f replacing for 10m "heard"
  } else {
    add fixes f "heard" priority high replacing
  }
  return "heard"
}
workflow first(f: Fix) -> Text {
  add fixes f
  return "heard"
}
"#;

#[derive(Clone, Default)]
struct Shop {
    connected: Arc<Mutex<Vec<String>>>,
    repaired: Arc<Mutex<Vec<String>>>,
    status_asked: Arc<Mutex<usize>>,
    barrier: Option<Arc<Barrier>>,
    fail_repair: Arc<Mutex<bool>>,
}

impl Host for Shop {
    fn turn(&mut self, _: &TurnRequest) -> Result<Turn, String> {
        Err("no model in this test".into())
    }
    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        open_spec(full)
    }
    fn tool(&mut self, full: &str, args: &Value) -> Result<Value, String> {
        match full {
            "shop.store_status" => {
                *self.status_asked.lock().unwrap() += 1;
                let store = args["store"].as_str().unwrap_or("");
                let on = self.connected.lock().unwrap().iter().any(|s| s == store);
                Ok(json!(if on { "connected" } else { "pending" }))
            }
            "shop.repair" => {
                if *self.fail_repair.lock().unwrap() {
                    return Err("the shop is down".into());
                }
                self.repaired
                    .lock()
                    .unwrap()
                    .push(args["store"].as_str().unwrap_or("").to_string());
                Ok(json!("ok"))
            }
            "shop.pause" => {
                if let Some(b) = &self.barrier {
                    b.wait();
                    b.wait();
                }
                Ok(json!("go"))
            }
            other => Err(format!("no tool {other}")),
        }
    }
    fn judge(&mut self, _: &leash::ast::AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        None
    }
    fn handler(&mut self, _: &Call) -> Result<(), String> {
        Ok(())
    }
}

struct Desk {
    dir: std::path::PathBuf,
    program: Program,
    n: std::sync::atomic::AtomicUsize,
}

impl Desk {
    fn new(name: &str) -> Desk {
        let dir = std::env::temp_dir().join(format!("leash-carried-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Desk {
            dir,
            program: Program::parse(PROGRAM).unwrap_or_else(|e| panic!("{}", e.join("\n"))),
            n: Default::default(),
        }
    }
    fn board(&self) -> FileBoard {
        FileBoard(self.dir.join("board.json"))
    }
    fn journal(&self) -> String {
        let n = self.n.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        self.dir
            .join(format!("run{n}.jsonl"))
            .to_string_lossy()
            .to_string()
    }
    /// One run, as `leash run` plays it.
    fn go(&self, host: &Shop, journal: &str, workflow: &str, inputs: Value, skew: u64) -> Outcome {
        Engine::new(&self.program, host.clone())
            .journal(journal)
            .board(self.board())
            .clock_skew(skew)
            .run(Some(workflow), &inputs, &json!({}), "ops")
            .unwrap()
            .outcome
    }
    fn items(&self) -> Vec<Value> {
        leash::board::kept(
            &self.board(),
            "",
            &Op::Items {
                queue: "fixes".into(),
            },
            0,
        )
        .unwrap()
        .as_array()
        .unwrap()
        .clone()
    }
    fn item(&self, id: &str) -> Value {
        self.items()
            .into_iter()
            .find(|i| i["id"] == id)
            .unwrap_or_else(|| panic!("no item {id}"))
    }
    fn notes(&self, wf: &str) -> Value {
        leash::board::kept(
            &self.board(),
            "",
            &Op::Notes {
                workflow: wf.into(),
            },
            0,
        )
        .unwrap()
    }
}

fn done(o: Outcome) -> String {
    match o {
        Outcome::Done(v) => v
            .as_str()
            .map(String::from)
            .unwrap_or_else(|| v.to_string()),
        other => panic!("{other:?}"),
    }
}

fn fix(store: &str) -> Value {
    json!({"store": store, "problem": "feed empty"})
}

/// What an operator says of an item: done, or why not.
fn hand(done: bool, why: &str) -> leash::keep_admin::Hand<'_> {
    leash::keep_admin::Hand {
        said: why,
        blocked: !done,
        ..Default::default()
    }
}

#[test]
fn what_one_run_writes_the_next_reads() {
    let d = Desk::new("notes");
    let shop = Shop::default();
    let first = done(d.go(&shop, &d.journal(), "desk", json!({}), 0));
    assert!(first.ends_with("/1"), "{first}");
    assert_eq!(d.notes("desk")["runs"]["value"], 1);
    assert_eq!(d.notes("desk")["runs"]["version"], 1);

    // The next run began from what the first wrote: it says so itself.
    let j2 = d.journal();
    let second = done(d.go(&shop, &j2, "desk", json!({}), 0));
    assert!(second.ends_with("/2"), "{second}");
    assert_eq!(d.notes("desk")["themes"]["value"], json!(["r1", "r2"]));
    let started: Value = serde_json::from_str(
        std::fs::read_to_string(&j2)
            .unwrap()
            .lines()
            .next()
            .unwrap(),
    )
    .unwrap();
    // The notes the run read are on its first line, with their versions.
    assert_eq!(
        started["data"]["notes"]["runs"],
        json!({"value": 1, "version": 1})
    );
    assert_eq!(started["data"]["notes"]["last_run"]["version"], 1);
    // Another workflow's notes are its own.
    assert_eq!(
        done(d.go(&shop, &d.journal(), "reader", json!({}), 0)),
        "never"
    );
}

#[test]
fn a_run_played_again_writes_nothing_and_reads_what_it_read() {
    let d = Desk::new("replay");
    let shop = Shop::default();
    let j1 = d.journal();
    let first = done(d.go(&shop, &j1, "desk", json!({"scan": [fix("north")]}), 0));
    shop.connected.lock().unwrap().push("north".into());
    done(d.go(&shop, &d.journal(), "desk", json!({}), 0));
    let board_before = std::fs::read(d.dir.join("board.json")).unwrap();
    let stamp = std::fs::metadata(d.dir.join("board.json"))
        .unwrap()
        .modified()
        .unwrap();
    let calls = *shop.status_asked.lock().unwrap();
    let repaired = shop.repaired.lock().unwrap().len();

    // The first run, played again from its journal: the same answer, though
    // the notes are now at version 2 and the fix is closed.
    let again = done(d.go(&shop, &j1, "desk", json!({}), 0));
    assert_eq!(again, first);
    assert_eq!(
        std::fs::read(d.dir.join("board.json")).unwrap(),
        board_before
    );
    assert_eq!(
        std::fs::metadata(d.dir.join("board.json"))
            .unwrap()
            .modified()
            .unwrap(),
        stamp
    );
    // No tool was called, nothing was repaired: nothing was played.
    assert_eq!(*shop.status_asked.lock().unwrap(), calls);
    assert_eq!(shop.repaired.lock().unwrap().len(), repaired);
    // And the run's own journal proves its whole plan was played.
    let a = d.program.audit(&j1).unwrap();
    assert!(
        a.problems.is_empty() && a.remaining.is_empty(),
        "{:?}",
        a.problems
    );
}

#[test]
fn a_crash_between_the_store_and_the_journal_does_not_write_twice() {
    let d = Desk::new("crash");
    let shop = Shop::default();
    let j = d.journal();
    done(d.go(&shop, &j, "desk", json!({}), 0));
    assert_eq!(d.notes("desk")["runs"]["value"], 1);
    // The process died after the store took `note runs += 1` and before the
    // journal held it: the last lines of the journal are lost.
    let text = std::fs::read_to_string(&j).unwrap();
    let kept: Vec<&str> = text.lines().collect();
    let cut = kept
        .iter()
        .position(|l| l.contains("\"note.written\"") && l.contains("\"runs\""))
        .unwrap();
    std::fs::write(&j, kept[..cut].join("\n") + "\n").unwrap();
    // Resumed: the step is played again, finds its answer in the store, and
    // the count is one, not two.
    let out = done(d.go(&shop, &j, "desk", json!({}), 0));
    assert_eq!(d.notes("desk")["runs"]["value"], 1, "{out}");
    assert_eq!(d.notes("desk")["runs"]["version"], 1);
    assert!(out.ends_with("/1"), "{out}");
    let a = d.program.audit(&j).unwrap();
    assert!(
        a.problems.is_empty() && a.remaining.is_empty(),
        "{:?}",
        a.problems
    );
}

/// Two runs of one workflow side by side, the first held at its pause until
/// the second is over.
fn side_by_side(d: &Desk, first: &str, second: &str, a: Value, b: Value) -> (Outcome, Outcome) {
    let barrier = Arc::new(Barrier::new(2));
    let slow = Shop {
        barrier: Some(barrier.clone()),
        ..Default::default()
    };
    let (j1, j2) = (d.journal(), d.journal());
    std::thread::scope(|s| {
        let h = s.spawn(|| d.go(&slow, &j1, first, a, 0));
        // The first has read its notes and is at its pause.
        barrier.wait();
        let quick = Shop::default();
        let out2 = d.go(&quick, &j2, second, b, 0);
        barrier.wait();
        (h.join().unwrap(), out2)
    })
}

#[test]
fn a_run_reads_the_notes_as_they_were_when_it_began_and_is_told_of_a_conflict() {
    let d = Desk::new("conflict");
    // `strict` reads "never", pauses; `overwrite` (another workflow of the
    // same notes' name) is not the same note. Two runs of one workflow:
    let (a, b) = side_by_side(
        &d,
        "strict",
        "strict",
        json!({"v": "first"}),
        json!({"v": "second"}),
    );
    // The second ran while the first waited and wrote first.
    assert_eq!(done(b), "second");
    // The first had read version 0: it is told, and writes nothing.
    match a {
        Outcome::Failed(m) => {
            assert!(
                m.contains("another run wrote `last_run`") && m.contains("version 1"),
                "{m}"
            );
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(d.notes("strict")["last_run"]["value"], "second");
}

#[test]
fn last_writer_wins_only_when_the_program_says_so() {
    let d = Desk::new("anyway");
    let (a, b) = side_by_side(
        &d,
        "overwrite",
        "overwrite",
        json!({"v": "first"}),
        json!({"v": "second"}),
    );
    assert_eq!(done(b), "second");
    assert_eq!(done(a), "first");
    assert_eq!(d.notes("overwrite")["last_run"]["value"], "first");
    assert_eq!(d.notes("overwrite")["last_run"]["version"], 2);
}

#[test]
fn additions_made_side_by_side_all_count() {
    let d = Desk::new("adds");
    let (a, b) = side_by_side(&d, "add_only", "add_only", json!({}), json!({}));
    // Each read 0 when it began, and each added 10 to what was there.
    assert_eq!(done(b), "10");
    assert_eq!(done(a), "20");
    assert_eq!(d.notes("add_only")["runs"]["value"], 20);
}

#[test]
fn deferred_work_waits_for_its_condition_then_a_later_run_takes_and_closes_it() {
    let d = Desk::new("defer");
    let shop = Shop::default();
    // Run 1 finds a fix for a store that is not connected: it is carried.
    done(d.go(
        &shop,
        &d.journal(),
        "desk",
        json!({"scan": [fix("north")]}),
        0,
    ));
    let it = d.item("north");
    assert_eq!(it["state"], "deferred");
    assert_eq!(it["attempts"], 0);
    assert_eq!(it["until"], json!({"rule": "connected", "args": ["north"]}));
    assert!(shop.repaired.lock().unwrap().is_empty());

    // Still not connected: run 2 looks, finds nothing ready, and says so.
    let j2 = d.journal();
    done(d.go(&shop, &j2, "desk", json!({}), 0));
    let log = std::fs::read_to_string(&j2).unwrap();
    assert!(
        log.contains("\"queue.taken\"") && log.contains("\"waiting\":1"),
        "{log}"
    );
    assert_eq!(d.item("north")["state"], "deferred");

    // The store connects. The next run takes it, repairs it, closes it done.
    shop.connected.lock().unwrap().push("north".into());
    done(d.go(&shop, &d.journal(), "desk", json!({}), 0));
    let it = d.item("north");
    assert_eq!(it["state"], "done");
    assert_eq!(it["attempts"], 1);
    assert_eq!(it["reason"], "repaired: ok");
    assert_eq!(*shop.repaired.lock().unwrap(), vec!["north".to_string()]);
    let events: Vec<&str> = it["history"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["event"].as_str().unwrap())
        .collect();
    assert_eq!(events, ["deferred", "taken", "done"]);

    // Nothing is ready any more: a later run repairs nothing.
    done(d.go(&shop, &d.journal(), "desk", json!({}), 0));
    assert_eq!(shop.repaired.lock().unwrap().len(), 1);
}

#[test]
fn deferred_until_a_moment_is_ready_when_the_clock_gets_there() {
    let src = PROGRAM
        .replace(
            "defer fixes f until connected(f.store) \"waiting for the store\"",
            "defer fixes f for 1d \"tomorrow\"",
        )
        .replace(
            "check store_status(store: store) == \"connected\"",
            "store == \"x\"",
        );
    let mut d = Desk::new("time");
    d.program = Program::parse(&src).unwrap();
    let shop = Shop::default();
    done(d.go(
        &shop,
        &d.journal(),
        "desk",
        json!({"scan": [fix("south")]}),
        0,
    ));
    assert_eq!(d.item("south")["state"], "deferred");
    // Half a day on: not yet. A day and a minute on: ready, taken, repaired.
    done(d.go(&shop, &d.journal(), "desk", json!({}), 12 * 3_600_000));
    assert_eq!(d.item("south")["state"], "deferred");
    done(d.go(&shop, &d.journal(), "desk", json!({}), 86_400_000 + 60_000));
    assert_eq!(d.item("south")["state"], "done");
}

#[test]
fn an_item_keeps_its_identity_attempts_and_last_reason_across_runs() {
    let d = Desk::new("identity");
    let shop = Shop::default();
    *shop.fail_repair.lock().unwrap() = true;
    shop.connected.lock().unwrap().push("east".into());
    // Found, ready at once, taken, and the repair fails: the run fails with
    // the item in hand, and lets it go as it ends.
    let out = d.go(
        &shop,
        &d.journal(),
        "desk",
        json!({"scan": [fix("east")]}),
        0,
    );
    assert!(matches!(out, Outcome::Failed(_)), "{out:?}");
    let it = d.item("east");
    assert_eq!(
        (it["state"].as_str(), it["attempts"].as_u64()),
        (Some("deferred"), Some(1))
    );
    assert!(it["reason"].as_str().unwrap().contains("failed"), "{it}");
    let id = it["id"].clone();
    let created = it["created"].clone();

    // Found again by the next run, once its wait is over: the same item, not
    // a second one.
    let out = d.go(
        &shop,
        &d.journal(),
        "desk",
        json!({"scan": [fix("east")]}),
        10 * 60_000,
    );
    assert!(matches!(out, Outcome::Failed(_)), "{out:?}");
    assert_eq!(d.items().len(), 1);
    let it = d.item("east");
    assert_eq!((it["id"].clone(), it["created"].clone()), (id, created));
    assert_eq!(it["attempts"], 2);

    // The third time it is found tried too often: closed blocked, with the
    // reason that was last given, and nothing more is attempted.
    let out = d.go(&shop, &d.journal(), "desk", json!({}), 3_600_000);
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    let it = d.item("east");
    assert_eq!(it["state"], "blocked");
    assert_eq!(it["attempts"], 3);
    assert!(
        it["reason"]
            .as_str()
            .unwrap()
            .starts_with("tried 2 times: ")
            && it["reason"].as_str().unwrap().contains("failed"),
        "{}",
        it["reason"]
    );
    // A closed item found again is opened again, with its history kept.
    *shop.fail_repair.lock().unwrap() = false;
    done(d.go(
        &shop,
        &d.journal(),
        "desk",
        json!({"scan": [fix("east")]}),
        0,
    ));
    let it = d.item("east");
    assert_eq!(it["state"], "done");
    assert_eq!(it["attempts"], 1);
    let events: Vec<&str> = it["history"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["event"].as_str().unwrap())
        .collect();
    assert!(
        events.contains(&"reopened") && events.contains(&"blocked"),
        "{events:?}"
    );
    assert_eq!(d.items().len(), 1);
}

#[test]
fn two_runs_never_take_the_same_item() {
    let d = Desk::new("takes");
    let board = d.board();
    for s in ["a", "b", "c"] {
        leash::board::kept(
            &board,
            "",
            &Op::Put {
                queue: "fixes".into(),
                id: s.into(),
                value: fix(s),
                until: Value::Null,
                reason: String::new(),
                run: "x".into(),
                by: "desk".into(),
                work: serde_json::json!({}),
                replacing: false,
            },
            0,
        )
        .unwrap();
    }
    let ids: Vec<(String, Value)> = ["a", "b", "c"]
        .iter()
        .map(|s| (s.to_string(), Value::Null))
        .collect();
    let take = |run: &str, limit| {
        leash::board::kept(
            &board,
            "",
            &Op::Take {
                queue: "fixes".into(),
                ids: ids.clone(),
                limit,
                wip: None,
                run: run.into(),
                by: "desk".into(),
                owner: String::new(),
                own: vec![],
            },
            1,
        )
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["id"].as_str().unwrap().to_string())
        .collect::<Vec<_>>()
    };
    assert_eq!(take("one", Some(2)), ["a", "b"]);
    assert_eq!(take("two", None), ["c"]);
    assert!(take("three", None).is_empty());
    // A run that ends lets go of what it held.
    leash::board::kept(
        &board,
        "",
        &Op::Release {
            run: "one".into(),
            why: "gone".into(),
            idle: false,
            to: None,
        },
        2,
    )
    .unwrap();
    assert_eq!(take("three", None), ["a", "b"]);
}

#[test]
fn a_waiting_run_keeps_what_it_took_and_a_finished_one_lets_it_go() {
    let d = Desk::new("release");
    let shop = Shop::default();
    shop.connected.lock().unwrap().push("west".into());
    // The run takes the fix and closes it: nothing is left held.
    done(d.go(
        &shop,
        &d.journal(),
        "desk",
        json!({"scan": [fix("west")]}),
        0,
    ));
    assert!(d.items().iter().all(|i| i["taken_by"].is_null()));
}

#[test]
fn a_note_that_no_longer_fits_the_program_stops_the_run_before_it_does_anything() {
    let d = Desk::new("schema");
    let shop = Shop::default();
    done(d.go(&shop, &d.journal(), "desk", json!({}), 0));
    // The program changes: `runs` is now a Text.
    let changed = PROGRAM
        .replace("runs:     Int = 0", "runs:     Text = \"\"")
        .replace("note runs += 1\n", "note runs = \"x\"\n")
        .replace(
            "say \"run {runs + 1}, after {last_run}\"",
            "say \"after {last_run}\"",
        );
    let p = Program::parse(&changed).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let j = d.journal();
    let out = Engine::new(&p, Shop::default())
        .journal(&j)
        .board(d.board())
        .run(Some("desk"), &json!({}), &json!({}), "ops")
        .unwrap()
        .outcome;
    match out {
        Outcome::Failed(m) => assert!(
            m.contains("note `runs` of `desk` holds 1, which is not a Text")
                && m.contains("leash notes"),
            "{m}"
        ),
        other => panic!("{other:?}"),
    }
    // Nothing was written, and clearing the note lets the run begin again.
    assert_eq!(d.notes("desk")["runs"]["value"], 1);
    leash::keep_admin::note_clear(&p.file, &d.board(), "desk", Some("runs")).unwrap();
    let out = Engine::new(&p, Shop::default())
        .journal(&d.journal())
        .board(d.board())
        .run(Some("desk"), &json!({}), &json!({}), "ops")
        .unwrap()
        .outcome;
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    // A value of the old shape that does fit the new type is simply read.
    leash::keep_admin::note_set(&p.file, &d.board(), "desk", "runs", &json!("7")).unwrap();
}

#[test]
fn a_person_reads_edits_and_clears_notes_and_items() {
    let d = Desk::new("admin");
    let shop = Shop::default();
    done(d.go(
        &shop,
        &d.journal(),
        "desk",
        json!({"scan": [fix("north")]}),
        0,
    ));
    let f = &d.program.file;
    let b = d.board();
    let n = leash::keep_admin::notes(f, &b, Some("desk")).unwrap();
    assert_eq!(n["desk"]["runs"]["value"], 1);
    assert_eq!(n["desk"]["themes"]["declared"], true);
    // Set, held to the note's type.
    leash::keep_admin::note_set(f, &b, "desk", "runs", &json!(41)).unwrap();
    assert!(leash::keep_admin::note_set(f, &b, "desk", "runs", &json!("x")).is_err());
    assert!(leash::keep_admin::note_set(f, &b, "desk", "nope", &json!(1)).is_err());
    done(d.go(&shop, &d.journal(), "desk", json!({}), 0));
    assert_eq!(d.notes("desk")["runs"]["value"], 42);
    leash::keep_admin::note_clear(f, &b, "desk", None).unwrap();
    assert!(d.notes("desk").as_object().unwrap().is_empty());
    // Work: handed in from outside, made ready by hand, closed by hand.
    leash::keep_admin::add(
        f,
        &b,
        "fixes",
        &fix("moon"),
        Some("2099-01-01"),
        "from the app",
        false,
    )
    .unwrap();
    assert_eq!(d.item("moon")["state"], "deferred");
    leash::keep_admin::act(f, &b, "fixes", "moon", "ready", &hand(true, "")).unwrap();
    assert_eq!(d.item("moon")["state"], "ready");
    leash::keep_admin::act(f, &b, "fixes", "moon", "close", &hand(false, "nobody home")).unwrap();
    assert_eq!(d.item("moon")["state"], "blocked");
    assert!(leash::keep_admin::add(f, &b, "fixes", &json!({"store": 1}), None, "", false).is_err());
    // The same through the server's routes.
    let (s, body) = leash::keep_admin::route(
        f,
        &b,
        None,
        "GET",
        &["carried", "fixes"],
        "state=blocked",
        &Value::Null,
    );
    assert_eq!(s, 200);
    assert_eq!(body["items"][0]["reason"], "nobody home");
    let (s, _) = leash::keep_admin::route(
        f,
        &b,
        None,
        "DELETE",
        &["carried", "fixes", "moon"],
        "",
        &Value::Null,
    );
    assert_eq!(s, 200);
    assert!(d.items().iter().all(|i| i["id"] != "moon"));
    // A key a path cannot hold, and a closed item: both go with the queue.
    leash::keep_admin::add(f, &b, "fixes", &fix("a b/c"), Some("2099-01-01"), "", false).unwrap();
    leash::keep_admin::add(f, &b, "fixes", &fix("sun"), None, "", false).unwrap();
    leash::keep_admin::act(f, &b, "fixes", "sun", "close", &hand(true, "")).unwrap();
    let there = d.items().len();
    assert!(there >= 2);
    for (queue, code, dropped) in [("fixes", 200, there), ("fixes", 200, 0), ("nope", 400, 0)] {
        let (s, body) =
            leash::keep_admin::route(f, &b, None, "DELETE", &["carried", queue], "", &Value::Null);
        assert_eq!(s, code, "{body}");
        assert_eq!(body["dropped"].as_u64().unwrap_or(0) as usize, dropped);
    }
    assert!(d.items().is_empty());
    let (s, _) = leash::keep_admin::route(
        f,
        &b,
        None,
        "PUT",
        &["notes", "desk", "runs"],
        "",
        &json!({"value": 3}),
    );
    assert_eq!(s, 200);
    let (s, _) = leash::keep_admin::route(
        f,
        &b,
        None,
        "PUT",
        &["notes", "desk", "runs"],
        "",
        &json!({"value": "x"}),
    );
    assert_eq!(s, 400);
}

#[test]
fn what_is_kept_is_kept_as_long_as_the_policy_says() {
    let d = Desk::new("retention");
    let shop = Shop::default();
    shop.connected.lock().unwrap().push("north".into());
    done(d.go(
        &shop,
        &d.journal(),
        "desk",
        json!({"scan": [json!({"store": "north", "problem": "write to ana@example.org"})]}),
        0,
    ));
    // Closed done, with an email in what it carried and in its history.
    assert_eq!(d.item("north")["state"], "done");
    leash::keep_admin::act(
        &d.program.file,
        &d.board(),
        "fixes",
        "north",
        "close",
        &hand(true, "told ana@example.org"),
    )
    .unwrap();
    let rules = leash::retention::Rules::of(&d.program.file);
    assert_eq!(
        rules.keep_notes,
        Some(std::time::Duration::from_secs(30 * 86_400))
    );
    let day = 86_400_000u64;
    let at = |ms: u64| {
        // The store dates what it writes by the real clock: sweeps are
        // played at a moment after it.
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64
            + ms
    };
    // Two days on: the personal data goes, the item and the notes stay.
    let r = leash::keep::sweep(&d.board(), &rules, at(2 * day), false).unwrap();
    assert!(r["scrubbed"].as_u64().unwrap() >= 1, "{r}");
    assert_eq!(r["dropped"], 0);
    let it = d.item("north");
    assert!(!it.to_string().contains("ana@example.org"), "{it}");
    assert!(d.notes("desk")["runs"]["value"] == 1);
    // A dry sweep changes nothing.
    let before = std::fs::read(d.dir.join("board.json")).unwrap();
    leash::keep::sweep(&d.board(), &rules, at(40 * day), true).unwrap();
    assert_eq!(std::fs::read(d.dir.join("board.json")).unwrap(), before);
    // Eight days on: the closed item is dropped. Thirty-one: the notes too.
    let r = leash::keep::sweep(&d.board(), &rules, at(8 * day), false).unwrap();
    assert_eq!(r["dropped"], 1, "{r}");
    assert!(d.items().is_empty());
    assert_eq!(d.notes("desk")["runs"]["value"], 1);
    let r = leash::keep::sweep(&d.board(), &rules, at(31 * day), false).unwrap();
    assert!(r["dropped"].as_u64().unwrap() >= 3, "{r}");
    assert!(d.notes("desk").as_object().unwrap().is_empty());
}

#[test]
fn ready_work_names_the_workflows_it_begins() {
    let d = Desk::new("ready");
    let b = d.board();
    let now = 1_000;
    assert!(leash::keep::ready_listeners(&d.program.file, &b, now).is_empty());
    // Deferred until a moment: ready once the clock is there. A rule is not
    // asked from here.
    leash::keep_admin::add(
        &d.program.file,
        &b,
        "fixes",
        &fix("a"),
        Some("2099-01-01"),
        "",
        false,
    )
    .unwrap();
    assert!(leash::keep::ready_listeners(&d.program.file, &b, now).is_empty());
    let far = 5_000_000_000_000u64;
    assert_eq!(
        leash::keep::ready_listeners(&d.program.file, &b, far),
        vec![("desk".to_string(), "ops".to_string(), "fixes".to_string())]
    );
    leash::keep_admin::add(&d.program.file, &b, "fixes", &fix("b"), None, "", false).unwrap();
    assert_eq!(
        leash::keep::ready_listeners(&d.program.file, &b, now).len(),
        1
    );
}

#[test]
fn the_compiler_refuses_what_it_cannot_keep() {
    let base =
        |extra: &str| format!("use roles {{ owner }}\ntype Fix {{ store: Text, n: Int }}\n{extra}");
    let refused = |src: &str, why: &str| match Program::parse(src) {
        Ok(_) => panic!("accepted, but should be refused for: {why}\n{src}"),
        Err(e) => assert!(
            e.iter().any(|m| m.contains(why)),
            "{}\nwanted: {why}",
            e.join("\n")
        ),
    };
    refused(
        &base("queue q: Fix by nope\nworkflow w() -> Text { return \"x\" }"),
        "has no such field",
    );
    refused(
        &base("queue q: Fix by n\nqueue q: Fix by n\nworkflow w() -> Text { return \"x\" }"),
        "declared twice",
    );
    refused(
        &base("queue q: Text by n\nworkflow w() -> Text { return \"x\" }"),
        "is a record",
    );
    refused(
        &base("workflow w() -> Text { note x = 1\n return \"x\" }"),
        "keeps no such note",
    );
    refused(
        &base("workflow w() -> Text { notes { x: Int = 0 }\n note x = \"s\"\n return \"x\" }"),
        "what is written to note `x`",
    );
    refused(
        &base("workflow w() -> Text { notes { x: Text = \"\" }\n note x += \"s\"\n return \"x\" }"),
        "only a number, an amount of money, a duration or a list",
    );
    refused(&base("queue q: Fix by store\nworkflow w() -> Text { close q Fix { store: \"a\", n: 1 } blocked\n return \"x\" }"), "says why");
    refused(&base("queue q: Fix by store\nworkflow w() -> Text { defer q Fix { store: \"a\", n: 1 } until 2027-01-04 for 1d\n return \"x\" }"), "");
    refused(&base("queue q: Fix by store\nworkflow w() -> Text { defer q Fix { store: \"a\", n: 1 } until nothing(1)\n return \"x\" }"), "");
    refused(&base("workflow w() -> Text { notes { x: Int = 0 }\n return \"x\" }\nworkflow v() -> Text { run w() -> r\n return r }"), "keeps notes");
    refused(&base("queue q: Fix by store\nworkflow w(a: Int) -> Text { on ready q as owner\n return \"x\" }"), "needs a default");
    refused(
        &base("workflow w() -> Text { notes { today: Int = 0 }\n return \"x\" }"),
        "language's own names",
    );
}

#[test]
fn untrusted_text_does_not_become_the_programs_by_waiting_a_day() {
    let head = "use roles { owner }\ntype Fix { store: Text, body: Text untrusted }\nqueue q: Fix by store\n";
    let tail = |notes: &str, step: &str| {
        format!("{head}tools web {{ url: \"http://x.invalid\" use: [fetch] }}\nagent a {{ provider: http url: \"http://agent.invalid\" }}\nworkflow w(mail: Text untrusted = \"\") -> Text {{\n agent: a\n on fail {{ retry 0 then notify owner \"x\" then abort }}\n notes {{ {notes} }}\n {step}\n return \"x\"\n}}\n")
    };
    let refused = |src: String, why: &str| match Program::parse(&src) {
        Ok(_) => panic!("accepted, but should be refused for: {why}\n{src}"),
        Err(e) => assert!(
            e.iter().any(|m| m.contains(why)),
            "{}\nwanted: {why}",
            e.join("\n")
        ),
    };
    refused(
        tail("seen: Text = \"\"", "note seen = mail"),
        "is written untrusted text",
    );
    Program::parse(&tail("seen: Text untrusted = \"\"", "note seen = mail"))
        .unwrap_or_else(|e| panic!("{}", e.join("\n")));
    refused(
        tail("", "add q Fix { store: mail, body: \"x\" }"),
        "carries untrusted text into `q`",
    );
    Program::parse(&tail("", "add q Fix { store: \"s\", body: mail }"))
        .unwrap_or_else(|e| panic!("{}", e.join("\n")));
}

/// `add ... replacing`: work found again while it is open is what is said
/// now. Held by a run, it is that once the run lets go of it.
#[test]
fn work_found_again_with_replacing_is_what_is_said_last() {
    let mut d = Desk::new("newest");
    d.program = Program::parse(NEWEST).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let shop = Shop::default();
    let said = |problem: &str| json!({"store": "a", "problem": problem});
    let hears = |problem: &str, later: bool| {
        let j = d.journal();
        d.go(
            &shop,
            &j,
            "hears",
            json!({"f": said(problem), "later": later}),
            0,
        );
        std::fs::read_to_string(&j)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str::<Value>(l).unwrap())
            .find(|e| e["kind"] == "queue.put")
            .unwrap()["data"]
            .clone()
    };
    let op = |op: Op| leash::board::kept(&d.board(), "", &op, 1).unwrap();
    let take = |run: &str| {
        op(Op::Take {
            queue: "fixes".into(),
            ids: vec![("a".into(), Value::Null)],
            limit: None,
            wip: None,
            run: run.into(),
            by: "fixer".into(),
            owner: String::new(),
            own: vec![],
        })
    };
    let close = |run: &str| {
        op(Op::Close {
            anyway: false,
            queue: "fixes".into(),
            id: "a".into(),
            done: true,
            reason: "repaired".into(),
            run: run.into(),
            by: "fixer".into(),
            work: json!({}),
        })
    };

    // Without the word, found again is the same item, as it was.
    d.go(&shop, &d.journal(), "first", json!({"f": said("one")}), 0);
    d.go(&shop, &d.journal(), "first", json!({"f": said("two")}), 0);
    assert_eq!(d.item("a")["value"]["problem"], "one");
    // With it, what is said now, how pressing it is included.
    assert_eq!(hears("three", false)["replaced"], true);
    let it = d.item("a");
    assert_eq!(
        (&it["value"]["problem"], &it["priority"], &it["state"]),
        (&json!("three"), &json!("high"), &json!("ready"))
    );
    assert_eq!(d.items().len(), 1);
    // `defer` moves its time with it: only the last of a burst is worked on.
    hears("four", true);
    let once = d.item("a");
    assert_eq!(
        (&once["state"], &once["value"]["problem"]),
        (&json!("deferred"), &json!("four"))
    );
    hears("five", true);
    assert!(d.item("a")["until"]["at"].as_u64() >= once["until"]["at"].as_u64());

    // Held by a run, the run goes on with what it took; closed, the item is
    // open again with what was said meanwhile, the last of it.
    hears("six", false);
    take("r1");
    assert_eq!(hears("seven", false)["newer"], true);
    hears("eight", false);
    let it = d.item("a");
    assert_eq!(
        (&it["state"], &it["value"]["problem"]),
        (&json!("taken"), &json!("six"))
    );
    close("r1");
    let it = d.item("a");
    assert_eq!(
        (&it["state"], &it["value"]["problem"]),
        (&json!("ready"), &json!("eight"))
    );
    assert_eq!((&it["reopened"], &it["attempts"]), (&json!(1), &json!(0)));
    assert!(it["newer"].is_null());
    // Nothing said meanwhile: closed is closed.
    take("r2");
    close("r2");
    assert_eq!(d.item("a")["state"], "done");
    // Said again after it was closed, it is opened again, as ever.
    hears("nine", false);
    assert_eq!(d.item("a")["reopened"], 2);

    // A run that failed on it: it waits its turn, with the newest content,
    // and is not tried at once for having been found again.
    take("r3");
    hears("ten", false);
    op(Op::Failed {
        run: "r3".into(),
        items: None,
        why: "no".into(),
        wait: 300_000,
        tries: vec![],
    });
    let it = d.item("a");
    assert_eq!(
        (&it["state"], &it["value"]["problem"]),
        (&json!("deferred"), &json!("ten"))
    );
    let until = it["until"].clone();
    hears("eleven", false);
    let it = d.item("a");
    assert_eq!(
        (&it["until"], &it["value"]["problem"]),
        (&until, &json!("eleven"))
    );
    assert_eq!(it["failed"], 1);
}
