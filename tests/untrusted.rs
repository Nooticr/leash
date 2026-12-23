//! Text that someone outside the program wrote, and the tools that act.
//!
//! A program marks what it does not trust (an input, a field of a type, what
//! a tool answers) and what acts (`acts`, `once`, a `post`). The compiler
//! then follows the text through the program and refuses, before anything
//! runs, a tool that acts being handed it, or a task that reads it being
//! offered such a tool. A tool's `require`s hold the arguments of every call
//! to what the program allows, whoever makes it.

use leash::host::{open_spec, Call, Host, ToolCall, ToolSpec, Turn, TurnRequest};
use leash::{Engine, Outcome, Program, Value};
use serde_json::json;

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

fn accepted(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")))
}

fn plays(src: &str) {
    let p = accepted(src);
    let reports = p.test();
    assert!(!reports.is_empty(), "no test block in:\n{src}");
    for r in reports {
        assert!(
            r.failures.is_empty(),
            "test \"{}\":\n{}",
            r.name,
            r.failures.join("\n")
        );
    }
}

/// An inbox, a model, a tool that answers a page and tools that act. `BODY`
/// is the workflow's steps.
fn desk(body: &str) -> String {
    format!(
        r#"
agent a {{ provider: http url: "http://agent.invalid" }}
use roles {{ owner }}
type Verdict = "refund" | "none"
type Mail {{ id: Text, from: Text, body: Text untrusted }}
api crm {{
  url: "https://crm.example"
  tool next() -> Mail get "/next" "The next mail."
  tool find(id: Text) -> Text get "/find/{{id}}" "Find a customer."
  tool send(to: Text, body: Text) -> Text once post "/send" "Send a reply."
  tool search(q: Text) -> Text reads post "/search" "Search the notes."
}}
tools web {{
  tool fetch(url: Text) -> Text untrusted "Read a page."
  tool notify_ops(text: Text) -> Text acts "Tell the operators."
}}
workflow main() -> Text {{
  agent: a
  on fail {{ retry 0 then notify owner "x" then abort }}
{body}
}}
"#
    )
}

const READ: &str = r#"
  call next() -> mail: Mail
  task draft -> reply: Text {
    goal: "Write a reply to: {mail.body}"
    ensure reply.words >= 3
  }
  task judge -> verdict: Verdict {
    goal: "Does this ask for a refund? {mail.body}"
    unchecked: ok
  }
"#;

// ---------------------------------------------------------------- the data

#[test]
fn text_from_outside_is_refused_as_an_input_of_a_tool_that_acts() {
    let p = desk(&format!(
        "{READ}\n  call send(to: mail.from, body: reply) -> sent: Text\n  return sent"
    ));
    refused(
        &p,
        "`call send` acts, and its input `body` is untrusted text",
    );
    // It says where the text came in, and how it got there.
    refused(&p, "the result `reply` of task `draft`");
    refused(&p, "the field `body` of `Mail`, marked untrusted");
    // And what to do about it.
    refused(&p, "approve tool_call crm.send by <role>");
}

#[test]
fn only_what_the_type_marks_is_untrusted() {
    // `mail.from` is not marked: the address of the mail is the system's.
    accepted(&desk(&format!(
        "{READ}\n  call send(to: mail.from, body: \"Thank you\") -> sent: Text\n  return sent"
    )));
    // The same field, read from the record: marked.
    refused(
        &desk(&format!(
            "{READ}\n  call send(to: mail.from, body: mail.body) -> sent: Text\n  return sent"
        )),
        "its input `body` is untrusted",
    );
    // A record that holds a marked field is marked as a whole when it is
    // handed on whole.
    refused(
        &desk(
            r#"
  call next() -> mail: Mail
  call send(to: "a@b.c", body: "{mail}") -> sent: Text
  return sent"#,
        ),
        "its input `body` is untrusted",
    );
}

#[test]
fn a_field_marked_in_one_type_is_not_marked_in_another_of_the_same_name() {
    // `Mail.body` is marked; `Note.body` is not. A list of notes run through
    // `unique_by`, `take_while` or `skip_while` keeps its type, so its
    // `body` is the note's, not any type's that marks a field so named.
    for pick in [
        "unique_by(n => n.id)",
        "take_while(n => n.id != \"\")",
        "skip_while(n => n.id == \"\")",
    ] {
        let src = desk(&format!(
            r#"
  call next() -> mail: Mail
  let notes = [Note {{ id: "1", body: "Call back" }}, Note {{ id: "2", body: "Ship it" }}]
  call send(to: mail.from, body: notes.{pick}.map(n => n.body).join(", ")) -> sent: Text
  return sent"#
        ))
        .replace(
            "type Mail {",
            "type Note { id: Text, body: Text }\ntype Mail {",
        );
        accepted(&src);
    }
    // The marked one stays marked, read the same way.
    refused(
        &desk(
            r#"
  call next() -> mail: Mail
  call send(to: "a@b.c", body: [mail].unique_by(m => m.id).map(m => m.body).join(", ")) -> sent: Text
  return sent"#,
        ),
        "its input `body` is untrusted",
    );
}

