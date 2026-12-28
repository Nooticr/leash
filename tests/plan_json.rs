//! `leash plan --format json` and `leash status --format json`: a program's
//! workflows as a tree of steps, and a run drawn on that tree, as an editor
//! or a dashboard reads them.

use leash::host::{open_spec, Host, ToolCall, ToolSpec, Turn, TurnRequest};
use leash::{Engine, Program};
use serde_json::{json, Value};
use std::path::Path;
use std::process::Command;

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn leash(args: &[&str]) -> (i32, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(args)
        .current_dir(root())
        .output()
        .unwrap();
    (
        o.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&o.stdout).to_string(),
        String::from_utf8_lossy(&o.stderr).to_string(),
    )
}

fn json_of(args: &[&str]) -> Value {
    let (code, out, err) = leash(args);
    assert_eq!(code, 0, "leash {args:?}:\n{out}\n{err}");
    serde_json::from_str(&out).unwrap_or_else(|e| panic!("not JSON ({e}):\n{out}"))
}

/// Every node of a tree, the root's steps first, depth first.
fn nodes(steps: &Value) -> Vec<Value> {
    let mut out = vec![];
    for s in steps.as_array().unwrap() {
        out.push(s.clone());
        out.extend(nodes(&s["children"]));
    }
    out
}

fn find(steps: &Value, addr: &str, kind: &str) -> Value {
    nodes(steps)
        .into_iter()
        .find(|n| n["addr"] == addr && n["kind"] == kind)
        .unwrap_or_else(|| panic!("no {kind} at {addr} in {steps:#}"))
}

#[test]
fn the_text_of_plan_is_unchanged_and_json_is_asked_for() {
    let (code, text, _) = leash(&["plan", "examples/welcome"]);
    assert_eq!(code, 0);
    let (_, same, _) = leash(&["plan", "examples/welcome", "--format", "text"]);
    assert_eq!(text, same);
    assert!(text.starts_with("plan "), "{text}");
    assert!(text.contains("draft") && text.contains("ask"), "{text}");
    let (code, _, err) = leash(&["plan", "examples/welcome", "--format", "yaml"]);
    assert_ne!(code, 0);
    assert!(err.contains("`text` or `json`"), "{err}");
}

#[test]
fn plan_as_json_gives_each_step_its_kind_place_and_detail() {
    let p = json_of(&["plan", "examples/welcome", "--format", "json"]);
    let program = Program::load("examples/welcome").unwrap();
    assert_eq!(p["plan"], json!(program.plan));
    let w = &p["workflows"][0];
    assert_eq!(w["name"], "welcome");
    assert_eq!(w["kind"], "workflow");
    assert_eq!(w["addr"], "1");
    assert_eq!(w["default"], true);
    let file = w["file"].as_str().unwrap();
    assert_eq!(file.replace('\\', "/"), "examples/welcome/main.leash");
    assert_eq!(w["line"], 14);
    assert_eq!(w["agents"], json!(["writer"]));
    let draft = find(&w["steps"], "1.1", "task");
    assert_eq!(draft["name"], "draft");
    assert_eq!(draft["agent"], "writer");
    assert_eq!(draft["ensure"], 3);
    assert_eq!(draft["ensures"][1], "note.words >= 8");
    assert_eq!(draft["tools"], json!([]));
    assert_eq!(draft["line"], 21);
    assert_eq!(draft["children"], json!([]));
    let ok = find(&w["steps"], "1.2", "ask");
    assert_eq!(ok["role"], "owner");
    assert_eq!(ok["type"], "Approval");
    assert_eq!(ok["label"], "Send this note?");
    assert_eq!(ok["line"], 28);
}

