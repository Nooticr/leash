//! Tasks and workflows an agent makes while a run goes on: a task it
//! describes (`new_task`), a workflow it writes (`new_workflow`), the
//! compiler's word on both, what is refused, the policy, the limits, the
//! journal and a crash, tests that script them, and `leash adopt`.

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
    let d = std::env::temp_dir().join(format!("leash-made-{}-{name}", std::process::id()));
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
type Offered = Arc<Mutex<Vec<(String, Vec<String>)>>>;

/// Plays, for each task by name, its turns in order: one call a turn.
/// Keeps what the agent was told after each call, and the tools sent.
#[derive(Clone, Default)]
struct Desk {
    turns: Turns,
    told: Arc<Mutex<Vec<(String, String)>>>,
    sent: Arc<Mutex<Vec<(String, Value)>>>,
    offered: Offered,
}

impl Desk {
    fn new(script: Vec<(&'static str, Vec<(&'static str, Value)>)>) -> Desk {
        Desk {
            turns: Arc::new(Mutex::new(
                script.into_iter().map(|(t, v)| (t, v.into())).collect(),
            )),
            ..Default::default()
        }
    }
    fn told(&self) -> Vec<String> {
        self.told
            .lock()
            .unwrap()
            .iter()
            .map(|(_, t)| t.clone())
            .collect()
    }
    fn told_to(&self, task: &str) -> Vec<String> {
        self.told
            .lock()
            .unwrap()
            .iter()
            .filter(|(t, _)| t == task)
            .map(|(_, m)| m.clone())
            .collect()
    }
}

impl Host for Desk {
    fn turn(&mut self, req: &TurnRequest) -> Result<Turn, String> {
        match req.messages.last() {
            Some(Msg::ToolResults(rs)) => self
                .told
                .lock()
                .unwrap()
                .extend(rs.iter().map(|r| (req.task.to_string(), r.content.clone()))),
            Some(Msg::User(u)) => self
                .told
                .lock()
                .unwrap()
                .push((req.task.to_string(), u.clone())),
            _ => {}
        }
        self.offered.lock().unwrap().push((
            req.task.to_string(),
            req.tools.iter().map(|t| t.name.clone()).collect(),
        ));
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
        Ok(json!("Wool scarf, oak lamp, linen throw."))
    }
    fn judge(&mut self, _: &leash::ast::AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        Some(true)
    }
    fn handler(&mut self, _: &Call) -> Result<(), String> {
        Ok(())
    }
}

const SHOP: &str = r#"
agent a { provider: http url: "http://agent.invalid" }
agent b { provider: http url: "http://b.invalid" }
use roles { owner }
use tools { new_task, new_workflow, word_count }
tools shop {
  url: "http://shop.invalid/mcp"
  tool post_picture(path: Text, caption: Text) -> Text once "Post a picture."
  tool read_products(collection: Text) -> Text reads "The products."
}

type Line { text: Text }

fn shout(t: Text) -> Text = t.upper()

workflow main(collection: Text = "autumn") -> Text {
  agent: a
  on fail { retry 1 then notify owner "x" then abort }
  task produce -> out: Text {
    goal: "Prepare the {collection} launch."
    tools: [read_products, word_count, new_task, new_workflow]
    delegates: [b]
    ensure out.contains("launch") else "says launch"
  }
  return out
}
"#;

fn play(p: &Program, host: &Desk, j: &str, d: &std::path::Path) -> Outcome {
    Engine::new(p, host.clone())
        .journal(j)
        .board(FileBoard(d.join("board.json")))
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap()
        .outcome
}

const BANNER: &str = r#"workflow tagline(theme: Text) -> Text {
  task draft -> line: Text {
    goal: "One tagline for {theme}."
    tools: [read_products]
    ensure line.words <= 6 else "at most six words"
  }
  return shout(line)
}"#;

// ------------------------------------------------- the program says it

