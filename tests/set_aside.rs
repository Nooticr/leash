//! What a run that fails leaves of the work it took. Found on a served
//! program: a workflow begun by `on ready` failed on its item, the item was
//! ready again at once and began it again, four runs in fourteen minutes,
//! each paid for; and with `limit 1` nothing behind that item ever began. An
//! item a run failed on waits, longer each time, behind what has not failed;
//! after three it is set aside, said once, until a person makes it ready.

use leash::board::FileBoard;
use leash::host::{open_spec, Call, Host, ToolSpec, Turn, TurnRequest};
use leash::keep::Op;
use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

const MINUTE: u64 = 60_000;
const HOUR: u64 = 60 * MINUTE;

fn source(queue: &str, body: &str) -> String {
    format!(
        r#"
use roles {{ owner, ops }}
api shop {{
  url: "http://shop.invalid"
  tool work(id: Text) -> Text  post "/work/{{id}}"  "Does one job."
}}
type Job {{ id: Text }}
queue jobs: Job by id{queue}

workflow desk(more: List<Job> = []) -> Text {{
  on ready jobs as ops
  on fail {{ retry 0 then notify owner "the desk failed" then abort }}
  for m in more {{ add jobs m }}
{body}
  return "ok"
}}
"#
    )
}

const ONE: &str = r#"  for j in jobs.ready limit 1 {
    call work(id: j.id) -> out: Text
    close jobs j done
  }"#;

