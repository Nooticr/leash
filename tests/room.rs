//! A conversation that outgrows what its model can read: the oldest answers
//! of tools go, or the longest is cut, and the agent goes on. A stand-in
//! model refuses what it cannot hold, and says what it was sent.

use leash::ast::AgentDecl;
use leash::host::{Host, Msg, ToolCall, ToolSpec, Turn, TurnRequest};
use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

fn accepted(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")))
}

fn scratch(name: &str) -> String {
    let dir = std::env::temp_dir().join(format!("leash-room-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name);
    let _ = std::fs::remove_file(&p);
    p.to_string_lossy().to_string()
}

/// One turn as the model was sent it: what each answer of a tool said, and
/// how much reasoning came back to it.
#[derive(Clone, Debug)]
struct Sent {
    agent: String,
    system: String,
    answers: Vec<String>,
    thoughts: usize,
    chars: usize,
}

/// Reads pages one after the other, then hands in how many it has read.
struct Reader {
    pages: Vec<usize>,
    /// Tokens it holds, by its own count of `per` characters a token.
    holds: usize,
    per: usize,
    /// Stops the run (as a crash would) at this turn.
    dies: Option<usize>,
    sent: Arc<Mutex<Vec<Sent>>>,
}

impl Host for Reader {
    fn turn(&mut self, req: &TurnRequest) -> Result<Turn, String> {
        let (mut answers, mut thoughts) = (vec![], 0);
        let mut chars = req.system.chars().count();
        for m in req.messages {
            match m {
                Msg::User(t) | Msg::Earlier { text: t, .. } => chars += t.chars().count(),
                Msg::Assistant { raw, .. } => {
                    thoughts += raw
                        .as_array()
                        .unwrap()
                        .iter()
                        .filter(|b| b["type"] == "thinking")
                        .count()
                }
                Msg::ToolResults(rs) => answers.extend(rs.iter().map(|r| r.content.clone())),
            }
        }
        chars += answers.iter().map(|a| a.chars().count()).sum::<usize>();
        self.sent.lock().unwrap().push(Sent {
            agent: req.agent.name.clone(),
            system: req.system.to_string(),
            answers: answers.clone(),
            thoughts,
            chars,
        });
        let tokens = chars / self.per;
        if tokens > self.holds {
            return Err(format!(
                "HTTP 400: prompt is too long: {tokens} tokens > {} maximum",
                self.holds
            ));
        }
        if self.dies == Some(answers.len()) {
            panic!("the process dies here");
        }
        let n = answers.len();
        let (name, args) = match n < self.pages.len() {
            true => ("page", json!({"n": n + 1})),
            false => ("submit", json!({"read": n})),
        };
        let id = format!("c{n}");
        Ok(Turn {
            text: String::new(),
            raw: json!([{"type": "thinking", "thinking": "", "signature": format!("s{n}")},
                {"type": "tool_use", "id": id, "name": name, "input": args}]),
            calls: vec![ToolCall {
                id,
                name: name.into(),
                args,
            }],
            input_tokens: tokens as u64,
            output_tokens: 5,
            ..Default::default()
        })
    }
    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        ToolSpec {
            name: full.rsplit('.').next().unwrap().into(),
            description: "A page of the book".into(),
            schema: json!({"type": "object", "properties": {"n": {"type": "integer"}}, "required": ["n"]}),
        }
    }
    fn tool(&mut self, _: &str, args: &Value) -> Result<Value, String> {
        let n = args["n"].as_u64().unwrap() as usize;
        let word = format!("p{n} ");
        Ok(json!(word.repeat(self.pages[n - 1] / word.len())))
    }
    fn judge(&mut self, _: &AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        None
    }
    fn handler(&mut self, _: &leash::host::Call) -> Result<(), String> {
        Ok(())
    }
}

fn book(agent: &str, set: &str, fails: &str) -> Program {
    accepted(&format!(
        r#"
agent small {{ provider: anthropic model: "claude-haiku-5-5" {agent} }}
agent large {{ provider: anthropic model: "claude-opus-5-6" context: 900000 }}
use roles {{ owner }}
tools library {{ url: "https://x.example/mcp" use: [page] {set} }}
workflow main() -> Int {{
  agent: small
  on fail {{ {fails} notify owner "x" abort }}
  read: Int = task go_through {{
    goal: "Read the book, page by page, and say how many pages it has"
    tools: [page]
    ensure read > 0
  }}
  return read
}}"#
    ))
}

struct Played {
    outcome: Outcome,
    sent: Vec<Sent>,
    trims: Vec<Value>,
    turns: Vec<Value>,
}

fn play(p: &Program, journal: &str, pages: &[usize], holds: usize, per: usize) -> Played {
    let sent = Arc::new(Mutex::new(vec![]));
    let outcome = Engine::new(
        p,
        Reader {
            pages: pages.to_vec(),
            holds,
            per,
            dies: None,
            sent: sent.clone(),
        },
    )
    .journal(journal)
    .run(None, &json!({}), &json!({}), "owner")
    .unwrap()
    .outcome;
    let events: Vec<Value> = std::fs::read_to_string(journal)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let of = |kind: &str| {
        events
            .iter()
            .filter(|e| e["kind"] == kind)
            .cloned()
            .collect()
    };
    let sent = sent.lock().unwrap().clone();
    Played {
        outcome,
        sent,
        trims: of("context.trimmed"),
        turns: of("agent.turn"),
    }
}

fn done(p: &Played, n: i64) {
    assert!(
        matches!(&p.outcome, Outcome::Done(v) if *v == json!(n)),
        "{:?}",
        p.outcome
    );
}

const READS: &str = "reads: [page]";

#[test]
fn an_agent_goes_on_past_what_its_model_holds() {
    let p = book("context: 4000", READS, "");
    let r = play(&p, &scratch("past.jsonl"), &[4000; 10], 4000, 4);
    done(&r, 10);
    // No turn was refused: what no longer fitted went before it was sent.
    assert_eq!(r.sent.len(), 11);
    assert!(
        r.sent.iter().all(|s| s.chars <= 14_000),
        "{:?}",
        r.sent.iter().map(|s| s.chars).collect::<Vec<_>>()
    );
    // In large steps: not one at each turn.
    assert!(r.trims.len() < 5, "{}", r.trims.len());
    let last = r.sent.last().unwrap();
    assert_eq!(
        last.answers[0],
        "(You have read this answer, of 3999 characters; it was taken away to make room for what follows. Call `page` again with the same arguments if you need it.)"
    );
    // What was just read is whole.
    assert!(last.answers[9].starts_with("p10 p10") && last.answers[9].len() == 4000);
    let first = &r.trims[0]["data"];
    assert_eq!(first["agent"], "small");
    assert_eq!(first["went"][0]["tool"], "page");
    assert_eq!(first["went"][0]["at"], json!([2, 0]));
    // The reasoning written over what has changed does not go back; what was
    // written since does.
    let at = r
        .sent
        .iter()
        .position(|s| s.answers.iter().any(|a| a.starts_with("(You")))
        .unwrap();
    assert_eq!(r.sent[at - 1].thoughts, at - 1);
    assert_eq!(r.sent[at].thoughts, 0);
    assert_eq!(r.sent[at + 1].thoughts, 1);
}

#[test]
fn a_tool_that_acts_is_not_said_to_be_called_again() {
    let p = book("context: 4000", "", "");
    let r = play(&p, &scratch("acts.jsonl"), &[4000; 6], 4000, 4);
    done(&r, 6);
    assert!(
        r.sent.last().unwrap().answers[0].ends_with(
            "`page` did what was asked: call it again only if doing it twice is right.)"
        ),
        "{:?}",
        r.sent.last().unwrap().answers[0]
    );
}

/// A model counts more tokens than one for four characters: what it counted
/// on a turn is what the next is weighed by.
#[test]
fn what_the_model_counted_is_gone_by() {
    let p = book("context: 4000", READS, "");
    let r = play(&p, &scratch("counted.jsonl"), &[2000; 10], 4000, 2);
    done(&r, 10);
    assert_eq!(r.sent.len(), 11, "one was refused");
    assert!(r.sent.iter().all(|s| s.chars < 8_000));
}

/// Nothing says how much the model holds: its provider's refusal does. The
/// refused turn is asked again, and is no turn of the task.
#[test]
fn a_refusal_for_length_makes_room_and_the_turn_is_asked_again() {
    let p = book("", READS, "");
    let r = play(&p, &scratch("refused.jsonl"), &[4000; 10], 4000, 4);
    done(&r, 10);
    let over = r.sent.iter().filter(|s| s.chars > 16_003).count();
    assert_eq!(over, 1, "found out once");
    assert_eq!(r.turns.len(), 11);
    assert_eq!(r.sent.len(), 12);
}

#[test]
fn an_answer_too_long_by_itself_is_cut_unless_another_agent_can_read_it() {
    let r = play(
        &book("context: 4000", READS, ""),
        &scratch("cut.jsonl"),
        &[100, 90_000],
        4000,
        4,
    );
    done(&r, 2);
    let long = &r.sent.last().unwrap().answers[1];
    assert!(
        long.starts_with("p2 p2")
            && long.contains("characters of 90000: the rest is more than you can read at once"),
        "{}",
        &long[long.len() - 200..]
    );
    assert_eq!(r.sent.last().unwrap().thoughts, 2);
    // An agent with more room is there to read it whole.
    let r = play(
        &book("context: 4000", READS, "escalate to large"),
        &scratch("up.jsonl"),
        &[100, 90_000],
        900_000,
        4,
    );
    done(&r, 2);
    let last = r.sent.last().unwrap();
    assert_eq!(
        (last.agent.as_str(), last.answers[1].len()),
        ("large", 90_000)
    );
}

/// What went is on the journal: a run whose process died lets go of the same
/// and is asked nothing twice.
#[test]
fn a_run_that_died_goes_on_with_the_same_conversation() {
    let p = book("context: 4000", READS, "");
    let whole = play(&p, &scratch("whole.jsonl"), &[4000; 10], 4000, 4);
    let j = scratch("died.jsonl");
    let sent = Arc::new(Mutex::new(vec![]));
    let host = Reader {
        pages: vec![4000; 10],
        holds: 4000,
        per: 4,
        dies: Some(6),
        sent: sent.clone(),
    };
    let died = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        Engine::new(&p, host)
            .journal(&j)
            .run(None, &json!({}), &json!({}), "owner")
            .map(|r| r.outcome)
    }));
    assert!(!matches!(died, Ok(Ok(Outcome::Done(_)))));
    let r = play(&p, &j, &[4000; 10], 4000, 4);
    done(&r, 10);
    // It picks up at the turn it died in, and reads what the other run read.
    assert_eq!(r.sent[0].answers, whole.sent[6].answers);
    assert_eq!(
        r.sent.last().unwrap().answers,
        whole.sent.last().unwrap().answers
    );
    assert_eq!(r.trims.len(), whole.trims.len());
}

