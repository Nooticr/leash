//! Work items: what an item says besides its value (priority, due, who has
//! it, stage, next, evidence), handing over with terms (accepted when taken,
//! escalated once when not, refused back), helpers, how many are held at
//! once, the figures of the work, approvers that are away, and what a signal
//! says of itself. Played on a real board file, with real journals, as the
//! command line and the server do.

use leash::board::FileBoard;
use leash::host::{open_spec, Call, Host, ToolSpec, Turn, TurnRequest};
use leash::keep::Op;
use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Command;

const PROGRAM: &str = r#"
use roles { owner }

agent ops { provider: http  url: "http://agent.invalid" }
agent pricer { provider: http  url: "http://agent.invalid" }
agent care { provider: http  url: "http://agent.invalid" }

type Fix { store: Text, problem: Text }

queue fixes: Fix by store owned by ops helped by care at most 2 taken
queue pricing: Fix by store owned by pricer

workflow intake(scan: List<Fix> = [], level: Text = "normal") -> Text {
  agent: ops
  for f in scan {
    if f.problem == "urgent" {
      add fixes f "found" priority urgent
    } else {
      if f.problem == "late" {
        add fixes f "found" due "2026-01-01" next "call the store"
      } else {
        add fixes f "found" priority low due in 2d assign ops stage "seen" next "repair it"
      }
    }
  }
  return "{scan.len}"
}

workflow desk() -> Text {
  agent: ops
  let took = for f in fixes.ready {
    if f.problem == "price" {
      hand fixes f to pricing within 1d done within 3d else notify owner "pricing did not take {f.store}"
    } else {
      close fixes f done evidence "repaired {f.store}"
    }
    yield "{f.store}:{f.priority}:{f.overdue}"
  }
  return took.join(",")
}

workflow price() -> Text {
  agent: pricer
  let seen = for p in pricing.ready {
    if p.store == "outlet" {
      refuse pricing p "the outlet sets its own prices"
    } else {
      close pricing p done evidence "price list sent"
    }
    yield p.store
  }
  return seen.join(",")
}

workflow helper(f: Fix) -> Text {
  agent: care
  mark fixes f comment "the customer called again" evidence "call log 12"
  let s = fixes.status(f.store)
  return "{s.state}:{s.priority}:{s.responsible}"
}

workflow look(store: Text) -> Text {
  agent: care
  let s = pricing.status(store)
  return "{s.state}:{s.handed_by}:{s.accepted}:{s.escalated}:{s.refused}"
}

workflow count() -> Text {
  agent: ops
  let w = fixes.figures()
  if w.ready != w.ready_urgent + w.ready_high + w.ready_normal + w.ready_low { fail "{w}" }
  return "{w.open}/{w.done}/{w.reopened}/{w.overdue}"
}
"#;

#[derive(Clone, Default)]
struct Quiet;

impl Host for Quiet {
    fn turn(&mut self, _: &TurnRequest) -> Result<Turn, String> {
        Err("no model in this test".into())
    }
    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        open_spec(full)
    }
    fn tool(&mut self, full: &str, _: &Value) -> Result<Value, String> {
        Err(format!("no tool {full}"))
    }
    fn judge(&mut self, _: &leash::ast::AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        None
    }
    fn handler(&mut self, _: &Call) -> Result<(), String> {
        Ok(())
    }
}

struct Desk {
    dir: PathBuf,
    program: Program,
    n: std::cell::Cell<usize>,
}

