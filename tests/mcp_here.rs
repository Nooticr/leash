//! `leash mcp`: a program's workflows as the tools of an assistant on this
//! machine, which starts the command and speaks to it on its input and
//! output, in both generations of the protocol.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

const SHOP: &str = r#"
use roles { owner, visitor }

workflow quote(item: Text, count: Int = 1) -> Money {
  expose "/quote" as visitor {
    describe: "Prices a number of items"
    key:      MCP_HERE_NEVER_SET
    mcp:      yes
  }
  access { run: [visitor, owner]  decide: [owner] }
  say "pricing {count} x {item}"
  return 7.00 EUR * count
}

workflow refund(order: Text) -> Text {
  expose "/refund" as visitor { describe: "Refunds an order"  key: MCP_HERE_NEVER_SET  mcp: yes }
  access { run: [visitor, owner]  decide: [visitor, owner] }
  ask visitor -> sure: Approval { label: "Refund it?"  show: order }
  return "refunded {order}"
}

workflow slow() -> Text {
  expose "/slow" as visitor { describe: "Takes its time"  open: yes  mcp: yes  wait: 2s }
  access { run: [visitor, owner]  decide: [owner] }
  wait 1h
  return "late"
}

workflow hidden() -> Text {
  expose "/hidden" as visitor { open: yes }
  access { run: [visitor, owner]  decide: [owner] }
  return "for others"
}
"#;

/// A folder of this test's own, with a program in it.
fn folder(name: &str, src: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("leash-mcp-here-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.leash"), src).unwrap();
    dir
}

/// The command as an assistant starts it: from elsewhere, its input and
/// output held.
struct Here {
    child: Child,
    input: Option<ChildStdin>,
    lines: Receiver<String>,
    asked: u64,
}

impl Here {
    fn start(program: &Path) -> Here {
        let mut child = Command::new(env!("CARGO_BIN_EXE_leash"))
            .arg("mcp")
            .arg(program)
            .current_dir(std::env::temp_dir())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        let (send, lines) = channel();
        std::thread::spawn(move || {
            for line in output.lines().map_while(Result::ok) {
                if send.send(line).is_err() {
                    break;
                }
            }
        });
        Here {
            input: child.stdin.take(),
            child,
            lines,
            asked: 0,
        }
    }

    fn write(&mut self, line: &str) {
        let input = self.input.as_mut().unwrap();
        input.write_all(format!("{line}\n").as_bytes()).unwrap();
        input.flush().unwrap();
    }

    fn read(&self) -> Value {
        let line = self.lines.recv_timeout(Duration::from_secs(20)).unwrap();
        // Nothing else is ever on the output.
        serde_json::from_str(&line).unwrap_or_else(|_| panic!("no message: {line}"))
    }

    fn ask(&mut self, method: &str, params: Value) -> Value {
        self.asked += 1;
        let id = self.asked;
        self.write(
            &json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string(),
        );
        let said = self.read();
        assert_eq!(said["id"], id, "{said}");
        said
    }

    /// The same, as those that greet nobody ask.
    fn ask_now(&mut self, method: &str, mut params: Value) -> Value {
        params["_meta"] = json!({
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientCapabilities": {"elicitation": {"form": {}}},
            "io.modelcontextprotocol/clientInfo": {"name": "desk", "version": "3"},
        });
        self.ask(method, params)
    }

    /// Its input ends: how it ended, how long it took, and what it logged.
    fn end(mut self) -> (Option<i32>, Duration, String) {
        drop(self.input.take());
        let from = Instant::now();
        let code = self.child.wait().unwrap().code();
        let mut log = String::new();
        let _ = self.child.stderr.take().unwrap().read_to_string(&mut log);
        (code, from.elapsed(), log)
    }
}

