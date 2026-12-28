//! A `public lock` of one member of a workspace, held by the runs of several:
//! over a transport, and in a file beside their folders.

mod support_port;

use leash::board::{Board, FileBoard};
use leash::host::{Call, Host, ToolSpec, Turn, TurnRequest};
use leash::meet::Meet;
use leash::transport::{MemoryTransport, Transport};
use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[path = "support_transport/mod.rs"]
mod support;
use support::*;

const SHOP: &str = r#"
workspace shop {
  goal:    "One run at a time on a customer's account"
  members: ["care", "finance"]
}
"#;

const FINANCE: &str = r#"
use roles { owner }

api bank {
  url: "http://bank.invalid"
  tool enter(place: Text) -> Text  once post "/enter"  "Goes in, works, and comes out."
}

lock till
public lock account(id: Text)
public lock gpu at most 2

workflow bill(id: Text) -> Text {
  hold account(id) {
    hold till {
      call enter(place: id) -> said: Text
    }
  }
  return said
}

workflow asks(id: Text) -> Text {
  hold account(id) {
    ask owner -> ok: Approval { label: "Go on?" }
  }
  return "asked"
}
"#;

const CARE: &str = r#"
use roles { owner }
use finance { account }

api bank {
  url: "http://bank.invalid"
  tool enter(place: Text) -> Text  once post "/enter"  "Goes in, works, and comes out."
}

workflow answer(id: Text) -> Text {
  hold account(id) {
    call enter(place: id) -> said: Text
  }
  return said
}

workflow hurry(id: Text) -> Text {
  let said = hold account(id) within 0s {
    yield "had"
  } else {
    yield "busy"
  }
  return said
}
"#;

/// Counts how many are inside at once.
#[derive(Clone, Default)]
struct Bank {
    inside: Arc<AtomicUsize>,
    most: Arc<AtomicUsize>,
    entered: Arc<AtomicUsize>,
    /// Done while it is inside, the first time.
    then: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl Host for Bank {
    fn turn(&mut self, _: &TurnRequest) -> Result<Turn, String> {
        Err("no agent here".into())
    }
    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        leash::host::open_spec(full)
    }
    fn tool(&mut self, _: &str, _: &Value) -> Result<Value, String> {
        let now = self.inside.fetch_add(1, Ordering::SeqCst) + 1;
        self.most.fetch_max(now, Ordering::SeqCst);
        if let (0, Some(f)) = (self.entered.fetch_add(1, Ordering::SeqCst), &self.then) {
            f();
        }
        std::thread::sleep(Duration::from_millis(15));
        self.inside.fetch_sub(1, Ordering::SeqCst);
        Ok(json!("done"))
    }
    fn judge(&mut self, _: &leash::ast::AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        None
    }
    fn handler(&mut self, _: &Call) -> Result<(), String> {
        Ok(())
    }
}

/// A member, its runs in a folder of its own.
struct Member {
    program: Program,
    runs: PathBuf,
    meet: Meet,
}

impl Member {
    fn go(&self, bank: &Bank, run: &str, workflow: &str, id: &str) -> Outcome {
        Engine::new(&self.program, bank.clone())
            .journal(&s(&self.runs.join(format!("{run}.jsonl"))))
            .board(FileBoard(self.runs.join("board.json")))
            .meet(Some(self.meet.clone()))
            .run(Some(workflow), &json!({"id": id}), &json!({}), "owner")
            .unwrap()
            .outcome
    }
    fn events(&self, run: &str, kind: &str) -> Vec<Value> {
        std::fs::read_to_string(self.runs.join(format!("{run}.jsonl")))
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str::<Value>(l).unwrap())
            .filter(|e| e["kind"] == kind)
            .collect()
    }
    fn held(&self) -> Value {
        let board = FileBoard(self.runs.join("board.json"));
        leash::keep_admin::all_locks(&self.program.file, &board, Some(&self.meet)).unwrap()
    }
}

