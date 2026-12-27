//! What several workflows, and several employees, share: notes declared once
//! at the top of a file and read by every workflow that uses them; a queue
//! with an owner, whose items only the owner's workflows take or close, and
//! whose items anyone can look up without taking them. Played on a real board
//! file, with real journals, as the command line and the server do.

use leash::board::FileBoard;
use leash::host::{open_spec, Call, Host, ToolSpec, Turn, TurnRequest};
use leash::keep::Op;
use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::sync::{Arc, Barrier};

const PROGRAM: &str = r#"
use roles { owner }

agent reputation { provider: http  url: "http://agent.invalid" }
agent community { provider: http  url: "http://agent.invalid" }

api shop {
  url: "http://shop.invalid"
  tool pause() -> Text  get "/pause"  "Waits."
}

type Review { id: Text, stars: Int }

queue reviews: Review by id owned by reputation

notes rep {
  last_run: Text = "never"
  handled:  List<Text> = []
  week_low: Int = 0
}

workflow on_review(batch: List<Review> = []) -> Text {
  agent: reputation
  for r in batch {
    add reviews r "received"
  }
  note rep.week_low += batch.filter(r => r.stars <= 2).len
  return "{rep.week_low}"
}

workflow triage() -> Text {
  agent: reputation
  let before = rep.last_run
  for r in reviews.ready {
    note rep.handled += r.id
    close reviews r done "answered"
  }
  note rep.last_run = today
  return "{before}/{rep.handled.len}/{rep.last_run == today}"
}

workflow weekly() -> Text {
  agent: reputation
  let low = rep.week_low
  note rep.week_low = 0
  return "{low}"
}

workflow slow_weekly() -> Text {
  agent: reputation
  call pause() -> waited: Text
  note rep.week_low = 100
  return "{rep.week_low}"
}

workflow slow_add() -> Text {
  agent: community
  call pause() -> waited: Text
  note rep.week_low += 10
  return "{rep.week_low}"
}

workflow sweep(found: List<Review> = []) -> Text {
  agent: community
  let said = for r in found {
    let s = reviews.status(r.id)
    if s.state == "none" {
      add reviews r "found under a video"
    }
    yield "{r.id}:{s.state}:{s.by}:{s.owner}"
  }
  return said.join(",")
}

workflow plain() -> Text {
  agent: community
  return "nothing shared"
}
"#;

#[derive(Clone, Default)]
struct Shop {
    barrier: Option<Arc<Barrier>>,
}

