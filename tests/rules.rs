//! Rules the owner can adjust: `rule name for set.tool { ... }` in the
//! policy. Each level's behaviour, a setting changed while the program runs
//! (within the bounds in the code, tighter at any time), the strictest of
//! every line winning, a parked run on an older version, a run played again
//! from its journal, and "yes, and from now on".

use leash::board::FileBoard;
use leash::host::{open_spec, Call, Host, ToolCall, ToolSpec, Turn, TurnRequest};
use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

fn program(extra_policy: &str, bound: &str) -> String {
    format!(
        r#"
use roles {{ owner, clerk, admin }}
use context {{ open }}

agent desk {{ provider: http url: "http://agent.invalid" }}

api shop {{
  url: "http://shop.invalid"
  tool refund(order: Text, cents: Int) -> Text  once post "/orders/{{order}}/refund"  "Refund an order, in cents."
  tool letter(order: Text) -> Text  post "/orders/{{order}}/letter"  "Write to the customer."
}}

policy {{
  rule refunds for shop.refund {{
    auto       when cents <= 2000
    notify     when cents <= 10000
    ask owner  when cents <= 50000
    never      otherwise
    {bound}
  }}
  rule letters for shop.letter {{
    ask owner otherwise
    owner may change it up to notify
  }}
{extra_policy}
}}

workflow main(cents: Int) -> Text {{
  access {{ run: [owner, clerk]  decide: [owner] }}
  call refund(order: "A-1", cents: cents) -> done: Text
  return done
}}

workflow parked(cents: Int) -> Text {{
  access {{ run: [owner, clerk]  decide: [owner] }}
  ask owner -> ok: Approval {{ label: "go on?" }}
  call refund(order: "A-1", cents: cents) -> done: Text
  return done
}}

workflow write() -> Text {{
  access {{ run: [owner]  decide: [owner] }}
  call letter(order: "A-1") -> done: Text
  return done
}}

workflow proposer(cents: Int = 0) -> Text {{
  access {{ run: [owner]  decide: [owner] }}
  propose rule refunds notify when cents <= 5000 because "thirty refunds this month, none disputed"
  return "asked"
}}

workflow agentic(cents: Int) -> Text {{
  agent: desk
  access {{ run: [owner, clerk]  decide: [owner] }}
  task settle -> said: Text {{
    goal: "Refund order A-1: {{cents}} cents."
    tools: [refund]
    ensure said.exists
  }}
  return said
}}
"#
    )
}

const BOUND: &str = "owner may change it up to auto when cents <= 20000";

/// Counts what reached the tools and the model. Its model refunds what the
/// task names, then hands in "done".
#[derive(Clone, Default)]
struct Shop {
    sent: Arc<Mutex<Vec<Value>>>,
    turns: Arc<Mutex<usize>>,
}