#[test]
fn a_task_that_makes_names_the_tools_and_who_may_do_the_work() {
    let p = accepted(SHOP);
    assert_eq!(
        p.file.full_tool("new_task").as_deref(),
        Some("leash.new_task")
    );
    assert!(p.file.made_base.is_some(), "the program is kept as read");
    let c = p.file.contract("leash.new_task").unwrap();
    assert!(c.optional.contains(&"checks".to_string()));
    assert!(!leash::taint::acts(c));
    refused(
        &SHOP.replace("delegates: [b]", "delegates: [c]"),
        "delegates to `c`, which is no agent",
    );
    refused(
        &SHOP.replace(
            "tools: [read_products, word_count, new_task, new_workflow]",
            "tools: [read_products]",
        ),
        "and its agent makes nothing",
    );
    refused(
        &SHOP.replace("delegates: [b]", "makes: 0"),
        "`makes:` is how many",
    );
    refused(
        &SHOP.replace(
            "  return out\n}",
            "  call new_task(goal: \"x\") -> y: Text\n  return out\n}",
        ),
        "an agent makes tasks and workflows",
    );
    // A program that asks for neither keeps nothing more.
    let plain = accepted(&SHOP.replace("new_task, new_workflow, ", "").replace(
        "tools: [read_products, word_count, new_task, new_workflow]\n    delegates: [b]",
        "tools: [read_products]",
    ));
    assert!(plain.file.made_base.is_none());
}

// ------------------------------------------------- new_task

#[test]
fn a_task_made_by_the_agent_is_played_and_its_answer_handed_back() {
    let p = accepted(SHOP);
    let host = Desk::new(vec![
        (
            "produce",
            vec![
                (
                    "new_task",
                    json!({"goal": "Write a tagline for the autumn launch.", "tools": ["word_count"],
                           "checks": ["result.words <= 5", "result.contains(\"autumn\")"]}),
                ),
                ("submit", json!({"out": "launch: autumn is here"})),
            ],
        ),
        (
            "subtask",
            vec![("submit", json!({"result": "autumn is here"}))],
        ),
    ]);
    let d = dir("task");
    let j = d.join("run.jsonl").to_string_lossy().to_string();
    let out = play(&p, &host, &j, &d);
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    assert!(
        host.told_to("produce")
            .iter()
            .any(|t| t.contains("autumn is here")),
        "{:?}",
        host.told()
    );
    // The sub-task was offered what it was given, no more.
    let offered = host.offered.lock().unwrap().clone();
    let sub = &offered.iter().find(|(t, _)| t == "subtask").unwrap().1;
    assert!(sub.contains(&"word_count".to_string()), "{sub:?}");
    assert!(!sub.contains(&"read_products".to_string()), "{sub:?}");
    let evs = events(&j);
    let made = evs
        .iter()
        .find(|e| e["kind"] == "task.made")
        .expect("task.made");
    assert_eq!(
        made["data"]["goal"],
        "Write a tagline for the autumn launch."
    );
    assert_eq!(made["data"]["tools"], json!(["word_count"]));
    assert_eq!(made["data"]["checks"][0], "result.words <= 5");
    assert_eq!(made["data"]["by"], "a");
    assert!(made["data"]["source"]
        .as_str()
        .unwrap()
        .contains("ensure result.words <= 5"));
    let called = evs.iter().find(|e| e["kind"] == "workflow.called").unwrap();
    assert_eq!(called["data"]["made"], "task");
    assert_eq!(called["data"]["tool"], "leash.new_task");
    let child = called["data"]["child"].as_str().unwrap();
    assert!(child.ends_with(".made1"), "{child}");
    // The sub-task is a task like any, under its own place.
    assert!(evs
        .iter()
        .any(|e| e["kind"] == "task.done" && e["addr"].as_str().unwrap().starts_with(child)));
    assert!(evs
        .iter()
        .any(|e| e["kind"] == "tool.called" && e["data"]["tool"] == "leash.new_task"));
    let audit = p.audit(&j).unwrap();
    assert!(audit.problems.is_empty(), "{:?}", audit.problems);
    // The status of the run draws it under the task.
    let st = leash::status(&j).unwrap();
    assert!(st.to_string().contains("made"), "{st}");
}