#[derive(Clone, Default)]
struct Shop {
    bad: Arc<Mutex<Vec<String>>>,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Host for Shop {
    fn turn(&mut self, _: &TurnRequest) -> Result<Turn, String> {
        Err("no model in this test".into())
    }
    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        open_spec(full)
    }
    fn tool(&mut self, _: &str, args: &Value) -> Result<Value, String> {
        let id = args["id"].as_str().unwrap_or("").to_string();
        self.asked.lock().unwrap().push(id.clone());
        if self.bad.lock().unwrap().contains(&id) {
            return Err("the shop is down".into());
        }
        Ok(json!("ok"))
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
    shop: Shop,
    n: usize,
}

impl Desk {
    fn new(name: &str, queue: &str, body: &str, bad: &[&str]) -> Desk {
        let dir = std::env::temp_dir().join(format!("leash-aside-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let shop = Shop::default();
        *shop.bad.lock().unwrap() = bad.iter().map(|s| s.to_string()).collect();
        let src = source(queue, body);
        Desk {
            dir,
            program: Program::parse(&src).unwrap_or_else(|e| panic!("{}\n{src}", e.join("\n"))),
            shop,
            n: 0,
        }
    }
    fn board(&self) -> FileBoard {
        FileBoard(self.dir.join("board.json"))
    }
    /// A run `after` this long; its outcome, and its journal.
    fn run(&mut self, more: &[&str], after: u64) -> (Outcome, Vec<Value>) {
        self.n += 1;
        let j = self.dir.join(format!("run{}.jsonl", self.n));
        let more: Vec<Value> = more.iter().map(|id| json!({"id": id})).collect();
        let out = Engine::new(&self.program, self.shop.clone())
            .journal(&j.to_string_lossy())
            .board(self.board())
            .clock_skew(after)
            .run(Some("desk"), &json!({"more": more}), &json!({}), "ops")
            .unwrap()
            .outcome;
        let events = std::fs::read_to_string(&j)
            .unwrap()
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect();
        (out, events)
    }
    fn item(&self, id: &str) -> Value {
        let op = Op::Items {
            queue: "jobs".into(),
        };
        leash::board::kept(&self.board(), "", &op, 0)
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["id"] == id)
            .unwrap_or_else(|| panic!("no item {id}"))
            .clone()
    }
    fn asked(&self) -> Vec<String> {
        std::mem::take(&mut *self.shop.asked.lock().unwrap())
    }
    fn begins(&self, at: u64) -> bool {
        !leash::keep::ready_listeners(&self.program.file, &self.board(), at).is_empty()
    }
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

fn failed(o: &Outcome) -> bool {
    matches!(o, Outcome::Failed(_))
}

fn count(events: &[Value], kind: &str) -> usize {
    events.iter().filter(|e| e["kind"] == kind).count()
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
fn an_item_a_run_failed_on_waits_longer_each_time_and_is_then_set_aside() {
    let mut d = Desk::new("waits", "", ONE, &["a"]);
    assert!(failed(&d.run(&["a"], 0).0));
    assert_eq!(d.item("a")["failed"], 1);
    // Not ready again at once: neither for a listener nor for a run.
    assert!(!d.begins(now()));
    assert!(d.begins(now() + 6 * MINUTE));
    d.asked();
    assert!(!failed(&d.run(&[], MINUTE).0));
    assert!(d.asked().is_empty());
    // Five minutes, then twenty.
    let (out, ev) = d.run(&[], 6 * MINUTE);
    assert!(failed(&out));
    assert_eq!(count(&ev, "queue.aside"), 0);
    assert!(!d.begins(now() + 20 * MINUTE));
    assert!(d.begins(now() + 27 * MINUTE));
    // The third failure sets it aside: said once, and to a person.
    let (out, ev) = d.run(&[], 27 * MINUTE);
    assert!(failed(&out));
    assert_eq!(count(&ev, "queue.aside"), 1);
    assert_eq!(ev.last().unwrap()["kind"], "run.failed");
    let told: Vec<&Value> = ev
        .iter()
        .filter(|e| e["kind"] == "notify.sent")
        .filter(|e| {
            e["data"]["message"]
                .as_str()
                .unwrap()
                .contains("is set aside")
        })
        .collect();
    assert_eq!(told.len(), 1);
    let it = d.item("a");
    assert!(it["aside"].is_object(), "{it}");
    assert!(it["failure"].as_str().unwrap().contains("the shop is down"));
    // What a program reads of it is the engine's words, not the service's.
    assert!(!it["reason"].as_str().unwrap().contains("shop is down"));
    // For good: found again it is the same item, and years go by.
    d.asked();
    let (out, ev) = d.run(&["a"], 9_000 * HOUR);
    assert!(!failed(&out));
    assert!(d.asked().is_empty());
    assert_eq!(count(&ev, "queue.aside"), 0);
    assert!(!d.begins(now() + 9_000 * HOUR));
}

#[test]
fn a_person_sees_what_is_set_aside_and_makes_it_ready_again() {
    let mut d = Desk::new("person", " at most 1 attempts", ONE, &["a"]);
    assert!(failed(&d.run(&["a"], 0).0));
    let (file, board) = (&d.program.file, d.board());
    let counts = leash::keep_admin::counts(file, &board).unwrap();
    assert_eq!(counts["jobs"]["aside"], 1, "{counts}");
    assert_eq!(counts["jobs"]["deferred"], 0, "{counts}");
    let seen = leash::keep_admin::items(file, &board, "jobs", Some("aside")).unwrap();
    assert_eq!(seen[0]["state"], "aside", "{seen}");
    assert_eq!(seen[0]["failed"], 1);
    assert!(seen[0]["failure"].as_str().unwrap().contains("down"));
    leash::keep_admin::act(file, &board, "jobs", "a", "ready", &hand(true, "")).unwrap();
    assert!(d.begins(now()));
    assert_eq!(d.item("a")["failed"], 0);
    d.shop.bad.lock().unwrap().clear();
    assert!(!failed(&d.run(&[], 0).0));
    assert_eq!(d.item("a")["state"], "done");
}

#[test]
fn what_has_not_failed_comes_first() {
    let mut d = Desk::new("first", "", ONE, &["a"]);
    assert!(failed(&d.run(&["a", "b", "c"], 0).0));
    // The one behind it is not held back by it, and did not fail.
    assert_eq!(d.item("b")["failed"], 0);
    assert!(d.begins(now()));
    d.asked();
    assert!(!failed(&d.run(&[], 0).0));
    assert_eq!(d.asked(), ["b"]);
    // Ready again itself, it still comes after.
    assert!(!failed(&d.run(&[], HOUR).0));
    assert_eq!(d.asked(), ["c"]);
}

#[test]
fn only_what_a_run_had_begun_counts_as_failed() {
    let all = ONE.replace(" limit 1", "");
    let mut d = Desk::new("begun", "", &all, &["b"]);
    assert!(failed(&d.run(&["a", "b", "c"], 0).0));
    assert_eq!(d.item("a")["state"], "done");
    assert_eq!(d.item("b")["failed"], 1);
    let c = d.item("c");
    assert_eq!(
        (c["state"].as_str(), &c["failed"]),
        (Some("ready"), &json!(0))
    );
}

#[test]
fn an_item_that_fails_in_an_isolated_loop_waits_too() {
    let all = ONE.replace(" limit 1", " isolated as lost");
    let mut d = Desk::new("isolated", " at most 2 attempts", &all, &["b"]);
    let (out, _) = d.run(&["a", "b", "c"], 0);
    assert!(!failed(&out), "{out:?}");
    assert_eq!(d.item("c")["state"], "done");
    assert_eq!(d.item("b")["failed"], 1);
    assert!(!d.begins(now()));
    let (out, ev) = d.run(&[], HOUR);
    assert!(!failed(&out));
    assert_eq!(count(&ev, "queue.aside"), 1);
    assert_eq!(ev.last().unwrap()["kind"], "run.done");
}

#[test]
fn what_a_program_puts_back_is_not_a_failure() {
    let back = r#"  for j in jobs.ready { defer jobs j for 1h "not yet" }"#;
    let mut d = Desk::new("back", "", back, &[]);
    d.run(&["a"], 0);
    for n in 1..6 {
        assert!(d.begins(now() + n * 2 * HOUR), "after {n}");
        assert!(!failed(&d.run(&[], n * 2 * HOUR).0));
        assert_eq!(d.item("a")["failed"], 0);
        assert!(!d.item("a")["aside"].is_object());
    }
    assert_eq!(d.item("a")["attempts"], 6);
}

#[test]
fn a_run_that_never_closes_its_item_does_not_begin_itself_for_ever() {
    let mut d = Desk::new("idle", "", "  for j in jobs.ready { say \"{j.id}\" }", &[]);
    d.run(&["a"], 0);
    d.run(&[], 0);
    assert!(d.begins(now()));
    d.run(&[], 0);
    assert!(!d.begins(now()));
}

#[test]
fn what_the_failed_runs_did_does_not_end_their_hold() {
    // Put back by the run that then fails: not work that run never saw.
    let body = "  for j in jobs.ready { add jobs j }\n  call work(id: \"x\") -> out: Text";
    let mut d = Desk::new("hold", "", body, &["x"]);
    let (out, ev) = d.run(&["a"], 0);
    assert!(failed(&out));
    let id = ev[0]["data"]["id"].as_str().unwrap().to_string();
    let at =
        |runs: &[String]| leash::keep::ready_changed(&d.board(), "jobs", now(), runs, &|_| true);
    assert!(at(&[]) > 0);
    assert_eq!(at(&[id]), 0);
}

#[test]
fn a_queue_says_its_limits_once_each_in_any_order() {
    let ok = |q: &str| Program::parse(&source(q, ONE)).map(|p| p.file.queues[0].clone());
    let q = ok(" at most 5 attempts at most 2 taken").unwrap();
    assert_eq!((q.tries, q.wip), (Some(5), Some(2)));
    for bad in [
        " at most 0 attempts",
        " at most 2 attempts at most 3 attempts",
        " at most 2 tries",
    ] {
        assert!(ok(bad).is_err(), "{bad}");
    }
    // A program looks one up without taking it, and counts them.
    let read =
        "  let s = jobs.status(\"a\")\n  let w = jobs.figures()\n  say \"{s.aside} {w.aside}\"";
    ok(" at most 5 attempts").unwrap();
    Program::parse(&source("", read)).unwrap_or_else(|e| panic!("{}", e.join("\n")));
}
