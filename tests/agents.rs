//! Agents that are given something: inputs written into their text and
//! their settings, several of them in one workflow, a failure policy on the
//! agent itself, and an address kept in a variable of the machine.

use leash::host::{open_spec, Call, Host, ToolCall, ToolSpec, Turn, TurnRequest};
use leash::{Engine, Outcome, Program, Value};
use serde_json::json;
use std::collections::HashMap;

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

/// Plays the program's `test` blocks; every one must pass.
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

fn scratch(name: &str) -> String {
    let dir = std::env::temp_dir().join(format!("leash-agents-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name);
    let _ = std::fs::remove_file(&p);
    p.to_string_lossy().to_string()
}

/// One line per event of a journal: its kind and its data.
fn events(journal: &str) -> Vec<Value> {
    std::fs::read_to_string(journal)
        .unwrap()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

/// What an agent was when it took a turn.
#[derive(Debug, Clone, PartialEq)]
struct Seen {
    task: String,
    agent: String,
    model: String,
    url: String,
    thinking: String,
    max_turns: i64,
    system: String,
}

/// Each agent hands in what the script says for its name; `seen` keeps who
/// took each turn and what it had been told.
struct Cast {
    says: HashMap<&'static str, Value>,
    seen: Vec<Seen>,
}

fn cast(says: &[(&'static str, Value)]) -> Cast {
    Cast {
        says: says.iter().cloned().collect(),
        seen: vec![],
    }
}

impl Host for &mut Cast {
    fn turn(&mut self, req: &TurnRequest) -> Result<Turn, String> {
        self.seen.push(Seen {
            task: req.task.to_string(),
            agent: req.agent.name.clone(),
            model: req.agent.model.clone(),
            url: req.agent.url.clone().unwrap_or_default(),
            thinking: req.agent.thinking.clone().unwrap_or_default(),
            max_turns: req.agent.max_turns.unwrap_or(0),
            system: req.system.to_string(),
        });
        let out = req
            .tools
            .iter()
            .find(|t| t.name == "submit")
            .unwrap()
            .schema["required"][0]
            .as_str()
            .unwrap()
            .to_string();
        let v = self
            .says
            .get(req.agent.name.as_str())
            .cloned()
            .unwrap_or(json!("ok"));
        Ok(Turn {
            calls: vec![ToolCall {
                id: "s".into(),
                name: "submit".into(),
                args: json!({out: v}),
            }],
            ..Default::default()
        })
    }
    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        open_spec(full)
    }
    fn tool(&mut self, _: &str, _: &Value) -> Result<Value, String> {
        Ok(json!("page"))
    }
    fn judge(&mut self, _: &leash::ast::AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        Some(true)
    }
    fn handler(&mut self, _: &Call) -> Result<(), String> {
        Ok(())
    }
}

fn run(p: &Program, host: &mut Cast, journal: &str, inputs: Value) -> Outcome {
    Engine::new(p, host)
        .journal(journal)
        .run(None, &inputs, &json!({}), "owner")
        .unwrap()
        .outcome
}

// ------------------------------------------------------- inputs of an agent

const WRITER: &str = r#"
agent writer(company: Text, tone: Text = "warm") {
  provider: http
  url:      "http://agent.invalid"
  system:   "You write for {company}, in a {tone} voice."
}
use roles { owner }
"#;

#[test]
fn an_agent_is_given_what_the_workflow_passes_it() {
    let p = accepted(&format!(
        r#"{WRITER}
main(name: Text = "Ana", company: Text = "Atelier Nord") {{
  agent: writer(company)
  on fail {{ notify owner "x"  abort }}
  task draft -> note: Text {{ goal: "A note for {{name}}" ensure note.exists }}
  ensure note.exists
  return note
}}"#
    ));
    let mut host = cast(&[]);
    let out = run(&p, &mut host, &scratch("given.jsonl"), json!({}));
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    assert_eq!(
        host.seen[0].system,
        "You write for Atelier Nord, in a warm voice."
    );

    // What the run is started with is what the agent is given.
    let mut host = cast(&[]);
    run(
        &p,
        &mut host,
        &scratch("given-2.jsonl"),
        json!({"company": "Maison Sud"}),
    );
    assert_eq!(
        host.seen[0].system,
        "You write for Maison Sud, in a warm voice."
    );
}

#[test]
fn an_input_can_give_an_agent_its_model_and_its_settings() {
    let p = accepted(
        r#"
agent worker(model: Text, effort: Text = "low", turns: Int = 3, at: Text = "http://one.invalid") {
  provider:  openai
  model:     model
  url:       at
  thinking:  effort
  max_turns: turns
}
use roles { owner }
main(model: Text = "small-1", effort: Text = "high") {
  agent: worker(model, effort, 5)
  on fail { notify owner "x"  abort }
  task t -> out: Text { goal: "g" ensure out.exists }
  ensure out.exists
  return out
}"#,
    );
    let mut host = cast(&[]);
    let j = scratch("model.jsonl");
    let out = run(&p, &mut host, &j, json!({"model": "large-2"}));
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    let seen = &host.seen[0];
    assert_eq!(
        (
            seen.model.as_str(),
            seen.thinking.as_str(),
            seen.max_turns,
            seen.url.as_str()
        ),
        ("large-2", "high", 5, "http://one.invalid")
    );
    // On record: which model did the work.
    let started = events(&j)
        .into_iter()
        .find(|e| e["kind"] == "task.started")
        .unwrap();
    assert_eq!(started["data"]["model"], "large-2");

    // A setting that is not one: the run fails there, and says why.
    let mut host = cast(&[]);
    let out = run(
        &p,
        &mut host,
        &scratch("model-bad.jsonl"),
        json!({"effort": "enormous"}),
    );
    assert!(
        matches!(&out, Outcome::Failed(m) if m.contains("thinking is off, low, medium, high, xhigh or max")),
        "{out:?}"
    );
    assert!(host.seen.is_empty(), "no model was called");
}

#[test]
fn a_task_gives_its_agent_what_an_earlier_step_made() {
    let p = accepted(
        r#"
agent persona(kind: Text) {
  provider: http
  url:      "http://agent.invalid"
  system:   "You answer as a {kind} specialist."
}
agent sorter { provider: http url: "http://agent.invalid" }
use roles { owner }
type Kind = "billing" | "bug"
main(message: Text = "I was charged twice") {
  agent: sorter
  on fail { notify owner "x"  abort }
  kind: Kind = task sort { goal: "What is this about? {message}" ensure kind.exists }
  task reply -> answer: Text {
    by:   persona(kind)
    goal: "Answer: {message}"
    ensure answer.exists
  }
  ensure answer.exists
  return answer
}"#,
    );
    let mut host = cast(&[("sorter", json!("billing")), ("persona", json!("done"))]);
    let out = run(&p, &mut host, &scratch("persona.jsonl"), json!({}));
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    assert_eq!(host.seen[1].agent, "persona");
    assert_eq!(host.seen[1].system, "You answer as a billing specialist.");
}

// ------------------------------------------------- several agents at once

const TEAM: &str = r#"
agent junior(company: Text) {
  provider: http
  url:      "http://agent.invalid"
  system:   "Junior at {company}."
}
agent senior(company: Text, strict: Bool = false) {
  provider: http
  url:      "http://agent.invalid"
  system:   "Senior at {company}. Strict: {strict}."
}
use roles { owner }
"#;

#[test]
fn a_workflow_names_several_agents_and_the_first_does_what_names_none() {
    let p = accepted(&format!(
        r#"{TEAM}
main(company: Text = "Nord") {{
  agents: [junior(company), senior(company, true)]
  on fail {{ notify owner "x"  abort }}
  task draft  -> note: Text  {{ goal: "write" ensure note.exists }}
  task review -> final: Text {{ by: senior  goal: "review {{note}}" ensure final.exists }}
  workflow inner -> last: Text {{
    agent: senior
    task sign -> last: Text {{ goal: "sign {{final}}" ensure last.exists }}
    ensure last.exists
  }}
  ensure last.exists
  return last
}}"#
    ));
    let mut host = cast(&[]);
    let out = run(&p, &mut host, &scratch("several.jsonl"), json!({}));
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    let who: Vec<(&str, &str)> = host
        .seen
        .iter()
        .map(|s| (s.task.as_str(), s.system.as_str()))
        .collect();
    assert_eq!(
        who,
        [
            ("draft", "Junior at Nord."),
            // Named with nothing: the one the workflow gave its inputs to.
            ("review", "Senior at Nord. Strict: true."),
            // And in a workflow inside it, made the one that does the work.
            ("sign", "Senior at Nord. Strict: true."),
        ]
    );
}

#[test]
fn a_task_of_its_own_works_with_the_agents_of_whoever_runs_it() {
    plays(&format!(
        r#"{TEAM}
task check(text: Text) -> verdict: Text {{
  by:   senior
  goal: "Check {{text}}"
  ensure verdict.exists
}}
task sign(text: Text, company: Text) -> signed: Text {{
  by:   senior(company)
  goal: "Sign {{text}}"
  ensure signed.exists
}}
main(company: Text = "Nord") {{
  agents: [junior(company), senior(company)]
  on fail {{ notify owner "x"  abort }}
  run check("a note") -> verdict
  run sign(verdict, company) -> signed
  ensure signed.exists
  return signed
}}
test "both tasks find their agent" {{
  run main() as owner
  task check returns "fine"
  task sign returns "fine, signed"
  expect done
  expect result == "fine, signed"
}}"#
    ));
}

// ------------------------------------------------ `on fail` on the agent

const CAREFUL: &str = r#"
agent careful(who: Text = "nobody") {
  provider: http
  url:      "http://agent.invalid"
  on fail {
    retry 2
    notify owner "The careful agent could not finish for {who}"
    abort
  }
}
agent plain { provider: http url: "http://agent.invalid" }
use roles { owner, member }
"#;

#[test]
fn an_agent_says_what_happens_when_it_fails() {
    // No `on fail` on the workflow: the agent's own is the policy, its
    // attempts are the agent's, and what it tells people reads its inputs.
    let p = accepted(&format!(
        r#"{CAREFUL}
main(name: Text = "Ana") {{
  agent: careful(name)
  task t -> out: Text {{ goal: "g" ensure out == "right" }}
  ensure out.exists
  return out
}}"#
    ));
    let mut host = cast(&[("careful", json!("wrong"))]);
    let j = scratch("agent-fail.jsonl");
    let out = run(&p, &mut host, &j, json!({}));
    assert!(matches!(out, Outcome::Failed(_)), "{out:?}");
    assert_eq!(host.seen.len(), 3, "one attempt and two more");
    let notes: Vec<Value> = events(&j)
        .into_iter()
        .filter(|e| e["kind"] == "notify.sent")
        .collect();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(
        notes[0]["data"]
            .to_string()
            .contains("could not finish for Ana"),
        "{}",
        notes[0]
    );
}

#[test]
fn a_task_then_its_agent_then_its_workflow_say_what_a_failure_does() {
    let src = |workflow: &str, task: &str, by: &str| {
        format!(
            r#"{CAREFUL}
main() {{
  agent: careful
  {workflow}
  task t -> out: Text {{ {by} goal: "g" ensure out == "right" {task} }}
  ensure out.exists
  return out
}}"#
        )
    };
    let attempts = |src: String| {
        let p = accepted(&src);
        let mut host = cast(&[("careful", json!("wrong")), ("plain", json!("wrong"))]);
        let j = scratch("order.jsonl");
        let out = run(&p, &mut host, &j, json!({}));
        assert!(matches!(out, Outcome::Failed(_)), "{out:?}");
        let told: Vec<String> = events(&j)
            .into_iter()
            .filter(|e| e["kind"] == "notify.sent")
            .map(|e| e["data"]["to"].as_str().unwrap_or("").to_string())
            .collect();
        (host.seen.len(), told)
    };
    // The agent's, over the workflow's.
    let workflow = r#"on fail { retry 5 notify member "w" abort }"#;
    assert_eq!(
        attempts(src(workflow, "", "")),
        (3, vec!["owner".to_string()])
    );
    // The task's, over both.
    let task = r#"on fail { notify member "t" abort }"#;
    assert_eq!(
        attempts(src(workflow, task, "")),
        (1, vec!["member".to_string()])
    );
    // An agent that says nothing: the workflow's.
    assert_eq!(
        attempts(src(workflow, "", "by: plain")),
        (6, vec!["member".to_string()])
    );
    // Nobody says anything for `plain`: the engine's own policy holds.
    // Tried again twice, then the run fails and whoever started it is told.
    assert_eq!(
        attempts(src("", "", "by: plain")),
        (3, vec!["owner".to_string()])
    );
}

#[test]
fn an_agent_hands_what_it_could_not_do_to_another() {
    let src = |agents: &str| {
        format!(
            r#"
agent junior(company: Text) {{
  provider: http
  url:      "http://agent.invalid"
  system:   "Junior at {{company}}."
  on fail {{ retry 1  escalate to senior  notify owner "Neither got there"  abort }}
}}
agent senior(company: Text) {{
  provider: http
  url:      "http://agent.invalid"
  system:   "Senior at {{company}}."
}}
use roles {{ owner }}
main(company: Text = "Nord") {{
  {agents}
  task t -> out: Text {{ goal: "g" ensure out == "right" }}
  ensure out.exists
  return out
}}"#
        )
    };
    let p = accepted(&src("agents: [junior(company), senior(company)]"));
    let mut host = cast(&[("junior", json!("wrong")), ("senior", json!("right"))]);
    let j = scratch("up.jsonl");
    let out = run(&p, &mut host, &j, json!({}));
    assert!(matches!(&out, Outcome::Done(v) if v == "right"), "{out:?}");
    let who: Vec<&str> = host.seen.iter().map(|s| s.system.as_str()).collect();
    assert_eq!(
        who,
        ["Junior at Nord.", "Junior at Nord.", "Senior at Nord."]
    );
    // The hand-up is on record once, saying from whom to whom.
    let up: Vec<serde_json::Value> = events(&j)
        .into_iter()
        .filter(|e| e["kind"] == "task.escalated")
        .collect();
    assert_eq!(up.len(), 1, "{up:?}");
    assert_eq!(up[0]["data"]["from"], "junior");
    assert_eq!(up[0]["data"]["to"], "senior");
    assert_eq!(up[0]["data"]["after"], 2);
    assert!(
        !events(&j).iter().any(|e| e["kind"] == "notify.sent"),
        "nobody had to be told"
    );
    // The one it hands up to takes an input nothing here gives it.
    refused(
        &src("agent: junior(company)"),
        "`escalate to senior`: agent `senior` takes inputs and nothing here gives them",
    );
}

#[test]
fn a_failure_outside_any_task_reaches_whom_the_agent_names() {
    // The workflow has no `on fail` of its own and its own `ensure` fails:
    // the role its agent's policy names is the one told.
    let p = accepted(&format!(
        r#"{CAREFUL}
main() {{
  agent: careful
  task t -> out: Text {{ goal: "g" ensure out.exists }}
  ensure out == "never"
  return out
}}"#
    ));
    let mut host = cast(&[]);
    let j = scratch("outside.jsonl");
    let out = run(&p, &mut host, &j, json!({}));
    assert!(matches!(out, Outcome::Failed(_)), "{out:?}");
    let told: Vec<String> = events(&j)
        .into_iter()
        .filter(|e| e["kind"] == "notify.sent")
        .map(|e| e["data"]["to"].as_str().unwrap_or("").to_string())
        .collect();
    assert_eq!(told, ["owner"]);
}

#[test]
fn the_whole_loop_plays_in_a_test_block() {
    plays(&format!(
        r#"{CAREFUL}
main(name: Text = "Ana") {{
  agent: careful(name)
  task draft -> note: Text {{
    goal: "A note for {{name}}"
    ensure note.contains(name)
  }}
  ensure note.exists
  return note
}}
test "refused twice, accepted the third time: the agent's own retries" {{
  run main() as owner
  task draft returns "Hello" then returns "Hello you" then returns "Hello Ana"
  expect done
  expect result == "Hello Ana"
}}
test "out of the agent's attempts, the run fails" {{
  run main(name: "Bo") as owner
  task draft returns "a" then returns "b" then returns "c"
  expect failed
  expect event notify.sent in draft
}}"#
    ));
}

// ------------------------------------------------ what the compiler refuses

#[test]
fn what_the_compiler_refuses_of_agents() {
    let main = r#"
main(company: Text = "Nord") {
  AGENTS
  on fail { notify owner "x"  abort }
  task t -> out: Text { BY goal: "g" ensure out.exists }
  ensure out.exists
  return out
}"#;
    let with = |decl: &str, agents: &str, by: &str| {
        format!(
            "{decl}\nuse roles {{ owner }}\n{}",
            main.replace("AGENTS", agents).replace("BY", by)
        )
    };
    let w = r#"agent w(company: Text) { provider: http url: "http://a.invalid" system: "For {company}" }"#;
    let cases: &[(String, &str)] = &[
        // A model that thinks on every call cannot be told not to.
        (
            with(
                r#"agent w { provider: anthropic model: "claude-opus-5-5" thinking: off }"#,
                "agent: w",
                "",
            ),
            "claude-opus-5-5 thinks on every call, so `thinking: off` cannot be kept",
        ),
        // Its text reads something it is not given.
        (
            with(
                r#"agent w { provider: http url: "http://a.invalid" system: "For {company}" }"#,
                "agent: w",
                "",
            ),
            "its `system` text reads only what the agent is given",
        ),
        (
            with(w, "agent: w", ""),
            "agent `w` takes inputs and nothing here gives them",
        ),
        (
            with(w, "agent: w(company, 2)", ""),
            "agent `w` takes 1 input(s), got 2",
        ),
        (with(w, "agent: w(3)", ""), "`company`, given to agent `w`,"),
        (
            with(w, "agent: w(nothing)", ""),
            "`nothing` is read before anything produces it",
        ),
        (
            with(w, "agent: w(firm: company)", ""),
            "agent `w` has no input `firm` (it takes: company)",
        ),
        (with(w, "agents: []", ""), "`agents: []` names nobody"),
        (
            with(w, "agents: [w(company), w(company)]", ""),
            "names agent `w` twice",
        ),
        (
            with(w, "agent: w(company)\n  agents: [w(company)]", ""),
            "names its agents once",
        ),
        (
            with(w, "agents: [w(company), x]", ""),
            "agent `x` is not declared",
        ),
        (
            with(
                r#"agent w(company: Text, company: Text) { provider: http url: "http://a.invalid" }"#,
                "agent: w(company, company)",
                "",
            ),
            "two inputs named `company`",
        ),
        (
            with(
                r#"agent w(turns: Text) { provider: http url: "http://a.invalid" max_turns: turns }"#,
                "agent: w(company)",
                "",
            ),
            "which gives agent `w` its `max_turns`",
        ),
        (
            with(
                r#"agent w(k: Text) { provider: http url: "http://a.invalid" key: k }"#,
                "agent: w(company)",
                "",
            ),
            "`key` is written out",
        ),
        (
            with(
                r#"agent w(m: Text) { provider: local model: m }"#,
                "agent: w(company)",
                "",
            ),
            "its model is fetched and served before a run begins",
        ),
        (
            with(
                r#"agent w { provider: http url: "http://a.invalid" on fail { retry 1 escalate to w notify owner "x" abort } }"#,
                "agent: w",
                "",
            ),
            "escalates to itself",
        ),
        (
            with(
                r#"agent w { provider: http url: "http://a.invalid" on fail { retry 1 } }"#,
                "agent: w",
                "",
            ),
            "`on fail` must `notify` or `ask` someone",
        ),
        (
            with(
                r#"agent w { provider: http url: "http://a.invalid" on fail { notify owner "x" abort } on fail { notify owner "y" abort } }"#,
                "agent: w",
                "",
            ),
            "has two `on fail`",
        ),
        (
            with(
                r#"agent w { provider: http url: a_variable }"#,
                "agent: w",
                "",
            ),
            "the NAME of a variable that holds one, in capitals",
        ),
        // A task names, with nothing, an agent that takes something.
        (
            with(
                &format!("{w}\nagent plain {{ provider: http url: \"http://a.invalid\" }}"),
                "agent: plain",
                "by: w",
            ),
            "agent `w` takes inputs and nothing here gives them",
        ),
    ];
    for (src, why) in cases {
        refused(src, why);
    }
    // The same task, given what its agent takes: accepted.
    accepted(&with(
        &format!("{w}\nagent plain {{ provider: http url: \"http://a.invalid\" }}"),
        "agent: plain",
        "by: w(company)",
    ));
}

#[test]
fn a_brace_in_an_agents_text_is_written_as_one() {
    let p = accepted(
        r#"
agent strict {
  provider: http
  url:      "http://agent.invalid"
  system:   "Answer with \{\"ok\": true\}."
}
use roles { owner }
main {
  agent: strict
  on fail { notify owner "x"  abort }
  task t -> out: Text { goal: "g" ensure out.exists }
  ensure out.exists
  return out
}"#,
    );
    let mut host = cast(&[]);
    run(&p, &mut host, &scratch("brace.jsonl"), json!({}));
    assert_eq!(host.seen[0].system, r#"Answer with {"ok": true}."#);
}

// ---------------------------------------- an address kept in a variable

#[test]
fn an_address_is_written_out_or_kept_in_a_variable_of_the_machine() {
    let p = accepted(
        r#"
agent remote { provider: openai  url: LEASH_TEST_MODEL_URL  model: "tiny" }
tools web { url: LEASH_TEST_WEB_URL  use: [fetch] }
api crm {
  url: LEASH_TEST_CRM_URL
  tool find(id: Text) -> Text get "/c/{id}" "Find a contact."
}
use roles { owner }
main {
  agent: remote
  on fail { notify owner "x"  abort }
  task t -> out: Text { goal: "g" ensure out.exists }
  ensure out.exists
  return out
}"#,
    );
    // Asked for like a key: named by `doctor`, and a run does not start
    // without it.
    let needs: Vec<(String, bool)> = p.needs().into_iter().map(|n| (n.var, n.set)).collect();
    for var in [
        "LEASH_TEST_MODEL_URL",
        "LEASH_TEST_WEB_URL",
        "LEASH_TEST_CRM_URL",
    ] {
        assert!(needs.contains(&(var.to_string(), false)), "{needs:?}");
    }
    let missing = p.missing_keys().unwrap();
    assert!(
        missing.contains("needs the variable LEASH_TEST_MODEL_URL"),
        "{missing}"
    );

    std::env::set_var("LEASH_TEST_MODEL_URL", "http://models.internal:11434/v1");
    let mut host = cast(&[]);
    let out = run(&p, &mut host, &scratch("address.jsonl"), json!({}));
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    assert_eq!(host.seen[0].url, "http://models.internal:11434/v1");
}

// --------------------------------------------------------------- modules

fn project(name: &str, files: &[(&str, &str)]) -> String {
    let dir = std::env::temp_dir().join(format!("leash-agents-proj-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for (path, text) in files {
        let p = dir.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    dir.to_string_lossy().to_string()
}

#[test]
fn agents_of_a_module_are_named_by_their_path_and_given_their_inputs() {
    let dir = project(
        "modules",
        &[
            (
                "main.leash",
                r#"
use roles { owner }
main(company: Text = "Nord") {
  agents: [staff::team::writer(company), staff::team::editor]
  run staff::team::polish("draft", company) -> text
  ensure text.exists
  return text
}
test "the module's agents do the work" {
  run main() as owner
  task write returns "a note"
  task tidy returns "a tidy note"
  expect done
  expect result == "a tidy note"
}
"#,
            ),
            (
                "staff/team.leash",
                r#"
public agent writer(company: Text) {
  provider: http
  url:      "http://agent.invalid"
  system:   "You write for {company}."
  on fail { retry 1  escalate to editor  notify owner "No text for {company}"  abort }
}
public agent editor {
  provider: http
  url:      "http://agent.invalid"
  on fail { notify owner "The editor failed"  abort }
}
// An input named like an agent of the module: in `agents: [...]` the first
// word is the agent, and what is in its brackets is the input.
public workflow polish(writer: Text, company: Text) -> Text {
  agents: [writer(company), editor]
  task write -> text: Text { goal: "Rewrite {writer}" ensure text.exists }
  task tidy  -> tidy: Text { by: editor  goal: "Tidy {text}" ensure tidy.exists }
  ensure tidy.exists
  return tidy
}
"#,
            ),
        ],
    );
    let p = Program::load(&dir).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    for r in p.test() {
        assert!(r.failures.is_empty(), "{}", r.failures.join("\n"));
    }
    let mut host = cast(&[]);
    let out = run(&p, &mut host, &scratch("modules.jsonl"), json!({}));
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    let who: Vec<(&str, &str)> = host
        .seen
        .iter()
        .map(|s| (s.agent.as_str(), s.system.as_str()))
        .collect();
    assert_eq!(
        who,
        [
            ("staff::team::writer", "You write for Nord."),
            ("staff::team::editor", "")
        ]
    );
}