#[test]
fn the_checks_of_a_made_task_are_held_and_told_to_its_agent() {
    let p = accepted(SHOP);
    let host = Desk::new(vec![
        (
            "produce",
            vec![
                (
                    "new_task",
                    json!({"goal": "A tagline.", "checks": ["result.words <= 3"], "name": "tagline"}),
                ),
                ("submit", json!({"out": "launch: soft wool"})),
            ],
        ),
        (
            "tagline",
            vec![
                (
                    "submit",
                    json!({"result": "a soft warm wool for the autumn days"}),
                ),
                ("submit", json!({"result": "soft wool"})),
            ],
        ),
    ]);
    let d = dir("checks");
    let j = d.join("run.jsonl").to_string_lossy().to_string();
    assert!(matches!(play(&p, &host, &j, &d), Outcome::Done(_)));
    // The first answer was refused with the check that failed.
    assert!(
        host.told_to("tagline")
            .iter()
            .any(|t| t.contains("result.words <= 3")),
        "{:?}",
        host.told()
    );
    assert!(
        host.told_to("produce")
            .iter()
            .any(|t| t.contains("soft wool")),
        "{:?}",
        host.told()
    );
}

#[test]
fn a_check_that_does_not_compile_is_told_to_the_agent() {
    let p = accepted(SHOP);
    let host = Desk::new(vec![(
        "produce",
        vec![
            (
                "new_task",
                json!({"goal": "A tagline.", "checks": ["result.wordz <= 3"]}),
            ),
            ("submit", json!({"out": "launch"})),
        ],
    )]);
    let d = dir("badcheck");
    let j = d.join("run.jsonl").to_string_lossy().to_string();
    assert!(matches!(play(&p, &host, &j, &d), Outcome::Done(_)));
    let told = host.told_to("produce");
    assert!(
        told.iter()
            .any(|t| t.contains("the check `result.wordz <= 3`") && t.contains("compiler refused")),
        "{told:?}"
    );
    let evs = events(&j);
    assert_eq!(count(&evs, "task.made"), 0);
    assert_eq!(count(&evs, "made.refused"), 1);
    // A refused call is a call, not a failed attempt.
    assert_eq!(count(&evs, "task.attempt_failed"), 0);
}

#[test]
fn a_made_task_gets_no_tool_its_maker_does_not_have_nor_an_agent_it_may_not_name() {
    let p = accepted(SHOP);
    let host = Desk::new(vec![(
        "produce",
        vec![
            (
                "new_task",
                json!({"goal": "Post it.", "tools": ["post_picture"]}),
            ),
            ("new_task", json!({"goal": "A line.", "agent": "nobody"})),
            ("submit", json!({"out": "launch"})),
        ],
    )]);
    let d = dir("beyond");
    let j = d.join("run.jsonl").to_string_lossy().to_string();
    assert!(matches!(play(&p, &host, &j, &d), Outcome::Done(_)));
    let told = host.told_to("produce");
    assert!(
        told.iter()
            .any(|t| t.contains("`post_picture` is not a tool you may hand on")),
        "{told:?}"
    );
    assert!(
        told.iter()
            .any(|t| t.contains("agent `nobody` is not one you may hand work to")),
        "{told:?}"
    );
    assert_eq!(count(&events(&j), "task.made"), 0);
    assert!(host.sent.lock().unwrap().is_empty());
}

#[test]
fn a_made_task_may_be_given_to_a_delegate() {
    let p = accepted(SHOP);
    let host = Desk::new(vec![
        (
            "produce",
            vec![
                ("new_task", json!({"goal": "A line.", "agent": "b"})),
                ("submit", json!({"out": "launch: done"})),
            ],
        ),
        ("subtask", vec![("submit", json!({"result": "a line"}))]),
    ]);
    let d = dir("delegate");
    let j = d.join("run.jsonl").to_string_lossy().to_string();
    assert!(matches!(play(&p, &host, &j, &d), Outcome::Done(_)));
    let evs = events(&j);
    let started = evs
        .iter()
        .find(|e| {
            e["kind"] == "task.started" && e["path"].as_str().unwrap_or("").ends_with("subtask")
        })
        .unwrap();
    assert_eq!(started["data"]["agent"], "b");
}

// ------------------------------------------------- new_workflow

