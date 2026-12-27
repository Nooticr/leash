//! What an agent did stands, whatever becomes of its attempt: a model that
//! calls its tools and ends without a word is asked for the words where it
//! still knows what it did, and a task that starts again is told what it did
//! before. Untold, a model does it a second time in other words, and a
//! customer reads two replies.

use std::sync::{Arc, Mutex};

use leash::ast::AgentDecl;
use leash::host::{Msg, ToolCall, ToolSpec, Turn, TurnRequest};
use leash::{Engine, Host, Outcome, Program, Value};
use serde_json::json;

const DESK: &str = r#"use roles { owner }
agent a { provider: anthropic  model: "claude-haiku-5-5"  on fail { retry 1  notify owner "no answer"  abort } }
api desk {
  url: "https://desk.example"
  tool send(to: Text, body: Text) -> Json once post "/send" "Sends a reply."
    require body.len <= 40 else "the reply is too long: write it shorter"
  tool look(id: Text) -> Json reads get "/look/{id}" "Reads a ticket."
}
main() -> Text {
  agent: a
  task reply -> said: Text {
    prompt: "Where is it?"
    tools:  [send, look]
    ensure said != "bad"
  }
  return said
}
"#;

/// A model that plays its turns in their order, and keeps what it was sent.
struct Model {
    turns: Vec<Turn>,
    seen: Arc<Mutex<Vec<Vec<String>>>>,
    sent: Arc<Mutex<Vec<Value>>>,
}

impl Host for Model {
    fn turn(&mut self, r: &TurnRequest) -> Result<Turn, String> {
        let said = r.messages.iter().map(|m| match m {
            Msg::User(t) => format!("user: {t}"),
            Msg::Assistant { text, calls, .. } => format!("assistant: {text} {}", calls.len()),
            Msg::ToolResults(all) => format!("tools: {}", all.len()),
            Msg::Earlier { text, .. } => format!("earlier: {text}"),
        });
        self.seen.lock().unwrap().push(said.collect());
        assert!(!self.turns.is_empty(), "asked once too often");
        Ok(self.turns.remove(0))
    }
    fn tool_spec(&mut self, name: &str) -> ToolSpec {
        ToolSpec {
            name: name.rsplit('.').next().unwrap().into(),
            description: String::new(),
            schema: json!({"type": "object"}),
        }
    }
    fn tool(&mut self, _: &str, args: &Value) -> Result<Value, String> {
        self.sent.lock().unwrap().push(args.clone());
        Ok(json!({"id": 1}))
    }
    fn handler(&mut self, _: &leash::Call) -> Result<(), String> {
        Ok(())
    }
    fn judge(&mut self, _: &AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        None
    }
}

fn send(body: &str) -> Turn {
    let args = json!({"to": "maya", "body": body});
    Turn {
        calls: vec![ToolCall {
            id: "c".into(),
            name: "send".into(),
            args,
        }],
        ..Default::default()
    }
}

fn says(text: &str) -> Turn {
    Turn {
        text: text.into(),
        ..Default::default()
    }
}

/// What came of it, what the model was sent at each turn, what the tool got.
fn played(turns: Vec<Turn>) -> (Outcome, Vec<Vec<String>>, Vec<Value>) {
    let p = Program::parse(DESK).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let (seen, sent) = (Arc::default(), Arc::default());
    let model = Model {
        turns,
        seen: Arc::clone(&seen),
        sent: Arc::clone(&sent),
    };
    let run = Engine::new(&p, model).run(None, &json!({}), &json!({}), "owner");
    let (seen, sent) = (seen.lock().unwrap().clone(), sent.lock().unwrap().clone());
    (run.unwrap().outcome, seen, sent)
}

#[test]
fn a_model_that_ends_without_a_word_is_asked_for_it_where_it_is() {
    let (out, seen, sent) = played(vec![send("Friday."), says(""), says("Told them.")]);
    assert!(
        matches!(&out, Outcome::Done(v) if v == "Told them."),
        "{out:?}"
    );
    assert_eq!(sent.len(), 1);
    // The same conversation, without the message that held nothing.
    let last = seen.last().unwrap();
    assert_eq!(last.len(), 4, "{last:#?}");
    assert!(last[3].contains("You ended without a word"), "{last:#?}");
    assert!(!last[0].contains("rejected"), "{last:#?}");
}

#[test]
fn a_task_that_starts_again_is_told_what_it_did() {
    // Asked for once, not for ever; and what it writes may be refused.
    for first in [vec![says(""), says("")], vec![says("bad")]] {
        let turns = [vec![send("Friday.")], first, vec![says("Told them.")]].concat();
        let (out, seen, sent) = played(turns);
        assert!(
            matches!(&out, Outcome::Done(v) if v == "Told them."),
            "{out:?}"
        );
        assert_eq!(sent.len(), 1);
        let [told] = &seen.last().unwrap()[..] else {
            panic!("{seen:#?}")
        };
        for part in [
            "rejected",
            "is done, and stands",
            "- `send`, called with {\"to\":\"maya\"",
        ] {
            assert!(told.contains(part), "`{part}` is not in: {told}");
        }
    }
    // Nothing was done: nothing is said of it.
    let (_, seen, _) = played(vec![says("bad"), says("Told them.")]);
    assert!(!seen[1][0].contains("stands"), "{seen:#?}");
}

#[test]
fn a_tool_that_only_reads_is_not_among_them() {
    let p = Program::parse(&format!(
        r#"{DESK}
test "read, then sent" {{
  run main() as owner
  tool send returns {{ ok: true }}
  tool look returns {{ id: 1 }}
  task reply calls look(id: "1") then calls send(to: "maya", body: "Friday.") then returns "bad" then returns "Told them."
  expect result == "Told them."
  expect told reply "`send`, called with"
  expect !told reply "`look`, called with"
}}
"#
    ))
    .unwrap();
    for r in p.test() {
        assert!(r.failures.is_empty(), "{:?}", r.failures);
    }
}

/// The words of a rule may say what holds, or what is wrong: an agent is not
/// told of `the reply is too long` as of something to bring about.
#[test]
fn the_rules_of_a_tool_are_told_as_words_it_refuses_with() {
    let p = Program::parse(DESK).unwrap();
    let send = p.file.contract("desk.send").unwrap();
    assert_eq!(
        leash::expr::described(send),
        "Sends a reply. A call that breaks a rule of this tool is refused, with these words: \"the reply is too long: write it shorter\"."
    );
}