impl Desk {
    fn new(name: &str) -> Desk {
        let dir = std::env::temp_dir().join(format!("leash-work-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Desk {
            dir,
            program: parse(PROGRAM),
            n: Default::default(),
        }
    }
    fn board(&self) -> FileBoard {
        FileBoard(self.dir.join("board.json"))
    }
    fn journal(&self) -> String {
        self.n.set(self.n.get() + 1);
        self.dir
            .join(format!("run{}.jsonl", self.n.get()))
            .to_string_lossy()
            .to_string()
    }
    fn go_in(&self, journal: &str, workflow: &str, inputs: Value) -> String {
        let out = Engine::new(&self.program, Quiet)
            .journal(journal)
            .board(self.board())
            .run(Some(workflow), &inputs, &json!({}), "owner")
            .unwrap()
            .outcome;
        match out {
            Outcome::Done(v) => v
                .as_str()
                .map(String::from)
                .unwrap_or_else(|| v.to_string()),
            other => panic!("{workflow}: {other:?}"),
        }
    }
    fn go(&self, workflow: &str, inputs: Value) -> String {
        self.go_in(&self.journal(), workflow, inputs)
    }
    fn items(&self, queue: &str) -> Vec<Value> {
        leash::board::kept(
            &self.board(),
            "",
            &Op::Items {
                queue: queue.into(),
            },
            0,
        )
        .unwrap()
        .as_array()
        .cloned()
        .unwrap_or_default()
    }
    fn item(&self, queue: &str, id: &str) -> Value {
        self.items(queue)
            .into_iter()
            .find(|i| i["id"] == id)
            .unwrap_or_else(|| panic!("no item {id} in {queue}"))
    }
}

fn parse(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("{}", e.join("\n")))
}

fn refused(src: &str, why: &str) {
    match Program::parse(src) {
        Ok(_) => panic!("accepted, but should be refused for: {why}\n{src}"),
        Err(e) => assert!(
            e.iter().any(|m| m.contains(why)),
            "{}\nwanted: {why}",
            e.join("\n")
        ),
    }
}

fn fix(store: &str, problem: &str) -> Value {
    json!({"store": store, "problem": problem})
}

fn kinds(journal: &str) -> Vec<Value> {
    std::fs::read_to_string(journal)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .collect()
}

fn history(item: &Value) -> Vec<String> {
    item["history"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["event"].as_str().unwrap_or("").to_string())
        .collect()
}

fn in_language(src: &str) -> Vec<(String, Vec<String>)> {
    parse(src)
        .test()
        .into_iter()
        .map(|r| (r.name.clone(), r.failures.clone()))
        .collect()
}

// ----------------------------------------------------- what an item says

#[test]
fn an_item_says_its_priority_due_date_next_step_and_evidence() {
    let d = Desk::new("lifecycle");
    d.go("intake", json!({"scan": [fix("a", "x")]}));
    let a = d.item("fixes", "a");
    assert_eq!(a["priority"], "low");
    assert!(a["due"].as_u64().unwrap() > a["created"].as_u64().unwrap() + 47 * 3_600_000);
    assert_eq!(a["assignee"], "ops");
    assert_eq!(a["stage"], "seen");
    assert_eq!(a["next"], "repair it");
    let j = d.journal();
    assert_eq!(d.go_in(&j, "desk", json!({})), "a:low:false");
    let a = d.item("fixes", "a");
    assert_eq!(a["state"], "done");
    assert_eq!(a["evidence"], json!(["repaired a"]));
    // The evidence is on the journal's line, read back when played again.
    let closed = kinds(&j)
        .into_iter()
        .find(|e| e["kind"] == "queue.closed")
        .unwrap();
    assert_eq!(closed["data"]["work"]["evidence"], "repaired a");
    let before = std::fs::read(d.dir.join("board.json")).unwrap();
    assert_eq!(d.go_in(&j, "desk", json!({})), "a:low:false");
    assert_eq!(std::fs::read(d.dir.join("board.json")).unwrap(), before);
}

#[test]
fn ready_work_comes_urgent_first_then_due_first_then_oldest_and_two_at_a_time() {
    let d = Desk::new("order");
    // Put in this order: low, overdue, urgent, normal.
    d.go(
        "intake",
        json!({"scan": [fix("low", "x"), fix("late", "late"), fix("hot", "urgent")]}),
    );
    assert!(d.item("fixes", "late")["due"].as_u64().unwrap() > 0);
    // `at most 2 taken`: the urgent one, then the one past its date.
    assert_eq!(d.go("desk", json!({})), "hot:urgent:false,late:normal:true");
    assert_eq!(d.item("fixes", "low")["state"], "ready");
    assert_eq!(d.go("desk", json!({})), "low:low:false");
}