#[test]
fn a_workflow_written_by_the_agent_is_compiled_played_and_journaled() {
    let p = accepted(SHOP);
    let host = Desk::new(vec![
        (
            "produce",
            vec![
                (
                    "new_workflow",
                    json!({"source": BANNER, "args": "{\"theme\": \"autumn\"}"}),
                ),
                ("submit", json!({"out": "launch: AUTUMN AT HOME"})),
            ],
        ),
        (
            "draft",
            vec![
                ("read_products", json!({"collection": "autumn"})),
                ("submit", json!({"line": "autumn at home"})),
            ],
        ),
    ]);
    let d = dir("workflow");
    let j = d.join("run.jsonl").to_string_lossy().to_string();
    let out = play(&p, &host, &j, &d);
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    // Its result, through the program's own function, is the answer.
    assert!(
        host.told_to("produce")
            .iter()
            .any(|t| t.contains("AUTUMN AT HOME")),
        "{:?}",
        host.told()
    );
    assert!(host
        .sent
        .lock()
        .unwrap()
        .iter()
        .any(|(t, _)| t == "shop.read_products"));
    let evs = events(&j);
    let made = evs.iter().find(|e| e["kind"] == "workflow.made").unwrap();
    assert_eq!(made["data"]["source"], BANNER);
    assert_eq!(made["data"]["workflow"], "tagline");
    assert_eq!(made["data"]["task"], "produce");
    let called = evs.iter().find(|e| e["kind"] == "workflow.called").unwrap();
    assert_eq!(called["data"]["made"], "workflow");
    assert_eq!(called["data"]["args"]["theme"], "autumn");
    let audit = p.audit(&j).unwrap();
    assert!(audit.problems.is_empty(), "{:?}", audit.problems);
    // `leash calls` lists it with the rest.
    let calls = leash::offered::calls(&evs);
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].state, "done");
}

#[test]
fn a_workflow_the_compiler_refuses_is_told_why_and_sent_again_mended() {
    let p = accepted(SHOP);
    let broken = BANNER.replace("return shout(line)", "return line.words");
    let host = Desk::new(vec![
        (
            "produce",
            vec![
                (
                    "new_workflow",
                    json!({"source": broken, "args": {"theme": "autumn"}}),
                ),
                (
                    "new_workflow",
                    json!({"source": BANNER, "args": {"theme": "autumn"}}),
                ),
                ("submit", json!({"out": "launch: AUTUMN"})),
            ],
        ),
        ("draft", vec![("submit", json!({"line": "autumn"}))]),
    ]);
    let d = dir("mended");
    let j = d.join("run.jsonl").to_string_lossy().to_string();
    assert!(matches!(play(&p, &host, &j, &d), Outcome::Done(_)));
    let told = host.told_to("produce");
    assert!(
        told.iter().any(|t| t.contains("the compiler refused it")
            && t.contains("line 7")
            && t.contains("Mend the source")),
        "{told:?}"
    );
    assert!(told.iter().any(|t| t.contains("AUTUMN")), "{told:?}");
    let evs = events(&j);
    assert_eq!(count(&evs, "made.refused"), 1);
    assert_eq!(count(&evs, "workflow.made"), 1);
    assert_eq!(count(&evs, "task.attempt_failed"), 0);
}

#[test]
fn a_workflow_that_steps_outside_the_run_or_the_task_is_refused() {
    let p = accepted(SHOP);
    let cases: Vec<(String, &str)> = vec![
        (
            "workflow w() -> Text {\n  emit launched(\"x\")\n  return \"x\"\n}".into(),
            "`emit` says a signal",
        ),
        (
            "workflow w() -> Text {\n  spawn main()\n  return \"x\"\n}".into(),
            "`spawn` begins a run of its own",
        ),
        (
            "workflow w() -> Text {\n  call post_picture(path: \"a.png\", caption: \"b\") -> r: Text\n  return r\n}".into(),
            "`post_picture` is not a tool the task that wrote this may use",
        ),
        (
            "agent c { provider: http url: \"http://c.invalid\" }\nworkflow w() -> Text {\n  return \"x\"\n}".into(),
            "this declares an `agent` too",
        ),
        (
            "policy { approve tool_call shop.post_picture by owner }\nworkflow w() -> Text {\n  return \"x\"\n}".into(),
            "a `policy`",
        ),
        (
            "workflow w() -> Text {\n  schedule every 1h\n  return \"x\"\n}".into(),
            "",
        ),
        ("workflow main() -> Text {\n  return \"x\"\n}".into(), "has a workflow named `main` already"),
        (
            "workflow w() -> Text {\n  run main()  -> r\n  return r\n}".into(),
            "`main` is not a workflow the task that wrote this was offered",
        ),
    ];
    for (src, why) in cases {
        let host = Desk::new(vec![(
            "produce",
            vec![
                ("new_workflow", json!({"source": src})),
                ("submit", json!({"out": "launch"})),
            ],
        )]);
        let d = dir("outside");
        let j = d.join("run.jsonl").to_string_lossy().to_string();
        assert!(matches!(play(&p, &host, &j, &d), Outcome::Done(_)), "{src}");
        let told = host.told_to("produce");
        assert!(
            told.iter()
                .any(|t| t.contains("was not made") && t.contains(why)),
            "{src}\nwanted: {why}\n{told:?}"
        );
        let evs = events(&j);
        assert_eq!(count(&evs, "workflow.made"), 0, "{src}");
        assert!(!evs.iter().any(|e| e["kind"] == "signal.emitted"), "{src}");
        assert!(host.sent.lock().unwrap().is_empty(), "{src}");
    }
}