#[test]
fn branches_are_under_their_if_each_with_what_decides_it() {
    let p = json_of(&["plan", "examples/triage", "--format", "json"]);
    let w = &p["workflows"][0];
    assert_eq!(w["name"], "main");
    let all = nodes(&w["steps"]);
    // `match` is read as `if`s, one per arm, each in the else of the one before.
    let arm = all.iter().find(|n| n["kind"] == "match arm").unwrap();
    assert_eq!(arm["condition"], "sorted.verdict is Answer(reply)");
    assert!(arm["seq"].is_u64());
    let branches = arm["children"].as_array().unwrap();
    assert_eq!(branches.len(), 2);
    assert_eq!(branches[0]["kind"], "branch");
    assert_eq!(branches[0]["name"], "sorted.verdict is Answer(reply)");
    assert_eq!(branches[1]["name"], "else");
    // The ask for a refund is two arms down, and says who decides.
    let go = find(&w["steps"], "1.2", "ask");
    assert_eq!(go["role"], "owner");
    assert!(nodes(&branches[1]["children"]).contains(&go));
    // A `--workflow` gives that one alone.
    let one = json_of(&[
        "plan",
        "examples/triage",
        "--workflow",
        "main",
        "--format",
        "json",
    ]);
    assert_eq!(one["workflows"].as_array().unwrap().len(), 1);
}

#[test]
fn every_kind_of_step_has_a_node() {
    let dir = std::env::temp_dir().join(format!("leash-plan-json-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("main.leash"),
        r#"
agent a { provider: http url: "http://agent.invalid" }
use roles { owner }
tools web { url: "http://127.0.0.1:9/mcp" use: [fetch] }
signal seen: Text

workflow main(items: List<Text>) -> Text {
  agent: a
  on fail { ask owner "help" { retry | abort } }
  call fetch(url: "x") -> page: Text
  for it in items {
    task one -> o: Text { goal: "{it} {page}" tools: [fetch] ensure o.len > 0 }
  }
  parallel {
    task left -> l: Text { goal: "l" ensure l.len > 0 }
    task right -> r: Text { goal: "r" ensure r.len > 0 }
  }
  repeat up to 3 until done == "yes" {
    task again -> done: Text { goal: "again" ensure done.len > 0 }
  }
  say "half way"
  emit seen("x")
  wait 1s
  return page
}
"#,
    )
    .unwrap();
    let d = dir.to_string_lossy().to_string();
    let p = json_of(&["plan", &d, "--format", "json"]);
    let all = nodes(&p["workflows"][0]["steps"]);
    let kinds: Vec<&str> = all.iter().map(|n| n["kind"].as_str().unwrap()).collect();
    for k in [
        "call", "for", "task", "parallel", "repeat", "say", "emit", "wait",
    ] {
        assert!(kinds.contains(&k), "no {k} in {kinds:?}");
    }
    let call = all.iter().find(|n| n["kind"] == "call").unwrap();
    assert_eq!(call["tool"], "fetch");
    let for_ = all.iter().find(|n| n["kind"] == "for").unwrap();
    assert_eq!(for_["children"][0]["addr"], "1.2[i]");
    assert_eq!(for_["children"][0]["tools"], json!(["fetch"]));
    let rep = all.iter().find(|n| n["kind"] == "repeat").unwrap();
    assert_eq!(rep["max"], 3);
    let file = Path::new(all[0]["file"].as_str().unwrap());
    assert_eq!(file.file_name().unwrap(), "main.leash");
}

/// Writes the welcome note: too long the first time, then right.
#[derive(Clone)]
struct Writer;

impl Host for Writer {
    fn turn(&mut self, req: &TurnRequest) -> Result<Turn, String> {
        let note = if req.attempt <= 1 {
            "Welcome Ana, we are so very glad, and so on, and so on, for far more than forty words, because this first draft does not know when to stop and keeps going well past the point where anyone would still be reading it at all."
        } else {
            "Welcome, Ana. Atelier Nord is glad you are here."
        };
        Ok(Turn {
            calls: vec![ToolCall {
                id: "s".into(),
                name: "submit".into(),
                args: json!({"note": note}),
            }],
            input_tokens: 120,
            output_tokens: 30,
            ..Default::default()
        })
    }
    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        open_spec(full)
    }
    fn tool(&mut self, _: &str, _: &Value) -> Result<Value, String> {
        Ok(json!(null))
    }
    fn judge(&mut self, _: &leash::ast::AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        Some(true)
    }
    fn handler(&mut self, _: &leash::Call) -> Result<(), String> {
        Ok(())
    }
}