#[test]
fn a_queue_holds_no_more_than_its_limit_across_runs() {
    let d = Desk::new("wip");
    d.go(
        "intake",
        json!({"scan": [fix("a", "x"), fix("b", "x"), fix("c", "x")]}),
    );
    let take = |run: &str| {
        leash::board::kept(
            &d.board(),
            "",
            &Op::Take {
                queue: "fixes".into(),
                ids: ["a", "b", "c"]
                    .iter()
                    .map(|s| (s.to_string(), Value::Null))
                    .collect(),
                limit: Some(1),
                wip: Some(2),
                run: run.into(),
                by: "desk".into(),
                owner: "ops".into(),
                own: vec![],
            },
            1,
        )
        .unwrap()
        .as_array()
        .unwrap()
        .len()
    };
    assert_eq!(take("one"), 1);
    assert_eq!(take("two"), 1);
    // Two are held by runs not over: the third waits.
    assert_eq!(take("three"), 0);
}

// ----------------------------------------------------------- handing over

#[test]
fn a_handoff_is_accepted_when_the_receiver_takes_it() {
    let d = Desk::new("hand");
    d.go("intake", json!({"scan": [fix("north", "price")]}));
    d.go("desk", json!({}));
    let src = d.item("fixes", "north");
    assert_eq!(src["state"], "done");
    assert_eq!(src["stage"], "handed to pricing");
    let p = d.item("pricing", "north");
    assert_eq!(p["state"], "ready");
    assert_eq!(p["handoff"]["from"], "fixes");
    assert_eq!(p["handoff"]["by"], "desk");
    assert!(p["handoff"]["accept_by"].as_u64().unwrap() > p["handoff"]["at"].as_u64().unwrap());
    assert!(p["handoff"]["accepted_at"].is_null());
    // The sender reads where it stands.
    assert_eq!(
        d.go("look", json!({"store": "north"})),
        "ready:desk:false:false:false"
    );
    d.go("price", json!({}));
    let p = d.item("pricing", "north");
    assert!(p["handoff"]["accepted_at"].as_u64().is_some());
    assert_eq!(
        history(&p),
        ["handed in", "taken", "accepted", "evidence", "done"]
    );
    assert_eq!(
        d.go("look", json!({"store": "north"})),
        "done:desk:true:false:false"
    );
}

#[test]
fn a_handoff_not_taken_in_time_escalates_once_and_becomes_urgent() {
    let d = Desk::new("escalate");
    d.go("intake", json!({"scan": [fix("north", "price")]}));
    d.go("desk", json!({}));
    let at = d.item("pricing", "north")["handoff"]["at"]
        .as_u64()
        .unwrap();
    // Before its day is out, nothing.
    assert!(leash::keep::escalate_now(&d.board(), at + 3_600_000)
        .unwrap()
        .is_empty());
    let got = leash::keep::escalate_now(&d.board(), at + 25 * 3_600_000).unwrap();
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0]["notify"], "owner");
    assert!(
        leash::keep::escalation_line(&got[0]).contains("pricing did not take north"),
        "{got:?}"
    );
    // Once.
    assert!(leash::keep::escalate_now(&d.board(), at + 26 * 3_600_000)
        .unwrap()
        .is_empty());
    let p = d.item("pricing", "north");
    assert_eq!(p["priority"], "urgent");
    assert_eq!(history(&p), ["handed in", "escalated"]);
    assert_eq!(
        d.go("look", json!({"store": "north"})),
        "ready:desk:false:true:false"
    );
    // Past its finish date, unfinished: once more, for that.
    let got = leash::keep::escalate_now(&d.board(), at + 80 * 3_600_000).unwrap();
    assert_eq!(got.len(), 1, "{got:?}");
}

