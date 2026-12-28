//! `stdin:`, `env:` and `args:` of a program or a script, and an answer with
//! all that came back: `call sh(...) -> r: ProcessReply`.

use leash::Program;
#[cfg(unix)]
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::process::{Command, Stdio};

fn program(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("{}", e.join("\n")))
}

fn all_pass(src: &str) {
    let p = program(src);
    let all = p.test();
    assert!(!all.is_empty());
    for r in all {
        let said = r.failures.join("\n");
        assert!(r.failures.is_empty(), "\"{}\":\n{said}", r.name);
    }
}

fn refused(src: &str, why: &str) {
    let errs = match Program::parse(src) {
        Ok(_) => panic!("accepted, and `{why}` was expected"),
        Err(e) => e.join("\n"),
    };
    assert!(errs.contains(why), "{errs}");
}

#[cfg(unix)]
fn folder(name: &str, src: &str) -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!("leash-reply-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("main.leash"), src).unwrap();
    d
}

/// What the run gave, or its error output.
#[cfg(unix)]
fn run(dir: &Path) -> Result<String, String> {
    let mut c = Command::new(env!("CARGO_BIN_EXE_leash"));
    c.args(["run", ".", "--as", "owner"]).current_dir(dir);
    c.env("GREETING", "from the machine");
    let out = c.stdin(Stdio::null()).output().unwrap();
    let said = String::from_utf8_lossy(&out.stdout).trim().to_string();
    match out.status.success() {
        true => Ok(said),
        false => Err(said + &String::from_utf8_lossy(&out.stderr)),
    }
}

#[cfg(unix)]
#[test]
fn a_program_is_given_its_input_and_variables_and_gives_all_back() {
    let d = folder(
        "programs",
        r#"
use roles { owner }
tools box { allow: [sh, cat, sort]  env: [GREETING] }
main() -> List<Text> {
  call sort(args: ["-r"], stdin: "a\nb\n") -> s: Text
  // More than a pipe holds, given to one that reads none of it.
  call sh(args: ["-c", "exit 7"], stdin: "x".repeat(300000)) -> none_read: ProcessReply
  call cat(args: [], stdin: "x".repeat(300000)) -> long: Text
  call sh(args: ["-c", "echo $GREETING $WHO; echo bad >&2; exit 3"], env: Map { "WHO": "Ana B" }) -> r: ProcessReply
  call sh(args: ["-c", "echo $GREETING"], env: Map { "GREETING": "its own" }) -> g: Text
  call sh(args: ["-c", "kill -9 $$"]) -> k: ProcessReply
  call sh(args: ["-c", "cat; echo end"]) -> nothing: Text
  return [s, "{none_read.code}", "{long.len}", "{r.code} {r.output.trim}, {r.errors.trim}", g.trim, "{k.code}", nothing.trim]
}
"#,
    );
    let out = run(&d).unwrap();
    let got: Vec<String> = serde_json::from_str(&out[out.find("[\n").unwrap_or(0)..])
        .or_else(|_| serde_json::from_str(out.lines().last().unwrap()))
        .unwrap_or_else(|e| panic!("{e}: {out}"));
    assert_eq!(
        got,
        [
            "b\na\n",
            "7",
            "300000",
            "3 from the machine Ana B, bad",
            "its own",
            "137",
            "end"
        ]
    );
}

/// A server that stops reading, and is spoken to again, fails that call: the
/// system's signal for it ended the engine, with nothing said.
#[cfg(unix)]
#[test]
fn a_server_that_stops_reading_does_not_end_the_engine() {
    let d = folder(
        "server",
        r#"
use roles { owner }
tools bad { command: "python3"  args: ["srv.py"]  root: "."  use: [look]  tool look() -> Text reads "Look." }
main() -> Text {
  call look() -> a: Text
  wait 300ms
  call look() -> b: Text? { on fail { skip } }
  return "{a}, then {b ?? "nothing"}"
}
"#,
    );
    std::fs::write(
        d.join("srv.py"),
        r#"
import sys, json, os, time
for line in iter(sys.stdin.readline, ""):
    m = json.loads(line)
    if "id" not in m: continue
    how = {"initialize": {"protocolVersion": "2025-06-18", "capabilities": {"tools": {}}, "serverInfo": {"name": "s", "version": "1"}},
           "tools/list": {"tools": [{"name": "look", "description": "Look.", "inputSchema": {"type": "object", "properties": {}}}]},
           "tools/call": {"content": [{"type": "text", "text": "seen"}]}}
    if m["method"] == "tools/call": os.close(0)
    print(json.dumps({"jsonrpc": "2.0", "id": m["id"], "result": how.get(m["method"], {})}), flush=True)
    if m["method"] == "tools/call":
        time.sleep(3)
        break
"#,
    )
    .unwrap();
    assert!(run(&d).unwrap().contains("seen, then nothing"));
}

