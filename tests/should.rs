//! `should`: what a result is asked for and not refused for. Found with a
//! real model, which wrote 433 to 533 words where 400 were allowed, twice:
//! the task failed on a note nobody but the next step reads, and the whole
//! run with it. A `should` is told from the start, asked for once more in the
//! same conversation, and then the better of the two is taken, on the record.

use leash::ast::AgentDecl;
use leash::host::{Call, Host, Msg, ToolCall, ToolSpec, Turn, TurnRequest};
use leash::Outcome;
use leash::{Engine, Program};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

const HEAD: &str = r#"
agent a { provider: anthropic model: "m" key: K }
use roles { owner }
"#;

fn program(task: &str) -> Program {
    let src = source(task);
    Program::parse(&src).unwrap_or_else(|e| panic!("{}\n{src}", e.join("\n")))
}

fn source(task: &str) -> String {
    format!(
        r#"{HEAD}
workflow main(about: Text = "Our week in the shop.") -> Text {{
  agent: a
  on fail {{ retry 1 then notify owner "x" then abort }}
{task}
  return note
}}
"#
    )
}

const NOTE: &str = r#"  task t -> note: Text {
    goal: "Sum up this week for the team: {about}"
    ensure note.words >= 5     else "a sentence at least"
    should note.words <= 400   else "at most 400 words"
  }"#;

