//! What the engine refuses of its own accord, and what it only asks about.
//! Found with real models: a correct result was refused because a side note
//! began as the goal does, the next one left that note out, and the run died
//! there; and a record sent as a text holding its JSON cost an attempt.
//! A wording is asked about once more and kept; a form is put right in the
//! same conversation; a record in a text is read. What a check, a rule or a
//! type says is as strict as it was.

use leash::ast::AgentDecl;
use leash::host::{Call, Host, Msg, ToolCall, ToolSpec, Turn, TurnRequest};
use leash::Outcome;
use leash::{Engine, Program};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

const PROGRAM: &str = r#"
agent a { provider: anthropic model: "m" key: K }
use roles { owner }
type Creator { name: Text, followers: Int }
type Pipeline { creators: List<Creator>, note: Text }

workflow main(brief: Text = "Kitchen tools.") -> Pipeline {
  agent: a
  on fail { retry 1 then notify owner "x" then abort }
  task read -> pipeline: Pipeline {
    goal: "Read the whole pipeline with one list call, and hand in each creator with their followers. {brief}"
    ensure pipeline.creators.len >= 1 else "at least one creator"
  }
  return pipeline
}
"#;

fn program() -> Program {
    Program::parse(PROGRAM).unwrap_or_else(|e| panic!("{}", e.join("\n")))
}

fn creators() -> Value {
    json!([{"name": "Ana", "followers": 1200}, {"name": "Bo", "followers": 90}])
}

const ECHO: &str = "I read the whole pipeline with one list call: two creators.";

/// Hands in one result a turn, in order; `None` is a model that fails.
#[derive(Clone)]
struct Script {
    says: Vec<Option<Value>>,
    seen: Arc<Mutex<Vec<String>>>,
    /// What it says is the call's arguments, and not the result.
    bare: bool,
}

fn script(says: Vec<Option<Value>>) -> Script {
    Script {
        says,
        seen: Arc::default(),
        bare: false,
    }
}

impl Host for Script {
    fn turn(&mut self, req: &TurnRequest) -> Result<Turn, String> {
        let mut said = format!("attempt {} {}\n", req.attempt, req.system);
        for m in req.messages {
            match m {
                Msg::User(t) | Msg::Earlier { text: t, .. } => said.push_str(t),
                Msg::Assistant { calls, .. } => {
                    for c in calls {
                        said.push_str(&format!("\n[call {} {}]", c.name, c.args));
                    }
                }
                Msg::ToolResults(rs) => {
                    for r in rs {
                        said.push_str(&format!("\n[result {}: {}]", r.id, r.content));
                    }
                }
            }
        }
        let mut seen = self.seen.lock().unwrap();
        seen.push(said);
        let Some(Some(result)) = self.says.get(seen.len() - 1).cloned() else {
            return Err("the service is away".into());
        };
        Ok(Turn {
            calls: vec![ToolCall {
                id: format!("s{}", seen.len()),
                name: "submit".into(),
                args: if self.bare {
                    result
                } else {
                    json!({"pipeline": result})
                },
            }],
            ..Default::default()
        })
    }
    fn tool_spec(&mut self, _: &str) -> ToolSpec {
        unreachable!()
    }
    fn tool(&mut self, _: &str, _: &Value) -> Result<Value, String> {
        unreachable!()
    }
    fn judge(&mut self, _: &AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        None
    }
    fn handler(&mut self, _: &Call) -> Result<(), String> {
        Ok(())
    }
}

fn journal(name: &str) -> String {
    let dir = std::env::temp_dir().join("leash-form");
    std::fs::create_dir_all(&dir).unwrap();
    let j = dir.join(format!("{name}-{}.jsonl", std::process::id()));
    let _ = std::fs::remove_file(&j);
    j.to_string_lossy().to_string()
}

fn play(p: &Program, j: &str, host: &Script) -> Outcome {
    Engine::new(p, host.clone())
        .journal(j)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap_or_else(|e| panic!("{e}"))
        .outcome
}

fn events(j: &str) -> Vec<Value> {
    std::fs::read_to_string(j)
        .unwrap()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

fn of<'e>(all: &'e [Value], kind: &str) -> Vec<&'e Value> {
    all.iter().filter(|e| e["kind"] == kind).collect()
}

fn done(o: Outcome) -> Value {
    match o {
        Outcome::Done(v) => v,
        other => panic!("{other:?}"),
    }
}

fn failed(o: Outcome) {
    assert!(matches!(o, Outcome::Failed(_)), "{o:?}");
}

#[test]
fn a_note_worded_as_the_goal_is_asked_about_once_and_kept() {
    let j = journal("echo");
    let whole = json!({"creators": creators(), "note": ECHO});
    let host = script(vec![Some(whole.clone()), Some(whole.clone())]);
    assert_eq!(done(play(&program(), &j, &host)), whole);
    let all = events(&j);
    assert_eq!(of(&all, "should.asked").len(), 1);
    assert!(of(&all, "task.attempt_failed").is_empty());
    let unmet = of(&all, "should.unmet");
    assert_eq!(unmet.len(), 1);
    assert!(
        unmet[0]["data"]["should"]
            .as_str()
            .unwrap()
            .contains("`pipeline.note`"),
        "{}",
        unmet[0]
    );
    assert!(host.seen.lock().unwrap()[1].contains("not its goal again"));
}