fn shop(name: &str) -> PathBuf {
    tree(
        name,
        &[
            ("workspace.leash", SHOP),
            ("care/main.leash", CARE),
            ("finance/main.leash", FINANCE),
        ],
    )
}

/// The two members, on machines that share nothing but the wire.
fn apart(name: &str, log: &Arc<MemoryTransport>) -> [Member; 2] {
    let d = shop(name);
    ["care", "finance"].map(|me| {
        let runs = d.join(format!("disk-of-{me}"));
        std::fs::create_dir_all(&runs).unwrap();
        let wire: Arc<dyn Transport> = log.clone();
        Member {
            program: Program::load(&s(&d.join(me))).unwrap(),
            runs,
            meet: Meet::over(wire, "shop", "", me),
        }
    })
}

fn done(o: Outcome) -> Value {
    match o {
        Outcome::Done(v) => v,
        other => panic!("{other:?}"),
    }
}

fn one_at_a_time([care, finance]: &[Member; 2]) {
    let bank = Bank::default();
    std::thread::scope(|sc| {
        for i in 0..5 {
            let bank = &bank;
            sc.spawn(move || done(care.go(bank, &format!("c{i}"), "answer", "A-17")));
            sc.spawn(move || done(finance.go(bank, &format!("f{i}"), "bill", "A-17")));
        }
    });
    assert_eq!(bank.entered.load(Ordering::SeqCst), 10);
    assert_eq!(bank.most.load(Ordering::SeqCst), 1);
    assert_eq!(care.held(), json!([]));
    assert_eq!(finance.held(), json!([]));
}

#[test]
fn members_with_nothing_in_common_but_the_wire_hold_one_lock() {
    one_at_a_time(&apart("wire", &MemoryTransport::new()));
}

#[test]
fn members_of_one_machine_meet_beside_their_folders() {
    let d = shop("beside");
    let members = ["care", "finance"].map(|me| {
        let program = Program::load(&s(&d.join(me))).unwrap();
        let runs = d.join("runs").join(me);
        std::fs::create_dir_all(&runs).unwrap();
        let listed = Some(("shop".to_string(), me.to_string()));
        let meet = Meet::of(&program.file, listed, None, &runs, "").unwrap();
        Member {
            program,
            runs,
            meet: meet.expect("it shares a lock"),
        }
    });
    one_at_a_time(&members);
    assert!(d.join("runs/.locks/default.json").exists());
}

#[test]
fn it_says_whose_run_holds_it_and_lets_a_person_free_it() {
    let [care, finance] = apart("who", &MemoryTransport::new());
    let bank = Bank::default();
    assert!(matches!(
        finance.go(&bank, "f", "asks", "A-17"),
        Outcome::Waiting
    ));
    assert_eq!(done(care.go(&bank, "c", "hurry", "A-17")), "busy");
    // Another key, and another tenant, are other locks.
    assert_eq!(done(care.go(&bank, "c2", "hurry", "B-2")), "had");
    let of_acme = Member {
        meet: Meet::over(MemoryTransport::new(), "shop", "acme", "care"),
        program: Program::load(&s(&care.runs.parent().unwrap().join("care"))).unwrap(),
        runs: care.runs.clone(),
    };
    assert_eq!(done(of_acme.go(&bank, "c3", "hurry", "A-17")), "had");
    // Each member sees it, held by the other's run.
    for m in [&care, &finance] {
        let held = m.held();
        assert_eq!(held[0]["lock"], "finance::account(\"A-17\")");
        let run = held[0]["held"][0]["run"].as_str().unwrap();
        assert!(run.starts_with("finance/"), "{run}");
    }
    let free = |m: &Member, name: &str, key: &[String]| {
        let board = FileBoard(m.runs.join("board.json"));
        leash::keep_admin::free_lock(&m.program.file, &board, Some(&m.meet), name, key)
    };
    let freed = free(&care, "account", &["A-17".into()]).unwrap();
    assert_eq!(freed["released"], 1);
    assert_eq!(done(care.go(&bank, "c4", "hurry", "A-17")), "had");
}

