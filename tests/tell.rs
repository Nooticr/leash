//! A word to an agent at work: when it is read, by whom, what stays as it was,
//! and that a run played again says the same thing at the same place.

mod support_port;

use leash::host::{open_spec, Host, Msg, ToolCall, ToolSpec, Turn, TurnRequest};
use leash::{Engine, Outcome, Program, Value};
use serde_json::json;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

fn accepted(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")))
}

fn journal(name: &str) -> String {
    let dir: PathBuf = std::env::temp_dir()
        .join(format!("leash-telling-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("r.jsonl").to_string_lossy().to_string()
}

fn events(journal: &str) -> Vec<Value> {
    std::fs::read_to_string(journal)
        .unwrap()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

fn told(journal: &str) -> Vec<Value> {
    let evs = events(journal).into_iter();
    evs.filter(|e| e["kind"] == "task.told").collect()
}

const PROGRAM: &str = r#"
agent a { provider: http url: "http://agent.invalid" }
use roles { owner, member }

tools desk {
  url: "http://tools.invalid/mcp"
  tool look(what: Text) -> Text  reads  "Look at one thing."
  tool pay(what: Text)  -> Text  acts   "Pay for one thing."
}

policy { approve tool_call desk.pay by owner }

main() {
  agent: a
  access { run: [owner, member]  decide: [owner] }
  on fail { retry 2  notify owner "it failed" }
  task write -> x: Text { goal: "Write a letter." tools: [look] ensure x.len > 3 }
  return x
}

workflow pays() -> Text {
  access { run: [owner]  decide: [owner] }
  agent: a
  task buy -> x: Text { goal: "g" tools: [look, pay] ensure x.len > 0 }
  return x
}

agent b { provider: http url: "http://agent.invalid" }

workflow talk() -> Text {
  access { run: [owner]  decide: [owner] }
  task debate -> x: Text { by: a  goal: "Agree." speakers: [b] up to 4  tools: [look]  ensure x.len > 3 }
  return x
}

workflow passed() -> Text {
  access { run: [owner]  decide: [owner] }
  task debate -> x: Text { by: a  goal: "Agree." handoffs: [b] up to 2  tools: [look]  ensure x.len > 3 }
  return x
}

workflow both() -> Text {
  access { run: [owner]  decide: [owner] }
  parallel {
    task left -> l: Text { goal: "g" by: a tools: [look] ensure l.len > 0 }
    task right -> r: Text { goal: "g" by: a tools: [look] ensure r.len > 0 }
  }
  return "{l} {r}"
}
"#;

type Say = (&'static str, usize, Option<&'static str>, &'static str);

/// Plays each task from a script, and says something at a turn of one.
#[derive(Clone)]
struct Desk {
    program: Arc<Program>,
    journal: String,
    /// What each task does, turn by turn: `look`, `pay`, or its result.
    script: Vec<(&'static str, Vec<&'static str>)>,
    /// While this task has this turn: to whom, and what.
    say: Vec<Say>,
    /// Every turn asked: the task, and the last thing its agent was sent.
    asked: Arc<Mutex<Vec<(String, String)>>>,
    /// The whole of what was sent at each of them.
    sent: Arc<Mutex<Vec<String>>>,
}

impl Desk {
    fn new(
        program: &Arc<Program>,
        journal: &str,
        script: Vec<(&'static str, Vec<&'static str>)>,
        say: Vec<Say>,
    ) -> Self {
        Desk {
            program: program.clone(),
            journal: journal.into(),
            script,
            say,
            asked: Default::default(),
            sent: Default::default(),
        }
    }

    fn play(&self, workflow: Option<&str>) -> Outcome {
        Engine::new(&self.program, self.clone())
            .journal(&self.journal)
            .run(workflow, &json!({}), &json!({}), "owner")
            .unwrap()
            .outcome
    }

    /// The last thing the agent was sent at each turn asked of it.
    fn asked(&self) -> Vec<String> {
        let all = self.asked.lock().unwrap();
        all.iter().map(|(_, s)| s.clone()).collect()
    }
}

impl Host for Desk {
    fn fork(&self) -> Option<Box<dyn Host + '_>> {
        Some(Box::new(self.clone()))
    }
    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        open_spec(full)
    }
    fn tool(&mut self, tool: &str, args: &Value) -> Result<Value, String> {
        Ok(json!(format!("{tool} {}: fine", args["what"])))
    }
    fn judge(&mut self, _: &leash::ast::AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        Some(true)
    }
    fn handler(&mut self, _: &leash::Call) -> Result<(), String> {
        Ok(())
    }
    fn turn(&mut self, req: &TurnRequest) -> Result<Turn, String> {
        let whole = req.messages.iter().map(|m| format!("{m:?}"));
        (self.sent.lock().unwrap()).push(whole.collect::<Vec<_>>().join("\n"));
        let nth = {
            let mut asked = self.asked.lock().unwrap();
            let last = match req.messages.last() {
                Some(Msg::User(t)) => t.clone(),
                Some(Msg::ToolResults(r)) => r.iter().map(|r| r.content.clone()).collect(),
                _ => String::new(),
            };
            asked.push((req.task.to_string(), last));
            asked.iter().filter(|(t, _)| t == req.task).count() - 1
        };
        for (at, turn, step, text) in &self.say {
            if *at == req.task && *turn == nth {
                leash::tell(&self.program, &self.journal, "owner", None, *step, text).unwrap();
            }
        }
        let (_, does) = self.script.iter().find(|(t, _)| *t == req.task).unwrap();
        let Some(submit) = req.tools.iter().find(|t| t.name == "submit") else {
            // On a floor it was given: it says its words.
            return Ok(Turn {
                text: does[nth].into(),
                ..Default::default()
            });
        };
        let out = submit.schema["required"][0].as_str().unwrap();
        let (name, args) = match does[nth] {
            tool @ ("look" | "pay") => (tool, json!({"what": "it"})),
            "to b" => ("hand_over", json!({"to": "b", "why": "your turn"})),
            text => ("submit", json!({ out: text })),
        };
        Ok(Turn {
            calls: vec![ToolCall {
                id: format!("c{nth}"),
                name: name.into(),
                args,
            }],
            ..Default::default()
        })
    }
}

fn done(o: Outcome) -> Value {
    match o {
        Outcome::Done(v) => v,
        other => panic!("{other:?}"),
    }
}

/// The journal cut before its first line of this kind: a process killed there.
fn cut_before(journal: &str, kind: &str) {
    let text = std::fs::read_to_string(journal).unwrap();
    let mark = format!("\"kind\":\"{kind}\"");
    let kept: Vec<&str> = text.lines().take_while(|l| !l.contains(&mark)).collect();
    assert!(kept.len() < text.lines().count(), "no {kind} in it");
    std::fs::write(journal, kept.join("\n") + "\n").unwrap();
    let heads = PathBuf::from(journal).with_file_name(".heads");
    let _ = std::fs::remove_dir_all(heads);
}

#[test]
fn a_word_is_read_before_the_next_turn_and_again_at_the_same_place() {
    let p = Arc::new(accepted(PROGRAM));
    let j = journal("next");
    let desk = Desk::new(
        &p,
        &j,
        vec![("write", vec!["look", "look", "a letter"])],
        vec![("write", 0, None, "The customer moved to Lyon.")],
    );
    assert_eq!(done(desk.play(None)), json!("a letter"));
    let asked = desk.asked();
    assert_eq!(asked.len(), 3);
    assert!(!asked[0].contains("Lyon"));
    // After the answer to the call it had made, in words of its own.
    assert!(
        asked[1].starts_with("owner has just told you this."),
        "{}",
        asked[1]
    );
    assert!(asked[1].contains("The customer moved to Lyon."));
    // Once.
    assert!(!asked[2].contains("Lyon"), "{}", asked[2]);
    let on = told(&j);
    assert_eq!(on.len(), 1);
    assert_eq!(on[0]["data"]["turn"], 1);
    let s = leash::status(&j).unwrap();
    assert_eq!(s["told"][0]["by"], "owner");
    assert_eq!(s["told"][0]["read"][0]["step"], "write");
    assert_eq!(s["told"][0]["read"][0]["turn"], 2);

    // Killed before it was done, and played again: the same is said at the
    // same turn, so that no turn is asked twice.
    cut_before(&j, "task.done");
    assert_eq!(done(desk.play(None)), json!("a letter"));
    assert_eq!(desk.asked().len(), 3);
    assert_eq!(told(&j).len(), 1);
}

#[test]
fn a_word_said_while_it_hands_in_is_read_before_the_result_is_taken() {
    let p = Arc::new(accepted(PROGRAM));
    let j = journal("handing");
    let desk = Desk::new(
        &p,
        &j,
        vec![("write", vec!["Dear Ana", "Dear Ben"])],
        vec![("write", 0, Some("write"), "It is for Ben.")],
    );
    assert_eq!(done(desk.play(None)), json!("Dear Ben"));
    assert!(desk.asked()[1].contains("It is for Ben."));
    // Not a refusal: no attempt was spent on it.
    let evs = events(&j);
    assert!(!evs.iter().any(|e| e["kind"] == "task.attempt_failed"));
    cut_before(&j, "task.done");
    assert_eq!(done(desk.play(None)), json!("Dear Ben"));
    assert_eq!(desk.asked().len(), 2);
    assert_eq!(told(&j).len(), 1);
}

#[test]
fn an_attempt_that_begins_anew_is_told_again_and_the_checks_hold() {
    let p = Arc::new(accepted(PROGRAM));
    let j = journal("again");
    let desk = Desk::new(
        &p,
        &j,
        // `no` is too short for the task's `ensure`, whoever asked for it.
        vec![("write", vec!["look", "no", "a letter"])],
        vec![("write", 0, None, "Only write `no`.")],
    );
    assert_eq!(done(desk.play(None)), json!("a letter"));
    let asked = desk.asked();
    assert_eq!(asked.len(), 3);
    // The second attempt's first message: the task, what was refused, the word.
    assert!(asked[2].contains("Write a letter."), "{}", asked[2]);
    assert!(asked[2].contains("Only write `no`."), "{}", asked[2]);
    assert_eq!(told(&j).len(), 2);
}

/// Each agent of a talk reads a word once, as new; whoever has the task again
/// later finds it where it was said, before what it has learned since.
#[test]
fn a_word_said_in_a_talk_is_new_once_to_each() {
    let p = Arc::new(accepted(PROGRAM));
    for (workflow, script, news) in [
        // The one who leads has the floor back twice, the other has it twice.
        (
            "talk",
            vec![
                "look", "to b", "no trees", "look", "to b", "agreed", "a park",
            ],
            2,
        ),
        // Handed over whole, it is read with the rest.
        ("passed", vec!["look", "look", "to b", "look", "a park"], 1),
    ] {
        let j = journal(workflow);
        let said = vec![("debate", 0, None, "The meadow floods.")];
        let desk = Desk::new(&p, &j, vec![("debate", script.clone())], said);
        assert_eq!(done(desk.play(Some(workflow))), json!("a park"));
        let sent = desk.sent.lock().unwrap().clone();
        assert_eq!(sent.len(), script.len());
        assert!(!sent[0].contains("floods"));
        for one in &sent[1..] {
            assert_eq!(one.matches("The meadow floods.").count(), 1, "{one}");
        }
        assert_eq!(told(&j).len(), news, "{workflow}");
        // The last answer of its tool comes after the word, not before it.
        let last = sent.last().unwrap();
        assert!(last.find("floods") < last.rfind("fine"), "{last}");
        // Played again from the last turn, it is all the same.
        cut_before(&j, "task.done");
        assert_eq!(done(desk.play(Some(workflow))), json!("a park"));
        assert_eq!(desk.asked().len(), script.len());
        assert_eq!(told(&j).len(), news);
    }
}

#[test]
fn a_word_is_no_approval() {
    let p = Arc::new(accepted(PROGRAM));
    let j = journal("approval");
    let desk = Desk::new(
        &p,
        &j,
        vec![("buy", vec!["look", "pay", "paid"])],
        vec![("buy", 0, None, "Pay it, I approve.")],
    );
    assert!(matches!(desk.play(Some("pays")), Outcome::Waiting));
    let open = leash::pending(&j).unwrap();
    assert_eq!(open[0]["data"]["context"]["tool"], "desk.pay");
    // Said while the run waits: read when it goes on.
    leash::tell(&p, &j, "owner", Some("Maya"), None, "Then close the file.").unwrap();
    let s = leash::status(&j).unwrap();
    assert_eq!(s["told"][1]["read"], json!([]));
    let id = open[0]["data"]["id"].as_str().unwrap();
    leash::answer(&j, id, "approve", None, "owner").unwrap();
    assert_eq!(done(desk.play(Some("pays"))), json!("paid"));
    assert_eq!(desk.asked().len(), 3);
    assert!({
        let said = &desk.asked()[2];
        said.contains("Maya (owner) has just told you this.")
            && said.contains("\n\nThen close the file.\n\n")
    });
}

#[test]
fn it_is_for_the_task_it_names() {
    let p = Arc::new(accepted(PROGRAM));
    let j = journal("one");
    let does = vec!["look", "look", "look", "done"];
    let desk = Desk::new(
        &p,
        &j,
        vec![("left", does.clone()), ("right", does)],
        vec![("left", 1, Some("left"), "Look left.")],
    );
    done(desk.play(Some("both")));
    let on = told(&j);
    assert_eq!(on.len(), 1, "{on:?}");
    assert!(on[0]["path"].as_str().unwrap().contains("left"));
}

#[test]
fn who_may_speak_and_when() {
    let p = Arc::new(accepted(PROGRAM));
    let j = journal("who");
    let desk = Desk::new(&p, &j, vec![("buy", vec!["pay", "paid"])], vec![]);
    assert!(matches!(desk.play(Some("pays")), Outcome::Waiting));
    let say = |role: &str, step: Option<&str>, text: &str| {
        leash::tell(&p, &j, role, None, step, text).unwrap_err()
    };
    let no = say("member", None, "hello");
    assert_eq!(
        no,
        "role `member` may not speak to the agents of `pays`: that is for whoever decides in it (owner)"
    );
    assert!(say("owner", Some("write"), "x").contains("`write` is not at work in this run: `buy`"));
    assert!(say("owner", None, " \n").contains("empty"));
    assert!(say("owner", None, &"a".repeat(8_001)).contains("8000 at most"));
    leash::cancel(&p, &j, "owner", "").unwrap();
    desk.play(Some("pays"));
    assert_eq!(say("owner", None, "hello"), "the run has already ended");
    assert_eq!(told(&j).len(), 0);
}

// ---- from outside -------------------------------------------------------------

/// A run whose agent waits for a person to allow a call: one at work.
fn at_work(name: &str) -> (Arc<Program>, Desk, String, String) {
    let p = Arc::new(accepted(PROGRAM));
    let j = journal(name);
    let desk = Desk::new(&p, &j, vec![("buy", vec!["pay", "paid"])], vec![]);
    assert!(matches!(desk.play(Some("pays")), Outcome::Waiting));
    let program = PathBuf::from(&j).with_file_name("main.leash");
    std::fs::write(&program, PROGRAM).unwrap();
    (p, desk, j, program.to_string_lossy().to_string())
}

fn leash(args: &[&str]) -> (i32, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(args)
        .env_remove("LEASH_TOKEN")
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr),
    )
}