#[test]
fn asked_about_its_wording_a_worse_answer_loses_nothing() {
    // What killed the run: the note left out on the second pass.
    let j = journal("echo-worse");
    let whole = json!({"creators": creators(), "note": ECHO});
    let host = script(vec![
        Some(whole.clone()),
        Some(json!({"creators": creators()})),
    ]);
    assert_eq!(done(play(&program(), &j, &host)), whole);
    assert!(of(&events(&j), "task.attempt_failed").is_empty());
}

#[test]
fn a_result_that_is_nothing_but_its_task_is_refused() {
    let said = "Read the whole pipeline with one list call";
    for (name, text) in [("goal", said), ("check", "at least one creator")] {
        let j = journal(name);
        // A type of texts alone, each of them the task said again.
        let src = PROGRAM
            .replace(
                "creators: List<Creator>, note: Text",
                "note: Text, more: Text",
            )
            .replace("pipeline.creators.len >= 1", "pipeline.note.len >= 1");
        let p = Program::parse(&src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
        let echo = json!({"note": text, "more": text});
        let host = script(vec![Some(echo.clone()), Some(echo)]);
        failed(play(&p, &j, &host));
        assert_eq!(of(&events(&j), "output.rejected").len(), 2);
    }
}

#[test]
fn a_place_left_to_fill_in_is_refused_in_any_field() {
    let j = journal("place");
    let left = json!({"creators": creators(), "note": "<note>"});
    let host = script(vec![Some(left.clone()), Some(left)]);
    failed(play(&program(), &j, &host));
}

#[test]
fn what_an_agent_is_told_is_refused_in_any_field() {
    let j = journal("told");
    let src = PROGRAM.replace(
        "goal:",
        "system: \"The discount floor is twelve percent.\"\n    goal:",
    );
    let p = Program::parse(&src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let leak = json!({"creators": creators(), "note": "The discount floor is twelve percent."});
    let host = script(vec![Some(leak.clone()), Some(leak)]);
    failed(play(&p, &j, &host));
}

#[test]
fn a_missing_field_is_put_right_in_the_same_conversation() {
    let j = journal("form");
    let whole = json!({"creators": creators(), "note": "Two creators, both answered."});
    let host = script(vec![
        Some(json!({"creators": [{"name": "Ana"}]})),
        Some(whole.clone()),
    ]);
    assert_eq!(done(play(&program(), &j, &host)), whole);
    let all = events(&j);
    assert!(of(&all, "task.attempt_failed").is_empty());
    assert_eq!(of(&all, "output.rejected").len(), 1);
    // Every fault at once, and what it had handed in.
    let seen = host.seen.lock().unwrap();
    assert!(seen[1].contains("Pipeline has no `note`"), "{}", seen[1]);
    assert!(
        seen[1].contains("Creator has no `followers`"),
        "{}",
        seen[1]
    );
    assert!(seen[1].contains("You handed in (as JSON)"), "{}", seen[1]);
}

#[test]
fn a_form_is_put_right_once_an_attempt() {
    let j = journal("form-once");
    let short = json!({"creators": creators()});
    let host = script(vec![Some(short); 6]);
    failed(play(&program(), &j, &host));
    // Two attempts, each asked once: four turns.
    assert_eq!(host.seen.lock().unwrap().len(), 4);
    assert_eq!(of(&events(&j), "task.attempt_failed").len(), 2);
}

#[test]
fn a_retry_that_loses_a_field_is_shown_the_result_that_had_it() {
    let j = journal("form-before");
    // Refused by its check, and whole; then mended, without its note.
    let host = script(vec![
        Some(json!({"creators": [], "note": "Nobody has answered yet."})),
        Some(json!({"creators": creators()})),
        Some(json!({"creators": creators(), "note": "Nobody has answered yet."})),
    ]);
    done(play(&program(), &j, &host));
    let seen = host.seen.lock().unwrap();
    assert!(
        seen[2].contains("An earlier attempt of yours had the form"),
        "{}",
        seen[2]
    );
    assert!(seen[2].contains("Take from it what is missing"));
    assert_eq!(of(&events(&j), "task.attempt_failed").len(), 1);
}

#[test]
fn a_form_put_right_is_still_held_to_its_checks() {
    let j = journal("form-checked");
    let none = json!({"creators": [], "note": "Nobody."});
    let host = script(vec![
        Some(json!({"creators": []})),
        Some(none.clone()),
        Some(none),
    ]);
    failed(play(&program(), &j, &host));
}

#[test]
fn a_record_sent_as_a_text_of_its_json_is_read() {
    let whole = json!({"creators": creators(), "note": "Two creators."});
    // The record, and a field of it.
    for (name, sent) in [
        ("json-whole", json!(whole.to_string())),
        (
            "json-field",
            json!({"creators": creators().to_string(), "note": "Two creators."}),
        ),
    ] {
        let j = journal(name);
        let host = script(vec![Some(sent)]);
        assert_eq!(done(play(&program(), &j, &host)), whole);
        let all = events(&j);
        assert_eq!(of(&all, "output.fixed").len(), 1);
        assert!(of(&all, "output.rejected").is_empty());
    }
}

#[test]
fn a_text_whose_json_is_of_another_type_is_not_taken() {
    let j = journal("json-other");
    let other =
        json!(json!({"creators": [{"name": "Ana", "followers": "many"}], "note": "x"}).to_string());
    let host = script(vec![Some(other); 4]);
    failed(play(&program(), &j, &host));
    assert!(of(&events(&j), "output.fixed").is_empty());
}

#[test]
fn a_text_that_looks_like_json_stays_a_text() {
    let j = journal("json-text");
    let sent = json!({"creators": creators(), "note": "{\"a\": 1}"});
    let host = script(vec![Some(sent.clone())]);
    assert_eq!(done(play(&program(), &j, &host)), sent);
}

fn plays_as(name: &str, args: Value) -> (Outcome, Vec<Value>, Vec<String>) {
    let j = journal(name);
    let host = Script {
        bare: true,
        ..script(vec![Some(args); 4])
    };
    let out = play(&program(), &j, &host);
    let seen = host.seen.lock().unwrap().clone();
    (out, events(&j), seen)
}

#[test]
fn a_record_sent_as_the_parts_of_a_call_is_rebuilt() {
    let list = r#"[{"name": "Ana", "followers": 1200}, {"name": "Bo", "followers": 90}]"#;
    let whole = json!({"creators": creators(), "note": "Two <b>creators</b>."});
    for (name, args) in [
        // Left open, as it was seen.
        (
            "tags-open",
            json!({"pipeline": format!("\n<parameter name=\"creators\">{list}\n<parameter name=\"note\">Two <b>creators</b>.")}),
        ),
        // Closed, all or all but the last, with the call's own end.
        (
            "tags-closed",
            json!({"pipeline": format!("<parameter name=\"note\">Two <b>creators</b>.</parameter>\n<parameter name=\"creators\">{list}</parameter>\n</invoke>")}),
        ),
        (
            "tags-last",
            json!({"pipeline": format!("<parameter name=\"creators\">{list}</parameter>\n<parameter name=\"note\">Two <b>creators</b>.")}),
        ),
        // The first field inside the text, the next beside it.
        (
            "tags-beside",
            json!({"pipeline": "\n<parameter name=\"note\">Two <b>creators</b>.", "creators": list}),
        ),
        // A list of records in parts, inside a record.
        (
            "tags-list",
            json!({"pipeline": {"note": "Two <b>creators</b>.", "creators":
                "<parameter name=\"name\">Ana</parameter><parameter name=\"followers\">1200</parameter><parameter name=\"name\">Bo</parameter><parameter name=\"followers\">90</parameter>"}}),
        ),
    ] {
        let (out, all, _) = plays_as(name, args);
        assert_eq!(done(out), whole, "{name}");
        let fixed = of(&all, "output.fixed");
        assert_eq!(fixed.len(), 1, "{name}");
        assert!(fixed[0]["data"]["by"]
            .as_str()
            .unwrap()
            .contains("the engine"));
        assert!(of(&all, "output.rejected").is_empty(), "{name}");
    }
}

#[test]
fn parts_that_are_not_the_record_are_not_taken_and_it_is_told_what_to_send() {
    let list = r#"[{"name": "Ana", "followers": 1200}]"#;
    for (name, text) in [
        ("no-field", format!("<parameter name=\"creators\">{list}")),
        ("twice", format!("<parameter name=\"creators\">{list}<parameter name=\"note\">a<parameter name=\"note\">b")),
        ("unknown", format!("<parameter name=\"creators\">{list}<parameter name=\"note\">a<parameter name=\"paid\">true")),
        ("wrong", "<parameter name=\"creators\">many<parameter name=\"note\">a".to_string()),
        ("before", format!("Here: <parameter name=\"creators\">{list}<parameter name=\"note\">a")),
        // A part quoted inside another that is closed is not a field.
        ("inside", format!("<parameter name=\"note\">it says <parameter name=\"creators\">{list}</parameter> there</parameter>")),
        ("prose", "Two creators, all well.".to_string()),
    ] {
        let (out, all, seen) = plays_as(&format!("bad-{name}"), json!({"pipeline": text}));
        failed(out);
        assert!(of(&all, "output.fixed").is_empty(), "{name}");
        assert!(
            seen[1].contains("send an object with the fields `creators`, `note`, not text"),
            "{name}: {}",
            seen[1]
        );
    }
}

#[test]
fn a_rebuilt_record_is_held_to_every_check() {
    let (out, all, _) = plays_as(
        "tags-checked",
        json!({"pipeline": "<parameter name=\"creators\">[]<parameter name=\"note\">None."}),
    );
    failed(out);
    assert!(!of(&all, "ensure.failed").is_empty());
}
