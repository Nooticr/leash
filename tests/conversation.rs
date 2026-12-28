//! `conversation: talk` in the head of a workflow (SPEC, *A conversation its
//! steps share*): what its tasks were asked and answered, what it says and
//! what people answer is one conversation, and each task is given it.

use leash::board::FileBoard;
use leash::host::{open_spec, Call, Host, Msg, ToolCall, ToolSpec, Turn, TurnRequest};
use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const HEAD: &str = r#"
use roles { owner }
agent writer { provider: anthropic  model: "claude-haiku-5-5" }
agent critic { provider: anthropic  model: "claude-haiku-5-5" }
session talk by run { window 40 turns  keep 30d }
"#;

fn accepted(src: &str) -> Program {
    Program::parse(&format!("{HEAD}{src}")).unwrap_or_else(|e| panic!("{}", e.join("\n")))
}

fn refused(src: &str) -> String {
    match Program::parse(&format!("{HEAD}{src}")) {
        Ok(_) => panic!("accepted:\n{src}"),
        Err(e) => e.join("\n"),
    }
}

fn plays(src: &str) {
    for r in accepted(src).test() {
        assert!(r.failures.is_empty(), "{}: {:?}", r.name, r.failures);
    }
}

fn scratch(name: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("leash-conversation-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// An agent that answers "<task> done", and keeps what it was sent: one line
/// for each message, `u` for the user's side and `a` for its own.
#[derive(Clone, Default)]
struct Heard(Arc<Mutex<Vec<Sent>>>);

/// A task, and what it was sent.
type Sent = (String, Vec<String>);

impl Heard {
    fn of(&self, task: &str) -> Vec<String> {
        let all = self.0.lock().unwrap();
        let last = all.iter().rev().find(|(t, _)| t == task);
        last.unwrap_or_else(|| panic!("`{task}` was not asked"))
            .1
            .clone()
    }
}

impl Host for Heard {
    fn turn(&mut self, req: &TurnRequest) -> Result<Turn, String> {
        let told = |m: &Msg| match m {
            Msg::Earlier { agent, text, .. } => {
                Some(format!("{}: {text}", if *agent { "a" } else { "u" }))
            }
            // The task's own words, without what the engine says of them.
            Msg::User(t) => Some(format!(
                "u: {}",
                t.split("\n\nWhat you can read:").next().unwrap()
            )),
            _ => None,
        };
        let told = req.messages.iter().filter_map(told).collect();
        self.0.lock().unwrap().push((req.task.to_string(), told));
        let submit = req.tools.iter().find(|t| t.name == "submit").unwrap();
        let out = submit.schema["required"][0].as_str().unwrap();
        Ok(Turn {
            calls: vec![ToolCall {
                id: "s".into(),
                name: "submit".into(),
                args: json!({out: format!("{} done", req.task)}),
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

/// A program, a folder for its runs and what its agents were sent.
struct Desk {
    program: Program,
    dir: PathBuf,
    heard: Heard,
}

impl Desk {
    fn new(name: &str, src: &str) -> Desk {
        Desk {
            program: accepted(src),
            dir: scratch(name),
            heard: Heard::default(),
        }
    }

    fn journal(&self, run: &str) -> String {
        self.dir.join(format!("{run}.jsonl")).display().to_string()
    }

    fn board(&self) -> FileBoard {
        FileBoard(self.dir.join("board.json"))
    }

    fn play(&self, run: &str, inputs: Value) -> Outcome {
        let engine = Engine::new(&self.program, self.heard.clone())
            .journal(&self.journal(run))
            .board(self.board());
        let run = engine.run(None, &inputs, &json!({}), "owner");
        run.unwrap().outcome
    }

    fn answer(&self, run: &str, how: &str, value: Option<Value>) {
        let journal = self.journal(run);
        let open = leash::pending(&journal).unwrap();
        let ask = open[0]["data"]["id"].as_str().unwrap();
        leash::answer(&journal, ask, how, value, "owner").unwrap();
    }

    fn events(&self, run: &str) -> Vec<Value> {
        let text = std::fs::read_to_string(self.journal(run)).unwrap();
        text.lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    /// The keys of the conversations a run took part in.
    fn joined(&self, run: &str) -> Vec<String> {
        let all = self.events(run);
        let of = all.iter().filter(|e| e["kind"] == "conversation.joined");
        of.map(|e| e["data"]["value"].as_str().unwrap().to_string())
            .collect()
    }

    /// What a conversation holds: what the agent was told, and what it said.
    fn turns(&self, key: &str) -> Vec<(String, String)> {
        let op = leash::keep::Op::Memory(leash::memory::Mop::Get {
            memory: "talk".into(),
            key: key.into(),
        });
        let held = leash::board::kept(&self.board(), "", &op, 0).unwrap();
        let text = |t: &Value, k: &str| t[k].as_str().unwrap_or("").to_string();
        let turns = held["value"]["turns"].as_array().cloned();
        let turns = turns.unwrap_or_default();
        turns
            .iter()
            .map(|t| (text(t, "user"), text(t, "assistant")))
            .collect()
    }
}

fn said(turns: &[(&str, &str)]) -> Vec<(String, String)> {
    let own = |(u, a): &(&str, &str)| (u.to_string(), a.to_string());
    turns.iter().map(own).collect()
}

const SHARED: &str = r#"
main(topic: Text) -> Text {
  access { run: [owner]  decide: [owner] }
  conversation: talk
  task plan -> plan: Text { by: writer  goal: "Plan {topic}."  ensure plan.len > 0 else "it says something" }
  say "Here is the plan."
  ask owner -> ok: Approval { label: "Go on?"  show: plan }
  ask owner -> more: Text { label: "Anything else?" }
  task last -> final: Text { by: writer  goal: "Write it."  ensure final.len > 0 else "it says something" }
  task aside -> title: Text { by: writer  conversation: none  goal: "A title."  ensure title.len > 0 else "it says something" }
  return final
}
"#;

fn whole() -> Vec<(String, String)> {
    said(&[
        ("Plan tea.", "plan done"),
        ("", "Here is the plan."),
        ("", "Go on?\n\nplan done"),
        ("Approved.", ""),
        ("", "Anything else?"),
        ("Keep it short", ""),
        ("Write it.", "last done"),
    ])
}

/// Each task is sent what was asked, answered, said and decided before it; a
/// step that stands apart is sent none of it, and adds nothing.
#[test]
fn a_task_is_given_all_that_was_said_before() {
    let desk = Desk::new("shared", SHARED);
    let tea = || json!({"topic": "tea"});
    assert!(matches!(desk.play("one", tea()), Outcome::Waiting));
    desk.answer("one", "approve", None);
    assert!(matches!(desk.play("one", tea()), Outcome::Waiting));
    desk.answer("one", "provide", Some(json!("Keep it short")));
    assert!(matches!(desk.play("one", tea()), Outcome::Done(_)));
    assert_eq!(desk.heard.of("plan"), ["u: Plan tea."]);
    assert_eq!(
        desk.heard.of("last"),
        [
            "u: Plan tea.",
            "a: plan done\n\nHere is the plan.\n\nGo on?\n\nplan done",
            "u: Approved.",
            "a: Anything else?",
            "u: Keep it short\n\nWrite it.",
        ]
    );
    assert_eq!(desk.heard.of("aside"), ["u: A title."]);
    // It is kept as any session is, under a key of the run's own.
    let keys = desk.joined("one");
    assert_eq!(keys.len(), 1);
    assert_eq!(desk.turns(&keys[0]), whole());
    // Another run begins one of its own.
    assert!(matches!(desk.play("two", tea()), Outcome::Waiting));
    assert_eq!(desk.heard.of("plan"), ["u: Plan tea."]);
    assert_ne!(desk.joined("two"), keys);
}

/// A process that dies at any point, before or after a turn was kept, says
/// nothing twice and loses nothing once the run is played on.
#[test]
fn a_turn_is_said_once_wherever_the_process_died() {
    let desk = Desk::new("died", SHARED);
    let tea = || json!({"topic": "tea"});
    for how in [("approve", None), ("provide", Some(json!("Keep it short")))] {
        assert!(matches!(desk.play("one", tea()), Outcome::Waiting));
        desk.answer("one", how.0, how.1);
    }
    assert!(matches!(desk.play("one", tea()), Outcome::Done(_)));
    let key = desk.joined("one").remove(0);
    let text = std::fs::read_to_string(desk.journal("one")).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    for cut in 1..lines.len() {
        std::fs::write(desk.journal("one"), lines[..cut].join("\n") + "\n").unwrap();
        let mut out = desk.play("one", tea());
        while matches!(out, Outcome::Waiting) {
            let open = leash::pending(&desk.journal("one")).unwrap();
            match open[0]["data"]["context"]["wants"].is_null() {
                true => desk.answer("one", "approve", None),
                false => desk.answer("one", "provide", Some(json!("Keep it short"))),
            }
            out = desk.play("one", tea());
        }
        assert!(matches!(out, Outcome::Done(_)), "{cut}: {out:?}");
        assert_eq!(desk.turns(&key), whole(), "cut after {} lines", cut);
    }
}

/// `conversation: talk(ticket)`: it goes on from run to run, and what a person
/// refused is heard by the next.
#[test]
fn a_conversation_with_a_key_goes_on_in_the_next_run() {
    let desk = Desk::new(
        "keyed",
        r#"
main(ticket: Text, said: Text) -> Text {
  access { run: [owner]  decide: [owner] }
  conversation: talk(ticket)
  task answer -> r: Text { by: writer  goal: "{said}"  ensure r.len > 0 else "it says something" }
  ask owner -> ok: Approval { label: "Send it?"  show: r }
  return r
}
"#,
    );
    let first = || json!({"ticket": "t-1", "said": "Where is it?"});
    assert!(matches!(desk.play("one", first()), Outcome::Waiting));
    desk.answer("one", "reject", Some(json!("too cold")));
    let Outcome::Failed(why) = desk.play("one", first()) else {
        panic!("a refusal ends it");
    };
    assert!(why.contains("too cold"), "{why}");
    let then = || json!({"ticket": "t-1", "said": "And now?"});
    assert!(matches!(desk.play("two", then()), Outcome::Waiting));
    assert_eq!(
        desk.heard.of("answer"),
        [
            "u: Where is it?",
            "a: answer done\n\nSend it?",
            "u: Rejected: too cold\n\nAnd now?"
        ]
    );
    // That of another ticket is its own.
    let other = json!({"ticket": "t-2", "said": "Hello?"});
    assert!(matches!(desk.play("three", other), Outcome::Waiting));
    assert_eq!(desk.heard.of("answer"), ["u: Hello?"]);
    assert_eq!(desk.joined("two"), ["t-1"]);
}

/// A workflow it runs goes on in it where it says the same; one that says
/// nothing takes no part. One written in place is of it by itself.
#[test]
fn a_workflow_it_runs_goes_on_in_it_where_it_says_so() {
    let desk = Desk::new(
        "nested",
        r#"
workflow review() -> Text {
  conversation: talk
  task look -> n: Text { by: critic  goal: "Look."  ensure n.len > 0 else "it says something" }
  return n
}
workflow count() -> Text {
  task deaf -> n: Text { by: critic  goal: "Count."  ensure n.len > 0 else "it says something" }
  return n
}
workflow alone() -> Text {
  conversation: talk("a key of its own")
  task solo -> n: Text { by: critic  goal: "Alone."  ensure n.len > 0 else "it says something" }
  return n
}
main() -> Text {
  access { run: [owner]  decide: [owner] }
  conversation: talk
  task plan -> plan: Text { by: writer  goal: "Plan."  ensure plan.len > 0 else "it says something" }
  run review() -> r
  run count() -> c
  run alone() -> a
  workflow inner() -> Text {
    task deep -> d: Text { by: writer  goal: "Deep."  ensure d.len > 0 else "it says something" }
    return d
  }
  task last -> final: Text { by: writer  goal: "Write it."  ensure final.len > 0 else "it says something" }
  return final
}
"#,
    );
    let out = desk.play("one", json!({}));
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    assert_eq!(
        desk.heard.of("look"),
        ["u: Plan.", "a: plan done", "u: Look."]
    );
    assert_eq!(desk.heard.of("deaf"), ["u: Count."]);
    assert_eq!(desk.heard.of("solo"), ["u: Alone."]);
    assert_eq!(
        desk.heard.of("last").len(),
        7,
        "{:?}",
        desk.heard.of("last")
    );
    let keys = desk.joined("one");
    assert_eq!(keys[0], keys[1]);
    assert_eq!(keys[2], "a key of its own");
    let turns = desk.turns(&keys[0]);
    let asked: Vec<&str> = turns.iter().map(|(u, _)| u.as_str()).collect();
    assert_eq!(asked, ["Plan.", "Look.", "Deep.", "Write it."]);
    assert_eq!(desk.turns(&keys[2]), said(&[("Alone.", "solo done")]));
}

/// Steps side by side all speak in it, and none is lost.
#[test]
fn steps_side_by_side_are_all_heard() {
    let desk = Desk::new(
        "beside",
        r#"
main() -> Text {
  access { run: [owner]  decide: [owner] }
  conversation: talk
  let xs = for n in range(1, 12) parallel 12 {
    task part -> x: Text { by: critic  goal: "Part {n}."  ensure x.len > 0 else "it says something" }
    yield x
  }
  task last -> final: Text { by: writer  goal: "Write it."  ensure final.len > 0 else "it says something" }
  return final
}
"#,
    );
    let out = desk.play("one", json!({}));
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    let turns = desk.turns(&desk.joined("one")[0]);
    let mut asked: Vec<&str> = turns.iter().map(|(u, _)| u.as_str()).collect();
    assert_eq!(asked.pop(), Some("Write it."));
    asked.sort();
    let mut all: Vec<String> = (1..=12).map(|n| format!("Part {n}.")).collect();
    all.sort();
    assert_eq!(asked, all);
    assert_eq!(desk.heard.of("last").len(), 25);
}

/// A run forked from another goes on from what had been said there, in a
/// conversation of its own.
#[test]
fn a_fork_has_a_conversation_of_its_own_that_begins_there() {
    let desk = Desk::new("fork", SHARED);
    let tea = || json!({"topic": "tea"});
    assert!(matches!(desk.play("one", tea()), Outcome::Waiting));
    let back = leash::travel::Back {
        at: Some(desk.events("one").len()),
        ..Default::default()
    };
    leash::travel::fork(
        &desk.program.file,
        &desk.journal("one"),
        &desk.journal("two"),
        &back,
        "owner",
    )
    .unwrap();
    for run in ["one", "two"] {
        desk.answer(run, "approve", None);
        assert!(matches!(desk.play(run, tea()), Outcome::Waiting));
        desk.answer(run, "provide", Some(json!("Keep it short")));
        assert!(matches!(desk.play(run, tea()), Outcome::Done(_)));
    }
    let (one, two) = (desk.joined("one"), desk.joined("two"));
    assert_eq!((one.len(), two.len()), (1, 2));
    assert_eq!(one[0], two[0]);
    assert_ne!(two[0], two[1]);
    assert_eq!(desk.turns(&one[0]), whole());
    assert_eq!(desk.turns(&two[1]), whole());
}

/// `names`: a turn says who spoke, and another agent hears it by name.
#[test]
fn a_session_with_names_says_who_spoke() {
    let desk = Desk::new(
        "names",
        r#"
session room by run { window 40 turns  names }
main() -> List<RoomTurn> {
  access { run: [owner]  decide: [owner] }
  conversation: room
  task plan -> plan: Text { by: writer  goal: "Plan."  ensure plan.len > 0 else "it says something" }
  task look -> n: Text { by: critic  goal: "Look."  ensure n.len > 0 else "it says something" }
  ask owner -> more: Text { label: "Anything else?" }
  task last -> final: Text { by: writer  goal: "Write it."  ensure final.len > 0 else "it says something" }
  remember room(conversation) { user: "Thanks"  assistant: ""  from: "a guest" }
  recall room(conversation) -> all
  return all
}
"#,
    );
    assert!(matches!(desk.play("one", json!({})), Outcome::Waiting));
    desk.answer("one", "provide", Some(json!("Keep it short")));
    let Outcome::Done(all) = desk.play("one", json!({})) else {
        panic!("it ends");
    };
    assert_eq!(
        desk.heard.of("look"),
        ["u: Plan.\n\nwriter: plan done\n\nLook."]
    );
    assert_eq!(
        desk.heard.of("last"),
        [
            "u: Plan.",
            "a: plan done",
            "u: Look.\n\ncritic: look done",
            "a: Anything else?",
            "u: owner: Keep it short\n\nWrite it."
        ]
    );
    let who = |k: &str| -> Vec<Value> {
        let all = all.as_array().unwrap().iter();
        all.map(|t| t.get(k).cloned().unwrap_or(Value::Null))
            .collect()
    };
    assert_eq!(
        who("by"),
        [
            json!("writer"),
            json!("critic"),
            json!(null),
            json!(null),
            json!("writer"),
            json!(null)
        ]
    );
    assert_eq!(
        who("from"),
        [
            json!(null),
            json!(null),
            json!(null),
            json!("owner"),
            json!(null),
            json!("a guest")
        ]
    );
}

/// The candidates of `explore` read it and add nothing: the one that is kept
/// is what was answered.
#[test]
fn of_several_candidates_the_one_that_is_kept_is_said() {
    plays(
        r#"
main() -> Text {
  access { run: [owner]  decide: [owner] }
  conversation: talk("t-1")
  task best -> b: Text { by: writer  goal: "A title."  explore: 2  pick: "the shortest"  ensure b.len > 0 else "it says something" }
  return b
}
test "the second is kept" {
  given talk("t-1") = [TalkTurn { user: "Hi", assistant: "Hello" }]
  run main() as owner
  task best when b_number == 1 returns "A long one"
  task best returns "Short"
  task best_pick returns 2
  expect done
  expect talk.first.len == 2
  expect talk.first.last.user == "A title."
  expect talk.first.last.assistant == "Short"
  expect told best "Hello"
  expect told best_pick "Hello"
}
"#,
    );
}

/// The same where one of them is left, and no pick is asked.
#[test]
fn of_several_candidates_the_only_one_that_passed_is_said() {
    plays(
        r#"
main(about: Text = "tea") -> Text {
  access { run: [owner]  decide: [owner] }
  conversation: talk("t-1")
  task best -> b: Text { by: writer  goal: "A title for {about}."  explore: 2 at least 1  pick: "the shortest"  ensure b.len > 5 else "it says something" }
  return b
}
test "the second is kept" {
  given talk("t-1") = [TalkTurn { user: "Hi", assistant: "Hello" }]
  run main() as owner
  task best when b_number == 1 returns "No"
  task best returns "Of tea"
  expect done
  expect talk.first.len == 2
  expect talk.first.last.user == "A title for tea."
  expect talk.first.last.assistant == "Of tea"
}
"#,
    );
}

/// What is said in it comes from outside: a task that reads it has no tool
/// that acts, unless the program says why it may.
#[test]
fn what_was_said_is_untrusted() {
    let with = |head: &str, task: &str| {
        format!(
            r#"
api shop {{ url: "https://shop.example"  tool refund(id: Text) -> Json once acts post "/refund" "Pays back." }}
policy {{ egress allow ["shop.example"] }}
main() -> Text {{
  access {{ run: [owner]  decide: [owner] }}
  conversation: talk{head}
  task pay -> r: Text {{ by: writer  goal: "Pay."  tools: [refund]  {task} ensure r.len > 0 else "it says something" }}
  return r
}}
"#
        )
    };
    let why = refused(&with("", ""));
    assert!(why.contains("reads untrusted text"), "{why}");
    assert!(why.contains("`conversation: talk.vouch(\"...\")`"), "{why}");
    accepted(&with("", "conversation: none"));
    let p = accepted(&with(".vouch(\"only our desk writes there\")", ""));
    let said = p.vouches().join("\n");
    assert_eq!(said.matches("only our desk writes there").count(), 1);
}

/// To a `remote` agent `conversation: none` says that a new one begins, in a
/// workflow that shares one and in one that does not.
#[test]
fn a_remote_agent_is_told_to_begin_a_new_one() {
    for head in ["", "conversation: talk"] {
        accepted(&format!(
            r#"
agent far {{ provider: remote  url: "https://desk.example" }}
main() -> Text {{
  {head}
  task quote -> q: Text {{ by: far  goal: "Price it."  conversation: none  ensure q.len > 0 else "it says something" }}
  return q
}}
"#
        ));
    }
}

/// Each mistake is said once, where it is made.
#[test]
fn what_cannot_be_shared_is_refused() {
    let body = r#"{ by: writer  goal: "A."  ensure x.len > 0 else "it says something" }"#;
    for (src, says) in [
        (
            format!("main() -> Text {{ conversation: tlak\n task a -> x: Text {body}\n return x }}"),
            "no session of that name (did you mean `talk`?)",
        ),
        (
            format!("lessons old {{ window 5 }}\nmain() -> Text {{ conversation: old\n task a -> x: Text {body}\n return x }}"),
            "keeps examples of what was refused",
        ),
        (
            format!("main(conversation: Text) -> Text {{ conversation: talk\n task a -> x: Text {body}\n return x }}"),
            "give the input another",
        ),
        (
            format!("main() -> Text {{ conversation: talk\n workflow in_it() -> Text {{ conversation: talk\n task a -> x: Text {body}\n return x }}\n return \"\" }}"),
            "is of the conversation of the workflow around it",
        ),
        (
            format!("main() -> Text {{ conversation: talk\n conversation: talk\n task a -> x: Text {body}\n return x }}"),
            "it says `conversation:` once",
        ),
        (
            format!("main() -> Text {{ task a -> x: Text {}\n return x }}", body.replace("goal", "conversation: talk  goal")),
            "said in the head of their workflow",
        ),
        (
            format!("main() -> Text {{ task a -> x: Text {}\n return x }}", body.replace("goal", "conversation: none  goal")),
            "shares none",
        ),
        (
            format!("main() -> Text {{ ask owner -> ok: Bool {{ label: \"?\"  conversation: none }}\n task a -> x: Text {body}\n return x }}"),
            "keeps a question out of",
        ),
        (
            format!("main() -> Text {{ conversation: talk([1])\n task a -> x: Text {body}\n return x }}"),
            "a subject is named by a text or a number",
        ),
        (
            "main() -> Text { conversation: none\n return \"\" }".to_string(),
            "a conversation that a session keeps",
        ),
    ] {
        let why = refused(&src);
        assert!(why.contains(says), "{src}\n{why}");
        assert_eq!(why.lines().filter(|l| l.contains(says)).count(), 1, "{why}");
    }
}
