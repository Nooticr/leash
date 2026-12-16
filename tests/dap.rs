//! `leash dap`, driven over its standard input and output with the
//! messages of the Debug Adapter Protocol, as an editor drives it.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

/// A program with a workflow it runs, an `if`, and a test that plays it.
const PROGRAM: &str = r#"agent writer { provider: http url: "http://agent.invalid" }
use roles { owner }

workflow polish(text: Text) -> Text {
  agent: writer
  on fail { retry 1  notify owner "x"  abort }
  task tidy -> clean: Text {
    goal: "Tidy {text}"
    ensure clean.len > 0
  }
  return clean
}

workflow main(name: Text) -> Text {
  agent: writer
  on fail { retry 1  notify owner "x"  abort }
  let greeting = "Hello {name}"
  task draft -> note: Text {
    goal: "{greeting}: a note for {name}"
    ensure note.contains(name) else "the note names the person"
  }
  run polish(text: note) -> tidy
  if name == "Ana" {
    let shout = "{tidy}!"
    say "{shout}"
  }
  ensure tidy.len > 3
  return tidy
}

test "plays" {
  run main(name: "Ana") as owner
  task draft returns "no name here" then returns "Dear Ana"
  task tidy returns "Dear Ana."
  expect done
}
"#;

fn scratch(name: &str, src: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("leash-dap-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.leash"), src).unwrap();
    std::fs::canonicalize(&dir).unwrap()
}

struct Dap {
    child: Child,
    input: ChildStdin,
    got: Receiver<Value>,
    seq: i64,
    /// What the run printed, as output events.
    said: String,
    /// Events read while waiting for a response, not yet looked at.
    pending: Vec<Value>,
}

impl Dap {
    fn start() -> Dap {
        let mut child = Command::new(env!("CARGO_BIN_EXE_leash"))
            .arg("dap")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap();
        let input = child.stdin.take().unwrap();
        let mut out = BufReader::new(child.stdout.take().unwrap());
        let (tx, got) = channel();
        std::thread::spawn(move || loop {
            let mut length = 0;
            loop {
                let mut line = String::new();
                if out.read_line(&mut line).unwrap_or(0) == 0 {
                    return;
                }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap();
                }
                if line.trim().is_empty() {
                    break;
                }
            }
            let mut body = vec![0u8; length];
            out.read_exact(&mut body).unwrap();
            if tx.send(serde_json::from_slice(&body).unwrap()).is_err() {
                return;
            }
        });
        let mut dap = Dap {
            child,
            input,
            got,
            seq: 0,
            said: String::new(),
            pending: vec![],
        };
        let caps = dap.ask(
            "initialize",
            json!({"adapterID": "leash", "linesStartAt1": true}),
        );
        assert_eq!(caps["supportsConfigurationDoneRequest"], true, "{caps}");
        assert_eq!(caps["supportsStepBack"], false);
        let filters: Vec<&str> = caps["exceptionBreakpointFilters"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["filter"].as_str().unwrap())
            .collect();
        assert_eq!(filters, ["ensure", "task"]);
        dap
    }

    fn send(&mut self, command: &str, arguments: Value) -> i64 {
        self.seq += 1;
        let body =
            json!({"seq": self.seq, "type": "request", "command": command, "arguments": arguments})
                .to_string();
        write!(self.input, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        self.input.flush().unwrap();
        self.seq
    }

    /// The next message the test cares for: output is kept aside.
    fn next(&mut self) -> Value {
        loop {
            let m = self
                .got
                .recv_timeout(Duration::from_secs(60))
                .unwrap_or_else(|_| panic!("nothing from the debugger; it said:\n{}", self.said));
            if m["event"] == "output" {
                self.said
                    .push_str(m["body"]["output"].as_str().unwrap_or(""));
                continue;
            }
            return m;
        }
    }

    /// A request answered: its body, or a panic with its message.
    fn ask(&mut self, command: &str, arguments: Value) -> Value {
        let r = self.answer(command, arguments);
        assert_eq!(r["success"], true, "{command}: {r}");
        r["body"].clone()
    }

    /// A request's whole response, whether it succeeded or not. Events met
    /// on the way are kept for `event`.
    fn answer(&mut self, command: &str, arguments: Value) -> Value {
        let n = self.send(command, arguments);
        let mut kept = vec![];
        loop {
            let m = self.next();
            if m["type"] == "response" && m["request_seq"] == n {
                for k in kept.into_iter().rev() {
                    self.pending.push(k);
                }
                return m;
            }
            kept.push(m);
        }
    }

    fn event(&mut self, name: &str) -> Value {
        loop {
            let m = match self.pending.pop() {
                Some(m) => m,
                None => self.next(),
            };
            if m["event"] == name {
                return m["body"].clone();
            }
            assert!(
                m["event"] != "terminated" || name == "terminated",
                "the run ended while waiting for {name}; it said:\n{}",
                self.said
            );
        }
    }

    fn launch(
        &mut self,
        args: Value,
        breakpoints: &[(&Path, Value)],
        filters: &[&str],
    ) -> Vec<Value> {
        self.ask("launch", args);
        self.event("initialized");
        let mut set = vec![];
        for (file, bps) in breakpoints {
            let b = self.ask(
                "setBreakpoints",
                json!({"source": {"path": file}, "breakpoints": bps}),
            );
            set.extend(b["breakpoints"].as_array().unwrap().clone());
        }
        self.ask("setExceptionBreakpoints", json!({"filters": filters}));
        self.ask("configurationDone", json!({}));
        set
    }

    /// Where the run stopped: the reason, and the frames (name, line).
    fn stopped(&mut self) -> (Value, Vec<(String, u64)>) {
        let e = self.event("stopped");
        let st = self.ask("stackTrace", json!({"threadId": 1}));
        let frames = st["stackFrames"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| {
                (
                    f["name"].as_str().unwrap().to_string(),
                    f["line"].as_u64().unwrap(),
                )
            })
            .collect();
        (e, frames)
    }

    fn locals(&mut self) -> Vec<(String, String)> {
        let scopes = self.ask("scopes", json!({"frameId": 1}));
        let r = scopes["scopes"][0]["variablesReference"].clone();
        let v = self.ask("variables", json!({"variablesReference": r}));
        v["variables"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| {
                (
                    x["name"].as_str().unwrap().to_string(),
                    x["value"].as_str().unwrap().to_string(),
                )
            })
            .collect()
    }

    fn go(&mut self, how: &str) {
        self.ask(how, json!({"threadId": 1}));
    }

    fn end(mut self) -> (i64, String) {
        let code = self.event("exited")["exitCode"].as_i64().unwrap();
        self.event("terminated");
        self.ask("disconnect", json!({}));
        let _ = self.child.wait();
        (code, self.said)
    }
}

