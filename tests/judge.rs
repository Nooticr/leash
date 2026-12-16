//! `ensure judge by <agent>` and `ensure judge by [a, b, c] quorum N`: another
//! agent judges, says why when it says no, and the writer is told.

use leash::host::{open_spec, Call, Host, ToolCall, ToolSpec, Turn, TurnRequest};
use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

fn parse(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}", e.join("\n")))
}

fn refused(src: &str) -> String {
    match Program::parse(src) {
        Ok(_) => panic!("accepted:\n{src}"),
        Err(e) => e.join("\n"),
    }
}

const AGENTS: &str = r#"
use roles { owner }
agent writer { provider: http url: "http://w.invalid" }
agent expert { provider: http url: "http://e.invalid" }
agent critic { provider: http url: "http://c.invalid" }
agent checker { provider: http url: "http://k.invalid" }
"#;

fn program(ensure: &str) -> String {
    format!(
        r#"{AGENTS}
workflow main() -> Text {{
  agent: writer
  return task "Reply" {{
    ensure answer.words >= 2
    {ensure}
  }}
}}
"#
    )
}

/// What each judge says, verdict and reason, in turn.
type Verdicts = Arc<Mutex<HashMap<String, Vec<(bool, String)>>>>;

#[derive(Clone, Default)]
struct Mock {
    /// What each judge answers, in turn.
    said: Verdicts,
    /// Who was asked, in order, and what the model saw.
    asked: Arc<Mutex<Vec<(String, String)>>>,
    turns: Arc<Mutex<Vec<String>>>,
    models: Arc<Mutex<usize>>,
}

impl Mock {
    fn says(self, who: &str, v: &[(bool, &str)]) -> Self {
        self.said.lock().unwrap().insert(
            who.into(),
            v.iter().map(|(b, w)| (*b, w.to_string())).collect(),
        );
        self
    }
}

impl Host for Mock {
    fn turn(&mut self, req: &TurnRequest) -> Result<Turn, String> {
        *self.models.lock().unwrap() += 1;
        let sent: String = req
            .messages
            .iter()
            .map(|m| format!("{m:?}"))
            .collect::<Vec<_>>()
            .join("\n");
        self.turns.lock().unwrap().push(sent);
        let n = self.turns.lock().unwrap().len();
        Ok(Turn {
            calls: vec![ToolCall {
                id: format!("c{n}"),
                name: "submit".into(),
                args: json!({"answer": format!("reply number {n} for ana@example.com")}),
            }],
            ..Default::default()
        })
    }
    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        open_spec(full)
    }
    fn tool(&mut self, _: &str, _: &Value) -> Result<Value, String> {
        Ok(json!("ok"))
    }
    fn judge(&mut self, a: &leash::ast::AgentDecl, t: &str, p: &str, o: &Value) -> Option<bool> {
        self.judge_why(a, t, p, o).map(|v| v.0)
    }
    fn judge_why(
        &mut self,
        a: &leash::ast::AgentDecl,
        _: &str,
        _: &str,
        o: &Value,
    ) -> Option<(bool, String)> {
        self.asked
            .lock()
            .unwrap()
            .push((a.name.clone(), o.to_string()));
        let mut said = self.said.lock().unwrap();
        let list = said.get_mut(&a.name)?;
        if list.len() > 1 {
            Some(list.remove(0))
        } else {
            list.first().cloned()
        }
    }
    fn handler(&mut self, _: &Call) -> Result<(), String> {
        Ok(())
    }
}

fn journal(name: &str) -> String {
    let p = std::env::temp_dir().join(format!("leash-judge-{}-{name}.jsonl", std::process::id()));
    let _ = std::fs::remove_file(&p);
    p.to_string_lossy().into()
}

fn events(path: &str) -> Vec<Value> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

fn run(p: &Program, host: Mock, j: &str) -> Outcome {
    Engine::new(p, host)
        .journal(j)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap()
        .outcome
}

// ------------------------------------------------------------- compiler

