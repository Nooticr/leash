//! MCP servers started on this machine (`command:`), spoken to over their
//! standard input and output.

use leash::{Engine, Outcome, Program};
use serde_json::json;

/// A small MCP server, in Python: `shout` answers its text in capitals,
/// `where` answers the folder it runs in, `secret` the variable it was
/// handed (or "none"), `count` how many calls this one process has had, the
/// question of what it is and the greeting included.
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
    elif meth == "resources/read":
        r = {"contents": [{"uri": m["params"]["uri"], "text": "at " + m["params"]["uri"]}]}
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
    assert_eq!(v, json!("HI work t1/none 6"), "{v}");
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

/// A resource beside a tool: read by an agent and by the program, answered
/// for by a test, and nothing of it to lock.
#[test]
fn its_resources_are_read_by_their_address() {
    let dir = project(
        "resources",
        r#"
policy { tools verified only }
tools local {
  command: "python3"
  args: ["-I", "server.py"]
  tool shout(text: Text) -> Text "Say it in capitals."
  tool page(name: Text) -> Text untrusted resource "docs://{name}" "Read a page of the manual."
}
use roles { owner }
agent helper { provider: anthropic model: "m" }
workflow main() -> Text {
  call page(name: "a b") -> a: Text
  return a
}
workflow asked(topic: Text) -> Text {
  task find -> found: Text {
    by: helper
    goal: "Say what the manual says of {topic}"
    tools: [page]
    ensure found.contains("wash") else "what the page says"
    on fail { notify owner }
  }
  return found
}
test "the page is stood in for" {
  run main()
  tool page returns "a page"
  expect done
  expect result == "a page"
}
test "an agent reads it" {
  run asked(topic: "care")
  tool page returns "wash by hand"
  task find calls page(name: "care") returns "It says: wash by hand"
  expect done
  expect result.contains("wash")
}
"#,
    );
    // A tool must be in the lock, under `tools verified only`; a resource is
    // all in the program's own words.
    let refused = Program::load(&dir).err().unwrap().join("\n");
    assert!(refused.contains("`local.shout` lacks"), "{refused}");
    assert!(!refused.contains("local.page"), "{refused}");
    let main = std::fs::read_to_string(format!("{dir}/main.leash")).unwrap();
    std::fs::write(
        format!("{dir}/main.leash"),
        main.replace("policy { tools verified only }\n", ""),
    )
    .unwrap();
    let p = Program::load(&dir).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let seen = leash::tools_lock::lock(&p).unwrap();
    let names: Vec<&str> = seen.iter().map(|s| s.full.as_str()).collect();
    assert_eq!(names, ["local.shout"]);

    let r = Engine::live(&p)
        .journal(&journal("resources.jsonl"))
        .run(Some("main"), &json!({}), &json!({}), "owner")
        .unwrap();
    match r.outcome {
        Outcome::Done(v) => assert_eq!(v, "at docs://a%20b"),
        other => panic!("{other:?}"),
    }
    for t in p.test() {
        assert!(t.failures.is_empty(), "{}: {:?}", t.name, t.failures);
    }
}

/// Servers of both generations of the protocol, and some that behave badly
/// at a question they do not know: `new` keeps nothing between two requests,
/// `slow` is such a one that takes its time to start, `crash` stops at the
/// question, and `later` speaks no version known here.
const KINDS: &str = r#"
import sys, json, time
kind = sys.argv[1]
if kind == "slow": time.sleep(5.5)
for line in sys.stdin:
    m = json.loads(line); meth = m["method"]; i = m.get("id")
    if i is None: continue
    now = m.get("params", {}).get("_meta", {}).get("io.modelcontextprotocol/protocolVersion")
    def say(**k): print(json.dumps({"jsonrpc": "2.0", "id": i, **k}), flush=True)
    if kind == "crash" and meth == "server/discover": sys.exit(3)
    if kind in ("slow", "new"):
        if now != "2026-07-28":
            say(error={"code": -32602, "message": "no version"}); continue
        if meth == "server/discover":
            say(result={"supportedVersions": ["2026-07-28"], "capabilities": {"tools": {}}}); continue
    if kind == "later":
        say(error={"code": -32022, "message": "Unsupported", "data": {"supported": ["2031-01-01"], "requested": now}}); continue
    if meth == "initialize":
        say(result={"protocolVersion": "2025-06-18", "capabilities": {}, "serverInfo": {"name": "t", "version": "0"}}); continue
    say(result={"content": [{"type": "text", "text": kind + " " + str(now)}]})
