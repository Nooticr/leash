//! Who does the work: whoever has room (`hold desk(one of team) -> who`),
//! each in turn (`in_turn(team)`), one drawn (`random(team)`), whoever can
//! (`a.can`), and whoever did the first part (`work(sort).by`).

use leash::{Program, Value};

fn accepted(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")))
}

fn refused(src: &str, why: &str) {
    let said = match Program::parse(src) {
        Ok(_) => panic!("accepted:\n{src}"),
        Err(e) => e.join("\n"),
    };
    assert!(said.contains(why), "refused, but not for `{why}`:\n{said}");
}

/// Every test of the program holds, and again when it is played again.
fn played(src: &str) {
    let p = accepted(src);
    for _ in 0..3 {
        let all = p.test();
        assert!(!all.is_empty());
        for r in all {
            assert!(
                r.failures.is_empty(),
                "\"{}\":\n{}",
                r.name,
                r.failures.join("\n")
            );
        }
    }
}

const TWO: &str = r#"
use roles { owner, clerk }
agent ana { provider: anthropic  model: "claude-haiku-5-5"  system: "You are Ana." }
agent ben { provider: anthropic  model: "claude-haiku-5-5"  system: "You are Ben." }
lock desk(who: Agent)
lock seat(who: Text)
"#;

/// A workflow of these steps, with a list of people and one from outside.
fn with(steps: &str) -> String {
    format!("{TWO}\nworkflow main(team: List<Text>, sent: List<Text> untrusted) -> Text {{\n  on fail {{ notify owner \"It stopped.\" abort }}\n  {steps}\n  return \"x\"\n}}\n")
}

#[test]
fn whoever_has_room_is_asked() {
    played(
        r#"
use roles { owner, clerk, lead }

lock desk(who: Text) at most 2

workflow main(team: List<Text>) -> Text {
  on fail { notify owner "It stopped." abort }
  said = hold desk(one of team) within 1h -> who {
    ask clerk(who) -> fine: Bool { label: "Fine?" show: who }
    yield "{who}: {fine}"
  } else {
    yield "nobody"
  }
  return said
}

test "the first with room" {
  run main(team: ["ana", "ben"]) as owner
  answer fine with provide true as clerk who ana
  expect result == "ana: true"
}
test "ana is full" {
  given desk("ana") held
  given desk("ana") held
  run main(team: ["ana", "ben"]) as owner
  answer fine with provide true as clerk who ben
  expect result == "ben: true"
}
test "nobody has room" {
  given desk("ana") held
  given desk("ana") held
  run main(team: ["ana"]) as owner
  later 1h
  expect result == "nobody"
}
test "ana comes free" {
  given desk("ana") held
  given desk("ana") held for 10m
  run main(team: ["ana"]) as owner
  later 10m
  answer fine with provide true as clerk who ana
  expect result == "ana: true"
}
test "an empty list" {
  run main(team: []) as owner
  expect result == "nobody"
}
"#,
    );
}

#[test]
fn agents_that_have_room_share_the_work() {
    played(
        r#"
use roles { owner }
agent ana { provider: anthropic  model: "claude-haiku-5-5"  system: "You are Ana." }
agent ben { provider: anthropic  model: "claude-haiku-5-5"  system: "You are Ben." }

lock desk(who: Agent) at most 1

workflow main(docs: List<Text>) -> Text {
  on fail { notify owner "It stopped." abort }
  let team = [ana, ben]
  got = for d in docs parallel 4 {
    hold desk(one of team) -> who {
      task sum -> s: Text { by: who  goal: "Sum it up: {d}" ensure s.exists }
      yield "{who}: {s}"
    }
  }
  return got.join("; ")
}
test "shared out" {
  run main(docs: ["a", "b", "c"]) as owner
  task sum when d == "a" returns "did a"
  task sum when d == "b" returns "did b"
  task sum when d == "c" returns "did c"
  expect result == "ana: did a; ben: did b; ana: did c"
  expect event lock.taken 3 times
}
"#,
    );
}

