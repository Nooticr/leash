//! Several runs in one test: one that waits as the next begins goes on
//! beside it. It hears what the later ones give, its time runs out as theirs
//! goes by, and what it does is read by the lines of the run being played.

use leash::{coverage, TestReport};

const ACCOUNT: &str = r#"use roles { owner }
type Command { account: Text, id: Text, amount: Int }
type Answer { id: Text, balance: Int }
signal command: Command
signal answered: Answer
notes ledger { total: Int = 0  shut: List<Text> = [] }

workflow account(name: Text) -> Int {
  repeat up to 5 until round == 4 {
    wait for signal command where asked.account == name timeout 1d -> asked
    if asked == none { note ledger.shut += name  break }
    note ledger.total += asked.amount
    emit answered(Answer { id: asked.id, balance: ledger.total })
  }
  return ledger.total
}

workflow client(name: Text, amount: Int) -> Int {
  let id = uuid()
  emit command(Command { account: name, id: id, amount: amount })
  wait for signal answered where got.id == id timeout 1h -> got
  ensure got != none
  return got.balance
}
"#;

fn played(src: &str) -> Vec<TestReport> {
    leash::Program::parse(src).unwrap().test()
}

fn all_pass(tests: &str) -> Vec<TestReport> {
    let all = played(&format!("{ACCOUNT}{tests}"));
    for r in &all {
        assert_eq!(r.failures, Vec::<String>::new(), "{}", r.name);
    }
    all
}

#[test]
fn two_workflows_speak_to_each_other() {
    all_pass(
        r#"
test "each client is answered, by the account it names" {
  run account(name: "ana") as owner
  run account(name: "bob") as owner
  run client(name: "ana", amount: 30) as owner
  expect result == 30
  expect emitted answered(balance: 30)
  expect event signal.received 2 times
  run client(name: "ana", amount: 12) as owner
  expect result == 42
}
"#,
    );
}

#[test]
fn the_time_of_a_run_that_waits_goes_by_with_the_others() {
    all_pass(
        r#"
test "an account nobody speaks to shuts" {
  run account(name: "ana") as owner
  run client(name: "ana", amount: 5) as owner
  expect result == 5
  expect ledger.shut == []
  later 2d
  run client(name: "bob", amount: 1) as owner
  later 2h
  expect failed
  expect ledger.shut == ["ana"]
}
"#,
    );
}

#[test]
fn a_run_begun_later_does_not_hear_what_was_said_before_it() {
    let all = played(&format!(
        "{ACCOUNT}{}",
        r#"
test "the account comes too late" {
  run client(name: "ana", amount: 5) as owner
  run account(name: "ana") as owner
  expect ledger.total == 5
}
"#
    ));
    assert_eq!(all[0].failures.len(), 1, "{:?}", all[0].failures);
    assert!(
        all[0].failures[0].contains("expected ledger.total == 5"),
        "{:?}",
        all[0].failures
    );
}

#[test]
fn a_run_that_waits_on_one_that_failed_says_so() {
    let src = r#"use roles { owner }
signal ask: Int
signal told: Int
workflow half() -> Int {
  wait for signal ask timeout 1d -> n
  ensure (n ?? 0) % 2 == 0
  emit told((n ?? 0) / 2)
  return 0
}
workflow asks(n: Int) -> Int {
  emit ask(n)
  wait for signal told timeout 1h -> half
  return half ?? -1
}
test "half of an even number" {
  run half() as owner
  run asks(n: 8) as owner
  expect result == 4
}
test "half of an odd one" {
  run half() as owner
  run asks(n: 7) as owner
  expect result == 3
}
"#;
    let all = played(src);
    assert_eq!(all[0].failures, Vec::<String>::new());
    let m = &all[1].failures[0];
    assert!(
        m.contains("the run is waiting (waiting for the signal `told`; the run of `half` before it failed: "),
        "{m}"
    );
}

