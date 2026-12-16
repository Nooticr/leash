//! Leash computes whatever can be computed. These tests show it: a
//! Brainfuck interpreter and a counter machine written in Leash and played on
//! programs given as input, recursion a hundred thousand calls deep on a
//! thread with a small stack, an Ackermann function, loops that end on what
//! the data says, and, for each limit a run still has, that it says which one
//! it hit.

use leash::host::{open_spec, Call, Host, Stopper, ToolCall, ToolSpec, Turn, TurnRequest};
use leash::{Engine, Outcome, Program, Value};
use serde_json::json;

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
    let dir = std::env::temp_dir().join(format!("leash-turing-{}", std::process::id()));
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

fn count(journal: &str, kind: &str) -> usize {
    events(journal).iter().filter(|e| e["kind"] == kind).count()
}

/// Plays `main` of a program with no agent, with these inputs, and says how
/// it ended: its value, or why it failed.
fn run(src: &str, inputs: Value) -> Result<Value, String> {
    run_workflow(src, None, inputs)
}

fn run_workflow(src: &str, workflow: Option<&str>, inputs: Value) -> Result<Value, String> {
    let p = accepted(src);
    let r = Engine::live(&p)
        .run(workflow, &inputs, &json!({}), "owner")
        .unwrap();
    match r.outcome {
        Outcome::Done(v) => Ok(v),
        Outcome::Failed(why) => Err(why),
        other => panic!("{other:?}"),
    }
}

// ------------------------------------------------------------ the machines

/// The interpreter of the example program, which is the one the tests play.
fn universal() -> String {
    std::fs::read_to_string("examples/universal/main.leash").unwrap()
}

#[test]
fn a_brainfuck_interpreter_runs_hello_world() {
    let hello = "++++++++[>++++[>++>+++>+++>+<<<<-]>+>+>->>+[<]<-]>>.>---.+++++++..+++.>>.<-.<.+++.------.--------.>>+.>++.";
    let out = run_workflow(
        &universal(),
        Some("brainfuck"),
        json!({"program": hello, "input": ""}),
    )
    .unwrap();
    assert_eq!(out, json!("Hello World!\n"));
}

#[test]
fn a_brainfuck_program_reads_its_input_and_loops_until_the_data_says_stop() {
    // Reads a text and writes it back in reverse: it loops as long as the
    // input has letters, whatever their number, and the tape grows with it.
    let reverse = ">,[>,]<[.<]";
    for text in ["a", "leash", "a longer text, to reverse"] {
        let out = run_workflow(
            &universal(),
            Some("brainfuck"),
            json!({"program": reverse, "input": text}),
        )
        .unwrap();
        let back: String = text.chars().rev().collect();
        assert_eq!(out, json!(back));
    }
}

#[test]
fn a_brainfuck_program_that_adds_two_numbers_the_data_gives() {
    // Cell 0 and cell 1 are read; cell 1 is emptied into cell 0.
    let add = ",>,[<+>-]<.";
    // The codes of "2" and "3" are 50 and 51: their sum is 101, an "e".
    let out = run_workflow(
        &universal(),
        Some("brainfuck"),
        json!({"program": add, "input": "23"}),
    )
    .unwrap();
    assert_eq!(out, json!("e"));
}

#[test]
fn a_counter_machine_runs_the_program_it_is_given() {
    // Four counters. Program: c := a * b, with t a scratch counter that gives
    // b back. Instructions are numbered from 1; one that is not there halts.
    let multiply = json!([
        {"is": "JumpIfZero", "counter": 1, "to": 10, "next": 2},
        {"is": "JumpIfZero", "counter": 2, "to": 7, "next": 3},
        {"is": "Inc", "counter": 3, "next": 4},
        {"is": "Inc", "counter": 4, "next": 2},
        {"is": "Halt"},
        {"is": "Halt"},
        {"is": "JumpIfZero", "counter": 4, "to": 1, "next": 8},
        {"is": "Inc", "counter": 2, "next": 7},
    ]);
    for (a, b) in [(6, 7), (0, 5), (13, 11)] {
        let out = run_workflow(
            &universal(),
            Some("counter_machine"),
            json!({"code": multiply, "counters": [a, b, 0, 0]}),
        )
        .unwrap();
        assert_eq!(out["counters"], json!([0, b, a * b, 0]), "{a} * {b}");
    }
    // 6 * 7, as the example's own test says, in 229 steps.
    let out = run_workflow(
        &universal(),
        Some("counter_machine"),
        json!({"code": multiply, "counters": [6, 7, 0, 0]}),
    )
    .unwrap();
    assert_eq!(out["steps"], json!(229));
}