/// What fits is not refused: the goal, the inputs and the checks are in the
/// first message, and are counted there, once.
#[test]
fn a_task_that_fits_is_asked() {
    let p = accepted(
        r#"
agent small { provider: anthropic model: "claude-haiku-5-5" context: 2000 }
use roles { owner }
workflow main(story: Text) -> Int {
  agent: small
  on fail { notify owner "x" abort }
  read: Int = task count { goal: "How many pages? {story}" ensure read >= 0 }
  return read
}"#,
    );
    let sent = Arc::new(Mutex::new(vec![]));
    let r = Engine::new(
        &p,
        Reader {
            pages: vec![],
            holds: 2000,
            per: 4,
            dies: None,
            sent: sent.clone(),
        },
    )
    .journal(&scratch("fits.jsonl"))
    .run(
        None,
        &json!({"story": "word ".repeat(1000)}),
        &json!({}),
        "owner",
    )
    .unwrap();
    assert!(matches!(r.outcome, Outcome::Done(_)), "{:?}", r.outcome);
    let chars = sent.lock().unwrap()[0].chars;
    assert!((5_000..8_000).contains(&chars), "{chars}");
}

/// What a model is told first stays as it was: that a text from outside may
/// come marked is said before the first one does.
#[test]
fn the_system_text_does_not_change_when_a_marked_answer_arrives() {
    let p = book(
        "spotlight: delimit context: 4000",
        "reads: [page] untrusted: [page]",
        "",
    );
    let r = play(
        &p,
        &scratch("marked.jsonl"),
        &[4000, 4000, 4000, 90_000],
        4000,
        4,
    );
    done(&r, 4);
    assert!(
        r.sent[0].system.contains("<<untrusted-"),
        "{}",
        r.sent[0].system
    );
    assert!(r.sent.iter().all(|s| s.system == r.sent[0].system));
    let last = &r.sent.last().unwrap().answers[3];
    assert!(
        last.starts_with("<<untrusted-")
            && last.contains("p4\n<</untrusted-") | last.contains("\n<</untrusted-"),
        "{}",
        &last[..60]
    );
    assert!(last.ends_with("ask for less at a time.)"));
}