#[test]
fn while_the_wire_is_cut_nobody_enters_and_nothing_done_is_lost() {
    let log = MemoryTransport::new();
    let [care, finance] = apart("cut", &log);
    // Cut while finance is inside: what it did is done, and it goes on.
    let wire = log.clone();
    let bank = Bank {
        then: Some(Arc::new(move || wire.cut(true))),
        ..Default::default()
    };
    assert_eq!(done(finance.go(&bank, "f", "bill", "A-17")), "done");
    let released = finance.events("f", "lock.released");
    let kept = finance.events("f", "lock.kept");
    assert!(released.len() == 2 && kept.len() == 1, "{kept:?}");
    assert_eq!(released[1]["data"]["hold"], kept[0]["data"]["hold"]);
    let said = kept[0]["data"]["unsaid"].as_str().unwrap();
    assert!(said.contains("the wire is cut"), "{said}");
    // Not had, and it says why; after its time it takes the other way.
    assert_eq!(done(care.go(&bank, "c", "hurry", "A-17")), "busy");
    let why = &care.events("c", "lock.timeout")[0]["data"]["by"][0]["unasked"];
    assert!(why.as_str().unwrap().contains("does not answer"), "{why}");
    // One that waits is let in once it answers, and the lock is let go of.
    std::thread::scope(|sc| {
        let waits = sc.spawn(|| done(care.go(&bank, "w", "answer", "B-2")));
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(care.events("w", "lock.waiting").len(), 1);
        log.cut(false);
        assert_eq!(waits.join().unwrap(), "done");
    });
    // Finance's own is held still: nobody took it from a run that may live.
    assert_eq!(done(care.go(&bank, "c2", "hurry", "A-17")), "busy");
}

#[test]
fn a_server_lets_go_of_what_its_runs_are_done_with() {
    let log = MemoryTransport::new();
    let d = shop("settled");
    let wire: Arc<dyn Transport> = log.clone();
    let [_, finance] = apart("settled-before", &log);
    let bank = Bank {
        then: Some(Arc::new({
            let log = log.clone();
            move || log.cut(true)
        })),
        ..Default::default()
    };
    done(finance.go(&bank, "f", "bill", "A-17"));
    // One that is in the middle of it keeps it.
    log.cut(false);
    assert!(matches!(
        finance.go(&bank, "g", "asks", "B-2"),
        Outcome::Waiting
    ));
    assert_eq!(finance.held().as_array().unwrap().len(), 2);
    // Its journal says that a round before was done, which is not this one.
    let journal = finance.runs.join("g.jsonl");
    let text = std::fs::read_to_string(&journal).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    let taken = lines
        .iter()
        .position(|l| l.contains("\"lock.taken\""))
        .unwrap();
    let mut before: Value = serde_json::from_str(lines[taken]).unwrap();
    before["kind"] = json!("lock.released");
    before["data"]["unsaid"] = json!("it did not answer");
    let before = before.to_string();
    let mut lines = lines;
    lines.insert(taken, &before);
    std::fs::write(&journal, lines.join("\n") + "\n").unwrap();
    let url = member(&d, "finance", &finance.runs, &wire, "shop");
    let left = until("the one it is done with is let go of", || {
        let (_, l) = call("GET", &format!("{url}/locks"), None);
        let l = l["locks"].as_array().unwrap().clone();
        (l.len() == 1).then_some(l)
    });
    assert_eq!(left[0]["lock"], "finance::account(\"B-2\")");
}