// ----------------------------------------------------------- the recursion

const RECURSION: &str = r#"
fn down(n: Int) -> Int = if n <= 0 { 0 } else { 1 + down(n - 1) }
fn count(n: Int, acc: Int) -> Int = if n == 0 { acc } else { count(n - 1, acc + 1) }
fn ack(m: Int, n: Int) -> Int =
  if m == 0 { n + 1 }
  else if n == 0 { ack(m - 1, 1) }
  else { ack(m - 1, ack(m, n - 1)) }
fn even(n: Int) -> Bool = if n == 0 { true } else { odd(n - 1) }
fn odd(n: Int) -> Bool = if n == 0 { false } else { even(n - 1) }
fn sum(xs: List<Int>) -> Int = if xs.is_empty { 0 } else { xs.at(1) + sum(xs.skip(1)) }
fn build(n: Int) -> List<Int> = if n == 0 { [] } else { build(n - 1) + [n] }

workflow main(deep: Int = 100000, m: Int = 2, n: Int = 100) -> Text {
  let a = down(deep)
  let b = count(deep * 10, 0)
  let c = ack(m, n)
  let d = even(deep * 2 + 1)
  let e = sum(build(300))
  return "{a} {b} {c} {d} {e}"
}
"#;

#[test]
fn recursion_a_hundred_thousand_deep_does_not_use_the_engines_stack() {
    // On a thread of 512 KB: a stack this small holds a few hundred of the
    // engine's own frames, never a hundred thousand.
    let handle = std::thread::Builder::new()
        .stack_size(512 * 1024)
        .spawn(|| run(RECURSION, json!({})))
        .unwrap();
    let out = handle.join().unwrap().unwrap();
    // down(100000), count(1000000), ack(2, 100) = 2 * 100 + 3, the parity of
    // 200001, and 1 + 2 + … + 300.
    assert_eq!(out, json!("100000 1000000 203 false 45150"));
}

#[test]
fn ackermann_is_played_to_the_end() {
    let out = run(RECURSION, json!({"deep": 10, "m": 3, "n": 5})).unwrap();
    // ack(3, 5) = 2^(5 + 3) - 3 = 253, in forty thousand calls.
    assert_eq!(out, json!("10 100 253 false 45150"));
}

#[test]
fn the_same_depth_gives_the_same_answer_on_any_stack() {
    let tiny = std::thread::Builder::new()
        .stack_size(256 * 1024)
        .spawn(|| run(RECURSION, json!({"deep": 50000})))
        .unwrap()
        .join()
        .unwrap();
    let big = std::thread::Builder::new()
        .stack_size(64 * 1024 * 1024)
        .spawn(|| run(RECURSION, json!({"deep": 50000})))
        .unwrap()
        .join()
        .unwrap();
    assert_eq!(tiny, big);
}

// -------------------------------------------------------------- the limits

#[test]
fn a_call_that_never_gives_a_value_stops_at_the_depth_the_program_allows() {
    let src = r#"
policy { limit depth 5000 }
fn forever(n: Int) -> Int = 1 + forever(n + 1)
workflow main() -> Int { return forever(0) }
"#;
    let why = run(src, json!({})).unwrap_err();
    assert!(why.contains("`forever` went 5000 calls deep"), "{why}");
    assert!(why.contains("limit depth"), "{why}");
}

#[test]
fn a_tail_call_that_never_ends_stops_at_the_steps_the_program_allows() {
    let src = r#"
policy { limit steps 100000 }
fn spin(n: Int) -> Int = spin(n + 1)
workflow main() -> Int { return spin(0) }
"#;
    let why = run(src, json!({})).unwrap_err();
    assert!(why.contains("went past 100000 steps"), "{why}");
    assert!(why.contains("`spin`"), "{why}");
    assert!(why.contains("limit steps"), "{why}");
}