#[test]
fn a_person_reads_each_workflow_written_before_it_runs_when_the_policy_says_so() {
    let src = SHOP.replace(
        "workflow main(",
        "policy { approve tool_call leash.new_workflow by owner }\nworkflow main(",
    );
    let p = accepted(&src);
    // One model all along: what it wrote is not asked for again once a person
    // has read it.
    let desk = {
        Desk::new(vec![
            (
                "produce",
                vec![
                    (
                        "new_workflow",
                        json!({"source": BANNER, "args": {"theme": "autumn"}}),
                    ),
                    ("submit", json!({"out": "launch: AUTUMN"})),
                ],
            ),
            ("draft", vec![("submit", json!({"line": "autumn"}))]),
        ])
    };
    let d = dir("approve");
    let j = d.join("run.jsonl").to_string_lossy().to_string();
    let out = play(&p, &desk, &j, &d);
    assert!(matches!(out, Outcome::Waiting), "{out:?}");
    let evs = events(&j);
    // Nothing was made yet: the person sees the source whole.
    assert_eq!(count(&evs, "workflow.made"), 0);
    let pend = leash::pending(&j).unwrap();
    let data = &pend[0]["data"];
    assert_eq!(data["context"]["show"], BANNER, "{data}");
    assert_eq!(data["context"]["tool"], "leash.new_workflow");
    let id = data["id"].as_str().unwrap().to_string();
    leash::answer(&j, &id, "approve", None, "owner").unwrap();
    let out = play(&p, &desk, &j, &d);
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    assert_eq!(count(&events(&j), "workflow.made"), 1);
}

// ------------------------------------------------- limits

#[test]
fn what_agents_make_goes_two_deep_and_no_deeper() {
    // The program's task writes a workflow whose task may make a task; a
    // task made there may not make any more.
    let deep = r#"workflow helper() -> Text {
  task inner -> out: Text {
    goal: "Get a line made."
    tools: [new_task, word_count]
    ensure out.exists else "something"
  }
  return out
}"#;
    let p = accepted(SHOP);
    let host = Desk::new(vec![
        (
            "produce",
            vec![
                ("new_workflow", json!({"source": deep})),
                ("submit", json!({"out": "launch"})),
            ],
        ),
        (
            "inner",
            vec![
                // Asking to hand `new_task` on, two deep: refused.
                (
                    "new_task",
                    json!({"goal": "A line, made by more tasks.", "tools": ["new_task"]}),
                ),
                ("new_task", json!({"goal": "A line."})),
                ("submit", json!({"out": "a line"})),
            ],
        ),
        ("subtask", vec![("submit", json!({"result": "a line"}))]),
    ]);
    let d = dir("deep");
    let j = d.join("run.jsonl").to_string_lossy().to_string();
    assert!(matches!(play(&p, &host, &j, &d), Outcome::Done(_)));
    let told = host.told_to("inner");
    assert!(
        told.iter()
            .any(|t| t.contains("`new_task` is not a tool you may hand on")),
        "{told:?}"
    );
    let evs = events(&j);
    let made: Vec<&Value> = evs.iter().filter(|e| e["kind"] == "task.made").collect();
    assert_eq!(made.len(), 1);
    assert_eq!(made[0]["data"]["depth"], 2);
    assert!(
        made[0]["addr"].as_str().unwrap().contains(".made1"),
        "{}",
        made[0]["addr"]
    );
    assert_eq!(
        leash::made::depth(
            made[0]["data"]["child"]
                .as_str()
                .unwrap_or("1.1.made1.1.made1")
        ),
        2
    );
}

