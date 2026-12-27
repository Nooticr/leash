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
    played(&accepted(src), workflow, inputs)
}

fn played(p: &Program, workflow: Option<&str>, inputs: Value) -> Result<Value, String> {
    let r = Engine::live(p)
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
    // (Read here: what is held is how a run goes down, not the reader.)
    let p = accepted(RECURSION);
    let on = |stack: usize| {
        let thread = std::thread::Builder::new().stack_size(stack);
        std::thread::scope(|s| {
            let run = || played(&p, None, json!({"deep": 50000}));
            thread.spawn_scoped(s, run).unwrap().join().unwrap()
        })
    };
    assert_eq!(on(256 * 1024), on(64 * 1024 * 1024));
}

// --------------------------------------------------- walking long values

/// Walks that hand what is left of a value to the next call, over forty
/// thousand items: each call costs what it does, not the length of what it is
/// handed. Were it the length, one of these would take minutes.
#[test]
fn a_walk_down_a_long_list_costs_its_length_once() {
    const LONG: i64 = 40_000;
    let sum = LONG * (LONG + 1) / 2;
    let head = r#"
type Step { left: List<Int>, sum: Int }
type Row { n: Int, tags: List<Text> }
enum Cells { Nil, Cell(head: Int, tail: Cells) }
fn upto(n: Int, out: List<Int>) -> List<Int> = if n == 0 { out } else { upto(n - 1, [n] + out) }
"#;
    let began = std::time::Instant::now();
    for (what, fns, value, expected) in [
        (
            "skip",
            "fn go(xs: List<Int>, t: Int) -> Int = if xs.is_empty { t } else { go(xs.skip(1), t + xs.at(1)) }",
            "go(upto(n, []), 0)",
            sum,
        ),
        (
            "not in tail position",
            "fn go(xs: List<Int>) -> Int = if xs.is_empty { 0 } else { xs.at(1) + go(xs.skip(1)) }",
            "go(upto(n, []))",
            sum,
        ),
        (
            "an index",
            "fn go(xs: List<Int>, i: Int, t: Int) -> Int = if i > xs.len { t } else { go(xs, i + 1, t + xs.at(i)) }",
            "go(upto(n, []), 1, 0)",
            sum,
        ),
        (
            "a list made one item at a time",
            "fn go(xs: List<Int>, out: List<Int>) -> List<Int> = if xs.is_empty { out } else { go(xs.skip(1), out + [xs.at(1) * 2]) }",
            "go(upto(n, []), []).sum",
            sum * 2,
        ),
        (
            "a queue",
            "fn go(q: List<Int>, left: Int) -> Int = if left == 0 { q.sum } else { go(q.skip(1) + [q.at(1)], left - 1) }",
            "go(upto(n, []), n)",
            sum,
        ),
        (
            "records",
            "fn go(xs: List<Row>, t: Int) -> Int = if xs.is_empty { t } else { go(xs.skip(1), t + xs.at(1).n) }",
            r#"go(upto(n, []).map(i => Row { n: i, tags: ["a"] }), 0)"#,
            sum,
        ),
        (
            "a record that holds the list",
            "fn go(s: Step) -> Int = if s.left.is_empty { s.sum } else { go(Step { left: s.left.skip(1), sum: s.sum + s.left.at(1) }) }",
            "go(Step { left: upto(n, []), sum: 0 })",
            sum,
        ),
        (
            "a chain",
            "fn made(n: Int, c: Cells) -> Cells = if n == 0 { c } else { made(n - 1, Cell(n, c)) }\nfn go(c: Cells, t: Int) -> Int = match c { Nil => t, Cell(h, rest) => go(rest, t + h) }",
            "go(made(n, Nil), 0)",
            sum,
        ),
        (
            "a list read at each item of another",
            "fn go(xs: List<Int>, ys: List<Int>) -> Int = xs.sum_by(x => ys.at(x))",
            "go(upto(n, []), upto(n, []))",
            sum,
        ),
    ] {
        let src = format!("{head}{fns}\nmain(n: Int) -> Int {{ return {value} }}\n");
        assert_eq!(run(&src, json!({"n": LONG})).unwrap(), json!(expected), "{what}");
    }
    let took = began.elapsed();
    assert!(took.as_secs() < 90, "it took {took:?}");
}

/// What a name holds is what it held, whoever it was handed to: a list that
/// was cut, added to or put in a record is not changed for the others.
#[test]
fn a_value_that_was_handed_on_is_not_changed() {
    let src = r#"
type Box { xs: List<Int>, by: Map<Text, Int> }
fn more(b: Box) -> Box = Box { xs: b.xs.skip(1) + [99], by: b.by.with("z", b.xs.len) }
main(n: Int) -> List<List<Int>> {
  let a = range(1, n)
  let b = Box { xs: a, by: [("a", 1)].to_map }
  let c = more(more(b))
  return [a, b.xs, c.xs, a.take(2) + c.xs.skip(n - 1), b.by.values, c.by.values]
}
"#;
    assert_eq!(
        run(src, json!({"n": 4})).unwrap(),
        json!([
            [1, 2, 3, 4],
            [1, 2, 3, 4],
            [3, 4, 99, 99],
            [1, 2, 99],
            [1],
            [1, 4]
        ])
    );
}