#[test]
fn a_run_parked_in_one_member_goes_on_when_the_other_lets_go() {
    let log = MemoryTransport::new();
    let d = shop("parked");
    let wire: Arc<dyn Transport> = log.clone();
    let [care, finance] = apart("parked-runs", &log);
    let bank = Bank::default();
    assert!(matches!(
        finance.go(&bank, "f", "asks", "A-17"),
        Outcome::Waiting
    ));
    // Parked at once: another run waits for the place it is played in.
    let journal = s(&care.runs.join("c.jsonl"));
    let parked = Engine::new(&care.program, bank.clone())
        .journal(&journal)
        .board(FileBoard(care.runs.join("board.json")))
        .meet(Some(care.meet.clone()))
        .parked_after(0)
        .run(Some("answer"), &json!({"id": "A-17"}), &json!({}), "owner")
        .unwrap();
    assert!(matches!(parked.outcome, Outcome::Waiting));
    assert_eq!(leash::status(&journal).unwrap()["state"], "waiting");
    // It finds the run at its first look, a second after it began.
    std::env::set_var("LEASH_SWEEP_SECS", "1");
    let _url = member(&d, "care", &care.runs, &wire, "shop");
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(care.events("c", "lock.taken").len(), 0);
    finance
        .meet
        .op(
            &leash::lock::Lop::Free {
                slot: "finance::account(\"A-17\")".into(),
            },
            leash::inbox::now_ms(),
        )
        .unwrap();
    until("it is played again", || {
        (!care.events("c", "lock.taken").is_empty()).then_some(())
    });
}

#[test]
fn a_workspace_in_one_process_shares_them_too() {
    let d = shop("one-process");
    let port = support_port::free_port();
    let ws = leash::workspace::load(&s(&d)).unwrap();
    let runs = s(&d.join("runs"));
    std::env::remove_var("LEASH_TOKEN");
    std::thread::spawn(move || {
        leash::serve::serve_workspace(ws, &runs, &format!("127.0.0.1:{port}"), false).unwrap();
    });
    let url = |m: &str, p: &str| format!("http://127.0.0.1:{port}/members/{m}/{p}");
    until("it answers", || {
        std::net::TcpStream::connect(("127.0.0.1", port)).ok()
    });
    let begin = |m: &str, w: &str| {
        let body = json!({"workflow": w, "inputs": {"id": "A-17"}, "as": "owner"});
        let (code, r) = call("POST", &url(m, "runs"), Some(body));
        assert!(code < 300, "{r}");
        r["id"].as_str().unwrap().to_string()
    };
    let state = |m: &str, id: &str| call("GET", &url(m, &format!("runs/{id}")), None).1;
    let asks = begin("finance", "asks");
    let open = until("finance asks", || {
        let s = state("finance", &asks);
        s["pending"][0]["id"].as_str().map(String::from)
    });
    let hurry = begin("care", "hurry");
    until("care finds it held", || {
        let s = state("care", &hurry);
        (s["state"] == "done").then(|| assert_eq!(s["output"], "busy", "{s}"))
    });
    let answer = json!({"ask": open, "answer": "approve", "as": "owner"});
    let (code, r) = call(
        "POST",
        &url("finance", &format!("runs/{asks}/answers")),
        Some(answer),
    );
    assert!(code < 300, "{r}");
    until("finance is done", || {
        (state("finance", &asks)["state"] == "done").then_some(())
    });
    let again = begin("care", "hurry");
    until("care has it", || {
        let s = state("care", &again);
        (s["state"] == "done").then(|| assert_eq!(s["output"], "had", "{s}"))
    });
}

#[test]
fn it_is_not_played_where_nobody_would_see_it_held() {
    let d = shop("unmet");
    let program = Program::load(&s(&d.join("care"))).unwrap();
    let refused = Engine::new(&program, Bank::default())
        .board(FileBoard(d.join("board.json")))
        .run(Some("answer"), &json!({"id": "A"}), &json!({}), "owner")
        .map(|r| r.outcome)
        .expect_err("refused");
    assert!(
        refused.contains("this program holds `finance::account`, a lock of the workspace"),
        "{refused}"
    );
    let of = |runs: &str, tenant: &str, wire: Option<Arc<dyn Transport>>| {
        let listed = Some(("shop".to_string(), "care".to_string()));
        Meet::of(&program.file, listed, wire, Path::new(runs), tenant)
            .map(|m| m.expect("it shares one").describe())
    };
    let why = of("runs", "", None).unwrap_err();
    assert!(
        why.contains("a lock of the workspace `shop`") && why.contains("`runs/care`"),
        "{why}"
    );
    let file = |p: &str| p.replace('/', std::path::MAIN_SEPARATOR_STR);
    assert_eq!(
        of("runs/care", "", None).unwrap(),
        file("runs/.locks/default.json")
    );
    assert_eq!(
        of("runs/care/tenants/acme", "acme", None).unwrap(),
        file("runs/.locks/acme.json")
    );
    let log: Arc<dyn Transport> = MemoryTransport::new();
    assert_eq!(of("runs", "", Some(log)).unwrap(), "memory://");
    // In memory, with no board given, a run is alone and is told nothing.
    let alone = Engine::new(&program, Bank::default())
        .run(Some("hurry"), &json!({"id": "A"}), &json!({}), "owner")
        .unwrap();
    assert_eq!(done(alone.outcome), "had");
}