#[test]
fn an_unknown_judge_is_refused_with_a_hint() {
    let e = refused(&program(r#"ensure judge by expret "polite""#));
    assert!(
        e.contains("expret") && e.contains("did you mean `expert`"),
        "{e}"
    );
}

#[test]
fn a_quorum_is_within_the_judges() {
    let e = refused(&program(
        r#"ensure judge by [expert, critic] quorum 3 "polite""#,
    ));
    assert!(e.contains("quorum 3"), "{e}");
    let e = refused(&program(
        r#"ensure judge by [expert, critic] quorum 0 "polite""#,
    ));
    assert!(e.contains("quorum"), "{e}");
    let e = refused(&program(r#"ensure judge by expert quorum 1 "polite""#));
    assert!(e.contains("list of judges"), "{e}");
    let e = refused(&program(r#"ensure judge by [expert, expert] "polite""#));
    assert!(e.contains("named twice"), "{e}");
    let e = refused(&program(r#"ensure judge by [expert] "polite""#));
    assert!(e.contains("two at least"), "{e}");
}

#[test]
fn a_task_cannot_rest_on_judges_alone() {
    let src = format!(
        r#"{AGENTS}
workflow main() -> Text {{
  agent: writer
  return task "Reply" {{ ensure judge by [expert, critic] quorum 1 "polite" }}
}}
"#
    );
    let e = refused(&src);
    assert!(e.contains("rests on `judge` alone"), "{e}");
}

#[test]
fn the_same_agent_may_judge_its_own_work_and_the_old_form_stands() {
    parse(&program(r#"ensure judge by writer "polite""#));
    parse(&program(r#"ensure judge "polite""#));
}

// ------------------------------------------------------------- running

const QUORUM: &str =
    r#"ensure judge by [expert, critic, checker] quorum 2 "it says when" else "say when""#;

#[test]
fn two_of_three_pass_and_the_third_is_not_asked() {
    let p = parse(&program(QUORUM));
    let host = Mock::default()
        .says("expert", &[(true, "")])
        .says("critic", &[(true, "")])
        .says("checker", &[(false, "never asked")]);
    let asked = host.asked.clone();
    let j = journal("early");
    assert!(matches!(run(&p, host, &j), Outcome::Done(_)));
    let who: Vec<String> = asked.lock().unwrap().iter().map(|a| a.0.clone()).collect();
    assert_eq!(who, ["expert", "critic"]);
    let ev = events(&j);
    let vote = ev
        .iter()
        .find(|e| e["kind"] == "judge.voted")
        .expect("a vote");
    assert_eq!(vote["data"]["yes"], 2);
    assert_eq!(vote["data"]["quorum"], 2);
    assert_eq!(vote["data"]["passed"], true);
    assert_eq!(vote["data"]["skipped"], json!(["checker"]));
    // Each judge's turn is under its own name.
    let turns: Vec<&str> = ev
        .iter()
        .filter(|e| e["kind"] == "agent.turn" && e["data"]["judge"] == true)
        .filter_map(|e| e["data"]["agent"].as_str())
        .collect();
    assert_eq!(turns, ["expert", "critic"]);
    let a = p.audit(&j).unwrap();
    assert!(a.problems.is_empty(), "{:?}", a.problems);
}

#[test]
fn the_reasons_of_those_who_said_no_go_back_to_the_writer() {
    let p = parse(&program(QUORUM));
    let host = Mock::default()
        .says("expert", &[(true, "")])
        .says("critic", &[(false, "it never says when"), (true, "")])
        .says("checker", &[(false, "no date"), (true, "")]);
    let turns = host.turns.clone();
    let models = host.models.clone();
    let j = journal("reasons");
    assert!(matches!(run(&p, host.clone(), &j), Outcome::Done(_)));
    assert_eq!(*models.lock().unwrap(), 2);
    let second = turns.lock().unwrap()[1].clone();
    assert!(second.contains("critic: it never says when"), "{second}");
    assert!(second.contains("checker: no date"), "{second}");
    assert!(second.contains("say when"), "{second}");
    // Played again from the journal: no model of any kind.
    let asked = host.asked.lock().unwrap().len();
    assert!(matches!(run(&p, host.clone(), &j), Outcome::Done(_)));
    assert_eq!(*models.lock().unwrap(), 2);
    assert_eq!(host.asked_len(), asked);
    let a = p.audit(&j).unwrap();
    assert!(a.problems.is_empty(), "{:?}", a.problems);
}

impl Mock {
    fn asked_len(&self) -> usize {
        self.asked.lock().unwrap().len()
    }
}

#[test]
fn a_judge_that_is_not_the_writer_says_why_it_says_no() {
    let p = parse(&program(r#"ensure judge by expert "polite" else "kinder""#));
    let host = Mock::default().says("expert", &[(false, "too curt"), (true, "")]);
    let turns = host.turns.clone();
    let j = journal("single");
    assert!(matches!(run(&p, host, &j), Outcome::Done(_)));
    let second = turns.lock().unwrap()[1].clone();
    assert!(
        second.contains("too curt") && second.contains("kinder"),
        "{second}"
    );
}

#[test]
fn a_judge_that_cannot_be_reached_is_a_no() {
    let p = parse(&program(r#"ensure judge by [expert, critic] "polite""#));
    // Nobody answers: the task fails after its tries.
    let out = run(&p, Mock::default(), &journal("silent"));
    assert!(!matches!(out, Outcome::Done(_)), "{out:?}");
}

#[test]
fn the_judges_own_data_policy_masks_what_it_reads() {
    let src = format!(
        "{}\npolicy for expert {{ mask emails before model }}\n",
        program(r#"ensure judge by [expert, critic] "polite""#)
    );
    let p = parse(&src);
    let host = Mock::default()
        .says("expert", &[(true, "")])
        .says("critic", &[(true, "")]);
    let asked = host.asked.clone();
    assert!(matches!(run(&p, host, &journal("mask")), Outcome::Done(_)));
    let seen = asked.lock().unwrap().clone();
    let of = |n: &str| seen.iter().find(|a| a.0 == n).unwrap().1.clone();
    assert!(
        !of("expert").contains("ana@example.com"),
        "{}",
        of("expert")
    );
    assert!(of("critic").contains("ana@example.com"), "{}", of("critic"));
}

#[test]
fn the_example_passes_its_own_tests() {
    let program = Program::load("examples/judge").unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let reports = program.test();
    assert_eq!(reports.len(), 4);
    for r in reports {
        assert!(
            r.failures.is_empty(),
            "test \"{}\":\n{}",
            r.name,
            r.failures.join("\n")
        );
    }
}
