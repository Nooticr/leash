//! A workflow offered to an agent as a tool: what the agent is shown, what a
//! call does and gives back, its failure, the journal and a crash, the
//! policy, untrusted text, rings and depth, a person asked inside it, and
//! tests that script it.

mod support_port;

use leash::board::FileBoard;
use leash::host::{open_spec, Call, Host, Msg, ToolCall, ToolSpec, Turn, TurnRequest};
use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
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

/// The scripted turns of each task: which tool it calls, with what.
type Turns = Arc<Mutex<Vec<(&'static str, VecDeque<(&'static str, Value)>)>>>;

/// The tools each turn was offered.
type Offered = Arc<Mutex<Vec<(String, Vec<ToolSpec>)>>>;

/// Plays, for each task by name, its turns in order: one call a turn. Keeps
/// what each turn was offered, what the agent was told, and the tools sent.
#[derive(Clone, Default)]
struct Studio {
    turns: Turns,
    asked: Arc<Mutex<Vec<String>>>,
    offered: Offered,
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
            self.told
                .lock()
                .unwrap()
                .extend(rs.iter().map(|r| r.content.clone()));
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
        self.sent
            .lock()
            .unwrap()
            .push((full.to_string(), args.clone()));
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

fn play(p: &Program, host: &Studio, j: &str, d: &Path) -> Outcome {
    Engine::new(p, host.clone())
        .journal(j)
        .board(FileBoard(d.join("board.json")))
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap()
        .outcome
}

// ------------------------------------------------- what the agent is shown

/// A workflow done in steps that ask nobody anything is a tool like another:
/// the model is not told that it may wait for a person.
#[test]
fn a_workflow_done_at_once_is_a_tool_like_another() {
    let src = |policy: &str, body: &str| {
        format!(
            r#"use roles {{ owner }}
agent a {{ provider: anthropic  model: "m"  key: K }}
api shop {{ url: "https://shop.example"  tool look(q: Text) -> Text reads get "/x" "Looks." }}
{policy}
/// Doubles a number.
workflow double(n: Int) -> Int {{ {body} }}
main() -> Int {{
  agent: a
  on fail {{ notify owner "x" then abort }}
  task t -> out: Int {{ goal: "g"  tools: [double]  ensure out > 0 }}
  return out
}}"#
        )
    };
    let at_once = |policy: &str, body: &str| {
        let p = accepted(&src(policy, body));
        leash::offered::at_once(&p.file, p.file.workflow("double").unwrap())
    };
    let held = "policy { approve tool_call shop.look by owner }";
    let calls = "call look(q: \"{n}\") -> said: Text  return said.len";
    assert!(at_once("", "return n * 2"));
    assert!(at_once("", "if n > 2 { fail \"too many\" }  return n * 2"));
    assert!(at_once("", calls));
    assert!(!at_once(held, calls));
    assert!(at_once(held, "return n * 2"));
    assert!(!at_once("", "wait 5m  return n"));
    assert!(!at_once(
        "",
        "ask owner -> ok: Approval { label: \"Go?\" }  return n"
    ));
}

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
    assert_eq!(
        p.file.full_tool("make_banner").as_deref(),
        Some("workflow.make_banner")
    );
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
    // Shown to the model by the name it has in the program, and as a workflow
    // in its description.
    let banner = tools
        .iter()
        .find(|t| t.name == "make_banner")
        .expect("offered");
    assert!(!tools.iter().any(|t| t.name.starts_with("workflow_")));
    assert!(
        banner
            .description
            .starts_with("Draws one banner, at the size given."),
        "{}",
        banner.description
    );
    assert!(
        banner.description.ends_with(leash::offered::STARTS),
        "{}",
        banner.description
    );
    assert!(
        banner
            .description
            .contains("may wait for a person's approval"),
        "{}",
        banner.description
    );
    // Ordinary tools are shown as they are.
    assert!(tools.iter().any(|t| t.name == "read_products"));
    assert_eq!(banner.schema["required"], json!(["theme"]));
}

/// What `///` says of an input is told to the agent, as of a field.
#[test]
fn the_agent_is_told_what_an_input_is_for() {
    let p = accepted(&STUDIO.replace(
        "make_banner(theme: Text,",
        "make_banner(\n  theme: Text, /// what it is about, in a word\n ",
    ));
    let c = p.file.contract("workflow.make_banner").unwrap();
    let schema = leash::expr::contract_schema(c, &p.file);
    assert_eq!(
        schema["properties"]["theme"]["description"], "what it is about, in a word",
        "{schema}"
    );
    assert!(schema["properties"]["size"]["description"].is_null());
}

#[test]
fn a_workflow_that_reaches_a_tool_that_acts_acts() {
    let src = STUDIO
        .replace(
            "tools: [read_products, make_banner]",
            "tools: [read_products, make_banner, publish_visual]",
        )
        .replace(
            "workflow main(",
            "policy { approve tool_call workflow.publish_visual by owner }\nworkflow main(",
        )
        .replace(
            "  on fail { retry 1",
            "  access { run: [owner]  decide: [owner] }\n  on fail { retry 1",
        );
    let p = accepted(&src);
    assert!(leash::taint::acts(
        p.file.contract("workflow.publish_visual").unwrap()
    ));
    assert!(!leash::taint::acts(
        p.file.contract("workflow.make_banner").unwrap()
    ));
}

