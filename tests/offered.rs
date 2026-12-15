//! A workflow offered to an agent as a tool: what the agent is shown, what a
//! call does and gives back, its failure, the journal and a crash, the
//! policy, untrusted text, rings and depth, a person asked inside it, and
//! tests that script it.

use leash::board::FileBoard;
use leash::host::{open_spec, Call, Host, Msg, ToolCall, ToolSpec, Turn, TurnRequest};
use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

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

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("leash-offered-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn events(journal: &str) -> Vec<Value> {
    std::fs::read_to_string(journal)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn count(evs: &[Value], kind: &str) -> usize {
    evs.iter().filter(|e| e["kind"] == kind).count()
}

/// Plays, for each task by name, its turns in order: one call a turn. Keeps
/// what each turn was offered, what the agent was told, and the tools sent.
#[derive(Clone, Default)]
struct Studio {
    turns: Arc<Mutex<Vec<(&'static str, VecDeque<(&'static str, Value)>)>>>,
    asked: Arc<Mutex<Vec<String>>>,
    offered: Arc<Mutex<Vec<(String, Vec<ToolSpec>)>>>,
    told: Arc<Mutex<Vec<String>>>,
    sent: Arc<Mutex<Vec<(String, Value)>>>,
}

impl Studio {
    fn new(script: Vec<(&'static str, Vec<(&'static str, Value)>)>) -> Studio {
        Studio {
            turns: Arc::new(Mutex::new(
                script.into_iter().map(|(t, v)| (t, v.into())).collect(),
            )),
            ..Default::default()
        }
    }
    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
    fn told(&self) -> Vec<String> {
        self.told.lock().unwrap().clone()
    }
}