fn words(n: usize) -> String {
    (0..n)
        .map(|i| format!("w{i}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Hands in one text a turn, in order; `None` is a model that fails.
#[derive(Clone)]
struct Script {
    says: Vec<Option<String>>,
    seen: Arc<Mutex<Vec<String>>>,
}

fn script(says: Vec<Option<String>>) -> Script {
    Script {
        says,
        seen: Arc::default(),
    }
}

impl Host for Script {
    fn turn(&mut self, req: &TurnRequest) -> Result<Turn, String> {
        let mut said = format!("attempt {} {}\n", req.attempt, req.system);
        for m in req.messages {
            match m {
                Msg::User(t) | Msg::Earlier { text: t, .. } => said.push_str(t),
                Msg::Assistant { calls, .. } => {
                    for c in calls {
                        said.push_str(&format!("\n[call {} {}]", c.name, c.args));
                    }
                }
                Msg::ToolResults(rs) => {
                    for r in rs {
                        said.push_str(&format!("\n[result {}: {}]", r.id, r.content));
                    }
                }
            }
        }
        let mut seen = self.seen.lock().unwrap();
        seen.push(said);
        let Some(Some(text)) = self.says.get(seen.len() - 1).cloned() else {
            return Err("the service is away".into());
        };
        Ok(Turn {
            calls: vec![ToolCall {
                id: format!("s{}", seen.len()),
                name: "submit".into(),
                args: json!({"note": text}),
            }],
            ..Default::default()
        })
    }
    fn tool_spec(&mut self, _: &str) -> ToolSpec {
        unreachable!()
    }
    fn tool(&mut self, _: &str, _: &Value) -> Result<Value, String> {
        unreachable!()
    }
    fn judge(&mut self, _: &AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        None
    }
    fn handler(&mut self, _: &Call) -> Result<(), String> {
        Ok(())
    }
}

fn journal(name: &str) -> String {
    let dir = std::env::temp_dir().join("leash-should");
    std::fs::create_dir_all(&dir).unwrap();
    let j = dir.join(format!("{name}-{}.jsonl", std::process::id()));
    let _ = std::fs::remove_file(&j);
    j.to_string_lossy().to_string()
}

fn play(p: &Program, j: &str, host: &Script) -> Outcome {
    Engine::new(p, host.clone())
        .journal(j)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap_or_else(|e| panic!("{e}"))
        .outcome
}

fn events(j: &str) -> Vec<Value> {
    std::fs::read_to_string(j)
        .unwrap()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

fn of<'e>(all: &'e [Value], kind: &str) -> Vec<&'e Value> {
    all.iter().filter(|e| e["kind"] == kind).collect()
}

fn done(o: Outcome) -> String {
    match o {
        Outcome::Done(v) => v.as_str().unwrap_or_default().to_string(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn it_is_asked_for_once_more_in_the_same_conversation() {
    let j = journal("once");
    let host = script(vec![Some(words(453)), Some(words(380))]);
    assert_eq!(done(play(&program(NOTE), &j, &host)), words(380));
    let seen = host.seen.lock().unwrap();
    assert_eq!(seen.len(), 2);
    // Told from the start, with a length to aim at and not only the bound.
    assert!(seen[0].contains("And `note` should be so:"), "{}", seen[0]);
    assert!(
        seen[0].contains("note.words <= 400: at most 400 words (write about 320 words)"),
        "{}",
        seen[0]
    );
    // Asked again with the reason, and with what it wrote before it.
    assert!(seen[1].contains("attempt 1 "), "{}", seen[1]);
    assert!(seen[1].contains(&words(453)), "{}", seen[1]);
    assert!(
        seen[1].contains("[result s1: Almost")
            && seen[1].contains("note.words is 453")
            && seen[1].contains("leave out what matters least"),
        "{}",
        seen[1]
    );
    let all = events(&j);
    assert_eq!(of(&all, "should.asked").len(), 1);
    assert!(of(&all, "should.unmet").is_empty());
    assert!(of(&all, "task.attempt_failed").is_empty());
}

#[test]
fn still_not_so_it_is_kept_and_the_journal_says_it() {
    // Told to shorten, a model may write more: the better of the two is kept.
    for (first, second, kept) in [(453, 533, 453), (533, 453, 453)] {
        let j = journal(&format!("kept{first}"));
        let host = script(vec![Some(words(first)), Some(words(second))]);
        let p = program(NOTE);
        assert_eq!(done(play(&p, &j, &host)), words(kept));
        assert_eq!(host.seen.lock().unwrap().len(), 2, "asked once, not more");
        let all = events(&j);
        let unmet = of(&all, "should.unmet");
        assert_eq!(unmet.len(), 1);
        assert_eq!(unmet[0]["data"]["should"], "note.words <= 400");
        assert!(unmet[0]["data"]["why"]
            .as_str()
            .unwrap()
            .contains("note.words is 453"));
        assert_eq!(
            of(&all, "task.done")[0]["data"]["unmet"],
            json!(["note.words <= 400"])
        );
        assert!(of(&all, "task.attempt_failed").is_empty());
        assert!(p.audit(&j).unwrap().problems.is_empty());
    }
}

#[test]
fn whatever_the_second_turn_gives_the_first_result_stands() {
    // The model away, and a result that an `ensure` refuses.
    for (i, second) in [None, Some("too short".to_string())]
        .into_iter()
        .enumerate()
    {
        let j = journal(&format!("stands{i}"));
        let host = script(vec![Some(words(453)), second]);
        assert_eq!(done(play(&program(NOTE), &j, &host)), words(453));
        assert_eq!(of(&events(&j), "should.unmet").len(), 1);
    }
    // One turn allowed: it is not asked again, and taken.
    let src = source(NOTE).replace("key: K }", "key: K max_turns: 1 }");
    let p = Program::parse(&src).unwrap();
    let host = script(vec![Some(words(453))]);
    assert_eq!(done(play(&p, &journal("oneturn"), &host)), words(453));
}

#[test]
fn a_run_stopped_between_the_two_goes_on_from_the_first() {
    let j = journal("resumed");
    let p = program(NOTE);
    let host = script(vec![Some(words(453)), Some(words(380))]);
    play(&p, &j, &host);
    let whole = std::fs::read_to_string(&j).unwrap();
    let mut cut = String::new();
    for l in whole.lines() {
        cut.push_str(l);
        cut.push('\n');
        if l.contains("should.asked") {
            break;
        }
    }
    std::fs::write(&j, cut).unwrap();
    // One turn is asked of the model: the first is read from the journal.
    let host = script(vec![Some(words(390))]);
    assert_eq!(done(play(&p, &j, &host)), words(390));
    assert_eq!(host.seen.lock().unwrap().len(), 1);
}

#[test]
fn an_ensure_still_refuses_and_the_next_attempt_shortens_the_last() {
    let hard = NOTE.replace("should", "ensure");
    let j = journal("hard");
    let host = script(vec![Some(words(453)), Some(words(420))]);
    assert!(matches!(
        play(&program(&hard), &j, &host),
        Outcome::Failed(_)
    ));
    let seen = host.seen.lock().unwrap();
    assert!(seen[0].contains("(write about 320 words)"), "{}", seen[0]);
    assert!(!seen[0].contains("should be so"));
    assert!(seen[1].contains("attempt 2 "));
    assert!(
        seen[1].contains("shorten what you handed in last") && seen[1].contains(&words(453)),
        "{}",
        seen[1]
    );
    // Refused for something else, the last text is not given back to shorten.
    let host = script(vec![Some("one two".into()), Some(words(20))]);
    play(&program(&hard), &journal("hard2"), &host);
    assert!(!host.seen.lock().unwrap()[1].contains("shorten what you handed in"));
}

#[test]
fn the_length_to_write_stays_above_the_least_and_is_not_said_of_a_list() {
    let first = |task: &str| {
        let host = script(vec![None, None]);
        play(&program(task), &journal("aim"), &host);
        let said = host.seen.lock().unwrap()[0].clone();
        said
    };
    let task = |checks: &str| {
        format!("  task t -> note: Text {{\n    goal: \"Sum up: {{about}}\"\n    {checks}\n  }}")
    };
    let said = first(&task("ensure note.words >= 90 && note.words <= 100"));
    assert!(said.contains("(write about 95 words)"), "{said}");
    let said = first(&task("ensure note.exists\n should note.len <= 1000"));
    assert!(said.contains("(write about 800 characters)"), "{said}");
    let said = first(&task("ensure note.words <= 12"));
    assert!(!said.contains("write about"), "{said}");
    let said = first(&task("ensure note.lines.len <= 200"));
    assert!(!said.contains("write about"), "{said}");
}

#[test]
fn what_a_should_may_say_is_checked() {
    let refused = |task: &str| match Program::parse(&source(task)) {
        Err(e) => e.join("\n"),
        Ok(_) => panic!("compiled:\n{task}"),
    };
    let only = "  task t -> note: Text {\n goal: \"Sum up: {about}\"\n should note.words <= 9\n }";
    let e = refused(only);
    assert!(
        e.contains("no `ensure`") && e.contains("a `should` refuses nothing"),
        "{e}"
    );
    let with = |line: &str| {
        NOTE.replace(
            "ensure note.words >= 5 ",
            &format!("{line}\n ensure note.words >= 5 "),
        )
    };
    let e = refused(&with("should judge \"it is warm\""));
    assert!(e.contains("a `should` of a `rubric`"), "{e}");
    let e = refused(&with("should note.wrds <= 9"));
    assert!(e.contains("wrds"), "{e}");
    let e = refused(&with("should note.words"));
    assert!(e.contains("`should note.words`"), "{e}");
}

#[test]
fn a_test_says_what_is_handed_in_when_it_is_asked_again() {
    let with = |lines: &str| {
        let p = Program::parse(&format!(
            "{}\ntest \"t\" {{\n  run main() as owner\n  {lines}\n}}\n",
            source(&NOTE.replace("400", "8"))
        ))
        .unwrap_or_else(|e| panic!("{}", e.join("\n")));
        p.test()[0].failures.join("\n")
    };
    let long = r#""One two three four five six seven eight nine.""#;
    let short = r#""One two three four five.""#;
    assert_eq!(
        with(&format!(
            "task t returns {long} then returns {short}\n expect done\n expect event should.asked in t\n expect result == {short}"
        )),
        ""
    );
    // One line answers both times: it is kept, and the test can ask for that.
    assert_eq!(
        with(&format!(
            "task t returns {long}\n expect done\n expect event should.unmet in t\n expect result == {long}"
        )),
        ""
    );
}

#[test]
fn the_formatter_and_a_short_task_take_it() {
    let short = "let note = task \"Sum up: {about}\" { should note.words <= 40 else \"brief\" }";
    program(short);
    let once = leash::format::format(&source(NOTE)).unwrap();
    assert!(once.contains("should note.words <= 400"), "{once}");
    assert_eq!(leash::format::format(&once).unwrap(), once);
}

#[test]
fn a_length_passed_by_little_is_kept_and_not_asked_about() {
    // A tenth and no more; `<` counts from the last length allowed.
    for (check, n, asked) in [
        ("should note.words <= 400", 440, false),
        ("should note.words <= 400", 441, true),
        ("should note.words < 401", 440, false),
        ("should note.words < 401", 441, true),
        ("should note.words <= 400 && note.words >= 5", 425, false),
        // A length under its least is no length passed.
        ("should note.words >= 400", 390, true),
        // Something else is not met beside it: both are asked about.
        (
            "should note.words <= 400 && note.contains(\"Ana\")",
            425,
            true,
        ),
    ] {
        let task = NOTE.replace("should note.words <= 400  ", check);
        let j = journal("little");
        let host = script(vec![Some(words(n)), Some(words(300))]);
        let got = done(play(&program(&task), &j, &host));
        let turns = host.seen.lock().unwrap().len();
        let all = events(&j);
        assert_eq!(turns, if asked { 2 } else { 1 }, "{check} {n}");
        assert_eq!(!of(&all, "should.asked").is_empty(), asked, "{check} {n}");
        if !asked {
            assert_eq!(got, words(n));
            // On the record all the same, with why it was not asked about.
            let unmet = of(&all, "should.unmet");
            assert_eq!(unmet.len(), 1, "{check} {n}");
            assert_eq!(unmet[0]["data"]["slight"], true);
            assert!(!of(&all, "task.done")[0]["data"]["unmet"].is_null());
        }
    }
    // A hard bound has no margin.
    let j = journal("nomargin");
    let host = script(vec![Some(words(401)), Some(words(300))]);
    let hard = NOTE.replace("should", "ensure");
    assert_eq!(done(play(&program(&hard), &j, &host)), words(300));
    assert_eq!(of(&events(&j), "task.attempt_failed").len(), 1);
}

#[test]
fn a_number_that_is_no_length_and_a_field_of_a_list_have_their_own_rule() {
    let src = |should: &str| {
        format!(
            r#"{HEAD}
type Line {{ text: Text  n: Int }}
workflow main() -> List<Line> {{
  agent: a
  task t -> lines: List<Line> {{
    goal: "Write the lines of the page."
    ensure lines.len >= 1 else "a line"
    should {should} else "as asked"
  }}
  return lines
}}
test "t" {{
  run main() as owner
  task t returns [Line {{ text: "one two three four five six seven eight nine ten eleven", n: 11 }}] then returns [Line {{ text: "one two", n: 2 }}]
  expect done
}}
"#
        )
    };
    let asked = |should: &str| {
        let s = src(should).replace(
            "  expect done\n",
            "  expect done\n  expect event should.asked in t\n",
        );
        let p = Program::parse(&s).unwrap_or_else(|e| panic!("{}", e.join("\n")));
        let failures = p.test()[0].failures.clone();
        // Taken as it was, the second answer is left, which the test says too.
        let left = |f: &String| f.contains("was never asked for");
        assert!(
            failures.is_empty() || failures.len() == 2 && left(&failures[0]),
            "{failures:?}"
        );
        failures.is_empty()
    };
    // Eleven words where ten are asked for, in an item of a list.
    assert!(!asked("lines.all(l => l.text.words <= 10)"));
    assert!(asked("lines.all(l => l.text.words <= 9)"));
    // A count is no length: eleven is not ten.
    assert!(asked("lines.all(l => l.n <= 10)"));
}

/// What the result must be is said before what it should be: under that
/// heading, a rule that refuses reads as a wish.
#[test]
fn what_must_be_is_never_said_as_what_should_be() {
    let src = format!(
        r#"{HEAD}
type Kind = "weekly" | "daily"
type Note {{ kind: Kind  text: Text }}
workflow main() -> Text {{
  agent: a
  task t -> note: Note {{
    goal: "Sum up this week for the team."
    ensure note.text.words >= 5 else "a sentence"
    should note.text.words <= 400 else "at most 400 words"
  }}
  return note.text
}}
"#
    );
    let p = Program::parse(&src).unwrap_or_else(|e| panic!("{}\n{src}", e.join("\n")));
    let host = script(vec![None]);
    play(&p, &journal("order"), &host);
    let seen = host.seen.lock().unwrap();
    let said = &seen[0];
    let at = |text: &str| said.find(text).unwrap_or_else(|| panic!("{text}\n{said}"));
    let must = at("`note` is accepted only if every one of these holds:\n- ");
    let one_of = at("- `note.kind` is one of these, written exactly: weekly, daily");
    let wish = at("And `note` should be so:\n- note.text.words <= 400");
    assert!(must < one_of && one_of < wish, "{said}");
}
