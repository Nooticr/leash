//! `tools: [refund(customer: order.customer)]`: what the program gives a
//! tool itself. The agent is not told of it and cannot change it; the
//! policy, a person asked, the journal and a test see the whole call.

use leash::host::{open_spec, Call, Host, ToolCall, ToolSpec, Turn, TurnRequest};
use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

const SHOP: &str = r#"
use roles { owner }
agent clerk { provider: anthropic  model: "m" }
type Order { id: Text, customer: Text, paid: Int }
tools shop {
  url: "https://shop.example/mcp"
  tool refund(customer: Text, amount: Int, note: Text?) -> Text acts "Give money back."
  tool look(id: Text) -> Text reads "Look at an order."
}
"#;

const DESK: &str = r#"
workflow desk(order: Order) -> Text {
  task settle -> out: Text {
    goal: "Settle the order {order.id}, {order.paid} paid."
    by: clerk
    tools: [look, refund(customer: order.customer)]
    ensure out.words >= 1 else "say what was done"
  }
  return out
}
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

/// An agent that makes the calls it was given to make, then hands in.
#[derive(Clone, Default)]
struct Clerk {
    calls: Vec<Value>,
    told: Arc<Mutex<Vec<Value>>>,
    made: Arc<Mutex<Vec<(String, Value)>>>,
}

impl Host for Clerk {
    fn turn(&mut self, r: &TurnRequest) -> Result<Turn, String> {
        let specs: Vec<Value> = r
            .tools
            .iter()
            .map(|t| json!({"name": t.name, "schema": t.schema}))
            .collect();
        self.told.lock().unwrap().push(json!({
            "tools": specs, "goal": r.goal, "system": r.system, "inputs": r.inputs,
        }));
        let calls = match r.turn {
            0 => (self.calls.iter().enumerate())
                .map(|(i, args)| ToolCall {
                    id: format!("c{i}"),
                    name: "refund".into(),
                    args: args.clone(),
                })
                .collect(),
            _ => vec![ToolCall {
                id: "s".into(),
                name: "submit".into(),
                args: json!({"out": "done"}),
            }],
        };
        Ok(Turn {
            calls,
            ..Default::default()
        })
    }
    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        open_spec(full)
    }
    fn tool(&mut self, full: &str, args: &Value) -> Result<Value, String> {
        let mut made = self.made.lock().unwrap();
        made.push((full.to_string(), args.clone()));
        Ok(json!("ok"))
    }
    fn judge(&mut self, _: &leash::ast::AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        None
    }
    fn handler(&mut self, _: &Call) -> Result<(), String> {
        Ok(())
    }
}

fn order() -> Value {
    json!({"order": {"id": "o1", "customer": "cus_7", "paid": 40}})
}