#[test]
fn a_refused_handoff_goes_back_reopened() {
    let d = Desk::new("refuse");
    d.go("intake", json!({"scan": [fix("outlet", "price")]}));
    d.go("desk", json!({}));
    let j = d.journal();
    assert_eq!(d.go_in(&j, "price", json!({})), "outlet");
    let p = d.item("pricing", "outlet");
    assert_eq!(p["state"], "blocked");
    assert_eq!(
        p["handoff"]["refused"]["reason"],
        "the outlet sets its own prices"
    );
    let back = d.item("fixes", "outlet");
    assert_eq!(back["state"], "ready");
    assert_eq!(back["reopened"], 1);
    assert_eq!(back["stage"], "refused by pricing");
    assert!(kinds(&j).iter().any(|e| e["kind"] == "queue.refused"));
    assert_eq!(
        d.go("look", json!({"store": "outlet"})),
        "blocked:desk:true:false:true"
    );
    // The figures count it.
    assert_eq!(d.go("count", json!({})), "1/0/1/0");
}

// ----------------------------------------------------------------- helpers

#[test]
fn a_helper_adds_evidence_and_comments_and_reads_where_it_stands() {
    let d = Desk::new("helper");
    d.go("intake", json!({"scan": [fix("a", "x")]}));
    let j = d.journal();
    assert_eq!(
        d.go_in(&j, "helper", json!({"f": fix("a", "x")})),
        "ready:low:ops"
    );
    let a = d.item("fixes", "a");
    assert_eq!(a["evidence"], json!(["call log 12"]));
    assert!(
        history(&a).contains(&"comment".to_string()),
        "{:?}",
        history(&a)
    );
    assert!(kinds(&j).iter().any(|e| e["kind"] == "queue.marked"));
}

#[test]
fn the_compiler_holds_work_items_to_their_rules() {
    let head = "use roles { owner }\nagent a { provider: http url: \"http://agent.invalid\" }\nagent b { provider: http url: \"http://agent.invalid\" }\nagent c { provider: http url: \"http://agent.invalid\" }\ntype R { id: Text }\ntype S { id: Text, n: Int }\nqueue q: R by id owned by a helped by b\nqueue r: R by id owned by c\nqueue s: S by id\n";
    let wf = |agent: &str, step: &str| {
        format!("{head}workflow w(x: R = R {{ id: \"1\" }}) -> Text {{\n agent: {agent}\n {step}\n return \"x\"\n}}\n")
    };
    // A helper adds evidence and comments; it may not take, close, or steer.
    refused(
        &wf("b", "close q x done"),
        "`close q` closes the items of `q`, which `a` owns",
    );
    refused(&wf("b", "for y in q.ready { say y.id }"), "which `a` owns");
    refused(
        &wf("b", "mark q x priority urgent"),
        "says what is to be done with the items of `q`",
    );
    refused(
        &wf("c", "mark q x comment \"hi\""),
        "its owner and its helpers",
    );
    parse(&wf("b", "mark q x comment \"hi\" evidence \"photo 3\""));
    parse(&wf(
        "a",
        "mark q x priority urgent due in 1d stage \"waiting\" next \"call\"",
    ));
    // Words a priority is.
    refused(&wf("a", "add q x priority soon"), "`soon`");
    // A refusal says why; it is the receiver's.
    refused(&wf("c", "refuse r x"), "an item refused says why");
    refused(
        &wf("a", "refuse r x \"no\""),
        "`refuse r` refuses the items of `r`",
    );
    parse(&wf("c", "refuse r x \"not ours\""));
    // A hand goes to another queue of the same type, from the owner.
    refused(&wf("a", "hand q x to s"), "a handoff carries the same work");
    refused(&wf("a", "hand q x to q"), "another queue than its own");
    refused(&wf("a", "hand q x to nowhere"), "nowhere");
    refused(
        &wf("a", "hand q x to r within 1d else notify nobody \"x\""),
        "nobody",
    );
    refused(
        &wf("a", "hand q x to r else notify owner \"x\""),
        "`else notify` is for a time that passes",
    );
    refused(
        &wf("b", "hand q x to r"),
        "`hand q ... to r` closes, as handed, the items of `q`",
    );
    parse(&wf(
        "a",
        "hand q x to r within 1d done within 3d else notify owner \"late {x.id}\"",
    ));
    // Helpers are agents, and not the owner.
    refused(&format!("{head}queue z: R by id owned by a helped by a\nworkflow w() -> Text {{ agent: a\n return \"x\" }}"), "does not also help with it");
    refused(&format!("{head}queue z: R by id owned by a helped by nobody\nworkflow w() -> Text {{ agent: a\n return \"x\" }}"), "no agent of that name");
    // The engine's names are its own where queues exist.
    refused(
        &format!(
            "{head}type Priority {{ x: Int }}\nworkflow w() -> Text {{ agent: a\n return \"x\" }}"
        ),
        "is the language's own",
    );
    // Figures are numbers.
    refused(
        &wf("a", "let f = q.figures()\n say f.nope"),
        "has no field `nope`",
    );
    parse(&wf(
        "a",
        "let f = q.figures()\n say \"{f.open} {f.take_minutes}\"",
    ));
}