/// What `care` is refused for, with `finance` as it is given.
fn refused(care: &str, finance: &str) -> String {
    static N: AtomicUsize = AtomicUsize::new(0);
    let d = tree(
        &format!("refused-{}", N.fetch_add(1, Ordering::SeqCst)),
        &[
            ("workspace.leash", SHOP),
            ("care/main.leash", care),
            ("finance/main.leash", finance),
        ],
    );
    match leash::workspace::load(&s(&d)) {
        Err(e) => e.join("\n"),
        Ok(w) => match w.check() {
            e if e.is_empty() => panic!("taken"),
            e => e.join("\n"),
        },
    }
}

#[test]
fn what_cannot_be_shared_is_refused() {
    let own =
        "use finance { account }\nlock desk\nworkflow w() -> Text {\n  STEP\n  return \"x\"\n}\n";
    let with = |step: &str| refused(&own.replace("STEP", step), FINANCE);
    let e = with("hold account(\"a\"), desk { say \"x\" }");
    assert!(e.contains("`account` is a lock of the workspace and `desk` this program's own, which are not taken at once. Hold the workspace's around the other"), "{e}");
    let e = with("hold desk { hold account(\"a\") { say \"x\" } }");
    assert!(e.contains("every run takes the workspace's first"), "{e}");
    let e = with("hold account { say \"x\" }");
    assert!(e.contains("lock `account` is held by its key (id)"), "{e}");
    let taking = |what: &str| {
        refused(
            &format!("use finance {{ {what} }}\nworkflow w() -> Text {{ return \"x\" }}\n"),
            FINANCE,
        )
    };
    let e = taking("till");
    assert!(e.contains("`till` is not public in `finance`"), "{e}");
    let e = taking("acount");
    assert!(
        e.contains("declares no signal, type, rubric, fn, rule, trait or lock `acount`")
            && e.contains("it makes public: account, gpu"),
        "{e}"
    );
    let e = refused(
        "use finance { account }\nlock account(id: Int)\nworkflow w() -> Text { return \"x\" }\n",
        FINANCE,
    );
    assert!(e.contains("this program declares `account` itself"), "{e}");
    let e = refused(
        "workflow w() -> Text { return \"x\" }\n",
        "type Desk = \"front\" | \"back\"\npublic lock desk(which: Desk)\nworkflow w() -> Text { return \"x\" }\n",
    );
    assert!(
        e.contains("public lock `desk` is held by its key, a `Desk`, and `Desk` is not public"),
        "{e}"
    );
    let e = refused(
        "use finance { todo }\nworkflow w() -> Text { return \"x\" }\n",
        "queue todo: Text by it\nworkflow w() -> Text { return \"x\" }\n",
    );
    assert!(e.contains("`todo` is a queue of `finance`"), "{e}");
}

