//! Policy that attaches to an agent (`policy for support { ... }`), limits
//! over a window of time or a key (`per hour`, `per customer(to)`), and the
//! separation of duties (`not starter`, `quorum 2 of [...]`,
//! `business_hours(...)`): what the compiler refuses, the matrix it prints,
//! what the engine holds each call to, and that a run played again reads the
//! journal and no live counter.

use leash::board::FileBoard;
use leash::host::{open_spec, Call, Host, ToolCall, ToolSpec, Turn, TurnRequest};
use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

const AGENTS: &str = r#"
use roles { owner, finance, clerk }
use context { open }

agent care { provider: http url: "http://agent.invalid" }
agent billing { provider: http url: "http://agent.invalid" }
agent trainee from billing { }

api crm {
  url: "http://crm.invalid"
  tool find(email: Text) -> Text  get "/contacts/{email}"  "Find a contact."
  tool note(email: Text, text: Text) -> Text  post "/contacts/{email}/notes"  "Add a note."
}

api mail {
  url: "http://mail.invalid"
  tool draft(to: Text, text: Text) -> Text  post "/drafts"  "Write a draft."
  tool send(to: Text, text: Text) -> Text  post "/mail"  "Send a message."
}

api shop {
  url: "http://shop.invalid"
  tool refund(order: Text, customer: Text, cents: Int) -> Text  once post "/orders/{order}/refund"  "Refund an order."
}
"#;

fn workflows(agent: &str, tools: &str) -> String {
    format!(
        r#"
workflow go(email: Text = "ana@example.com", cents: Int = 3000) -> Text {{
  agent: {agent}
  access {{ run: [owner, clerk]  decide: [owner, finance] }}
  task work -> said: Text {{
    goal: "Do the work for {{email}}"
    tools: [{tools}]
    ensure said.exists
  }}
  return said
}}
"#
    )
}