#[test]
fn a_task_makes_so_many_and_no_more() {
    let src = SHOP.replace("delegates: [b]", "delegates: [b]\n    makes: 1");
    let p = accepted(&src);
    let host = Desk::new(vec![
        (
            "produce",
            vec![
                ("new_task", json!({"goal": "A line."})),
                ("new_task", json!({"goal": "Another line."})),
                ("submit", json!({"out": "launch"})),
            ],
        ),
        ("subtask", vec![("submit", json!({"result": "a line"}))]),
    ]);
    let d = dir("count");
    let j = d.join("run.jsonl").to_string_lossy().to_string();
    assert!(matches!(play(&p, &host, &j, &d), Outcome::Done(_)));
    let told = host.told_to("produce");
    assert!(
        told.iter()
            .any(|t| t.contains("has made 1 already, and may make 1")),
        "{told:?}"
    );
    assert_eq!(count(&events(&j), "task.made"), 1);
}

#[test]
fn the_turns_of_what_is_made_count_toward_the_run() {
    let src = SHOP.replace("workflow main(", "policy { limit turns 2 }\nworkflow main(");
    let p = accepted(&src);
    let host = Desk::new(vec![
        (
            "produce",
            vec![
                ("new_task", json!({"goal": "A line."})),
                ("submit", json!({"out": "launch"})),
            ],
        ),
        ("subtask", vec![("submit", json!({"result": "a line"}))]),
    ]);
    let d = dir("turns");
    let j = d.join("run.jsonl").to_string_lossy().to_string();
    let out = play(&p, &host, &j, &d);
    // produce took one turn, the sub-task one: the third is over the limit.
    assert!(!matches!(out, Outcome::Done(_)), "{out:?}");
    let evs = events(&j);
    assert_eq!(count(&evs, "agent.turn"), 2);
}

// ------------------------------------------------- the journal, and a crash

#[test]
fn a_run_played_again_plays_the_same_source_and_does_not_make_twice() {
    let p = accepted(SHOP);
    let script = || {
        Desk::new(vec![
            (
                "produce",
                vec![
                    (
                        "new_workflow",
                        json!({"source": BANNER, "args": {"theme": "autumn"}}),
                    ),
                    ("submit", json!({"out": "launch: AUTUMN"})),
                ],
            ),
            ("draft", vec![("submit", json!({"line": "autumn"}))]),
        ])
    };
    let d = dir("replay");
    let j = d.join("run.jsonl").to_string_lossy().to_string();
    assert!(matches!(play(&p, &script(), &j, &d), Outcome::Done(_)));
    // The process dies inside the workflow, after its task was started.
    let text = std::fs::read_to_string(&j).unwrap();
    let mut kept = vec![];
    for l in text.lines() {
        kept.push(l);
        if l.contains("\"task.started\"") && l.contains("draft") {
            break;
        }
    }
    let j2 = d.join("cut.jsonl").to_string_lossy().to_string();
    std::fs::write(&j2, kept.join("\n") + "\n").unwrap();
    // The agent's turn is read back: the very source it wrote is compiled
    // and played again, where it stood.
    let host = Desk::new(vec![
        (
            "produce",
            vec![("submit", json!({"out": "launch: AUTUMN"}))],
        ),
        ("draft", vec![("submit", json!({"line": "autumn"}))]),
    ]);
    let out = play(&p, &host, &j2, &d);
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    let evs = events(&j2);
    assert_eq!(count(&evs, "workflow.made"), 1, "made once");
    let called: Vec<&Value> = evs
        .iter()
        .filter(|e| e["kind"] == "workflow.called")
        .collect();
    assert!(called.iter().all(|c| c["data"]["source"] == BANNER));
    assert!(called
        .iter()
        .all(|c| c["data"]["child"] == called[0]["data"]["child"]));
    let ret = evs
        .iter()
        .find(|e| e["kind"] == "workflow.returned")
        .unwrap();
    assert_eq!(ret["data"]["output"], "AUTUMN");
    // Read back whole: what ran is what is on record.
    assert!(
        p.audit(&j2).unwrap().problems.is_empty(),
        "{:?}",
        p.audit(&j2).unwrap().problems
    );
    // Once it ended, it is not begun again.
    let host = Desk::new(vec![(
        "produce",
        vec![("submit", json!({"out": "launch: AUTUMN"}))],
    )]);
    let text = std::fs::read_to_string(&j2).unwrap();
    let mut kept = vec![];
    for l in text.lines() {
        kept.push(l);
        if l.contains("\"workflow.returned\"") {
            break;
        }
    }
    let j3 = d.join("cut2.jsonl").to_string_lossy().to_string();
    std::fs::write(&j3, kept.join("\n") + "\n").unwrap();
    assert!(matches!(play(&p, &host, &j3, &d), Outcome::Done(_)));
    let evs = events(&j3);
    assert_eq!(count(&evs, "workflow.returned"), 1);
}