fn names(frames: &[(String, u64)]) -> Vec<&str> {
    frames.iter().map(|(n, _)| n.as_str()).collect()
}

/// A test played step by step: a breakpoint on a task, the stack and the
/// values there, a failed `ensure` stopped on, then next, into the workflow
/// a step runs, out of it, into an `if`, and to the end.
#[test]
fn a_test_is_played_step_by_step() {
    let dir = scratch("steps", PROGRAM);
    let file = dir.join("main.leash");
    let mut dap = Dap::start();
    let set = dap.launch(
        json!({"program": dir, "test": "plays"}),
        &[(&file, json!([{"line": 18}]))],
        &["ensure"],
    );
    assert_eq!(set[0]["verified"], true, "{set:?}");
    assert_eq!(set[0]["line"], 18);

    let (e, frames) = dap.stopped();
    assert_eq!(e["reason"], "breakpoint", "{e}");
    assert_eq!(frames[0], ("task draft".to_string(), 18));
    assert_eq!(names(&frames), ["task draft", "workflow main"]);
    let locals = dap.locals();
    assert!(
        locals.contains(&("name".into(), "\"Ana\"".into())),
        "{locals:?}"
    );
    assert!(
        locals.contains(&("greeting".into(), "\"Hello Ana\"".into())),
        "{locals:?}"
    );
    assert!(!locals.iter().any(|(n, _)| n == "note"), "{locals:?}");
    let v = dap.ask(
        "evaluate",
        json!({"expression": "greeting.len + 1", "context": "repl"}),
    );
    assert_eq!(v["result"], "10");

    // The first answer does not name the person: the `ensure` stops it.
    dap.go("next");
    let (e, frames) = dap.stopped();
    assert_eq!(e["reason"], "exception", "{e}");
    assert!(
        e["text"].as_str().unwrap().contains("note.contains(name)"),
        "{e}"
    );
    assert_eq!(frames[0].1, 18);
    let info = dap.ask("exceptionInfo", json!({"threadId": 1}));
    assert_eq!(info["exceptionId"], "ensure failed");

    // Tried again, it passes: the next step at this depth is the `run`.
    dap.go("next");
    let (e, frames) = dap.stopped();
    assert_eq!(e["reason"], "step", "{e}");
    assert_eq!(frames[0], ("run polish".to_string(), 22));
    let locals = dap.locals();
    assert!(
        locals.contains(&("note".into(), "\"Dear Ana\"".into())),
        "{locals:?}"
    );

    // Into the workflow it runs.
    dap.go("stepIn");
    let (_, frames) = dap.stopped();
    assert_eq!(
        names(&frames),
        ["task tidy", "workflow polish", "workflow main"]
    );
    assert_eq!(frames[0].1, 7);
    assert_eq!(frames[2].1, 22);
    let locals = dap.locals();
    assert!(
        locals.contains(&("text".into(), "\"Dear Ana\"".into())),
        "{locals:?}"
    );

    // Out of it: the `if` after the `run`.
    dap.go("stepOut");
    let (_, frames) = dap.stopped();
    assert_eq!(frames[0], ("if name == \"Ana\"".to_string(), 23));
    let locals = dap.locals();
    assert!(
        locals.contains(&("tidy".into(), "\"Dear Ana.\"".into())),
        "{locals:?}"
    );

    // Into its block, a step at a time.
    dap.go("stepIn");
    let (_, frames) = dap.stopped();
    assert_eq!(
        names(&frames),
        ["let shout", "if name == \"Ana\"", "workflow main"]
    );
    assert_eq!(frames[0].1, 24);
    dap.go("next");
    let (_, frames) = dap.stopped();
    assert_eq!(frames[0], ("say".to_string(), 25));
    let locals = dap.locals();
    assert!(
        locals.contains(&("shout".into(), "\"Dear Ana.!\"".into())),
        "{locals:?}"
    );
    dap.go("stepOut");
    let (_, frames) = dap.stopped();
    assert_eq!(frames[0], ("ensure tidy.len > 3".to_string(), 27));

    dap.go("continue");
    let (code, said) = dap.end();
    assert_eq!(code, 0, "{said}");
    assert!(said.contains("run.done"), "{said}");
    assert!(said.contains("test \"plays\" passed"), "{said}");
}

