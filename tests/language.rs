//! The edge cases of the language, each one pinned. The first half is what
//! the compiler must refuse; the second is what a run must do, written as
//! Aether `test` blocks and played on the real runtime; the last part cuts
//! and tampers with journals, which only Rust can do.

use aether::host::{open_spec, Call, Host, ToolCall, ToolSpec, Turn, TurnRequest};
use aether::{Engine, Outcome, Program, Value};
use serde_json::json;

const HEAD: &str = r#"
agent a { provider: http url: "http://agent.invalid" }
tools web { use: [fetch] }
handlers app { use: [on_end, on_err] }
use roles { owner, member }
"#;

/// A program around one workflow body, with the usual declarations.
fn program(body: &str) -> String {
    format!("{HEAD}\nworkflow main(n: Int = 1) -> Text {{\n  agent: a\n  on fail {{ retry 1 then ask owner \"help\" {{ retry | provide | abort }} }}\n{body}\n}}\n")
}

const TASK: &str = r#"  task t -> out: Text { goal: "g" tools: [] ensure out.len > 0 }
  ensure out.exists
  return out"#;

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

// ---------------------------------------------------------------- compiler

#[test]
fn the_base_program_is_accepted() {
    accepted(&program(TASK));
}

#[test]
fn what_the_compiler_refuses() {
    let cases: &[(&str, &str)] = &[
        (
            r#"  task t -> out: Text { goal: "g" tools: [] }
  ensure out.exists
  return out"#,
            "has no `ensure`",
        ),
        (
            r#"  task t -> out: Text { goal: "g" tools: [] ensure judge "ok" }
  ensure out.exists
  return out"#,
            "rests on `judge` alone",
        ),
        (
            r#"  task t -> out: Text { goal: "g" tools: [] ensure out.len > 0 }
  return out"#,
            "workflow `main` has no `ensure`",
        ),
        (
            r#"  task t -> out: Text { goal: "g" tools: [nope] ensure out.len > 0 }
  ensure out.exists
  return out"#,
            "tool `nope` is not declared",
        ),
        (
            r#"  task t -> out: Text { goal: "{later}" tools: [] ensure out.len > 0 }
  task u -> later: Text { goal: "g" tools: [] ensure later.len > 0 }
  ensure out.exists
  return out"#,
            "`later` is read before anything produces it",
        ),
        (
            r#"  task t -> out: Text { goal: "g" tools: [] ensure out.size(1) }
  ensure out.exists
  return out"#,
            "`.size(...)` does not exist",
        ),
        (
            r#"  task t -> out: Text { goal: "g" tools: [] ensure out.all(1) }
  ensure out.exists
  return out"#,
            "`.all` takes a condition",
        ),
        (
            r#"  task t -> out: Text { goal: "g" tools: [] ensure out.len > 0 }
  task t -> two: Text { goal: "g" tools: [] ensure two.len > 0 }
  ensure out.exists
  return out"#,
            "two steps named `t`",
        ),
        (
            r#"  task t -> out: Text { goal: "g" tools: [] ensure out.len > 0 }
  ensure out.exists
  return out
  task late -> x: Text { goal: "g" tools: [] ensure x.len > 0 }"#,
            "would never be played",
        ),
        (
            r#"  on event task.finished { log x }
  task t -> out: Text { goal: "g" tools: [] ensure out.len > 0 }
  ensure out.exists
  return out"#,
            "`task.finished` is not an event",
        ),
        (
            r#"  gate tool_call mail.* { require n < 3 }
  task t -> out: Text { goal: "g" tools: [] ensure out.len > 0 }
  ensure out.exists
  return out"#,
            "matches no declared tool",
        ),
        (
            r#"  task t -> out: Text { goal: "g" by: ghost tools: [] ensure out.len > 0 }
  ensure out.exists
  return out"#,
            "agent `ghost` is not declared",
        ),
        (
            r#"  task t -> out: Text { goal: "g" tools: [] ensure out.len > 0 on fail { retry 3 } }
  ensure out.exists
  return out"#,
            "must `notify` or `ask` someone",
        ),
        (
            r#"  task t -> out: Text { goal: "g" tools: [] autonomy: ask ensure out.len > 0 }
  ensure out.exists
  return out"#,
            "says whom",
        ),
        (
            r#"  on finalize { call missing }
  task t -> out: Text { goal: "g" tools: [] ensure out.len > 0 }
  ensure out.exists
  return out"#,
            "handler is not declared",
        ),
        (
            r#"  xs = for i in [1, 2] { task t -> out: Text { goal: "g" tools: [] ensure out.len > 0 } }
  ensure xs.len == 2
  return "x""#,
            "never yields",
        ),
        (
            r#"  task t -> out: Text { goal: "g" tools: [] ensure out.len > 0 }
  yield out
  ensure out.exists
  return out"#,
            "`yield` outside a `for`",
        ),
        (
            r#"  run main(1) -> again
  ensure again.exists
  return again"#,
            "runs itself",
        ),
        (
            r#"  task t -> out: Missing { goal: "g" tools: [] ensure out.exists }
  ensure out.exists
  return "x""#,
            "type `Missing` is not declared",
        ),
    ];
    for (body, why) in cases {
        refused(&program(body), why);
    }
}