/// Two members that each declare a lock and take the other's: whatever order
/// each writes them in, both take them in one.
#[test]
fn every_member_takes_them_in_one_order() {
    let care = |step: &str| {
        format!("use finance {{ books }}\npublic lock desk\nworkflow w() -> Text {{\n  {step}\n  return \"x\"\n}}\n")
    };
    let finance = |step: &str| {
        format!("use care {{ desk }}\npublic lock books\nworkflow w() -> Text {{\n  {step}\n  return \"x\"\n}}\n")
    };
    let (good, bad) = (
        "hold desk { hold books { say \"x\" } }",
        "hold books { hold desk { say \"x\" } }",
    );
    let d = tree(
        "order",
        &[
            ("workspace.leash", SHOP),
            ("care/main.leash", &care(good)),
            ("finance/main.leash", &finance(good)),
        ],
    );
    let ws = leash::workspace::load(&s(&d)).unwrap();
    assert_eq!(ws.check(), Vec::<String>::new());
    for e in [
        refused(&care(bad), &finance(good)),
        refused(&care(good), &finance(bad)),
    ] {
        assert!(
            e.contains("every member takes the locks of the workspace in one order")
                && e.contains("`care::desk`, then `finance::books`"),
            "{e}"
        );
    }
}

/// A run goes on, on the version it began with, under the same lock: a kept
/// version is read with no workspace around it.
#[test]
fn a_kept_version_holds_the_same_lock() {
    let d = shop("kept");
    for me in ["care", "finance"] {
        let program = Program::load(&s(&d.join(me))).unwrap();
        let journal = s(&d.join(format!("runs/{me}/r.jsonl")));
        std::fs::create_dir_all(d.join("runs").join(me)).unwrap();
        let board = FileBoard(d.join("runs").join(me).join("board.json"));
        board.read().unwrap();
        let meet = Meet::beside(&d.join("runs"), "", me);
        let w = if me == "care" { "answer" } else { "bill" };
        Engine::new(&program, Bank::default())
            .journal(&journal)
            .board(board)
            .meet(Some(meet))
            .run(Some(w), &json!({"id": "A"}), &json!({}), "owner")
            .unwrap();
        // The program changes after the run began.
        let main = d.join(me).join("main.leash");
        let text = std::fs::read_to_string(&main).unwrap();
        std::fs::write(&main, format!("{text}\n// changed\nlock more\n")).unwrap();
        let now = Program::load(&s(&d.join(me))).unwrap();
        let old = leash::versions::on(&now, &journal)
            .unwrap()
            .expect("the version it began on");
        let named = |p: &Program| p.file.lock("account").map(|l| l.named()).expect("the lock");
        assert_eq!(named(&old), "finance::account");
        assert_eq!(named(&now), "finance::account");
    }
}

#[test]
fn a_test_says_that_another_member_holds_it() {
    let care = format!(
        "{CARE}\ntest \"busy\" {{\n  given account(\"A\") held\n  run hurry(id: \"A\")\n  expect done\n  expect result == \"busy\"\n}}\ntest \"free\" {{\n  given account(\"B\") held\n  run hurry(id: \"A\")\n  expect result == \"had\"\n}}\n"
    );
    let d = tree(
        "tested",
        &[
            ("workspace.leash", SHOP),
            ("care/main.leash", &care),
            ("finance/main.leash", FINANCE),
        ],
    );
    let program = Program::load(&s(&d.join("care"))).unwrap();
    let report = program.test();
    for t in &report {
        assert!(t.failures.is_empty(), "{}: {:?}", t.name, t.failures);
    }
    assert_eq!(report.len(), 2);
}

/// Many members, one document: every change is made on what the last left.
#[test]
fn a_change_is_made_on_what_the_last_one_left() {
    let t = MemoryTransport::new();
    let began = Instant::now();
    std::thread::scope(|sc| {
        for _ in 0..8 {
            sc.spawn(|| {
                for _ in 0..50 {
                    t.change("ws", "n", &mut |v| {
                        *v = json!(v.as_i64().unwrap_or(0) + 1);
                        Ok(v.clone())
                    })
                    .unwrap();
                }
            });
        }
    });
    assert_eq!(
        t.change("ws", "n", &mut |v| Ok(v.clone())).unwrap(),
        json!(400)
    );
    assert!(began.elapsed() < Duration::from_secs(20));
}