#[cfg(unix)]
#[test]
fn a_run_of_programs_becomes_a_test() {
    let d = folder(
        "recorded",
        r#"
use roles { owner }
tools box { allow: [sh] }
main() -> List<Int> {
  call sh(args: ["-c", "echo one; exit 3"]) -> a: ProcessReply
  call sh(args: ["-c", "exit 4"]) -> b: ProcessReply
  return [a.code, b.code]
}
"#,
    );
    let leash = |args: &[&str]| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_leash"));
        let out = c.args(args).current_dir(&d).stdin(Stdio::null()).output();
        let out = out.unwrap();
        let said = String::from_utf8_lossy(&out.stdout).to_string();
        assert!(
            out.status.success(),
            "{said}{}",
            String::from_utf8_lossy(&out.stderr)
        );
        said
    };
    leash(&[
        "run",
        ".",
        "--as",
        "owner",
        "--journal",
        "r.jsonl",
        "--quiet",
        "yes",
    ]);
    let said = leash(&["test", ".", "--from", "r.jsonl"]);
    for line in [
        r#"tool sh when args == ["-c", "echo one; exit 3"] returns ProcessReply { code: 3, output: "one\n", errors: "" }"#,
        r#"tool sh returns ProcessReply { code: 4, output: "", errors: "" }"#,
    ] {
        assert!(said.contains(line), "{said}");
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_script_takes_arguments_an_input_and_variables() {
    all_pass(
        r#"
use roles { owner }
use tools { run_shell, run_python }
main() -> Text {
  call run_shell(script: "echo $1, $2 $X; cat; echo no >&2; exit 4", args: ["one two", "3"], stdin: "in\n", env: Map { "X": "y" }) -> h: ProcessReply
  call run_python(code: "import sys, os\nprint(sys.argv[1:], sys.stdin.read(), os.environ['X'])", args: ["p"], stdin: "in", env: Map { "X": "y" }) -> y: Text
  return "{h.code}|{h.output}|{h.errors}|{y}"
}
test "for real, in the sandbox" {
  run main() as owner
  expect result == "4|one two, 3 y\nin\n|no\n|['p'] in y\n"
}
"#,
    );
}

#[test]
fn a_test_says_what_came_back() {
    all_pass(
        r#"
use roles { owner }
tools box { allow: [make] }
main() -> Text {
  call make(args: ["all"]) -> r: ProcessReply
  if r.code != 0 { return "{r.code}: {r.errors}" }
  call make(args: ["install"]) -> done: Text { on fail { retry 1  abort } }
  return "{r.output} {done}"
}
test "it failed" {
  run main() as owner
  tool make returns ProcessReply { code: 2, output: "", errors: "no rule" }
  expect result == "2: no rule"
}
test "a text is what was printed, by one that ended well" {
  run main() as owner
  tool make returns "ok"
  expect result == "ok ok"
}
test "read as a text, one that ended badly has failed" {
  run main() as owner
  tool make when args.contains("all") returns "built"
  tool make when args.contains("install") returns ProcessReply { code: 2, output: "", errors: "no room" } then returns "in"
  expect result == "built in"
  expect event call.failed 1 times
}
test "one that never ended is a failure, whatever it is read as" {
  run main() as owner
  tool make fails "`make` did not finish within 60s"
  expect failed "did not finish"
}
"#,
    );
}

#[test]
fn these_are_the_programs_to_give() {
    // What an agent is offered has none of them.
    all_pass(
        r#"
use roles { owner }
use tools { run_shell }
tools box { allow: [jq] }
agent a { provider: local  model: hub::text::qwen_0_5b }
main(doc: Text = "x") -> Text {
  task t -> out: Text { by: a  goal: "g"  tools: [jq(stdin: doc), run_shell]  ensure out.len > 0  on fail { retry 1  notify owner "no"  abort } }
  return out
}
test "written by the agent, it is refused" {
  run main() as owner
  tool jq returns "1"
  tool run_shell returns "2"
  task t calls jq(args: ["."]) then calls run_shell(script: "ls", stdin: "mine") then returns "ok"
  expect result == "ok"
  expect called jq(args: ["."], stdin: "x") 1 times
  expect !called run_shell
}
"#,
    );
    let of = |call: &str| {
        format!("use roles {{ owner }}\ntools box {{ allow: [sh] }}\napi shop {{ url: \"https://shop.example\"  tool f(x: Text) -> Text get \"/{{x}}\" \"F.\" }}\ntools web {{ tool look() -> Text untrusted \"L\" }}\nmain() -> Text {{\n  {call}\n  return \"x\"\n}}")
    };
    refused(
        &of("call f(x: \"a\") -> r: ProcessReply"),
        "is read as ProcessReply, but the tool's contract says it answers Text",
    );
    refused(
        &of("call f(x: \"a\", stdin: \"b\") -> r: Text"),
        "takes no `stdin`",
    );
    refused(
        &of("call sh(args: [\"-c\", \"ls\"], env: \"A=b\") -> r: Text"),
        "`env`, given to `call sh`,",
    );
    // Text from outside does not become what a program is given.
    for call in ["stdin: t", "env: Map { \"A\": t }"] {
        refused(
            &of(&format!(
                "call look() -> t: Text\n  call sh(args: [\"-s\"], {call}) -> r: Text"
            )),
            "untrusted",
        );
    }
}

/// A listed program may do anything: it acts, unless its set says that it
/// only reads; and what it prints is as much from outside as what it was given.
#[test]
fn text_from_outside_goes_through_a_program_and_keeps_its_mark() {
    let of = |set: &str, body: &str| {
        format!("use roles {{ owner }}\nuse tools {{ run_shell }}\ntools box {{ allow: [jq, sh]  {set} }}\ntools web {{\n  tool look() -> Text untrusted \"L\"\n  tool mail(x: Text) -> Text acts \"M\"\n}}\nagent a {{ provider: local  model: hub::text::qwen_0_5b }}\nmain() -> Text {{\n  call look() -> t: Text\n{body}\n  return \"x\"\n}}\n")
    };
    let given = "  call jq(args: [\".\"], stdin: t) -> o: Text";
    refused(&of("", given), "say so in `tools box`: `reads: [jq]`");
    refused(&of("reads: [sh]", given), "`call jq` acts");
    program(&of("reads: [jq]", given));
    program(&of("reads: all", given));
    refused(
        &of(
            "reads: [jq]",
            &format!("{given}\n  call mail(x: o) -> m: Text"),
        ),
        "its input `x` is untrusted text",
    );
    // One that prints what others wrote, whatever it is given.
    refused(
        &of(
            "untrusted: [jq]",
            "  call jq(args: [\"mail\"]) -> o: Text\n  call mail(x: o) -> m: Text",
        ),
        "marked untrusted",
    );
    let task = |tools: &str| {
        format!("  task s -> r: Text {{ by: a  goal: \"g\"  tools: [{tools}]  ensure r.len > 0  on fail {{ notify owner \"n\"  abort }} }}")
    };
    program(&of("", &task("jq, mail")));
    refused(
        &of("reads: [jq]", &task("jq(stdin: t), mail")),
        "reads untrusted text",
    );
    refused(
        &of("reads: [grep]", given),
        "`reads: [grep]`: tools `box` has no program `grep`",
    );
    refused(
        &of("once: [jq by args]", given),
        "`once:` and `pending:` are for the tools of a server",
    );
}

#[cfg(unix)]
#[test]
fn a_name_that_is_none_is_refused_before_it_starts() {
    for (name, why) in [
        ("A=B", "a name has letters, digits and `_`"),
        ("1A", "does not begin with a digit"),
        ("LEASH_CALL", "which the engine sets itself"),
    ] {
        let d = folder(
            "names",
            &format!("use roles {{ owner }}\ntools box {{ allow: [sh] }}\nmain() -> Text {{\n  call sh(args: [\"-c\", \"echo ran\"], env: Map {{ \"{name}\": \"x\" }}) -> r: Text\n  return r\n}}\n"),
        );
        let out = run(&d).unwrap_err();
        assert!(out.contains(why), "{name}: {out}");
    }
}
