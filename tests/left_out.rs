//! Who is told of a step that fails in an `isolated` loop. Found on a page an
//! owner reads: four cards saying "the daily run stopped before its note" of
//! two runs that had gone on and ended well, and as many in the words of the
//! program, with its paths and its lines.

use leash::host::{open_spec, Call, Host, ToolCall, ToolSpec, Turn, TurnRequest};
use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};

/// Hands in "boom" for a goal that says "bad", and "ok" for any other.
struct Agent;

impl Host for Agent {
    fn turn(&mut self, req: &TurnRequest) -> Result<Turn, String> {
        let text = if req.goal.contains("bad") {
            "boom"
        } else {
            "ok"
        };
        Ok(Turn {
            text: String::new(),
            calls: vec![ToolCall {
                id: "1".into(),
                name: "submit".into(),
                args: json!({"text": text}),
            }],
            raw: Value::Null,
            input_tokens: 1,
            output_tokens: 1,
            cache_read: 0,
            cache_write: 0,
            paid: None,
        })
    }
    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        open_spec(full)
    }
    fn tool(&mut self, _: &str, _: &Value) -> Result<Value, String> {
        Err("no tool".into())
    }
    fn judge(&mut self, _: &leash::ast::AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        None
    }
    fn handler(&mut self, _: &Call) -> Result<(), String> {
        Ok(())
    }
    fn fork(&self) -> Option<Box<dyn Host>> {
        Some(Box::new(Agent))
    }
}

/// How the run ended, what `owner` was told, in order, and the journal.
fn play(src: &str) -> (Outcome, Vec<String>, Vec<Value>) {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let j = std::env::temp_dir().join(format!("leash-left-out-{}-{n}.jsonl", std::process::id()));
    let _ = std::fs::remove_file(&j);
    let j = j.to_string_lossy().to_string();
    let p = Program::parse(src).unwrap_or_else(|e| panic!("{}\n{src}", e.join("\n")));
    let run = || {
        Engine::new(&p, Agent)
            .journal(&j)
            .run(Some("main"), &json!({}), &json!({}), "owner")
            .unwrap()
            .outcome
    };
    let read = || -> Vec<Value> {
        let text = std::fs::read_to_string(&j).unwrap();
        text.lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    };
    let out = run();
    let events = read();
    // Played again from its journal, it says nothing more.
    run();
    assert_eq!(read().len(), events.len());
    let told = events
        .iter()
        .filter(|e| e["kind"] == "notify.sent")
        .map(|e| e["data"]["message"].as_str().unwrap().to_string())
        .collect();
    (out, told, events)
}

fn step(fail: &str) -> String {
    format!(
        "task step -> text: Text {{ goal: \"Do {{n}}\" tools: [] ensure text != \"boom\" {fail} }}"
    )
}

/// A workflow whose own `on fail` tells the owner that it stopped.
fn daily(how: &str, body: &str, after: &str) -> String {
    format!(
        r#"
use roles {{ owner }}
agent a {{ provider: http url: "http://agent.invalid" }}
workflow inner(n: Text) -> Text {{
  agent: a
  on fail {{ retry 0 then notify owner "Inner stopped" then abort }}
  {STEP}
  return text
}}
workflow main() -> Text {{
  agent: a
  access {{ run: [owner] decide: [owner] }}
  on fail {{ retry 1 then notify owner "The daily run stopped" then abort }}
  let done = for n in ["good", "bad 1", "bad 2"] {how} {{
    {body}
    yield text
  }}
  {after}
}}
"#,
        STEP = step("")
    )
}

const READ: &str = "return done.join(\",\") + \" | {lost.len}\"";
const UNREAD: &str = "return done.join(\",\")";

fn count(events: &[Value], kind: &str) -> usize {
    events.iter().filter(|e| e["kind"] == kind).count()
}

#[test]
fn a_run_that_goes_on_does_not_say_it_stopped() {
    for how in ["isolated as lost", "parallel 3 isolated as lost"] {
        let (out, told, events) = play(&daily(how, &step(""), READ));
        assert!(matches!(&out, Outcome::Done(v) if v == "ok | 2"), "{out:?}");
        assert!(told.is_empty(), "{told:?}");
        // On record with why; and the workflow's `retry 1` was given.
        assert_eq!(count(&events, "item.failed"), 2);
        assert_eq!(count(&events, "task.attempt_failed"), 4);
    }
}

#[test]
fn a_run_that_then_fails_says_so_once() {
    for how in ["isolated as lost", "parallel 3 isolated as lost"] {
        // Of itself, by a breaker, and by a step that stands in no such loop.
        let of_itself = daily(how, &step(""), &format!("ensure lost.len == 0\n  {READ}"));
        let last = "task last -> text: Text { goal: \"bad\" tools: [] ensure text != \"boom\" }";
        let by_a_step = daily(
            how,
            &step(""),
            &format!("{last}\n  return text + \"{{lost.len}}\""),
        );
        let by_trip = daily(&format!("{how} trip 2"), &step(""), READ);
        for src in [of_itself, by_a_step, by_trip] {
            let (out, told, _) = play(&src);
            assert!(matches!(out, Outcome::Failed(_)), "{out:?}");
            let n = told
                .iter()
                .filter(|t| *t == "The daily run stopped")
                .count();
            assert_eq!(n, 1, "{told:?}");
        }
    }
}

#[test]
fn what_a_step_says_of_itself_is_said() {
    let own = step("on fail { notify owner \"{n} is left for you\" then abort }");
    let (_, told, _) = play(&daily("isolated as lost", &own, READ));
    assert_eq!(told, ["bad 1 is left for you", "bad 2 is left for you"]);
}

#[test]
fn a_workflow_an_item_runs_has_failed_and_says_so() {
    let (out, told, _) = play(&daily("isolated as lost", "run inner(n) -> text", READ));
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    assert_eq!(told.len(), 2, "{told:?}");
    assert!(told.iter().all(|t| t == "Inner stopped"), "{told:?}");
}

#[test]
fn a_check_of_the_loops_own_steps_is_a_reason_and_no_notice() {
    let body = "let text = n\n    ensure text == \"good\"";
    let (out, told, events) = play(&daily("isolated as lost", body, READ));
    assert!(
        matches!(&out, Outcome::Done(v) if v == "good | 2"),
        "{out:?}"
    );
    assert!(told.is_empty(), "{told:?}");
    assert_eq!(count(&events, "item.failed"), 2);
}

#[test]
fn losses_nothing_reads_are_warned_of_and_told_in_plain_words() {
    let plain = ["2 of 3 could not be done and were left out; the run went on without them"];
    let warned = |src: &str| Program::parse(src).unwrap().loss_warnings();
    let unread = daily("isolated as lost", &step(""), UNREAD);
    assert_eq!(play(&unread).1, plain);
    let w = warned(&unread);
    assert_eq!(w.len(), 1, "{w:?}");
    assert!(w[0].contains("warning: nothing reads `lost`"), "{w:?}");
    assert!(w[0].contains("`_lost`"), "{w:?}");
    // Said not to matter, or read, here in a text: neither.
    let meant = daily("isolated as _lost", &step(""), UNREAD);
    let read = daily("isolated as lost", &step(""), READ);
    for src in [meant, read] {
        assert!(warned(&src).is_empty());
        let (_, told, events) = play(&src);
        assert!(told.is_empty(), "{told:?}");
        assert_eq!(count(&events, "item.failed"), 2);
    }
}