#[test]
fn evidence_may_have_a_type_of_its_own() {
    let src = "use roles { owner }\nagent a { provider: http url: \"http://agent.invalid\" }\ntype R { id: Text }\ntype Photo { url: Text }\nqueue q: R by id owned by a evidence Photo\nworkflow w(x: R = R { id: \"1\" }) -> Text {\n agent: a\n STEP\n return \"x\"\n}\n";
    parse(&src.replace(
        "STEP",
        "close q x done evidence Photo { url: \"https://x.invalid/1\" }",
    ));
    refused(
        &src.replace("STEP", "close q x done evidence \"a text\""),
        "where a Photo is expected",
    );
}

// ------------------------------------------------------------- the figures

#[test]
fn the_figures_of_the_work_per_queue_and_owner() {
    let d = Desk::new("figures");
    d.go(
        "intake",
        json!({"scan": [fix("late", "late"), fix("p", "price")]}),
    );
    assert_eq!(d.go("count", json!({})), "2/0/0/1");
    d.go("desk", json!({}));
    let f = leash::keep_admin::figures(&d.program.file, &d.board(), Some(&d.dir)).unwrap();
    assert_eq!(f["queues"]["fixes"]["done"], 2, "{f}");
    assert_eq!(f["queues"]["pricing"]["handed_in"], 1, "{f}");
    assert_eq!(f["owners"]["pricer"]["open"], 1, "{f}");
    // On the server too.
    let (s, body) = leash::keep_admin::route(
        &d.program.file,
        &d.board(),
        Some(&d.dir),
        "GET",
        &["carried", "figures"],
        "",
        &Value::Null,
    );
    assert_eq!(s, 200, "{body}");
    assert_eq!(body["queues"]["fixes"]["done"], 2, "{body}");
    // A look at the figures is a step, read back when played again.
    let j = d.journal();
    let first = d.go_in(&j, "count", json!({}));
    assert!(kinds(&j).iter().any(|e| e["kind"] == "queue.counted"));
    d.go("intake", json!({"scan": [fix("z", "x")]}));
    assert_eq!(d.go_in(&j, "count", json!({})), first);
}

// ------------------------------------------------------- tests in Leash

#[test]
fn tests_preload_queues_move_the_clock_and_see_escalations_and_refusals() {
    let src = format!(
        "{PROGRAM}\n{}",
        r#"
test "urgent first, two at a time" {
  run desk() as owner
  clock "2026-12-15T10:00:00Z"
  given queue fixes has [
    { store: "a", problem: "x" },
    { store: "b", problem: "y", priority: "urgent" },
    { store: "c", problem: "y", due: "2026-12-14" },
  ]
  expect done
  expect result == "b:urgent:false,c:normal:true"
  expect fixes.filter(x => x.store == "a").first.state == "ready"
}

test "not taken in a day: escalated" {
  run desk() as owner
  clock "2026-12-15T10:00:00Z"
  given queue fixes has [{ store: "n", problem: "price" }]
  later 2d
  expect done
  expect pricing.first.escalated == true
  expect pricing.first.history == ["handed in", "escalated"]
}

test "taken: accepted" {
  run price() as owner
  given queue pricing has [{ store: "n", problem: "price", handoff: { from: "fixes", by: "desk" } }]
  expect done
  expect pricing.first.accepted == true
  expect pricing.first.evidence == ["price list sent"]
}

test "refused: reopened where it came from" {
  run price() as owner
  given queue fixes has [{ store: "outlet", problem: "price", state: "done" }]
  given queue pricing has [{ store: "outlet", problem: "price", handoff: { from: "fixes", by: "desk" } }]
  expect done
  expect pricing.first.refused == true
  expect fixes.first.reopened == 1
  expect fixes.first.state == "ready"
}
"#
    );
    for (name, failures) in in_language(&src) {
        assert!(failures.is_empty(), "{name}: {failures:?}");
    }
    // A preload that names a queue the program does not have is refused.
    refused(&format!("{PROGRAM}\ntest \"x\" {{\n  run desk() as owner\n  given queue nope has []\n  expect done\n}}\n"), "nope");
}