#[test]
fn the_default_depth_is_the_engines_and_the_same_everywhere() {
    let src = r#"
fn forever(n: Int) -> Int = 1 + forever(n + 1)
workflow main() -> Int { return forever(0) }
"#;
    let why = run(src, json!({})).unwrap_err();
    assert!(why.contains("250000 calls deep"), "{why}");
}

#[test]
fn a_program_may_lift_the_limits_it_does_not_want() {
    // 300 000 steps of a loop that ends: more than a small limit, and the
    // limit lifted lets it be.
    let src = |limit: &str| {
        format!(
            r#"
policy {{ {limit} }}
fn count(n: Int, acc: Int) -> Int = if n == 0 {{ acc }} else {{ count(n - 1, acc + 1) }}
workflow main() -> Int {{ return count(30000, 0) }}
"#
        )
    };
    assert!(run(&src("limit steps 1000"), json!({}))
        .unwrap_err()
        .contains("limit steps"));
    assert_eq!(
        run(&src("limit steps unlimited"), json!({})).unwrap(),
        json!(30000)
    );
    assert_eq!(
        run(&src("limit steps 100000000"), json!({})).unwrap(),
        json!(30000)
    );
}

#[test]
fn a_limit_of_nothing_is_refused() {
    let src = "policy { limit steps 0 }\nworkflow main() -> Int { return 1 }\n";
    let errs = Program::parse(src).err().expect("refused");
    assert!(
        errs.iter()
            .any(|e| e.contains("`limit steps` is at least 1")),
        "{errs:?}"
    );
}

// ------------------------------------------------------------ the workflow

/// Collatz: halve an even number, triple an odd one and add one; the loop
/// ends when it reaches 1, and nothing says in advance after how many rounds.
const COLLATZ: &str = r#"
fn next(n: Int) -> Int = if n % 2 == 0 { n / 2 } else { 3 * n + 1 }

workflow main(start: Int = 27) -> Text {
  last = repeat until n == 1 {
    let n = next(previous(n) ?? start)
    yield n
  }
  return "reached {last}"
}
"#;

#[test]
fn a_loop_with_no_up_to_ends_when_the_data_says_so() {
    let p = accepted(COLLATZ);
    // 27 takes 111 rounds, 97 takes 118, 871 takes 178: none is written
    // anywhere in the program.
    for (start, rounds) in [(1, 3), (6, 8), (27, 111), (97, 118), (871, 178)] {
        let j = scratch(&format!("collatz{start}.jsonl"));
        let r = Engine::live(&p)
            .journal(&j)
            .run(None, &json!({ "start": start }), &json!({}), "owner")
            .unwrap();
        assert!(matches!(r.outcome, Outcome::Done(Value::String(ref s)) if s == "reached 1"));
        assert_eq!(count(&j, "repeat.round"), rounds, "start {start}");
        let last = events(&j)
            .into_iter()
            .rev()
            .find(|e| e["kind"] == "repeat.round")
            .unwrap();
        assert_eq!(last["data"]["met"], json!(true));
        // No ceiling was written, so none is said.
        assert!(last["data"]["of"].is_null());
    }
}

#[test]
fn a_loop_played_again_from_its_journal_writes_and_answers_the_same() {
    let p = accepted(COLLATZ);
    let j = scratch("replay.jsonl");
    let first = Engine::live(&p)
        .journal(&j)
        .run(None, &json!({ "start": 97 }), &json!({}), "owner")
        .unwrap();
    let before = events(&j).len();
    let again = Engine::live(&p)
        .journal(&j)
        .run(None, &json!({ "start": 97 }), &json!({}), "owner")
        .unwrap();
    assert!(matches!(first.outcome, Outcome::Done(_)));
    assert!(matches!(again.outcome, Outcome::Done(_)));
    // Every round was on record: nothing is written a second time.
    assert_eq!(events(&j).len(), before);
    assert_eq!(count(&j, "repeat.round"), 118);
}