impl Host for Studio {
    fn turn(&mut self, req: &TurnRequest) -> Result<Turn, String> {
        if let Some(Msg::ToolResults(rs)) = req.messages.last() {
            self.told.lock().unwrap().extend(rs.iter().map(|r| r.content.clone()));
        }
        self.asked.lock().unwrap().push(req.task.to_string());
        self.offered
            .lock()
            .unwrap()
            .push((req.task.to_string(), req.tools.to_vec()));
        let mut turns = self.turns.lock().unwrap();
        let next = turns
            .iter_mut()
            .find(|(t, q)| *t == req.task && !q.is_empty())
            .and_then(|(_, q)| q.pop_front());
        let (name, args) = next.unwrap_or(("submit", json!({"out": "nothing scripted"})));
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
    fn tool(&mut self, full: &str, args: &Value) -> Result<Value, String> {
        self.sent.lock().unwrap().push((full.to_string(), args.clone()));
        Ok(json!("posted"))
    }
    fn judge(&mut self, _: &leash::ast::AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        Some(true)
    }
    fn handler(&mut self, _: &Call) -> Result<(), String> {
        Ok(())
    }
}

const STUDIO: &str = r#"
agent a { provider: http url: "http://agent.invalid" }
use roles { owner, designer }
tools shop {
  url: "http://shop.invalid/mcp"
  tool post_picture(path: Text, caption: Text) -> Text once "Post a picture."
  tool read_products(collection: Text) -> Text reads "The products."
}

/// Draws one banner, at the size given.
workflow make_banner(theme: Text, size: Text = "1200x628") -> Text {
  agent: a
  task draw -> out: Text {
    goal: "A banner: {theme}, {size}."
    ensure out.ends_with(".png") else "a png file"
  }
  return out
}

/// Posts one picture on the front page.
workflow publish_visual(picture: Text, caption: Text) -> Text {
  call post_picture(path: picture, caption: caption) -> posted: Text
  return posted
}

workflow main(collection: Text = "autumn") -> Text {
  agent: a
  on fail { retry 1 then notify owner "x" then abort }
  task produce -> out: Text {
    goal: "Prepare the {collection} launch."
    tools: [read_products, make_banner]
    ensure out.contains(".png") else "names the banner"
  }
  return out
}
"#;

fn play(p: &Program, host: &Studio, j: &str, d: &PathBuf) -> Outcome {
    Engine::new(p, host.clone())
        .journal(j)
        .board(FileBoard(d.join("board.json")))
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap()
        .outcome
}

// ------------------------------------------------- what the agent is shown

#[test]
fn the_agent_is_offered_the_workflow_as_a_tool_with_a_schema_of_its_inputs() {
    let p = accepted(STUDIO);
    let c = p.file.contract("workflow.make_banner").expect("a contract");
    assert_eq!(c.describe, "Draws one banner, at the size given.");
    let schema = leash::expr::contract_schema(c, &p.file);
    assert_eq!(schema["properties"]["theme"]["type"], "string", "{schema}");
    assert_eq!(schema["properties"]["size"]["type"], "string", "{schema}");
    // An input with a default may be left out.
    assert_eq!(schema["required"], json!(["theme"]), "{schema}");
    assert_eq!(p.file.full_tool("make_banner").as_deref(), Some("workflow.make_banner"));
    // Drawing acts on nothing; posting acts.
    assert!(!leash::taint::acts(c));
    let d = dir("shown");
    let host = Studio::new(vec![(
        "produce",
        vec![("submit", json!({"out": "nothing.png"}))],
    )]);
    let j = d.join("run.jsonl").to_string_lossy().to_string();
    assert!(matches!(play(&p, &host, &j, &d), Outcome::Done(_)));
    let offered = host.offered.lock().unwrap().clone();
    let tools = &offered.iter().find(|(t, _)| t == "produce").unwrap().1;
    let banner = tools.iter().find(|t| t.name == "make_banner").expect("offered");
    assert!(banner.description.contains("Draws one banner"), "{}", banner.description);
    assert_eq!(banner.schema["required"], json!(["theme"]));
}

#[test]
fn a_workflow_that_reaches_a_tool_that_acts_acts() {
    let src = STUDIO.replace("tools: [read_products, make_banner]", "tools: [read_products, make_banner, publish_visual]")
        .replace("workflow main(", "policy { approve tool_call workflow.publish_visual by owner }\nworkflow main(")
        .replace("  on fail { retry 1", "  access { run: [owner]  decide: [owner] }\n  on fail { retry 1");
    let p = accepted(&src);
    assert!(leash::taint::acts(p.file.contract("workflow.publish_visual").unwrap()));
    assert!(!leash::taint::acts(p.file.contract("workflow.make_banner").unwrap()));
}

// ------------------------------------------------- a call, its answer, its failure

#[test]
fn a_call_plays_the_workflow_and_hands_its_result_back() {
    let p = accepted(STUDIO);
    let host = Studio::new(vec![
        (
            "produce",
            vec![
                ("make_banner", json!({"theme": "autumn"})),
                ("submit", json!({"out": "the banner is out/b.png"})),
            ],
        ),
        ("draw", vec![("submit", json!({"out": "out/b.png"}))]),
    ]);
    let d = dir("answer");
    let j = d.join("run.jsonl").to_string_lossy().to_string();
    let out = play(&p, &host, &j, &d);
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    assert!(host.told().iter().any(|t| t.contains("out/b.png")), "{:?}", host.told());
    let evs = events(&j);
    let called = evs.iter().find(|e| e["kind"] == "workflow.called").unwrap();
    assert_eq!(called["data"]["workflow"], "make_banner");
    assert_eq!(called["data"]["tool"], "workflow.make_banner");
    let child = called["data"]["child"].as_str().unwrap();
    // The workflow's own steps are under the call's place, below the task.
    assert!(child.starts_with(called["addr"].as_str().unwrap()), "{child}");
    assert!(evs.iter().any(|e| e["kind"] == "task.done" && e["addr"].as_str().unwrap().starts_with(child)));
    let ret = evs.iter().find(|e| e["kind"] == "workflow.returned").unwrap();
    assert_eq!(ret["data"]["ok"], true);
    assert_eq!(ret["data"]["output"], "out/b.png");
    // A tool from end to end: called and returned under the policy's name.
    assert!(evs.iter().any(|e| e["kind"] == "tool.called" && e["data"]["tool"] == "workflow.make_banner"));
    // The default of the input the call left out.
    assert!(evs.iter().any(|e| e["kind"] == "task.started" && e["path"].as_str().unwrap_or("").ends_with("draw")));
    assert!(p.audit(&j).unwrap().problems.is_empty(), "{:?}", p.audit(&j).unwrap().problems);
}

#[test]
fn a_workflow_that_fails_is_a_tool_error_the_agent_reads() {
    let src = STUDIO.replace(
        "  task draw -> out: Text {",
        "  if theme == \"winter\" { fail \"no winter palette yet\" }\n  task draw -> out: Text {",
    );
    let p = accepted(&src);
    let host = Studio::new(vec![(
        "produce",
        vec![
            ("make_banner", json!({"theme": "winter"})),
            ("submit", json!({"out": "no banner: old.png"})),
        ],
    )]);
    let d = dir("fails");
    let j = d.join("run.jsonl").to_string_lossy().to_string();
    let out = play(&p, &host, &j, &d);
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    assert!(
        host.told().iter().any(|t| t.contains("`make_banner` failed") && t.contains("no winter palette yet")),
        "{:?}",
        host.told()
    );
    let evs = events(&j);
    let ret = evs.iter().find(|e| e["kind"] == "workflow.returned").unwrap();
    assert_eq!(ret["data"]["ok"], false);
}

#[test]
fn arguments_that_do_not_fit_the_inputs_start_nothing() {
    let p = accepted(STUDIO);
    let host = Studio::new(vec![(
        "produce",
        vec![
            ("make_banner", json!({"theme": 3})),
            ("submit", json!({"out": "old.png"})),
        ],
    )]);
    let d = dir("unfit");
    let j = d.join("run.jsonl").to_string_lossy().to_string();
    assert!(matches!(play(&p, &host, &j, &d), Outcome::Done(_)));
    let evs = events(&j);
    assert_eq!(count(&evs, "workflow.called"), 0);
    assert!(host.told().iter().any(|t| t.contains("`make_banner` was not called")), "{:?}", host.told());
}

// ------------------------------------------------- the journal, and a crash

#[test]
fn a_crash_after_the_workflow_ended_does_not_start_it_again() {
    let p = accepted(STUDIO);
    let script = || {
        Studio::new(vec![
            (
                "produce",
                vec![
                    ("make_banner", json!({"theme": "autumn"})),
                    ("submit", json!({"out": "out/b.png"})),
                ],
            ),
            ("draw", vec![("submit", json!({"out": "out/b.png"}))]),
        ])
    };
    let d = dir("crash");
    let j = d.join("run.jsonl").to_string_lossy().to_string();
    assert!(matches!(play(&p, &script(), &j, &d), Outcome::Done(_)));
    // The process dies right after the workflow handed its result back:
    // the journal ends there.
    let text = std::fs::read_to_string(&j).unwrap();
    let mut kept = vec![];
    for l in text.lines() {
        kept.push(l);
        if l.contains("\"workflow.returned\"") {
            break;
        }
    }
    let j2 = d.join("cut.jsonl").to_string_lossy().to_string();
    std::fs::write(&j2, kept.join("\n") + "\n").unwrap();
    // The turn that asked for the workflow is read back from the journal:
    // what is left for the agent is to hand in.
    let host = Studio::new(vec![
        ("produce", vec![("submit", json!({"out": "out/b.png"}))]),
        ("draw", vec![("submit", json!({"out": "out/other.png"}))]),
    ]);
    let out = play(&p, &host, &j2, &d);
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    // The workflow's task was not asked again, and nothing began twice.
    assert!(!host.asked().iter().any(|t| t == "draw"), "{:?}", host.asked());
    let evs = events(&j2);
    let begun: Vec<&Value> = evs
        .iter()
        .filter(|e| e["kind"] == "workflow.started" && e["addr"].as_str().unwrap_or("").contains(".tool"))
        .collect();
    assert_eq!(begun.len(), 1, "{evs:?}");
}

#[test]
fn a_crash_while_the_workflow_runs_goes_on_where_it_stood() {
    let src = STUDIO.replace(
        "  return out\n}\n\n/// Posts",
        "  task second -> more: Text {\n    goal: \"Again: {out}\"\n    ensure more.ends_with(\".png\") else \"a png\"\n  }\n  return more\n}\n\n/// Posts",
    );
    let p = accepted(&src);
    let script = || {
        Studio::new(vec![
            (
                "produce",
                vec![
                    ("make_banner", json!({"theme": "autumn"})),
                    ("submit", json!({"out": "out/c.png"})),
                ],
            ),
            ("draw", vec![("submit", json!({"out": "out/b.png"}))]),
            ("second", vec![("submit", json!({"out": "out/c.png"}))]),
        ])
    };
    let d = dir("mid");
    let j = d.join("run.jsonl").to_string_lossy().to_string();
    assert!(matches!(play(&p, &script(), &j, &d), Outcome::Done(_)));
    // Cut once the workflow's first task is done, before its second.
    let text = std::fs::read_to_string(&j).unwrap();
    let mut kept = vec![];
    for l in text.lines() {
        kept.push(l);
        if l.contains("\"task.done\"") && l.contains("draw") {
            break;
        }
    }
    let j2 = d.join("cut.jsonl").to_string_lossy().to_string();
    std::fs::write(&j2, kept.join("\n") + "\n").unwrap();
    let host = Studio::new(vec![
        ("produce", vec![("submit", json!({"out": "out/c.png"}))]),
        ("draw", vec![("submit", json!({"out": "out/other.png"}))]),
        ("second", vec![("submit", json!({"out": "out/c.png"}))]),
    ]);
    let out = play(&p, &host, &j2, &d);
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    assert!(!host.asked().iter().any(|t| t == "draw"), "{:?}", host.asked());
    assert!(host.asked().iter().any(|t| t == "second"), "{:?}", host.asked());
    let evs = events(&j2);
    assert_eq!(count(&evs, "workflow.returned"), 1, "{evs:?}");
}

// ------------------------------------------------- the policy

#[test]
fn the_policy_asks_a_person_before_the_workflow_starts() {
    let src = STUDIO
        .replace("workflow main(", "policy { approve tool_call workflow.make_banner by owner }\nworkflow main(")
        .replace("  on fail { retry 1", "  access { run: [owner]  decide: [owner] }\n  on fail { retry 1");
    let p = accepted(&src);
    let host = Studio::new(vec![
        (
            "produce",
            vec![
                ("make_banner", json!({"theme": "autumn"})),
                ("make_banner", json!({"theme": "autumn"})),
                ("submit", json!({"out": "out/b.png"})),
            ],
        ),
        ("draw", vec![("submit", json!({"out": "out/b.png"}))]),
    ]);
    let d = dir("approve");
    let j = d.join("run.jsonl").to_string_lossy().to_string();
    assert!(matches!(play(&p, &host, &j, &d), Outcome::Waiting));
    assert_eq!(count(&events(&j), "workflow.called"), 0, "nothing starts before the yes");
    let pend = leash::pending(&j).unwrap();
    assert!(pend[0]["data"].to_string().contains("workflow.make_banner"), "{pend:?}");
    let id = pend[0]["data"]["id"].as_str().unwrap().to_string();
    leash::answer(&j, &id, "approve", None, "owner").unwrap();
    let out = play(&p, &host, &j, &d);
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    assert_eq!(count(&events(&j), "workflow.called"), 1);
}

#[test]
fn a_limit_counts_the_workflows_started() {
    let src = STUDIO.replace("workflow main(", "policy { limit tool_call workflow.* to 1 }\nworkflow main(");
    let p = accepted(&src);
    let host = Studio::new(vec![
        (
            "produce",
            vec![
                ("make_banner", json!({"theme": "autumn"})),
                ("make_banner", json!({"theme": "winter"})),
                ("submit", json!({"out": "out/b.png"})),
            ],
        ),
        ("draw", vec![("submit", json!({"out": "out/b.png"})), ("submit", json!({"out": "out/w.png"}))]),
    ]);
    let d = dir("limit");
    let j = d.join("run.jsonl").to_string_lossy().to_string();
    let _ = play(&p, &host, &j, &d);
    let evs = events(&j);
    assert_eq!(count(&evs, "workflow.called"), 1, "{evs:?}");
    assert!(evs.iter().any(|e| e["kind"] == "gate.blocked" && e["data"]["tool"] == "workflow.make_banner"));
}

#[test]
fn the_policy_names_the_workflow_as_a_tool_that_must_exist() {
    refused(
        &STUDIO.replace("workflow main(", "policy { approve tool_call workflow.make_banners by owner }\nworkflow main("),
        "make_banners",
    );
}

// ------------------------------------------------- untrusted text

#[test]
fn a_task_that_reads_untrusted_text_is_refused_a_workflow_that_acts() {
    let src = STUDIO
        .replace("workflow main(collection: Text = \"autumn\")", "workflow main(collection: Text untrusted = \"autumn\")")
        .replace("tools: [read_products, make_banner]", "tools: [read_products, make_banner, publish_visual]");
    refused(&src, "is offered `workflow.publish_visual`, which acts");
    // One that only draws may be offered.
    accepted(&STUDIO.replace(
        "workflow main(collection: Text = \"autumn\")",
        "workflow main(collection: Text untrusted = \"autumn\")",
    ));
}

#[test]
fn what_the_agent_writes_from_untrusted_text_is_untrusted_inside_the_workflow() {
    // The owner approves each publication, so the task may be offered it:
    // inside, the caption the agent wrote is untrusted, and the call that
    // posts it acts.
    let src = STUDIO
        .replace("workflow main(collection: Text = \"autumn\")", "workflow main(collection: Text untrusted = \"autumn\")")
        .replace("tools: [read_products, make_banner]", "tools: [read_products, make_banner, publish_visual]")
        .replace("workflow main(", "policy { approve tool_call workflow.publish_visual by owner }\nworkflow main(")
        .replace("  on fail { retry 1", "  access { run: [owner]  decide: [owner] }\n  on fail { retry 1");
    refused(&src, "what the agent of task `produce` wrote");
    // With each post approved as well, it goes.
    accepted(&src.replace(
        "approve tool_call workflow.publish_visual by owner",
        "approve tool_call workflow.publish_visual by owner\n  approve tool_call shop.post_picture by owner",
    ));
}

#[test]
fn a_workflow_whose_result_holds_untrusted_text_is_read_as_such() {
    let src = STUDIO
        .replace(
            "tool read_products(collection: Text) -> Text reads \"The products.\"",
            "tool read_products(collection: Text) -> Text reads untrusted \"The products.\"\n  tool fetch_reviews(collection: Text) -> Text reads untrusted \"Reviews.\"",
        )
        .replace(
            "/// Posts one picture",
            "/// The reviews of a collection.\nworkflow reviews(collection: Text) -> Text {\n  call fetch_reviews(collection: collection) -> r: Text\n  return r\n}\n\n/// Posts one picture",
        )
        .replace("tools: [read_products, make_banner]", "tools: [reviews, publish_visual]");
    refused(&src, "the answer of `workflow.reviews`");
}

// ------------------------------------------------- rings, depth, access

#[test]
fn a_workflow_cannot_offer_itself() {
    let src = STUDIO.replace(
        "  task draw -> out: Text {\n    goal: \"A banner: {theme}, {size}.\"",
        "  task draw -> out: Text {\n    goal: \"A banner: {theme}, {size}.\"\n    tools: [make_banner]",
    );
    refused(&src, "workflow `make_banner` is offered as a tool to a task it starts itself");
}

#[test]
fn a_workflow_cannot_offer_itself_through_another() {
    let src = STUDIO.replace(
        "  task draw -> out: Text {\n    goal: \"A banner: {theme}, {size}.\"",
        "  run main(theme) -> again\n  task draw -> out: Text {\n    goal: \"A banner: {theme}, {again}.\"",
    );
    refused(&src, "is offered as a tool to a task it starts itself");
}

#[test]
fn a_workflow_offered_takes_no_agent_from_a_model_and_says_what_it_does() {
    refused(
        &STUDIO.replace("workflow make_banner(theme: Text,", "workflow make_banner(who: Agent, theme: Text,"),
        "its input `who` holds an agent",
    );
    refused(
        &STUDIO.replace("/// Draws one banner, at the size given.\n", ""),
        "says nothing of what it does",
    );
    refused(
        &STUDIO.replace("tools: [read_products, make_banner]", "tools: [read_products, make_baner]"),
        "make_baner",
    );
}

#[test]
fn who_may_run_the_workflow_is_held() {
    let src = STUDIO.replace(
        "workflow make_banner(theme: Text, size: Text = \"1200x628\") -> Text {\n  agent: a",
        "workflow make_banner(theme: Text, size: Text = \"1200x628\") -> Text {\n  agent: a\n  access { run: [owner] }",
    );
    refused(&src, "only owner may run it, but this workflow can be started by anyone");
    accepted(&src.replace(
        "  on fail { retry 1",
        "  access { run: [owner]  decide: [owner] }\n  on fail { retry 1",
    ));
}

// ------------------------------------------------- a person asked inside it

#[test]
fn a_person_asked_inside_the_workflow_parks_the_task_until_answered() {
    let src = STUDIO
        .replace(
            "  task draw -> out: Text {",
            "  ask owner -> ok: Approval { label: \"Draw this banner?\" }\n  task draw -> out: Text {",
        )
        .replace("  on fail { retry 1", "  access { run: [owner]  decide: [owner] }\n  on fail { retry 1")
        .replace(
            "workflow make_banner(theme: Text, size: Text = \"1200x628\") -> Text {\n  agent: a",
            "workflow make_banner(theme: Text, size: Text = \"1200x628\") -> Text {\n  agent: a\n  access { run: [owner]  decide: [owner] }",
        );
    let p = accepted(&src);
    let host = Studio::new(vec![
        (
            "produce",
            vec![
                ("make_banner", json!({"theme": "autumn"})),
                ("submit", json!({"out": "out/b.png"})),
            ],
        ),
        ("draw", vec![("submit", json!({"out": "out/b.png"}))]),
    ]);
    let d = dir("ask");
    let j = d.join("run.jsonl").to_string_lossy().to_string();
    assert!(matches!(play(&p, &host, &j, &d), Outcome::Waiting));
    assert_eq!(count(&events(&j), "workflow.waiting"), 1);
    let id = leash::pending(&j).unwrap()[0]["data"]["id"].as_str().unwrap().to_string();
    leash::answer(&j, &id, "approve", None, "owner").unwrap();
    let out = play(&p, &host, &j, &d);
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    let evs = events(&j);
    // The task went on as the same attempt, and the workflow began once.
    assert_eq!(count(&evs, "task.attempt_resumed"), 1, "{evs:?}");
    assert_eq!(count(&evs, "task.attempt_interrupted"), 0);
    assert_eq!(
        evs.iter()
            .filter(|e| e["kind"] == "workflow.started" && e["addr"].as_str().unwrap_or("").contains(".tool"))
            .count(),
        1
    );
    // The turn that asked for the workflow was read back, not asked again.
    assert_eq!(host.asked().iter().filter(|t| *t == "produce").count(), 2, "{:?}", host.asked());
    assert!(host.told().iter().any(|t| t.contains("out/b.png")));
}

// ------------------------------------------------- tests that script it

#[test]
fn a_test_scripts_the_call_and_the_workflow_steps() {
    let src = STUDIO.to_string()
        + r#"
test "the producer draws a banner" {
  run main() as owner
  task produce calls make_banner(theme: "autumn") returns "out/b.png"
  task draw returns "out/b.png"
  expect done
  expect begun make_banner
  expect event workflow.called in produce
}

test "a banner that is not a picture is a failure the producer reads" {
  run main() as owner
  task produce calls make_banner(theme: "autumn") returns "out/old.png"
  task draw returns "not a picture"
  expect done
  expect event workflow.returned
}
"#;
    let reports = accepted(&src).test();
    assert_eq!(reports.len(), 2);
    for r in &reports {
        assert!(r.failures.is_empty(), "{}: {:?}", r.name, r.failures);
    }
}

#[test]
fn a_test_does_not_stand_in_for_a_workflow_offered() {
    let src = STUDIO.to_string()
        + r#"
test "stood in" {
  run main() as owner
  task produce calls make_banner(theme: "autumn") returns "out/b.png"
  tool make_banner returns "out/b.png"
  expect done
}
"#;
    refused(&src, "is played, not stood in for");
}

#[test]
fn the_example_toolbox_checks_and_its_tests_pass() {
    let root = env!("CARGO_MANIFEST_DIR");
    let p = Program::load(&format!("{root}/examples/toolbox"))
        .unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let reports = p.test();
    assert!(!reports.is_empty());
    for r in &reports {
        assert!(r.failures.is_empty(), "{}: {:?}", r.name, r.failures);
    }
    // Which agent can start which workflow.
    let starts = leash::offered::starts(&p.file);
    assert!(starts.iter().any(|(_, agent, wf)| agent == "producer" && wf.ends_with("make_banner")), "{starts:?}");
}
