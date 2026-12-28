//! `budget { cost: 0.50 USD }`: the most a workflow may spend on models
//! (SPEC §7, *Limits on a run*).

use leash::ast::AgentDecl;
use leash::host::{open_spec, Call, Host, ToolCall, ToolSpec, Turn, TurnRequest};
use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

/// A turn of `a` (100,000 tokens in) costs 0.10 USD, and one of `b` half.
const HEAD: &str = r#"use roles { owner }
agent a { provider: http url: "http://a.invalid" price { input: "1.00" output: "1.00" currency: USD } }
agent b { provider: http url: "http://b.invalid" price { input: "0.50" output: "1.00" currency: USD } }
"#;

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

/// A model that hands in the same good text each time, a judge that says yes,
/// and who was asked.
#[derive(Clone, Default)]
struct Paid(Arc<Mutex<Vec<String>>>);

impl Paid {
    fn asked(&self) -> Vec<String> {
        self.0.lock().unwrap().clone()
    }
}

impl Host for Paid {
    fn turn(&mut self, r: &TurnRequest) -> Result<Turn, String> {
        self.0.lock().unwrap().push(r.agent.name.clone());
        Ok(Turn {
            calls: vec![ToolCall {
                id: "1".into(),
                name: "submit".into(),
                args: json!({"x": "good", "y": "good"}),
            }],
            input_tokens: 100_000,
            ..Turn::default()
        })
    }
    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        open_spec(full)
    }
    fn tool(&mut self, _: &str, _: &Value) -> Result<Value, String> {
        Err("no tool here".into())
    }
    fn judge(&mut self, j: &AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        self.0.lock().unwrap().push(format!("judge {}", j.name));
        Some(true)
    }
    fn judge_tokens(&mut self) -> (u64, u64) {
        (100_000, 0)
    }
    fn handler(&mut self, _: &Call) -> Result<(), String> {
        Ok(())
    }
}