/// A breakpoint where no step is, or after the last step of a workflow, is
/// not verified and says why; one on a blank line inside a workflow stops at
/// the next step; one with a condition stops only where it holds.
#[test]
fn breakpoints_are_put_on_steps_or_refused() {
    let dir = scratch("where", PROGRAM);
    let file = dir.join("main.leash");
    let mut dap = Dap::start();
    let set = dap.launch(
        json!({"program": dir.join("main.leash"), "test": "plays"}),
        &[(
            &file,
            json!([
                {"line": 1},
                {"line": 33},
                {"line": 16},
                {"line": 22, "condition": "note == \"no name here\""},
                {"line": 23, "condition": "tidy == \"Dear Ana.\""}
            ]),
        )],
        &[],
    );
    assert_eq!(set[0]["verified"], false, "{set:?}");
    assert!(
        set[0]["message"]
            .as_str()
            .unwrap()
            .contains("no workflow here"),
        "{set:?}"
    );
    assert_eq!(set[1]["verified"], false, "{set:?}");
    assert!(
        set[1]["message"]
            .as_str()
            .unwrap()
            .contains("no step of `main`"),
        "{set:?}"
    );
    // Line 16 is the workflow's `on fail`: the next step is the `let`.
    assert_eq!(set[2]["verified"], true);
    assert_eq!(set[2]["line"], 17);
    let (e, frames) = dap.stopped();
    assert_eq!(e["reason"], "breakpoint");
    assert_eq!(frames[0], ("let greeting".to_string(), 17));
    // The `run` is passed by: its condition does not hold there.
    dap.go("continue");
    let (_, frames) = dap.stopped();
    assert_eq!(frames[0].1, 23);
    dap.go("continue");
    let (code, said) = dap.end();
    assert_eq!(code, 0, "{said}");
}

/// A test that fails says so, and ends with exit code 1; with the filter
/// on, a failed attempt of a task stops the run.
#[test]
fn a_failed_attempt_stops_the_run_and_a_failed_test_says_so() {
    let src = PROGRAM.replace(
        "task draft returns \"no name here\" then returns \"Dear Ana\"",
        "task draft returns \"no name here\"",
    );
    let dir = scratch("fails", &src);
    let mut dap = Dap::start();
    dap.launch(json!({"program": dir, "test": "plays"}), &[], &["task"]);
    let (e, frames) = dap.stopped();
    assert_eq!(e["reason"], "exception");
    assert_eq!(e["description"], "task failed");
    assert!(e["text"].as_str().unwrap().contains("attempt 1"), "{e}");
    assert_eq!(frames[0].0, "task draft");
    dap.go("continue");
    let (e, _) = dap.stopped();
    assert!(e["text"].as_str().unwrap().contains("attempt 2"), "{e}");
    dap.go("continue");
    let (code, said) = dap.end();
    assert_eq!(code, 1, "{said}");
    assert!(said.contains("test \"plays\" failed"), "{said}");
}