// ------------------------------------------------- a call, its answer, its failure

#[test]
fn a_call_plays_the_workflow_and_hands_its_result_back() {
    let p = accepted(STUDIO);
    // A model that calls it by the workflow's own name, without the
    // `workflow_` it was shown, is understood too.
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
    assert!(
        host.told().iter().any(|t| t.contains("out/b.png")),
        "{:?}",
        host.told()
    );
    let evs = events(&j);
    let called = evs.iter().find(|e| e["kind"] == "workflow.called").unwrap();
    assert_eq!(called["data"]["workflow"], "make_banner");
    assert_eq!(called["data"]["tool"], "workflow.make_banner");
    let child = called["data"]["child"].as_str().unwrap();
    // The workflow's own steps are under the call's place, below the task.
    assert!(
        child.starts_with(called["addr"].as_str().unwrap()),
        "{child}"
    );
    assert!(evs
        .iter()
        .any(|e| e["kind"] == "task.done" && e["addr"].as_str().unwrap().starts_with(child)));
    let ret = evs
        .iter()
        .find(|e| e["kind"] == "workflow.returned")
        .unwrap();
    assert_eq!(ret["data"]["ok"], true);
    assert_eq!(ret["data"]["output"], "out/b.png");
    // A tool from end to end: called and returned under the policy's name.
    assert!(evs
        .iter()
        .any(|e| e["kind"] == "tool.called" && e["data"]["tool"] == "workflow.make_banner"));
    // The default of the input the call left out.
    assert!(
        evs.iter()
            .any(|e| e["kind"] == "task.started"
                && e["path"].as_str().unwrap_or("").ends_with("draw"))
    );
    assert!(
        p.audit(&j).unwrap().problems.is_empty(),
        "{:?}",
        p.audit(&j).unwrap().problems
    );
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
        host.told()
            .iter()
            .any(|t| t.contains("`make_banner` failed") && t.contains("no winter palette yet")),
        "{:?}",
        host.told()
    );
    let evs = events(&j);
    let ret = evs
        .iter()
        .find(|e| e["kind"] == "workflow.returned")
        .unwrap();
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
    assert!(
        host.told()
            .iter()
            .any(|t| t.contains("`make_banner` was not called")),
        "{:?}",
        host.told()
    );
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
    assert!(
        !host.asked().iter().any(|t| t == "draw"),
        "{:?}",
        host.asked()
    );
    let evs = events(&j2);
    let begun: Vec<&Value> = evs
        .iter()
        .filter(|e| {
            e["kind"] == "workflow.started" && e["addr"].as_str().unwrap_or("").contains(".tool")
        })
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
    assert!(
        !host.asked().iter().any(|t| t == "draw"),
        "{:?}",
        host.asked()
    );
    assert!(
        host.asked().iter().any(|t| t == "second"),
        "{:?}",
        host.asked()
    );
    let evs = events(&j2);
    assert_eq!(count(&evs, "workflow.returned"), 1, "{evs:?}");
}

// ------------------------------------------------- the policy

#[test]
fn the_policy_asks_a_person_before_the_workflow_starts() {
    let src = STUDIO
        .replace(
            "workflow main(",
            "policy { approve tool_call workflow.make_banner by owner }\nworkflow main(",
        )
        .replace(
            "  on fail { retry 1",
            "  access { run: [owner]  decide: [owner] }\n  on fail { retry 1",
        );
    let p = accepted(&src);
    let host = Studio::new(vec![
        (
            "produce",
            vec![
                // Asked for once: the turn is read back after the yes.
                ("make_banner", json!({"theme": "autumn"})),
                ("submit", json!({"out": "out/b.png"})),
            ],
        ),
        ("draw", vec![("submit", json!({"out": "out/b.png"}))]),
    ]);
    let d = dir("approve");
    let j = d.join("run.jsonl").to_string_lossy().to_string();
    assert!(matches!(play(&p, &host, &j, &d), Outcome::Waiting));
    assert_eq!(
        count(&events(&j), "workflow.called"),
        0,
        "nothing starts before the yes"
    );
    let pend = leash::pending(&j).unwrap();
    assert!(
        pend[0]["data"].to_string().contains("workflow.make_banner"),
        "{pend:?}"
    );
    let id = pend[0]["data"]["id"].as_str().unwrap().to_string();
    leash::answer(&j, &id, "approve", None, "owner").unwrap();
    let out = play(&p, &host, &j, &d);
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    assert_eq!(count(&events(&j), "workflow.called"), 1);
}

