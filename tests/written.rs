//! The result written out as the answer, with no call to hand it in. Found
//! with a real model: a report of 5,186 tokens written as plain text, asked
//! for again through `submit`, and written a second time. It is taken when it
//! surely is the result; anything that may be a remark is not.

use leash::ast::AgentDecl;
use leash::host::{Call, Host, Msg, ToolCall, ToolSpec, Turn, TurnRequest};
use leash::Outcome;
use leash::{Engine, Program};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

fn program(rest: &str, ty: &str, checks: &str) -> Program {
    within(12, rest, ty, checks)
}

fn within(turns: u32, rest: &str, ty: &str, checks: &str) -> Program {
    let src = format!(
        r#"
agent a {{ provider: anthropic model: "m" key: K max_turns: {turns} }}
use roles {{ owner }}
tools shop {{ url: "http://127.0.0.1:1" use: [sales] }}
type Letter {{ body: Text }}
type Both {{ body: Text  n: Int }}
workflow main(about: Text = "Our week in the shop.") -> {ty} {{
  agent: a
  on fail {{ retry 1 then notify owner "x" then abort }}
  task t -> report: {ty} {{
    goal: "Sum up this week for the team: {{about}}"
    tools: [sales]
    {checks}
  }}
  return report
}}
{rest}
"#
    );
    Program::parse(&src).unwrap_or_else(|e| panic!("{}\n{src}", e.join("\n")))
}

const CHECK: &str = r#"ensure report.words >= 5 else "a sentence at least""#;

/// What the model does on a turn: writes, or hands in.
#[derive(Clone)]
enum Does {
    Says(String),
    HandsIn(Value),
    /// Calls `sales`, for that day.
    Looks(u32),
}
use Does::{HandsIn, Looks, Says};

#[derive(Clone)]
struct Script {
    turns: Vec<Does>,
    last: Arc<Mutex<Vec<String>>>,
}

impl Host for Script {
    fn turn(&mut self, req: &TurnRequest) -> Result<Turn, String> {
        let mut last = self.last.lock().unwrap();
        last.push(match req.messages.last() {
            Some(Msg::User(t)) => t.clone(),
            Some(Msg::ToolResults(rs)) => format!("[results] {}", rs[0].content),
            _ => String::new(),
        });
        match self.turns.get(last.len() - 1).cloned() {
            Some(Says(text)) => Ok(Turn {
                text,
                ..Default::default()
            }),
            Some(HandsIn(v)) => Ok(Turn {
                calls: vec![ToolCall {
                    id: format!("s{}", last.len()),
                    name: "submit".into(),
                    args: json!({"report": v}),
                }],
                ..Default::default()
            }),
            Some(Looks(day)) => Ok(Turn {
                calls: vec![ToolCall {
                    id: format!("s{}", last.len()),
                    name: "sales".into(),
                    args: json!({"day": day}),
                }],
                ..Default::default()
            }),
            None => Err("the service is away".into()),
        }
    }
    fn tool_spec(&mut self, name: &str) -> ToolSpec {
        ToolSpec {
            name: name.into(),
            description: String::new(),
            schema: json!({"type": "object"}),
        }
    }
    fn tool(&mut self, _: &str, args: &Value) -> Result<Value, String> {
        Ok(json!(format!("day {}: two sold", args["day"])))
    }
    fn judge(&mut self, _: &AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        Some(true)
    }
    fn handler(&mut self, _: &Call) -> Result<(), String> {
        Ok(())
    }
}

/// The run's outcome, how many turns it took, what each was last told, and
/// its journal.
fn play(p: &Program, name: &str, turns: Vec<Does>) -> (Outcome, Vec<String>, Vec<Value>) {
    let dir = std::env::temp_dir().join("leash-written");
    std::fs::create_dir_all(&dir).unwrap();
    let j = dir.join(format!("{name}-{}.jsonl", std::process::id()));
    let _ = std::fs::remove_file(&j);
    let j = j.to_string_lossy().to_string();
    let host = Script {
        turns,
        last: Arc::default(),
    };
    let got = Engine::new(p, host.clone())
        .journal(&j)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap_or_else(|e| panic!("{e}"))
        .outcome;
    assert!(p.audit(&j).unwrap().problems.is_empty());
    let all = std::fs::read_to_string(&j)
        .unwrap()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    let last = host.last.lock().unwrap().clone();
    (got, last, all)
}

fn done(o: &Outcome) -> Value {
    match o {
        Outcome::Done(v) => v.clone(),
        other => panic!("{other:?}"),
    }
}

fn of<'e>(all: &'e [Value], kind: &str) -> Vec<&'e Value> {
    all.iter().filter(|e| e["kind"] == kind).collect()
}

/// A report of `n` words, with a title and paragraphs.
fn report(n: usize) -> String {
    let mut s = String::from("# The week\n\n");
    for i in 3..n {
        s.push_str(&format!("w{i}"));
        s.push_str(if i % 40 == 0 { ".\n\n" } else { " " });
    }
    s.trim_end().to_string() + "."
}