fn welcome_run(name: &str) -> String {
    let dir = std::env::temp_dir().join(format!("leash-status-json-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let j = dir.join(name).to_string_lossy().to_string();
    let _ = std::fs::remove_file(&j);
    let p = Program::load("examples/welcome").unwrap();
    Engine::new(&p, Writer)
        .journal(&j)
        .run(
            None,
            &json!({"name": "Ana", "company": "Atelier Nord"}),
            &json!({}),
            "owner",
        )
        .unwrap();
    j
}

#[test]
fn status_as_json_says_what_each_step_did() {
    let j = welcome_run("waits.jsonl");
    // The text is as it was.
    let (code, text, _) = leash(&["status", &j, "--view", "lines"]);
    assert_eq!(code, 0);
    assert!(text.contains("run: waiting"), "{text}");
    let s = json_of(&["status", &j, "--format", "json"]);
    assert_eq!(s, leash::status(&j).unwrap());
    assert_eq!(s["state"], "waiting");
    assert!(s.get("graph").is_none(), "no program named, none here");
    let steps = s["steps"].as_array().unwrap();
    // Each says when it began, and when it ended only once it has.
    for x in steps {
        let began = x["started_at"].as_u64().expect("when it began");
        let over = matches!(x["state"].as_str(), Some("done" | "failed" | "cancelled"));
        assert_eq!(x["ended_at"].as_u64().is_some(), over, "{x}");
        assert!(x["ended_at"].as_u64().is_none_or(|e| e >= began), "{x}");
    }
    let draft = steps.iter().find(|x| x["addr"] == "1.1").unwrap();
    assert_eq!(draft["state"], "done");
    assert_eq!(draft["attempts"], 2);
    assert_eq!(draft["turns"], 2);
    assert_eq!(draft["input_tokens"], 240);
    assert_eq!(draft["output_tokens"], 60);
    assert!(draft["ms"].is_u64());
    assert_eq!(draft["agent"], "writer");
    assert_eq!(draft["model"], "claude-haiku-5-5");
    assert_eq!(
        draft["output"],
        "Welcome, Ana. Atelier Nord is glad you are here."
    );
    // Each check with its verdict, and the attempt it was made on.
    let ensures = draft["ensures"].as_array().unwrap();
    assert!(ensures
        .iter()
        .any(|e| e["passed"] == false && e["attempt"] == 1 && e["ensure"] == "note.words <= 40"));
    assert!(ensures
        .iter()
        .any(|e| e["passed"] == true && e["attempt"] == 2 && e["ensure"] == "note.words <= 40"));
    // The question open, on its step and in `pending`.
    let ok = steps.iter().find(|x| x["addr"] == "1.2").unwrap();
    assert_eq!(ok["state"], "waiting");
    assert_eq!(ok["asks"][0]["id"], s["pending"][0]["id"]);
    assert_eq!(ok["asks"][0]["roles"], json!(["owner"]));
}

/// A program calls a step by its name; people read its `label`.
#[test]
fn a_step_says_what_people_call_it() {
    let src = r#"
use roles { owner }
agent writer { provider: anthropic  model: "claude-haiku-5-5" }
main {
  agent: writer
  on fail { notify owner "no note"  abort }
  task clean -> note: Text { label: "Clean the data"  goal: "Tidy it"  ensure note.len > 0 }
}
"#;
    let dir = std::env::temp_dir().join(format!("leash-status-json-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let j = dir.join("label.jsonl").to_string_lossy().to_string();
    let _ = std::fs::remove_file(&j);
    let p = Program::parse(src).unwrap();
    Engine::new(&p, Writer)
        .journal(&j)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap();
    let s = leash::status(&j).unwrap();
    let step = |path: &str| {
        let steps = s["steps"].as_array().unwrap();
        steps.iter().find(|x| x["path"] == path).unwrap().clone()
    };
    assert_eq!(step("main/clean")["label"], "Clean the data");
    assert!(step("main").get("label").is_none());
}

#[test]
fn status_as_json_with_its_program_draws_the_whole_plan() {
    let j = welcome_run("graph.jsonl");
    let s = json_of(&["status", &j, "examples/welcome", "--format", "json"]);
    let g = &s["graph"];
    assert_eq!(g["kind"], "workflow");
    assert_eq!(g["name"], "welcome");
    assert_eq!(g["state"], "waiting");
    let draft = find(&g["steps"], "1.1", "task");
    assert_eq!(draft["state"], "done");
    assert_eq!(draft["attempts"], 2);
    assert_eq!(draft["ensure"], 3);
    assert_eq!(draft["line"], 21);
    assert!(draft["output"].as_str().unwrap().contains("Atelier Nord"));
    let ok = find(&g["steps"], "1.2", "ask");
    assert_eq!(ok["state"], "waiting");
    assert_eq!(ok["asks"][0]["roles"], json!(["owner"]));

    // Answered: the run ends, every step done.
    let (code, out, err) = leash(&["answer", &j, "1.2", "approve", "--as", "owner"]);
    assert_eq!(code, 0, "{out}{err}");
    let p = Program::load("examples/welcome").unwrap();
    Engine::new(&p, Writer)
        .journal(&j)
        .run(
            None,
            &json!({"name": "Ana", "company": "Atelier Nord"}),
            &json!({}),
            "owner",
        )
        .unwrap();
    let s = json_of(&["status", &j, "examples/welcome", "--format", "json"]);
    assert_eq!(s["state"], "done");
    assert_eq!(s["graph"]["state"], "done");
    assert_eq!(find(&s["graph"]["steps"], "1.2", "ask")["state"], "done");
}

#[test]
fn a_branch_not_taken_is_skipped_and_what_was_not_reached_is_not_played() {
    let tree = || -> Value {
        let p = Program::parse(
            r#"
agent a { provider: http url: "http://agent.invalid" }
use roles { owner }
workflow main(n: Int) -> Text {
  agent: a
  on fail { ask owner "help" { retry | abort } }
  if n > 1 {
    task big -> b: Text { goal: "big" ensure b.len > 0 }
  } else {
    task small -> s: Text { goal: "small" ensure s.len > 0 }
  }
  ask owner -> ok: Approval { label: "Fine?" }
  task last -> l: Text { goal: "last" ensure l.len > 0 }
  return l
}
"#,
        )
        .unwrap();
        leash::plan::tree(&p.file, p.workflow(Some("main")).unwrap()).json(&p.files)
    };
    let mut t = tree();
    let status = json!({
        "state": "waiting",
        "steps": [
            {"addr": "1", "path": "main", "state": "running"},
            {"addr": "1.1", "path": "main/big", "state": "done", "attempts": 1, "output": "B"},
            {"addr": "1.3", "path": "main/ok", "state": "waiting", "asks": [{"id": "1.3"}]},
        ],
        "branches": [{"addr": "1", "seq": 1, "taken": "then"}],
        "pending": [{"id": "1.3"}],
    });
    leash::plan::played(&mut t, &status, &[]);
    let kids = &t["children"];
    assert_eq!(t["state"], "waiting");
    let iff = find(kids, "1", "if");
    assert_eq!(iff["state"], "done");
    assert_eq!(iff["children"][0]["state"], "done");
    assert_eq!(iff["children"][1]["state"], "skipped");
    assert_eq!(find(kids, "1.1", "task")["output"], "B");
    assert_eq!(find(kids, "1.2", "task")["state"], "skipped");
    assert_eq!(find(kids, "1.3", "ask")["state"], "waiting");
    assert_eq!(find(kids, "1.3", "ask")["asks"][0]["id"], "1.3");
    assert_eq!(find(kids, "1.4", "task")["state"], "not played");
    // Nothing decided yet: both branches are still to come.
    let mut t = tree();
    leash::plan::played(
        &mut t,
        &json!({"state": "running", "steps": [], "branches": [], "pending": []}),
        &[],
    );
    assert_eq!(find(&t["children"], "1", "if")["state"], "not played");
    assert_eq!(find(&t["children"], "1.2", "task")["state"], "not played");
}

#[test]
fn a_step_in_a_loop_is_found_at_each_place_it_was_played() {
    assert!(leash::plan::same_place("1.2[i].1", "1.2[0].1"));
    assert!(leash::plan::same_place("1.2[i][j]", "1.2[10][3]"));
    assert!(!leash::plan::same_place("1.2[i].1", "1.2[0].2"));
    assert!(!leash::plan::same_place("1.2[i]", "1.2"));
    assert!(!leash::plan::same_place("1.2", "1.2[0]"));
    assert!(leash::plan::same_place("1.3", "1.3"));
}