impl Host for Shop {
    fn turn(&mut self, req: &TurnRequest) -> Result<Turn, String> {
        *self.turns.lock().unwrap() += 1;
        let cents = req.scope["cents"].clone();
        let (name, args) = if req.turn == 0 {
            ("refund", json!({"order": "A-1", "cents": cents}))
        } else {
            ("submit", json!({"said": "done"}))
        };
        Ok(Turn {
            calls: vec![ToolCall {
                id: format!("c{}", req.turn),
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
        self.sent
            .lock()
            .unwrap()
            .push(json!({"tool": full, "args": args}));
        Ok(json!("ok"))
    }
    fn judge(&mut self, _: &leash::ast::AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        Some(true)
    }
    fn handler(&mut self, _: &Call) -> Result<(), String> {
        Ok(())
    }
}

struct Place {
    dir: std::path::PathBuf,
    n: std::sync::atomic::AtomicUsize,
}

fn place(name: &str) -> Place {
    let dir = std::env::temp_dir().join(format!("leash-rules-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("prog")).unwrap();
    std::fs::create_dir_all(dir.join("runs")).unwrap();
    Place {
        dir,
        n: Default::default(),
    }
}

impl Place {
    fn board(&self) -> FileBoard {
        FileBoard(self.dir.join("runs").join("board.json"))
    }
    fn journal(&self) -> String {
        let n = self.n.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        self.dir
            .join("runs")
            .join(format!("r{n}.jsonl"))
            .to_string_lossy()
            .to_string()
    }
    fn write(&self, src: &str) -> Program {
        std::fs::write(self.dir.join("prog").join("main.leash"), src).unwrap();
        Program::load(&self.dir.join("prog").to_string_lossy())
            .unwrap_or_else(|e| panic!("refused:\n{}", e.join("\n")))
    }
    fn play(&self, p: &Program, shop: &Shop, j: &str, wf: &str, cents: i64) -> Outcome {
        self.play_with(p, shop, j, wf, cents, json!({"open": true}))
    }
    fn play_with(
        &self,
        p: &Program,
        shop: &Shop,
        j: &str,
        wf: &str,
        cents: i64,
        context: Value,
    ) -> Outcome {
        Engine::new(p, shop.clone())
            .journal(j)
            .board(self.board())
            .run(Some(wf), &json!({"cents": cents}), &context, "owner")
            .unwrap_or_else(|e| panic!("{e}"))
            .outcome
    }
}

fn events(j: &str) -> Vec<Value> {
    std::fs::read_to_string(j)
        .unwrap()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

fn applied(j: &str) -> Vec<Value> {
    events(j)
        .into_iter()
        .filter(|e| e["kind"] == "rule.applied")
        .map(|e| e["data"].clone())
        .collect()
}

fn asks(j: &str) -> Vec<Value> {
    leash::pending(j).unwrap()
}

fn audited(p: &Program, j: &str) {
    let a = p.audit(j).unwrap();
    assert!(a.problems.is_empty(), "{:?}", a.problems);
}

fn refused(src: &str, why: &str) {
    match Program::parse(src) {
        Ok(_) => panic!("accepted, but should be refused for {why:?}:\n{src}"),
        Err(e) => assert!(
            e.iter().any(|m| m.contains(why)),
            "refused, but not for {why:?}:\n{}",
            e.join("\n")
        ),
    }
}

#[test]
fn the_compiler_refuses_a_rule_that_could_not_hold() {
    let base = program("", BOUND);
    assert!(
        Program::parse(&base).is_ok(),
        "{:?}",
        Program::parse(&base).err()
    );
    // No `otherwise`: a call no arm speaks of would be decided by nobody.
    refused(
        &base.replace("    never      otherwise\n", ""),
        "has no `otherwise` arm",
    );
    // A role that is not declared.
    refused(
        &program("", "boss may change it up to auto when cents <= 20000"),
        "role `boss` is not declared in `use roles`",
    );
    refused(
        &base.replace("ask owner  when", "ask boss  when"),
        "role `boss` is not declared",
    );
    // A ceiling that reaches what the code forbids.
    refused(
        &program("", "owner may change it up to auto when cents <= 90000"),
        "reaches calls the rule says `never` to (50001 <= cents <= 90000)",
    );
    refused(
        &program("", "owner may change it up to notify"),
        "it has no `when`, and the rule says `never` to some calls",
    );
    // A ceiling that lets nothing more than the arms.
    refused(
        &program("", "owner may change it up to never when cents <= 100"),
        "tightening is always allowed",
    );
    refused(
        &base
            .replace(
                "auto       when cents <= 2000",
                "ask owner  when cents <= 2000",
            )
            .replace(
                "notify     when cents <= 10000",
                "ask owner  when cents <= 10000",
            )
            .replace(
                BOUND,
                "owner may change it up to ask owner when cents <= 100",
            ),
        "this lets nothing more",
    );
    // An arm after `otherwise`, a name the tool does not take, no such tool.
    refused(
        &base.replace(
            "never      otherwise",
            "never      otherwise\n    auto when cents <= 1",
        ),
        "nothing comes after `otherwise`",
    );
    refused(
        &base.replace(
            "auto       when cents <= 2000",
            "auto       when amount <= 2000",
        ),
        "`shop.refund` does not take",
    );
    refused(
        &base.replace(
            "rule refunds for shop.refund",
            "rule refunds for shop.refunds",
        ),
        "matches no declared tool",
    );
    refused(
        &base.replace("auto       when cents <= 2000", "auto       when cents"),
        "",
    );
    // A proposal nobody could say yes to.
    refused(
        &base.replace(
            "because \"thirty",
            "because \"x\"\n  propose rule letters auto because \"thirty",
        ),
        "`propose rule letters auto`: nobody could say yes to it",
    );
    refused(
        &base.replace("propose rule refunds notify", "propose rule nope notify"),
        "`propose rule nope`: no rule `nope`",
    );
}

#[test]
fn each_level_does_what_it_says() {
    let at = place("levels");
    let p = at.write(&program("", BOUND));

    // auto: it goes, nobody is asked or told.
    let shop = Shop::default();
    let j = at.journal();
    assert!(matches!(
        at.play(&p, &shop, &j, "main", 1500),
        Outcome::Done(_)
    ));
    assert_eq!(shop.sent.lock().unwrap().len(), 1);
    assert_eq!(applied(&j)[0]["level"], "auto");
    assert_eq!(applied(&j)[0]["from"], "code");
    assert!(!events(&j).iter().any(|e| e["kind"] == "notify.sent"));
    audited(&p, &j);

    // notify: it goes, and those who decide are told.
    let j = at.journal();
    assert!(matches!(
        at.play(&p, &shop, &j, "main", 8000),
        Outcome::Done(_)
    ));
    assert_eq!(shop.sent.lock().unwrap().len(), 2);
    let told: Vec<Value> = events(&j)
        .into_iter()
        .filter(|e| e["kind"] == "notify.sent")
        .collect();
    assert_eq!(told.len(), 1);
    assert_eq!(told[0]["data"]["to"], "owner");
    assert!(told[0]["data"]["message"]
        .as_str()
        .unwrap()
        .contains("rule `refunds`"));
    audited(&p, &j);

    // ask: it waits, as `approve` does; a yes lets it go.
    let j = at.journal();
    assert!(matches!(
        at.play(&p, &shop, &j, "main", 30000),
        Outcome::Waiting
    ));
    assert_eq!(
        shop.sent.lock().unwrap().len(),
        2,
        "nothing sent while it waits"
    );
    let a = &asks(&j)[0]["data"];
    assert_eq!(a["roles"], json!(["owner"]));
    assert_eq!(a["context"]["rule"], "refunds");
    assert!(leash::answer(&j, a["id"].as_str().unwrap(), "approve", None, "clerk").is_err());
    leash::answer(&j, a["id"].as_str().unwrap(), "approve", None, "owner").unwrap();
    assert!(matches!(
        at.play(&p, &shop, &j, "main", 30000),
        Outcome::Done(_)
    ));
    assert_eq!(shop.sent.lock().unwrap().len(), 3);
    audited(&p, &j);

    // ask, and a no: the run fails there, nothing is sent.
    let j = at.journal();
    assert!(matches!(
        at.play(&p, &shop, &j, "main", 30000),
        Outcome::Waiting
    ));
    let id = asks(&j)[0]["data"]["id"].as_str().unwrap().to_string();
    leash::answer(&j, &id, "reject", None, "owner").unwrap();
    let out = at.play(&p, &shop, &j, "main", 30000);
    assert!(
        matches!(&out, Outcome::Failed(m) if m.contains("a person refused it")),
        "{out:?}"
    );
    assert_eq!(shop.sent.lock().unwrap().len(), 3);
    audited(&p, &j);

    // never: refused as a shut gate refuses.
    let j = at.journal();
    let out = at.play(&p, &shop, &j, "main", 90000);
    assert!(
        matches!(&out, Outcome::Failed(m) if m.contains("rule `refunds` does not allow this call")),
        "{out:?}"
    );
    assert!(events(&j).iter().any(|e| e["kind"] == "gate.blocked"));
    assert_eq!(shop.sent.lock().unwrap().len(), 3);
    audited(&p, &j);
}

#[test]
fn an_agent_is_held_the_same_and_a_no_is_not_tried_again() {
    let at = place("agent");
    let p = at.write(&program("", BOUND));
    let shop = Shop::default();
    let j = at.journal();
    assert!(matches!(
        at.play(&p, &shop, &j, "agentic", 30000),
        Outcome::Waiting
    ));
    let turns = *shop.turns.lock().unwrap();
    // Looked at again while it waits: no model is called.
    assert!(matches!(
        at.play(&p, &shop, &j, "agentic", 30000),
        Outcome::Waiting
    ));
    assert_eq!(*shop.turns.lock().unwrap(), turns);
    let id = asks(&j)[0]["data"]["id"].as_str().unwrap().to_string();
    leash::answer(&j, &id, "reject", None, "owner").unwrap();
    let out = at.play(&p, &shop, &j, "agentic", 30000);
    assert!(matches!(&out, Outcome::Failed(_)), "{out:?}");
    assert_eq!(
        *shop.turns.lock().unwrap(),
        turns,
        "no model is called to hear the no"
    );
    assert!(shop.sent.lock().unwrap().is_empty());
    audited(&p, &j);

    // never: the task fails at once, not tried again.
    let j = at.journal();
    let before = *shop.turns.lock().unwrap();
    let out = at.play(&p, &shop, &j, "agentic", 90000);
    assert!(matches!(&out, Outcome::Failed(_)), "{out:?}");
    assert_eq!(
        *shop.turns.lock().unwrap(),
        before + 1,
        "one turn, one attempt"
    );
    assert!(shop.sent.lock().unwrap().is_empty());
}

#[test]
fn the_owner_loosens_within_the_bounds_and_tightens_at_will() {
    let at = place("set");
    let p = at.write(&program("", BOUND));
    let board = at.board();
    let shop = Shop::default();

    // Looser, within the ceiling: 150.00 goes alone from the next call on.
    let done = leash::autonomy::set(
        &p.file,
        &board,
        "refunds",
        "auto",
        Some("cents <= 20000"),
        "owner",
        "a calm week",
        "test",
    )
    .unwrap();
    assert_eq!(done["version"], 1);
    let j = at.journal();
    assert!(matches!(
        at.play(&p, &shop, &j, "main", 15000),
        Outcome::Done(_)
    ));
    let d = &applied(&j)[0];
    assert_eq!(
        (
            d["level"].as_str(),
            d["from"].as_str(),
            d["version"].as_u64()
        ),
        (Some("auto"), Some("override"), Some(1))
    );

    // Set looser than the ceiling: held to it, call by call. 300.00 is
    // past what the owner may let go alone: it is still asked.
    leash::autonomy::set(
        &p.file, &board, "refunds", "auto", None, "owner", "", "test",
    )
    .unwrap();
    let j = at.journal();
    assert!(matches!(
        at.play(&p, &shop, &j, "main", 30000),
        Outcome::Waiting
    ));
    assert_eq!(applied(&j)[0]["level"], "ask owner");
    assert!(applied(&j)[0]["note"]
        .as_str()
        .unwrap()
        .contains("held to `ask owner`"));
    // And what the code says `never` to stays refused.
    let j = at.journal();
    assert!(matches!(
        at.play(&p, &shop, &j, "main", 90000),
        Outcome::Failed(_)
    ));

    // Refused beyond the bounds, with the ceiling named.
    let err = leash::autonomy::set(
        &p.file, &board, "letters", "auto", None, "owner", "", "test",
    )
    .unwrap_err();
    assert!(
        err.contains("may not loosen it to `auto`") && err.contains("owner up to `notify`"),
        "{err}"
    );
    let err = leash::autonomy::set(
        &p.file, &board, "refunds", "auto", None, "clerk", "", "test",
    )
    .unwrap_err();
    assert!(
        err.contains("`clerk` may not change rule `refunds`"),
        "{err}"
    );
    let err = leash::autonomy::set(
        &p.file,
        &board,
        "refunds",
        "auto",
        Some("amount < 3"),
        "owner",
        "",
        "test",
    )
    .unwrap_err();
    assert!(err.contains("takes no `amount`"), "{err}");
    leash::autonomy::set(
        &p.file, &board, "letters", "notify", None, "owner", "", "test",
    )
    .unwrap();

    // Tighter: always allowed. Even 15.00 now waits.
    leash::autonomy::set(
        &p.file,
        &board,
        "refunds",
        "never",
        None,
        "owner",
        "audit week",
        "test",
    )
    .unwrap();
    let j = at.journal();
    assert!(matches!(
        at.play(&p, &shop, &j, "main", 1500),
        Outcome::Failed(_)
    ));
    assert_eq!(applied(&j)[0]["level"], "never");

    // Back to the code; the history says who did what.
    leash::autonomy::reset(&p.file, &board, "refunds", "owner", "", "test").unwrap();
    let j = at.journal();
    assert!(matches!(
        at.play(&p, &shop, &j, "main", 1500),
        Outcome::Done(_)
    ));
    let shown = leash::autonomy::show(&p.file, &board);
    let r = &shown["rules"][0];
    assert_eq!(r["version"], 4);
    assert_eq!(r["now"], "code");
    let h = r["history"].as_array().unwrap();
    assert_eq!(h[0]["from"], "code");
    assert_eq!(h[0]["to"], "auto when cents <= 20000");
    assert_eq!(h[0]["by"], "owner");
    assert_eq!(h[0]["reason"], "a calm week");
    assert_eq!(h[3]["to"], "code");

    // The server's routes say and do the same.
    let (code, body) = leash::autonomy::route(&p.file, &board, "GET", &["rules"], &Value::Null);
    assert_eq!(code, 200);
    assert_eq!(body["rules"][1]["name"], "letters");
    let (code, body) = leash::autonomy::route(
        &p.file,
        &board,
        "POST",
        &["rules", "letters"],
        &json!({"level": "auto", "as": "owner"}),
    );
    assert_eq!(code, 403, "{body}");
    assert!(body["error"].as_str().unwrap().contains("up to `notify`"));
    let (code, _) = leash::autonomy::route(
        &p.file,
        &board,
        "POST",
        &["rules", "refunds"],
        &json!({"level": "auto", "when": "cents <= 5000", "as": "owner"}),
    );
    assert_eq!(code, 200);
    let (code, _) = leash::autonomy::route(
        &p.file,
        &board,
        "POST",
        &["rules", "nope"],
        &json!({"as": "owner"}),
    );
    assert_eq!(code, 404);
}

#[test]
fn the_strictest_line_of_the_policy_wins() {
    let at = place("strictest");
    // A rule that says auto, and `approve` that asks: asked.
    let p = at.write(&program(
        "  approve tool_call shop.refund by admin\n  gate tool_call shop.refund { require open }",
        BOUND,
    ));
    let shop = Shop::default();
    let j = at.journal();
    assert!(matches!(
        at.play(&p, &shop, &j, "main", 1500),
        Outcome::Waiting
    ));
    let a = asks(&j);
    assert_eq!(a.len(), 1);
    assert_eq!(a[0]["data"]["roles"], json!(["admin"]));
    leash::answer(
        &j,
        a[0]["data"]["id"].as_str().unwrap(),
        "approve",
        None,
        "admin",
    )
    .unwrap();
    assert!(matches!(
        at.play(&p, &shop, &j, "main", 1500),
        Outcome::Done(_)
    ));

    // The rule asks the owner, `approve` the admin: both say yes first.
    let j = at.journal();
    assert!(matches!(
        at.play(&p, &shop, &j, "main", 30000),
        Outcome::Waiting
    ));
    let id = asks(&j)[0]["data"]["id"].as_str().unwrap().to_string();
    leash::answer(&j, &id, "approve", None, "admin").unwrap();
    assert!(matches!(
        at.play(&p, &shop, &j, "main", 30000),
        Outcome::Waiting
    ));
    let a = asks(&j);
    assert_eq!(a[0]["data"]["roles"], json!(["owner"]));
    assert_eq!(shop.sent.lock().unwrap().len(), 1);
    leash::answer(
        &j,
        a[0]["data"]["id"].as_str().unwrap(),
        "approve",
        None,
        "owner",
    )
    .unwrap();
    assert!(matches!(
        at.play(&p, &shop, &j, "main", 30000),
        Outcome::Done(_)
    ));
    assert_eq!(shop.sent.lock().unwrap().len(), 2);
    audited(&p, &j);

    // A shut gate refuses what the rule lets go alone.
    let j = at.journal();
    let out = at.play_with(&p, &shop, &j, "main", 1500, json!({"open": false}));
    assert!(
        matches!(&out, Outcome::Failed(m) if m.contains("blocked by gate")),
        "{out:?}"
    );
    // And the setting cannot loosen past `approve`: still asked.
    leash::autonomy::set(
        &p.file,
        &at.board(),
        "refunds",
        "auto",
        Some("cents <= 20000"),
        "owner",
        "",
        "test",
    )
    .unwrap();
    let j = at.journal();
    assert!(matches!(
        at.play(&p, &shop, &j, "main", 15000),
        Outcome::Waiting
    ));
    assert_eq!(asks(&j)[0]["data"]["roles"], json!(["admin"]));
}

#[test]
fn a_parked_run_keeps_its_versions_bounds() {
    let at = place("parked");
    // Version one lets the owner go up to notify, no further.
    let p1 = at.write(&program(
        "",
        "owner may change it up to notify when cents <= 20000",
    ));
    let shop = Shop::default();
    let j = at.journal();
    assert!(matches!(
        at.play(&p1, &shop, &j, "parked", 15000),
        Outcome::Waiting
    ));
    // Version two lets the owner go up to auto; the owner does.
    let p2 = at.write(&program("", BOUND));
    leash::autonomy::set(
        &p2.file,
        &at.board(),
        "refunds",
        "auto",
        Some("cents <= 20000"),
        "owner",
        "",
        "test",
    )
    .unwrap();
    // The parked run goes on, on its own version: held to its own ceiling.
    leash::answer(&j, "1.1", "approve", None, "owner").unwrap();
    let old = leash::versions::on(&p2, &j).unwrap().expect("kept");
    assert!(matches!(
        at.play(&old, &shop, &j, "parked", 15000),
        Outcome::Done(_)
    ));
    let d = &applied(&j)[0];
    assert_eq!(d["level"], "notify");
    assert_eq!(d["from"], "override");
    assert!(events(&j).iter().any(|e| e["kind"] == "notify.sent"));
    // A new run, on the newest version, goes alone.
    let j2 = at.journal();
    assert!(matches!(
        at.play(&p2, &shop, &j2, "main", 15000),
        Outcome::Done(_)
    ));
    assert_eq!(applied(&j2)[0]["level"], "auto");
    audited(&p2, &j);
}

#[test]
fn a_run_played_again_reads_its_journal_not_the_setting() {
    let at = place("replay");
    let p = at.write(&program("", BOUND));
    let shop = Shop::default();
    // Decided `ask owner`, and waiting.
    let j = at.journal();
    assert!(matches!(
        at.play(&p, &shop, &j, "agentic", 15000),
        Outcome::Waiting
    ));
    // Meanwhile the owner forbids it: that counts from the next call, not
    // for the one already weighed.
    leash::autonomy::set(
        &p.file,
        &at.board(),
        "refunds",
        "never",
        None,
        "owner",
        "",
        "test",
    )
    .unwrap();
    let id = asks(&j)[0]["data"]["id"].as_str().unwrap().to_string();
    leash::answer(&j, &id, "approve", None, "owner").unwrap();
    assert!(matches!(
        at.play(&p, &shop, &j, "agentic", 15000),
        Outcome::Done(_)
    ));
    assert_eq!(shop.sent.lock().unwrap().len(), 1);
    assert_eq!(applied(&j).len(), 1);
    assert_eq!(applied(&j)[0]["level"], "ask owner");
    audited(&p, &j);

    // Played again from its finished journal: no model, no tool, and the
    // board is not read (it is not even there).
    std::fs::remove_file(at.dir.join("runs").join("board.json")).unwrap();
    std::fs::create_dir_all(at.dir.join("runs").join("board.json")).unwrap();
    let turns = *shop.turns.lock().unwrap();
    assert!(matches!(
        at.play(&p, &shop, &j, "agentic", 15000),
        Outcome::Done(_)
    ));
    assert_eq!(*shop.turns.lock().unwrap(), turns);
    assert_eq!(shop.sent.lock().unwrap().len(), 1);
    audited(&p, &j);

    // A new run reads the setting as it is: never.
    std::fs::remove_dir_all(at.dir.join("runs").join("board.json")).unwrap();
    leash::autonomy::set(
        &p.file,
        &at.board(),
        "refunds",
        "never",
        None,
        "owner",
        "",
        "test",
    )
    .unwrap();
    let j = at.journal();
    assert!(matches!(
        at.play(&p, &shop, &j, "agentic", 15000),
        Outcome::Failed(_)
    ));
}

#[test]
fn yes_and_from_now_on() {
    let at = place("always");
    let p = at.write(&program("", BOUND));
    let board = at.board();
    let shop = Shop::default();
    let j = at.journal();
    assert!(matches!(
        at.play(&p, &shop, &j, "main", 15000),
        Outcome::Waiting
    ));
    let id = asks(&j)[0]["data"]["id"].as_str().unwrap().to_string();
    // Only who is asked, and only within the ceiling.
    assert!(leash::autonomy::answer_always(
        &p.file, &board, &j, &id, "approve", None, "clerk", false
    )
    .is_err());
    let err = leash::autonomy::answer_always(
        &p.file,
        &board,
        &j,
        &id,
        "approve",
        Some("cents <= 100"),
        "owner",
        false,
    )
    .unwrap_err();
    assert!(
        err.contains("does not hold for the call you are answering"),
        "{err}"
    );
    let done = leash::autonomy::answer_always(
        &p.file,
        &board,
        &j,
        &id,
        "approve",
        Some("cents <= 20000"),
        "owner",
        false,
    )
    .unwrap();
    assert_eq!(done["version"], 1);
    assert!(matches!(
        at.play(&p, &shop, &j, "main", 15000),
        Outcome::Done(_)
    ));
    let answered = events(&j)
        .into_iter()
        .find(|e| e["kind"] == "ask.answered")
        .unwrap();
    assert_eq!(answered["data"]["value"]["always"], true);
    audited(&p, &j);

    // The next call like it goes alone; one past the ceiling is still asked.
    let j = at.journal();
    assert!(matches!(
        at.play(&p, &shop, &j, "main", 12000),
        Outcome::Done(_)
    ));
    assert_eq!(applied(&j)[0]["level"], "auto");
    let j = at.journal();
    assert!(matches!(
        at.play(&p, &shop, &j, "main", 30000),
        Outcome::Waiting
    ));
    let id = asks(&j)[0]["data"]["id"].as_str().unwrap().to_string();
    // Beyond the ceiling: refused, said why, and the question still open.
    let err =
        leash::autonomy::answer_always(&p.file, &board, &j, &id, "approve", None, "owner", false)
            .unwrap_err();
    assert!(
        err.contains("up to `ask owner` at most") && err.contains("Answer without `always`"),
        "{err}"
    );
    assert_eq!(asks(&j).len(), 1);
    // The opposite: no, and never again for calls like it.
    leash::autonomy::answer_always(&p.file, &board, &j, &id, "reject", None, "owner", false)
        .unwrap();
    assert!(matches!(
        at.play(&p, &shop, &j, "main", 30000),
        Outcome::Failed(_)
    ));
    let j = at.journal();
    let out = at.play(&p, &shop, &j, "main", 40000);
    assert!(
        matches!(&out, Outcome::Failed(m) if m.contains("does not allow")),
        "{out:?}"
    );
    // Other arms are untouched: 150.00 still goes alone, 50.00 still tells.
    let j = at.journal();
    assert!(matches!(
        at.play(&p, &shop, &j, "main", 5000),
        Outcome::Done(_)
    ));
    assert_eq!(applied(&j)[0]["level"], "notify");
    // A question no rule asked has nothing to set.
    let j = at.journal();
    assert!(matches!(
        at.play(&p, &shop, &j, "parked", 100),
        Outcome::Waiting
    ));
    let err =
        leash::autonomy::answer_always(&p.file, &board, &j, "1.1", "approve", None, "owner", false)
            .unwrap_err();
    assert!(err.contains("not asked by a rule"), "{err}");
}

#[test]
fn a_test_sets_a_rule_and_answers_always() {
    let src = format!(
        "{}\n{}",
        program("", BOUND),
        r#"
test "set, then go alone" {
  rule refunds set auto when cents <= 20000
  run main(cents: 15000) as owner
  given open = true
  tool refund returns "ok"
  expect done
  expect rule refunds auto
}

test "out of bounds in a test fails the test" {
  rule letters set auto
  run write() as owner
  given open = true
  tool letter returns "ok"
  expect done
}

test "yes, and from now on, in a test" {
  run main(cents: 15000) as owner
  given open = true
  tool refund returns "ok"
  answer done with approve always
  expect done
  expect rule refunds ask owner
}
"#
    );
    let p = Program::parse(&src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let reports = p.test();
    assert!(reports[0].failures.is_empty(), "{:?}", reports[0].failures);
    assert!(
        reports[1]
            .failures
            .iter()
            .any(|f| f.contains("may not loosen it to `auto`")),
        "{:?}",
        reports[1].failures
    );
    assert!(reports[2].failures.is_empty(), "{:?}", reports[2].failures);
}

#[test]
fn an_agent_proposes_and_a_person_decides() {
    let at = place("propose");
    let p = at.write(&program("", BOUND));
    let board = at.board();
    let shop = Shop::default();
    let j = at.journal();
    assert!(matches!(
        at.play(&p, &shop, &j, "proposer", 0),
        Outcome::Waiting
    ));
    let a = &asks(&j)[0]["data"];
    assert_eq!(a["roles"], json!(["owner"]));
    assert!(a["message"]
        .as_str()
        .unwrap()
        .contains("thirty refunds this month"));
    // Nothing is set while it waits.
    assert_eq!(
        leash::autonomy::show(&p.file, &board)["rules"][0]["version"],
        0
    );
    leash::answer(&j, a["id"].as_str().unwrap(), "approve", None, "owner").unwrap();
    assert!(matches!(
        at.play(&p, &shop, &j, "proposer", 0),
        Outcome::Done(_)
    ));
    let shown = leash::autonomy::show(&p.file, &board);
    let r = &shown["rules"][0];
    assert_eq!(r["version"], 1);
    assert_eq!(r["now"], "notify when cents <= 5000");
    assert_eq!(r["history"][0]["by"], "owner");
    assert_eq!(r["history"][0]["via"], "proposed by a run");
    let said: Vec<Value> = events(&j)
        .into_iter()
        .filter(|e| e["kind"] == "rule.proposed")
        .collect();
    assert_eq!(said.len(), 1);
    assert_eq!(said[0]["data"]["accepted"], true);
    // Played again: nothing is set twice.
    assert!(matches!(
        at.play(&p, &shop, &j, "proposer", 0),
        Outcome::Done(_)
    ));
    assert_eq!(
        leash::autonomy::show(&p.file, &board)["rules"][0]["version"],
        1
    );
    audited(&p, &j);
    // A no sets nothing, and the run goes on.
    let j = at.journal();
    assert!(matches!(
        at.play(&p, &shop, &j, "proposer", 0),
        Outcome::Waiting
    ));
    let id = asks(&j)[0]["data"]["id"].as_str().unwrap().to_string();
    leash::answer(&j, &id, "reject", None, "owner").unwrap();
    assert!(matches!(
        at.play(&p, &shop, &j, "proposer", 0),
        Outcome::Done(_)
    ));
    assert_eq!(
        leash::autonomy::show(&p.file, &board)["rules"][0]["version"],
        1
    );
    audited(&p, &j);
}

/// Two mails of one run, asked for by a clerk who may say yes to all of a
/// run's, and by an owner who may say it for good.
const MAILS: &str = r#"
use roles { owner, clerk }
api desk {
  url: "http://desk.invalid"
  tool send(to: Text, cents: Int) -> Text  once post "/mail" "Sends a mail."
}
policy {
  rule mails for desk.send {
    never when cents > 5000
    ask clerk otherwise, refused skip "Go on without it"
    clerk may change it up to auto in one run when cents <= 1000
    owner may change it up to auto when cents <= 5000
  }
}
workflow two(first: Int = 10, second: Int = 20) -> Text {
  access { run: [owner, clerk]  decide: [owner, clerk] }
  on fail { notify owner "no mail"  abort }
  call send(to: "ana", cents: first) -> one: Text
  call send(to: "bo", cents: second) -> two: Text
  return "{one} {two}"
}
"#;

#[test]
fn yes_for_the_rest_of_this_run() {
    let src = format!(
        "{MAILS}{}",
        r#"
test "one yes for both" {
  run two() as clerk
  tool send returns "sent"
  answer one with approve always this run
  expect done
  expect rule mails auto
}
test "the second is past what the clerk may say for the run" {
  run two(second: 3000) as clerk
  tool send returns "sent"
  answer one with approve always this run
  expect waiting
}
test "a condition of the clerk's own" {
  run two(second: 200) as clerk
  tool send returns "sent"
  answer one with approve always this run when cents <= 100
  answer two with approve
  expect done
}
test "never is not a question" {
  run two(second: 9000) as clerk
  tool send returns "sent"
  answer one with approve always this run
  expect failed "does not allow"
}
test "not for good" {
  run two() as clerk
  tool send returns "sent"
  answer one with approve always
  expect done
}
"#
    );
    let p = Program::parse(&src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let reports = p.test();
    for r in &reports[..4] {
        assert!(r.failures.is_empty(), "{:?}", r.failures);
    }
    // The clerk's line is for one run: the message says how to say that.
    let said = reports[4].failures.join(" ");
    assert!(
        said.contains("`--always run`") && said.contains("up to `auto` in one run"),
        "{said}"
    );
}

#[test]
fn what_is_said_for_one_run_is_on_no_board() {
    let at = place("this_run");
    let p = at.write(MAILS);
    let board = at.board();
    let shop = Shop::default();
    let j = at.journal();
    let play = |j: &str| {
        let engine = Engine::new(&p, shop.clone()).journal(j).board(at.board());
        let run = engine.run(Some("two"), &json!({}), &json!({}), "owner");
        run.unwrap_or_else(|e| panic!("{e}")).outcome
    };
    assert!(matches!(play(&j), Outcome::Waiting));
    let ask = &asks(&j)[0]["data"];
    // The question says how far a yes of its roles may go.
    assert_eq!(ask["context"]["always"], "run", "{ask}");
    assert!(ask["message"].as_str().unwrap().contains("for this run"));
    let id = ask["id"].as_str().unwrap();
    let say = |j: &str, id: &str, this_run| {
        leash::autonomy::answer_always(&p.file, &board, j, id, "approve", None, "clerk", this_run)
    };
    assert!(say(&j, id, false).is_err());
    let done = say(&j, id, true).unwrap();
    assert_eq!(done["to"], "auto for calls under `otherwise`");
    assert!(matches!(play(&j), Outcome::Done(_)));
    let used = applied(&j);
    assert_eq!(
        (&used[0]["level"], &used[1]["level"]),
        (&json!("ask clerk"), &json!("auto"))
    );
    assert_eq!(
        (&used[1]["from"], &used[1]["set_by"]),
        (&json!("run"), &json!("clerk"))
    );
    audited(&p, &j);
    // Another run asks as before, and nothing was set of the rule.
    let shown = leash::autonomy::show(&p.file, &board);
    assert_eq!(shown["rules"][0]["version"], 0, "{shown}");
    let j = at.journal();
    let out = play(&j);
    assert!(matches!(out, Outcome::Waiting), "{out:?}");
    // Tightened by the owner after the clerk spoke: the later word holds.
    let id = asks(&j)[0]["data"]["id"].as_str().unwrap().to_string();
    say(&j, &id, true).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    leash::autonomy::set(&p.file, &board, "mails", "never", None, "owner", "", "test").unwrap();
    let out = play(&j);
    assert!(
        matches!(&out, Outcome::Failed(m) if m.contains("does not allow")),
        "{out:?}"
    );
}

/// Three questions put one after the other over the calls of one turn: the
/// agent took two turns, whatever the number of times its step was played
/// again to go on. `limit turns 3` stopped such a run at its second answer.
#[test]
fn a_turn_read_back_after_an_answer_is_counted_once() {
    let src = r#"
use roles { owner }
agent helper { provider: openai  model: "m"  url: "http://127.0.0.1:1/v1"  on fail { notify owner "x"  abort } }
api shop { url: "http://127.0.0.1:1"
  tool cancel(id: Int) -> Text once post "/cancel/{id}" "Cancels an order." }
policy {
  limit turns 3
  rule cancels for shop.cancel { ask owner otherwise }
}
workflow w() -> Text {
  budget { credits: 3  time: 1h }
  agent: helper
  task a -> reply: Text { goal: "Cancel 1, 2 and 3."  tools: [cancel]  ensure reply.words <= 20 }
  task b -> after: Text { goal: "Go on: {reply}"  ensure after.words <= 20 }
  return after
}
test "three yeses" {
  run w() as owner
  task a calls cancel(id: 1) calls cancel(id: 2) calls cancel(id: 3) returns "Done."
  task b returns "ok"
  tool cancel returns "Cancelled"
  answer a with approve
  answer a with approve
  answer a with approve
  expect result == "ok"
}
"#;
    let p = Program::parse(src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    for r in p.test() {
        assert!(
            r.failures.is_empty(),
            "{}: {}",
            r.name,
            r.failures.join("\n")
        );
    }
}

const SHOP: &str = r#"use roles { owner }
agent desk { provider: openai  url: "http://127.0.0.1:1/v1"  model: "m" }
api shop {
  url: "http://127.0.0.1:1"
  tool refund(order: Int, cents: Int) -> Text once post "/refund" "Refunds an order."
}
session chat by customer { window 10 turns  keep 30d }
policy {
  rule refunds for shop.refund {
    ARMS
    owner may change it up to auto in one run even untrusted
  }
}
main(customer: Text, message: Text) -> Text {
  agent: desk
  task settle -> said: Text {
    goal: "{message}"
    reads: [chat(customer)]
    remembers: chat(customer) { user: message, assistant: said }
    tools: [refund]
    ensure said.words <= 20
  }
  return said
}
"#;

/// A rule that asks a person of some calls, over a tool given to an agent
/// that reads what customers wrote.
#[test]
fn some_calls_go_alone_even_untrusted() {
    let with = |arms: &str| SHOP.replace("ARMS", arms);
    refused(
        &with("ask owner when cents > 500  auto otherwise"),
        "say so on the arm that lets the others go: `auto otherwise even untrusted`",
    );
    refused(
        &with("ask owner when cents > 500  notify when cents > 100 even untrusted  auto otherwise"),
        "`auto otherwise even untrusted`",
    );
    refused(
        &with("notify when cents > 500 even untrusted  auto otherwise even untrusted"),
        "this rule asks nobody",
    );
    refused(
        &with("ask owner otherwise even untrusted"),
        "a person's yes already lets untrusted text through",
    );
    refused(
        &with("auto otherwise even so"),
        "`even` is followed by `untrusted`",
    );
    let src = with("ask owner when cents > 500, refused skip  auto otherwise even untrusted")
        + r#"
test "small ones go, the others are asked about together" {
  run main(customer: "ana", message: "Refund 1, 2, 3 and 4") as owner
  tool refund returns "done"
  task settle calls refund(order: 1, cents: 900) calls refund(order: 2, cents: 100) calls refund(order: 3, cents: 800) calls refund(order: 4, cents: 700) returns "Three of four."
  answer settle with approve
  answer settle with reject "too old"
  answer settle with approve
  expect result == "Three of four."
  expect called refund 3 times
  expect !called refund(order: 3)
  expect event task.attempt_resumed 1 time
}
test "they wait side by side" {
  run main(customer: "ana", message: "Refund 1, 2, 3 and 4") as owner
  tool refund returns "done"
  task settle calls refund(order: 1, cents: 900) calls refund(order: 2, cents: 100) calls refund(order: 3, cents: 800) returns "All."
  expect waiting
  expect event ask.waiting 2 times
  expect !called refund
}
test "one yes for the rest of the run answers those that are open" {
  run main(customer: "ana", message: "Refund 1, 2, 3 and 4") as owner
  tool refund returns "done"
  task settle calls refund(order: 1, cents: 900) calls refund(order: 3, cents: 800) then calls refund(order: 4, cents: 700) returns "All."
  answer settle with approve always this run
  expect result == "All."
  expect called refund 3 times
  expect event ask.waiting 2 times
}
test "and one no" {
  run main(customer: "ana", message: "Refund 1, 2, 3 and 4") as owner
  tool refund returns "done"
  task settle calls refund(order: 1, cents: 900) calls refund(order: 3, cents: 800) returns "None."
  answer settle with reject always this run
  expect result == "None."
  expect !called refund
}
"#;
    let p = Program::parse(&src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    for r in p.test() {
        assert!(r.failures.is_empty(), "{}: {:?}", r.name, r.failures);
    }
}
