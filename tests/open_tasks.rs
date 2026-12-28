//! `explore: 3 at least 1`: an open task goes on with the candidates that
//! passed (SPEC §4, *Open tasks: several candidates, one kept*).

use leash::Program;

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

/// Plays the tests of a program: as they are, with its run killed at each
/// line it records, and with the candidates in other orders.
fn plays(src: &str) {
    let p = accepted(src);
    let played = p.test();
    assert!(!played.is_empty());
    for r in played {
        assert_eq!(r.failures.join("\n"), "", "test \"{}\"", r.name);
    }
    p.crashed(&|_| true, &mut |c| {
        let c = c.unwrap_or_else(|r| panic!("{}: {:?}", r.name, r.failures));
        assert!(c.broken.is_empty(), "{}: {:?}", c.name, c.broken);
    });
    p.ordered(&|_| true, &mut |o| {
        let o = o.unwrap_or_else(|r| panic!("{}: {:?}", r.name, r.failures));
        assert!(o.broken.is_empty(), "{}: {:?}", o.name, o.broken);
    });
}

/// `explore`: what is written after it; `ty`: what it makes; `fails`: its own
/// `on fail`; `agent`: the `on fail` of its agent.
fn note((explore, ty, fails, agent): (&str, &str, &str, &str), tests: &str) -> String {
    let check = match ty.ends_with('?') {
        true => "line == none || line.words >= 3",
        false => "line.words >= 3",
    };
    let read = match ty.ends_with('?') {
        true => r#"{line ?? "nothing"}"#,
        false => "{line}",
    };
    format!(
        r#"use roles {{ owner, boss }}
agent writer {{ provider: http url: "http://a.invalid" {agent} }}
agent senior {{ provider: http url: "http://b.invalid" on fail {{ notify boss "the senior: {{failure_reason}}" abort }} }}
main(name: Text = "Ana") -> Text {{
  agent: writer
  on fail {{ notify owner "The note is not written" abort }}
  task opener -> line: {ty} {{
    goal: "The first line of a note to {{name}}"
    explore: {explore}
    pick: "the warmest"
    ensure {check}
    {fails}
  }}
  return "{read} of {{line_candidates.len}}"
}}
{tests}
"#
    )
}

const ONE_BAD: &str = r#"test "one is bad" {
  run main() as owner
  task opener when line_number == 1 returns "No"
  task opener when line_number == 2 returns "Dear Ana, thank you"
  task opener returns "Ana, how kind"
  task opener_pick returns 2
"#;
const ONE_LEFT: &str = r#"test "one is left" {
  run main() as owner
  task opener when line_number == 2 returns "Dear Ana, thank you"
  task opener returns "No"
"#;
const NONE_LEFT: &str = r#"test "none is left" {
  run main() as owner
  task opener returns "No"
"#;

const TOLD: &str = r#"on fail { retry 1 notify owner "no opener: {failure_reason}" abort }"#;

/// One that does not pass is one less: nobody is told of it, and the pick is
/// among those left, by their place among them.
#[test]
fn one_that_does_not_pass_is_left_out() {
    let of = ("3 at least 1", "Text", TOLD, "");
    plays(&note(of, &format!("{ONE_BAD}  expect result == \"Ana, how kind of 2\"\n  expect !notified owner\n  expect !notified boss\n}}")));
    // The place of the third is not one of the two that are left.
    let odd = ONE_BAD.replace(
        "opener_pick returns 2",
        "opener_pick returns 3 then returns 1",
    );
    plays(&note(
        of,
        &format!("{odd}  expect result == \"Dear Ana, thank you of 2\"\n}}"),
    ));
}

/// One is left: there is nothing to pick from, and no agent is asked.
#[test]
fn one_that_is_left_is_the_one_kept() {
    let of = ("3 at least 1", "Text", TOLD, "");
    plays(&note(of, &format!("{ONE_LEFT}  expect result == \"Dear Ana, thank you of 1\"\n  expect !notified owner\n}}")));
    // Where every one has to pass, as before, the task fails.
    let of = ("3", "Text", TOLD, "");
    let first = ONE_LEFT.replace("== 2", "== 1");
    plays(&note(
        of,
        &format!(
            "{first}  expect failed \"line.words >= 3\"\n  expect notified owner \"no opener\"\n}}"
        ),
    ));
}