#[test]
fn a_limit_counts_the_workflows_started() {
    let src = STUDIO.replace(
        "workflow main(",
        "policy { limit tool_call workflow.* to 1 }\nworkflow main(",
    );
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
        (
            "draw",
            vec![
                ("submit", json!({"out": "out/b.png"})),
                ("submit", json!({"out": "out/w.png"})),
            ],
        ),
    ]);
    let d = dir("limit");
    let j = d.join("run.jsonl").to_string_lossy().to_string();
    let _ = play(&p, &host, &j, &d);
    let evs = events(&j);
    assert_eq!(count(&evs, "workflow.called"), 1, "{evs:?}");
    assert!(evs
        .iter()
        .any(|e| e["kind"] == "gate.blocked" && e["data"]["tool"] == "workflow.make_banner"));
}

#[test]
fn the_policy_names_the_workflow_as_a_tool_that_must_exist() {
    refused(
        &STUDIO.replace(
            "workflow main(",
            "policy { approve tool_call workflow.make_banners by owner }\nworkflow main(",
        ),
        "make_banners",
    );
}

// ------------------------------------------------- untrusted text

#[test]
fn a_task_that_reads_untrusted_text_is_refused_a_workflow_that_acts() {
    let src = STUDIO
        .replace(
            "workflow main(collection: Text = \"autumn\")",
            "workflow main(collection: Text untrusted = \"autumn\")",
        )
        .replace(
            "tools: [read_products, make_banner]",
            "tools: [read_products, make_banner, publish_visual]",
        );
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
        .replace(
            "workflow main(collection: Text = \"autumn\")",
            "workflow main(collection: Text untrusted = \"autumn\")",
        )
        .replace(
            "tools: [read_products, make_banner]",
            "tools: [read_products, make_banner, publish_visual]",
        )
        .replace(
            "workflow main(",
            "policy { approve tool_call workflow.publish_visual by owner }\nworkflow main(",
        )
        .replace(
            "  on fail { retry 1",
            "  access { run: [owner]  decide: [owner] }\n  on fail { retry 1",
        );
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
    refused(
        &src,
        "workflow `make_banner` runs itself: it would never end (make_banner -> make_banner)",
    );
}

#[test]
fn a_workflow_cannot_offer_itself_through_another() {
    let src = STUDIO.replace(
        "  task draw -> out: Text {\n    goal: \"A banner: {theme}, {size}.\"",
        "  run main(theme) -> again\n  task draw -> out: Text {\n    goal: \"A banner: {theme}, {again}.\"",
    );
    refused(&src, "runs itself: it would never end");
}

#[test]
fn a_workflow_offered_takes_no_agent_from_a_model_and_says_what_it_does() {
    refused(
        &STUDIO.replace(
            "workflow make_banner(theme: Text,",
            "workflow make_banner(who: Agent, theme: Text,",
        ),
        "its input `who` holds an agent",
    );
    refused(
        &STUDIO.replace("/// Draws one banner, at the size given.\n", ""),
        "says nothing of what it does",
    );
    refused(
        &STUDIO.replace(
            "tools: [read_products, make_banner]",
            "tools: [read_products, make_baner]",
        ),
        "make_baner",
    );
}