fn program(policy: &str, agent: &str, tools: &str) -> String {
    format!("{AGENTS}\n{policy}\n{}", workflows(agent, tools))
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

fn accepted(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")))
}

// ---- what the compiler refuses ----

#[test]
fn a_task_offered_a_tool_its_agent_may_not_use_is_refused() {
    // `allow tools` makes everything else `never`.
    refused(
        &program(
            "policy for care { allow tools [crm.find, mail.draft] }",
            "care",
            "find, send",
        ),
        "agent `care` may perform it: the policy for care allows only [crm.find, mail.draft]",
    );
    // `deny tools`.
    refused(
        &program(
            "policy for billing { deny tools shop.refund }",
            "billing",
            "refund",
        ),
        "the policy for billing denies `shop.refund`",
    );
    // What is allowed is accepted.
    accepted(&program(
        "policy for care { allow tools [crm.find, mail.draft] }",
        "care",
        "find, draft",
    ));
}

#[test]
fn an_agent_that_starts_from_another_has_its_policy() {
    // `trainee from billing`: billing's `deny` holds for it.
    refused(
        &program(
            "policy for billing { deny tools shop.refund }",
            "trainee",
            "refund",
        ),
        "agent `trainee` may perform it",
    );
    // Its own block adds to the base's, never takes off.
    refused(
        &program(
            "policy for billing { deny tools shop.refund }\npolicy for trainee { allow tools [shop.refund] }",
            "trainee",
            "refund",
        ),
        "denies `shop.refund`",
    );
    // What is on the derived agent's block does not hold for its base.
    accepted(&program(
        "policy for trainee { deny tools shop.refund }",
        "billing",
        "refund",
    ));
}

#[test]
fn the_agents_a_task_may_be_handed_up_to_are_looked_at() {
    // `care` is let to refund, but its `escalate to billing` hands the task to
    // an agent that may not.
    let src = AGENTS.replace(
        "agent care { provider: http url: \"http://agent.invalid\" }",
        "agent care {\n  provider: http\n  url: \"http://agent.invalid\"\n  on fail { retry 1  escalate to billing  notify owner \"x\"  abort }\n}",
    );
    refused(
        &format!(
            "{src}\npolicy for billing {{ deny tools shop.refund }}\n{}",
            workflows("care", "refund")
        ),
        "agent `billing` may perform it",
    );
}

#[test]
fn an_agent_handed_to_a_workflow_is_followed() {
    let src = format!(
        r#"{AGENTS}
policy for care {{ deny tools mail.send }}

workflow go(who: Agent) -> Text {{
  agent: who
  access {{ run: [owner] }}
  on fail {{ retry 1  notify owner "x"  abort }}
  task work -> said: Text {{
    goal: "Send it"
    tools: [send]
    ensure said.exists
  }}
  return said
}}

workflow main() -> Text {{
  access {{ run: [owner] }}
  run go(care) -> said
  return said
}}
"#
    );
    refused(&src, "agent `care` may perform it");
    // Handed an agent with no such policy, it is fine.
    accepted(&src.replace("run go(care)", "run go(billing)"));
}

#[test]
fn a_policy_for_an_agent_is_held_to_what_the_program_has() {
    refused(
        &program(
            "policy for ghost { deny tools shop.refund }",
            "care",
            "find",
        ),
        "agent `ghost` is not declared",
    );
    refused(
        &program(
            "policy for care { deny tools shop.nothing }",
            "care",
            "find",
        ),
        "`shop.nothing` matches no declared tool",
    );
    refused(
        &program(
            "policy for care { approve tool_call crm.find by boss }",
            "care",
            "find",
        ),
        "role `boss` is not declared",
    );
    refused(
        &program(
            "policy for care { limit money \"5.00\" USD per day }",
            "care",
            "find",
        ),
        "has no `price` in USD",
    );
}

#[test]
fn the_lines_of_separation_and_windows_are_held_to_what_they_say() {
    refused(
        &program(
            "policy { approve tool_call shop.refund by finance, quorum 1 of [finance] }",
            "billing",
            "refund",
        ),
        "`quorum` is two or more people",
    );
    refused(
        &program(
            "policy { approve tool_call shop.refund by clerk, quorum 2 of [finance, owner] }",
            "billing",
            "refund",
        ),
        "is not one of the roles of the quorum",
    );
    refused(
        &program(
            "policy { approve tool_call shop.refund by finance, not owner }",
            "billing",
            "refund",
        ),
        "`not` is followed by `starter`",
    );
    refused(
        &program(
            "policy { gate tool_call shop.refund { require business_hours(\"Mars/Base\") } }",
            "billing",
            "refund",
        ),
        "is not a time zone",
    );
    refused(
        &program(
            "policy { limit tool_call mail.send to 3 per day per customer(recipient) }",
            "billing",
            "send",
        ),
        "reads `recipient`, which `mail.send` does not take",
    );
    refused(
        &program(
            "policy { limit tool_call mail.send to 3 per fortnight }",
            "billing",
            "send",
        ),
        "`per` takes a window",
    );
    // `business_hours` is for the gates of the policy: elsewhere it is no name.
    refused(
        &format!(
            "{AGENTS}\nworkflow go() -> Text {{\n access {{ run: [owner] }}\n if business_hours(\"UTC\") {{ return \"a\" }}\n return \"b\"\n}}"
        ),
        "business_hours",
    );
    accepted(&program(
        "policy {\n  approve tool_call shop.refund by finance, not starter, quorum 2 of [finance, owner] timeout 4h\n  gate tool_call mail.send { require business_hours(\"Europe/Berlin\", \"08:00\", \"18:00\") }\n  limit tool_call mail.send to 3 per day per customer(to)\n  limit total shop.refund.cents to 50000 per 30d per customer(customer)\n  limit turns 200 per hour\n}",
        "billing",
        "refund",
    ));
}

// ---- the matrix ----

#[test]
fn the_matrix_says_what_each_agent_may_do_with_each_tool() {
    let p = accepted(&program(
        r#"
policy {
  rule refunds for shop.refund {
    auto      when cents <= 2000
    ask owner when cents <= 50000
    never     otherwise
  }
}
policy for care { allow tools [crm.find, mail.draft] }
policy for billing {
  deny tools mail.send
  approve tool_call crm.note by finance
}
"#,
        "care",
        "find",
    ));
    use leash::policy_scope::cell;
    let word = |agent: &str, tool: &str| cell(&p.file, agent, tool).said();
    assert_eq!(word("care", "crm.find"), "auto");
    assert_eq!(word("care", "mail.send"), "never");
    assert_eq!(word("care", "shop.refund"), "never");
    assert_eq!(word("billing", "mail.send"), "never");
    assert_eq!(word("billing", "crm.note"), "ask finance");
    // The program's rule over the call: the loosest and strictest arm.
    assert_eq!(word("billing", "shop.refund"), "auto..never");
    // Derived agents have the base's cells.
    assert_eq!(word("trainee", "mail.send"), "never");
    let shown = leash::policy_scope::show(&p.file).join("\n");
    assert!(shown.contains("agent"), "{shown}");
    assert!(shown.contains("policy for care"), "{shown}");
    assert!(
        shown.contains("allow tools [crm.find, mail.draft]"),
        "{shown}"
    );
}

// ---- what the engine does ----

type Pick = Arc<dyn Fn(&Value) -> (String, Value) + Send + Sync>;

/// An agent that makes one call, then hands in "done".
#[derive(Clone)]
struct Caller {
    pick: Pick,
    sent: Arc<Mutex<Vec<Value>>>,
}

impl Caller {
    fn new(pick: impl Fn(&Value) -> (String, Value) + Send + Sync + 'static) -> Self {
        Caller {
            pick: Arc::new(pick),
            sent: Arc::default(),
        }
    }
}

impl Host for Caller {
    fn turn(&mut self, req: &TurnRequest) -> Result<Turn, String> {
        let (name, args) = if req.turn == 0 {
            (self.pick)(req.scope)
        } else {
            ("submit".to_string(), json!({"said": "done"}))
        };
        Ok(Turn {
            calls: vec![ToolCall {
                id: format!("c{}", req.turn),
                name,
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
    let dir = std::env::temp_dir().join(format!("leash-agentpolicy-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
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
    /// What the board keeps of the counters of windows.
    fn windows(&self) -> Value {
        let text = std::fs::read_to_string(self.dir.join("runs").join("board.json"))
            .unwrap_or_else(|_| "{}".into());
        let doc: Value = serde_json::from_str(&text).unwrap_or(json!({}));
        doc["kept"]["windows"].clone()
    }
}

fn events(j: &str) -> Vec<Value> {
    std::fs::read_to_string(j)
        .unwrap()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

fn of_kind(j: &str, kind: &str) -> Vec<Value> {
    events(j)
        .into_iter()
        .filter(|e| e["kind"] == kind)
        .map(|e| e["data"].clone())
        .collect()
}

fn ctx() -> Value {
    json!({"open": true})
}

/// 2026-03-02 is a Monday; these are moments of that week, in UTC.
const MONDAY_10_BERLIN: u64 = 1_772_442_000_000; // 09:00 UTC, 10:00 in Berlin
const SUNDAY_10_BERLIN: u64 = MONDAY_10_BERLIN - 86_400_000;

fn find_ana() -> Caller {
    Caller::new(|_| ("find".into(), json!({"email": "ana@example.com"})))
}

#[test]
fn the_policy_of_an_agent_is_put_on_the_journal_and_read_back() {
    let pl = place("applied");
    let p = accepted(&program(
        "policy for care { allow tools [crm.find] }",
        "care",
        "find",
    ));
    let j = pl.journal();
    let run = Engine::new(&p, find_ana())
        .journal(&j)
        .board(pl.board())
        .run(Some("go"), &json!({}), &ctx(), "clerk")
        .unwrap();
    assert!(matches!(run.outcome, Outcome::Done(_)), "{:?}", run.outcome);
    let applied = of_kind(&j, "policy.applied");
    assert_eq!(applied.len(), 1, "{applied:?}");
    assert_eq!(applied[0]["agent"], "care");
    assert_eq!(applied[0]["tool"], "crm.find");
    assert_eq!(applied[0]["level"], "auto");
    // Played again: nothing new is written, nothing is called.
    let before = events(&j).len();
    let host = find_ana();
    let sent = host.sent.clone();
    let again = Engine::new(&p, host)
        .journal(&j)
        .board(pl.board())
        .run(Some("go"), &json!({}), &ctx(), "clerk")
        .unwrap();
    assert!(matches!(again.outcome, Outcome::Done(_)));
    assert_eq!(events(&j).len(), before);
    assert!(sent.lock().unwrap().is_empty());
    let a = p.audit(&j).unwrap();
    assert!(a.problems.is_empty(), "{:?}", a.problems);
}

#[test]
fn the_strictest_of_the_program_and_the_agent_holds() {
    let pl = place("strictest");
    // The program lets `crm.find` go; the agent's own rule never does.
    let p = accepted(&program(
        r#"
policy {
  rule open_find for crm.find { auto otherwise }
}
policy for care {
  rule care_find for crm.find { never otherwise }
}
policy for billing {
  rule billing_find for crm.find { auto otherwise }
}
"#,
        "care",
        "find",
    ));
    let j = pl.journal();
    let run = Engine::new(&p, find_ana())
        .journal(&j)
        .board(pl.board())
        .run(Some("go"), &json!({}), &ctx(), "clerk")
        .unwrap();
    assert!(
        matches!(run.outcome, Outcome::Failed(_)),
        "{:?}",
        run.outcome
    );
    assert!(!of_kind(&j, "gate.blocked").is_empty());
    let rules = of_kind(&j, "rule.applied");
    assert_eq!(rules[0]["rule"], "care_find");
    assert_eq!(rules[0]["agent"], "care");
    // The other agent's rule does not speak of this agent's calls; and a
    // looser rule of an agent cannot loosen the program's `never`.
    let p = accepted(&program(
        r#"
policy {
  rule shut_find for crm.find { never otherwise }
}
policy for care {
  rule care_find for crm.find { auto otherwise }
}
"#,
        "care",
        "find",
    ));
    let j = pl.journal();
    let host = find_ana();
    let sent = host.sent.clone();
    let run = Engine::new(&p, host)
        .journal(&j)
        .board(pl.board())
        .run(Some("go"), &json!({}), &ctx(), "clerk")
        .unwrap();
    assert!(
        matches!(run.outcome, Outcome::Failed(_)),
        "{:?}",
        run.outcome
    );
    assert!(sent.lock().unwrap().is_empty());
}

fn loop_program(policy: &str) -> String {
    format!(
        r#"{AGENTS}
{policy}
workflow blast(to: Text, times: Int) -> Text {{
  access {{ run: [owner, clerk]  decide: [owner] }}
  for i in range(1, times) {{
    call send(to: to, text: "hello") -> done: Text
  }}
  return "sent"
}}
"#
    )
}

fn blast(pl: &Place, p: &Program, to: &str, times: i64, ahead_ms: u64) -> (Outcome, String) {
    let j = pl.journal();
    let run = Engine::new(p, Caller::new(|_| ("find".into(), json!({}))))
        .journal(&j)
        .board(pl.board())
        .clock_ahead(ahead_ms)
        .run(
            Some("blast"),
            &json!({"to": to, "times": times}),
            &ctx(),
            "clerk",
        )
        .unwrap();
    (run.outcome, j)
}

#[test]
fn a_limit_over_an_hour_counts_every_run_and_starts_again_with_the_window() {
    let pl = place("hour");
    let p = accepted(&loop_program(
        "policy { limit tool_call mail.send to 3 per hour }",
    ));
    // Two runs share the hour: 2 + 1 are three, the fourth is one too many.
    let (a, _) = blast(&pl, &p, "ana@example.com", 2, 0);
    assert!(matches!(a, Outcome::Done(_)), "{a:?}");
    let (b, jb) = blast(&pl, &p, "bo@example.com", 2, 0);
    let Outcome::Failed(why) = b else {
        panic!("the fourth call of the hour should be refused")
    };
    assert!(
        why.contains("the policy allows 3 call(s) to mail.send per hour"),
        "{why}"
    );
    let w = of_kind(&jb, "limit.window");
    assert_eq!(w.len(), 2, "{w:?}");
    assert_eq!(w[0]["ok"], true);
    assert_eq!(w[1]["ok"], false);
    assert!(w[1]["start"].as_u64().unwrap().is_multiple_of(3_600_000));
    // Two hours later the window is another one.
    let (c, _) = blast(&pl, &p, "bo@example.com", 3, 2 * 3_600_000);
    assert!(matches!(c, Outcome::Done(_)), "{c:?}");
}

/// A sliding window is the hour before each call: a burst across the clock's hour is not twice
/// the limit, and each call leaves the window an hour after it was made.
#[test]
fn a_sliding_window_counts_the_hour_before_each_call() {
    let pl = place("sliding");
    let p = accepted(&loop_program(
        "policy { limit tool_call mail.send to 3 per sliding hour }",
    ));
    let at = |ms: u64, to: &str, times: i64| {
        let j = pl.journal();
        let run = Engine::new(&p, Caller::new(|_| ("find".into(), json!({}))))
            .journal(&j)
            .board(pl.board())
            .clock_at(ms)
            .run(
                Some("blast"),
                &json!({"to": to, "times": times}),
                &ctx(),
                "clerk",
            )
            .unwrap();
        (run.outcome, j)
    };
    // 09:59, then 10:01: two clock hours, one sliding hour.
    let before = MONDAY_10_BERLIN + 59 * 60_000;
    let (a, _) = at(before, "ana@example.com", 3);
    assert!(matches!(a, Outcome::Done(_)), "{a:?}");
    let (b, jb) = at(before + 2 * 60_000, "bo@example.com", 1);
    let Outcome::Failed(why) = b else {
        panic!("a fourth call within the hour should be refused across the clock's hour")
    };
    assert!(
        why.contains("3 call(s) to mail.send per sliding hour: 3 since"),
        "{why}"
    );
    let w = of_kind(&jb, "limit.window");
    assert_eq!(w[0]["start"], before + 2 * 60_000 + 1 - 3_600_000, "{w:?}");
    // An hour and a minute after the first three, they have left.
    let (c, _) = at(before + 61 * 60_000, "bo@example.com", 3);
    assert!(matches!(c, Outcome::Done(_)), "{c:?}");
    let kept = pl.windows();
    let calls = &kept["calls mail.send per sliding hour"]["subjects"][""]["calls"];
    assert_eq!(calls.as_array().map(Vec::len), Some(3), "{kept}");
    // A month is not one length.
    refused(
        &loop_program("policy { limit tool_call mail.send to 3 per sliding month }"),
        "months are not one length",
    );
}

#[test]
fn a_limit_per_key_counts_each_value_apart() {
    let pl = place("key");
    let p = accepted(&loop_program(
        "policy { limit tool_call mail.send to 2 per day per customer(to) }",
    ));
    let (a, _) = blast(&pl, &p, "ana@example.com", 2, 0);
    assert!(matches!(a, Outcome::Done(_)), "{a:?}");
    // Another customer has a count of their own.
    let (b, _) = blast(&pl, &p, "bo@example.com", 2, 0);
    assert!(matches!(b, Outcome::Done(_)), "{b:?}");
    // The first one has had two today.
    let (c, jc) = blast(&pl, &p, "ana@example.com", 1, 0);
    let Outcome::Failed(why) = c else {
        panic!("a third to the same customer should be refused")
    };
    assert!(why.contains("for each customer(to)"), "{why}");
    assert_eq!(
        of_kind(&jc, "limit.window")[0]["subject"],
        "ana@example.com"
    );
}

#[test]
fn a_call_made_again_counts_once_and_a_replay_reads_no_counter() {
    let pl = place("again");
    let p = accepted(&loop_program(
        "policy { limit tool_call mail.send to 2 per hour }",
    ));
    let (a, j) = blast(&pl, &p, "ana@example.com", 2, 0);
    assert!(matches!(a, Outcome::Done(_)), "{a:?}");
    let counted = pl.windows();
    let before = events(&j).len();
    // Played again from the same journal, on a board that has since been
    // filled by another run: nothing is counted, nothing is refused.
    let (full, _) = blast(&pl, &p, "bo@example.com", 1, 0);
    assert!(matches!(full, Outcome::Failed(_)), "the hour is full");
    let again = Engine::new(&p, Caller::new(|_| ("find".into(), json!({}))))
        .journal(&j)
        .board(pl.board())
        .run(
            Some("blast"),
            &json!({"to": "ana@example.com", "times": 2}),
            &ctx(),
            "clerk",
        )
        .unwrap();
    assert!(
        matches!(again.outcome, Outcome::Done(_)),
        "{:?}",
        again.outcome
    );
    assert_eq!(events(&j).len(), before);
    assert_eq!(pl.windows(), counted, "a replay counts nothing");
}

#[test]
fn a_crash_between_the_decision_and_the_call_is_recovered_from_the_journal() {
    let pl = place("crash");
    let p = accepted(&program(
        "policy for care { limit tool_call crm.find to 1 per hour }",
        "care",
        "find",
    ));
    let j = pl.journal();
    let run = Engine::new(&p, find_ana())
        .journal(&j)
        .board(pl.board())
        .run(Some("go"), &json!({}), &ctx(), "clerk")
        .unwrap();
    assert!(matches!(run.outcome, Outcome::Done(_)));
    let was = pl.windows();
    // Cut the journal where the call was about to be made, as a crash would.
    let lines: Vec<String> = std::fs::read_to_string(&j)
        .unwrap()
        .lines()
        .map(String::from)
        .collect();
    let at = lines
        .iter()
        .position(|l| l.contains("\"kind\":\"tool.called\""))
        .unwrap();
    std::fs::write(&j, lines[..at].join("\n") + "\n").unwrap();
    // The hour is used up (by this very call): the run must not be refused by
    // the counter, because the journal says the call passed.
    let run = Engine::new(&p, find_ana())
        .journal(&j)
        .board(pl.board())
        .run(Some("go"), &json!({}), &ctx(), "clerk")
        .unwrap();
    assert!(matches!(run.outcome, Outcome::Done(_)), "{:?}", run.outcome);
    assert_eq!(pl.windows(), was, "still counted once");
    assert_eq!(of_kind(&j, "limit.window").len(), 1);
}

#[test]
fn a_limit_on_a_total_per_customer_over_thirty_days() {
    let pl = place("total");
    let src = format!(
        r#"{AGENTS}
policy {{ limit total shop.refund.cents to 50000 per 30d per customer(customer) }}
workflow pay(customer: Text, cents: Int) -> Text {{
  access {{ run: [owner, clerk]  decide: [owner] }}
  call refund(order: "A-1", customer: customer, cents: cents) -> done: Text
  return done
}}
"#
    );
    let p = accepted(&src);
    let pay = |customer: &str, cents: i64| {
        let j = pl.journal();
        Engine::new(&p, Caller::new(|_| ("find".into(), json!({}))))
            .journal(&j)
            .board(pl.board())
            .run(
                Some("pay"),
                &json!({"customer": customer, "cents": cents}),
                &ctx(),
                "clerk",
            )
            .unwrap()
            .outcome
    };
    assert!(matches!(pay("ana", 30000), Outcome::Done(_)));
    // 300.00 and 300.00 to one customer are past 500.00.
    let Outcome::Failed(why) = pay("ana", 30000) else {
        panic!("past the total")
    };
    assert!(
        why.contains("in all for `cents` of shop.refund per 30d for each customer(customer)"),
        "{why}"
    );
    assert!(matches!(pay("bo", 30000), Outcome::Done(_)));
    assert!(matches!(pay("ana", 20000), Outcome::Done(_)));
}

#[test]
fn an_agents_limit_counts_what_that_agent_does() {
    let pl = place("agentlimit");
    // `care` may find once an hour; the engine's own `call` of the same tool
    // is not the agent's.
    let p = accepted(&program(
        "policy for care { limit tool_call crm.find to 1 per hour }",
        "care",
        "find",
    ));
    let go = |ahead: u64| {
        let j = pl.journal();
        let out = Engine::new(&p, find_ana())
            .journal(&j)
            .board(pl.board())
            .clock_ahead(ahead)
            .run(Some("go"), &json!({}), &ctx(), "clerk")
            .unwrap()
            .outcome;
        (out, j)
    };
    assert!(matches!(go(0).0, Outcome::Done(_)));
    let (second, j) = go(0);
    let Outcome::Failed(why) = second else {
        panic!("the second find of the hour should be refused")
    };
    assert!(
        why.contains("1 call(s) to crm.find per hour by care"),
        "{why}"
    );
    assert!(!of_kind(&j, "gate.blocked").is_empty());
    assert!(matches!(go(2 * 3_600_000).0, Outcome::Done(_)));
}

fn refund_program(policy: &str) -> String {
    format!(
        r#"{AGENTS}
{policy}
workflow refund(order: Text = "A-1", customer: Text = "ana", cents: Int = 3000) -> Text {{
  agent: billing
  access {{ run: [owner, clerk, finance]  decide: [owner, finance] }}
  task settle -> said: Text {{
    goal: "Refund order {{order}}"
    tools: [refund]
    requires: [refund]
    ensure said.exists
  }}
  return said
}}
"#
    )
}

fn refunder() -> Caller {
    Caller::new(|_| {
        (
            "refund".into(),
            json!({"order": "A-1", "customer": "ana", "cents": 3000}),
        )
    })
}

fn pending_ids(j: &str) -> Vec<String> {
    leash::pending(j)
        .unwrap()
        .iter()
        .filter_map(|e| e["data"]["id"].as_str().map(String::from))
        .collect()
}

#[test]
fn the_person_who_started_the_run_cannot_approve_it() {
    let pl = place("starter");
    let p = accepted(&refund_program(
        "policy { approve tool_call shop.refund by finance, not starter }",
    ));
    let j = pl.journal();
    let start = |who: Option<&str>| {
        Engine::new(&p, refunder())
            .starter(who)
            .journal(&j)
            .board(pl.board())
            .run(Some("refund"), &json!({}), &ctx(), "finance")
            .unwrap()
    };
    let run = start(Some("dana"));
    assert!(matches!(run.outcome, Outcome::Waiting), "{:?}", run.outcome);
    let ids = pending_ids(&j);
    assert_eq!(ids.len(), 1, "{ids:?}");
    // The starter, a finance person herself, is refused, with the reason.
    let no = leash::answer_as(&j, &ids[0], "approve", None, "finance", Some("dana")).unwrap_err();
    assert!(
        no.contains("`dana` began this run and may not approve its call"),
        "{no}"
    );
    // The role alone is not the person: without a name, two `finance` are one.
    // Someone else of the same role may.
    leash::answer_as(&j, &ids[0], "approve", None, "finance", Some("erin")).unwrap();
    let run = start(Some("dana"));
    assert!(matches!(run.outcome, Outcome::Done(_)), "{:?}", run.outcome);
    let said = events(&j)
        .into_iter()
        .find(|e| e["kind"] == "ask.answered")
        .unwrap();
    assert_eq!(said["data"]["who"], "erin");
    assert_eq!(said["data"]["by"], "finance");
    // The starter may still say no.
    let j2 = pl.journal();
    let _ = Engine::new(&p, refunder())
        .starter(Some("dana"))
        .journal(&j2)
        .board(pl.board())
        .run(Some("refund"), &json!({}), &ctx(), "finance")
        .unwrap();
    let id = pending_ids(&j2).remove(0);
    leash::answer_as(&j2, &id, "reject", None, "finance", Some("dana")).unwrap();
}

#[test]
fn without_a_name_the_person_is_the_role() {
    let pl = place("role");
    let p = accepted(&refund_program(
        "policy { approve tool_call shop.refund by finance, not starter }",
    ));
    let j = pl.journal();
    // Begun as `finance`, no name: answered as `finance`, no name: the same.
    let _ = Engine::new(&p, refunder())
        .journal(&j)
        .board(pl.board())
        .run(Some("refund"), &json!({}), &ctx(), "finance")
        .unwrap();
    let id = pending_ids(&j).remove(0);
    let no = leash::answer(&j, &id, "approve", None, "finance").unwrap_err();
    assert!(no.contains("began this run"), "{no}");
}

#[test]
fn a_quorum_is_two_different_people() {
    let pl = place("quorum");
    let p = accepted(&refund_program(
        "policy { approve tool_call shop.refund by finance, quorum 2 of [finance, owner] }",
    ));
    let j = pl.journal();
    let play = || {
        Engine::new(&p, refunder())
            .starter(Some("ana"))
            .journal(&j)
            .board(pl.board())
            .run(Some("refund"), &json!({}), &ctx(), "clerk")
            .unwrap()
    };
    assert!(matches!(play().outcome, Outcome::Waiting));
    let first = pending_ids(&j);
    assert_eq!(first.len(), 1);
    assert!(first[0].ends_with("#1"), "{first:?}");
    leash::answer_as(&j, &first[0], "approve", None, "finance", Some("dana")).unwrap();
    // The second seat is put once the first is answered.
    assert!(matches!(play().outcome, Outcome::Waiting));
    let second = pending_ids(&j);
    assert_eq!(second.len(), 1);
    assert!(second[0].ends_with("#2"), "{second:?}");
    // The same person cannot be the second.
    let no =
        leash::answer_as(&j, &second[0], "approve", None, "finance", Some("dana")).unwrap_err();
    assert!(no.contains("`dana` already said yes to this call"), "{no}");
    // Someone of another role can.
    leash::answer_as(&j, &second[0], "approve", None, "owner", Some("omar")).unwrap();
    let run = play();
    assert!(matches!(run.outcome, Outcome::Done(_)), "{:?}", run.outcome);
    let a = p.audit(&j).unwrap();
    assert!(a.problems.is_empty(), "{:?}", a.problems);
}

#[test]
fn a_no_from_one_of_the_quorum_ends_it() {
    let pl = place("quorumno");
    let p = accepted(&refund_program(
        "policy { approve tool_call shop.refund quorum 2 of [finance, owner] }",
    ));
    let j = pl.journal();
    let play = || {
        Engine::new(&p, refunder())
            .journal(&j)
            .board(pl.board())
            .run(Some("refund"), &json!({}), &ctx(), "clerk")
            .unwrap()
    };
    let _ = play();
    let id = pending_ids(&j).remove(0);
    leash::answer_as(&j, &id, "reject", None, "owner", Some("omar")).unwrap();
    let run = play();
    assert!(
        matches!(run.outcome, Outcome::Failed(_)),
        "{:?}",
        run.outcome
    );
}

#[test]
fn an_agents_own_approve_and_the_programs_are_both_asked() {
    let pl = place("both");
    let p = accepted(&refund_program(
        "policy { approve tool_call shop.refund by owner }\npolicy for billing { approve tool_call shop.refund by finance }",
    ));
    let j = pl.journal();
    let play = || {
        Engine::new(&p, refunder())
            .journal(&j)
            .board(pl.board())
            .run(Some("refund"), &json!({}), &ctx(), "clerk")
            .unwrap()
    };
    let _ = play();
    let id = pending_ids(&j).remove(0);
    leash::answer(&j, &id, "approve", None, "owner").unwrap();
    assert!(matches!(play().outcome, Outcome::Waiting));
    let id = pending_ids(&j).remove(0);
    assert!(id.contains("~billing"), "{id}");
    leash::answer(&j, &id, "approve", None, "finance").unwrap();
    assert!(matches!(play().outcome, Outcome::Done(_)));
}

#[test]
fn business_hours_is_read_from_the_clock_the_journal_holds() {
    let pl = place("hours");
    let p = accepted(&refund_program(
        "policy { gate tool_call shop.refund { require business_hours(\"Europe/Berlin\") } }",
    ));
    let play = |j: &str, at: u64| {
        Engine::new(&p, refunder())
            .journal(j)
            .board(pl.board())
            .clock_at(at)
            .run(Some("refund"), &json!({}), &ctx(), "clerk")
            .unwrap()
            .outcome
    };
    // Monday morning, in Berlin: open.
    let open = pl.journal();
    assert!(matches!(play(&open, MONDAY_10_BERLIN), Outcome::Done(_)));
    assert_eq!(of_kind(&open, "clock.read").len(), 1);
    // Sunday: shut, and the task fails on it as on any shut gate.
    let shut = pl.journal();
    assert!(matches!(play(&shut, SUNDAY_10_BERLIN), Outcome::Failed(_)));
    assert!(!of_kind(&shut, "gate.blocked").is_empty());
    // The open run, cut where the call was about to be made and played again
    // on a Sunday, still finds it open: the moment is the journal's.
    let lines: Vec<String> = std::fs::read_to_string(&open)
        .unwrap()
        .lines()
        .map(String::from)
        .collect();
    let at = lines
        .iter()
        .position(|l| l.contains("\"kind\":\"tool.called\""))
        .unwrap();
    std::fs::write(&open, lines[..at].join("\n") + "\n").unwrap();
    assert!(matches!(play(&open, SUNDAY_10_BERLIN), Outcome::Done(_)));
}

/// A holiday shuts a gate that reads `business_hours` on a day it would be open.
#[test]
fn business_hours_knows_the_holidays_it_is_given() {
    let pl = place("holidays");
    let p = accepted(&refund_program(
        "policy { gate tool_call shop.refund { require business_hours(\"Europe/Berlin\", \"09:00\", \"17:00\", holidays: [\"2026-03-02\", \"12-25\"]) } }",
    ));
    let play = |at: u64| {
        Engine::new(&p, refunder())
            .journal(&pl.journal())
            .board(pl.board())
            .clock_at(at)
            .run(Some("refund"), &json!({}), &ctx(), "clerk")
            .unwrap()
            .outcome
    };
    assert!(matches!(play(MONDAY_10_BERLIN), Outcome::Failed(_)));
    assert!(matches!(
        play(MONDAY_10_BERLIN + 86_400_000),
        Outcome::Done(_)
    ));
    refused(
        &refund_program(
            "policy { gate tool_call shop.refund { require business_hours(\"UTC\", holidays: [\"25 December\"]) } }",
        ),
        "is not a day",
    );
}

#[test]
fn the_hours_a_zone_is_open() {
    use leash::policy_scope::{hours_name, open_at};
    let name = hours_name(&["Europe/Berlin".to_string()], &[]).unwrap();
    // Monday 09:00 UTC is 10:00 in Berlin (winter time), 16:30 UTC is 17:30.
    assert_eq!(open_at(&name, MONDAY_10_BERLIN), Some(true));
    assert_eq!(
        open_at(&name, MONDAY_10_BERLIN + 7 * 3_600_000 + 1_800_000),
        Some(false)
    );
    assert_eq!(
        open_at(&name, MONDAY_10_BERLIN - 2 * 3_600_000),
        Some(false)
    );
    assert_eq!(open_at(&name, SUNDAY_10_BERLIN), Some(false));
    // Summer time moves it: 08:00 UTC on 2026-07-06, a Monday, is 10:00.
    let summer = 1_783_324_800_000u64; // 2026-07-06T08:00:00Z
    assert_eq!(open_at(&name, summer), Some(true));
    assert_eq!(
        open_at(&name, summer - 3_600_000),
        Some(true),
        "09:00 is open"
    );
    assert_eq!(open_at(&name, summer - 2 * 3_600_000), Some(false));
    let custom = hours_name(&["UTC".into(), "08:00".into(), "18:00".into()], &[]).unwrap();
    assert_eq!(open_at(&custom, MONDAY_10_BERLIN), Some(true));
    assert!(hours_name(&["UTC".into(), "18:00".into(), "08:00".into()], &[]).is_err());
    // Holidays: one date, or a day of every year; the day before and after are open.
    let shut = hours_name(
        &["Europe/Berlin".to_string()],
        &["2026-03-02".to_string(), "07-06".to_string()],
    )
    .unwrap();
    assert_eq!(open_at(&shut, MONDAY_10_BERLIN), Some(false));
    assert_eq!(open_at(&shut, MONDAY_10_BERLIN + 86_400_000), Some(true));
    assert_eq!(open_at(&shut, summer), Some(false));
    assert_eq!(
        open_at(&shut, summer + 365 * 86_400_000 + 86_400_000),
        Some(true),
        "2027-07-07 is a Wednesday, not the holiday"
    );
    for bad in ["2026-02-30", "12/25", "2026-1-5", "Christmas"] {
        assert!(
            hours_name(&["UTC".into()], &[bad.to_string()]).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn windows_begin_where_they_are_said_to() {
    use leash::ast::Window;
    let monday = MONDAY_10_BERLIN; // 2026-03-02T09:00:00Z
    assert_eq!(Window::Hour.bounds(monday).0, monday);
    assert_eq!(Window::Day.bounds(monday).0, monday - 9 * 3_600_000);
    assert_eq!(Window::Week.bounds(monday).0, monday - 9 * 3_600_000);
    assert_eq!(
        Window::Week.bounds(SUNDAY_10_BERLIN).0,
        monday - 9 * 3_600_000 - 7 * 86_400_000
    );
    // March began on a Sunday: 2026-03-01T00:00:00Z.
    assert_eq!(
        Window::Month.bounds(monday).0,
        monday - 9 * 3_600_000 - 86_400_000
    );
    let (a, b) = Window::Span("30d".into()).bounds(monday);
    assert_eq!(b - a, 30 * 86_400_000);
    assert!(a <= monday && monday < b);
}

#[test]
fn the_agent_policies_example_passes_its_own_tests() {
    let program =
        Program::load("examples/agent-policies").unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let reports = program.test();
    assert_eq!(reports.len(), 6, "examples/agent-policies lost tests");
    for r in reports {
        assert!(
            r.failures.is_empty(),
            "test \"{}\":\n{}",
            r.name,
            r.failures.join("\n")
        );
    }
}

#[test]
fn a_test_scripts_two_different_approvers_and_the_clock() {
    let src = refund_program(
        "policy {\n  approve tool_call shop.refund by finance, not starter, quorum 2 of [finance, owner]\n  gate tool_call shop.refund { require business_hours(\"Europe/Berlin\") }\n}",
    ) + r#"
test "two people say yes, neither the starter" {
  clock "2026-03-02T10:00:00Z"
  given open = true
  run refund() as clerk who ana
  task settle calls refund(order: "A-1", customer: "ana", cents: 3000) returns "refunded"
  tool refund returns "ok"
  answer settle with approve as finance who dana
  answer settle with approve as owner who omar
  expect done
}

test "the starter cannot be one of them" {
  clock "2026-03-02T10:00:00Z"
  given open = true
  run refund() as finance who dana
  task settle calls refund(order: "A-1", customer: "ana", cents: 3000) returns "refunded"
  tool refund returns "ok"
  answer settle with approve as finance who dana
  expect failed
}

test "on a Sunday nothing is asked" {
  clock "2026-03-01T10:00:00Z"
  given open = true
  run refund() as clerk
  task settle calls refund(order: "A-1", customer: "ana", cents: 3000) returns "refunded"
  expect failed
  expect event gate.blocked
}
"#;
    let p = accepted(&src);
    let reports = p.test();
    let by: std::collections::HashMap<_, _> = reports.iter().map(|r| (r.name.clone(), r)).collect();
    assert!(
        by["two people say yes, neither the starter"]
            .failures
            .is_empty(),
        "{:?}",
        by["two people say yes, neither the starter"].failures
    );
    assert!(
        by["on a Sunday nothing is asked"].failures.is_empty(),
        "{:?}",
        by["on a Sunday nothing is asked"].failures
    );
    // The starter's own yes is refused where it is given: the test says so.
    let failures = &by["the starter cannot be one of them"].failures;
    assert!(
        failures
            .iter()
            .any(|f| f.contains("began this run and may not approve")),
        "{failures:?}"
    );
}

#[test]
fn the_audit_says_a_call_that_the_policy_shut_was_made() {
    let pl = place("audit");
    let p = accepted(&program(
        "policy for care { allow tools [crm.find] }",
        "care",
        "find",
    ));
    let j = pl.journal();
    let run = Engine::new(&p, find_ana())
        .journal(&j)
        .board(pl.board())
        .run(Some("go"), &json!({}), &ctx(), "clerk")
        .unwrap();
    assert!(matches!(run.outcome, Outcome::Done(_)));
    assert!(p.audit(&j).unwrap().problems.is_empty());
    // A journal that says the policy held the call to `never`, and shows it
    // was made all the same, is not a run that played its plan.
    let text = std::fs::read_to_string(&j).unwrap();
    std::fs::write(
        &j,
        text.replace("\"level\":\"auto\"", "\"level\":\"never\""),
    )
    .unwrap();
    let a = p.audit(&j).unwrap();
    assert!(
        a.problems.iter().any(|m| m.contains("was held to `never`")),
        "{:?}",
        a.problems
    );
}

#[test]
fn leash_check_and_leash_policy_show_print_the_matrix() {
    let leash = env!("CARGO_BIN_EXE_leash");
    let check = std::process::Command::new(leash)
        .args(["check", "examples/agent-policies"])
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&check.stdout).to_string();
    assert!(check.status.success(), "{out}");
    assert!(
        out.contains("what each agent may do with each tool"),
        "{out}"
    );
    let row = out
        .lines()
        .find(|l| l.trim_start().starts_with("care "))
        .unwrap();
    assert!(row.contains("never"), "{row}");
    let show = std::process::Command::new(leash)
        .args(["policy", "show", "examples/agent-policies"])
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&show.stdout).to_string();
    assert!(show.status.success(), "{out}");
    assert!(out.contains("ask finance+owner"), "{out}");
    assert!(out.contains("policy for billing"), "{out}");
    // A program that says nothing of agents says so.
    let none = std::process::Command::new(leash)
        .args(["policy", "show", "examples/hello"])
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&none.stdout).contains("says nothing of agents"));
}