#[test]
fn the_policy_sets_the_rounds_of_a_loop_with_no_up_to() {
    let src = r#"
policy { limit rounds 50 }
workflow main() -> Text {
  last = repeat until n < 0 {
    let n = (previous(n) ?? 0) + 1
    yield n
  }
  return "{last}"
}
"#;
    let why = run(src, json!({})).unwrap_err();
    assert!(why.contains("went 50 rounds"), "{why}");
    assert!(why.contains("the policy's `limit rounds`"), "{why}");
}

#[test]
fn a_loop_of_ten_thousand_rounds_is_ten_thousand_records_and_no_more() {
    let src = r#"
workflow main(stop: Int = 10000) -> Int {
  last = repeat until n >= stop {
    let n = (previous(n) ?? 0) + 1
    yield n
  }
  return last
}
"#;
    let p = accepted(src);
    let j = scratch("ten-thousand.jsonl");
    let r = Engine::live(&p)
        .journal(&j)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap();
    assert!(matches!(r.outcome, Outcome::Done(ref v) if *v == json!(10000)));
    assert_eq!(count(&j, "repeat.round"), 10000);
    // A round that only computes writes its one line and nothing else.
    assert!(events(&j).len() < 10010);
}

#[test]
fn a_loop_with_up_to_still_fails_after_its_rounds() {
    let src = r#"
workflow main() -> Text {
  last = repeat up to 3 until n > 10 {
    let n = (previous(n) ?? 0) + 1
    yield n
  }
  return "{last}"
}
"#;
    let why = run(src, json!({})).unwrap_err();
    assert!(why.contains("after 3 round(s), still not"), "{why}");
}

#[test]
fn what_it_says_in_a_plan_and_in_the_checker() {
    let p = accepted(COLLATZ);
    assert!(p.plan_text(None).unwrap().contains("repeat until n == 1"));
    plays(
        r#"
workflow main() -> Int {
  last = repeat until n >= 4 {
    let n = (previous(n) ?? 0) + 1
    yield n
  }
  return last
}
test "it counts to four" {
  run main()
  expect done
  expect result == 4
}
"#,
    );
}

// ------------------------------------------------ what a loop may spend

/// An agent that always hands in "ok": a loop that waits for "done" never
/// ends by itself.
#[derive(Clone)]
struct Says;

impl Host for Says {
    fn turn(&mut self, req: &TurnRequest) -> Result<Turn, String> {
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
                args: json!({out: "ok"}),
            }],
            ..Default::default()
        })
    }
    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        open_spec(full)
    }
    fn tool(&mut self, _: &str, _: &Value) -> Result<Value, String> {
        Ok(json!("fetched"))
    }
    fn judge(&mut self, _: &leash::ast::AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        Some(true)
    }
    fn handler(&mut self, _: &Call) -> Result<(), String> {
        Ok(())
    }
}

fn asking(policy: &str, tasks: usize) -> String {
    let mut body = String::new();
    for i in 0..tasks {
        let out = if i + 1 == tasks {
            "out".to_string()
        } else {
            format!("out{i}")
        };
        body.push_str(&format!(
            "    task t{i} -> {out}: Text {{ goal: \"Say done\" tools: [] ensure {out}.len > 0 }}\n"
        ));
    }
    format!(
        r#"
agent a {{ provider: http url: "http://agent.invalid" }}
{policy}
workflow main() -> Text {{
  agent: a
  last = repeat until out == "done" {{
{}    yield out
  }}
  return last
}}
"#,
        body
    )
}

fn play_with_a_model(name: &str, src: &str) -> (Outcome, usize) {
    let p = accepted(src);
    let j = scratch(&format!("{name}.jsonl"));
    let r = Engine::new(&p, Says)
        .journal(&j)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap();
    (r.outcome, count(&j, "agent.turn"))
}

#[test]
fn a_loop_that_calls_a_model_and_never_holds_is_stopped_at_a_thousand_rounds() {
    let (outcome, turns) = play_with_a_model("thousand", &asking("", 1));
    let Outcome::Failed(why) = outcome else {
        panic!("{outcome:?}")
    };
    assert!(why.contains("went 1000 rounds"), "{why}");
    assert!(why.contains("calls a model, a tool or a person"), "{why}");
    assert!(why.contains("limit rounds"), "{why}");
    assert_eq!(turns, 1000);
}