#[test]
fn an_agents_lines_answer_for_the_run_they_stand_under() {
    let src = r#"use roles { owner }
agent clerk { provider: anthropic, model: "claude-haiku-5-5" }
signal question: Text
signal answer: Text
workflow desk() -> Int {
  agent: clerk
  on fail { retry 1  notify owner "no answer"  abort }
  for i in range(1, 2) {
    wait for signal question timeout 1d -> q
    task think -> a: Text { goal: "Answer {q ?? "nobody"}"  ensure a.words <= 9 }
    emit answer(a)
  }
  return 2
}
workflow caller(q: Text) -> Text {
  agent: clerk
  on fail { retry 1  notify owner "no answer"  abort }
  emit question(q)
  wait for signal answer timeout 1h -> a
  task think -> b: Text { goal: "Shorten {a ?? "nothing"}"  ensure b.words <= 3 }
  return b
}
test "two agents, each with its own lines" {
  run desk() as owner
  task think when q == "And now?" returns "It is lost"
  task think returns "a b c d e f g h i j" then returns "It left on Monday"
  run caller(q: "Where is it?") as owner
  task think returns "a b c d" then returns "On Monday"
  expect result == "On Monday"
  expect told think "Shorten It left on Monday"
  expect told think "Answer Where is it?"
  run caller(q: "And now?") as owner
  task think returns "Lost"
  expect result == "Lost"
  expect told think "Shorten It is lost"
}
"#;
    let all = played(src);
    assert_eq!(all[0].failures, Vec::<String>::new());
}

#[test]
fn what_each_run_played_counts_for_its_own_workflow() {
    let src = format!(
        "{ACCOUNT}{}",
        r#"
test "a client is answered" {
  run account(name: "ana") as owner
  run client(name: "ana", amount: 30) as owner
  expect result == 30
}
"#
    );
    let program = leash::Program::parse(&src).unwrap();
    let all = coverage::of(&program.file, &[], &program.test());
    for w in &all.workflows {
        assert!(w.played, "{}", w.name);
    }
}

const DRAFT: &str = r#"use roles { owner }
agent writer { provider: anthropic, model: "claude-haiku-5-5" }
workflow draft(topic: Text) -> Text {
  agent: writer
  on fail { notify owner "no draft"  abort }
  let shout = topic.upper
  task plan -> p: Text { goal: "Plan {topic}"  ensure p.words <= 9 }
  let names = [p, shout]
  task write -> w: Text { goal: "Write {p} for {names}"  ensure w.words <= 9 }
  ask owner -> kept: Approval { label: "Keep it?"  show: "{w}" }
  return "{w}: {kept}"
}
"#;

#[test]
fn a_test_goes_back_in_the_run_above_it() {
    let src = format!(
        "{DRAFT}{}",
        r#"
test "with another plan, the text is written again" {
  run draft(topic: "tea") as owner
  task plan returns "leaves"
  task write when p == "leaves" returns "green tea"
  answer kept with approve
  expect result == "green tea: true"

  fork before write with plan = "water"
  task write when p == "water" returns "hot water"
  answer kept with reject
  expect failed
  expect event run.forked 1 times
  expect event task.started in write 1 times
  expect event task.started in plan 1 times

  fork with topic = "milk"
  task plan returns "cows"
  task write when names == ["cows", "MILK"] returns "cold milk"
  answer kept with approve
  expect result == "cold milk: true"
}
test "with what was gathered changed" {
  run draft(topic: "tea") as owner
  task plan returns "leaves"
  task write returns "green tea"
  expect told write "[\"leaves\", \"TEA\"]"
  fork before write with names = ["nobody"]
  expect told write "[\"nobody\"]"
}
"#
    );
    for r in played(&src) {
        assert_eq!(r.failures, Vec::<String>::new(), "{}", r.name);
    }
}

#[test]
fn a_fork_that_cannot_be_says_why() {
    let line = |fork: &str| {
        let src = format!(
            "{DRAFT}test \"t\" {{\n  run draft(topic: \"tea\") as owner\n  task plan returns \"leaves\"\n  task write returns \"green tea\"\n  answer kept with approve\n  {fork}\n  expect waiting\n}}\n"
        );
        match leash::Program::parse(&src) {
            Ok(p) => p.test()[0].failures.join(" "),
            Err(all) => all.join(" "),
        }
    };
    for (fork, why) in [
        (
            "fork before nothing",
            "no step nothing in the run above. Its steps: ",
        ),
        ("fork with plan = 3", "hands in a Text"),
        (
            "fork with names = [\"a\"]",
            "say where the run goes on from too, with `before <step>`",
        ),
        (
            "fork with kept = \"approve\"",
            "what a person answered is theirs alone to change",
        ),
        (
            "fork",
            "a `fork` says where it goes back to, what it changes, or both",
        ),
        ("fork with plan = missing", "missing"),
    ] {
        let said = line(fork);
        assert!(said.contains(why), "{fork}: {said}");
    }
    let said = leash::Program::parse(&format!(
        "{DRAFT}test \"t\" {{\n  fork before write\n  expect waiting\n}}\n"
    ))
    .err()
    .unwrap()
    .join(" ");
    assert!(
        said.contains("a `fork` goes back in the run above it"),
        "{said}"
    );
}