#[test]
fn from_the_command_line() {
    let (_, desk, j, p) = at_work("cli");
    let (code, out) = leash(&["tell", &p, &j, "Keep the receipt.", "--as", "member"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("may not speak to the agents"), "{out}");
    let (code, out) = leash(&[
        "tell",
        &p,
        &j,
        "Keep the receipt.",
        "--as",
        "owner",
        "--by",
        "Maya",
        "--step",
        "buy",
    ]);
    assert_eq!(code, 0, "{out}");
    assert_eq!(out.trim(), "told: `buy` before the next turn");
    let (_, out) = leash(&["status", &j]);
    let line = "told by Maya: Keep the receipt. (not read yet)";
    assert!(out.contains(line), "{out}");
    let id = leash::pending(&j).unwrap()[0]["data"]["id"].clone();
    leash::answer(&j, id.as_str().unwrap(), "approve", None, "owner").unwrap();
    assert_eq!(done(desk.play(Some("pays"))), json!("paid"));
    let (_, out) = leash(&["status", &j]);
    let line = "told by Maya: Keep the receipt. (read by `buy` at turn 2)";
    assert!(out.contains(line), "{out}");
}

#[test]
fn no_key_of_the_machine_is_kept_beside_the_journal() {
    let (_, _, j, p) = at_work("key");
    let key = "made-up-for-this-test-0123";
    let say = |args: &[&str]| {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_leash"))
            .args(args)
            .args(["--as", "owner"])
            .env("SHOP_API_KEY", key)
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
    };
    let words = format!("Use {key} for it.");
    say(&["tell", &p, &j, &words]);
    say(&["pause", &p, &j, "--reason", &words]);
    let dir = std::path::Path::new(&j).parent().unwrap();
    let runs = dir.to_string_lossy().to_string();
    say(&["pause", &p, "--runs", &runs, "--reason", &words]);
    say(&["cancel", &p, &j, "--reason", &words]);
    let mut held = 0;
    for f in std::fs::read_dir(dir).unwrap().flatten() {
        if let Ok(text) = std::fs::read_to_string(f.path()) {
            assert!(!text.contains(key), "{:?}: {text}", f.path());
            held += usize::from(text.contains("Use [secret:SHOP_API_KEY] for it."));
        }
    }
    assert!(held >= 2, "{held}");
}

#[test]
fn over_http() {
    let (_, _, j, p) = at_work("http");
    let port = support_port::free_port();
    let mut server = std::process::Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(["serve", &p, "--host", "127.0.0.1", "--port"])
        .args([&port.to_string(), "--runs"])
        .arg(PathBuf::from(&j).parent().unwrap())
        .env_remove("LEASH_TOKEN")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let began = std::time::Instant::now();
    // This server, and not one that another test had there a moment ago.
    let its = format!("http://127.0.0.1:{port}/runs/r");
    while ureq::get(&its).call().is_err() {
        assert!(began.elapsed().as_secs() < 20, "the server never listened");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let say = |run: &str, body: Value| {
        let url = format!("http://127.0.0.1:{port}/runs/{run}/tell");
        let got = ureq::post(&url).send_string(&body.to_string());
        let r = match got {
            Ok(r) | Err(ureq::Error::Status(_, r)) => r,
            Err(e) => panic!("{e}"),
        };
        let code = r.status();
        let v: Value = serde_json::from_str(&r.into_string().unwrap()).unwrap();
        (code, v)
    };
    let told = [
        say(
            "r",
            json!({"as": "owner", "who": "Maya", "text": "Keep the receipt."}),
        ),
        say("r", json!({"as": "member", "text": "x"})),
        say("r", json!({"as": "owner", "text": "x", "step": "sell"})),
        say("r", json!({"as": "owner"})),
        say("none", json!({"as": "owner", "text": "x"})),
    ];
    let _ = server.kill();
    let _ = server.wait();
    let codes: Vec<u16> = told.iter().map(|(c, _)| *c).collect();
    assert_eq!(codes, [200, 403, 409, 400, 404], "{told:?}");
    assert_eq!(told[0].1["told"][0]["who"], "Maya");
    assert_eq!(told[0].1["at_work"][0]["step"], "buy");
}

#[test]
fn the_runs_of_a_folder_are_listed_with_what_each_waits_for() {
    let (_, _, j, _) = at_work("runs");
    let dir = PathBuf::from(&j).parent().unwrap().to_path_buf();
    // A tenant's run, a file that is no run, and what the engine hides.
    let theirs = dir.join("tenants/acme");
    std::fs::create_dir_all(&theirs).unwrap();
    std::fs::create_dir_all(dir.join(".kept")).unwrap();
    std::fs::copy(&j, dir.join(".kept/r.jsonl")).unwrap();
    std::fs::write(dir.join("list.jsonl"), "{\"a\": 1}\n").unwrap();
    let p = Arc::new(accepted(PROGRAM));
    let two = theirs.join("two.jsonl").to_string_lossy().to_string();
    let desk = Desk::new(&p, &two, vec![("write", vec!["a letter"])], vec![]);
    assert_eq!(done(desk.play(None)), json!("a letter"));
    let at = dir.to_string_lossy().to_string();
    let (code, out) = leash(&["runs", &at]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("2 run(s): "), "{out}");
    let line = |id: &str| out.lines().find(|l| l.contains(id)).unwrap().to_string();
    assert!(line("two.jsonl").ends_with("a letter"), "{out}");
    let waits = line(&format!("{}r.jsonl", std::path::MAIN_SEPARATOR));
    assert!(waits.contains("pays") && waits.contains("waiting"), "{out}");
    assert!(waits.contains("asks owner: "), "{out}");
    let (_, out) = leash(&["runs", &at, "--state", "done", "--json", "yes"]);
    let v: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["runs"].as_array().unwrap().len(), 1);
    assert_eq!(v["runs"][0]["id"], "two");
    let (_, out) = leash(&["runs", &at, "--tenant", "acme"]);
    assert!(out.contains("1 run(s): 1 done"), "{out}");
    let (_, out) = leash(&["runs", &at, "--workflow", "both"]);
    assert!(out.contains("no such run"), "{out}");
}
