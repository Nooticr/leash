//! What is given, and to whom: values by name, values for whoever a failed
//! task is handed up to, the `on fail` of the agent it reaches, what a
//! schedule gives the run it begins, an agent handed to a workflow or kept
//! as a value, what a nested workflow is given, and the names a hook's
//! message reads.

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
    let dir = std::env::temp_dir().join(format!("leash-given-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name);
    let _ = std::fs::remove_file(&p);
    p.to_string_lossy().to_string()
}

fn events(journal: &str) -> Vec<Value> {
    std::fs::read_to_string(journal)
        .unwrap()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

/// Who was told, and in what words.
fn told(journal: &str) -> Vec<(String, String)> {
    events(journal)
        .into_iter()
        .filter(|e| e["kind"] == "notify.sent")
        .map(|e| {
            (
                e["data"]["to"].as_str().unwrap_or("").to_string(),
                e["data"]["message"].as_str().unwrap_or("").to_string(),
            )
        })
        .collect()
}

/// Each agent hands in what the script says for its name; `seen` keeps who
/// took each turn, for which task, and under what system text.
struct Cast {
    says: HashMap<&'static str, Value>,
    seen: Vec<(String, String, String)>,
}

fn cast(says: &[(&'static str, Value)]) -> Cast {
    Cast {
        says: says.iter().cloned().collect(),
        seen: vec![],
    }
}

impl Cast {
    fn agents(&self) -> Vec<&str> {
        self.seen.iter().map(|(_, a, _)| a.as_str()).collect()
    }
    fn systems(&self) -> Vec<&str> {
        self.seen.iter().map(|(_, _, s)| s.as_str()).collect()
    }
}

impl Host for &mut Cast {
    fn turn(&mut self, req: &TurnRequest) -> Result<Turn, String> {
        self.seen.push((
            req.task.to_string(),
            req.agent.name.clone(),
            req.system.to_string(),
        ));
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

/// Three agents that say who they are and for whom.
const STAFF: &str = r#"
agent junior(company: Text, tone: Text = "plain") {
  provider: http
  url:      "http://agent.invalid"
  system:   "Junior at {company}, {tone}."
}
agent senior(company: Text, effort: Text = "medium") {
  provider: http
  url:      "http://agent.invalid"
  system:   "Senior at {company}, {effort}."
}
agent plain { provider: http url: "http://agent.invalid" system: "Plain." }
use roles { owner, lead }
"#;

// ------------------------------------------------------------ by name

#[test]
fn an_agent_is_given_its_inputs_by_name() {
    let src = |agent: &str| {
        format!(
            r#"{STAFF}
main(company: Text = "Nord") {{
  {agent}
  on fail {{ notify owner "x" abort }}
  task t -> out: Text {{ goal: "g" ensure out.exists }}
  ensure out.exists
  return out
}}"#
        )
    };
    for (agent, system) in [
        // In any order, by name.
        (
            r#"agent: junior(tone: "warm", company: company)"#,
            "Junior at Nord, warm.",
        ),
        // The first in order, the rest by name.
        (
            r#"agent: junior(company, tone: "dry")"#,
            "Junior at Nord, dry.",
        ),
        // One passed over keeps its default.
        (
            r#"agents: [junior(company: "Sud")]"#,
            "Junior at Sud, plain.",
        ),
    ] {
        let p = accepted(&src(agent));
        let mut host = cast(&[]);
        let out = run(&p, &mut host, &scratch("named-agent.jsonl"), json!({}));
        assert!(matches!(out, Outcome::Done(_)), "{out:?}");
        assert_eq!(host.systems(), [system], "{agent}");
    }
    refused(
        &src(r#"agent: junior(firm: "Nord")"#),
        "agent `junior` has no input `firm` (it takes: company, tone)",
    );
    refused(
        &src(r#"agent: junior(company, company: "Sud")"#),
        "agent `junior` is given `company` twice",
    );
    refused(
        &src(r#"agent: junior(tone: "warm")"#),
        "agent `junior` is not given `company`, which has no default",
    );
    refused(
        &src(r#"agent: junior(tone: "warm", company)"#),
        "once a value is given by name, those after it are too",
    );
    refused(
        &src(r#"agent: junior(tone: 3, company: company)"#),
        "`tone`, given to agent `junior`,",
    );
}

#[test]
fn a_workflow_and_a_task_of_its_own_are_given_their_inputs_by_name() {
    plays(&format!(
        r#"{STAFF}
task greet(name: Text, company: Text, sign: Text = "The team") -> note: Text {{
  goal: "Welcome {{name}} to {{company}}, signed {{sign}}"
  ensure note.exists
}}

workflow line(first: Text = "a", second: Text = "b", third: Text) -> Text {{
  let all = "{{first}}-{{second}}-{{third}}"
  return all
}}

main(who: Text = "Ana") {{
  agent: plain
  on fail {{ notify owner "x" abort }}
  // In another order than the task declares them.
  run greet(company: "Nord", name: who) -> note
  // The first in order, one passed over, the last by name.
  run line("x", third: "z") -> spelled
  run line(third: "z") -> defaults
  ensure note.exists
  return "{{note}} {{spelled}} {{defaults}}"
}}

test "each value reaches the input it names" {{
  run main() as owner
  task greet returns "Welcome"
  expect done
  expect result == "Welcome x-b-z a-b-z"
}}
"#
    ));
    let src = |call: &str| {
        format!(
            r#"
use roles {{ owner }}
workflow line(first: Text, second: Text = "b") -> Text {{
  return "{{first}}-{{second}}"
}}
main() {{
  on fail {{ notify owner "x" abort }}
  {call}
  ensure out.exists
  return out
}}"#
        )
    };
    accepted(&src(r#"run line(second: "y", first: "x") -> out"#));
    accepted(&src(r#"spawn line(first: "x") -> out"#));
    refused(
        &src(r#"run line(frst: "x") -> out"#),
        "`line` has no input `frst` (it takes: first, second)",
    );
    refused(
        &src(r#"run line("x", first: "y") -> out"#),
        "`line` is given `first` twice",
    );
    refused(
        &src(r#"run line(second: "y") -> out"#),
        "`line` is not given `first`, which has no default",
    );
    refused(
        &src(r#"run line(first: 3) -> out"#),
        "`first`, given to `run line`,",
    );
}

// ------------------------------------------- handed up, with what it takes

#[test]
fn whoever_a_task_is_handed_up_to_is_given_what_it_takes() {
    // In a workflow's `on fail`: given as the workflow begins, and reached
    // by the tasks below it without being named in `agents:`.
    let p = accepted(&format!(
        r#"{STAFF}
main(company: Text = "Nord") {{
  agent: junior(company)
  on fail {{ retry 1  escalate to senior(company, effort: "high")  notify owner "x"  abort }}
  task t -> out: Text {{ goal: "g" ensure out == "right" }}
  ensure out.exists
  return out
}}"#
    ));
    let mut host = cast(&[("junior", json!("wrong")), ("senior", json!("right"))]);
    let out = run(&p, &mut host, &scratch("up-workflow.jsonl"), json!({}));
    assert!(matches!(&out, Outcome::Done(v) if v == "right"), "{out:?}");
    assert_eq!(
        host.systems(),
        [
            "Junior at Nord, plain.",
            "Junior at Nord, plain.",
            "Senior at Nord, high."
        ]
    );

    // In a task's own `on fail`: read where the task stands, so it can be
    // something the task before it found.
    let p = accepted(&format!(
        r#"{STAFF}
main() {{
  agent: plain
  on fail {{ notify owner "x" abort }}
  task find -> firm: Text {{ goal: "g" ensure firm.exists }}
  task t -> out: Text {{
    goal: "g"
    ensure out == "right"
    on fail {{ escalate to senior(firm)  notify owner "x"  abort }}
  }}
  ensure out.exists
  return out
}}"#
    ));
    let mut host = cast(&[("plain", json!("Forge Sud")), ("senior", json!("right"))]);
    let out = run(&p, &mut host, &scratch("up-task.jsonl"), json!({}));
    assert!(matches!(&out, Outcome::Done(v) if v == "right"), "{out:?}");
    assert_eq!(
        host.systems().last().copied(),
        Some("Senior at Forge Sud, medium.")
    );

    // In an agent's own `on fail`: read from what that agent was given.
    let p = accepted(
        r#"
agent first(company: Text) {
  provider: http
  url:      "http://agent.invalid"
  on fail { escalate to second(company, "from the first")  notify owner "x"  abort }
}
agent second(company: Text, note: Text) {
  provider: http
  url:      "http://agent.invalid"
  system:   "Second at {company}, {note}."
}
use roles { owner }
main() {
  agent: first("Atelier")
  task t -> out: Text { goal: "g" ensure out == "right" }
  ensure out.exists
  return out
}"#,
    );
    let mut host = cast(&[("first", json!("wrong")), ("second", json!("right"))]);
    let out = run(&p, &mut host, &scratch("up-agent.jsonl"), json!({}));
    assert!(matches!(&out, Outcome::Done(v) if v == "right"), "{out:?}");
    assert_eq!(
        host.systems().last().copied(),
        Some("Second at Atelier, from the first.")
    );

    let src = |policy: &str| {
        format!(
            r#"{STAFF}
main(company: Text = "Nord") {{
  agent: plain
  on fail {{ {policy}  notify owner "x"  abort }}
  task t -> out: Text {{ goal: "g" ensure out.exists }}
  ensure out.exists
  return out
}}"#
        )
    };
    refused(
        &src("escalate to senior(company, \"high\", 3)"),
        "agent `senior` takes 2 input(s), got 3",
    );
    refused(
        &src("escalate to senior(4)"),
        "`company`, given to agent `senior`,",
    );
    refused(
        &src("escalate to senior(out)"),
        "`out` is read before anything produces it",
    );
    refused(
        &src("escalate to senior(firm: company)"),
        "agent `senior` has no input `firm`",
    );
    // An agent's policy reads what the agent is given, nothing around it.
    refused(
        r#"
agent a(company: Text) {
  provider: http
  url: "http://a.invalid"
  on fail { escalate to b(topic)  notify owner "x"  abort }
}
agent b(company: Text) { provider: http url: "http://a.invalid" }
use roles { owner }
main(topic: Text = "x") {
  agent: a(topic)
  task t -> out: Text { goal: "g" ensure out.exists }
  ensure out.exists
  return out
}"#,
        "`topic` is read before anything produces it",
    );
}

// ------------------------------------- the `on fail` of the agent reached

/// `junior` hands up to `senior`; what `senior` says of a failure is in
/// `SENIOR`.
fn climb(senior: &str, task: &str) -> String {
    format!(
        r#"
agent junior(company: Text) {{
  provider: http
  url:      "http://agent.invalid"
  on fail {{ retry 1  escalate to senior  notify owner "junior's words, {{company}}"  abort }}
}}
agent senior(company: Text) {{
  provider: http
  url:      "http://agent.invalid"
  {senior}
}}
agent principal {{ provider: http url: "http://agent.invalid" }}
use roles {{ owner, lead }}
main(company: Text = "Nord") {{
  agents: [junior(company), senior("the senior's {{company}}")]
  task t -> out: Text {{ goal: "g" ensure out == "right" {task} }}
  ensure out.exists
  return out
}}"#
    )
}

#[test]
fn an_agent_a_task_climbs_to_plays_its_own_on_fail() {
    let wrong = [
        ("junior", json!("wrong")),
        ("senior", json!("wrong")),
        ("principal", json!("wrong")),
    ];
    // Its own attempts, and its own words to its own people: the junior's
    // policy is over once the task has left it.
    let p = accepted(&climb(
        r#"on fail { retry 2  notify lead "senior's words, {company}"  abort }"#,
        "",
    ));
    let mut host = cast(&wrong);
    let j = scratch("climb-own.jsonl");
    let out = run(&p, &mut host, &j, json!({}));
    assert!(matches!(out, Outcome::Failed(_)), "{out:?}");
    assert_eq!(
        host.agents(),
        ["junior", "junior", "senior", "senior", "senior"]
    );
    assert_eq!(
        told(&j),
        [(
            "lead".to_string(),
            "senior's words, the senior's Nord".to_string()
        )]
    );

    // An agent that says nothing of failures goes on under the policy that
    // brought the task to it: the same attempts, the same people told.
    let p = accepted(&climb("", ""));
    let mut host = cast(&wrong);
    let j = scratch("climb-none.jsonl");
    let out = run(&p, &mut host, &j, json!({}));
    assert!(matches!(out, Outcome::Failed(_)), "{out:?}");
    assert_eq!(host.agents(), ["junior", "junior", "senior", "senior"]);
    assert_eq!(
        told(&j),
        [("owner".to_string(), "junior's words, Nord".to_string())]
    );

    // It hands the task up in its turn: a climb of three, each on its own
    // terms, and only the last one's people hear.
    let p = accepted(&climb(
        r#"on fail { escalate to principal  notify lead "past the principal"  abort }"#,
        "",
    ));
    let mut host = cast(&wrong);
    let j = scratch("climb-three.jsonl");
    let out = run(&p, &mut host, &j, json!({}));
    assert!(matches!(out, Outcome::Failed(_)), "{out:?}");
    assert_eq!(host.agents(), ["junior", "junior", "senior", "principal"]);
    assert_eq!(
        told(&j),
        [("lead".to_string(), "past the principal".to_string())]
    );

    // What the task says itself holds all the way up, whoever it reaches.
    let p = accepted(&climb(
        r#"on fail { retry 2  notify lead "senior's words"  abort }"#,
        r#"on fail { escalate to senior  notify owner "the task's words"  abort }"#,
    ));
    let mut host = cast(&wrong);
    let j = scratch("climb-task.jsonl");
    let out = run(&p, &mut host, &j, json!({}));
    assert!(matches!(out, Outcome::Failed(_)), "{out:?}");
    assert_eq!(host.agents(), ["junior", "senior"]);
    assert_eq!(
        told(&j),
        [("owner".to_string(), "the task's words".to_string())]
    );

    // The one reached gets there: nobody is told anything.
    let p = accepted(&climb(
        r#"on fail { retry 2  notify lead "senior's words"  abort }"#,
        "",
    ));
    let mut host = cast(&[("junior", json!("wrong")), ("senior", json!("right"))]);
    let j = scratch("climb-done.jsonl");
    let out = run(&p, &mut host, &j, json!({}));
    assert!(matches!(&out, Outcome::Done(v) if v == "right"), "{out:?}");
    assert_eq!(host.agents(), ["junior", "junior", "senior"]);
    assert!(told(&j).is_empty());
}

#[test]
fn a_run_picked_up_again_is_with_the_same_agent_under_the_same_policy() {
    // Killed after the junior's two attempts: played again from its
    // journal, the task is with the senior, who has three of its own.
    let p = accepted(&climb(
        r#"on fail { retry 2  notify lead "senior's words"  abort }"#,
        "",
    ));
    let j = scratch("climb-resume.jsonl");
    let mut host = cast(&[("junior", json!("wrong")), ("senior", json!("wrong"))]);
    let out = run(&p, &mut host, &j, json!({}));
    assert!(matches!(out, Outcome::Failed(_)), "{out:?}");
    // Keep the journal up to the junior's second failure, and play again.
    let lines: Vec<String> = std::fs::read_to_string(&j)
        .unwrap()
        .lines()
        .map(String::from)
        .collect();
    let mut failures = 0;
    let mut kept = vec![];
    for l in lines {
        let failed = l.contains("\"task.attempt_failed\"");
        kept.push(l);
        if failed {
            failures += 1;
            if failures == 2 {
                break;
            }
        }
    }
    std::fs::write(&j, kept.join("\n") + "\n").unwrap();
    let mut host = cast(&[("junior", json!("wrong")), ("senior", json!("right"))]);
    let out = Engine::new(&p, &mut host)
        .journal(&j)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap()
        .outcome;
    assert!(matches!(&out, Outcome::Done(v) if v == "right"), "{out:?}");
    assert_eq!(host.agents(), ["senior"]);
}

#[test]
fn agents_that_hand_a_task_round_in_a_ring_are_refused() {
    let ring = |back: &str| {
        format!(
            r#"
agent a {{ provider: http url: "http://a.invalid" on fail {{ escalate to b notify owner "x" abort }} }}
agent b {{ provider: http url: "http://a.invalid" on fail {{ escalate to c notify owner "x" abort }} }}
agent c {{ provider: http url: "http://a.invalid" on fail {{ {back} notify owner "x" abort }} }}
use roles {{ owner }}
main() {{
  agent: a
  task t -> out: Text {{ goal: "g" ensure out.exists }}
  ensure out.exists
  return out
}}"#
        )
    };
    accepted(&ring(""));
    refused(
        &ring("escalate to a"),
        "escalates in a ring (a -> b -> c -> a)",
    );
    refused(&ring("escalate to c"), "agent `c` escalates to itself");
}

// ------------------------------------------------- what a schedule gives

#[test]
fn a_schedule_gives_the_run_it_begins_its_inputs() {
    let src = |schedule: &str| {
        format!(
            r#"{STAFF}
type Segment = "smes" | "schools"
workflow digest(segment: Segment, n: Int, note: Text = "weekly") -> Text {{
  {schedule}
  let line = "{{segment}} {{n}} {{note}}"
  return line
}}"#
        )
    };
    let p = accepted(&src(
        r#"schedule cron "0 9 * * 1" zone "Europe/Paris" as owner with (segment: "smes", n: 5)"#,
    ));
    let wf = &p.file.workflows[0];
    let s = &wf.body.schedules[0];
    assert_eq!(
        s.src(),
        r#"cron "0 9 * * 1" zone "Europe/Paris" as owner with (segment: "smes", n: 5)"#
    );
    // What the server starts the run with.
    let inputs = leash::runtime::plain_inputs(&p.file, wf, &s.inputs).unwrap();
    assert_eq!(inputs, json!({"segment": "smes", "n": 5}));
    let out = run(&p, &mut cast(&[]), &scratch("scheduled.jsonl"), inputs);
    assert!(
        matches!(&out, Outcome::Done(v) if v == "smes 5 weekly"),
        "{out:?}"
    );

    // Still refused when an input is left to nobody.
    refused(
        &src(r#"schedule every 6h as owner with (n: 5)"#),
        "nobody is there to give `segment` when `digest` starts on its own",
    );
    refused(
        &src(r#"schedule every 6h as owner with (segment: "smes", n: 5, size: 3)"#),
        "`digest` has no input `size` (it takes: segment, n, note)",
    );
    refused(
        &src(r#"schedule every 6h as owner with (segment: "smes", n: "five")"#),
        "`n`, given by the schedule of `digest`,",
    );
    refused(
        &src(r#"schedule every 6h as owner with (segment: "farms", n: 5)"#),
        "\"farms\" is not a Segment",
    );
    refused(
        &src(r#"schedule every 6h as owner with (segment: "smes", n: count)"#),
        "nothing exists yet when a run starts on its own",
    );
    refused(
        &src(r#"schedule every 6h as owner with (segment: "smes", n: 5, n: 6)"#),
        "`n` is given twice",
    );
}

// ------------------------------------------- an agent handed to a workflow

/// A workflow that works with whichever agent it is handed.
const REVIEW: &str = r#"
workflow review(text: Text, reviewer: Agent) -> Text {
  agent: reviewer
  on fail { notify owner "No verdict" abort }
  task judge_it -> verdict: Text { goal: "Is this good? {text}" ensure verdict.exists }
  ensure verdict.exists
  return verdict
}
"#;

#[test]
fn a_workflow_is_handed_an_agent_by_whoever_runs_it() {
    let src = |main: &str| format!("{STAFF}{REVIEW}{main}");
    // With what it is given where it is handed over.
    let p = accepted(&src(r#"
main(company: Text = "Nord") {
  on fail { notify owner "x" abort }
  run review("a draft", senior(company, "high")) -> first
  run review(reviewer: junior(company), text: "another") -> second
  ensure second.exists
  return "{first} {second}"
}"#));
    let mut host = cast(&[("senior", json!("fine")), ("junior", json!("hm"))]);
    let out = run(&p, &mut host, &scratch("handed.jsonl"), json!({}));
    assert!(
        matches!(&out, Outcome::Done(v) if v == "fine hm"),
        "{out:?}"
    );
    assert_eq!(
        host.systems(),
        ["Senior at Nord, high.", "Junior at Nord, plain."]
    );

    // The agent handed over is given its own values by name too.
    let p = accepted(&src(r#"
main(company: Text = "Nord") {
  on fail { notify owner "x" abort }
  run review("a draft", senior(effort: "max", company: company)) -> first
  ensure first.exists
  return first
}"#));
    let mut host = cast(&[]);
    let out = run(&p, &mut host, &scratch("handed-named.jsonl"), json!({}));
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    assert_eq!(host.systems(), ["Senior at Nord, max."]);

    // Named alone, it is the agent as this workflow bound it.
    let p = accepted(&src(r#"
main(company: Text = "Nord") {
  agents: [junior(company, "warm"), senior(company)]
  on fail { notify owner "x" abort }
  run review("a draft", junior) -> first
  ensure first.exists
  return first
}"#));
    let mut host = cast(&[]);
    let out = run(&p, &mut host, &scratch("handed-bound.jsonl"), json!({}));
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    assert_eq!(host.systems(), ["Junior at Nord, warm."]);

    // Handed on as it came, and from outside by its name.
    let p = accepted(&src(r#"
main(reviewer: Agent = senior("Sud")) {
  on fail { notify owner "x" abort }
  run review("a draft", reviewer) -> first
  ensure first.exists
  return first
}"#));
    let mut host = cast(&[]);
    let out = run(&p, &mut host, &scratch("handed-default.jsonl"), json!({}));
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    assert_eq!(host.systems(), ["Senior at Sud, medium."]);
    let mut host = cast(&[]);
    let out = run(
        &p,
        &mut host,
        &scratch("handed-name.jsonl"),
        json!({"reviewer": "plain"}),
    );
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    assert_eq!(host.systems(), ["Plain."]);
    let mut host = cast(&[]);
    let out = run(
        &p,
        &mut host,
        &scratch("handed-object.jsonl"),
        json!({"reviewer": {"agent": "junior", "given": {"company": "Est"}}}),
    );
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    assert_eq!(host.systems(), ["Junior at Est, plain."]);
    // A name that is no agent, or an agent left without what it takes, is
    // refused before anything runs.
    for (given, why) in [
        (json!({"reviewer": "nobody"}), "no agent `nobody`"),
        (
            json!({"reviewer": "senior"}),
            "agent `senior` takes `company` and nothing gives it",
        ),
        (
            json!({"reviewer": {"agent": "senior", "given": {"company": 3}}}),
            "agent `senior`, `company`",
        ),
        (json!({"reviewer": 7}), "expected an agent, by its name"),
    ] {
        let mut host = cast(&[]);
        let out = run(&p, &mut host, &scratch("handed-bad.jsonl"), given);
        assert!(
            matches!(&out, Outcome::Failed(m) if m.contains(why)),
            "{out:?}, expected `{why}`"
        );
        assert!(host.seen.is_empty());
    }
}

#[test]
fn a_handed_agent_is_named_wherever_an_agent_is() {
    // By a task, as whom a failed task goes up to, and in a test.
    plays(&format!(
        r#"{STAFF}
workflow reply(message: Text, writer: Agent, checker: Agent) -> Text {{
  agents: [writer, plain]
  on fail {{ retry 1  escalate to checker  notify owner "No reply"  abort }}
  task draft -> text: Text {{ goal: "Answer {{message}}" ensure text.words >= 2 }}
  task check -> verdict: Text {{ by: checker  goal: "Good? {{text}}" ensure verdict.exists }}
  ensure verdict.exists
  return "{{text}} / {{verdict}}"
}}

main(company: Text = "Nord") {{
  on fail {{ notify owner "x" abort }}
  run reply("hello", junior(company), checker: senior(company)) -> out
  ensure out.exists
  return out
}}

test "the reply is written by the one, checked by the other" {{
  run main() as owner
  task draft returns "short" then returns "too" then returns "long enough"
  task check returns "yes"
  expect done
  expect result == "long enough / yes"
}}

test "the workflow itself, handed its agents by the test" {{
  run reply(message: "hi", writer: plain, checker: senior("Sud")) as owner
  task draft returns "well then"
  task check returns "yes"
  expect done
}}
"#
    ));
    // Who took each turn: the writer twice, then the checker it went up to.
    let p = accepted(&format!(
        r#"{STAFF}
workflow reply(message: Text, writer: Agent, checker: Agent) -> Text {{
  agent: writer
  on fail {{ retry 1  escalate to checker  notify owner "No reply"  abort }}
  task draft -> text: Text {{ goal: "Answer {{message}}" ensure text == "right" }}
  ensure text.exists
  return text
}}
main() {{
  on fail {{ notify owner "x" abort }}
  run reply("hello", junior("Nord"), senior("Nord", "max")) -> out
  ensure out.exists
  return out
}}"#
    ));
    let mut host = cast(&[("junior", json!("wrong")), ("senior", json!("right"))]);
    let out = run(&p, &mut host, &scratch("handed-up.jsonl"), json!({}));
    assert!(matches!(&out, Outcome::Done(v) if v == "right"), "{out:?}");
    assert_eq!(
        host.systems(),
        [
            "Junior at Nord, plain.",
            "Junior at Nord, plain.",
            "Senior at Nord, max."
        ]
    );
}

#[test]
fn what_the_compiler_refuses_of_a_handed_agent() {
    let src = |review: &str, main: &str| format!("{STAFF}{review}{main}");
    let main = r#"
main() {
  on fail { notify owner "x" abort }
  run review("a draft", plain) -> first
  ensure first.exists
  return first
}"#;
    let review = |header: &str, body: &str| {
        format!(
            r#"
workflow review({header}) -> Text {{
  {body}
  task judge_it -> verdict: Text {{ goal: "Is this good? {{text}}" ensure verdict.exists }}
  ensure verdict.exists
  return verdict
}}"#
        )
    };
    let on_fail = r#"on fail { notify owner "x" abort }"#;
    accepted(&src(
        &review(
            "text: Text, reviewer: Agent",
            &format!("agent: reviewer {on_fail}"),
        ),
        main,
    ));
    // It comes with what it was given.
    refused(
        &src(
            &review(
                "text: Text, reviewer: Agent",
                &format!("agent: reviewer(text) {on_fail}"),
            ),
            main,
        ),
        "`reviewer` holds an agent, which comes with what it was given",
    );
    // It rests on the agent it is handed: the one handed says what
    // happens on a failure.
    refused(
        &src(
            &review("text: Text, reviewer: Agent", "agent: reviewer"),
            main,
        ),
        "task `judge_it` of `review` rests on the `on fail` of its agent (`reviewer`): neither it nor a workflow around it has one. That agent may be `plain`, named here, which has no `on fail`",
    );
    // Read as a value, it is its name.
    accepted(&src(
        &review(
            "text: Text, reviewer: Agent",
            &format!("agent: reviewer {on_fail} say \"by {{reviewer}}\""),
        ),
        main,
    ));
    // The input says one thing.
    refused(
        &src(
            &review(
                "text: Text, senior: Agent",
                &format!("agent: senior {on_fail}"),
            ),
            main,
        ),
        "`senior`, an input of `review`, is also the name of an agent",
    );
    let handed = review(
        "text: Text, reviewer: Agent",
        &format!("agent: reviewer {on_fail}"),
    );
    for (call, why) in [
        (
            r#"run review("a draft", "plain") -> first"#,
            "is a Text, where an Agent is expected",
        ),
        (
            r#"run review("a draft", nobody) -> first"#,
            "`nobody` is read before anything produces it",
        ),
        (
            r#"run review("a draft", senior) -> first"#,
            "agent `senior` takes inputs and nothing here gives them",
        ),
        (
            r#"run review("a draft", senior(3)) -> first"#,
            "`company`, given to agent `senior`,",
        ),
        (
            r#"run review(plain, plain) -> first"#,
            "is an Agent, where a Text is expected",
        ),
    ] {
        refused(
            &src(
                &handed,
                &format!(
                    "\nmain() {{\n  {on_fail}\n  {call}\n  ensure first.exists\n  return first\n}}"
                ),
            ),
            why,
        );
    }
    // Its default is an agent that needs nothing more.
    refused(
        &format!("{STAFF}\nmain(reviewer: Agent = senior) {{ return \"x\" }}"),
        "agent `senior` takes inputs and nothing here gives them",
    );
    refused(
        &format!("{STAFF}\nmain(reviewer: Agent = \"plain\") {{ return \"x\" }}"),
        "the default of `reviewer` is a Text, where an Agent is expected",
    );
}

// --------------------------------------- what a nested workflow is given

#[test]
fn a_nested_workflow_is_given_its_inputs_where_it_stands() {
    let src = |nested: &str, after: &str| {
        format!(
            r#"{STAFF}
main(company: Text = "Nord") {{
  agent: plain
  on fail {{ notify owner "x" abort }}
  draft: Text = task write {{ goal: "Write." ensure draft.exists }}
  {nested}
  ensure out.exists
  return {after}
}}"#
        )
    };
    let polish = r#"workflow polish(text: Text = draft, limit: Int = 3, who: Agent = senior(company)) -> out: Text {
    agent: who
    after workflow { notify owner "polished {text} to {limit}" }
    out: Text = task tidy { goal: "Tidy {text} to {limit} words." ensure out.exists }
    ensure out.exists
  }"#;
    let p = accepted(&src(polish, r#""{draft} {out}""#));
    let mut host = cast(&[("plain", json!("rough")), ("senior", json!("fine"))]);
    let journal = scratch("nested.jsonl");
    let out = run(&p, &mut host, &journal, json!({}));
    assert!(
        matches!(&out, Outcome::Done(v) if v == "rough fine"),
        "{out:?}"
    );
    // Its agent is the one it was given, with what that one was given.
    assert_eq!(host.systems(), ["Plain.", "Senior at Nord, medium."]);
    // Its hooks read what it was given.
    assert!(
        told(&journal).contains(&("owner".into(), "polished rough to 3".into())),
        "{:?}",
        told(&journal)
    );
    // Nobody is there to give it anything: each input says its value.
    refused(
        &src(
            r#"workflow polish(text: Text) -> out: Text {
    out: Text = task tidy { goal: "Tidy {text}." ensure out.exists }
    ensure out.exists
  }"#,
            "out",
        ),
        "`polish` is played where it is written, so `text` says its value there",
    );
    // Held to what it says it takes.
    refused(
        &src(
            r#"workflow polish(limit: Int = draft) -> out: Text {
    out: Text = task tidy { goal: "Tidy to {limit}." ensure out.exists }
    ensure out.exists
  }"#,
            "out",
        ),
        "`limit`, an input of `polish`, is a Text, where an Int is expected",
    );
    // Read where it stands: from what exists there.
    refused(
        &src(
            r#"workflow polish(text: Text = later) -> out: Text {
    out: Text = task tidy { goal: "Tidy {text}." ensure out.exists }
    ensure out.exists
  }"#,
            "out",
        ),
        "`later` is read before anything produces it",
    );
    // What it is given is its own: the workflow around does not see it.
    refused(
        &src(polish, "text"),
        "`text` is read before anything produces it",
    );
}

// ------------------------------------------------- an agent is a value

const DESK: &str = r#"
type Desk { topic: Text, worker: Agent }

workflow panel(text: Text, judges: List<Agent>) -> List<Text> {
  on fail { notify owner "x" abort }
  verdicts = for judge in judges {
    task rate -> v: Text { by: judge goal: "Rate {text}" ensure v.exists }
    yield "{judge}: {v}"
  }
  ensure verdicts.len > 0
  return verdicts
}

workflow pick(urgent: Bool, company: Text) -> Agent {
  who = if urgent {
    yield senior(company, effort: "high")
  } else {
    yield junior(company)
  }
  return who
}
"#;

#[test]
fn an_agent_is_kept_in_a_list_a_record_and_a_result() {
    let p = accepted(&format!(
        r#"{STAFF}{DESK}
main(company: Text = "Nord") {{
  agents: [junior(company), senior(company, "high")]
  on fail {{ notify owner "x" abort }}
  let desk = Desk {{ topic: "billing", worker: senior() }}
  run panel("a draft", [junior(), senior(company), plain()]) -> all
  first: Text = task open {{ by: desk.worker goal: "Open {{desk.topic}}" ensure first.exists }}
  who: Agent = task route {{ goal: "Who takes this?" ensure who.exists }}
  last: Text = task close {{ by: who goal: "Close" ensure last.exists }}
  run pick(true, company) -> chosen
  end: Text = task sign {{ by: chosen goal: "Sign" ensure end.exists }}
  ensure end.exists
  return "{{all.len}} {{all.first}} | {{first}} {{who}} {{last}} {{chosen}} {{end}}"
}}"#
    ));
    // `junior` hands in a name wherever it works: for `route`, an agent's.
    let mut host = cast(&[("junior", json!("plain")), ("senior", json!("fine"))]);
    let journal = scratch("values.jsonl");
    let out = run(&p, &mut host, &journal, json!({}));
    assert!(
        // What the loop wrote reads each agent as its name.
        matches!(&out, Outcome::Done(v) if v == "3 junior: plain | fine plain ok senior fine"),
        "{out:?}"
    );
    assert_eq!(
        host.systems(),
        [
            // The list: one as the workflow gave it its inputs, one given
            // them there, one that takes none.
            "Junior at Nord, plain.",
            "Senior at Nord, medium.",
            "Plain.",
            // The record's: `senior()`, as the workflow named it.
            "Senior at Nord, high.",
            // `route`, by the first one; `close`, by whoever it chose.
            "Junior at Nord, plain.",
            "Plain.",
            // The one a workflow worked out and returned.
            "Senior at Nord, high.",
        ]
    );
}

#[test]
fn an_agent_a_task_chooses_is_one_of_the_program() {
    let p = accepted(&format!(
        r#"{STAFF}
main() {{
  agent: plain
  on fail {{ notify owner "nobody was chosen" abort }}
  who: Agent = task route {{ goal: "Who takes this?" ensure who.exists }}
  last: Text = task close {{ by: who goal: "Close" ensure last.exists }}
  ensure last.exists
  return last
}}"#
    ));
    // The choice is shown to the model as the agents that need nothing
    // more, by name, and each agent that takes inputs with what it takes.
    let shape = leash::expr::schema(&leash::ast::Type::Agent, &p.file);
    assert_eq!(shape["anyOf"][0]["enum"], json!(["plain"]));
    assert_eq!(
        shape["anyOf"][2]["properties"]["agent"]["enum"],
        json!(["senior"])
    );
    assert_eq!(
        shape["anyOf"][2]["properties"]["given"]["required"],
        json!(["company"])
    );
    // A name that is no agent is a result of the wrong type: refused.
    let mut host = cast(&[("plain", json!("nobody"))]);
    let journal = scratch("chosen.jsonl");
    let out = run(&p, &mut host, &journal, json!({}));
    assert!(matches!(&out, Outcome::Failed(_)), "{out:?}");
    assert!(events(&journal)
        .iter()
        .any(|e| e.to_string().contains("no agent `nobody`")));
    // One that needs what nobody gave it is refused too.
    let mut host = cast(&[("plain", json!("senior"))]);
    let journal = scratch("chosen2.jsonl");
    let out = run(&p, &mut host, &journal, json!({}));
    assert!(matches!(&out, Outcome::Failed(_)), "{out:?}");
    assert!(events(&journal)
        .iter()
        .any(|e| e.to_string().contains("agent `senior` takes `company`")));
    // Chosen with what it takes, it works as if it had been written there.
    let mut host = cast(&[(
        "plain",
        json!({"agent": "senior", "given": {"company": "Nord", "effort": "high"}}),
    )]);
    let journal = scratch("chosen3.jsonl");
    let out = run(&p, &mut host, &journal, json!({}));
    assert!(matches!(&out, Outcome::Done(v) if v == "ok"), "{out:?}");
    assert_eq!(host.agents(), ["plain", "senior"]);
    assert_eq!(host.systems()[1], "Senior at Nord, high.");
    // What it is given is held to the types it takes.
    let mut host = cast(&[("plain", json!({"agent": "senior", "given": {"company": 3}}))]);
    let journal = scratch("chosen4.jsonl");
    let out = run(&p, &mut host, &journal, json!({}));
    assert!(matches!(&out, Outcome::Failed(_)), "{out:?}");
    assert!(events(&journal)
        .iter()
        .any(|e| e.to_string().contains("agent `senior`, `company`")));
}

#[test]
fn what_the_compiler_refuses_of_an_agent_as_a_value() {
    let main = |body: &str| {
        format!(
            r#"{STAFF}{DESK}
main(company: Text = "Nord", text: Text = "a draft") {{
  agent: plain
  on fail {{ notify owner "x" abort }}
  {body}
  ensure out.exists
  return out
}}"#
        )
    };
    let task =
        |by: &str| format!("out: Text = task t {{ by: {by} goal: \"g\" ensure out.exists }}");
    accepted(&main(&format!(
        "let who = senior(company)\n  {}",
        task("who")
    )));
    // Where an agent works, an agent is named, or a value that holds one.
    refused(
        &main(&task("text")),
        "`text` is a Text: where an agent works",
    );
    refused(&main(&task("nobody")), "agent `nobody` is not declared");
    // A value that holds an agent comes with what it was given.
    refused(
        &main(&format!(
            "let who = senior(company)\n  {}",
            task("who(company)")
        )),
        "`who` holds an agent, which comes with what it was given",
    );
    // Its bare name is the agent, wherever no value bears that name.
    accepted(&main(&format!("let who = plain\n  {}", task("who"))));
    accepted(&main(&format!(
        "let all = [plain, senior(company)]\n  {}",
        task("all.first")
    )));
    refused(
        &main(&format!("let who = senior\n  {}", task("who"))),
        "agent `senior` takes inputs and nothing here gives them",
    );
    // A name that is a value somewhere in the workflow is that value.
    refused(
        &main(&format!(
            "let who = junior\n  let junior = \"x\"\n  {}",
            task("who")
        )),
        "`junior` is an agent; as a value it is written `junior(...)`",
    );
    // Named alone, it has what it needs.
    refused(
        &main(&format!("let who = senior()\n  {}", task("who"))),
        "agent `senior` takes inputs and nothing here gives them",
    );
    refused(
        &main(&format!("let who = senior(tone: \"x\")\n  {}", task("who"))),
        "agent `senior` has no input `tone`",
    );
    refused(
        &main(&format!("let who = senior(3)\n  {}", task("who"))),
        "`company`, given to agent `senior`, is an Int",
    );
    // One name, one thing.
    refused(
        &main(&format!("let plain = senior(company)\n  {}", task("plain"))),
        "`plain` is an agent of the program and, here, a value that holds one",
    );
    // Two agents are the same when they are the same agent, given the
    // same things.
    accepted(&main(&format!(
        "let who = plain\n  {}\n  ensure who == plain && who != senior(company)",
        task("who")
    )));
    refused(
        &main(&format!(
            "let who = plain\n  {}\n  ensure who == \"plain\"",
            task("who")
        )),
        "`==` compares an Agent with a Text: they are never equal",
    );
}

// -------------------- the `on fail` of an agent a workflow is handed

const STRICT: &str = r#"
agent strict(company: Text) {
  provider: http
  url:      "http://agent.invalid"
  system:   "Strict at {company}."
  on fail { notify lead "strict at {company} gave up" abort }
}

workflow review(text: Text, reviewer: Agent) -> Text {
  agent: reviewer
  task judge_it -> verdict: Text { goal: "Is this good? {text}" ensure verdict == "yes" }
  ensure verdict.exists
  return verdict
}

workflow outer(text: Text, r: Agent) -> Text {
  on fail { notify owner "outer" abort }
  run review(text, r) -> v
  ensure v.exists
  return v
}
"#;

#[test]
fn a_workflow_may_rest_on_the_on_fail_of_the_agent_it_is_handed() {
    let src = |main: &str| format!("{STAFF}{STRICT}{main}");
    let main = |call: &str| {
        format!(
            "\nmain(company: Text = \"Nord\") {{\n  on fail {{ notify owner \"main\" abort }}\n  {call}\n  ensure first.exists\n  return first\n}}"
        )
    };
    // `review` says nothing of failures: it is handed an agent that does.
    let p = accepted(&src(&main(
        r#"run review("a draft", strict(company)) -> first"#,
    )));
    assert_eq!(p.file.workflow("review").unwrap().leans, ["reviewer"]);
    let mut host = cast(&[("strict", json!("no"))]);
    let journal = scratch("leans.jsonl");
    let out = run(&p, &mut host, &journal, json!({}));
    assert!(matches!(&out, Outcome::Failed(_)), "{out:?}");
    // It is that agent's words that are heard.
    assert!(
        told(&journal).contains(&("lead".into(), "strict at Nord gave up".into())),
        "{:?}",
        told(&journal)
    );
    // One that says nothing of failures is not handed over.
    refused(
        &src(&main(r#"run review("a draft", plain) -> first"#)),
        "task `judge_it` of `review` rests on the `on fail` of its agent (`reviewer`): neither it nor a workflow around it has one. That agent may be `plain`, named here, which has no `on fail`: give `plain` one, or the task, or `review`",
    );
    // Handing it on is resting on it: the promise is asked one step up.
    let p = accepted(&src(&main(
        r#"run outer("a draft", strict(company)) -> first"#,
    )));
    assert_eq!(p.file.workflow("outer").unwrap().leans, ["r"]);
    refused(
        &src(&main(r#"run outer("a draft", plain) -> first"#)),
        "task `judge_it` of `review` rests on the `on fail` of its agent (`reviewer`)",
    );
    // An agent worked out on the way is followed to where it was named.
    accepted(&src(&main(
        "let who = strict(company)\n  run review(\"a draft\", who) -> first",
    )));
    refused(
        &src(&main(
            "let who = plain\n  let all = [strict(company), who]\n  run review(\"a draft\", all.at(2)) -> first",
        )),
        "That agent may be `plain`, named here, which has no `on fail`",
    );
    // A default, a schedule and a test hand one over too.
    refused(
        &format!(
            "{STAFF}{}",
            STRICT.replace("reviewer: Agent)", "reviewer: Agent = plain)")
        ),
        "may be `plain`, named here, which has no `on fail`",
    );
    refused(
        &format!(
            "{STAFF}{}",
            STRICT.replace(
                "  agent: reviewer\n",
                "  agent: reviewer\n  schedule every 1d as owner with (text: \"x\", reviewer: plain)\n"
            )
        ),
        "may be `plain`, named here, which has no `on fail`",
    );
    refused(
        &format!(
            "{STAFF}{STRICT}\ntest \"t\" {{\n  run review(text: \"x\", reviewer: plain)\n  task judge_it returns \"yes\"\n  expect done\n}}"
        ),
        "may be `plain`, named here, which has no `on fail`",
    );
    // From outside, it is looked at before the run begins.
    let p = accepted(&format!("{STAFF}{STRICT}"));
    let begin = |inputs: Value, journal: &str| {
        let mut host = cast(&[("strict", json!("yes")), ("plain", json!("yes"))]);
        let out = Engine::new(&p, &mut host)
            .journal(journal)
            .run(Some("review"), &inputs, &json!({}), "owner")
            .unwrap()
            .outcome;
        (out, host.seen.len())
    };
    let (out, turns) = begin(
        json!({"text": "x", "reviewer": "plain"}),
        &scratch("leans-out.jsonl"),
    );
    assert!(
        matches!(&out, Outcome::Failed(m) if m.contains("agent `plain` has no `on fail`")),
        "{out:?}"
    );
    assert_eq!(turns, 0);
    let (out, _) = begin(
        json!({"text": "x", "reviewer": {"agent": "strict", "given": {"company": "Sud"}}}),
        &scratch("leans-in.jsonl"),
    );
    assert!(matches!(&out, Outcome::Done(v) if v == "yes"), "{out:?}");
    // With an `on fail` of its own, the workflow takes any agent.
    accepted(&format!(
        "{STAFF}{}{}",
        STRICT.replace(
            "  agent: reviewer\n",
            "  agent: reviewer\n  on fail { notify owner \"review\" abort }\n"
        ),
        main(r#"run review("a draft", plain) -> first"#)
    ));
    // An agent a nested workflow is given under a new name is followed too.
    let nested = format!(
        r#"{STAFF}{}
workflow review(text: Text, reviewer: Agent) -> Text {{
  access {{ decide: [owner] }}
  workflow inner(c: Agent = reviewer) -> verdict: Text {{
    agent: c
    task judge_it -> verdict: Text {{ goal: "Is this good? {{text}}" ensure verdict.exists }}
    ensure verdict.exists
  }}
  ensure verdict.exists
  return verdict
}}"#,
        STRICT.split("workflow review").next().unwrap()
    );
    let p = accepted(&nested);
    assert_eq!(p.file.workflow("review").unwrap().leans, ["reviewer"]);
    refused(
        &format!(
            "{nested}{}",
            main(r#"run review("a draft", plain) -> first"#)
        ),
        "task `judge_it` of `review` rests on the `on fail` of its agent (`c`)",
    );
}

// ------------------------------------- an agent that is worked out

#[test]
fn an_agent_that_is_worked_out_is_followed_to_where_it_was_named() {
    let staff = format!("{STAFF}{}", STRICT.split("workflow review").next().unwrap());
    // Through a list and the variable of a loop.
    let looped = |agents: &str| {
        format!(
            r#"{staff}
main(company: Text = "Nord") {{
  access {{ decide: [owner] }}
  let all = {agents}
  notes = for r in all {{
    task read -> note: Text {{ by: r goal: "Read" ensure note.exists }}
    yield note
  }}
  ensure notes.len > 0
  return "{{notes.len}}"
}}"#
        )
    };
    let p = accepted(&looped("[strict(company), strict(\"Sud\")]"));
    assert_eq!(p.file.workflow("main").unwrap().rests, ["r"]);
    refused(
        &looped("[strict(company), plain]"),
        "task `read` of `main` rests on the `on fail` of its agent (`r`): neither it nor a workflow around it has one. That agent may be `plain`, named here",
    );
    // Through a record, a branch, and what a workflow returns.
    let desk = |first: &str| {
        format!(
            r#"{staff}
type Desk {{ worker: Agent, name: Text }}
workflow pick(kind: Text, company: Text) -> Desk {{
  desk = if kind == "a" {{
    yield Desk {{ worker: {first}, name: "a" }}
  }} else {{
    yield Desk {{ worker: strict(company), name: "b" }}
  }}
  return desk
}}
workflow work(desk: Desk) -> Text {{
  agent: desk.worker
  task read -> note: Text {{ goal: "Read" ensure note.exists }}
  ensure note.exists
  return note
}}
main(company: Text = "Nord") {{
  access {{ decide: [owner] }}
  run pick("a", company) -> desk
  run work(desk) -> out
  ensure out.exists
  return out
}}"#
        )
    };
    let p = accepted(&desk("strict(\"Sud\")"));
    assert_eq!(p.file.workflow("work").unwrap().leans, ["desk"]);
    let mut host = cast(&[("strict", json!("read"))]);
    let out = run(&p, &mut host, &scratch("desk.jsonl"), json!({}));
    assert!(matches!(&out, Outcome::Done(v) if v == "read"), "{out:?}");
    assert_eq!(host.systems(), ["Strict at Sud."]);
    refused(
        &desk("plain"),
        "task `read` of `work` rests on the `on fail` of its agent (`desk.worker`): neither it nor a workflow around it has one. That agent may be `plain`, named here",
    );
    // From outside, an agent is looked at wherever it is in the value.
    let begin = |inputs: Value| {
        let mut host = cast(&[]);
        Engine::new(&p, &mut host)
            .journal(&scratch("desk-out.jsonl"))
            .run(Some("work"), &inputs, &json!({}), "owner")
            .unwrap()
            .outcome
    };
    let out = begin(json!({"desk": {"worker": "plain", "name": "x"}}));
    assert!(
        matches!(&out, Outcome::Failed(m) if m.contains("agent `plain` has no `on fail`")),
        "{out:?}"
    );
    let out = begin(
        json!({"desk": {"worker": {"agent": "strict", "given": {"company": "Est"}}, "name": "x"}}),
    );
    assert!(matches!(&out, Outcome::Done(_)), "{out:?}");
    // An agent a task or a person chooses may be any agent of the program.
    let chosen = |staff: &str, how: &str| {
        format!(
            r#"{staff}
workflow work(who: Agent) -> Text {{
  agent: who
  task read -> note: Text {{ goal: "Read" ensure note.exists }}
  ensure note.exists
  return note
}}
main() {{
  agent: strict("Nord")
  {how}
  run work(who) -> out
  ensure out.exists
  return out
}}"#
        )
    };
    let by_task = "task choose -> who: Agent { goal: \"Pick\" ensure who.exists }";
    let by_person = "ask owner -> who: Agent { show: \"Who?\" }";
    refused(
        &chosen(&staff, by_task),
        "That agent may be whichever task `choose` chooses, and agent `junior` has no `on fail`: give every agent one, or the task, or `work`",
    );
    refused(
        &chosen(&staff, by_person),
        "That agent may be whichever the person asked for `who` chooses",
    );
    let all_strict = format!(
        "{}\nuse roles {{ owner, lead }}",
        STRICT.split("workflow review").next().unwrap()
    );
    let p = accepted(&chosen(&all_strict, by_task));
    let mut host = cast(&[(
        "strict",
        json!({"agent": "strict", "given": {"company": "Sud"}}),
    )]);
    let out = run(&p, &mut host, &scratch("chosen-rest.jsonl"), json!({}));
    // `strict` at Nord chose `strict` at Sud, which then read: what it
    // handed in is not a text, twice, so the run fails, heard through its own
    // words.
    assert!(matches!(&out, Outcome::Failed(_)), "{out:?}");
    assert_eq!(
        host.systems(),
        ["Strict at Nord.", "Strict at Sud.", "Strict at Sud."]
    );
    accepted(&chosen(&all_strict, by_person));
    // Through a signal, to whoever it begins.
    let signalled = |first: &str| {
        format!(
            r#"{staff}
signal picked: Agent
workflow heard(who: Agent) -> Text {{
  on signal picked as owner
  agent: who
  task read -> note: Text {{ goal: "Read" ensure note.exists }}
  ensure note.exists
  return note
}}
main() {{
  access {{ decide: [owner] }}
  let sent = "x"
  emit picked({first})
  ensure sent.exists
  return sent
}}"#
        )
    };
    accepted(&signalled("strict(\"Nord\")"));
    refused(
        &signalled("plain"),
        "task `read` of `heard` rests on the `on fail` of its agent (`who`)",
    );
}

// ------------------------------------------- an agent, wherever a value goes

#[test]
fn an_agent_goes_wherever_a_value_goes() {
    // A rule, a signal, a record and another agent's inputs hold one.
    plays(&format!(
        r#"{STAFF}
agent strict(effort: Text = "low") {{
  provider: http url: "http://agent.invalid" system: "Strict {{effort}}."
  on fail {{ retry 1 notify owner "strict could not" abort }}
}}
agent boss(helper: Agent = strict, level: Int = 1) {{
  provider: http url: "http://agent.invalid" system: "Boss {{level}}, helped by {{helper}}."
  on fail {{ retry 1 escalate to helper notify owner "boss and {{helper}} could not" abort }}
}}
rule is_strict(a: Agent) = a == strict
signal picked: Agent
workflow heard(who: Agent) -> Text {{
  on signal picked as owner
  agent: who
  on fail {{ notify owner "x" abort }}
  task read -> note: Text {{ goal: "Read" ensure note.exists }}
  ensure note.exists
  return note
}}
main() {{
  agent: boss
  let who = strict
  let same = who == strict("low")
  let other = who != strict("high")
  let named = is_strict(who)
  let listed = [strict, boss].contains(strict)
  task choose -> pick: Agent {{ goal: "Pick" ensure pick.exists }}
  emit picked(pick)
  ensure same && other && named && listed
  return "{{who}} {{pick}} {{same}} {{other}} {{named}} {{listed}}"
}}
test "by name" {{
  run main()
  task choose returns "strict"
  expect done
  expect result == "strict strict true true true true"
  expect begun heard
}}
test "with what it takes" {{
  run main()
  task choose returns {{ agent: "boss", given: {{ helper: "strict", level: 2 }} }}
  expect done
  expect result == "strict boss true true true true"
}}"#
    ));
    // An agent given an agent hands a task up to it.
    let p = accepted(&format!(
        r#"{STAFF}
agent strict(effort: Text = "low") {{
  provider: http url: "http://agent.invalid" system: "Strict {{effort}}."
  on fail {{ retry 1 notify lead "strict {{effort}} could not" abort }}
}}
agent boss(helper: Agent) {{
  provider: http url: "http://agent.invalid" system: "Boss, helped by {{helper}}."
  on fail {{ escalate to helper notify owner "boss and {{helper}} could not" abort }}
}}
main() {{
  agent: boss(strict("high"))
  task judge_it -> verdict: Text {{ goal: "Good?" ensure verdict == "yes" }}
  ensure verdict.exists
  return verdict
}}"#
    ));
    let mut host = cast(&[("boss", json!("no")), ("strict", json!("yes"))]);
    let out = run(&p, &mut host, &scratch("helper.jsonl"), json!({}));
    assert!(matches!(&out, Outcome::Done(v) if v == "yes"), "{out:?}");
    assert_eq!(host.agents(), ["boss", "strict"]);
    assert_eq!(host.systems(), ["Boss, helped by strict.", "Strict high."]);
    // When that one fails too, it is its own words that are heard.
    let mut host = cast(&[("boss", json!("no")), ("strict", json!("no"))]);
    let journal = scratch("helper2.jsonl");
    let out = run(&p, &mut host, &journal, json!({}));
    assert!(matches!(&out, Outcome::Failed(_)), "{out:?}");
    assert_eq!(host.agents(), ["boss", "strict", "strict"]);
    assert!(
        told(&journal).contains(&("lead".into(), "strict high could not".into())),
        "{:?}",
        told(&journal)
    );
    // What an agent is given is an agent where it takes one.
    refused(
        &format!(
            "{STAFF}\nagent boss(helper: Agent = \"plain\") {{ provider: http url: \"http://agent.invalid\" }}\nmain() {{ return \"x\" }}"
        ),
        "is a Text, where an Agent is expected",
    );
    refused(
        &format!(
            "{STAFF}\nagent boss(helper: Text) {{ provider: http url: \"http://agent.invalid\" on fail {{ escalate to helper notify owner \"x\" abort }} }}\nmain() {{ return \"x\" }}"
        ),
        "`helper` is a Text: where an agent works",
    );
}

// ------------------------------------------ the names a hook's words read

#[test]
fn a_message_that_reads_a_name_nothing_bears_is_refused() {
    let src = |hooks: &str, task: &str| {
        format!(
            r#"{STAFF}
use context {{ quota }}
main(company: Text = "Nord") {{
  agent: plain
  {hooks}
  task find -> lead: Text {{ goal: "g" ensure lead.exists }}
  task write -> note: Text {{ goal: "g" ensure note.exists {task} }}
  ensure note.exists
  return note
}}"#
        )
    };
    let quiet = r#"on fail { notify owner "x" abort }"#;
    // An input, the context, and what a step produces, even further down:
    // a hook is played at every step, and what is not there yet shows `{?}`.
    accepted(&src(
        r#"on fail { retry 1 notify owner "No note for {company}, {lead}, {note}, quota {quota.week}" abort }
  after workflow { notify owner "Done: {note}" }
  on error { notify lead "Failed for {company} on {today}" }"#,
        "",
    ));
    refused(
        &src(r#"on fail { notify owner "No note for {compny}" abort }"#, ""),
        "`notify owner`: its message reads `compny`, and nothing by that name exists here (did you mean `company`?)",
    );
    refused(
        &src(
            r#"on fail { ask owner "What now, {nobody}?" { retry | abort } }"#,
            "",
        ),
        "`ask owner`: its message reads `nobody`",
    );
    for hook in [
        r#"after workflow { notify owner "Done: {result_}" }"#,
        r#"before task { notify owner "Next for {who}" }"#,
        r#"on error { notify owner "Failed: {reason}" }"#,
        r#"on finalize { notify owner "Over: {status}" }"#,
        r#"on event task.done { notify owner "One more: {count}" }"#,
    ] {
        refused(
            &src(&format!("{quiet}\n  {hook}"), ""),
            "and nothing by that name exists here",
        );
    }
    // A task's own policy reads what the task can read: what came before.
    accepted(&src(
        quiet,
        r#"on fail { notify owner "No note for {lead} at {company}" abort }"#,
    ));
    refused(
        &src(quiet, r#"on fail { notify owner "No note: {note}" abort }"#),
        "the `on fail` of task `write` reads what the task can read",
    );
    // An agent's reads what the agent is given.
    let agent = |message: &str| {
        format!(
            r#"
agent w(company: Text) {{
  provider: http
  url: "http://a.invalid"
  on fail {{ notify owner "{message}" abort }}
}}
use roles {{ owner }}
main(topic: Text = "x") {{
  agent: w("Nord")
  task t -> out: Text {{ goal: "g" ensure out.exists }}
  ensure out.exists
  return out
}}"#
        )
    };
    accepted(&agent("Nothing for {company} on {today}"));
    refused(
        &agent("Nothing about {topic}"),
        "an agent's `on fail` reads what the agent is given (`w(company: Text)`)",
    );
}

// ------------------------------------------------------ over several files

#[test]
fn it_all_holds_in_a_program_of_modules() {
    let dir = std::env::temp_dir().join(format!("leash-given-mod-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("staff")).unwrap();
    std::fs::create_dir_all(dir.join("flows")).unwrap();
    std::fs::write(
        dir.join("staff/team.leash"),
        r#"
public agent writer(company: Text) {
  provider: http
  url: "http://agent.invalid"
  on fail { retry 1  escalate to editor(company)  notify owner "No text for {company}"  abort }
}

public agent editor(company: Text, effort: Text = "medium") {
  provider: http
  url: "http://agent.invalid"
  on fail { notify owner "The editor could not either, for {company}"  abort }
}
"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("flows/check.leash"),
        r#"
public workflow review(text: Text, checker: Agent) -> Text {
  agent: checker
  on fail { notify owner "No verdict"  abort }
  verdict: Text = task check { goal: "Good? {text}" ensure verdict.exists }
  ensure verdict.exists
  return verdict
}
"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("main.leash"),
        r#"
use roles { owner }

main(company: Text = "Nord") {
  agent: staff::team::writer(company: company)
  on fail { notify owner "Stopped for {company}"  abort }
  note: Text = task write { goal: "Write" ensure note == "right" }
  run flows::check::review(checker: staff::team::editor(company, effort: "high"), text: note) -> verdict
  ensure verdict.exists
  return "{note} / {verdict}"
}

test "written, handed up, checked" {
  run main() as owner
  task write returns "wrong" then returns "wrong" then returns "right"
  task check returns "yes"
  expect done
  expect result == "right / yes"
}
"#,
    )
    .unwrap();
    let program =
        Program::load(&dir.to_string_lossy()).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    for r in program.test() {
        assert!(r.failures.is_empty(), "{}", r.failures.join("\n"));
    }
    let mut host = cast(&[
        ("staff::team::writer", json!("wrong")),
        ("staff::team::editor", json!("right")),
    ]);
    let out = run(&program, &mut host, &scratch("modules.jsonl"), json!({}));
    assert!(
        matches!(&out, Outcome::Done(v) if v == "right / right"),
        "{out:?}"
    );
    assert_eq!(
        host.agents(),
        [
            "staff::team::writer",
            "staff::team::writer",
            "staff::team::editor",
            "staff::team::editor"
        ]
    );
    let _ = std::fs::remove_dir_all(&dir);
}