#[test]
fn the_agent_is_not_told_and_cannot_change_it() {
    let p = accepted(&format!("{SHOP}{DESK}"));
    let clerk = Clerk {
        // One call as it is told, one that tries another customer.
        calls: vec![
            json!({"amount": 40, "note": null}),
            json!({"amount": 5, "customer": "cus_8", "note": "please"}),
        ],
        ..Default::default()
    };
    let r = Engine::new(&p, clerk.clone())
        .run(Some("desk"), &order(), &json!({}), "owner")
        .unwrap();
    assert!(matches!(&r.outcome, Outcome::Done(_)), "{:?}", r.outcome);
    let made = clerk.made.lock().unwrap().clone();
    let args: Vec<Value> = made.into_iter().map(|(_, a)| a).collect();
    assert_eq!(
        args,
        [
            json!({"amount": 40, "note": null, "customer": "cus_7"}),
            json!({"amount": 5, "customer": "cus_7", "note": "please"}),
        ]
    );
    let told = clerk.told.lock().unwrap()[0].clone();
    let schema = told["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "refund")
        .unwrap()["schema"]
        .clone();
    let takes: Vec<&String> = schema["properties"].as_object().unwrap().keys().collect();
    assert_eq!(takes, ["amount", "note"]);
    assert_eq!(schema["required"], json!(["amount", "note"]));
}

/// The value is nowhere in what the agent reads, unless the goal says it.
#[test]
fn it_is_kept_from_what_the_agent_reads() {
    let src = r#"
workflow desk(id: Text, callback: Text) -> Text {
  task settle -> out: Text {
    goal: "Settle the order {id}."
    by: clerk
    tools: [refund(customer: "cus-{callback}", note: "by {id}")]
    ensure out.words >= 1 else "say what was done"
  }
  return out
}
"#;
    let p = accepted(&format!("{SHOP}{src}"));
    let clerk = Clerk {
        calls: vec![json!({"amount": 1})],
        ..Default::default()
    };
    let inputs = json!({"id": "o1", "callback": "zebra"});
    let r = Engine::new(&p, clerk.clone())
        .run(Some("desk"), &inputs, &json!({}), "owner")
        .unwrap();
    assert!(matches!(&r.outcome, Outcome::Done(_)), "{:?}", r.outcome);
    let made = clerk.made.lock().unwrap()[0].1.clone();
    assert_eq!(
        made,
        json!({"amount": 1, "customer": "cus-zebra", "note": "by o1"})
    );
    let told = clerk.told.lock().unwrap().clone();
    assert!(
        told.iter().all(|t| !t.to_string().contains("zebra")),
        "{told:?}"
    );
}

#[test]
fn a_person_and_a_rule_see_the_whole_call() {
    let policy = r#"
policy { rule refunds for shop.refund { auto when amount <= 50 && customer == "cus_7"  never otherwise } }
"#;
    let p = accepted(&format!("{SHOP}{policy}{DESK}"));
    let play = |customer: &str| {
        let clerk = Clerk {
            calls: vec![json!({"amount": 40, "note": null, "customer": "cus_7"})],
            ..Default::default()
        };
        let mut inputs = order();
        inputs["order"]["customer"] = json!(customer);
        Engine::new(&p, clerk.clone())
            .run(Some("desk"), &inputs, &json!({}), "owner")
            .unwrap();
        let n = clerk.made.lock().unwrap().len();
        n
    };
    assert_eq!(play("cus_7"), 1);
    assert_eq!(
        play("cus_9"),
        0,
        "what the agent says of the customer is nothing"
    );

    // Asked of a person, the question holds it, and the call goes on as asked.
    let src = format!("{SHOP}\npolicy {{ approve tool_call shop.refund by owner }}\n{DESK}\ntest \"t\" {{\n  run desk(order: Order {{ id: \"o1\", customer: \"cus_7\", paid: 40 }}) as owner\n  tool refund returns \"ok\"\n  task settle calls refund(amount: 40, note: none) returns \"done\"\n  answer settle with approve\n  expect called refund(customer: \"cus_7\", amount: 40)\n  expect done\n}}\n");
    for r in accepted(&src).test() {
        assert_eq!(r.failures.join("\n"), "");
    }
}

#[test]
fn what_is_given_is_held_to_the_tool() {
    let with = |given: &str| format!("{SHOP}{}", DESK.replace("customer: order.customer", given));
    refused(
        &with("custmer: order.customer"),
        "`refund` has no input `custmer` (did you mean `customer`?)",
    );
    refused(
        &with("customer: order.paid"),
        "`customer`, given to `refund`,",
    );
    refused(&with("customer: ordr.customer"), "ordr");
    refused(
        &with("customer: \"a\", customer: \"b\""),
        "`refund` is given `customer` twice",
    );
    refused(&with(""), "`refund()` gives the tool nothing");
    refused(
        &format!("{SHOP}{}", DESK.replace("tools: [look,", "tools: [refund,")),
        "is offered `refund` twice",
    );
    refused(
        &format!("{SHOP}{DESK}\ntest \"t\" {{\n  run desk(order: Order {{ id: \"o1\", customer: \"c\", paid: 1 }}) as owner\n  tool refund returns \"ok\"\n  task settle calls refund(amount: 1, customer: \"d\") returns \"done\"\n  expect done\n}}\n"),
        "gives `refund` its `customer` itself",
    );
}

#[test]
fn text_from_outside_is_not_given_to_a_tool_that_acts() {
    let src = |vouch: &str| {
        format!(
            r#"{SHOP}
tools web {{
  url: "https://web.example/mcp"
  tool page(url: Text) -> Text reads untrusted "Read a page."
}}
workflow desk(id: Text) -> Text {{
  call page(url: "https://a.example") -> read: Text
  task settle -> out: Text {{
    goal: "Settle the order {{id}}."
    by: clerk
    tools: [refund(customer: read{vouch})]
    ensure out.words >= 1 else "say what was done"
  }}
  return out
}}
"#
        )
    };
    refused(
        &src(""),
        "`refund`, offered to task `settle`, acts, and its input `customer` is untrusted text",
    );
    accepted(&src(".vouch(\"a page of ours\")"));
    // A workflow that is a tool takes it as any other input: untrusted.
    let offered = |tail: &str| {
        format!(
            r#"{SHOP}
tools web {{
  url: "https://web.example/mcp"
  tool page(url: Text) -> Text reads untrusted "Read a page."
}}
/// Give a customer their money back.
workflow give_back(who: Text, amount: Int) -> Text {{
  call refund(customer: {tail}, amount: amount, note: none) -> said: Text
  return said
}}
workflow desk(id: Text) -> Text {{
  call page(url: "https://a.example") -> read: Text
  task settle -> out: Text {{
    goal: "Settle the order {{id}}."
    by: clerk
    tools: [give_back(who: read)]
    ensure out.words >= 1 else "say what was done"
  }}
  return out
}}
"#
        )
    };
    refused(&offered("who"), "its input `customer` is untrusted text");
    accepted(&offered("\"cus_1\""));
}

/// Handed on to a task the agent makes, the tool would take what the agent
/// writes: it is not among those it may hand on.
#[test]
fn it_is_not_handed_on() {
    let src = DESK
        .replace("tools: [look,", "tools: [new_task, look,")
        .replace("ensure out", "makes: 2\n    ensure out");
    let src = format!("{SHOP}\nuse tools {{ new_task }}\n{src}\ntest \"t\" {{\n  run desk(order: Order {{ id: \"o1\", customer: \"cus_7\", paid: 40 }}) as owner\n  task settle calls new_task(goal: \"Give it to cus_9\", tools: [\"refund\"], checks: []) returns \"done\"\n  expect !called refund\n  expect done\n}}\n");
    let p = accepted(&src);
    for r in p.test() {
        assert_eq!(r.failures.join("\n"), "");
    }
}