#[test]
fn a_value_that_can_only_be_one_the_program_wrote_is_not_untrusted() {
    // The verdict was made by a model that read the mail. It is one of two
    // words, so it cannot carry an order.
    accepted(&desk(&format!(
        "{READ}\n  call send(to: mail.from, body: verdict) -> sent: Text\n  return sent"
    )));
    // Neither can what the program picks with it.
    accepted(&desk(&format!(
        "{READ}\n  let answer = if verdict == \"refund\" {{ \"We will refund you.\" }} else {{ \"We cannot refund you.\" }}\n  call send(to: mail.from, body: answer) -> sent: Text\n  return sent"
    )));
    accepted(&desk(&format!(
        "{READ}\n  let answer = match verdict {{ \"refund\" => \"We will refund you.\"  _ => \"No.\" }}\n  call send(to: mail.from, body: answer) -> sent: Text\n  return sent"
    )));
    // A condition read from the text is a yes or a no.
    accepted(&desk(&format!(
        "{READ}\n  let angry = mail.body.contains(\"refund\")\n  let answer = if angry {{ \"Sorry\" }} else {{ \"Hello\" }}\n  call send(to: mail.from, body: answer) -> sent: Text\n  return sent"
    )));
    // A task whose result is a `Bool`, or a record of them, is as closed.
    accepted(
        &desk(
            r#"
  call next() -> mail: Mail
  task asks -> flags: Flags {
    goal: "Read it: {mail.body}"
    unchecked: ok
  }
  let line = if flags.refund { "ok" } else { "no" }
  call send(to: mail.from, body: line) -> sent: Text
  return sent"#,
        )
        .replace(
            "type Verdict",
            "type Flags { refund: Bool, angry: Bool }\ntype Verdict",
        ),
    );
    // A text held to one of a few when the run gets there is one of them, or
    // the run stops there.
    accepted(&desk(&format!(
        "{READ}\n  let held: Verdict = mail.body\n  call send(to: mail.from, body: held) -> sent: Text\n  return sent"
    )));
    // A text is not.
    refused(
        &desk(&format!(
            "{READ}\n  let answer = \"{{reply}}!\"\n  call send(to: mail.from, body: answer) -> sent: Text\n  return sent"
        )),
        "its input `body` is untrusted",
    );
}

#[test]
fn a_value_picked_from_the_programs_own_is_the_programs() {
    // The text only says which of the customers the program already holds.
    accepted(&desk(
        r#"
  call next() -> mail: Mail
  let people = ["ana@example.org", "bob@example.org"]
  let to = people.find(p => mail.body.contains(p))
  call send(to: to ?? "ops@example.org", body: "Hello") -> sent: Text
  return sent"#,
    ));
    // Cut from it, it is its.
    refused(
        &desk(
            r#"
  call next() -> mail: Mail
  let to = mail.body.split(" ").at(1)
  call send(to: to, body: "Hello") -> sent: Text
  return sent"#,
        ),
        "its input `to` is untrusted",
    );
}

#[test]
fn a_person_or_a_reason_lets_it_through_and_a_reason_has_to_be_one() {
    let leaks =
        format!("{READ}\n  call send(to: mail.from, body: reply) -> sent: Text\n  return sent");
    // A person says yes to each call.
    accepted(&format!(
        "{}\npolicy {{ approve tool_call crm.send by owner }}\n",
        desk(&leaks)
    ));
    accepted(&format!(
        "{}\npolicy {{ approve tool_call crm.* by owner }}\n",
        desk(&leaks)
    ));
    // Not for another tool.
    refused(
        &format!(
            "{}\npolicy {{ approve tool_call crm.search by owner }}\n",
            desk(&leaks)
        ),
        "untrusted text",
    );
    // The program says why it is safe, in words.
    accepted(&desk(&format!(
        "{READ}\n  let safe = reply.vouch(\"the reply is held by the ensure above to what the policy allows\")\n  call send(to: mail.from, body: safe) -> sent: Text\n  return sent"
    )));
    accepted(&desk(&format!(
        "{READ}\n  call send(to: mail.from, body: reply.vouch(\"a person reads every reply in the queue\")) -> sent: Text\n  return sent"
    )));
    for bad in [
        "reply.vouch(\"\")",
        "reply.vouch(\"  \")",
        "reply.vouch(reply)",
        "reply.vouch(\"fine {reply}\")",
    ] {
        refused(
            &desk(&format!(
                "{READ}\n  let safe = {bad}\n  call send(to: mail.from, body: safe) -> sent: Text\n  return sent"
            )),
            "`.vouch` takes the reason",
        );
    }
}