#[test]
fn a_finished_text_is_the_result_and_is_not_written_again() {
    let p = program("", "Text", CHECK);
    let (got, told, all) = play(&p, "taken", vec![Says(format!("\n{}\n", report(150)))]);
    assert_eq!(done(&got), json!(report(150)));
    assert_eq!(told.len(), 1, "it was asked for again");
    let taken = of(&all, "output.taken");
    assert_eq!(taken.len(), 1);
    assert_eq!(taken[0]["data"]["from"], "the answer's text");
    // Checked on the record as any result is.
    assert!(!of(&all, "ensure.passed").is_empty());
    // A record of one text is that text.
    let p = program(
        "",
        "Letter",
        r#"ensure report.body.words >= 5 else "a sentence""#,
    );
    let (got, told, _) = play(&p, "record", vec![Says(report(150))]);
    assert_eq!(done(&got), json!({"body": report(150)}));
    assert_eq!(told.len(), 1);
}

#[test]
fn a_remark_is_never_the_result() {
    let long = report(150);
    let plain = long.replace("# The week\n\n", "");
    let said = [
        "I have everything I need. I'll now submit the report.".to_string(),
        "I'll now submit".to_string(),
        report(99),
        // Framed: said to someone, before or after it.
        format!("Here is the report:\n\n{long}"),
        format!("Hier is het verslag:\n\n{long}"),
        format!("Everything was read.\n\n---\n\n{long}"),
        format!("{long}\n\n---\nReady when you are."),
        format!("{long}\n\nI will submit this now."),
        format!("{long}\n\nLet me know if it should be shorter."),
        format!("{long}\n\nThis is the `report` as asked."),
        format!("Let me read the sales first. {plain}"),
        // Not finished, or not said to be.
        format!("{long} The sales by day are:"),
        format!("{long}\n\nShould the returns be counted?"),
        // Wrapped, or a call written out.
        format!("```markdown\n{long}\n```"),
        format!("{{\"report\": \"{plain}\"}}"),
        format!("{plain}\n<invoke name=\"submit\">"),
        // A place left for the result itself.
        format!("{long}\n\n<report>"),
        String::new(),
    ];
    let p = program("", "Text", CHECK);
    for text in said {
        let (got, told, all) = play(
            &p,
            "remark",
            vec![
                Says(text.clone()),
                HandsIn(json!("Five words and one more.")),
            ],
        );
        assert_eq!(done(&got), "Five words and one more.", "{text}");
        assert_eq!(told.len(), 2, "{text}");
        assert!(told[1].starts_with("Call `submit`"), "{}", told[1]);
        assert!(of(&all, "output.taken").is_empty(), "{text}");
        // Not taken, it costs no attempt.
        assert!(of(&all, "task.attempt_failed").is_empty(), "{text}");
    }
}

#[test]
fn what_would_not_pass_or_cannot_be_known_is_asked_for_as_before() {
    let hand = |v: Value| vec![Says(report(150)), HandsIn(v)];
    let ok = "Ana sold six of them today.";
    for (name, ty, checks, handed) in [
        (
            "ensure",
            "Text",
            r#"ensure report.contains("Ana") else "names Ana""#,
            json!(ok),
        ),
        (
            "judge",
            "Text",
            r#"ensure report.words >= 5 else "a sentence"
    ensure judge "it is about the week""#,
            json!(ok),
        ),
        (
            "two",
            "Both",
            r#"ensure report.body.words >= 5 else "a sentence""#,
            json!({"body": ok, "n": 6}),
        ),
    ] {
        let (got, told, all) = play(&program("", ty, checks), name, hand(handed.clone()));
        assert_eq!(done(&got), handed, "{name}");
        assert_eq!(told.len(), 2, "{name}");
        assert!(of(&all, "output.taken").is_empty(), "{name}");
        assert!(of(&all, "task.attempt_failed").is_empty(), "{name}");
    }
    // The work the task requires comes before any result.
    let checks = format!("requires: [sales]\n    {CHECK}");
    let (_, told, all) = play(
        &program("", "Text", &checks),
        "owed",
        vec![Says(report(150))],
    );
    assert!(
        told[1].contains("now: this task is done with it"),
        "{}",
        told[1]
    );
    assert!(of(&all, "output.taken").is_empty());
}

#[test]
fn a_should_it_does_not_meet_is_asked_about_once_more() {
    let checks = format!("{CHECK}\n    should report.words <= 120 else \"at most 120 words\"");
    let p = program("", "Text", &checks);
    // Far too long: shortened in the same conversation, not written twice.
    let (got, told, all) = play(
        &p,
        "should",
        vec![Says(report(200)), HandsIn(json!(report(110)))],
    );
    assert_eq!(done(&got), json!(report(110)));
    assert!(told[1].starts_with("Almost"), "{}", told[1]);
    assert!(told[1].contains("report.words is 200"), "{}", told[1]);
    assert_eq!(of(&all, "should.asked").len(), 1);
    // Whatever comes back, what it wrote stands.
    let (got, _, _) = play(
        &p,
        "stands",
        vec![Says(report(200)), Says("It is as it is.".into())],
    );
    assert_eq!(done(&got), json!(report(200)));
    // Too long by little: taken at once.
    let (got, told, _) = play(&p, "slight", vec![Says(report(130))]);
    assert_eq!(done(&got), json!(report(130)));
    assert_eq!(told.len(), 1);
}