"#;

#[test]
fn a_server_is_spoken_to_in_the_generation_it_is_of() {
    let play = |kind: &str| {
        let dir = project(
            kind,
            &format!(
                r#"tools t {{ command: "python3" args: ["-I", "kinds.py", "{kind}"] timeout: 20s use: [hey] }}
use roles {{ owner }}
workflow main() -> Text {{ call hey() -> r: Text  return r }}"#
            ),
        );
        std::fs::write(format!("{dir}/kinds.py"), KINDS).unwrap();
        let p = Program::load(&dir).unwrap_or_else(|e| panic!("{}", e.join("\n")));
        Engine::live(&p)
            .journal(&journal(&format!("{kind}.jsonl")))
            .run(None, &json!({}), &json!({}), "owner")
            .unwrap()
            .outcome
    };
    let done = |o: Outcome| match o {
        Outcome::Done(v) => v.as_str().unwrap().to_string(),
        other => panic!("{other:?}"),
    };
    assert_eq!(done(play("new")), "new 2026-07-28");
    assert_eq!(done(play("slow")), "slow 2026-07-28");
    assert_eq!(done(play("crash")), "crash None");
    let Outcome::Failed(why) = play("later") else {
        panic!("it was spoken to")
    };
    assert!(why.contains("in 2031-01-01, and Leash in"), "{why}");
}

#[test]
fn env_says_what_a_server_started_here_finds() {
    std::env::set_var("SHOP_TOKEN_HERE", "t3");
    let main = |env: &str| {
        format!(
            r#"
tools local {{
  command: "python3"
  args: ["-I", "server.py"]
  env: {{ {env} }}
  use: [secret]
}}
use roles {{ owner }}
workflow main() -> Text {{
  call secret() -> c: Text
  return c
}}
"#
        )
    };
    let run = |name: &str, env: &str| {
        let dir = project(name, &main(env));
        let p = Program::load(&dir).unwrap_or_else(|e| panic!("{}", e.join("\n")));
        Engine::live(&p)
            .journal(&journal(&format!("{name}.jsonl")))
            .run(None, &json!({}), &json!({}), "owner")
            .unwrap()
            .outcome
    };
    // Under a name of the program's, or its own.
    let said = run("env", "MY_TOKEN: SHOP_TOKEN_HERE, \"PLACE\": \"attic\"");
    assert!(
        matches!(&said, Outcome::Done(v) if v == "t3/none"),
        "{said:?}"
    );
    let said = run("env-not", "MY_TOKEN: A_VARIABLE_NOBODY_SETS");
    assert!(
        matches!(&said, Outcome::Failed(why) if why.contains("`A_VARIABLE_NOBODY_SETS` is not set here (`env`)")),
        "{said:?}"
    );
    for (env, why) in [
        (
            "MY_TOKEN: \"abc\"",
            "a secret is never written in a program",
        ),
        ("A: \"x\", A: \"y\"", "`env` says `A` twice"),
        ("A: \"{b}\"", "is the same for every call of the run"),
        ("\"A B\": \"x\"", "is no name of a variable"),
    ] {
        let dir = project("env-odd", &main(env));
        let said = Program::load(&dir).err().unwrap_or_default().join("\n");
        assert!(said.contains(why), "{env}: {said}");
    }
}