fn journal(name: &str) -> String {
    let dir = std::env::temp_dir().join(format!("leash-budget-money-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let j = dir.join(format!("{name}.jsonl"));
    let _ = std::fs::remove_file(&j);
    j.to_string_lossy().into_owned()
}

fn play(name: &str, src: &str, inputs: Value) -> (Outcome, Vec<String>) {
    let p = accepted(src);
    let host = Paid::default();
    let out = Engine::new(&p, host.clone())
        .journal(&journal(name))
        .run(None, &inputs, &json!({}), "owner")
        .unwrap();
    (out.outcome, host.asked())
}

/// One after the other: `n` tasks of `agent`, under `budget`.
fn tasks(budget: &str, n: usize) -> String {
    format!(
        r#"{HEAD}
main(most: Money = 1.00 USD) -> Text {{
  agent: a
  budget {{ {budget} }}
  on fail {{ notify owner "stopped" abort }}
  let all = for i in range(1, {n}) {{ task t -> x: Text {{ goal: "g {{i}}" ensure x.len > 0 }} yield x }}
  return "{{all.len}} done"
}}
"#
    )
}

fn most(amount: &str) -> Value {
    json!({"most": leash::money::Money::parse(amount).unwrap().value()})
}

fn failed(out: &Outcome, why: &str) {
    assert!(
        matches!(out, Outcome::Failed(m) if m.contains(why)),
        "not failed for `{why}`: {out:?}"
    );
}

#[test]
fn the_next_turn_is_not_taken_once_it_is_spent() {
    let (out, asked) = play("spent", &tasks("cost: 0.25 USD", 5), json!({}));
    // 0.10, 0.20, 0.30: the third is begun below the limit, and is not cut.
    assert_eq!(asked.len(), 3);
    failed(
        &out,
        "budget exceeded: the workflow's budget of 0.25 USD is spent",
    );
    // As much as is needed is enough.
    let (out, asked) = play("enough", &tasks("cost: 0.50 USD", 5), json!({}));
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    assert_eq!(asked.len(), 5);
    // Beside the others: the first one reached stops it.
    let (out, asked) = play("both", &tasks("credits: 2 cost: 0.50 USD", 5), json!({}));
    assert_eq!(asked.len(), 2);
    failed(&out, "the workflow's credits are spent");
}

/// Finer than a cent, which is what a run of a small model costs.
#[test]
fn an_amount_may_be_less_than_a_cent() {
    let src = tasks("cost: 0.005 USD", 3);
    let (out, asked) = play("fine", &src, json!({}));
    assert_eq!(asked.len(), 1);
    failed(&out, "the workflow's budget of 0.005 USD is spent");
    let (_, asked) = play("quoted", &tasks("cost: \"0.15\" USD", 3), json!({}));
    assert_eq!(asked.len(), 2);
}

#[test]
fn it_may_be_worked_out_from_the_inputs() {
    let src = tasks("cost: most", 5);
    let (out, asked) = play("worked", &src, most("0.15 USD"));
    assert_eq!(asked.len(), 2);
    failed(&out, "the workflow's budget of 0.15 USD is spent");
    let (out, asked) = play("worked-half", &tasks("cost: most * 2", 5), most("0.10 USD"));
    assert_eq!(asked.len(), 2);
    failed(&out, "the workflow's budget of 0.20 USD is spent");
    let (out, _) = play("worked-default", &src, json!({}));
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    // An amount that says nothing, and one in a money nobody is paid in.
    let (out, asked) = play("nothing", &src, most("0 USD"));
    assert_eq!(asked.len(), 0);
    failed(&out, "it comes to 0.00 USD, and is an amount above zero");
    let (out, asked) = play("other", &src, most("1.00 EUR"));
    assert_eq!(asked.len(), 0);
    failed(&out, "agent `a` has no `price` in EUR");
}

/// Each workflow has its own, and what one spends is spent of those around
/// it: a caller's too.
#[test]
fn what_a_workflow_it_runs_spends_is_spent_of_both() {
    let src = |outer: &str, inner: &str| {
        format!(
            r#"{HEAD}
main() -> Text {{
  budget {{ cost: {outer} }}
  let all = for i in range(1, 4) {{ run one(i) -> w  yield w }}
  return "{{all.len}} done"
}}
workflow one(i: Int) -> Text {{
  agent: a
  budget {{ cost: {inner} }}
  on fail {{ notify owner "stopped" abort }}
  task t -> x: Text {{ goal: "g {{i}}" ensure x.len > 0 }}
  task u -> y: Text {{ goal: "h {{i}}" ensure y.len > 0 }}
  return x
}}
"#
        )
    };
    // Each run of `one` has 0.20 of its own, and spends it.
    let (out, asked) = play("own", &src("1.00 USD", "0.20 USD"), json!({}));
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    assert_eq!(asked.len(), 8);
    let (out, asked) = play("inner", &src("1.00 USD", "0.10 USD"), json!({}));
    assert_eq!(asked.len(), 1);
    failed(&out, "budget of 0.10 USD is spent");
    let (out, asked) = play("outer", &src("0.45 USD", "0.20 USD"), json!({}));
    assert_eq!(asked.len(), 5);
    failed(&out, "budget of 0.45 USD is spent");
}

/// A judge's turn is paid for like another.
#[test]
fn a_judge_is_paid_out_of_it() {
    let src = |cost: &str| {
        format!(
            r#"{HEAD}
main() -> Text {{
  agent: a
  budget {{ cost: {cost} }}
  on fail {{ notify owner "stopped" abort }}
  task t -> x: Text {{ goal: "g" ensure x.len > 0 ensure judge by b "kind?" }}
  task u -> y: Text {{ goal: "h" ensure y.len > 0 }}
  return y
}}
"#
        )
    };
    let (out, asked) = play("judged", &src("0.15 USD"), json!({}));
    assert_eq!(asked, ["a", "judge b"]);
    failed(&out, "budget of 0.15 USD is spent");
    let (out, asked) = play("judged-enough", &src("0.16 USD"), json!({}));
    assert_eq!(asked, ["a", "judge b", "a"]);
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
}

/// A run gone on with counts what was spent before it was parked, and a turn
/// read back from its journal costs nothing again.
#[test]
fn what_was_spent_is_spent_when_a_run_goes_on() {
    let p = accepted(&format!(
        r#"{HEAD}
main() -> Text {{
  agent: a
  budget {{ cost: 0.20 USD }}
  on fail {{ notify owner "stopped" abort }}
  task t -> x: Text {{ goal: "g" ensure x.len > 0 }}
  ask owner -> go: Bool {{ label: "Go on?" show: x }}
  if !go {{ return "stopped" }}
  let all = for i in range(1, 3) {{ task u -> y: Text {{ goal: "h {{i}}" ensure y.len > 0 }} yield y }}
  return "{{all.len}} done"
}}
"#
    ));
    let j = journal("parked");
    let host = Paid::default();
    let play = || {
        let e = Engine::new(&p, host.clone()).journal(&j);
        e.run(None, &json!({}), &json!({}), "owner")
            .unwrap()
            .outcome
    };
    assert!(matches!(play(), Outcome::Waiting));
    assert!(matches!(play(), Outcome::Waiting));
    assert_eq!(host.asked().len(), 1);
    let id = leash::pending(&j).unwrap()[0]["data"]["id"].clone();
    leash::answer(
        &j,
        id.as_str().unwrap(),
        "provide",
        Some(json!(true)),
        "owner",
    )
    .unwrap();
    failed(&play(), "budget of 0.20 USD is spent");
    assert_eq!(host.asked().len(), 2);
}

/// What is spent stops the run, not one item of a loop that goes on without
/// those it loses.
#[test]
fn an_item_does_not_set_it_aside() {
    let src = tasks("cost: 0.15 USD", 6).replace(
        "for i in range(1, 6) {",
        "for i in range(1, 6) isolated as _lost {",
    );
    let (out, asked) = play("isolated", &src, json!({}));
    assert_eq!(asked.len(), 2);
    failed(&out, "budget of 0.15 USD is spent");
}

#[test]
fn it_is_refused_where_it_could_not_be_counted() {
    let free = r#"agent free { provider: http url: "http://f.invalid" }
agent euro { provider: http url: "http://e.invalid" price { input: "1.00" output: "1.00" currency: EUR } }
"#;
    let with = |cost: &str, agent: &str| {
        format!(
            r#"{HEAD}{free}
main(most: Money, n: Int) -> Text {{
  agent: a
  budget {{ {cost} }}
  on fail {{ notify owner "stopped" abort }}
  task t -> x: Text {{ goal: "g" ensure x.len > 0 }}
  run other(n) -> y
  return x + y
}}
workflow other(n: Int) -> Text {{
  agent: {agent}
  on fail {{ notify owner "stopped" abort }}
  task t -> x: Text {{ goal: "g {{n}}" ensure x.len > 0 }}
  return x
}}
"#
        )
    };
    // An agent of the program that the workflow does not ask says nothing.
    accepted(&with("cost: 0.50 USD", "b"));
    accepted(&with("cost: most", "b"));
    accepted(&with("cost: 0.10 USD * n", "b"));
    refused(
        &with("cost: 0.50 USD", "free"),
        "line 9: the budget of `main`: agent `free` has no `price`: what it spends would escape `cost: 0.50 USD`",
    );
    refused(&with("cost: most", "free"), "agent `free` has no `price`");
    refused(
        &with("cost: 0.50 USD", "euro"),
        "agent `euro` is paid in EUR, and `cost: 0.50 USD` counts USD",
    );
    refused(
        &with("cost: most", "euro"),
        "agent `a` is paid in USD and `euro` in EUR: a budget counts one currency",
    );
    // A run of its own has a budget of its own.
    accepted(
        &with("cost: 0.50 USD", "free")
            .replace("run other(n) -> y", "let y = \"\"  spawn other(n)"),
    );
    for (cost, why) in [
        (
            "cost: 0.50",
            "`cost: 0.50` says no currency: `cost: 0.50 USD`",
        ),
        ("cost: 0 USD", "it is an amount above zero"),
        ("cost: 0.0000001 USD", "six decimals at most"),
        ("cost: 5 USX", "`USX` is no currency"),
        ("cost: n", "the `cost` of a budget"),
        ("cost: missing", "missing"),
        (
            "money: 0.50 USD",
            "a budget has no `money`: the most it may spend on models is its `cost`",
        ),
        (
            "tokens: 5000",
            "tokens are limited for a whole run, by the policy",
        ),
        (
            "rounds: 3",
            "budget takes `credits: <number>`, `time: <duration>` and `cost: <amount>`",
        ),
    ] {
        refused(&with(cost, "b"), why);
    }
}

fn plays(src: &str) {
    for r in accepted(src).test() {
        assert_eq!(r.failures.join("\n"), "", "test \"{}\"", r.name);
    }
}

/// `costs 0.04 USD`: what a turn of a test costs, for a budget and for the
/// policy.
#[test]
fn a_test_says_what_a_turn_costs() {
    let src = |limit: &str, test: &str| {
        let (budget, policy) = match limit.starts_with("budget") {
            true => (limit, String::new()),
            false => ("", format!("policy {{ {limit} }}")),
        };
        format!(
            r#"{HEAD}{policy}
api kb {{ url: "http://kb.invalid" tool find(q: Text) -> Text get "/find" "Finds." }}
main() -> Text {{
  agent: a
  {budget}
  on fail {{ notify owner "stopped" abort }}
  task t -> x: Text {{ goal: "g" tools: [find] ensure x.len > 0 }}
  task u -> y: Text {{ goal: "h {{x}}" ensure y.len > 0 }}
  return y
}}
test "it" {{
  run main() as owner
  tool find returns "found"
  task u returns "no"
{test}
}}
"#
        )
    };
    let spent = r#"  task t costs 0.04 USD calls find(q: "a") then costs 0.05 USD calls find(q: "b") then costs 0.02 USD returns "yes""#;
    let under = r#"  task t calls find(q: "a") costs 0.04 USD then calls find(q: "b") costs 0.05 USD returns "yes""#;
    for (limit, why) in [
        (
            "budget { cost: 0.10 USD }",
            "the workflow's budget of 0.10 USD is spent",
        ),
        (
            "limit money \"0.10\" USD",
            "the policy allows 0.10 USD per run",
        ),
    ] {
        plays(&src(
            limit,
            &format!("{spent}\n  expect failed \"{why}\"\n  expect called find 2 times"),
        ));
        // Two turns, and what is said of them is of the first.
        plays(&src(limit, &format!("{under}\n  expect result == \"no\"")));
    }
    // What a run would not count.
    let odd = src(
        "budget { cost: 0.10 USD }",
        "  task t costs 0.04 EUR returns \"yes\"\n  expect result == \"no\"",
    );
    let said = accepted(&odd).test()[0].failures.join("\n");
    assert!(said.contains("`task t` costs 0.04 EUR, and agent `a` has no `price` in EUR: a run counts nothing of it"), "{said}");
    for (line, why) in [
        (
            "task t costs 0.10 returns \"x\"",
            "`costs 0.10` says no currency: `costs 0.10 USD`",
        ),
        (
            "task t costs n returns \"x\"",
            "`costs` is followed by an amount written out",
        ),
        (
            "task t costs 0.1 USD fails \"529\"",
            "a model that did not answer is not paid",
        ),
        (
            "task t costs 0.1 USD costs 0.2 USD returns \"x\"",
            "what a turn costs is said once",
        ),
        (
            "tool find costs 0.1 USD returns \"x\"",
            "`costs` is said of a `task`",
        ),
    ] {
        refused(
            &src(
                "budget { cost: 0.10 USD }",
                &format!("  {line}\n  expect done"),
            ),
            why,
        );
    }
}

/// On the plan, as its other limits are.
#[test]
fn the_plan_says_it() {
    let p = accepted(&tasks("cost: 0.50 USD", 2));
    let plan = leash::plan::render(&p.file, p.file.workflow("main").unwrap());
    assert!(plan.contains("cost=0.50 USD"), "{plan}");
}