/// Told that what it writes next is the result, it is taken at its word:
/// not asked eleven times more.
#[test]
fn said_twice_in_words_it_is_the_result() {
    let p = program("", "Text", CHECK);
    let say = |s: &str| Says(s.to_string());
    let answer = "Six sold, two came back.";
    let (got, told, all) = play(&p, "twice", vec![say("Six sold."), say(answer)]);
    assert_eq!(done(&got), json!(answer));
    assert!(
        told[1]
            .ends_with("What you write next with no call is taken as the result, word for word."),
        "{}",
        told[1]
    );
    assert_eq!(of(&all, "output.taken").len(), 1);
    assert!(!of(&all, "ensure.passed").is_empty());
    // Held to the checks as one handed in: refused, the next attempt is told why.
    let (got, told, all) = play(
        &p,
        "twice-refused",
        vec![say("Six."), say("Six sold."), HandsIn(json!(answer))],
    );
    assert_eq!(done(&got), json!(answer));
    assert_eq!(told.len(), 3);
    let failed = of(&all, "task.attempt_failed");
    assert_eq!(failed.len(), 1);
    assert!(failed[0].to_string().contains("a sentence at least"));
    // One that only says it will call it is asked again.
    let (got, told, _) = play(
        &p,
        "twice-announced",
        vec![
            say("Let me see."),
            say("I will now call `submit` with it."),
            HandsIn(json!(answer)),
        ],
    );
    assert_eq!(done(&got), json!(answer));
    assert!(told[2].starts_with("Call `submit`"), "{}", told[2]);
    // Work in between: the words are of the work again.
    let (got, _, all) = play(
        &p,
        "twice-between",
        vec![
            say("Let me see."),
            Looks(1),
            say("Two sold on day one, it seems."),
            HandsIn(json!(answer)),
        ],
    );
    assert_eq!(done(&got), json!(answer));
    assert!(of(&all, "output.taken").is_empty());
}

#[test]
fn the_json_of_the_result_is_the_result() {
    let p = program(
        "",
        "Both",
        r#"ensure report.body.words >= 2 else "two words""#,
    );
    let v = json!({"body": "Six sold.", "n": 6});
    for (i, text) in [
        v.to_string(),
        format!("```json\n{v}\n```"),
        json!({"report": v}).to_string(),
    ]
    .into_iter()
    .enumerate()
    {
        let (got, told, all) = play(&p, &format!("json{i}"), vec![Says(text)]);
        assert_eq!(done(&got), v);
        assert_eq!(told.len(), 1);
        assert_eq!(of(&all, "output.taken").len(), 1);
    }
    // Of another type, or with words around it: asked for.
    for (i, text) in [
        json!({"body": "Six sold."}).to_string(),
        format!("Here it is: {v}"),
        "{}".to_string(),
    ]
    .into_iter()
    .enumerate()
    {
        let turns = vec![Says(text), HandsIn(v.clone())];
        let (got, told, _) = play(&p, &format!("nojson{i}"), turns);
        assert_eq!(done(&got), v);
        assert_eq!(
            told[1],
            "Call `submit` with the result, or a tool you need first."
        );
    }
    // A number, said twice.
    let p = program("", "Int", "ensure report > 0 else \"some\"");
    let turns = vec![Says("Six were sold.".into()), Says("6".into())];
    let (got, told, _) = play(&p, "number", turns);
    assert_eq!(done(&got), json!(6));
    assert_eq!(told.len(), 2);
}

/// What it has found by its last turn is handed in, where it was looking on
/// until the attempt was thrown away.
#[test]
fn on_its_last_turn_an_agent_is_told_so() {
    let p = within(3, "", "Text", CHECK);
    let found = "Two sold on both days, the third is not known.";
    let last = "This is your last turn: hand in the result with `submit` now";
    for (name, end) in [
        ("last", HandsIn(json!(found))),
        ("last-said", Says(found.into())),
    ] {
        let (got, told, all) = play(&p, name, vec![Looks(1), Looks(2), end]);
        assert_eq!(done(&got), json!(found));
        assert!(told[1].starts_with("[results] day 1"), "{}", told[1]);
        assert!(told[2].starts_with(last), "{}", told[2]);
        assert!(of(&all, "task.attempt_failed").is_empty());
    }
    // Not while a tool it requires has not answered: that comes first.
    let p = within(2, "", "Text", &format!("requires: [sales]\n    {CHECK}"));
    let (_, told, _) = play(&p, "last-owed", vec![Says("Hm.".into()), Looks(1)]);
    assert!(!told[1].contains("last turn"), "{}", told[1]);
}