impl Host for Shop {
    fn turn(&mut self, _: &TurnRequest) -> Result<Turn, String> {
        Err("no model in this test".into())
    }
    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        open_spec(full)
    }
    fn tool(&mut self, full: &str, _: &Value) -> Result<Value, String> {
        match full {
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

struct Office {
    dir: std::path::PathBuf,
    program: Program,
    n: std::sync::atomic::AtomicUsize,
}

impl Office {
    fn new(name: &str) -> Office {
        let dir = std::env::temp_dir().join(format!("leash-shared-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Office {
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
    fn go(&self, host: &Shop, journal: &str, workflow: &str, inputs: Value) -> Outcome {
        Engine::new(&self.program, host.clone())
            .journal(journal)
            .board(self.board())
            .run(Some(workflow), &inputs, &json!({}), "owner")
            .unwrap()
            .outcome
    }
    fn rep(&self) -> Value {
        leash::board::kept(
            &self.board(),
            "",
            &Op::Notes {
                workflow: "rep".into(),
            },
            0,
        )
        .unwrap()
    }
    fn item(&self, id: &str) -> Value {
        leash::board::kept(
            &self.board(),
            "",
            &Op::Items {
                queue: "reviews".into(),
            },
            0,
        )
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["id"] == id)
        .cloned()
        .unwrap_or_else(|| panic!("no item {id}"))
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

fn review(id: &str, stars: i64) -> Value {
    json!({"id": id, "stars": stars})
}

fn first_line(journal: &str) -> Value {
    serde_json::from_str(
        std::fs::read_to_string(journal)
            .unwrap()
            .lines()
            .next()
            .unwrap(),
    )
    .unwrap()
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

// ------------------------------------------------------------ shared notes

#[test]
fn what_one_workflow_writes_another_reads() {
    let o = Office::new("shared");
    let shop = Shop::default();
    let batch = json!({"batch": [review("a", 1), review("b", 5), review("c", 2)]});
    assert_eq!(done(o.go(&shop, &o.journal(), "on_review", batch)), "2");
    // Kept under the set's name, with a version, as a workflow's notes are.
    assert_eq!(o.rep()["week_low"]["value"], 2);
    assert_eq!(o.rep()["week_low"]["version"], 1);

    // Another workflow reads it as it begins, and says so on its first line.
    let j = o.journal();
    let out = done(o.go(&shop, &j, "triage", json!({})));
    assert_eq!(out, "never/3/true");
    let started = first_line(&j);
    assert_eq!(
        started["data"]["shared"]["rep"]["week_low"],
        json!({"value": 2, "version": 1})
    );
    assert_eq!(started["data"]["shared"]["rep"]["last_run"]["version"], 0);
    // Each write is a line of its own, with the note's full name.
    let text = std::fs::read_to_string(&j).unwrap();
    let written: Vec<Value> = text
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .filter(|e| e["kind"] == "note.written")
        .collect();
    assert!(written
        .iter()
        .any(|e| e["data"]["note"] == "rep.last_run" && e["data"]["shared"] == "rep"));

    // A third, on its own schedule, reads both and starts the week again.
    assert_eq!(done(o.go(&shop, &o.journal(), "weekly", json!({}))), "2");
    assert_eq!(o.rep()["week_low"]["value"], 0);
    assert_eq!(o.rep()["week_low"]["version"], 2);
    // A workflow that uses none reads none.
    let j = o.journal();
    done(o.go(&shop, &j, "plain", json!({})));
    assert!(first_line(&j)["data"].get("shared").is_none());
}

#[test]
fn a_run_played_again_reads_what_it_read_and_writes_nothing() {
    let o = Office::new("shared_replay");
    let shop = Shop::default();
    done(o.go(
        &shop,
        &o.journal(),
        "on_review",
        json!({"batch": [review("a", 1)]}),
    ));
    let j = o.journal();
    let first = done(o.go(&shop, &j, "weekly", json!({})));
    done(o.go(
        &shop,
        &o.journal(),
        "on_review",
        json!({"batch": [review("b", 1), review("c", 1)]}),
    ));
    let before = std::fs::read(o.dir.join("board.json")).unwrap();
    // Played again from its journal: what it read then, and the store is
    // left as it is.
    assert_eq!(done(o.go(&shop, &j, "weekly", json!({}))), first);
    assert_eq!(std::fs::read(o.dir.join("board.json")).unwrap(), before);
    let a = o.program.audit(&j).unwrap();
    assert!(
        a.problems.is_empty() && a.remaining.is_empty(),
        "{:?}",
        a.problems
    );
}

/// Two runs side by side, the first held at its pause until the second is
/// over.
fn side_by_side(o: &Office, first: &str, second: &str) -> (Outcome, Outcome) {
    let barrier = Arc::new(Barrier::new(2));
    let slow = Shop {
        barrier: Some(barrier.clone()),
    };
    let (j1, j2) = (o.journal(), o.journal());
    std::thread::scope(|s| {
        let h = s.spawn(|| o.go(&slow, &j1, first, json!({})));
        barrier.wait();
        let out2 = o.go(&Shop::default(), &j2, second, json!({}));
        barrier.wait();
        (h.join().unwrap(), out2)
    })
}

#[test]
fn two_workflows_that_write_the_same_shared_note_are_told_of_each_other() {
    let o = Office::new("shared_conflict");
    // `slow_weekly` read version 0 and waits; `weekly` writes meanwhile.
    let (a, b) = side_by_side(&o, "slow_weekly", "weekly");
    assert_eq!(done(b), "0");
    match a {
        Outcome::Failed(m) => assert!(
            m.contains("another run wrote `week_low`") && m.contains("version 1"),
            "{m}"
        ),
        other => panic!("{other:?}"),
    }
    assert_eq!(o.rep()["week_low"]["version"], 1);
    // Additions, from two employees' workflows side by side, all count.
    let (a, b) = side_by_side(&o, "slow_add", "on_review");
    assert_eq!(done(b), "0");
    assert_eq!(done(a), "10");
    assert_eq!(o.rep()["week_low"]["value"], 10);
}

#[test]
fn a_person_reads_and_edits_shared_notes_as_a_workflows_own() {
    let o = Office::new("shared_admin");
    done(o.go(
        &Shop::default(),
        &o.journal(),
        "on_review",
        json!({"batch": [review("a", 1)]}),
    ));
    let (f, b) = (&o.program.file, o.board());
    let n = leash::keep_admin::notes(f, &b, Some("rep")).unwrap();
    assert_eq!(n["rep"]["week_low"]["value"], 1);
    assert_eq!(n["rep"]["handled"]["kept"], false);
    leash::keep_admin::note_set(f, &b, "rep", "week_low", &json!(9)).unwrap();
    assert!(leash::keep_admin::note_set(f, &b, "rep", "week_low", &json!("x")).is_err());
    assert!(leash::keep_admin::note_set(f, &b, "rep", "nope", &json!(1)).is_err());
    assert_eq!(
        done(o.go(&Shop::default(), &o.journal(), "weekly", json!({}))),
        "9"
    );
    let (s, body) =
        leash::keep_admin::route(f, &b, None, "GET", &["notes", "rep"], "", &Value::Null);
    assert_eq!(s, 200);
    assert_eq!(body["notes"]["rep"]["week_low"]["value"], 0);
    let (s, _) =
        leash::keep_admin::route(f, &b, None, "DELETE", &["notes", "rep"], "", &Value::Null);
    assert_eq!(s, 200);
    assert!(o.rep().as_object().unwrap().is_empty());
}

#[test]
fn tests_in_the_language_give_and_expect_shared_notes() {
    let src = format!(
        "{PROGRAM}\ntest \"the week\" {{\n  run weekly() as owner\n  given rep.week_low = 4\n  expect result == \"4\"\n  expect rep.week_low == 0\n  expect rep.last_run == \"never\"\n}}\n"
    );
    let p = Program::parse(&src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let reports = p.test();
    assert_eq!(reports.len(), 1);
    assert!(reports[0].failures.is_empty(), "{:?}", reports[0].failures);
}

#[test]
fn the_compiler_holds_shared_notes_to_what_they_declare() {
    let head = "use roles { owner }\nnotes rep { n: Int = 0\n words: List<Text> = [] }\n";
    refused(
        &format!("{head}workflow w() -> Text {{ note rep.m = 1\n return \"x\" }}"),
        "keeps no such note",
    );
    refused(
        &format!("{head}workflow w() -> Text {{ note other.n = 1\n return \"x\" }}"),
        "no shared notes `other`",
    );
    refused(
        &format!("{head}workflow w() -> Text {{ note rep.n = \"s\"\n return \"x\" }}"),
        "what is written to note `n`",
    );
    refused(
        &format!("{head}workflow w() -> Text {{ return rep.m }}"),
        "",
    );
    // Begun by another workflow, it reads them all the same.
    assert!(Program::parse(&format!("{head}workflow w() -> Text {{ return \"{{rep.n}}\" }}\nworkflow v() -> Text {{ run w() -> r\n return r }}")).is_ok());
    refused(
        &format!("{head}notes rep {{ x: Int = 0 }}\nworkflow w() -> Text {{ return \"x\" }}"),
        "declared twice",
    );
    refused(
        &format!("{head}workflow rep() -> Text {{ return \"x\" }}"),
        "choose another",
    );
    refused(
        "use roles { owner }\nnotes rep { n: Int = \"x\" }\nworkflow w() -> Text { return \"x\" }",
        "before it is written",
    );
    // Untrusted text is held as for a workflow's own notes.
    let mail = "use roles { owner }\nnotes rep { seen: Text = \"\"\n kept: Text untrusted = \"\" }\nagent a { provider: http url: \"http://agent.invalid\" }\nworkflow w(mail: Text untrusted = \"\") -> Text {\n agent: a\n on fail { retry 0 then notify owner \"x\" then abort }\n STEP\n return \"x\"\n}\n";
    refused(
        &mail.replace("STEP", "note rep.seen = mail"),
        "`note rep.seen` is written untrusted text",
    );
    Program::parse(&mail.replace("STEP", "note rep.kept = mail"))
        .unwrap_or_else(|e| panic!("{}", e.join("\n")));
}

// ------------------------------------------------- owned queues and status

#[test]
fn only_the_owner_takes_and_closes_anyone_hands_over_and_looks() {
    let head = "use roles { owner }\nagent a { provider: http url: \"http://agent.invalid\" }\nagent b { provider: http url: \"http://agent.invalid\" }\ntype R { id: Text }\nqueue q: R by id owned by a\n";
    let wf = |agent: &str, step: &str| {
        format!("{head}workflow w(r: R = R {{ id: \"1\" }}) -> Text {{\n agent: {agent}\n {step}\n return \"x\"\n}}\n")
    };
    refused(
        &wf("b", "for x in q.ready { say x.id }"),
        "`take q` takes the items of `q`, which `a` owns",
    );
    refused(
        &wf("b", "close q r done"),
        "`close q` closes the items of `q`, which `a` owns",
    );
    refused(
        &format!(
            "{head}workflow w() -> Text {{\n agent: b\n on ready q as owner\n return \"x\"\n}}\n"
        ),
        "`a` owns `q`",
    );
    refused(&format!("{head}queue z: R by id owned by nobody\nworkflow w() -> Text {{ agent: a\n return \"x\" }}"), "no agent of that name");
    refused(
        &format!("{head}workflow w() -> Text {{ agent: a\n let s = q.status(1)\n return \"x\" }}"),
        "",
    );
    for ok in [
        wf("a", "for x in q.ready { close q x done }"),
        wf("b", "add q r"),
        wf("b", "defer q r for 1d \"later\""),
        wf(
            "b",
            "let s = q.status(r.id)\n say \"{s.state} {s.by} {s.owner}\"",
        ),
    ] {
        Program::parse(&ok).unwrap_or_else(|e| panic!("{}\n{ok}", e.join("\n")));
    }
}

#[test]
fn another_employee_sees_where_an_item_stands_and_skips_what_is_not_its_own() {
    let o = Office::new("status");
    let shop = Shop::default();
    done(o.go(
        &shop,
        &o.journal(),
        "on_review",
        json!({"batch": [review("a", 1)]}),
    ));
    // The community manager comes across `a` (handed in) and `n` (new).
    let j = o.journal();
    let out = done(o.go(
        &shop,
        &j,
        "sweep",
        json!({"found": [review("a", 1), review("n", 3)]}),
    ));
    assert_eq!(out, "a:ready:on_review:reputation,n:none::reputation");
    // It handed `n` over: ready, for the owner.
    assert_eq!(o.item("n")["state"], "ready");
    assert_eq!(o.item("n")["by"], "sweep");
    // Each look is on record, with what it answered.
    let looks: Vec<Value> = std::fs::read_to_string(&j)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .filter(|e| e["kind"] == "queue.looked")
        .collect();
    assert_eq!(looks.len(), 2);
    assert_eq!(looks[0]["data"]["status"]["state"], "ready");
    // The owner takes and closes them; the next look says so, and by whom.
    done(o.go(&shop, &o.journal(), "triage", json!({})));
    let out = done(o.go(
        &shop,
        &o.journal(),
        "sweep",
        json!({"found": [review("a", 1)]}),
    ));
    assert_eq!(out, "a:done:triage:reputation");
    // Played again from its journal, the first sweep reads what it read then.
    let before = std::fs::read(o.dir.join("board.json")).unwrap();
    let again = done(o.go(
        &shop,
        &j,
        "sweep",
        json!({"found": [review("a", 1), review("n", 3)]}),
    ));
    assert_eq!(again, "a:ready:on_review:reputation,n:none::reputation");
    assert_eq!(std::fs::read(o.dir.join("board.json")).unwrap(), before);
}

#[test]
fn the_board_shows_who_owns_a_queue() {
    let o = Office::new("owner_view");
    done(o.go(
        &Shop::default(),
        &o.journal(),
        "on_review",
        json!({"batch": [review("a", 1)]}),
    ));
    let (f, b) = (&o.program.file, o.board());
    let c = leash::keep_admin::counts(f, &b).unwrap();
    assert_eq!(c["reviews"]["owner"], "reputation");
    assert_eq!(c["reviews"]["ready"], 1);
    let items = leash::keep_admin::items(f, &b, "reviews", None).unwrap();
    assert_eq!(items[0]["by"], "on_review");
}

#[test]
fn the_organization_view_shows_owners_shared_notes_and_urgent_paths() {
    let d = std::env::temp_dir().join(format!("leash-shared-{}-org", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("rep")).unwrap();
    std::fs::write(d.join("workspace.leash"), "workspace shop {\n  goal: \"reviews answered once\"\n  members: [\"rep\"]\n  outside: [review_received]\n}\n").unwrap();
    let member = format!(
        "{PROGRAM}\nsignal review_received: Review\nworkflow events(batch: List<Review>) -> Text {{\n  agent: reputation\n  on signal review_received as owner gather 2m urgent r when r.stars == 1\n  return \"x\"\n}}\n"
    );
    std::fs::write(d.join("rep").join("main.leash"), member).unwrap();
    let ws =
        leash::workspace::load(&d.to_string_lossy()).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let text = leash::org::text(&ws);
    assert!(
        text.contains("queue:     reviews (Review by id), owned by reputation"),
        "{text}"
    );
    assert!(
        text.contains("notes:     rep (last_run, handled, week_low), shared by"),
        "{text}"
    );
    assert!(
        text.contains("urgent:   review_received when r.stars == 1"),
        "{text}"
    );
    let json = leash::org::json(&ws);
    assert_eq!(json["members"][0]["queues"][0]["owner"], "reputation");
    assert!(leash::org::mermaid(&ws).contains("owned by reputation"));
}

/// A queue declared in one file is taken, closed and looked up in another:
/// the parser knows every file's queues before it reads any.
#[test]
fn a_queue_declared_in_one_file_is_used_in_another() {
    let dir = std::env::temp_dir().join(format!("leash-queue-files-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("workflows")).unwrap();
    std::fs::write(
        dir.join("main.leash"),
        "use roles { owner }\nagent desk { provider: http  url: \"http://agent.invalid\" }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("work.leash"),
        "public type Fix { store: Text, problem: Text }\nqueue fixes: Fix by store owned by desk\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("workflows").join("desk.leash"),
        "public workflow tidy() -> Text {\n  agent: desk\n  add fixes Fix { store: \"a\", problem: \"x\" }\n  let s = fixes.status(\"a\")\n  for f in fixes.ready {\n    close fixes f done \"ok\"\n  }\n  return \"{s.state}\"\n}\n",
    )
    .unwrap();
    let p = Program::load(dir.join("main.leash").to_str().unwrap());
    assert!(p.is_ok(), "{:?}", p.err());
}
