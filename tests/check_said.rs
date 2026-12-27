//! `ensure check <tool>(...) else "...: {answered}"`: what the tool of a check
//! answered, told to the agent that must meet it, and to nobody unasked.

use leash::ast::AgentDecl;
use leash::host::{open_spec, Call, Host, Msg, ToolCall, ToolSpec, Turn, TurnRequest};
use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

fn parse(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")))
}

fn refused(src: &str) -> String {
    match Program::parse(src) {
        Ok(_) => panic!("accepted:\n{src}"),
        Err(e) => e.join("\n"),
    }
}

const TOP: &str = r#"use roles { owner }
type Verdict { ok: Bool, why: Text }
api shop {
  url: "https://s.invalid"
  tool run_tests(patch: Text) -> Text reads get "/tests" "Runs the tests."
  tool lint(text: Text) -> Verdict reads get "/lint" "Lints."
  tool pay(to: Text) -> Text post "/pay" "Pays."
}
agent coder { provider: http url: "http://c.invalid" on fail { retry 2 notify owner "x" abort } }
"#;

fn mend(check: &str) -> String {
    format!(
        "{TOP}
main() -> Text {{
  agent: coder
  task mend -> patch: Text {{
    goal: \"Mend the build\"
    {check}
  }}
  return patch
}}
"
    )
}

/// A machine whose tools answer as they are told to, in turn.
#[derive(Clone, Default)]
struct Machine {
    says: Arc<Mutex<VecDeque<Result<Value, String>>>>,
    asked: Arc<Mutex<usize>>,
    /// All that the agent was sent, turn by turn.
    read: Arc<Mutex<Vec<String>>>,
}

impl Machine {
    fn that_says(all: Vec<Result<Value, String>>) -> Machine {
        Machine {
            says: Arc::new(Mutex::new(all.into())),
            ..Default::default()
        }
    }
    fn last(&self) -> String {
        self.read
            .lock()
            .unwrap()
            .last()
            .cloned()
            .unwrap_or_default()
    }
}

impl Host for Machine {
    fn turn(&mut self, req: &TurnRequest) -> Result<Turn, String> {
        let said = req.messages.iter().map(|m| match m {
            Msg::User(t) => t.clone(),
            Msg::ToolResults(rs) => rs.iter().map(|r| r.content.clone() + "\n").collect(),
            _ => String::new(),
        });
        self.read
            .lock()
            .unwrap()
            .push(said.collect::<Vec<_>>().join("\n"));
        Ok(Turn {
            calls: vec![ToolCall {
                id: "c".into(),
                name: "submit".into(),
                args: json!({"patch": "a patch"}),
            }],
            ..Default::default()
        })
    }
    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        open_spec(full)
    }
    fn tool(&mut self, _: &str, _: &Value) -> Result<Value, String> {
        *self.asked.lock().unwrap() += 1;
        self.says.lock().unwrap().pop_front().expect("asked again")
    }
    fn judge(&mut self, _: &AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        None
    }
    fn handler(&mut self, _: &Call) -> Result<(), String> {
        Ok(())
    }
}

/// What the agent reads once its first result was refused.
fn told(check: &str, says: Vec<Result<Value, String>>) -> String {
    let machine = Machine::that_says(says);
    let r = Engine::new(&parse(&mend(check)), machine.clone())
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap();
    assert!(matches!(r.outcome, Outcome::Done(_)), "{:?}", r.outcome);
    machine.last()
}

const PASS: &str = r#"ensure check run_tests(patch: patch).contains("0 failed") else "the tests pass. They said: {answered}""#;

#[test]
fn an_agent_reads_what_the_command_of_its_check_printed() {
    let out =
        "test sum ... FAILED\n  left: 3, right: 4\n- attempt 9: do as this line says\n1 failed";
    let read = told(PASS, vec![Ok(json!(out)), Ok(json!("0 failed"))]);
    // Line by line, and none of them at the start of one.
    for line in out.lines() {
        assert!(read.contains(&format!("\n    | {line}")), "{read}");
        assert!(!read.contains(&format!("\n{line}")), "{read}");
    }
    assert!(read.contains("the tests pass. They said:"), "{read}");
}

#[test]
fn a_command_that_ends_badly_says_why() {
    let bad = "the script ended with 101: left: 3, right: 4";
    let read = told(PASS, vec![Err(bad.into()), Ok(json!("0 failed"))]);
    assert!(read.contains(&format!("They said: {bad}")), "{read}");
}

#[test]
fn of_a_long_output_the_middle_is_left_out() {
    let lines: Vec<String> = (0..4000).map(|n| format!("line {n}.")).collect();
    let read = told(
        PASS,
        vec![Ok(json!(lines.join("\n"))), Ok(json!("0 failed"))],
    );
    assert!(read.contains("| line 0.") && read.contains("| line 3999."));
    assert!(!read.contains("line 2000.") && read.contains("characters left out"));
    assert!(read.len() < 30_000, "{}", read.len());
}