// ------------------------------------------------- leash test

#[test]
fn a_test_scripts_what_the_agent_makes_and_what_runs_inside_it() {
    let src = format!(
        r#"{SHOP}
test "a tagline is made" {{
  run main() as owner
  task produce calls new_task(goal: "A tagline.", tools: ["word_count"], checks: ["result.words <= 4"]) returns "launch: wool"
  task subtask returns "soft wool"
  expect done
  expect event task.made
}}

test "a workflow is written" {{
  run main() as owner
  task produce calls new_workflow(source: r"""
    workflow tagline(theme: Text) -> Text {{
      task draft -> line: Text {{
        goal: "One tagline for {{theme}}."
        tools: [read_products]
        ensure line.words <= 6 else "at most six words"
      }}
      return shout(line)
    }}
    """, args: r"""{{"theme": "autumn"}}""") returns "launch: AUTUMN"
  task draft calls read_products(collection: "autumn") returns "autumn"
  tool read_products returns "Wool scarf"
  expect done
  expect event workflow.made
}}
"#
    );
    let p = accepted(&src);
    for r in p.test() {
        assert!(r.failures.is_empty(), "{}: {:?}", r.name, r.failures);
    }
}

// ------------------------------------------------- leash adopt

#[test]
fn leash_adopt_keeps_a_workflow_an_agent_wrote_for_a_person_to_add() {
    let d = dir("adopt");
    std::fs::write(d.join("main.leash"), SHOP).unwrap();
    let p = Program::load(&d.join("main.leash").to_string_lossy()).unwrap();
    assert!(p.file.made_base.is_some());
    let host = Desk::new(vec![
        (
            "produce",
            vec![
                (
                    "new_workflow",
                    json!({"source": BANNER, "args": {"theme": "autumn"}}),
                ),
                ("submit", json!({"out": "launch: AUTUMN"})),
            ],
        ),
        ("draft", vec![("submit", json!({"line": "autumn"}))]),
    ]);
    let j = d.join("run.jsonl").to_string_lossy().to_string();
    assert!(matches!(play(&p, &host, &j, &d), Outcome::Done(_)));
    let bin = env!("CARGO_BIN_EXE_leash");
    let run = |args: &[&str]| {
        std::process::Command::new(bin)
            .args(args)
            .current_dir(&d)
            .output()
            .unwrap()
    };
    let out = run(&["adopt", "main.leash", "run.jsonl", "--as", "autumn_tagline"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let kept = std::fs::read_to_string(d.join("workflows/autumn_tagline.leash")).unwrap();
    assert!(
        kept.contains("workflow autumn_tagline(theme: Text)"),
        "{kept}"
    );
    assert!(
        kept.contains("Written by agent a in task produce"),
        "{kept}"
    );
    // Not written over.
    let again = run(&["adopt", "main.leash", "run.jsonl", "--as", "autumn_tagline"]);
    assert!(!again.status.success());
    assert!(
        String::from_utf8_lossy(&again.stderr).contains("already"),
        "{}",
        String::from_utf8_lossy(&again.stderr)
    );
    // The program reads it as its own.
    assert!(Program::load(&d.to_string_lossy()).is_ok());
}