#[test]
fn an_assistant_starts_it_and_calls_its_tools() {
    let dir = folder("calls", SHOP);
    let mut here = Here::start(&dir);
    let hello = here.ask(
        "initialize",
        json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "desk", "version": "1"}}),
    );
    assert_eq!(hello["result"]["protocolVersion"], "2025-06-18");
    here.write(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#);
    let tools = here.ask("tools/list", json!({}));
    let names: Vec<&str> = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    // With no key: whoever started it is let in. Only what says `mcp: yes`.
    assert_eq!(
        names,
        [
            "quote",
            "refund",
            "slow",
            "run_look",
            "run_answer",
            "run_cancel"
        ]
    );
    let made = here.ask(
        "tools/call",
        json!({"name": "quote", "arguments": {"item": "cup", "count": 3}}),
    );
    let run = &made["result"]["structuredContent"];
    assert_eq!(run["state"], "done", "{made}");
    assert_eq!(run["result"]["money"], "21.00", "{made}");
    // The run is kept in the program's folder, wherever it was started from.
    let id = run["id"].as_str().unwrap();
    let journal = std::fs::read_to_string(dir.join(format!("runs/{id}.jsonl"))).unwrap();
    let first: Value = serde_json::from_str(journal.lines().next().unwrap()).unwrap();
    assert_eq!(first["data"]["origin"]["mcp"]["client"], "desk 1");
    // All its runs are the caller's to read again, `open` or not.
    let listed = here.ask("resources/list", json!({}));
    assert_eq!(listed["result"]["resources"].as_array().unwrap().len(), 1);
    let (code, took, log) = here.end();
    assert_eq!(code, Some(0), "{log}");
    assert!(took < Duration::from_secs(4), "{took:?}");
    assert!(
        log.contains("3 tool(s) on standard input and output"),
        "{log}"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_question_goes_to_its_user_and_is_there_at_the_next_start() {
    let dir = folder("asks", SHOP);
    let mut here = Here::start(&dir.join("main.leash"));
    let found = here.ask_now("server/discover", json!({}));
    assert_eq!(found["result"]["supportedVersions"], json!(["2026-07-28"]));
    let refund = json!({"name": "refund", "arguments": {"order": "A-1"}});
    let asked = here.ask_now("tools/call", refund.clone());
    let asked = &asked["result"];
    assert_eq!(asked["resultType"], "input_required", "{asked}");
    let run = asked["requestState"].as_str().unwrap().to_string();
    let which = asked["inputRequests"].as_object().unwrap().keys().next();
    let which = which.unwrap().clone();
    assert_eq!(here.end().0, Some(0));

    let mut here = Here::start(&dir);
    let look = json!({"name": "run_look", "arguments": {"id": run, "wait": 0}});
    let waits = here.ask("tools/call", look);
    let waits = &waits["result"]["structuredContent"];
    assert_eq!(waits["state"], "waiting", "{waits}");
    let mut again = refund;
    again["requestState"] = json!(run);
    again["inputResponses"] =
        json!({which: {"action": "accept", "content": {"answer": "approve"}}});
    let done = here.ask_now("tools/call", again);
    let done = &done["result"]["structuredContent"];
    assert_eq!(done["result"], "refunded A-1", "{done}");
    assert_eq!(here.end().0, Some(0));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_call_takes_its_time_and_one_given_up_is_not_answered() {
    let dir = folder("slow", SHOP);
    let mut here = Here::start(&dir);
    let slow = |id: u64| {
        json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": "slow"}})
            .to_string()
    };
    here.write(&slow(100));
    here.write(&slow(101));
    // What comes meanwhile is answered meanwhile.
    let from = Instant::now();
    assert!(here.ask("ping", json!({}))["result"].is_object());
    assert!(from.elapsed() < Duration::from_millis(1500));
    here.write(
        r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":100}}"#,
    );
    let said = here.read();
    assert_eq!(said["id"], 101, "{said}");
    // It waits on a time, not on a person: the run goes on by itself.
    let state = &said["result"]["structuredContent"]["state"];
    assert!(state == "running" || state == "waiting", "{said}");
    assert!(here.lines.recv_timeout(Duration::from_millis(800)).is_err());
    assert_eq!(here.end().0, Some(0));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn what_is_no_message_is_said_and_what_follows_is_read() {
    let dir = folder("wrong", SHOP);
    let mut here = Here::start(&dir);
    here.write("hello?");
    assert_eq!(here.read()["error"]["code"], -32700);
    here.write("");
    here.write(
        &json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {"_meta": {
            "io.modelcontextprotocol/protocolVersion": "2030-01-01"}}})
        .to_string(),
    );
    let old = here.read();
    assert_eq!(old["error"]["data"]["requested"], "2030-01-01", "{old}");
    assert_eq!(old["error"]["data"]["supported"][0], "2026-07-28");
    // Several at once, as one of the versions has it.
    here.write(
        &json!([
            {"jsonrpc": "2.0", "id": 5, "method": "ping"},
            {"jsonrpc": "2.0", "method": "notifications/initialized"},
            {"jsonrpc": "2.0", "id": 6, "method": "nothing/here"}
        ])
        .to_string(),
    );
    let both = here.read();
    assert_eq!(both.as_array().unwrap().len(), 2, "{both}");
    assert_eq!(both[1]["error"]["code"], -32601);
    assert_eq!(here.end().0, Some(0));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn asked_all_at_once_it_answers_then_ends() {
    let dir = folder("piped", SHOP);
    let mut here = Here::start(&dir);
    here.write(
        &json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": "quote", "arguments": {"item": "cup"}}})
        .to_string(),
    );
    drop(here.input.take());
    let said = here.read();
    assert_eq!(
        said["result"]["structuredContent"]["state"], "done",
        "{said}"
    );
    assert_eq!(here.child.wait().unwrap().code(), Some(0));
    // Several in one message are answered in one, before it ends too.
    let mut here = Here::start(&dir);
    let quote = |id: u64| {
        json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": {"name": "quote", "arguments": {"item": "cup"}}})
    };
    here.write(&json!([quote(1), quote(2)]).to_string());
    drop(here.input.take());
    assert_eq!(here.read().as_array().unwrap().len(), 2);
    assert_eq!(here.child.wait().unwrap().code(), Some(0));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_program_with_no_tool_says_what_makes_one() {
    let dir = folder(
        "none",
        &SHOP.replace("mcp: yes", "").replace("mcp:      yes", ""),
    );
    let here = Here::start(&dir);
    let (code, _, log) = here.end();
    assert_eq!(code, Some(1));
    assert!(log.contains("mcp: yes"), "{log}");
    std::fs::remove_dir_all(dir).unwrap();
}

/// Its model cannot write out a file's bytes: it names one of the program's
/// folder, and no other of the machine.
#[test]
fn an_assistant_names_a_file_of_the_programs_folder() {
    let src = r#"
use roles { owner, visitor }
workflow file(doc: File) -> File {
  expose "/file" as visitor { open: yes  mcp: yes }
  access { run: [visitor, owner]  decide: [owner] }
  return doc
}
"#;
    let dir = folder("files", src);
    std::fs::write(dir.join("a.txt"), "mine").unwrap();
    std::fs::write(dir.join(".env"), "K=secret").unwrap();
    let beside = dir.with_extension("secret");
    std::fs::write(&beside, "secret").unwrap();
    let mut here = Here::start(&dir);
    let tools = here.ask_now("tools/list", json!({}));
    let takes = &tools["result"]["tools"][0]["inputSchema"]["properties"]["doc"];
    assert_eq!(takes["type"], "string", "{tools}");
    let mut give = |doc: &str| {
        let call = json!({"name": "file", "arguments": {"doc": doc}});
        here.ask_now("tools/call", call)["result"].clone()
    };
    let v = give("a.txt");
    assert_eq!(v["structuredContent"]["result"], "a.txt", "{v}");
    assert!(v["structuredContent"]["files"].is_null(), "{v}");
    for (doc, why) in [
        (beside.to_str().unwrap(), "not in the program's folder"),
        ("/etc/hostname", "not in the program's folder"),
        (".env", "not in the program's folder"),
        ("b.txt", "there is no file"),
    ] {
        let v = give(doc);
        assert_eq!(v["isError"], true, "{v}");
        assert!(
            v["content"][0]["text"].as_str().unwrap().contains(why),
            "{v}"
        );
    }
    let _ = std::fs::remove_file(beside);
}