/// Too few of them: it is said once, with what each was refused for.
#[test]
fn too_few_fail_the_task_once() {
    let why = "none of the 3 candidates passed the task's checks (candidate 1: ensure failed: line.words >= 3";
    let of = ("3 at least 1", "Text", TOLD, "");
    plays(&note(of, &format!("{NONE_LEFT}  expect failed \"{why}\"\n  expect notified owner \"no opener: none of the 3\"\n  expect notified owner 1 times\n}}")));
    let why = "one of the 3 candidates passed the task's checks, and 2 must (candidate 1: ensure failed: line.words >= 3";
    let of = ("3 at least 2", "Text", TOLD, "");
    plays(&note(
        of,
        &format!("{ONE_LEFT}  expect failed \"{why}\"\n  expect notified owner 1 times\n}}"),
    ));
    // Two of three do.
    plays(&note(
        of,
        &format!("{ONE_BAD}  expect result == \"Ana, how kind of 2\"\n}}"),
    ));
    // A section for what was refused.
    let of = (
        "3 at least 1",
        "Text",
        r#"on fail output { retry 2 notify boss "badly written" abort } on fail { notify owner "other" abort }"#,
        "",
    );
    plays(&note(of, &format!("{NONE_LEFT}  expect failed \"none of the 3\"\n  expect notified boss 1 times\n  expect !notified owner\n}}")));
}

/// `skip`: the run goes on without it.
#[test]
fn it_may_be_gone_on_without() {
    let of = (
        "3 at least 1",
        "Text?",
        r#"on fail { retry 1 notify owner "no opener" skip }"#,
        "",
    );
    plays(&note(
        of,
        &format!(
            "{NONE_LEFT}  expect result == \"nothing of 0\"\n  expect notified owner 1 times\n}}"
        ),
    ));
    plays(&note(
        of,
        &format!(
            "{ONE_BAD}  expect result == \"Ana, how kind of 2\"\n  expect !notified owner\n}}"
        ),
    ));
    plays(&note(
        of,
        &format!("{ONE_LEFT}  expect result == \"Dear Ana, thank you of 1\"\n}}"),
    ));
}

/// What the agent's own `on fail` says is said of the task, not of a
/// candidate. A question there is told: no answer could change anything.
#[test]
fn what_its_agent_says_is_said_of_the_whole() {
    let asks = r#"on fail { retry 1 ask boss "Write it yourself?" { retry provide abort } }"#;
    let of = ("3 at least 1", "Text", "", asks);
    plays(&note(of, &format!("{ONE_LEFT}  expect result == \"Dear Ana, thank you of 1\"\n  expect !notified boss\n}}")));
    plays(&note(of, &format!("{NONE_LEFT}  expect failed \"none of the 3\"\n  expect notified boss \"Write it yourself?\"\n  expect notified boss 1 times\n}}")));
    // Another agent has each candidate the first could not write, and has
    // nothing to do for a pick that there is not.
    let up = r#"on fail { retry 1 escalate to senior notify owner "with the senior" abort }"#;
    let of = ("3 at least 1", "Text", "", up);
    let said = r#"test "handed up" {
  run main() as owner
  task opener when line_number == 1 returns "No" then returns "No" then returns "Dear Ana, thank you"
  task opener returns "No"
  expect event task.escalated 3 times
  expect result == "Dear Ana, thank you of 1"
}
"#;
    plays(&note(of, said));
    plays(&note(of, &format!("{NONE_LEFT}  expect failed \"none of the 3\"\n  expect notified boss \"the senior: none of the 3\"\n  expect notified boss 1 times\n}}")));
}

/// What was left out can be read.
#[test]
fn the_reasons_are_there() {
    let of = ("3 at least 1", "Text", TOLD, "");
    let src = note(of, &format!("{ONE_BAD}  expect result.contains(\"1: main/opener[0]\")\n  expect result.contains(\"line.words >= 3\")\n}}"));
    let src = src.replace(
        r#"return "{line} of {line_candidates.len}""#,
        r#"return "{line_dropped.map((n, why) => "{n}: {why}").join("; ")}""#,
    );
    plays(&src);
}

#[test]
fn what_it_does_not_take_is_said() {
    let done = "test \"t\" { run main() as owner expect done }";
    for ((explore, ty, fails), why) in [
        (("3 at least 0", "Text", ""), "`explore: 3 at least 0`: how many of the 3 candidates have to pass is a number from 1 to 3"),
        (("3 at least 4", "Text", ""), "a number from 1 to 3"),
        (("3", "Text?", "on fail { skip }"), "what is gone on without is said with how many are enough: `explore: 3 at least 1`"),
        (("3 at least 1", "Text", "on fail { skip }"), "make its type `Text?`"),
        (("3 at least 1", "Text", r#"on fail { ask owner "Now?" { provide abort } }"#), "make its type `Text?`, and ask in a step after it: `if line == none { ask ... }`"),
    ] {
        refused(&note((explore, ty, fails, ""), done), why);
    }
}

/// On the plan; and one that says nothing of it is on the plan as it was.
#[test]
fn the_plan_says_it() {
    let done = "test \"t\" { run main() as owner expect done }";
    let plan = accepted(&note(("3 at least 2", "Text", "", ""), done))
        .plan_text(None)
        .unwrap();
    assert!(
        plan.contains("opener_pick") && plan.contains("at least 2 of 3"),
        "{plan}"
    );
    let plan = accepted(&note(("3", "Text", "", ""), done))
        .plan_text(None)
        .unwrap();
    assert!(
        plan.contains("opener_pick") && !plan.contains("at least"),
        "{plan}"
    );
}
