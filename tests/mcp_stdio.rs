//! MCP servers started on this machine (`command:`), spoken to over their
//! standard input and output.

use leash::{Engine, Outcome, Program};
use serde_json::json;

/// A small MCP server, in Python: `shout` answers its text in capitals,
/// `where` answers the folder it runs in, `secret` the variable it was
/// handed (or "none"), `count` how many calls this one process has had.
const SERVER: &str = r#"
import json, os, sys
calls = 0
print("a banner, on the wrong stream", flush=True)
for line in sys.stdin:
    m = json.loads(line)
    if "id" not in m:
        continue
    calls += 1
    meth = m["method"]
    if meth == "initialize":
        r = {"protocolVersion": "2025-06-18", "capabilities": {}, "serverInfo": {"name": "t", "version": "0"}}
    elif meth == "tools/list":
        r = {"tools": [{"name": n, "description": "d " + n, "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}}} for n in ("shout", "where", "secret", "count")]}
    elif meth == "tools/call":
        a = m["params"]["arguments"]; n = m["params"]["name"]
        t = {"shout": lambda: a.get("text", "").upper(),
             "where": lambda: os.path.basename(os.getcwd()),
             "secret": lambda: os.environ.get("MY_TOKEN", "none") + "/" + os.environ.get("OTHER_TOKEN", "none"),
             "count": lambda: str(calls)}[n]()
        r = {"content": [{"type": "text", "text": t}], "isError": False}
    else:
        print(json.dumps({"jsonrpc": "2.0", "id": m["id"], "error": {"code": -32601, "message": "no"}}), flush=True)
        continue
    # A notification of its own first: passed over by the client.
    print(json.dumps({"jsonrpc": "2.0", "method": "notifications/message", "params": {"level": "info", "data": "x"}}), flush=True)
    print(json.dumps({"jsonrpc": "2.0", "id": m["id"], "result": r}), flush=True)
"#;

fn project(name: &str, main: &str) -> String {
    let dir = std::env::temp_dir().join(format!("leash-stdio-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("work")).unwrap();
    std::fs::write(dir.join("server.py"), SERVER).unwrap();
    std::fs::write(dir.join("work/server.py"), SERVER).unwrap();
    std::fs::write(dir.join("main.leash"), main).unwrap();
    dir.to_string_lossy().to_string()
}

fn journal(name: &str) -> String {
    let dir = std::env::temp_dir().join(format!("leash-stdio-j-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name);
    let _ = std::fs::remove_file(&p);
    p.to_string_lossy().to_string()
}

#[test]
fn a_server_started_here_answers_its_tools() {
    std::env::set_var("MY_TOKEN", "t1");
    std::env::set_var("OTHER_TOKEN", "t2");
    let dir = project(
        "answers",
        r#"
tools local {
  command: "python3"
  args: ["-I", "server.py"]
  env: [MY_TOKEN]
  root: "work"
  use: [shout, where, secret, count]
  timeout: 20s
}
use roles { owner }
workflow main() -> Text {
  call shout(text: "hi") -> a: Text
  call where() -> b: Text
  call secret() -> c: Text
  call count() -> d: Text
  return "{a} {b} {c} {d}"
}
"#,
    );
    let p = Program::load(&dir).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let r = Engine::live(&p)
        .journal(&journal("answers.jsonl"))
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap();
    let Outcome::Done(v) = r.outcome else {
        panic!("{:?}", r.outcome)
    };
    // One process for the whole run: greeted once, then four calls (the
    // greeting is its first request).
    assert_eq!(v, json!("HI work t1/none 5"), "{v}");
}

#[test]
fn a_server_that_fails_says_what_it_printed() {
    let dir = project(
        "fails",
        r#"
tools local {
  command: "python3"
  args: ["-c", "import sys; sys.stderr.write('cannot find the token\\n'); sys.exit(3)"]
  use: [shout]
}
use roles { owner }
workflow main() -> Text {
  call shout(text: "hi") -> a: Text
  return a
}
"#,
    );
    let p = Program::load(&dir).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let r = Engine::live(&p).journal(&journal("fails.jsonl")).run(
        None,
        &json!({}),
        &json!({}),
        "owner",
    );
    let text = format!("{r:?}");
    assert!(text.contains("cannot find the token"), "{text}");
}

#[test]
fn the_command_is_a_program_and_not_a_path() {
    for (body, says) in [
        (
            r#"command: "/usr/bin/python3""#,
            "name of a program on the PATH",
        ),
        (
            r#"command: "python3 server.py""#,
            "name of a program on the PATH",
        ),
        (
            r#"command: "python3" url: "https://x.example/mcp""#,
            "both `url` and `command`",
        ),
        (r#"args: ["x"]"#, "without `command`"),
        (r#"command: "python3" key: TOKEN"#, "not `key:`"),
    ] {
        let dir = project(
            "refused",
            &format!("tools local {{\n  {body}\n  use: [shout]\n}}\nuse roles {{ owner }}\nworkflow main() -> Text {{\n  call shout(text: \"a\") -> a: Text\n  return a\n}}\n"),
        );
        let Err(errs) = Program::load(&dir) else {
            panic!("accepted: {body}")
        };
        assert!(errs.join("\n").contains(says), "{body}: {errs:?}");
    }
}

#[test]
fn its_tools_are_locked_like_those_of_any_server() {
    let dir = project(
        "locked",
        r#"
tools local {
  command: "python3"
  args: ["-I", "server.py"]
  use: [shout]
}
use roles { owner }
workflow main() -> Text {
  call shout(text: "hi") -> a: Text
  return a
}
"#,
    );
    let p = Program::load(&dir).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let seen = leash::tools_lock::lock(&p).unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].description, "d shout");
}