// -------------------------------------------------- approvers that are away

const APPROVALS: &str = r#"
use roles { owner, finance, admin }

agent billing { provider: http  url: "http://agent.invalid" }

api shop {
  url: "http://shop.invalid"
  tool refund(order: Text, cents: Int) -> Text  post "/orders/{order}/refund"  "Refund an order."
  tool note(order: Text, text: Text) -> Text  post "/orders/{order}/notes"  "Note on an order."
}

policy {
  approve tool_call shop.refund by finance, else admin after 4h, timeout 24h
  approve tool_call shop.note by finance, timeout 24h skip "nobody was there to approve the note"
}

workflow settle(order: Text) -> Text {
  agent: billing
  access { run: [owner]  decide: [owner] }
  task pay -> said: Text {
    goal:  "Refund order {order}."
    tools: [refund]
    ensure said.contains(order)
    on fail { notify owner "{order} was not settled" }
  }
  return said
}

workflow annotate(order: Text) -> Text {
  agent: billing
  access { run: [owner]  decide: [owner] }
  task jot -> said: Text {
    goal:  "Note order {order}."
    tools: [note]
    ensure said.contains(order)
    on fail { notify owner "{order} was not noted" }
  }
  return said
}
"#;

#[test]
fn an_unanswered_approval_goes_to_the_backup_after_its_delay_and_not_before() {
    let tests = r#"
test "after four hours, admin answers" {
  run settle(order: "A-1") as owner
  task pay calls refund(order: "A-1", cents: 300) returns "refunded A-1"
  tool refund returns "ok"
  later 5h
  answer pay with approve as admin
  expect done
  expect event ask.escalated in pay
}

test "before, admin may not" {
  run settle(order: "A-1") as owner
  task pay calls refund(order: "A-1", cents: 300) returns "refunded A-1"
  tool refund returns "ok"
  answer pay with approve as admin
  expect done
}

test "unanswered in a day, the note is let go" {
  run annotate(order: "A-2") as owner
  task jot calls note(order: "A-2", text: "called") returns "nothing noted on A-2"
  later 25h
  expect done
  expect event approval.skipped in jot
}
"#;
    let got = in_language(&format!("{APPROVALS}\n{tests}"));
    assert!(got[0].1.is_empty(), "{:?}", got[0]);
    assert!(
        !got[1].1.is_empty(),
        "admin answered before the backup's time: {:?}",
        got[1]
    );
    assert!(got[2].1.is_empty(), "{:?}", got[2]);
}

#[test]
fn the_compiler_holds_backups_and_skips_to_their_rules() {
    refused(
        &APPROVALS.replace("else admin after 4h", "else nobody after 4h"),
        "nobody",
    );
    refused(
        &APPROVALS.replace("else admin after 4h", "else finance after 4h"),
        "the backup is another role",
    );
    refused(
        &APPROVALS.replace("timeout 24h skip", "skip"),
        "once the time has passed",
    );
    // An engine's own call cannot be let go: what follows needs its answer.
    let call = APPROVALS.replace(
        "  task jot -> said: Text {\n    goal:  \"Note order {order}.\"\n    tools: [note]\n    ensure said.contains(order)\n    on fail { notify owner \"{order} was not noted\" }\n  }\n  return said",
        "  call note(order: order, text: \"x\") -> said: Text\n  return said",
    );
    assert_ne!(call, APPROVALS);
    refused(&call, "a `call` step needs what the tool answers");
}