#[test]
fn declarations_the_compiler_refuses() {
    let base = program(TASK);
    refused(
        &format!("type A {{ next: List<B> }}\ntype B {{ back: A }}\n{base}"),
        "contains itself",
    );
    refused(
        &format!("type A {{ x: Text, x: Int }}\n{base}"),
        "two fields named `x`",
    );
    refused(
        &format!("agent b {{ provider: carrier_pigeon model: \"m\" }}\n{base}"),
        "unknown provider",
    );
    refused(
        &format!("agent b {{ provider: anthropic }}\n{base}"),
        "needs a `model`",
    );
    refused(
        &format!("agent b {{ provider: http }}\n{base}"),
        "needs a `url`",
    );
    refused(
        &format!("agent b {{ provider: anthropic model: \"m\" thinking: enormous }}\n{base}"),
        "thinking is",
    );
    refused(
        &format!("tools t2 {{ use: [submit] }}\n{base}"),
        "`submit` is the name",
    );
    refused(
        &format!("tools t2 {{ use: [fetch] }}\n{base}"),
        "declared twice",
    );
    refused(
        &base.replace("n: Int = 1", "n: Int = other"),
        "`other` is read before",
    );
    refused(
        &base.replace(
            "  on fail { retry 1 then ask owner \"help\" { retry | provide | abort } }\n",
            "",
        ),
        "nobody would hear",
    );
    refused(
        &format!("{base}\ntest \"t\" {{ run main(m: 1) as owner expect done }}"),
        "has no input `m`",
    );
    refused(
        &format!("{base}\ntest \"t\" {{ run main() as owner task tt returns \"x\" expect done }}"),
        "no task `tt`",
    );
    refused(
        &format!("{base}\ntest \"t\" {{ run main() as owner task t returns \"x\" }}"),
        "expects nothing",
    );
    refused(
        &format!("{base}\ntest \"t\" {{ run main() as owner expect event tool.denyed }}"),
        "is not an event",
    );
    refused(
        &format!("{base}\ntest \"t\" {{ run main() as owner expect resultat == 1 }}"),
        "`resultat` is read before",
    );
    refused(
        "workflow w() -> Text { ensure 1.5 > 1 return \"x\" }",
        "decimal numbers",
    );
    refused("workflow w() -> Text { return \"x", "unterminated string");
    refused("workflow w() -> Text { task", "expected a name");
}