/// Launched at a test that is not there, or a program the compiler refuses:
/// the launch is refused, and says what is there.
#[test]
fn a_launch_names_what_is_wrong() {
    let dir = scratch("wrong", PROGRAM);
    let mut dap = Dap::start();
    let r = dap.answer("launch", json!({"program": dir, "test": "nope"}));
    assert_eq!(r["success"], false);
    assert!(
        r["message"]
            .as_str()
            .unwrap()
            .contains("Its tests: \"plays\""),
        "{r}"
    );
    dap.event("terminated");
    let bad = scratch("bad", "workflow main( -> Text {");
    let mut dap = Dap::start();
    let r = dap.answer("launch", json!({"program": bad}));
    assert_eq!(r["success"], false);
    assert!(
        r["message"]
            .as_str()
            .unwrap()
            .contains("the compiler refuses it"),
        "{r}"
    );
}

/// A model that speaks the chat protocol and says the same each time.
fn model(content: &str) -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!(
        "http://127.0.0.1:{}/v1",
        listener.local_addr().unwrap().port()
    );
    let content = content.to_string();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(&stream);
            let mut length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap();
                }
                if line.trim().is_empty() {
                    break;
                }
            }
            let mut body = vec![0u8; length];
            reader.read_exact(&mut body).unwrap();
            let reply = json!({
                "choices": [{"message": {"role": "assistant", "content": content}}],
                "usage": {"prompt_tokens": 10, "completion_tokens": 5}
            })
            .to_string();
            let mut out = &stream;
            write!(out, "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}", reply.len()).unwrap();
        }
    });
    url
}

/// A run, not a test: its model is reached, and where it asks a person the
/// debugger stops and says who is asked what; the answer is given from the
/// debug console, and the run goes on to its end on its journal.
#[test]
fn a_run_stops_at_a_question_and_is_answered_from_the_console() {
    let url = model(&json!({"note": "Welcome, Ana. We are glad you are here."}).to_string());
    let src = format!(
        r#"agent writer {{ provider: openai url: "{url}" model: "tiny" tool_calls: json }}
use roles {{ owner }}

workflow welcome(name: Text) -> Text {{
  agent: writer
  on fail {{ retry 1  notify owner "x"  abort }}
  task draft -> note: Text {{
    goal: "A welcome note for {{name}}"
    ensure note.contains(name)
  }}
  ask owner -> ok: Approval {{ label: "Send this note?" show: note }}
  return note
}}
"#
    );
    let dir = scratch("run", &src);
    let file = dir.join("main.leash");
    let journal = dir.join("runs").join("r.jsonl");
    std::fs::create_dir_all(journal.parent().unwrap()).unwrap();
    let mut dap = Dap::start();
    dap.launch(
        json!({"program": dir, "inputs": {"name": "Ana"}, "as": "owner", "journal": journal}),
        &[(&file, json!([{"line": 11}]))],
        &[],
    );
    // An answer before any question is refused.
    let (e, frames) = dap.stopped();
    assert_eq!(e["reason"], "breakpoint");
    assert_eq!(frames[0], ("ask owner -> ok".to_string(), 11));
    let r = dap.answer(
        "evaluate",
        json!({"expression": "answer approve", "context": "repl"}),
    );
    assert_eq!(r["success"], false);
    let v = dap.ask("evaluate", json!({"expression": "note", "context": "repl"}));
    assert_eq!(v["result"], "\"Welcome, Ana. We are glad you are here.\"");

    dap.go("continue");
    let (e, frames) = dap.stopped();
    assert_eq!(e["reason"], "pause", "{e}");
    assert_eq!(
        e["description"], "waiting for owner: Send this note?",
        "{e}"
    );
    assert_eq!(frames[0].1, 11);
    let r = dap.answer(
        "evaluate",
        json!({"expression": "answer maybe", "context": "repl"}),
    );
    assert_eq!(r["success"], false);
    assert!(
        r["message"].as_str().unwrap().contains("answer approve"),
        "{r}"
    );
    let v = dap.ask(
        "evaluate",
        json!({"expression": "answer approve", "context": "repl"}),
    );
    assert!(
        v["result"]
            .as_str()
            .unwrap()
            .contains("owner answered `approve`"),
        "{v}"
    );
    dap.go("continue");
    let (code, said) = dap.end();
    assert_eq!(code, 0, "{said}");
    assert!(said.contains("done: Welcome, Ana."), "{said}");
    let text = std::fs::read_to_string(&journal).unwrap();
    assert!(text.contains("\"run.done\""), "{text}");
}