// --------------------------------------------------------- what a signal says

fn leash_in(dir: &Path, args: &[&str]) -> (i32, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(args)
        .current_dir(dir)
        .env_remove("LEASH_TOKEN")
        .output()
        .unwrap();
    (
        out.status.code().unwrap_or(-1),
        format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ),
    )
}

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("leash-work-cli-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn a_run_reads_the_id_moment_and_priority_of_what_began_it_and_a_repeat_is_the_same_event() {
    let d = scratch("received");
    std::fs::write(
        d.join("main.leash"),
        r#"
use roles { owner }
signal site_down: Text priority urgent
workflow page(what: Text) -> Text {
  on signal site_down as owner
  let r = received.first
  say "{r?.id ?? ""} {r?.priority ?? ""} {r?.at ?? ""}"
  return what
}

test "what began it" {
  run page(what: "x") as owner
  expect done
  expect result == "x"
}
"#,
    )
    .unwrap();
    let (code, said) = leash_in(&d, &["test", "."]);
    assert_eq!(code, 0, "{said}");
    let (code, said) = leash_in(
        &d,
        &[
            "emit",
            ".",
            "site_down",
            "--as",
            "owner",
            "--value",
            "\"api\"",
            "--id",
            "s-1",
            "--runs",
            "runs",
        ],
    );
    assert_eq!(code, 0, "{said}");
    // The run is begun on its own: wait for its journal to end.
    let journal = d.join(
        said.split("began page as owner: ")
            .nth(1)
            .expect("began")
            .trim(),
    );
    let mut lines = vec![];
    for _ in 0..200 {
        if journal.exists() {
            lines = kinds(journal.to_str().unwrap());
            if lines.iter().any(|e| e["kind"] == "run.done") {
                break;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let signals = &lines[0]["data"]["origin"]["signals"];
    assert_eq!(signals[0]["id"], "s-1", "{}", lines[0]);
    assert!(signals[0]["at"].as_u64().is_some(), "{}", lines[0]);
    let said_line = lines.iter().find(|e| e["kind"] == "said").expect("said");
    assert!(
        said_line["data"]["text"]
            .as_str()
            .unwrap()
            .starts_with("s-1 urgent 20"),
        "{said_line}"
    );
    // Delivered again: the same event, with the moment it first came.
    let (code, said) = leash_in(
        &d,
        &[
            "emit",
            ".",
            "site_down",
            "--as",
            "owner",
            "--value",
            "\"api\"",
            "--id",
            "s-1",
            "--runs",
            "runs",
        ],
    );
    assert_eq!(code, 0, "{said}");
    assert!(said.contains("already received at"), "{said}");
    assert!(said.contains("the same event"), "{said}");
    assert!(said.contains("page began with it already"), "{said}");
}

#[test]
fn the_command_line_shows_the_work_and_its_figures() {
    let d = scratch("carried");
    std::fs::write(d.join("main.leash"), PROGRAM).unwrap();
    let scan = serde_json::to_string(&json!([fix("north", "price"), fix("late", "late")])).unwrap();
    let (code, said) = leash_in(
        &d,
        &[
            "run",
            ".",
            "intake",
            &format!("scan={scan}"),
            "--journal",
            "runs/r1.jsonl",
        ],
    );
    assert_eq!(code, 0, "{said}");
    let (code, said) = leash_in(&d, &["carried", ".", "fixes", "--runs", "runs"]);
    assert_eq!(code, 0, "{said}");
    assert!(said.contains("helped by care"), "{said}");
    assert!(said.contains("OVERDUE"), "{said}");
    assert!(said.contains("next: repair it"), "{said}");
    let (code, said) = leash_in(&d, &["carried", ".", "--runs", "runs", "--figures"]);
    assert_eq!(code, 0, "{said}");
    assert!(!said.contains("not a flag"), "{said}");
    assert!(
        said.contains("fixes") && said.contains("open 2") && said.contains("overdue 1"),
        "{said}"
    );
    assert!(said.contains("approvals:"), "{said}");
}