/// A chain is as deep as an evaluation makes it; what leaves it goes to the
/// journal and to the rest of the engine, which hold it to a depth. A run
/// that goes past it fails and says why: the process does not end.
#[test]
fn a_value_too_deep_to_leave_an_expression_fails_the_run() {
    let fns = r#"
enum Cells { Nil, Cell(head: Int, tail: Cells) }
fn made(n: Int, c: Cells) -> Cells = if n == 0 { c } else { made(n - 1, Cell(n, c)) }
fn length(c: Cells, t: Int) -> Int = match c { Nil => t, Cell(h, rest) => length(rest, t + 1) }
"#;
    let inside = format!("{fns}main(n: Int) -> Int {{ return length(made(n, Nil), 0) }}\n");
    let outside =
        format!("{fns}main(n: Int) -> Int {{\n  let c = made(n, Nil)\n  return length(c, 0)\n}}\n");
    assert_eq!(run(&inside, json!({"n": 100_000})).unwrap(), json!(100_000));
    assert_eq!(run(&outside, json!({"n": 400})).unwrap(), json!(400));
    let why = run(&outside, json!({"n": 100_000})).unwrap_err();
    assert!(
        why.contains("more than 2000 others inside one another"),
        "{why}"
    );
}

// ------------------------------------------------- methods inside methods

/// An `fn` that calls itself where a method asks something of each item, is
/// given a value or is asked, goes as deep as any other call: on a stack
/// that would hold a few of the engine's own.
#[test]
fn a_call_in_a_methods_argument_goes_as_deep_as_any_other() {
    let src = r#"
enum Tree { Leaf(n: Int), Fork(kids: List<Tree>) }
fn grow(d: Int) -> Tree = if d == 0 { Leaf(1) } else { Fork(range(1, 3).map(k => grow(d - 1))) }
fn total(t: Tree) -> Int = match t { Leaf(n) => n, Fork(kids) => kids.sum_by(k => total(k)) }
fn each(n: Int) -> Int = if n == 0 { 0 } else { [n].map(x => each(x - 1)).at(1) + 1 }
fn given(n: Int) -> Int = if n == 0 { 1 } else { [1, 1].at(given(n - 1)) }
fn asked(n: Int) -> List<Int> = if n == 0 { [0] } else { asked(n - 1).map(x => x + 1) }
main(n: Int) -> List<Int> {
  return [total(grow(7)), each(n), given(n), asked(n).at(1)]
}
"#;
    let out = std::thread::Builder::new()
        .stack_size(512 * 1024)
        .spawn(move || run(src, json!({"n": 20_000})))
        .unwrap()
        .join()
        .unwrap();
    assert_eq!(out.unwrap(), json!([2187, 20_000, 1, 20_000]));

    let why = run(
        "policy { limit depth 50 }\nfn f(n: Int) -> Int = [n].sum_by(x => f(x + 1))\nmain() -> Int { return f(1) }",
        json!({}),
    )
    .unwrap_err();
    assert!(why.contains("`f` went 50 calls deep"), "{why}");
    let why = run(
        "fn f(n: Int = f()) -> Int = n\nmain() -> Int { return f() }",
        json!({}),
    )
    .unwrap_err();
    assert!(why.contains("a default that asks for itself"), "{why}");
}

/// Chains and lambdas in lambdas over many items cost what they compute.
/// With a thread for each item, this would start some two hundred thousand.
#[test]
fn a_chain_of_methods_starts_no_thread_for_each_item() {
    let src = r#"
type Lead { name: Text, score: Int, tags: List<Text> }
main(n: Int) -> List<Int> {
  let leads = range(1, n).map(i => Lead { name: "lead {i}", score: i % 20, tags: ["hot", "new"] })
  let best = leads.filter(l => l.score > 10).sort_by(l => l.name).skip(10).take(100).map(l => l.score)
  let deep = range(1, n).sum_by(x => [1, 2].sum_by(y => [3, 4].map(z => [z, x].filter(w => w == z).len).at(y)))
  return [best.len, deep]
}
"#;
    let began = std::time::Instant::now();
    for _ in 0..3 {
        // One item in `[z, x]` is `z`, and two where `x` is too: 3 and 4.
        assert_eq!(
            run(src, json!({"n": 10_000})).unwrap(),
            json!([100, 20_002])
        );
    }
    let took = began.elapsed();
    assert!(took.as_secs() < 30, "it took {took:?}");
}

/// What each method makes of what the items gave, where it stops, and what
/// it says when they gave something else.
#[test]
fn a_method_asks_each_item_in_order_and_stops_where_it_is_settled() {
    let src = r#"
main() -> Text {
  let xs = [3, 1, 4, 1, 5]
  let m = [("a", 1), ("b", 2)].to_map
  return [
    xs.map(x => x * 2).to_json
    xs.take_while(x => x != 4).to_json
    xs.skip_while(x => x != 4).to_json
    xs.skip_while(x => x > 0).to_json
    xs.partition(x => x > 2).0.to_json
    xs.group_by(x => x % 2 == 0).map(g => g.1.len).to_json
    xs.unique_by(x => x % 3).to_json
    xs.flat_map(x => range(1, x)).len.to_json
    xs.sort_by(x => 0 - x).to_json
    m.filter((k, v) => v > 1).keys.to_json
    m.map_values(v => v + 1).values.to_json
    "{xs.position(x => x == 1).or(0)} {xs.find(x => x > 3).or(0)} {xs.count(x => x == 1)}"
    "{[1, 0].any(x => 1 / x == 1)} {[0, 1, 0].all(x => x == 0)}"
  ].map(t => t.replace(" ", "").replace("\n", "")).join(" ")
}
"#;
    assert_eq!(
        run(src, json!({})).unwrap(),
        json!("[6,2,8,2,10] [3,1] [4,1,5] [] [3,4,5] [4,1] [3,1,5] 14 [5,4,3,1,1] [\"b\"] [2,3] 242 truefalse")
    );
    let why = run(
        "main() -> Bool { return [0, 1].any(x => 1 / x == 1) }",
        json!({}),
    )
    .unwrap_err();
    assert!(why.contains("divided by zero"), "{why}");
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