#[test]
fn who_may_run_the_workflow_is_held() {
    let src = STUDIO.replace(
        "workflow make_banner(theme: Text, size: Text = \"1200x628\") -> Text {\n  agent: a",
        "workflow make_banner(theme: Text, size: Text = \"1200x628\") -> Text {\n  agent: a\n  access { run: [owner] }",
    );
    refused(
        &src,
        "only owner may run it, but this workflow can be started by anyone",
    );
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
    let id = leash::pending(&j).unwrap()[0]["data"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    leash::answer(&j, &id, "approve", None, "owner").unwrap();
    let out = play(&p, &host, &j, &d);
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    let evs = events(&j);
    // The task went on as the same attempt, and the workflow began once.
    assert_eq!(count(&evs, "task.attempt_resumed"), 1, "{evs:?}");
    assert_eq!(count(&evs, "task.attempt_interrupted"), 0);
    assert_eq!(
        evs.iter()
            .filter(|e| e["kind"] == "workflow.started"
                && e["addr"].as_str().unwrap_or("").contains(".tool"))
            .count(),
        1
    );
    // The turn that asked for the workflow was read back, not asked again.
    assert_eq!(
        host.asked().iter().filter(|t| *t == "produce").count(),
        2,
        "{:?}",
        host.asked()
    );
    assert!(host.told().iter().any(|t| t.contains("out/b.png")));
}

/// Charges a card and then fails, asks a person, and is called once more.
const TILL: &str = r#"
agent a { provider: http url: "http://agent.invalid" }
use roles { owner }
tools bank {
  url: "http://bank.invalid/mcp"
  tool charge(card: Text) -> Text once "Charge a card."
}

/// Charges a card, and prints the receipt.
workflow pay(card: Text) -> Text {
  call charge(card: card) -> receipt: Text
  ensure receipt.contains("printed") else "the receipt could not be printed"
  return receipt
}

/// Asks the owner a question.
workflow check(question: Text) -> Text {
  access { run: [owner]  decide: [owner] }
  ask owner -> said: Text { label: "A question from the agent"  show: question }
  return said
}

workflow main(collection: Text = "autumn") -> Text {
  agent: a
  access { run: [owner]  decide: [owner] }
  task handle -> out: Text {
    goal: "Charge the card, then ask the owner."
    tools: [pay, check]
    ensure !out.is_blank
  }
  return out
}
"#;

fn till(calls: Vec<(&'static str, Value)>) -> Studio {
    Studio::new(vec![("handle", calls)])
}

fn reply(j: &str, word: &str) {
    let open = leash::pending(j).unwrap();
    let id = open[0]["data"]["id"].as_str().unwrap();
    leash::answer(j, id, "provide", Some(json!(word)), "owner").unwrap();
}

#[test]
fn a_workflow_that_failed_is_not_begun_again_when_the_run_goes_on() {
    let p = accepted(TILL);
    let host = till(vec![
        ("pay", json!({"card": "4242"})),
        ("check", json!({"question": "One?"})),
        ("check", json!({"question": "Two?"})),
        ("submit", json!({"out": "Done."})),
    ]);
    let d = dir("till");
    let j = d.join("run.jsonl").to_string_lossy().to_string();
    for word in ["no", "neither"] {
        assert!(matches!(play(&p, &host, &j, &d), Outcome::Waiting));
        assert_eq!(host.sent.lock().unwrap().len(), 1, "one charge");
        reply(&j, word);
    }
    let out = play(&p, &host, &j, &d);
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    assert_eq!(host.sent.lock().unwrap().len(), 1, "one charge");
    // Each time the agent was told what it was told the first time.
    let failed = |t: &&String| t.contains("the receipt could not be printed");
    let told = host.told();
    let told: Vec<&String> = told.iter().filter(failed).collect();
    assert!(
        !told.is_empty() && told.iter().all(|t| t == &told[0]),
        "{told:?}"
    );
}

#[test]
fn a_workflow_that_failed_begins_afresh_when_the_agent_asks_again() {
    let p = accepted(TILL);
    let host = till(vec![
        ("pay", json!({"card": "4242"})),
        ("pay", json!({"card": "4242"})),
        ("check", json!({"question": "Again?"})),
        ("pay", json!({"card": "4242"})),
        ("submit", json!({"out": "Done."})),
    ]);
    let d = dir("till-again");
    let j = d.join("run.jsonl").to_string_lossy().to_string();
    let began = || {
        let evs = events(&j);
        let pays = |e: &&Value| e["kind"] == "workflow.called" && e["data"]["workflow"] == "pay";
        evs.iter().filter(pays).count()
    };
    assert!(matches!(play(&p, &host, &j, &d), Outcome::Waiting));
    assert_eq!(began(), 2);
    reply(&j, "yes");
    let out = play(&p, &host, &j, &d);
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    // The two before the question are read back; the one after it is new.
    assert_eq!(began(), 3);
}

#[test]
fn a_workflow_that_failed_is_not_begun_again_after_a_crash() {
    let p = accepted(TILL);
    let d = dir("till-crash");
    let j = d.join("run.jsonl").to_string_lossy().to_string();
    let host = till(vec![
        ("pay", json!({"card": "4242"})),
        ("submit", json!({"out": "Done."})),
    ]);
    play(&p, &host, &j, &d);
    // The process died before the agent was told that it had failed.
    let text = std::fs::read_to_string(&j).unwrap();
    let kept: Vec<&str> = text
        .lines()
        .take_while(|l| !l.contains("\"tool.returned\",\"k\":\"1.1|"))
        .collect();
    assert!(
        kept.last().unwrap().contains("workflow.returned"),
        "{kept:?}"
    );
    let cut = d.join("cut.jsonl").to_string_lossy().to_string();
    std::fs::write(&cut, format!("{}\n", kept.join("\n"))).unwrap();
    let host = till(vec![("submit", json!({"out": "Done."}))]);
    let out = play(&p, &host, &cut, &d);
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    assert_eq!(
        host.sent.lock().unwrap().len(),
        0,
        "charged before the crash"
    );
    let told = host.told();
    assert!(
        told.iter().any(|t| t.contains("could not be printed")),
        "{told:?}"
    );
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
    assert!(
        starts
            .iter()
            .any(|(_, agent, wf)| agent == "producer" && wf.ends_with("make_banner")),
        "{starts:?}"
    );
}

// ------------------------------------------------- the name the model sees

/// Its own, but for one named as a tool of the engine is; and `workflow_`
/// before any of them, as models were once shown it, is read the same.
#[test]
fn a_workflow_named_as_a_tool_of_the_engine_is_told_from_it() {
    let src = r#"
use roles { owner }
agent helper { provider: anthropic  model: "claude-haiku-5-5" }
/// Adds one.
workflow calc(a: Int) -> Int { return a + 1 }
/// Takes one.
workflow less(a: Int) -> Int { return a - 1 }
workflow main(q: Text) -> Text {
  agent: helper
  task t -> r: Text { goal: "Answer {q}"  tools: [calc, less]  ensure r.words < 9  on fail { notify owner "x"  abort } }
  return r
}
test "both" {
  run main(q: "a") as owner
  task t calls calc(a: 1) calls workflow_less(a: 3) then returns "3 and 2"
  expect begun calc
  expect begun less
  expect result == "3 and 2"
}
"#;
    let r = &accepted(src).test()[0];
    assert!(r.failures.is_empty(), "{:?}", r.failures);
    let mut tools = r.said[0].tools.clone();
    tools.sort();
    assert_eq!(tools, ["less", "workflow_calc"]);
}

#[test]
fn a_test_scripts_the_call_by_the_name_the_model_sees() {
    let src = STUDIO.to_string()
        + r#"
test "called as the model sees it" {
  run main() as owner
  task produce calls make_banner(theme: "autumn") returns "out/b.png"
  task draw returns "out/b.png"
  expect done
  expect begun make_banner
}
"#;
    let reports = accepted(&src).test();
    assert_eq!(reports.len(), 1);
    let r = &reports[0];
    assert!(r.failures.is_empty(), "{:?}", r.failures);
    // What `leash explain` shows: the tools as the model is given them,
    // and the call as the model makes it.
    let produce = r.said.iter().find(|x| x.task == "produce").unwrap();
    assert!(
        produce.tools.contains(&"make_banner".to_string()),
        "{:?}",
        produce.tools
    );
    assert!(
        produce.tools.contains(&"read_products".to_string()),
        "{:?}",
        produce.tools
    );
    assert!(
        produce.answer.contains("make_banner("),
        "{}",
        produce.answer
    );
    // And the calls the test made, each with where it stands.
    assert_eq!(r.calls.len(), 1);
    assert_eq!(r.calls[0].state, "done");
    assert!(
        r.calls[0]
            .said()
            .contains("started as a tool by task produce"),
        "{}",
        r.calls[0].said()
    );
}

#[test]
fn the_answer_comes_back_under_the_name_the_call_was_made_by() {
    let p = accepted(STUDIO);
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
    let d = dir("named");
    let j = d.join("run.jsonl").to_string_lossy().to_string();
    assert!(matches!(play(&p, &host, &j, &d), Outcome::Done(_)));
    let evs = events(&j);
    // On record under the policy's name, as any tool.
    assert!(evs
        .iter()
        .any(|e| e["kind"] == "tool.called" && e["data"]["tool"] == "workflow.make_banner"));
    assert_eq!(count(&evs, "workflow.called"), 1);
    assert_eq!(count(&evs, "tool.denied"), 0, "{evs:?}");
}

// ------------------------------------------------- finding and following a call

/// A run in which `produce` starts `make_banner`, ended; and one in which
/// the workflow asks the owner first, waiting.
fn played(name: &str, ask: bool) -> (Program, String, PathBuf) {
    let src = if ask {
        STUDIO
            .replace(
                "  task draw -> out: Text {",
                "  ask owner -> ok: Approval { label: \"Draw this banner?\" }\n  task draw -> out: Text {",
            )
            .replace("  on fail { retry 1", "  access { run: [owner]  decide: [owner] }\n  on fail { retry 1")
            .replace(
                "workflow make_banner(theme: Text, size: Text = \"1200x628\") -> Text {\n  agent: a",
                "workflow make_banner(theme: Text, size: Text = \"1200x628\") -> Text {\n  agent: a\n  access { run: [owner]  decide: [owner] }",
            )
    } else {
        STUDIO.to_string()
    };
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
    let d = dir(name);
    let j = d.join("runs").join(format!("{name}.jsonl"));
    std::fs::create_dir_all(j.parent().unwrap()).unwrap();
    let j = j.to_string_lossy().to_string();
    let out = play(&p, &host, &j, &d);
    assert!(
        matches!(out, Outcome::Done(_) | Outcome::Waiting),
        "{out:?}"
    );
    (p, j, d)
}

#[test]
fn every_line_of_the_call_carries_the_workflow_and_the_key() {
    let (_, j, _) = played("lines", false);
    let evs = events(&j);
    let called = evs.iter().find(|e| e["kind"] == "workflow.called").unwrap();
    let key = called["data"]["key"].as_str().unwrap();
    let child = called["data"]["child"].as_str().unwrap();
    assert!(!key.is_empty());
    // The task and the agent that started it are on the line that says so.
    assert_eq!(called["data"]["task"], "produce");
    assert_eq!(called["data"]["agent"], "a");
    let mine: Vec<&Value> = evs.iter().filter(|e| e["call"]["key"] == key).collect();
    // The call, what it returned, and everything played inside it.
    assert!(mine.iter().any(|e| e["kind"] == "workflow.called"));
    assert!(mine.iter().any(|e| e["kind"] == "workflow.returned"));
    assert!(mine
        .iter()
        .any(|e| e["kind"] == "task.done" && e["path"].as_str().unwrap().ends_with("/draw")));
    for e in &evs {
        let addr = e["addr"].as_str().unwrap();
        if leash::offered::under(addr, child) {
            assert_eq!(e["call"]["key"], key, "{e}");
            assert_eq!(e["call"]["workflow"], "make_banner", "{e}");
            assert_eq!(e["call"]["at"], child, "{e}");
        } else if !e["kind"].as_str().unwrap().starts_with("workflow.") || e["addr"] == "1" {
            assert!(e["call"].is_null(), "{e}");
        }
    }
    // The journal still holds together.
    let text = std::fs::read_to_string(&j).unwrap();
    assert!(leash::chain::verify(&text, None).broken.is_none());
}

/// The spans of a trace, by name.
fn spans(trace: &Value) -> Vec<Value> {
    trace["resourceSpans"][0]["scopeSpans"][0]["spans"]
        .as_array()
        .unwrap()
        .clone()
}

fn attr(span: &Value, key: &str) -> Value {
    span["attributes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["key"] == key)
        .map(|a| {
            let v = &a["value"];
            v.get("stringValue")
                .or(v.get("boolValue"))
                .or(v.get("intValue"))
                .cloned()
                .unwrap()
        })
        .unwrap_or(Value::Null)
}

#[test]
fn the_trace_has_a_span_for_the_workflow_under_the_task_that_started_it() {
    let (_, j, _) = played("trace", false);
    let evs = events(&j);
    let key = evs.iter().find(|e| e["kind"] == "workflow.called").unwrap()["data"]["key"].clone();
    let trace = leash::trace::otlp(&evs, "studio").unwrap();
    let all = spans(&trace);
    let by_id = |id: &Value| all.iter().find(|s| s["spanId"] == *id).unwrap().clone();
    let wf = all
        .iter()
        .find(|s| s["name"] == "workflow make_banner")
        .expect("a span of its own");
    assert_eq!(attr(wf, "leash.offered"), true);
    assert_eq!(attr(wf, "leash.workflow"), "make_banner");
    assert_eq!(attr(wf, "leash.call.key"), key);
    assert_eq!(attr(wf, "leash.call.tool"), "workflow.make_banner");
    assert_eq!(attr(wf, "leash.call.task"), "produce");
    assert_eq!(attr(wf, "gen_ai.agent.name"), "a");
    assert_eq!(attr(wf, "leash.call.outcome"), "done");
    assert!(attr(wf, "leash.call.waiting_on_person").is_null());
    // Its parent is the call, inside the attempt of the task that made it.
    let call = by_id(&wf["parentSpanId"]);
    assert_eq!(call["name"], "execute_tool workflow.make_banner");
    let attempt = by_id(&call["parentSpanId"]);
    let task = by_id(&attempt["parentSpanId"]);
    assert_eq!(task["name"], "invoke_agent produce");
    // Its own steps are under it.
    let draw = all
        .iter()
        .find(|s| s["name"] == "invoke_agent draw")
        .unwrap();
    assert_eq!(draw["parentSpanId"], wf["spanId"]);
}

#[test]
fn the_trace_says_the_workflow_waits_on_a_person() {
    let (_, j, _) = played("trace-wait", true);
    let evs = events(&j);
    let trace = leash::trace::otlp(&evs, "studio").unwrap();
    let all = spans(&trace);
    let wf = all
        .iter()
        .find(|s| s["name"] == "workflow make_banner")
        .unwrap();
    assert_eq!(attr(wf, "leash.call.outcome"), "waiting");
    assert_eq!(attr(wf, "leash.call.waiting_on_person"), true);
    assert!(wf["events"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["name"] == "leash.workflow.waiting"));
    let ask = all
        .iter()
        .find(|s| s["name"].as_str().unwrap().starts_with("ask "))
        .unwrap();
    assert_eq!(ask["parentSpanId"], wf["spanId"]);
}

#[test]
fn the_status_shows_the_workflow_under_the_task_with_its_state() {
    let (p, j, _) = played("status", true);
    let s = leash::status(&j).unwrap();
    let step = s["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|st| st["call"].is_object())
        .expect("the workflow's line")
        .clone();
    assert_eq!(step["path"], "main/produce/make_banner");
    assert_eq!(step["state"], "waiting");
    // So does the task that started it.
    let task = s["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|st| st["addr"] == "1.1")
        .unwrap()
        .clone();
    assert_eq!(task["state"], "waiting");
    assert_eq!(step["call"]["task"], "main/produce");
    assert_eq!(step["call"]["agent"], "a");
    assert_eq!(step["call"]["workflow"], "make_banner");
    assert_eq!(s["calls"][0]["state"], "waiting");
    // The tree of `leash status RUN program`: under the task, waiting on a person.
    let wf = p.file.workflow("main").unwrap();
    let mut view = leash::view::View::new(&p.file, wf);
    view.load(&j);
    let drawn = leash::view::render(&view, 160, false);
    let lines: Vec<&str> = drawn.lines().collect();
    let task = lines
        .iter()
        .position(|l| l.contains("produce"))
        .expect(&drawn);
    let child = lines
        .iter()
        .position(|l| l.contains("make_banner"))
        .expect(&drawn);
    assert!(child > task, "{drawn}");
    let indent = |l: &str| l.find(|c: char| c.is_alphanumeric()).unwrap_or(0);
    assert!(indent(lines[child]) > indent(lines[task]), "{drawn}");
    assert!(lines[child].contains("started as a tool by a"), "{drawn}");
    assert!(lines[child].contains("waiting on a person"), "{drawn}");
    // Its own steps are drawn under it.
    assert!(lines[child..].iter().any(|l| l.contains("draw")), "{drawn}");

    // Answered, it goes on and ends.
    let id = leash::pending(&j).unwrap()[0]["data"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    leash::answer(&j, &id, "approve", None, "owner").unwrap();
    let host = Studio::new(vec![
        ("produce", vec![("submit", json!({"out": "out/b.png"}))]),
        ("draw", vec![("submit", json!({"out": "out/b.png"}))]),
    ]);
    let d = std::path::Path::new(&j).parent().unwrap().to_path_buf();
    assert!(matches!(play(&p, &host, &j, &d), Outcome::Done(_)));
    let s = leash::status(&j).unwrap();
    let step = s["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|st| st["call"].is_object())
        .unwrap()
        .clone();
    assert_eq!(step["state"], "done");
    let task = s["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|st| st["addr"] == "1.1")
        .unwrap()
        .clone();
    assert_eq!(task["state"], "done");
    let mut view = leash::view::View::new(&p.file, wf);
    view.load(&j);
    let drawn = leash::view::render(&view, 160, false);
    let line = drawn.lines().find(|l| l.contains("make_banner")).unwrap();
    assert!(line.contains('✓') && !line.contains("waiting"), "{drawn}");
}

#[test]
fn calls_are_found_across_runs_by_the_workflow_s_name() {
    let (_, done, d1) = played("across-a", false);
    let (_, waiting, _) = played("across-b", true);
    // Both journals in one folder of runs.
    let runs = d1.join("all");
    std::fs::create_dir_all(&runs).unwrap();
    std::fs::copy(&done, runs.join("r1.jsonl")).unwrap();
    std::fs::copy(&waiting, runs.join("r2.jsonl")).unwrap();
    for name in [
        "make_banner",
        "workflow_make_banner",
        "workflow.make_banner",
    ] {
        let found = leash::offered::across(&runs, Some(name), None);
        assert_eq!(found.len(), 2, "{name}");
    }
    assert!(leash::offered::across(&runs, Some("publish_visual"), None).is_empty());
    let found = leash::offered::across(&runs, None, None);
    let states: Vec<&str> = found.iter().map(|f| f.call.state.as_str()).collect();
    assert!(
        states.contains(&"done") && states.contains(&"waiting"),
        "{states:?}"
    );
    assert!(found
        .iter()
        .all(|f| f.call.task == "main/produce" && f.call.agent == "a"));
    let done = found.iter().find(|f| f.call.state == "done").unwrap();
    assert_eq!(done.call.result, "out/b.png");
    assert!(!done.run.is_empty());

    // The same from the command line: `leash calls`.
    let prog = d1.join("prog");
    std::fs::create_dir_all(&prog).unwrap();
    std::fs::write(prog.join("main.leash"), STUDIO).unwrap();
    let leash = |args: &[&str]| {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_leash"))
            .args(args)
            .output()
            .unwrap();
        (
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stdout).to_string()
                + &String::from_utf8_lossy(&out.stderr),
        )
    };
    let (p, r) = (
        prog.to_string_lossy().to_string(),
        runs.to_string_lossy().to_string(),
    );
    let (code, out) = leash(&["calls", &p, "--runs", &r, "--workflow", "make_banner"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains(&done.run), "{out}");
    assert!(out.contains("waiting on a person"), "{out}");
    assert!(out.contains("out/b.png"), "{out}");
    assert!(out.contains("2 call(s)"), "{out}");
    let (code, out) = leash(&[
        "calls", &p, "--runs", &r, "--state", "waiting", "--json", "yes",
    ]);
    assert_eq!(code, 0, "{out}");
    let v: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["calls"].as_array().unwrap().len(), 1);
    assert_eq!(v["calls"][0]["state"], "waiting");
    assert_eq!(v["calls"][0]["task"], "main/produce");
    let (code, out) = leash(&["calls", &p, "--runs", &r, "--workflow", "make_baner"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("make_banner"), "{out}");
    // `leash status` says what started it; `leash audit` lists the calls.
    let r1 = runs.join("r1.jsonl").to_string_lossy().to_string();
    let (_, out) = leash(&["status", &r1, "--view", "lines"]);
    assert!(
        out.contains("started as a tool by task produce, agent a"),
        "{out}"
    );
    let (_, out) = leash(&["audit", &p, &r1]);
    assert!(out.contains("workflows started as tools:"), "{out}");
    assert!(out.contains("make_banner at 1.1.tool1"), "{out}");
}

#[test]
fn the_server_lists_the_runs_that_called_a_workflow() {
    let (_, done, d) = played("served", false);
    let runs = d.join("served-runs");
    std::fs::create_dir_all(&runs).unwrap();
    std::fs::copy(&done, runs.join("r1.jsonl")).unwrap();
    let port = support_port::free_port();
    let program = accepted(STUDIO);
    let r = runs.to_string_lossy().to_string();
    std::thread::spawn(move || {
        leash::serve::serve(program, &r, &format!("127.0.0.1:{port}")).unwrap();
    });
    for _ in 0..300 {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let get = |q: &str| -> Value {
        let url = format!("http://127.0.0.1:{port}/runs?as=owner{q}");
        let text = match ureq::get(&url).call() {
            Ok(r) => r.into_string().unwrap(),
            Err(ureq::Error::Status(_, r)) => r.into_string().unwrap(),
            Err(e) => panic!("{e}"),
        };
        serde_json::from_str(&text).unwrap()
    };
    let v = get("&called=make_banner");
    let list = v["runs"].as_array().unwrap();
    assert_eq!(list.len(), 1, "{v}");
    assert_eq!(list[0]["calls"][0]["state"], "done");
    assert_eq!(list[0]["calls"][0]["task"], "main/produce");
    assert!(get("&called=publish_visual")["runs"]
        .as_array()
        .unwrap()
        .is_empty());
    // Without it, the runs as before.
    assert_eq!(get("")["runs"].as_array().unwrap().len(), 1);
}

/// A workflow that reads the shared notes, begun by another with `run` or by
/// an agent as a tool, reads them as it begins; what it wrote is what the
/// one that began it holds after.
#[test]
fn shared_notes_read_as_a_workflow_begins() {
    let src = r#"
use roles { owner }
agent boss { provider: local  model: hub::text::qwen_0_5b }
notes office { started: List<Text> = []  last: Text = "" }

/// What has been started.
workflow list_all() -> Text {
  return "started: {office.started.join(", ")}"
}

/// Starts one.
workflow start(what: Text) -> Text {
  note office.started += what
  note office.last = what
  return "{office.started.len} started"
}

workflow assistant(q: Text) -> Text {
  agent: boss
  task answer -> said: Text { goal: "{q}"  tools: [list_all, start]  ensure said.exists }
  return said
}

workflow by_run(q: Text) -> Text {
  access { decide: [owner] }
  let before = office.started.len
  run start(q) -> one
  run list_all() -> two
  ask owner -> ok: Bool { label: "On?" }
  note office.last = "{q} and on"
  run start("c") -> three
  return "{before} {one} {two} {three} {office.last} {office.started.len}"
}

test "offered to an agent" {
  given office.started = ["a", "b"]
  run assistant(q: "what is started?") as owner
  task answer calls start(what: "x") calls list_all() returns "Two."
  expect done
  expect event notes.read in list_all
  expect office.started == ["a", "b", "x"]
}

test "by run" {
  given office.started = ["a"]
  run by_run(q: "b") as owner
  answer ok with provide true
  expect result == "1 2 started started: a, b 3 started c 3"
  expect office.last == "c"
}
"#;
    for r in Program::parse(src).unwrap().test() {
        assert!(r.failures.is_empty(), "{}: {:?}", r.name, r.failures);
    }
    // Notes of its own belong to the runs a workflow begins itself.
    let own = src
        .replace(
            "workflow list_all() -> Text {",
            "workflow list_all() -> Text {\n  notes { n: Int = 0 }\n  note n = n + 1",
        )
        .replace("  run list_all() -> two\n", "  let two = \"\"\n");
    let said = match Program::parse(&own) {
        Ok(_) => panic!("accepted:\n{own}"),
        Err(e) => e.join("\n"),
    };
    assert!(
        said.contains("is offered to an agent as a tool, and keeps notes"),
        "{said}"
    );
}

/// A tool that fails ends the attempt where the policy has a section for the
/// kind of its failure: so does a workflow that failed of it.
#[test]
fn a_section_for_a_kind_takes_what_failed_inside_a_workflow_used_as_a_tool() {
    let src = r#"use roles { owner }
agent a { provider: openai  model: "gpt-5-mini" }
api demo { url: "https://demo.example"  tool direct(q: Text) -> Text get "/x" "Look it up." }

/// Look it up, by a workflow.
workflow wrapped(q: Text) -> Text {
  call direct(q: q) -> r: Text
  return r
}

workflow main(which: Text) -> Text {
  agent: a
  on fail transient { notify owner "it is down"  abort }
  on fail { notify owner "failed"  abort }
  task go -> t: Text { goal: "x"  tools: [direct, wrapped]  ensure t.exists }
  return t
}

test "the tool itself" {
  run main(which: "a") as owner
  task go calls direct(q: "x") then returns "made up"
  tool direct fails "503 down"
  expect failed "503"
  expect notified owner "it is down"
}

test "a workflow that failed of it" {
  run main(which: "a") as owner
  task go calls wrapped(q: "x") then returns "made up"
  tool direct fails "503 down"
  expect failed "503"
  expect notified owner "it is down"
  expect event agent.turn 1 time
}

test "one of another kind is told to the agent" {
  run main(which: "a") as owner
  task go calls wrapped(q: "x") then returns "not there"
  tool direct fails "404 no such thing"
  expect result == "not there"
}
"#;
    for r in accepted(src).test() {
        assert!(r.failures.is_empty(), "{}: {:?}", r.name, r.failures);
    }
}