#[test]
fn names_in_any_alphabet_and_literal_braces() {
    let src = r#"
agent rédacteur { provider: http url: "http://x" }
use roles { propriétaire }
type Société { nom: Text }
workflow écrire(société: Société) -> Text {
  agent: rédacteur
  on fail { retry 0 then notify propriétaire "échec" then abort }
  task rédaction -> note: Text {
    goal: "Écris pour {société.nom} au format \{\"note\": \"...\"\}"
    tools: []
    ensure note.contains("{société.nom}")
  }
  ensure note.exists
  return note
}
test "accents" {
  run écrire(société: Société { nom: "Brûlerie d'Été" }) as propriétaire
  task rédaction returns "Bonjour {société.nom}"
  expect done
  expect result == "Bonjour Brûlerie d'Été"
}
"#;
    plays(src);
    let p = accepted(src);
    let aether::ast::Step::Task(t) = &p.file.workflows[0].body.steps[0] else {
        panic!()
    };
    let lit = t
        .goal
        .iter()
        .filter_map(|x| {
            if let aether::ast::Part::Lit(s) = x {
                Some(s.as_str())
            } else {
                None
            }
        })
        .next_back()
        .unwrap();
    assert_eq!(lit, " au format {\"note\": \"...\"}");
}

// ------------------------------------------------------------------ runs