#[test]
fn each_in_turn_and_one_drawn() {
    played(
        r#"
use roles { owner, clerk }
agent ana { provider: anthropic  model: "claude-haiku-5-5"  system: "You are Ana." }
agent ben { provider: anthropic  model: "claude-haiku-5-5"  system: "You are Ben." }
type Person { name: Text, langs: List<Text> }

workflow main(team: List<Text>) -> Text {
  on fail { notify owner "It stopped." abort }
  let who = in_turn(team)
  let first = random(team)
  let bot = in_turn([ana, ben])
  let p = random([Person { name: "zoe", langs: ["fr"] }])
  task hi -> s: Text { by: bot  goal: "Say hi to {who}, {first}, {p.name}." ensure s.exists }
  return "{who} {bot} {p.name}"
}
test "each in turn" {
  run main(team: ["ana", "ben", "cy"]) as owner
  task hi returns "hi"
  expect result == "ana ana zoe"
  run main(team: ["ana", "ben", "cy"]) as owner
  task hi returns "hi"
  expect result == "ben ben zoe"
  run main(team: ["ana", "dan", "cy", "ben"]) as owner
  task hi returns "hi"
  expect result == "dan ana zoe"
}
test "given" {
  given who = "cy"
  given first = "ben"
  run main(team: ["ana", "ben", "cy"]) as owner
  task hi returns "hi"
  expect result == "cy ana zoe"
}
test "given what is not there" {
  given who = "zed"
  run main(team: ["ana", "ben", "cy"]) as owner
  expect failed "not one of the list"
}
test "none" {
  run main(team: []) as owner
  expect failed "the list is empty"
}
"#,
    );
}

#[test]
fn those_who_can() {
    played(
        r#"
use roles { owner, clerk }
agent base { provider: anthropic  model: "claude-haiku-5-5"  system: "You are Ana."  can: ["French", "contracts"] }
agent ben from base { system: "You are Ben." }
agent cy from base { system: "You are Cy." can: ["German"] }
agent dee(lang: Text) from base { system: "You speak {lang}." can: [] }
type Person { name: Text, can: List<Text> }
lock desk(who: Agent)

fn able(team: List<Agent>, what: Text) -> List<Agent> = team.filter(a => a.can.contains(what))

workflow main(need: Text) -> Text {
  on fail { notify owner "It stopped." abort }
  let team = [base, ben, cy, dee("Dutch")]
  hold desk(one of able(team, need)) -> who {
    task hi -> s: Text { by: who  goal: "Say hi." ensure s.exists }
  } else { fail "nobody can do {need}" }
  let p = Person { name: "zoe", can: ["fr"] }
  task route -> next: Agent { by: base goal: "Who should take this? {need}" ensure next.can.len > 0 }
  return "{team.map(a => a.name).join(",")} {p.name} {p.can.len} {next.name} {dee("x").can.len}"
}
test "french" {
  run main(need: "French") as owner
  task hi returns "hi"
  task route returns "cy"
  expect result == "base,ben,cy,dee zoe 1 cy 0"
}
test "nobody" {
  run main(need: "Greek") as owner
  expect failed "nobody can do Greek"
}
"#,
    );
}

#[test]
fn whoever_did_the_first_part() {
    played(
        r#"
use roles { owner, clerk }
agent junior { provider: anthropic  model: "claude-haiku-5-5"  system: "You are quick." }
agent senior(tone: Text) { provider: anthropic  model: "claude-haiku-5-5"  system: "You are {tone}." on fail { retry 1 notify owner "{tone} failed" abort } }

workflow main(text: Text) -> Text {
  on fail { notify owner "It stopped." abort }
  task sort -> kind: Text { by: junior  goal: "Sort it: {text}" ensure kind.exists
    on fail { escalate to senior("calm") notify owner "Not sorted." abort } }
  let same = work(sort).by ?? junior
  task answer -> s: Text { by: same  goal: "Answer it: {text}" ensure s.exists }
  return "{s} {same.name}"
}
test "the junior goes on with what it began" {
  run main(text: "a") as owner
  task sort returns "bill"
  task answer returns "ok"
  expect result == "ok junior"
}
test "and the senior, given what it was given" {
  run main(text: "a") as owner
  task sort returns "" then fails "x" then returns "bill"
  task answer returns "ok"
  expect result == "ok senior"
}

"#,
    );
    // Nobody, where a person gave it in the agent's place.
    played(
        r#"
use roles { owner }
agent ana { provider: anthropic  model: "claude-haiku-5-5"  system: "You are Ana." }
workflow main(text: Text) -> Text {
  task sort -> kind: Text { by: ana  goal: "Sort it: {text}" ensure kind.exists
    on fail { ask owner "What is it?" { provide | abort } } }
  return "{kind} {work(sort).by.exists}"
}
test "ana" {
  run main(text: "a") as owner
  task sort returns "bill"
  expect result == "bill true"
}
test "the owner" {
  run main(text: "a") as owner
  task sort fails "x"
  answer sort with provide "bill" as owner
  expect result == "bill false"
}
"#,
    );
}