#[test]
fn the_program_raises_what_a_loop_may_spend() {
    let (outcome, turns) = play_with_a_model("twenty", &asking("policy { limit rounds 20 }", 1));
    let Outcome::Failed(why) = outcome else {
        panic!("{outcome:?}")
    };
    assert!(why.contains("went 20 rounds"), "{why}");
    assert!(why.contains("the policy's `limit rounds`"), "{why}");
    assert_eq!(turns, 20);
}

#[test]
fn model_turns_are_held_to_a_count_where_a_loop_has_no_ceiling() {
    // Two tasks a round: the thousandth turn comes before the thousandth round.
    let (outcome, turns) =
        play_with_a_model("turns", &asking("policy { limit rounds unlimited }", 2));
    let Outcome::Failed(why) = outcome else {
        panic!("{outcome:?}")
    };
    assert!(why.contains("1000 model turns per run"), "{why}");
    assert!(why.contains("limit turns"), "{why}");
    assert_eq!(turns, 1000);
}

#[test]
fn the_policys_own_turns_replace_the_default() {
    let (outcome, turns) = play_with_a_model(
        "seven",
        &asking("policy { limit turns 7  limit rounds unlimited }", 1),
    );
    let Outcome::Failed(why) = outcome else {
        panic!("{outcome:?}")
    };
    assert!(why.contains("7 model turn(s) per run"), "{why}");
    assert_eq!(turns, 7);
}

#[test]
fn a_computation_that_goes_on_is_stopped_from_outside() {
    let src = r#"
policy { limit steps unlimited }
fn spin(n: Int) -> Int = spin(n + 1)
workflow main() -> Int { return spin(0) }
"#;
    let p = accepted(src);
    let stopper = Stopper::new();
    let from_outside = stopper.clone();
    let word = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(300));
        from_outside.stop("owner", "enough");
    });
    let r = Engine::live(&p)
        .stopper(&stopper)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap();
    word.join().unwrap();
    match r.outcome {
        Outcome::Cancelled(who) => assert_eq!(who.by, "owner"),
        other => panic!("{other:?}"),
    }
}

// ---------------------------------------------------- resumed, round by round

#[test]
fn a_loop_that_waits_on_a_person_each_round_is_resumed_where_it_stopped() {
    let src = r#"
use roles { owner }
type Go { more: Bool }
workflow main() -> Int {
  access { decide: [owner] }
  last = repeat until !go.more {
    let n = (previous(n) ?? 0) + 1
    ask owner -> go: Go { label: "Another round?"  show: n }
    yield n
  }
  return last
}
"#;
    let j = scratch("asks.jsonl");
    let mut said = vec![];
    // Each time round, a new process: it reads the journal, finds the rounds
    // behind it as they were, and waits on the question of the one it is in.
    for more in [true, true, true, false] {
        let p = accepted(src);
        let r = Engine::live(&p)
            .journal(&j)
            .run(None, &json!({}), &json!({}), "owner")
            .unwrap();
        assert!(matches!(r.outcome, Outcome::Waiting), "{:?}", r.outcome);
        let asks = leash::pending(&j).unwrap();
        assert_eq!(asks.len(), 1);
        said.push(asks[0]["data"].to_string());
        let id = asks[0]["data"]["id"].as_str().unwrap().to_string();
        leash::answer(&j, &id, "provide", Some(json!({"more": more})), "owner").unwrap();
    }
    let p = accepted(src);
    let r = Engine::live(&p)
        .journal(&j)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap();
    assert!(
        matches!(r.outcome, Outcome::Done(ref v) if *v == json!(4)),
        "{:?}",
        r.outcome
    );
    assert_eq!(count(&j, "repeat.round"), 4);
    assert_eq!(said.len(), 4);
    let audit = p.audit(&j).unwrap();
    assert!(audit.problems.is_empty(), "{:?}", audit.problems);
}