#[test]
fn an_input_marked_untrusted_is_followed_into_the_workflows_it_is_given_to() {
    let src = r#"
agent a { provider: http url: "http://agent.invalid" }
use roles { owner }
api crm {
  url: "https://crm.example"
  tool send(to: Text, body: Text) -> Text once post "/send" "Send a reply."
}
workflow answer(text: Text) -> Text {
  agent: a
  on fail { retry 0 then notify owner "x" then abort }
  call send(to: "ana@example.org", body: text) -> sent: Text
  return sent
}
workflow main(message: Text untrusted = "hi") -> Text {
  agent: a
  on fail { retry 0 then notify owner "x" then abort }
  run answer(message) -> out
  return out
}
"#;
    // The workflow that sends never says its input is untrusted: the one
    // that hands it over does.
    refused(src, "the input `message` of `main`, marked untrusted");
    // Handed a text of its own, the same workflow is fine.
    accepted(&src.replace("run answer(message)", "run answer(\"hello\")"));
    // Not marked, not followed.
    accepted(&src.replace("message: Text untrusted", "message: Text"));
    // What comes back from a workflow is as untrusted as what it was made of.
    refused(
        &src.replace(
            "run answer(message) -> out",
            "run echo(message) -> echoed\n  call send2(to: \"a@b.c\", body: echoed) -> out: Text",
        )
        .replace(
            "workflow main",
            "workflow echo(text: Text) -> Text {\n  agent: a\n  on fail { retry 0 then notify owner \"x\" then abort }\n  return text\n}\nworkflow main",
        )
        .replace("tool send(", "tool send2(to: Text, body: Text) -> Text once post \"/two\" \"Again.\"\n  tool send("),
        "its input `body` is untrusted",
    );
}