/// An agent handed out by one of these is held to the same as one that is
/// named: a task that says nothing of failures rests on its `on fail`.
#[test]
fn an_agent_handed_out_is_followed() {
    let one = |step: &str| {
        format!(
            "{}\nworkflow main() -> Text {{\n  {step}\n}}\n",
            TWO.replace("Ana.\" }", "Ana.\" on fail { notify owner \"no\" abort } }")
        )
    };
    let task = "task hi -> s: Text { by: who  goal: \"Say hi\" ensure s.exists }";
    for step in [
        format!("let who = in_turn([ana, ben])\n  {task}\n  return s"),
        format!("let who = random([ana, ben])\n  {task}\n  return s"),
        format!("hold desk(one of [ana, ben]) -> who {{\n    {task}\n  }}\n  return s"),
        format!("task a -> t: Text {{ by: ana  goal: \"x\" ensure t.exists on fail {{ escalate to ben notify owner \"no\" abort }} }}\n  let who = work(a).by ?? ana\n  {task}\n  return s"),
    ] {
        refused(&one(&step), "That agent may be `ben`");
        accepted(&one(&step.replace("ben", "ana")));
    }
}

#[test]
fn what_is_written_wrong_is_told_the_way() {
    for (steps, why) in [
        ("hold seat(one of team) { notify clerk \"x\" }", "-> who"),
        ("hold seat(\"ana\") -> who { notify clerk \"x\" }", "one of"),
        (
            "hold seat(one of sent) -> who { ask clerk(who) -> ok: Bool { label: \"?\" } }",
            "untrusted",
        ),
        (
            "let who = in_turn(sent)\n  ask clerk(who) -> ok: Bool { label: \"?\" }",
            "untrusted",
        ),
        ("let who = in_turn(\"ana\")", "in_turn"),
        ("let who = in_turn(team).len", "a step of its own"),
        (
            "let a = ana.can.first ?? \"x\"\n  let b = ana.skill",
            "`.skill`",
        ),
    ] {
        refused(&with(steps), why);
    }
    for (can, why) in [
        ("can: French", "`can` is a list"),
        ("can: [French]", "`can` is a list"),
        ("can: [\"\"]", "`can` is a list"),
        ("can: [\"a\", \"a\"]", "`can` is a list"),
    ] {
        let src = with("").replacen("system: \"You are Ana.\"", can, 1);
        refused(&src, why);
    }
}

/// A model that chooses among the agents is told what each is good for.
#[test]
fn a_model_that_chooses_is_told_what_each_can_do() {
    let src = TWO.replace(
        "You are Ana.\"",
        "You are Ana.\" can: [\"French\", \"contracts\"]",
    );
    let p = accepted(&format!("{src}\nworkflow main() -> Text {{\n  on fail {{ notify owner \"no\" abort }}\n  task route -> next: Agent {{ by: ana goal: \"Who?\" ensure next.exists }}\n  return next.name\n}}\n"));
    let schema: Value = leash::expr::schema(&leash::ast::Type::Agent, &p.file);
    let said = schema["description"].as_str().unwrap();
    assert!(said.contains("`ana`: French, contracts"), "{said}");
    assert!(!said.contains("`ben`"), "{said}");
}

const LENT: &str = r#"
use roles { owner, clerk }
agent ana { provider: http url: "http://agent.invalid" }
agent ben from ana { system: "Short." }
lock desk(who: Text)
lock seat(who: Agent)

workflow ask_one(team: List<Text>) -> Text {
  got = for n in [1, 2] {
    said = hold desk(one of team) within 1h -> who {
      ask clerk(who) -> fine: Bool { label: "Fine?" }
      yield "{who} {fine}"
    } else { yield "nobody" }
    yield said
  }
  return got.join(", ")
}

workflow seated() -> Text {
  hold seat(one of [ana, ben]) -> who { say "at work" }
  return who.name
}

test "whom the test says" {
  given who = ["cy", "ben"]
  run ask_one(team: ["ana", "ben", "cy"]) as owner
  answer fine with provide true as clerk who cy
  answer fine with provide true as clerk who ben
  expect result == "cy true, ben true"
}

test "it is waited for where another has it" {
  given who = "cy"
  given desk("cy") held for 10m
  run ask_one(team: ["ana", "ben", "cy"]) as owner
  expect waiting
  later 10m
  answer fine with provide true as clerk who cy
  answer fine with provide true as clerk who ana
  expect result == "cy true, ana true"
}

test "an agent" {
  given who = "ben"
  run seated() as owner
  expect result == "ben"
}
"#;

#[test]
fn a_test_says_whom_a_lock_gives() {
    let program = accepted(LENT);
    for r in program.test() {
        assert!(r.failures.is_empty(), "{}: {:?}", r.name, r.failures);
    }
    let said = |test: &str| {
        let program = accepted(&format!("{LENT}\n{test}"));
        let report = program.test().pop().unwrap();
        report.failures.join("\n")
    };
    let wrong = said(
        r#"test "x" { given who = "dan" run ask_one(team: ["ana", "ben"]) as owner expect done }"#,
    );
    assert!(wrong.contains("which is not one of the list"), "{wrong}");
    let unused =
        said(r#"test "x" { given who = ["ana", "ben"] run seated() as owner expect done }"#);
    assert!(
        unused.contains("says 2 of them, and this run made 1"),
        "{unused}"
    );
}