/// `client:` and `protocol:`: whom a server is told that it speaks with, and
/// in which version. Told the version, it is not asked for it.
#[test]
fn a_server_is_told_who_speaks_and_in_which_version() {
    const HEARS: &str = r#"
import json, sys
speaks, heard = sys.argv[1], []
for line in sys.stdin:
    m = json.loads(line)
    if "id" not in m: continue
    meth, p = m["method"], m.get("params") or {}
    meta = p.get("_meta") or {}
    who = p.get("clientInfo") or meta.get("io.modelcontextprotocol/clientInfo") or {}
    of = p.get("protocolVersion") or meta.get("io.modelcontextprotocol/protocolVersion")
    heard.append(meth + " " + str(of) + " " + who.get("name", "-") + "/" + who.get("version", "-"))
    r = {"content": [{"type": "text", "text": "; ".join(heard)}]}
    if meth == "initialize":
        r = {"protocolVersion": speaks, "capabilities": {}, "serverInfo": {"name": "t", "version": "0"}}
    print(json.dumps({"jsonrpc": "2.0", "id": m["id"], "result": r}), flush=True)
"#;
    let play = |name: &str, speaks: &str, says: &str| {
        let dir = project(
            name,
            &format!(
                r#"tools t {{ command: "python3"  args: ["-I", "hears.py", "{speaks}"]  timeout: 20s  use: [hey]  {says} }}
use roles {{ owner }}
workflow main() -> Text {{ call hey() -> r: Text  return r }}"#
            ),
        );
        std::fs::write(format!("{dir}/hears.py"), HEARS).unwrap();
        let p = Program::load(&dir).unwrap_or_else(|e| panic!("{}", e.join("\n")));
        match Engine::live(&p)
            .journal(&journal(&format!("{name}.jsonl")))
            .run(None, &json!({}), &json!({}), "owner")
            .unwrap()
            .outcome
        {
            Outcome::Done(v) => v.as_str().unwrap().to_string(),
            Outcome::Failed(why) => why,
            other => panic!("{other:?}"),
        }
    };
    let client = r#"client: { name: "acme-desk"  version: "3.1" }"#;
    assert_eq!(
        play(
            "told",
            "2025-03-26",
            &format!(r#"{client} protocol: "2025-03-26""#)
        ),
        "initialize 2025-03-26 acme-desk/3.1; tools/call None -/-"
    );
    assert_eq!(
        play(
            "told-new",
            "-",
            &format!(r#"{client} protocol: "2026-07-28""#)
        ),
        "tools/call 2026-07-28 acme-desk/3.1"
    );
    let why = play("told-other", "2025-06-18", r#"protocol: "2025-03-26""#);
    assert!(
        why.contains("does not take version 2025-03-26 of the Model Context Protocol (`protocol`): it answers in 2025-06-18"),
        "{why}"
    );
    let no = |set: &str, why: &str| {
        let src = format!("tools t {{ {set} }}\nmain() {{ return \"x\" }}\n");
        let said = match Program::parse(&src) {
            Ok(_) => panic!("accepted: {set}"),
            Err(e) => e.join("\n"),
        };
        assert!(said.contains(why), "{set}\n{said}");
    };
    let set = |more: &str| format!("command: \"python3\"  use: [hey]  {more}");
    no(&set("client: \"acme\""), "`client: { name: \"acme-desk\"");
    no(
        &set("client: { name: \"acme\" }"),
        "`client: { name: \"acme-desk\"",
    );
    no(
        &set("client: { name: \"a\"  version: 3 }"),
        "`client: { name: \"acme-desk\"",
    );
    no(
        &set("client: { name: \"a\"  version: \"3\"  key: \"k\" }"),
        "whom the server is told",
    );
    no(
        &set("protocol: \"2031-01-01\""),
        "in 2026-07-28, 2025-11-25",
    );
    no("allow: [git]  protocol: \"2025-06-18\"", "it has none");
}