#[test]
fn loops_nested_loops_and_empty_lists() {
    plays(
        &(program(
            r#"
  pairs = for i in [1, 2] {
    inner = for j in [10, 20, 30] {
      task cell -> c: Int { goal: "{i} {j}" tools: [] ensure c == i + j }
      yield c
    }
    yield inner
  }
  none = for k in [] {
    task never -> x: Text { goal: "g" tools: [] ensure x.exists }
    yield x
  }
  ensure pairs.len == 2
  ensure none.len == 0
  ensure pairs.all(p => p.len == 3)
  return "ok""#,
        )
        .to_string()
            + r#"
test "nested loops play every cell, in order" {
  run main() as owner
  task cell returns i + j
  expect done
  expect event loop.expanded
}
"#),
    );
}

#[test]
fn a_workflow_run_inside_a_loop_keeps_its_scope_to_itself() {
    plays(
        &(program(
            r#"
  seen = for name in ["a", "b"] {
    run shout(name) -> loud
    yield loud
  }
  ensure seen.len == 2
  return "done""#,
        ) + r#"
workflow shout(word: Text) -> Text {
  agent: a
  on fail { retry 0 then notify owner "x" then abort }
  task up -> big: Text { goal: "{word}" tools: [] ensure big.ends_with("!") }
  ensure big.exists
  return big
}
test "run in a loop" {
  run main() as owner
  task up returns word + "!"
  expect done
}
"#),
    );
    // The callee cannot read its caller's values.
    refused(
        &(program(
            r#"
  task t -> secret: Text { goal: "g" tools: [] ensure secret.exists }
  run peek() -> got
  ensure got.exists
  return got"#,
        ) + r#"
workflow peek() -> Text {
  agent: a
  on fail { retry 0 then notify owner "x" then abort }
  task look -> v: Text { goal: "{secret}" tools: [] ensure v.exists }
  ensure v.exists
  return v
}"#),
        "`secret` is read before",
    );
}

#[test]
fn humans_in_the_flow() {
    plays(
        &(program(
            r#"
  access { decide: [owner] }
  notes = for who in ["x", "y"] parallel 2 {
    task write -> note: Text {
      goal: "{who}" tools: [] autonomy: ask
      ensure note.contains(who)
    }
    yield note
  }
  ask owner -> names: List<Text> { label: "Qui ?" }
  ensure notes.len == 2
  ensure names.len == 1
  return "ok""#,
        ) + r#"
test "two approvals wait side by side, then a typed answer" {
  run main() as owner
  task write returns "pour {who}"
  answer write with approve
  answer write with approve
  answer names with provide 12
  answer names with provide ["Camille"]
  expect done
  expect event output.rejected in names
}
test "an approval refused stops the run and someone hears" {
  run main() as owner
  task write returns "pour {who}"
  answer write with reject
  answer write with approve
  expect failed
}
test "nobody answers: the run waits, it does not end" {
  run main() as owner
  task write returns "pour {who}"
  expect waiting
}
"#),
    );
}

#[test]
fn retries_budgets_and_agents_that_never_hand_in() {
    plays(
        &(HEAD.to_string()
            + r#"
agent slow { provider: http url: "http://x" max_turns: 2 }
workflow main() -> Text {
  agent: a
  budget { credits: 3 }
  on fail { retry 0 then ask owner "help" { retry | abort } }
  on error    { call on_err }
  on finalize { call on_end }
  task t -> out: Text { goal: "g" tools: [] ensure out == "good" }
  ensure out.exists
  return out
}
workflow mute() -> Text {
  agent: slow
  on fail { retry 1 then notify owner "muet" then abort }
  task quiet -> out: Text { goal: "g" tools: [] ensure out.exists }
  ensure out.exists
  return out
}
workflow strict() -> Text {
  agent: a
  on fail { retry 0 then notify owner "x" then abort }
  task t2 -> out: Text { goal: "g" tools: [] ensure out.exists ensure judge "is polite" }
  ensure out.len > 100
  return out
}
test "retry 0 asks at the first failure, a granted retry runs once more" {
  run main() as owner
  task t returns "bad" then returns "good"
  answer t with retry
  expect done
  expect called on_end
}
test "the budget stops the run and the application hears" {
  run main() as owner
  task t returns "bad"
  answer t with retry
  answer t with retry
  answer t with retry
  expect failed
  expect event budget.exceeded
  expect called on_err
  expect called on_end
}
test "hooks of the end do not fire while a human is awaited" {
  run main() as owner
  task t returns "bad"
  expect waiting
  expect event ask.waiting in t
}
test "an agent that never hands in fails its attempts" {
  run mute() as owner
  task quiet
  expect failed
  expect event task.attempt_failed in quiet
  expect event notify.sent
}
test "a judge that says no fails the task" {
  run strict() as owner
  task t2 returns "hello"
  judge t2 returns false
  expect failed
}
test "a workflow's own ensure failing is told to someone" {
  run strict() as owner
  task t2 returns "hello"
  judge t2 returns true
  expect failed
  expect event ensure.failed
  expect event notify.sent
}
"#),
    );
}

// --------------------------------------------------------------- journals

/// Hands in a fixed value for every task, after one tool call if it has one.
struct Fixed(Value, usize);

impl Host for Fixed {
    fn turn(&mut self, req: &TurnRequest) -> Result<Turn, String> {
        self.1 += 1;
        let out = req
            .tools
            .iter()
            .find(|t| t.name == "submit")
            .unwrap()
            .schema["required"][0]
            .as_str()
            .unwrap()
            .to_string();
        Ok(Turn {
            calls: vec![ToolCall {
                id: "s".into(),
                name: "submit".into(),
                args: json!({out: self.0.clone()}),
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
    fn judge(&mut self, _: &aether::ast::AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        Some(true)
    }
    fn handler(&mut self, _: &Call) -> Result<(), String> {
        Ok(())
    }
}

fn scratch(name: &str) -> String {
    let dir = std::env::temp_dir().join(format!("aether-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name).to_string_lossy().to_string();
    let _ = std::fs::remove_file(&p);
    p
}

fn two_tasks() -> Program {
    accepted(&program(
        r#"
  task first -> a: Text { goal: "g" tools: [] ensure a.exists }
  task second -> b: Text { goal: "{a}" tools: [] ensure b.exists }
  ensure b.exists
  return b"#,
    ))
}

fn run(p: &Program, journal: &str, value: &str) -> (Outcome, usize) {
    let mut host = Fixed(json!(value), 0);
    let r = Engine::new(p, &mut host)
        .journal(journal)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap();
    (r.outcome, host.1)
}

impl Host for &mut Fixed {
    fn turn(&mut self, req: &TurnRequest) -> Result<Turn, String> {
        (**self).turn(req)
    }
    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        (**self).tool_spec(full)
    }
    fn tool(&mut self, f: &str, a: &Value) -> Result<Value, String> {
        (**self).tool(f, a)
    }
    fn judge(&mut self, a: &aether::ast::AgentDecl, t: &str, p: &str, o: &Value) -> Option<bool> {
        (**self).judge(a, t, p, o)
    }
    fn handler(&mut self, c: &Call) -> Result<(), String> {
        (**self).handler(c)
    }
}

fn kinds(journal: &str) -> Vec<String> {
    std::fs::read_to_string(journal)
        .unwrap()
        .lines()
        .map(|l| {
            serde_json::from_str::<Value>(l).unwrap()["kind"]
                .as_str()
                .unwrap()
                .to_string()
        })
        .collect()
}

#[test]
fn a_finished_run_resumed_does_nothing_more() {
    let p = two_tasks();
    let j = scratch("done.jsonl");
    let (first, turns) = run(&p, &j, "v");
    assert!(matches!(first, Outcome::Done(_)));
    assert_eq!(turns, 2);
    let before = kinds(&j).len();
    let (again, turns) = run(&p, &j, "other");
    assert!(
        matches!(again, Outcome::Done(ref v) if v == "v"),
        "a resumed run keeps what it produced"
    );
    assert_eq!(turns, 0, "no agent is called again");
    assert_eq!(kinds(&j).len(), before, "nothing is written twice");
    let a = p.audit(&j).unwrap();
    assert!(a.problems.is_empty() && a.remaining.is_empty());
    assert_eq!(a.done, a.planned);
}

#[test]
fn an_attempt_cut_by_a_dead_process_is_run_again_in_full() {
    let p = two_tasks();
    let j = scratch("cut.jsonl");
    run(&p, &j, "v");
    // Keep the journal up to the moment `second` had started and nothing more.
    let text = std::fs::read_to_string(&j).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    let cut = lines
        .iter()
        .rposition(|l| l.contains("\"kind\":\"task.started\""))
        .unwrap();
    // ...and leave half a line behind, as a process killed mid-write would.
    std::fs::write(
        &j,
        format!(
            "{}\n{{\"ts\":1,\"kind\":\"agent.tu",
            lines[..=cut].join("\n")
        ),
    )
    .unwrap();

    let (out, turns) = run(&p, &j, "v");
    assert!(matches!(out, Outcome::Done(_)));
    assert_eq!(turns, 1, "only the cut task is redone");
    let k = kinds(&j);
    assert!(k.contains(&"task.attempt_interrupted".to_string()));
    assert_eq!(
        k.iter().filter(|x| *x == "task.started").count(),
        3,
        "first, second (cut), second again"
    );
    assert_eq!(
        k.iter().filter(|x| *x == "agent.turn").count(),
        2,
        "the second life of the attempt is written"
    );
    assert_eq!(k.last().unwrap(), "run.done");
    assert!(p.audit(&j).unwrap().problems.is_empty());
}

#[test]
fn the_audit_sees_a_step_that_was_not_played() {
    let p = two_tasks();
    let j = scratch("tampered.jsonl");
    run(&p, &j, "v");
    let text = std::fs::read_to_string(&j).unwrap();
    let kept: Vec<&str> = text
        .lines()
        .filter(|l| !(l.contains("\"kind\":\"task.done\"") && l.contains("/second")))
        .collect();
    std::fs::write(&j, kept.join("\n") + "\n").unwrap();
    let a = p.audit(&j).unwrap();
    assert_eq!(a.planned, a.done + 1);
    assert!(
        a.remaining.iter().any(|r| r.contains("second")),
        "{:?}",
        a.remaining
    );
}

#[test]
fn a_run_refuses_another_plan_and_bad_inputs() {
    let p = two_tasks();
    let j = scratch("plan.jsonl");
    run(&p, &j, "v");
    let other = accepted(&program(TASK));
    let mut host = Fixed(json!("v"), 0);
    let err = Engine::new(&other, &mut host)
        .journal(&j)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap_err();
    assert!(err.contains("started on plan"), "{err}");

    for (inputs, why) in [
        (json!({"m": 1}), "has no input `m`"),
        (json!({"n": "two"}), "input `n`"),
        (json!([1]), "must be an object"),
    ] {
        let mut host = Fixed(json!("v"), 0);
        let r = Engine::new(&p, &mut host)
            .run(None, &inputs, &json!({}), "owner")
            .unwrap();
        assert!(
            matches!(r.outcome, Outcome::Failed(ref m) if m.contains(why)),
            "{:?}",
            r.outcome
        );
        assert_eq!(host.1, 0, "nothing runs on a refused launch");
    }
}
