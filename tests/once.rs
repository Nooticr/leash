//! A thing done once: across the attempts of a task (`once`), across runs
//! (`once by order`), said of the tools of a set (`once: [...]`), and what
//! `leash check` says of a task that can be tried again and is offered a
//! tool that acts and is not `once`.

use leash::board::FileBoard;
use leash::host::{open_spec, Call, Host, Msg, ToolCall, ToolSpec, Turn, TurnRequest};
use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

fn accepted(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")))
}

fn refused(src: &str, why: &str) {
    match Program::parse(src) {
        Ok(_) => panic!("accepted, but should be refused for: {why}\n{src}"),
        Err(errs) => assert!(
            errs.iter().any(|e| e.contains(why)),
            "refused, but not for `{why}`:\n{}",
            errs.join("\n")
        ),
    }
}

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("leash-once-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn events(journal: &PathBuf) -> Vec<Value> {
    std::fs::read_to_string(journal)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn count(evs: &[Value], kind: &str) -> usize {
    evs.iter().filter(|e| e["kind"] == kind).count()
}

/// Plays one call a turn, in order, whatever the attempt; answers each tool
/// call with what `answer` says; keeps every call sent and what the agent
/// was told.
#[derive(Clone, Default)]
struct Desk {
    turns: Arc<Mutex<VecDeque<(&'static str, Value)>>>,
    sent: Arc<Mutex<Vec<(String, Value, String)>>>,
    told: Arc<Mutex<Vec<String>>>,
    fail_first: Arc<Mutex<usize>>,
}

impl Desk {
    fn new(turns: Vec<(&'static str, Value)>) -> Desk {
        Desk {
            turns: Arc::new(Mutex::new(turns.into())),
            ..Default::default()
        }
    }
    fn sent(&self) -> Vec<(String, Value, String)> {
        self.sent.lock().unwrap().clone()
    }
    fn told(&self) -> Vec<String> {
        self.told.lock().unwrap().clone()
    }
}

impl Host for Desk {
    fn turn(&mut self, req: &TurnRequest) -> Result<Turn, String> {
        if let Some(Msg::ToolResults(rs)) = req.messages.last() {
            self.told
                .lock()
                .unwrap()
                .extend(rs.iter().map(|r| r.content.clone()));
        }
        let (name, args) = self
            .turns
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(("submit", json!({"out": "good"})));
        Ok(Turn {
            calls: vec![ToolCall {
                id: "c".into(),
                name: name.into(),
                args,
            }],
            ..Default::default()
        })
    }
    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        open_spec(full)
    }
    fn tool(&mut self, full: &str, args: &Value) -> Result<Value, String> {
        self.tool_keyed(full, args, "")
    }
    fn tool_keyed(&mut self, full: &str, args: &Value, key: &str) -> Result<Value, String> {
        self.sent
            .lock()
            .unwrap()
            .push((full.to_string(), args.clone(), key.to_string()));
        let mut f = self.fail_first.lock().unwrap();
        if *f > 0 {
            *f -= 1;
            return Err("503 service unavailable".into());
        }
        Ok(json!(format!("done {}", args)))
    }
    fn judge(&mut self, _: &leash::ast::AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        Some(true)
    }
    fn handler(&mut self, _: &Call) -> Result<(), String> {
        Ok(())
    }
}

const SHOP: &str = r#"
agent a { provider: http url: "http://agent.invalid" }
use roles { owner }
tools shop {
  url: "http://shop.invalid/mcp"
  use: [refund, look]
  reads: [look]
}
workflow main(order: Text = "A-1") -> Text {
  agent: a
  on fail { retry 2 then notify owner "x" then abort }
  task t -> out: Text { goal: "Refund {order}." tools: [refund, look] ensure out == "good" }
  return out
}
"#;

fn run(p: &Program, host: &Desk, d: &Path, n: usize, inputs: Value) -> (Outcome, Vec<Value>) {
    let j = d.join(format!("run{n}.jsonl"));
    let r = Engine::new(p, host.clone())
        .journal(&j.to_string_lossy())
        .board(FileBoard(d.join("board.json")))
        .run(None, &inputs, &json!({}), "owner")
        .unwrap();
    (r.outcome, events(&j))
}

// ------------------------------------------------- across the attempts of a task

#[test]
fn a_call_that_acts_and_is_not_once_is_sent_again_by_the_next_attempt() {
    // What the engine has always done, and what `leash check` warns of: the
    // second attempt sends the refund again (under the same key, which only
    // a service that honours it can use).
    let p = accepted(SHOP);
    let host = Desk::new(vec![
        ("refund", json!({"order": "A-1"})),
        ("submit", json!({"out": "bad"})),
        ("refund", json!({"order": "A-1"})),
        ("submit", json!({"out": "good"})),
    ]);
    let d = dir("not-once");
    let (out, _) = run(&p, &host, &d, 1, json!({}));
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    let sent = host.sent();
    assert_eq!(sent.len(), 2, "{sent:?}");
    assert_eq!(sent[0].2, sent[1].2, "the same key in both attempts");
    let w = leash::once::warnings(&p.file);
    assert_eq!(w.len(), 1, "{w:?}");
    assert!(w[0].1.contains("task `t` can be tried again"), "{w:?}");
    assert!(w[0].1.contains("(`retry 2`)"), "{w:?}");
    assert!(w[0].1.contains("`shop.refund`"), "{w:?}");
    assert!(
        w[0].1.contains("write `once: [refund]` in tools `shop`"),
        "{w:?}"
    );
    assert!(
        !w[0].1.contains("shop.look"),
        "a tool that only reads: {w:?}"
    );
}

#[test]
fn a_once_call_an_earlier_attempt_made_is_not_sent_again() {
    // Failed before this change: the second attempt sent the refund again.
    let contract = SHOP.replace(
        "  use: [refund, look]\n  reads: [look]\n",
        "  use: [look]\n  reads: [look]\n  tool refund(order: Text) -> Text once \"Refund an order.\"\n",
    );
    once_across_attempts(&contract, "once-attempts-contract");
    once_across_attempts(
        &SHOP.replace("  reads: [look]\n", "  reads: [look]\n  once: [refund]\n"),
        "once-attempts-set",
    );
}

fn once_across_attempts(src: &str, name: &str) {
    let p = accepted(src);
    assert!(leash::once::warnings(&p.file).is_empty());
    let host = Desk::new(vec![
        ("refund", json!({"order": "A-1"})),
        ("submit", json!({"out": "bad"})),
        ("refund", json!({"order": "A-1"})),
        ("refund", json!({"order": "A-2"})),
        ("submit", json!({"out": "good"})),
    ]);
    let d = dir(name);
    let (out, evs) = run(&p, &host, &d, 1, json!({}));
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    let sent = host.sent();
    // A-1 once, A-2 (other arguments) once.
    assert_eq!(sent.len(), 2, "{sent:?}");
    assert_eq!(sent[0].1, json!({"order": "A-1"}));
    assert_eq!(sent[1].1, json!({"order": "A-2"}));
    let told = host.told();
    assert!(
        told.iter().any(
            |t| t.contains("already called with these arguments in attempt 1")
                && t.contains("done {\"order\":\"A-1\"}")
        ),
        "{told:?}"
    );
    let found: Vec<&Value> = evs.iter().filter(|e| e["kind"] == "once.found").collect();
    assert_eq!(found.len(), 1, "{evs:?}");
    assert_eq!(found[0]["data"]["attempt"], 1);
    assert_eq!(found[0]["data"]["key"], json!(sent[0].2));
}

#[test]
fn a_once_call_that_failed_is_sent_again_with_the_same_key() {
    // A failure may have done the work: asked again in the next attempt, it
    // is the same call, under the same key.
    let p = accepted(&SHOP.replace("  reads: [look]\n", "  reads: [look]\n  once: [refund]\n").replace(
        "on fail { retry 2 then notify owner \"x\" then abort }",
        "on fail { retry 2 then notify owner \"x\" then abort }\n  on fail transient { retry 2 }",
    ));
    let host = Desk::new(vec![
        ("refund", json!({"order": "A-1"})),
        ("refund", json!({"order": "A-1"})),
        ("submit", json!({"out": "good"})),
    ]);
    *host.fail_first.lock().unwrap() = 1;
    let d = dir("once-failed");
    let (out, evs) = run(&p, &host, &d, 1, json!({}));
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    let sent = host.sent();
    assert_eq!(sent.len(), 2, "{sent:?}");
    assert_eq!(sent[0].2, sent[1].2);
    assert_eq!(count(&evs, "once.found"), 0);
}

// ------------------------------------------------- the short contract

#[test]
fn a_set_says_which_of_its_tools_are_done_once() {
    let p = accepted(&SHOP.replace(
        "  reads: [look]\n",
        "  reads: [look]\n  once: [refund by order]\n",
    ));
    assert_eq!(p.file.once_of("refund"), Some(Some("order")));
    assert_eq!(p.file.once_of("shop.refund"), Some(Some("order")));
    assert_eq!(p.file.once_of("look"), None);
    // A tool done once acts, with or without `reads:`.
    let p = accepted(&SHOP.replace("  reads: [look]\n", "  once: [refund]\n"));
    assert_eq!(p.file.short_contract("refund"), Some((true, false)));
    let set = |lines: &str| SHOP.replace("  reads: [look]\n", lines);
    refused(
        &set("  reads: [look, refund]\n  once: [refund]\n"),
        "a tool done once acts",
    );
    refused(
        &set("  reads: [look]\n  once: [nothing]\n"),
        "`once: [nothing]`: tools `shop` has no tool `nothing`",
    );
    refused(
        &set("  reads: [look]\n  once: [refund, refund]\n"),
        "names `refund` twice in `once:`",
    );
    refused(
        &set("  once: [refund]\n  once: [look]\n"),
        "has two `once:`",
    );
    refused(&set("  once: []\n"), "`once: []` names no tool");
    refused(
        &SHOP.replace(
            "  use: [refund, look]\n  reads: [look]\n",
            "  use: [look]\n  tool refund(order: Text) -> Text \"Refund.\"\n  once: [refund]\n",
        ),
        "has a contract of its own",
    );
    // In a contract: `once by` one of its inputs.
    let contract = |by: &str| {
        SHOP.replace(
            "  use: [refund, look]\n  reads: [look]\n",
            &format!("  use: [look]\n  reads: [look]\n  tool refund(order: Text, cents: Int) -> Text once{by} \"Refund.\"\n"),
        )
    };
    let p = accepted(&contract(" by order"));
    assert_eq!(p.file.once_of("refund"), Some(Some("order")));
    refused(
        &contract(" by ordr"),
        "is done `once by ordr`, and takes no `ordr` (did you mean `order`?)",
    );
}

// ------------------------------------------------- across runs

#[test]
fn a_thing_done_once_by_an_input_is_not_done_again_by_another_run() {
    // Failed before this change: every run refunded A-1 again.
    let p = accepted(&SHOP.replace(
        "  reads: [look]\n",
        "  reads: [look]\n  once: [refund by order]\n",
    ));
    let d = dir("once-by");
    let first = Desk::new(vec![("refund", json!({"order": "A-1"}))]);
    let (out, evs) = run(&p, &first, &d, 1, json!({}));
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    assert_eq!(first.sent().len(), 1);
    assert_eq!(count(&evs, "once.claimed"), 1);
    let returned = evs.iter().find(|e| e["kind"] == "tool.returned").unwrap();
    assert_eq!(returned["data"]["once"]["value"], "A-1");

    // Another run, the same order: nothing sent, the first answer given.
    let second = Desk::new(vec![
        ("refund", json!({"order": "A-1"})),
        ("refund", json!({"order": "A-2"})),
    ]);
    let (out, evs) = run(&p, &second, &d, 2, json!({}));
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    let sent = second.sent();
    assert_eq!(sent.len(), 1, "only A-2: {sent:?}");
    assert_eq!(sent[0].1, json!({"order": "A-2"}));
    let found = evs.iter().find(|e| e["kind"] == "once.found").unwrap();
    assert_eq!(found["data"]["value"], "A-1");
    assert_eq!(found["data"]["input"], "order");
    let told = second.told();
    assert!(
        told[0].contains("was already done for order A-1 (by run")
            && told[0].contains("It answered: done {\"order\":\"A-1\"}"),
        "{told:?}"
    );
    // The key of a thing is the one it was first sent with, whichever run.
    let kept = leash::once::list(&FileBoard(d.join("board.json")), Some("shop.refund")).unwrap();
    assert_eq!(kept.len(), 2);
    assert!(
        kept.iter()
            .all(|r| r["state"] == "done" && r["version"] == 2),
        "{kept:?}"
    );
    assert_eq!(kept[0]["key"], json!(first.sent()[0].2));

    // Cleared by a person: the next run does it again, under a new key.
    assert_eq!(
        leash::once::clear(&FileBoard(d.join("board.json")), "shop.refund", Some("A-1")).unwrap(),
        1
    );
    let third = Desk::new(vec![("refund", json!({"order": "A-1"}))]);
    run(&p, &third, &d, 3, json!({}));
    assert_eq!(third.sent().len(), 1);
    assert_ne!(third.sent()[0].2, first.sent()[0].2);
}

#[test]
fn a_thing_under_way_in_another_run_is_not_sent_and_one_that_failed_is_sent_again_with_its_key() {
    let p = accepted(&SHOP.replace(
        "  reads: [look]\n",
        "  reads: [look]\n  once: [refund by order]\n",
    ));
    let d = dir("once-busy");
    let board = FileBoard(d.join("board.json"));
    // Another run took A-1 and has not answered.
    leash::once::take(
        &board,
        "shop.refund",
        "order",
        "A-1",
        "elsewhere",
        "k-elsewhere",
        &json!({}),
        None,
        None,
    )
    .unwrap();
    let host = Desk::new(vec![("refund", json!({"order": "A-1"}))]);
    run(&p, &host, &d, 1, json!({}));
    assert!(host.sent().is_empty());
    assert!(
        host.told()[0].contains("is under way in run elsewhere"),
        "{:?}",
        host.told()
    );
    assert!(host.told()[0].contains("leash once <program> clear shop.refund A-1"));

    // It failed there: the next ask sends the same call, under its key.
    leash::once::settle(&board, "shop.refund", "A-1", "elsewhere", Err("503")).unwrap();
    let host = Desk::new(vec![("refund", json!({"order": "A-1"}))]);
    run(&p, &host, &d, 2, json!({}));
    assert_eq!(host.sent().len(), 1);
    assert_eq!(host.sent()[0].2, "k-elsewhere");
    let r = &leash::once::list(&board, None).unwrap()[0];
    assert_eq!(r["state"], "done");
    assert_eq!(r["tries"], 2);
}

#[test]
fn a_call_step_done_once_by_an_input_reads_the_first_answer() {
    let src = r#"
use roles { owner }
api shop {
  url: "http://shop.invalid"
  tool refund(order: Text, cents: Int) -> Text once by order post "/orders/{order}/refund" "Refund an order."
}
workflow main(order: Text = "A-1", cents: Int = 100) -> Text {
  call refund(order: order, cents: cents) -> out: Text
  return out
}
"#;
    let p = accepted(src);
    let d = dir("once-call");
    let host = Desk::new(vec![]);
    let (out, _) = run(&p, &host, &d, 1, json!({}));
    assert!(
        matches!(out, Outcome::Done(ref v) if v.as_str().unwrap().contains("A-1")),
        "{out:?}"
    );
    // Another run, another amount, the same order: not refunded again.
    let (out, evs) = run(&p, &host, &d, 2, json!({"cents": 900}));
    assert!(
        matches!(out, Outcome::Done(ref v) if v.as_str().unwrap().contains("\"cents\":100")),
        "{out:?}"
    );
    assert_eq!(host.sent().len(), 1);
    assert_eq!(count(&evs, "once.found"), 1);
    assert_eq!(count(&evs, "tool.called"), 0);
}

#[test]
fn a_test_says_what_was_done_before_the_run() {
    let src = r#"
use roles { owner }
api shop {
  url: "http://shop.invalid"
  tool refund(order: Text) -> Text once by order post "/orders/{order}/refund" "Refund an order."
}
workflow main(order: Text = "A-1") -> Text {
  call refund(order: order) -> out: Text
  return out
}
test "a refund done before is not done again" {
  given refund("A-1") = "refunded on Monday"
  tool refund returns "refunded now"
  run main()
  expect done
  expect result == "refunded on Monday"
  expect event once.found
}
test "another order is refunded" {
  given refund("A-1") = "refunded on Monday"
  tool refund returns "refunded now"
  run main(order: "A-2")
  expect result == "refunded now"
  expect event once.claimed
}
"#;
    let p = accepted(src);
    for r in p.test() {
        assert!(r.failures.is_empty(), "{}: {:?}", r.name, r.failures);
    }
    refused(
        &src.replace("given refund(\"A-1\")", "given refnd(\"A-1\")"),
        "no memory, session or tool done `once by` an input of that name",
    );
}

// ------------------------------------------------- what the compiler says

#[test]
fn a_policy_refuses_a_retry_that_could_act_twice() {
    let strict = SHOP.replace(
        "use roles { owner }",
        "use roles { owner }\npolicy { retries idempotent only }",
    );
    refused(&strict, "task `t` can be tried again: the `on fail` of workflow `main` (line 12) tries it again (`retry 2`)");
    let errs = Program::parse(&strict).err().unwrap();
    assert!(
        errs.iter()
            .any(|e| e.contains("the policy says `retries idempotent only`")),
        "{errs:?}"
    );
    // Said once, it is accepted.
    accepted(&strict.replace("  reads: [look]\n", "  reads: [look]\n  once: [refund]\n"));
    // A tool nothing describes may act: refused under the policy too.
    refused(
        &strict.replace("  reads: [look]\n", ""),
        "tools `shop` says nothing of it",
    );
    // Without the policy, a tool nothing describes is not warned of.
    let loose = accepted(&SHOP.replace("  reads: [look]\n", ""));
    assert!(leash::once::warnings(&loose.file).is_empty());
}

#[test]
fn the_warning_names_the_retry_it_comes_from() {
    let w = |src: &str| {
        let p = accepted(src);
        leash::once::warnings(&p.file)
            .into_iter()
            .map(|(_, m)| m)
            .collect::<Vec<_>>()
            .join("\n")
    };
    let none = SHOP.replace(
        "  on fail { retry 2 then notify owner \"x\" then abort }\n",
        "",
    );
    assert!(w(&none).contains("no `on fail` says otherwise, so the engine tries it three times"));
    let zero = SHOP.replace("retry 2", "retry 0");
    assert!(
        w(&zero).contains("a run resumed after a crash plays the attempt it cut again"),
        "{}",
        w(&zero)
    );
    let own = SHOP.replace(
        "ensure out == \"good\" }",
        "ensure out == \"good\" on fail { retry 1 then notify owner \"x\" then abort } }",
    );
    assert!(
        w(&own).contains("its own `on fail` tries it again (`retry 1`)"),
        "{}",
        w(&own)
    );
}

// ------------------------------------------------- an attempt that waits on a person

/// The shop, its refund done once, and every refund approved by the owner.
fn approved_shop() -> String {
    SHOP.replace(
        "  use: [refund, look]\n  reads: [look]\n",
        "  use: [look]\n  reads: [look]\n  tool refund(order: Text) -> Text once \"Refund an order.\"\n",
    )
    .replace(
        "workflow main(",
        "policy { approve tool_call shop.refund by owner }\nworkflow main(",
    )
    .replace(
        "on fail { retry 2 then",
        "access { run: [owner]  decide: [owner] }\n  on fail { retry 1 then",
    )
}

#[test]
fn an_attempt_that_waits_for_an_approval_goes_on_as_the_same_attempt() {
    // Failed before this change: the attempt that waited was taken for one
    // a dead process had cut, and went on as attempt 2. A test that wanted
    // a retry to find the approved call had to script three attempts.
    let p = accepted(&approved_shop());
    let host = Desk::new(vec![
        // Attempt 1 asks for the refund, and the run waits for the owner.
        ("refund", json!({"order": "A-1"})),
        // The owner says yes: the same attempt makes the call, then hands
        // in something its check refuses.
        ("refund", json!({"order": "A-1"})),
        ("submit", json!({"out": "bad"})),
        // Attempt 2, the one retry there is: the refund is found done.
        ("refund", json!({"order": "A-1"})),
        ("submit", json!({"out": "good"})),
    ]);
    let d = dir("approval-same-attempt");
    let j = d.join("run.jsonl").to_string_lossy().to_string();
    let play = || {
        Engine::new(&p, host.clone())
            .journal(&j)
            .board(FileBoard(d.join("board.json")))
            .run(None, &json!({}), &json!({}), "owner")
            .unwrap()
            .outcome
    };
    assert!(matches!(play(), Outcome::Waiting));
    assert!(host.sent().is_empty(), "nothing is sent before the yes");
    let id = leash::pending(&j).unwrap()[0]["data"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    leash::answer(&j, &id, "approve", None, "owner").unwrap();
    let out = play();
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    // The approved call went out once.
    assert_eq!(host.sent().len(), 1, "{:?}", host.sent());
    let evs = events(&PathBuf::from(&j));
    let attempts: Vec<&Value> = evs
        .iter()
        .filter(|e| e["kind"] == "task.started")
        .map(|e| &e["data"]["attempt"])
        .collect();
    assert_eq!(attempts, vec![&json!(1), &json!(1), &json!(2)], "{evs:?}");
    assert_eq!(count(&evs, "task.attempt_resumed"), 1);
    assert_eq!(count(&evs, "task.attempt_interrupted"), 0);
    let failed: Vec<&Value> = evs
        .iter()
        .filter(|e| e["kind"] == "task.attempt_failed")
        .map(|e| &e["data"]["attempt"])
        .collect();
    assert_eq!(failed, vec![&json!(1)]);
    let found: Vec<&Value> = evs.iter().filter(|e| e["kind"] == "once.found").collect();
    assert_eq!(found.len(), 1, "{evs:?}");
    assert_eq!(found[0]["data"]["attempt"], 1);
    // Every key is its own: what the attempt wrote after the wait is not
    // taken for what it wrote before.
    let mut keys: Vec<&str> = evs.iter().filter_map(|e| e["k"].as_str()).collect();
    let n = keys.len();
    keys.sort();
    keys.dedup();
    assert_eq!(keys.len(), n);
    // Played again, the record says the same.
    assert!(p.audit(&j).unwrap().problems.is_empty());
}

#[test]
fn a_test_scripts_an_attempt_that_waits_for_an_approval_as_one_attempt() {
    let src = approved_shop()
        + r#"
test "the retry finds the refund the owner let through" {
  run main() as owner
  task t calls refund(order: "A-1") returns "bad" then calls refund(order: "A-1") returns "good"
  answer t with approve
  tool refund returns "refunded"
  expect done
  expect event once.found
  expect event task.attempt_resumed
}
"#;
    let reports = accepted(&src).test();
    assert_eq!(reports.len(), 1);
    assert!(reports[0].failures.is_empty(), "{:?}", reports[0].failures);
    let attempts: Vec<u32> = reports[0].said.iter().map(|x| x.attempt).collect();
    // The turn that asked for the refund, and the one after the yes: the
    // first is not asked again.
    assert_eq!(attempts, vec![1, 1, 2, 2], "{attempts:?}");
}