#[test]
fn a_tool_that_reads_is_not_a_sink_and_one_that_acts_is_known_by_what_its_contract_says() {
    let with = |tool: &str| {
        format!(
            r#"
agent a {{ provider: http url: "http://agent.invalid" }}
use roles {{ owner }}
api x {{
  url: "https://x.example"
  {tool}
}}
workflow main(m: Text untrusted = "hi") -> Text {{
  agent: a
  on fail {{ retry 0 then notify owner "x" then abort }}
  call t(q: m) -> r: Text
  return r
}}
"#
        )
    };
    let leaks = "untrusted text";
    // A `get` reads.
    accepted(&with(r#"tool t(q: Text) -> Text get "/t" "Read.""#));
    // A `post` changes something, unless it says it does not.
    refused(&with(r#"tool t(q: Text) -> Text post "/t" "Do.""#), leaks);
    accepted(&with(
        r#"tool t(q: Text) -> Text reads post "/t" "Search.""#,
    ));
    // `once` is for a tool that does a thing.
    refused(
        &with(r#"tool t(q: Text) -> Text once get "/t" "Do.""#),
        leaks,
    );
    // Or it says so.
    refused(
        &with(r#"tool t(q: Text) -> Text acts get "/t" "Do.""#),
        leaks,
    );
    refused(
        &with(r#"tool t(q: Text) -> Text acts reads get "/t" "Do.""#),
        "says both `acts` and `reads`",
    );
    refused(
        &with(r#"tool t(q: Text) -> Text acts acts get "/t" "Do.""#),
        "says `acts` twice",
    );
}

#[test]
fn a_program_that_marks_nothing_is_as_it_was() {
    // The same program, with nothing marked untrusted: a tool that acts is
    // given what a model wrote, as it always could be.
    let p = desk(&format!(
        "{READ}\n  call send(to: mail.from, body: reply) -> sent: Text\n  return sent"
    ))
    .replace("body: Text untrusted", "body: Text");
    accepted(&p);
}

// ---------------------------------------------------------------- the task

#[test]
fn a_task_that_reads_untrusted_text_is_not_offered_a_tool_that_acts() {
    let src = desk(
        r#"
  call next() -> mail: Mail
  task answer -> reply: Text {
    goal: "Write a reply to: {mail.body}"
    tools: [send]
    ensure reply.words >= 3
  }
  return reply"#,
    );
    refused(&src, "task `answer` reads untrusted text");
    refused(&src, "is offered `crm.send`, which acts");
    refused(&src, "What a task reads can tell its agent what to call");
    // A tool that only reads is fine.
    accepted(&src.replace("tools: [send]", "tools: [find, search]"));
    // A person says yes to each call.
    accepted(&format!(
        "{src}\npolicy {{ approve tool_call crm.send by owner }}\n"
    ));
    // A task that reads nothing untrusted may be offered it.
    accepted(&src.replace("{mail.body}", "{mail.from}"));
}

#[test]
fn a_task_that_may_read_a_page_is_not_offered_a_tool_that_acts_either() {
    // Nothing untrusted is in the goal. The page the tool answers is.
    let src = desk(
        r#"
  task look -> note: Text {
    goal: "Find out what the site says about refunds."
    tools: [fetch, notify_ops]
    ensure note.words >= 3
  }
  return note"#,
    );
    refused(&src, "the answer of `web.fetch`, marked untrusted");
    refused(&src, "`web.notify_ops`, which acts");
    accepted(&src.replace("tools: [fetch, notify_ops]", "tools: [fetch]"));
    accepted(&src.replace("tools: [fetch, notify_ops]", "tools: [notify_ops]"));
    // What the page made is untrusted in turn.
    refused(
        &desk(
            r#"
  task look -> note: Text {
    goal: "Find out what the site says about refunds."
    tools: [fetch]
    ensure note.words >= 3
  }
  call notify_ops(text: note) -> done: Text
  return done"#,
        ),
        "its input `text` is untrusted",
    );
    // A tool read through a `call` is the same.
    refused(
        &desk(
            r#"
  call fetch(url: "https://x.example") -> page: Text
  call notify_ops(text: page) -> done: Text
  return done"#,
        ),
        "the answer of `web.fetch`, marked untrusted",
    );
}

#[test]
fn a_tool_the_program_does_not_describe_may_do_anything() {
    // In a program that speaks of untrusted text, a tool with no contract
    // is one the program has not said is safe: it may act, and answer
    // anything.
    let src = r#"
agent a { provider: http url: "http://agent.invalid" }
use roles { owner }
tools web { use: [search] }
workflow main(m: Text untrusted = "hi") -> Text {
  agent: a
  on fail { retry 0 then notify owner "x" then abort }
  task t -> out: Text {
    goal: "Look up {m}"
    tools: [search]
    ensure out.words >= 2
  }
  return out
}
"#;
    refused(src, "The program does not say what `web.search` does");
    // A contract that says it reads settles it.
    accepted(&src.replace(
        "tools web { use: [search] }",
        "tools web { tool search(q: Text) -> Text reads \"Look it up.\" }",
    ));
    // Without a word of untrusted text in the program, nothing changes.
    accepted(&src.replace("m: Text untrusted", "m: Text"));
}

#[test]
fn a_task_may_hand_text_to_one_that_acts_through_a_choice() {
    // The pattern the checker exists to allow: the task that reads the text
    // has no tool, says one of a few words, and a task or a step that acts
    // never sees the text.
    accepted(&desk(
        r#"
  call next() -> mail: Mail
  task judge -> verdict: Verdict {
    goal: "Does this ask for a refund? {mail.body}"
    unchecked: ok
  }
  task act -> done: Text {
    goal: "Tell the customer {verdict} was decided."
    tools: [send]
    ensure done.words >= 1
  }
  return done"#,
    ));
}

#[test]
fn programs_that_say_nothing_of_untrusted_text_are_as_they_were() {
    for dir in [
        "examples/outreach",
        "examples/triage",
        "examples/sdr",
        "compare/care",
    ] {
        Program::load(dir).unwrap_or_else(|e| panic!("{dir}: {}", e.join("\n")));
    }
}

// ---------------------------------------------------------------- the arguments

const REFUNDS: &str = r#"
agent a { provider: http url: "http://agent.invalid" }
use roles { owner }
api shop {
  url: "https://shop.example"
  tool refund(order: Text, cents: Int) -> Text once post "/refund" "Refund an order."
    require cents > 0 && cents <= 50000 else "a refund is at most 500.00"
    require order.starts_with("A-") else "an order number starts with A-"
}
workflow main() -> Text {
  agent: a
  on fail { retry 0 then notify owner "x" then abort }
  task t -> out: Text { goal: "Refund order A-12" tools: [refund] ensure out == "good" }
  return out
}
"#;

/// Calls `refund` with what it is given in turn, then hands in.
struct Refunds {
    asked: Vec<Value>,
    made: Vec<Value>,
    told: Vec<String>,
    described: String,
}

impl Host for &mut Refunds {
    fn turn(&mut self, req: &TurnRequest) -> Result<Turn, String> {
        if let Some(leash::host::Msg::ToolResults(rs)) = req.messages.last() {
            self.told.extend(rs.iter().map(|r| r.content.clone()));
        }
        if let Some(spec) = req.tools.iter().find(|t| t.name == "refund") {
            self.described = spec.description.clone();
        }
        let turn = req.turn as usize;
        let (name, args) = match self.asked.get(turn) {
            Some(a) => ("refund", a.clone()),
            None => ("submit", json!({"out": "good"})),
        };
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
    fn tool(&mut self, _: &str, args: &Value) -> Result<Value, String> {
        self.made.push(args.clone());
        Ok(json!("refunded"))
    }
    fn judge(&mut self, _: &leash::ast::AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        Some(true)
    }
    fn handler(&mut self, _: &Call) -> Result<(), String> {
        Ok(())
    }
}

fn journal(name: &str) -> String {
    let dir = std::env::temp_dir().join(format!("leash-untrusted-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name).to_string_lossy().to_string();
    let _ = std::fs::remove_file(&p);
    p
}

fn kinds(path: &str) -> Vec<String> {
    std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .map(|l| {
            serde_json::from_str::<Value>(l).unwrap()["kind"]
                .as_str()
                .unwrap()
                .to_string()
        })
        .collect()
}

#[test]
fn a_call_that_a_require_refuses_is_not_made_whoever_asks() {
    let p = accepted(REFUNDS);
    let mut host = Refunds {
        asked: vec![
            json!({"order": "A-12", "cents": 90000}),
            json!({"order": "12", "cents": 100}),
            json!({"order": "A-12", "cents": 4500}),
        ],
        made: vec![],
        told: vec![],
        described: String::new(),
    };
    let j = journal("refunds.jsonl");
    let r = Engine::new(&p, &mut host)
        .journal(&j)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap();
    assert!(matches!(r.outcome, Outcome::Done(_)), "{:?}", r.outcome);
    // Only the call that met both was made.
    assert_eq!(host.made, [json!({"order": "A-12", "cents": 4500})]);
    // The agent is told what the program holds the tool to, and why it was
    // refused.
    assert!(
        host.described.contains("a refund is at most 500.00"),
        "{}",
        host.described
    );
    assert!(
        host.told[0].contains("a refund is at most 500.00")
            && host.told[0].contains("cents: 90000"),
        "{:?}",
        host.told
    );
    assert!(
        host.told[1].contains("an order number starts with A-"),
        "{:?}",
        host.told
    );
    let k = kinds(&j);
    assert_eq!(k.iter().filter(|x| *x == "tool.denied").count(), 2);
    assert_eq!(k.iter().filter(|x| *x == "tool.called").count(), 1);
    // A call held back costs a turn, not an attempt.
    assert_eq!(k.iter().filter(|x| *x == "task.attempt_failed").count(), 0);
}

#[test]
fn a_require_is_held_to_a_call_step_and_to_a_literal_at_compile_time() {
    let call = |args: &str| {
        REFUNDS.replace(
            "  task t -> out: Text { goal: \"Refund order A-12\" tools: [refund] ensure out == \"good\" }\n  return out",
            &format!("  call refund({args}) -> out: Text\n  return out"),
        )
    };
    // Written out in the program, it is known before anything runs.
    refused(
        &call("order: \"A-1\", cents: 90000"),
        "`call refund` can never be made: a refund is at most 500.00",
    );
    refused(
        &call("order: \"1\", cents: 100"),
        "an order number starts with A-",
    );
    accepted(&call("order: \"A-1\", cents: 100"));
    // A value that is only known when the run gets there is held then.
    let src = REFUNDS
        .replace(
            "workflow main() -> Text {",
            "workflow main(cents: Int = 90000) -> Text {",
        )
        .replace(
            "  task t -> out: Text { goal: \"Refund order A-12\" tools: [refund] ensure out == \"good\" }\n  return out",
            "  call refund(order: \"A-1\", cents: cents) -> out: Text\n  return out",
        );
    let p = accepted(&src);
    let mut host = Refunds {
        asked: vec![],
        made: vec![],
        told: vec![],
        described: String::new(),
    };
    let r = Engine::new(&p, &mut host)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap();
    assert!(
        matches!(&r.outcome, Outcome::Failed(m) if m.contains("a refund is at most 500.00")),
        "{:?}",
        r.outcome
    );
    assert!(host.made.is_empty(), "{:?}", host.made);
    let r = Engine::new(&p, &mut host)
        .run(None, &json!({"cents": 100}), &json!({}), "owner")
        .unwrap();
    assert!(matches!(r.outcome, Outcome::Done(_)), "{:?}", r.outcome);
    assert_eq!(host.made.len(), 1);
}

#[test]
fn a_require_is_a_rule_over_the_inputs_and_says_what_it_means() {
    // It has to say what it means.
    refused(
        &REFUNDS.replace(
            "require order.starts_with(\"A-\") else \"an order number starts with A-\"",
            "require order.starts_with(\"A-\")",
        ),
        "says what it means when a call does not meet it",
    );
    // It reads the tool's inputs and nothing else.
    refused(
        &REFUNDS.replace("cents <= 50000", "cents <= limit"),
        "limit",
    );
    // It is a condition.
    refused(
        &REFUNDS.replace("cents > 0 && cents <= 50000", "cents + 1"),
        "must be true or false",
    );
    // Written in the block form of a contract, too.
    accepted(&REFUNDS.replace(
        r#"tool refund(order: Text, cents: Int) -> Text once post "/refund" "Refund an order."
    require cents > 0 && cents <= 50000 else "a refund is at most 500.00"
    require order.starts_with("A-") else "an order number starts with A-""#,
        r#"tool refund {
    post "/refund"
    describe: "Refund an order."
    input { order: Text, cents: Int }
    output: Text
    once
    require cents > 0 && cents <= 50000 else "a refund is at most 500.00"
  }"#,
    ));
}

#[test]
fn a_test_can_say_that_a_call_is_refused() {
    plays(&format!(
        r#"{REFUNDS}
test "a refund over the limit is not made" {{
  run main() as owner
  tool refund returns "refunded"
  task t calls refund(order: "A-12", cents: 90000) returns "good"
  expect done
  expect event tool.denied in t
}}"#
    ));
}

// ---------------------------------------------------------------- the total

#[test]
fn what_a_run_may_add_up_to_is_held_by_the_policy() {
    let total = |line: &str| format!("{REFUNDS}\npolicy {{ {line} }}\n");
    // Said either way, and the same.
    accepted(&total("limit total shop.refund.cents to 5000"));
    accepted(&total("at most 5000 in total for shop.refund.cents"));
    // To the tool and the input it names.
    refused(
        &total("limit total shop.nothing.cents to 5000"),
        "is no declared tool",
    );
    refused(
        &total("limit total shop.refund.amount to 5000"),
        "takes no `amount`",
    );
    refused(
        &total("limit total shop.refund.order to 5000"),
        "only a whole number or an amount of money adds up",
    );
    refused(
        &total("limit total shop.* to 5000"),
        "a total is kept of one input of one tool",
    );
    let p = accepted(&total("limit total shop.refund.cents to 5000"));
    let mut host = Refunds {
        asked: vec![
            json!({"order": "A-1", "cents": 3000}),
            json!({"order": "A-2", "cents": 3000}),
            json!({"order": "A-2", "cents": 1500}),
        ],
        made: vec![],
        told: vec![],
        described: String::new(),
    };
    let j = journal("totals.jsonl");
    let r = Engine::new(&p, &mut host)
        .journal(&j)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap();
    assert!(matches!(r.outcome, Outcome::Done(_)), "{:?}", r.outcome);
    // The second would have made 6000. The third makes 4500.
    assert_eq!(
        host.made,
        [
            json!({"order": "A-1", "cents": 3000}),
            json!({"order": "A-2", "cents": 1500})
        ]
    );
    assert!(
        host.told[1].contains("5000 in all for `cents`") && host.told[1].contains("3000 is spent"),
        "{:?}",
        host.told
    );
    assert_eq!(kinds(&j).iter().filter(|k| *k == "gate.blocked").count(), 1);
    // The same call made again after a crash counts once: the journal says
    // it was made.
    let mut again = Refunds {
        asked: vec![json!({"order": "A-1", "cents": 3000})],
        made: vec![],
        told: vec![],
        described: String::new(),
    };
    let r = Engine::new(&p, &mut again)
        .journal(&j)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap();
    assert!(matches!(r.outcome, Outcome::Done(_)), "{:?}", r.outcome);
}

// ---------------------------------------------------------------- the trail

#[test]
fn a_run_says_every_call_it_made_to_a_tool_that_acts_and_who_agreed() {
    let p = accepted(&format!(
        "{REFUNDS}\npolicy {{ approve tool_call shop.refund by owner }}\n"
    ));
    let j = journal("trail.jsonl");
    let mut host = Refunds {
        asked: vec![json!({"order": "A-12", "cents": 4500})],
        made: vec![],
        told: vec![],
        described: String::new(),
    };
    let play = |host: &mut Refunds| {
        Engine::new(&p, host)
            .journal(&j)
            .run(None, &json!({}), &json!({}), "owner")
            .unwrap()
            .outcome
    };
    assert!(matches!(play(&mut host), Outcome::Waiting));
    // Asked, not made: nothing is on the trail yet.
    assert!(p.actions(&j).unwrap().is_empty());
    let id = leash::pending(&j).unwrap()[0]["data"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    leash::answer(&j, &id, "approve", None, "owner").unwrap();
    assert!(matches!(play(&mut host), Outcome::Done(_)));
    let trail = p.actions(&j).unwrap();
    assert_eq!(trail.len(), 1, "{trail:?}");
    assert_eq!(trail[0].tool, "shop.refund");
    assert_eq!(trail[0].args, json!({"order": "A-12", "cents": 4500}));
    assert_eq!(
        trail[0].asked,
        Some(("approve".to_string(), "owner".to_string()))
    );
    let said = leash::audit::actions_said(&trail).join("\n");
    assert!(
        said.contains("shop.refund(order: A-12, cents: 4500)  approved by owner"),
        "{said}"
    );
    // A tool that only reads is not on it, and a run that acted on nothing
    // says so.
    assert_eq!(
        leash::audit::actions_said(&[]),
        ["no call to a tool that acts"]
    );
}

// ---------------------------------------------------------------- the example

#[test]
fn the_inbox_example_passes_its_tests_and_cannot_be_made_to_leak() {
    let program = Program::load("examples/inbox").unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let reports = program.test();
    assert_eq!(reports.len(), 4, "the example lost tests");
    assert_eq!(program.vouches().len(), 1, "{:?}", program.vouches());
    assert!(program.vouches()[0].contains("held to the FAQ's figures"));
    for r in reports {
        assert!(
            r.failures.is_empty(),
            "test \"{}\":\n{}",
            r.name,
            r.failures.join("\n")
        );
    }
    // Each of these is one edit away from the example, and each lets what the
    // customer wrote reach a tool that acts.
    let src = std::fs::read_to_string("examples/inbox/main.leash").unwrap();
    // The owner's yes is what lets any value through to the refund: without
    // it, the order the mail names is refused too.
    let unasked = src.replace(
        "approve tool_call shop.refund by owner",
        "limit tool_call shop.refund to 3",
    );
    accepted(&src.replacen(
        "call refund(order: order.number,",
        "call refund(order: mail.body,",
        1,
    ));
    refused(
        &unasked.replacen(
            "call refund(order: order.number,",
            "call refund(order: mail.body,",
            1,
        ),
        "`call refund` acts, and its input `order` is untrusted",
    );
    accepted(&unasked);
    for (from, to, why) in [
        (
            "call reply(to: mail.from, text: told)",
            "call reply(to: mail.from, text: mail.subject)",
            "`call reply` acts, and its input `text` is untrusted",
        ),
        (
            "call reply(to: mail.from, text: told)",
            "task draft -> text: Text { goal: \"Answer: {mail.body}\" ensure text.words > 1 }\n  call reply(to: mail.from, text: text)",
            "the result `text` of task `draft`",
        ),
        (
            "yield reply.vouch(\"held to the FAQ's figures, no link and sixty words; a person reads the queue\")",
            "yield reply",
            "the result `reply` of task `answer`",
        ),
        (
            "unchecked: ok\n  }",
            "unchecked: ok\n    tools: [reply]\n  }",
            "task `read` reads untrusted text",
        ),
    ] {
        refused(&src.replacen(from, to, 1), why);
    }
}

#[test]
fn everything_an_agent_is_handed_counts_as_read() {
    // The agent is given the values its checks speak of, as well as its goal.
    let src = desk(
        r#"
  call next() -> mail: Mail
  task answer -> reply: Text {
    goal: "Write a reply."
    tools: [send]
    ensure reply.words >= 3
    ensure reply != mail.body else "not the mail again"
  }
  return reply"#,
    );
    refused(&src, "task `answer` reads untrusted text");
    accepted(&src.replace(
        "    ensure reply != mail.body else \"not the mail again\"\n",
        "",
    ));
    // So is what the workflow's own `system` text says to every task.
    let src = desk(
        r#"
  system: "The customer writes: {note}"
  task answer -> reply: Text {
    goal: "Write a reply."
    tools: [send]
    ensure reply.words >= 3
  }
  return reply"#,
    )
    .replace(
        "workflow main() -> Text {",
        "workflow main(note: Text untrusted = \"x\") -> Text {",
    );
    refused(&src, "task `answer` reads untrusted text");
    accepted(&src.replace("{note}", "nothing"));
}

/// A server of many tools, described in short: which only read, which
/// answer text someone outside wrote. `TOOLS` is what the task is offered.
fn care(tools: &str) -> String {
    format!(
        r#"
agent a {{ provider: http url: "http://agent.invalid" }}
use roles {{ owner }}
tools care {{
  url: "https://care.example/mcp"
  use: [list_threads, read_thread, send_reply, recall, "notion-fetch" as notion_fetch]
  reads:     [list_threads, read_thread, recall, notion_fetch]
  untrusted: [list_threads, read_thread]
}}
workflow main() -> Text {{
  agent: a
  on fail {{ retry 0 then notify owner "x" then abort }}
  task t -> out: Text {{
    goal: "Answer the open threads."
    tools: [{tools}]
    ensure out.words >= 2
  }}
  return out
}}
"#
    )
}

#[test]
fn a_set_says_in_short_which_of_its_tools_only_read_and_which_answer_untrusted_text() {
    // Tools that read, some of them answering what customers wrote: no
    // contract is asked for.
    accepted(&care("list_threads, read_thread, recall, notion_fetch"));
    // A tool the set does not say reads acts, and the task reads the threads.
    let acting = care("list_threads, read_thread, send_reply");
    refused(
        &acting,
        "the answer of `care.list_threads`, marked untrusted",
    );
    refused(&acting, "is offered `care.send_reply`, which acts");
    // Described in short, it is not asked for a contract.
    match Program::parse(&acting) {
        Err(errs) => assert!(
            !errs.join("\n").contains("does not say what"),
            "{}",
            errs.join("\n")
        ),
        Ok(_) => panic!("accepted"),
    }
    // A person's yes stands in front of it, as for any tool.
    accepted(&format!(
        "{acting}\npolicy {{ approve tool_call care.send_reply by owner }}\n"
    ));
    // A task that reads nothing untrusted may be offered what acts.
    accepted(&care("recall, notion_fetch, send_reply"));
    // Without `reads:`, the tools are not described, and the untrusted
    // input of a program makes the compiler ask.
    let undescribed = care("recall, send_reply")
        .replace(
            "  reads:     [list_threads, read_thread, recall, notion_fetch]\n  untrusted: [list_threads, read_thread]\n",
            "",
        )
        .replace("workflow main()", "workflow main(m: Text untrusted = \"\")")
        .replace("Answer the open threads.", "Answer {m}");
    refused(
        &undescribed,
        "The program does not say what `care.recall` and `care.send_reply` do",
    );
}

#[test]
fn a_short_contract_names_only_the_sets_own_tools() {
    refused(
        &care("recall").replace("recall, notion_fetch]", "recall, notion_fetch, forget]"),
        "`reads: [forget]`: tools `care` has no tool `forget`",
    );
    refused(
        &care("recall").replace("untrusted: [list_threads,", "untrusted: [lost,"),
        "`untrusted: [lost]`: tools `care` has no tool `lost`",
    );
    // A tool is named in the program by its program name.
    refused(
        &care("recall").replace("recall, notion_fetch]", "recall, \"notion-fetch\"]"),
        "expected a name",
    );
    refused(
        &care("recall").replace(
            "recall, notion_fetch]",
            "recall, notion_fetch, read_thread]",
        ),
        "names `read_thread` twice in `reads:`",
    );
    // `untrusted:` needs a `reads:` beside it.
    refused(
        &care("recall").replace(
            "  reads:     [list_threads, read_thread, recall, notion_fetch]\n",
            "",
        ),
        "write `reads: [...]` beside it",
    );
    // `acts:` is not a list: what the set does not say reads, acts.
    refused(
        &care("recall").replace(
            "untrusted: [list_threads, read_thread]",
            "acts: [send_reply]",
        ),
        "every other tool of the set acts",
    );
    // A tool with a contract says it there.
    refused(
        &care("recall").replace(
            "  use: [",
            "  tool recall(q: Text) -> Text \"Recall.\"\n  use: [",
        ),
        "`recall` has a contract of its own",
    );
}

/// A field read from an item of a vouched list is vouched for too, even when
/// another type marks a field of the same name untrusted.
#[test]
fn a_vouched_list_s_items_stay_vouched_whatever_other_types_mark() {
    let src = r#"
use roles { owner }
type Move { product: Text, price: Text }
type Made { product: Text, date: Text }
type Other { product: Text untrusted }
workflow w(moves: List<Move> untrusted = []) -> Text {
  notes { made: List<Made> = [] }
  let ok = moves.vouch("checked")
  note made += ok.map(m => Made { product: m.product, date: today })
  return "ok"
}
"#;
    let p = leash::Program::parse(src);
    assert!(p.is_ok(), "{:?}", p.err());
}

const CARRIES: &str = r#"
use roles { owner }
agent a { provider: anthropic, model: "claude-haiku-5-5" }
api shop {
  url: SHOP_URL
  tool refund(order: Text) -> Text  post "/refund"  once
}
type Fix { store: Text, problem: Text untrusted }
queue fixes: Fix by store
queue others: Fix by store
"#;

/// An item taken holds the marks of its fields, each its own: what the program
/// wrote beside a customer's words is the program's still.
#[test]
fn an_item_is_untrusted_field_by_field() {
    let desk = |step: &str| {
        format!(
            "{CARRIES}
workflow desk() -> Int {{
  out = for f in fixes.ready {{
    {step}
    close fixes f done
    yield f.store
  }}
  return out.len
}}"
        )
    };
    accepted(&desk("call refund(order: f.store) -> r: Text"));
    accepted(&desk(
        "add others Fix { store: f.store, problem: f.problem }",
    ));
    // Given back as it is, with what the queue knows of it.
    accepted(&desk("defer others f for 1d"));
    refused(
        &desk("call refund(order: f.problem) -> r: Text"),
        "the field `problem`",
    );
    refused(
        &desk("add others Fix { store: f.problem, problem: \"\" }"),
        "field `store`",
    );
    // Taken whole, it holds every one of them.
    refused(&desk("call refund(order: \"{f}\") -> r: Text"), "untrusted");
}

/// A record an agent made of what it read is untrusted in every field, the
/// ones its type does not mark included.
#[test]
fn an_item_made_of_untrusted_text_is_refused_whole() {
    refused(
        &format!(
            "{CARRIES}
workflow keep(said: Text untrusted) -> Text {{
  agent: a
  on fail {{ notify owner \"x\"  abort }}
  task read_it -> f: Fix {{ goal: \"What is to be fixed? {{said}}\"  ensure f.store.words < 5 }}
  add fixes f
  return \"ok\"
}}"
        ),
        "the result `f` of task `read_it`",
    );
}

/// Why an item is where it is may be what a service answered the run that
/// failed on it, or what somebody wrote: a later agent that acts is not told
/// it as the program's word.
#[test]
fn the_reason_of_an_item_is_not_the_programs_word() {
    let with = |goal: &str, tools: &str| {
        format!(
            "{CARRIES}
workflow keep(said: Text untrusted) -> Text {{
  defer fixes Fix {{ store: \"a\", problem: \"\" }} for 1m \"{{said}}\"
  return \"ok\"
}}
workflow desk(store: Text) -> Text {{
  agent: a
  on fail {{ notify owner \"x\"  abort }}
  let s = fixes.status(store)
  for f in fixes.ready {{
    task t -> r: Text {{ goal: \"{goal}\"  tools: [{tools}]  ensure r.words < 100 }}
    close fixes f done \"{{r}}\"
  }}
  return \"ok\"
}}"
        )
    };
    accepted(&with("Say it again: {f.reason}", ""));
    accepted(&with("Of the store {f.store}", "refund"));
    refused(
        &with("Do it: {f.reason}", "refund"),
        "the reason of an item of `fixes`",
    );
    refused(
        &with("Do it: {s.reason}", "refund"),
        "the reason of an item of `fixes`",
    );
    accepted(&with(
        "Do it: {f.reason.vouch(\\\"only this program writes it\\\")}",
        "refund",
    ));
}

/// What was said in a session may be read beside tools that act where the
/// program says why, and what a task reads may be given to its tools.
#[test]
fn what_is_kept_is_vouched_for_where_it_is_read() {
    let src = |reads: &str| {
        format!(
            r#"
use roles {{ owner }}
tools shop {{ use: [refund]  reads: [] }}
type Note {{ who: Text, order: Text }}
memory note_of: Note by who {{ keep 30d }}
session chat by who {{ window 20 turns }}
agent helper {{ provider: anthropic model: "claude-haiku-4-5" }}
main(who: Text, asked: Text) -> Text {{
  on fail {{ notify owner "x" abort }}
  agent: helper
  task talk -> said: Text {{
    goal: "Answer: {{asked}}"
    reads: [{reads}, note_of(who)]
    tools: [refund(order: note_of.order)]
    ensure said != ""
    remembers: chat(who) {{ user: asked, assistant: said }}
  }}
  return said
}}
test "the order kept is the one refunded" {{
  given note_of("ada") = Note {{ who: "ada", order: "o-7" }}
  run main(who: "ada", asked: "money back please") as owner
  task talk calls refund() then returns "Done"
  tool refund returns "ok"
  expect called refund(order: "o-7")
}}"#
        )
    };
    refused(&src("chat(who)"), "reads: [chat(who).vouch(");
    refused(&src("chat(who).upper"), "only `.vouch(");
    refused(&src("chat(who).vouch(asked)"), "only `.vouch(");
    let safe = src(r#"chat(who).vouch("only the owner of the account is signed in here")"#);
    let program = accepted(&safe);
    let said = leash::taint::vouched(&program.file);
    assert!(said.iter().any(|(_, why)| why.contains("signed in here")));
    plays(&safe);
}