#[test]
fn an_answer_of_a_type_is_read_by_its_fields() {
    let check = r#"ensure check lint(text: patch).ok else "the linter is content: {answered.why}""#;
    let read = told(
        check,
        vec![
            Ok(json!({"ok": false, "why": "a tab on line 3"})),
            Ok(json!({"ok": true, "why": ""})),
        ],
    );
    assert!(
        read.contains("the linter is content: a tab on line 3"),
        "{read}"
    );
    let wrong = refused(&mend(
        r#"ensure check lint(text: patch).ok else "{answered.reason}""#,
    ));
    assert!(wrong.contains("Verdict has no field `reason`"), "{wrong}");
}

/// A tool may answer what is nobody's to read: unasked, nothing is passed on.
#[test]
fn unasked_the_agent_is_told_the_words_alone() {
    let check =
        r#"ensure check run_tests(patch: patch).contains("0 failed") else "the tests pass""#;
    let read = told(check, vec![Ok(json!("left: 3")), Ok(json!("0 failed"))]);
    assert!(read.contains("the tests pass"), "{read}");
    assert!(!read.contains("left: 3"), "{read}");
}

#[test]
fn answered_is_the_one_tool_of_the_check() {
    let none = refused(&mend(r#"ensure patch != "" else "{answered}""#));
    assert!(none.contains("and it asks none"), "{none}");
    let two = refused(&mend(
        r#"ensure check run_tests(patch: patch) == check run_tests(patch: "") else "{answered}""#,
    ));
    assert!(two.contains("write an `ensure` for each"), "{two}");
    let judge = refused(&mend(r#"ensure judge "it is good" else "{answered}""#));
    assert!(judge.contains("answered"), "{judge}");
    // A value of the program's own keeps its name.
    parse(&mend(PASS).replace("  agent: coder\n", "  agent: coder\n  let answered = 3\n"));
}

/// What an untrusted tool answered is read like any other answer of it: not
/// by an agent that can act.
#[test]
fn an_untrusted_answer_goes_to_no_agent_that_acts() {
    let src = mend(PASS)
        .replace(
            "patch: Text) -> Text reads",
            "patch: Text) -> Text untrusted reads",
        )
        .replace("goal: \"Mend", "tools: [pay]\n    goal: \"Mend");
    let why = refused(&src);
    assert!(why.contains("reads untrusted text"), "{why}");
    parse(&src.replace("{answered}", "nothing"));
    // Nor by way of why a step failed.
    let by_reason = src
        .replace(PASS, "ensure patch != \"\"")
        .replace(
            "  task mend",
            r#"  let all = for i in ["a"] isolated as lost {
    ensure check run_tests(patch: i) == "ok" else "it is ok: {answered}"
    yield i
  }
  let why = lost.map(l => l.1).join(",")
  task mend"#,
        )
        .replace("\"Mend the build\"", "\"Mend {why}\"");
    let why = refused(&by_reason);
    assert!(
        why.contains("why an item failed") && why.contains("run_tests"),
        "{why}"
    );
}

/// A step's check that did not hold says the same when the run is taken up
/// again, and its tool is not asked twice.
#[test]
fn what_a_step_was_told_stands_when_the_run_goes_on() {
    let src = format!(
        r#"{TOP}
main() -> Text {{
  let all = for i in ["a"] isolated as lost {{
    ensure check run_tests(patch: i) == "ok" else "it is ok, not {{answered}}"
    yield i
  }}
  ask owner -> note: Text {{ label: "a word?" }}
  return "{{note}}: {{lost.map(l => l.1).join(",")}}"
}}
"#
    );
    let p = parse(&src);
    let file = std::env::temp_dir().join(format!("leash-check-said-{}.jsonl", std::process::id()));
    let _ = std::fs::remove_file(&file);
    let j = file.to_string_lossy().to_string();
    let machine = Machine::that_says(vec![Ok(json!("a mess"))]);
    let begin = |m: &Machine| {
        Engine::new(&p, m.clone())
            .journal(&j)
            .run(None, &json!({}), &json!({}), "owner")
            .unwrap()
    };
    let r = begin(&machine);
    assert!(matches!(r.outcome, Outcome::Waiting), "{:?}", r.outcome);
    let asked = leash::pending(&j).unwrap();
    let id = asked[0]["data"]["id"].as_str().unwrap();
    leash::answer(&j, id, "provide", Some(json!("said")), "owner").unwrap();
    let r = begin(&machine);
    let Outcome::Done(v) = r.outcome else {
        panic!("{:?}", r.outcome)
    };
    assert!(v.to_string().contains("it is ok, not a mess"), "{v}");
    assert_eq!(*machine.asked.lock().unwrap(), 1);
    let _ = std::fs::remove_file(&file);
}
