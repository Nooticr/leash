//! Running things: code in the sandbox (`run_shell`, `run_js`, with
//! `run_python`), code on a folder of the program's (`sandbox { root }`),
//! processes that keep running (`start_process` and the rest), and what
//! the machine is (`which`, `machine_info`).

use leash::{Engine, Outcome, Program};
use serde_json::json;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

fn accepted(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")))
}

fn refused(src: &str) -> String {
    match Program::parse(src) {
        Ok(_) => panic!("accepted:\n{src}"),
        Err(e) => e.join("\n"),
    }
}

fn scratch(name: &str) -> String {
    let dir = std::env::temp_dir().join(format!("leash-run-more-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name).to_string_lossy().to_string();
    let _ = std::fs::remove_file(&p);
    p
}

fn project(name: &str, files: &[(&str, &str)]) -> String {
    let dir = std::env::temp_dir().join(format!("leash-run-proj-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for (path, text) in files {
        let p = dir.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    dir.to_string_lossy().to_string()
}

fn load(dir: &str) -> Program {
    Program::load(dir).unwrap_or_else(|e| panic!("{}", e.join("\n")))
}

fn done(o: &Outcome) -> String {
    match o {
        Outcome::Done(v) => v
            .as_str()
            .map(str::to_string)
            .unwrap_or_else(|| v.to_string()),
        other => panic!("{other:?}"),
    }
}

fn play(p: &Program, journal: &str) -> Outcome {
    Engine::live(p)
        .journal(&scratch(journal))
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap()
        .outcome
}

/// Whether code can run here; where it cannot, every code tool says why.
fn sandbox_here() -> bool {
    match leash::code::available() {
        Ok(()) => true,
        Err(why) => {
            let err = leash::code::run_shell("echo hi", &json!({})).unwrap_err();
            assert_eq!(err, why);
            false
        }
    }
}

fn landlock_here() -> bool {
    leash::code::landlock_abi() > 0
}

/// Whether a `sleep` of that many seconds runs on this machine (read from
/// /proc, so that no search for it is found instead).
fn alive(what: &str) -> bool {
    let secs = what.trim_start_matches("sleep ");
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return false;
    };
    entries.flatten().any(|e| {
        std::fs::read(e.path().join("cmdline")).is_ok_and(|c| {
            let argv: Vec<&[u8]> = c.split(|b| *b == 0).collect();
            argv.len() >= 2 && argv[0].ends_with(b"sleep") && argv[1] == secs.as_bytes()
        })
    })
}

fn contract(p: &Program, name: &str) -> leash::ast::ApiTool {
    p.file
        .tools
        .iter()
        .filter(|e| e.builtin)
        .flat_map(|e| e.contracts.iter())
        .find(|c| c.name == name)
        .unwrap_or_else(|| panic!("no contract for {name}"))
        .clone()
}

#[test]
fn a_shell_script_runs_in_its_sandbox_and_answers_what_it_printed() {
    if !sandbox_here() {
        return;
    }
    let p = accepted(
        r#"
use roles { owner }
use tools { run_shell }
workflow main() -> Text {
  call run_shell(script: "printf '%s\n' b a c | sort | head -n 2 | tr '\n' ' '") -> out: Text
  return out
}"#,
    );
    assert!(
        !contract(&p, "run_shell").acts,
        "in a folder of its own, it only reads"
    );
    let out = play(&p, "shell.jsonl");
    assert!(done(&out) == "a b ", "{out:?}");

    // The task's values, the error output after what it printed, and
    // nothing of the engine's environment.
    std::env::set_var("LEASH_RUN_MORE_SECRET", "s3cret");
    let out = leash::code::run_shell(
        "jq -r .order inputs.json 2>/dev/null || python3 -c 'import json; print(json.load(open(\"inputs.json\"))[\"order\"])'\necho oops >&2\nenv | cut -d= -f1 | sort | tr '\\n' ' '",
        &json!({"order": "A-17"}),
    )
    .unwrap();
    assert!(out.starts_with("A-17\n"), "{out}");
    assert!(out.contains("(its error output)\noops"), "{out}");
    assert!(!out.contains("LEASH_RUN_MORE_SECRET"), "{out}");

    // A failure says how it ended, what it wrote and how far it got.
    let err = leash::code::run_shell("echo step one\nls no-such-file", &json!({})).unwrap_err();
    assert!(err.contains("the script ended with 2"), "{err}");
    assert!(
        err.contains("no-such-file") && err.contains("step one"),
        "{err}"
    );
    assert!(leash::code::run_shell("  ", &json!({}))
        .unwrap_err()
        .contains("nothing was given"));
}

#[test]
fn the_sandbox_has_no_network_and_keeps_to_its_folder() {
    if !sandbox_here() {
        return;
    }
    // No network, not even this machine's own addresses.
    let out = leash::code::run_shell(
        "(exec 3<>/dev/tcp/1.1.1.1/80) 2>/dev/null && echo reached || echo no-network\n(exec 3<>/dev/tcp/127.0.0.1/22) 2>/dev/null && echo local || echo no-local",
        &json!({}),
    )
    .unwrap();
    assert!(
        out.contains("no-network") && out.contains("no-local"),
        "{out}"
    );
    if !landlock_here() {
        return;
    }
    // Its own folder is written; the machine's other folders are neither
    // written nor, outside the system's, read.
    let home = std::env::var("HOME").unwrap_or_else(|_| "/root".into());
    let mark = std::env::temp_dir().join(format!("leash-escape-{}", std::process::id()));
    let out = leash::code::run_shell(
        &format!(
            "echo kept > mine.txt && cat mine.txt\ntouch {} 2>/dev/null && echo wrote-outside || echo no-write\nls {home} >/dev/null 2>&1 && echo read-home || echo no-home\nhead -c 1 /usr/bin/env >/dev/null && echo reads-system",
            mark.display()
        ),
        &json!({}),
    )
    .unwrap();
    assert!(out.contains("kept"), "{out}");
    assert!(out.contains("no-write") && !mark.exists(), "{out}");
    assert!(out.contains("no-home"), "{out}");
    assert!(out.contains("reads-system"), "{out}");
}

#[test]
fn code_is_stopped_at_its_time_with_all_it_began() {
    if !sandbox_here() {
        return;
    }
    let dir = project(
        "slow",
        &[(
            "main.leash",
            r#"
use roles { owner }
use tools { run_shell }
sandbox { timeout: 2s }
workflow main() -> Text {
  on fail { retry 0 then notify owner "x" then abort }
  call run_shell(script: "sleep 30") -> out: Text
  return out
}"#,
        )],
    );
    let p = load(&dir);
    let began = Instant::now();
    let out = play(&p, "slow.jsonl");
    assert!(began.elapsed() < Duration::from_secs(10));
    assert!(
        matches!(&out, Outcome::Failed(m) if m.contains("ran past its 2 seconds")),
        "{out:?}"
    );
    // What it left behind, in its group or out of it, is stopped with it.
    let began = Instant::now();
    let out = leash::code::run_shell(
        "setsid sleep 33.75 >/dev/null 2>&1 &\nsleep 34.25 &\necho left",
        &json!({}),
    )
    .unwrap();
    assert!(out.contains("left"));
    assert!(began.elapsed() < Duration::from_secs(10));
    std::thread::sleep(Duration::from_millis(200));
    assert!(
        !alive("sleep 33.75") && !alive("sleep 34.25"),
        "a program outlived its call"
    );
}

#[test]
fn javascript_runs_with_node_when_the_machine_has_it() {
    if !sandbox_here() {
        return;
    }
    let p = accepted(
        r#"
use roles { owner }
use tools { run_js }
workflow main() -> Text {
  call run_js(code: "console.log([3, 1, 2].sort().join(','))") -> out: Text
  return out
}"#,
    );
    let out = play(&p, "js.jsonl");
    if leash::code::which("node").is_none() {
        assert!(
            matches!(&out, Outcome::Failed(m) if m.contains("node is not on this machine")),
            "{out:?}"
        );
        return;
    }
    assert!(done(&out).trim() == "1,2,3", "{out:?}");
    let out = leash::code::run_js("console.log(inputs.n * 2)", &json!({"n": 21})).unwrap();
    assert_eq!(out.trim(), "42");
    let err = leash::code::run_js("let x = 1;\nnope();", &json!({})).unwrap_err();
    assert!(
        err.contains("code.js:2") && err.contains("nope is not defined"),
        "{err}"
    );
    let out = leash::code::run_js(
        "require('net').connect(80, '1.1.1.1').on('error', () => console.log('no network')).on('connect', () => console.log('reached'))",
        &json!({}),
    )
    .unwrap();
    assert!(out.contains("no network"), "{out}");
}

const ON_FILES: &str = r#"
use roles { owner }
use tools { run_shell, run_python }
sandbox { root: "work"  timeout: 10s }
workflow main() -> Text {
  on fail { retry 0 then notify owner "x" then abort }
  call run_shell(script: "wc -l < data.txt > count.txt; cat count.txt; cat ../main.leash >/dev/null 2>&1 && echo read-program || echo program-kept") -> out: Text
  return out
}
"#;

#[test]
fn code_works_on_the_folder_the_program_gives_it_and_on_nothing_else() {
    let dir = project(
        "files",
        &[("main.leash", ON_FILES), ("work/data.txt", "a\nb\nc\n")],
    );
    let p = load(&dir);
    // Working on the program's files, the code acts.
    assert!(contract(&p, "run_shell").acts && contract(&p, "run_python").acts);
    let out = play(&p, "files.jsonl");
    if !sandbox_here() {
        return;
    }
    if !landlock_here() {
        assert!(
            matches!(&out, Outcome::Failed(m) if m.contains("no Landlock")),
            "{out:?}"
        );
        return;
    }
    assert!(
        matches!(&out, Outcome::Done(_))
            && done(&out).contains('3')
            && done(&out).contains("program-kept"),
        "{out:?}"
    );
    assert_eq!(
        std::fs::read_to_string(Path::new(&dir).join("work/count.txt"))
            .unwrap()
            .trim(),
        "3"
    );
    // A folder that holds what no code reaches is refused.
    std::fs::write(Path::new(&dir).join("work/.env"), "KEY=x").unwrap();
    let out = play(&p, "files-kept.jsonl");
    assert!(
        matches!(&out, Outcome::Failed(m) if m.contains("holds `.env`")),
        "{out:?}"
    );
}

#[test]
fn a_sandbox_names_a_folder_inside_the_program() {
    let with = |block: &str| {
        format!("use roles {{ owner }}\nuse tools {{ run_shell }}\n{block}\nworkflow main() -> Text {{\n  return \"x\"\n}}\n")
    };
    assert!(refused(&with(r#"sandbox { root: "." }"#)).contains("not the directory itself"));
    assert!(refused(&with(r#"sandbox { root: "../x" }"#)).contains("without `..`"));
    assert!(refused(&with(r#"sandbox { root: "/tmp" }"#)).contains("without `..`"));
    assert!(refused(&with(r#"sandbox { root: ".git" }"#)).contains("not a folder code may work on"));
    assert!(refused(&with(r#"sandbox { timeout: 20m }"#)).contains("from 1s to 10m"));
    assert!(refused(&with(r#"sandbox { disk: 5 }"#))
        .contains("takes `root`, `timeout`, `memory`, `file` and `network`"));
    for ok in ["memory: 8 GB", "memory: \"512 MB\"  file: 256 MB"] {
        assert!(
            Program::parse(&with(&format!("sandbox {{ {ok} }}"))).is_ok(),
            "{ok}"
        );
    }
    assert!(refused(&with("sandbox { memory: 8 }")).contains("takes a size from 64 MB"));
    assert!(refused(&with("sandbox { file: 10 KB }")).contains("takes a size from 1 MB"));
    assert!(
        refused(&with("sandbox { timeout: 5s }\nsandbox { timeout: 6s }"))
            .contains("one `sandbox`")
    );
    accepted(&with(r#"sandbox { root: "work/area" timeout: 90s }"#));
}

#[test]
fn in_a_test_code_runs_for_real_unless_scripted_and_never_on_the_programs_files() {
    let own = r#"
use roles { owner }
use tools { run_shell }
workflow main() -> Text {
  call run_shell(script: "seq 40 42 | tail -n 1") -> out: Text
  return out
}
test "real" {
  run main() as owner
  expect result.contains("42")
}
test "said" {
  run main() as owner
  tool run_shell returns "41"
  expect result == "41"
}
"#;
    let reports = accepted(own).test();
    let real = reports.iter().find(|r| r.name == "real").unwrap();
    let said = reports.iter().find(|r| r.name == "said").unwrap();
    assert!(said.failures.is_empty(), "{:?}", said.failures);
    if leash::code::available().is_ok() {
        assert!(real.failures.is_empty(), "{:?}", real.failures);
    }
    // On the program's files a test says what the code answers.
    let files = ON_FILES.to_string()
        + "test \"t\" {\n  run main() as owner\n  expect done\n}\ntest \"s\" {\n  run main() as owner\n  tool run_shell returns \"3\"\n  expect result == \"3\"\n}\n";
    let dir = project(
        "files-test",
        &[("main.leash", &files), ("work/data.txt", "a\n")],
    );
    let reports = load(&dir).test();
    let t = reports.iter().find(|r| r.name == "t").unwrap();
    let s = reports.iter().find(|r| r.name == "s").unwrap();
    assert!(
        t.failures
            .iter()
            .any(|f| f.contains("a test runs no code on the program's files")),
        "{:?}",
        t.failures
    );
    assert!(s.failures.is_empty(), "{:?}", s.failures);
    assert!(!Path::new(&dir).join("work/count.txt").exists());
}

#[cfg(unix)]
const PROCS: &str = r#"
use roles { owner }
use tools { start_process, process_output, wait_process, stop_process }
tools cli { allow: [sh, sleep] root: "." timeout: 5s }
workflow main() -> Text {
  on fail { retry 0 then notify owner "x" then abort }
  call start_process(program: "sh", args: ["-c", "echo ready; sleep 41.5"]) -> id: Text
  call wait_process(id: id, seconds: 1) -> waited: Text
  call process_output(id: id) -> log: Text
  call start_process(program: "sleep", args: ["42.5"]) -> other: Text
  call stop_process(id: other) -> stopped: Text
  return "{id} | {waited} | {log} | {stopped}"
}
"#;

/// A program is allowed by the name it has, which a tool's may not be.
#[cfg(unix)]
#[test]
fn a_program_whose_name_is_no_name_of_the_language_is_allowed() {
    let src = r#"
use roles { owner }
tools cli { allow: [sha256sum, my-tool, "tool++" as plus, tool-2] root: "." timeout: 5s }
main -> Text {
  on fail { notify owner "x" then abort }
  call my_tool(args: ["a"]) -> a: Text
  call plus(args: ["b"]) -> b: Text
  call tool_2(args: ["c"]) -> c: Text
  return "{a} {b} {c}"
}
"#;
    let echo = "#!/bin/sh\necho \"${0##*/} $1\"\n";
    let dir = project(
        "program-names",
        &[
            ("main.leash", src),
            ("bin/my-tool", echo),
            ("bin/tool++", echo),
            ("bin/tool-2", echo),
        ],
    );
    for name in ["my-tool", "tool++", "tool-2"] {
        use std::os::unix::fs::PermissionsExt;
        let may = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(format!("{dir}/bin/{name}"), may).unwrap();
    }
    let path = std::env::var("PATH").unwrap_or_default();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(["run", &dir, "--view", "lines"])
        .env("PATH", format!("{dir}/bin:{path}"))
        .output()
        .unwrap();
    let v =
        String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    assert!(
        v.contains("my-tool a") && v.contains("tool++ b") && v.contains("tool-2 c"),
        "{v}"
    );
    for (list, why) in [
        ("[bin/x]", "not a path nor a command line"),
        ("[\"../x\"]", "not a path nor a command line"),
        ("[\"rm -rf\"]", "not a path nor a command line"),
    ] {
        let src = src.replace(
            "[sha256sum, my-tool",
            &format!("{}, my-tool", &list[..list.len() - 1]),
        );
        let said = Program::parse(&src).err().unwrap_or_default().join("\n");
        assert!(said.contains(why), "{list}: {said}");
    }
}

// The programs it starts (`sh`, `sleep`) are those of a Unix machine.
#[cfg(unix)]
#[test]
fn a_process_keeps_running_while_the_run_works_and_is_stopped_when_it_ends() {
    let dir = project("procs", &[("main.leash", PROCS)]);
    let p = load(&dir);
    assert!(contract(&p, "start_process").acts);
    assert!(!contract(&p, "process_output").acts);
    assert_eq!(
        contract(&p, "process_output").optional,
        vec!["since".to_string()]
    );
    let out = play(&p, "procs.jsonl");
    let v = done(&out);
    assert!(v.starts_with("p1 | "), "{v}");
    assert!(
        v.contains("is running, for") && v.contains("not waited for longer"),
        "{v}"
    );
    assert!(
        v.contains("ready\n[`sh -c echo ready; sleep 41.5` (p1) is running"),
        "{v}"
    );
    assert!(v.contains("next time give since: 6]"), "{v}");
    assert!(v.contains("`sleep 42.5` (p2) was stopped"), "{v}");
    // The run is over: nothing it started is left.
    std::thread::sleep(Duration::from_millis(200));
    assert!(
        !alive("sleep 41.5") && !alive("sleep 42.5"),
        "a process outlived its run"
    );
    // The journal has every call.
    let text = std::fs::read_to_string(scratch_path("procs.jsonl")).unwrap_or_default();
    assert!(text.matches("leash.start_process").count() >= 2, "{text}");
}

#[cfg(unix)]
fn scratch_path(name: &str) -> String {
    std::env::temp_dir()
        .join(format!("leash-run-more-{}", std::process::id()))
        .join(name)
        .to_string_lossy()
        .to_string()
}

// The programs it starts (`sh`, `sleep`) are those of a Unix machine.
#[cfg(unix)]
#[test]
fn only_a_listed_program_is_started_and_a_process_ends_on_its_own() {
    let src = r#"
use roles { owner }
use tools { start_process, wait_process, process_output }
tools cli { allow: [sh] }
workflow main(program: Text = "sh") -> Text {
  on fail { retry 0 then notify owner "x" then abort }
  call start_process(program: program, args: ["-c", "echo one; echo two; exit 3"]) -> id: Text
  call wait_process(id: id, seconds: 10) -> how: Text
  call process_output(id: id, since: 4) -> rest: Text
  return "{how} | {rest}"
}
"#;
    let dir = project("procs-listed", &[("main.leash", src)]);
    let p = load(&dir);
    let out = play(&p, "procs-ended.jsonl");
    let v = done(&out);
    assert!(v.contains("(p1) ended with code 3"), "{v}");
    assert!(v.contains("one") && v.contains("two"), "{v}");
    assert!(
        v.contains("| two\n[") && v.contains("ended with code 3; 8 bytes so far"),
        "{v}"
    );
    // A program the program does not list, or a path, is not started.
    let r = Engine::live(&p)
        .journal(&scratch("procs-unlisted.jsonl"))
        .run(None, &json!({"program": "bash"}), &json!({}), "owner")
        .unwrap();
    assert!(
        matches!(&r.outcome, Outcome::Failed(m) if m.contains("`bash` is not one of the programs listed for you: sh")),
        "{:?}",
        r.outcome
    );
    // Its arguments are checked as a cli tool's are.
    let src2 = src.replace("[\"-c\", \"echo one; echo two; exit 3\"]", "[\"/etc/x\"]");
    let dir = project("procs-args", &[("main.leash", &src2)]);
    let out = play(&load(&dir), "procs-args.jsonl");
    assert!(
        matches!(&out, Outcome::Failed(m) if m.contains("reaches outside")),
        "{out:?}"
    );
}

// The programs it starts (`sh`, `sleep`) are those of a Unix machine.
#[cfg(unix)]
#[test]
fn a_process_is_scripted_in_a_test_and_never_started_there() {
    let src = PROCS.replace("41.5", "43.5")
        + r#"
test "said" {
  run main() as owner
  tool start_process returns "p1"
  tool wait_process returns "running"
  tool process_output returns "ready"
  tool stop_process returns "stopped"
  expect result.contains("ready")
}
test "unsaid" {
  run main() as owner
  expect done
}
"#;
    let dir = project("procs-test", &[("main.leash", &src)]);
    let reports = load(&dir).test();
    let said = reports.iter().find(|r| r.name == "said").unwrap();
    let unsaid = reports.iter().find(|r| r.name == "unsaid").unwrap();
    assert!(said.failures.is_empty(), "{:?}", said.failures);
    assert!(
        unsaid
            .failures
            .iter()
            .any(|f| f.contains("does not say what tool `start_process` returns")),
        "{:?}",
        unsaid.failures
    );
    assert!(!alive("sleep 43.5"), "a test started a process");
}

// The programs it starts (`sh`, `sleep`) are those of a Unix machine.
#[cfg(unix)]
#[test]
fn a_rule_on_a_program_holds_its_process_too() {
    let src = PROCS.replace(
        "use roles { owner }",
        "use roles { owner }\npolicy {\n  owner approves cli.sh within 24h\n}",
    );
    let dir = project("procs-policy", &[("main.leash", &src)]);
    let err = Program::load(&dir).err().unwrap().join("\n");
    assert!(
        err.contains("the policy holds `cli.sh`") && err.contains("leash.start_process"),
        "{err}"
    );
    let src = src.replace(
        "owner approves cli.sh within 24h",
        "owner approves cli.sh within 24h\n  owner approves leash.start_process within 24h",
    );
    let dir = project("procs-policy-ok", &[("main.leash", &src)]);
    load(&dir);
}

// The programs it starts (`sh`, `sleep`) are those of a Unix machine.
#[cfg(unix)]
#[test]
fn the_machine_says_what_it_is_and_which_programs_it_has() {
    let p = accepted(
        r#"
use roles { owner }
use tools { which, machine_info }
workflow main() -> Text {
  call which(program: "sh") -> sh: Text
  call which(program: "no-such-program-here") -> none: Text
  call machine_info() -> info: Text
  return "{sh} | {none} | {info}"
}"#,
    );
    let out = play(&p, "machine.jsonl");
    let v = done(&out);
    assert!(v.contains("`sh` is at /"), "{v}");
    assert!(
        v.contains("`no-such-program-here` is not on this machine"),
        "{v}"
    );
    assert!(
        v.contains("processors: ") && v.contains("architecture: "),
        "{v}"
    );
    assert!(v.contains("code in the sandbox: "), "{v}");
    let r = leash::builtin::call("leash.which", &json!({"program": "/bin/sh"})).unwrap();
    assert!(r.unwrap_err().contains("not a path"));
}

const EACH_ITS_OWN: &str = r#"
use roles { owner }
use tools { run_shell, read_file, write_file, list_files, file_exists }
sandbox { root: "work"  timeout: 10s }
agent coder { provider: local  model: hub::text::qwen_0_5b }

workflow main(id: Text, script: Text) -> Text {
  on fail { retry 0 then notify owner "x" then abort }
  let here = "work/{id}"
  call write_file(folder: here, path: "notes.txt", text: "of {id}") -> wrote: Text
  call run_shell(folder: here, script: script) -> out: Text
  call list_files(folder: here, path: ".") -> all: List<Text>
  return "{out}\n{all.join(" ")}"
}

workflow asked(id: Text) -> Text {
  agent: coder
  on fail { retry 0 then notify owner "x" then abort }
  task code -> said: Text {
    goal: "Say what the notes hold"
    tools: [read_file(folder: "work/{id}"), write_file(folder: "work/{id}")]
    ensure said.exists
  }
  return said
}

test "the agent is not told of the folder, and cannot name one" {
  run asked(id: "a-1") as owner
  tool read_file returns "of a-1"
  task code calls read_file(path: "notes.txt") returns "of a-1"
  expect result == "of a-1"
  expect event tool.called
}
test "one it names is refused" {
  run asked(id: "a-1") as owner
  tool read_file returns "of a-1"
  task code calls list_files(path: ".") returns "of a-1"
  expect failed
}
"#;

fn ran(dir: &str, id: &str, script: &str) -> Outcome {
    static N: AtomicUsize = AtomicUsize::new(0);
    let p = load(dir);
    let j = Path::new(dir).join(format!("own-{}.jsonl", N.fetch_add(1, Ordering::SeqCst)));
    Engine::live(&p)
        .without_sleeping()
        .journal(&j.to_string_lossy())
        .run(
            Some("main"),
            &json!({"id": id, "script": script}),
            &json!({}),
            "owner",
        )
        .unwrap()
        .outcome
}

#[test]
fn each_run_is_given_a_folder_of_its_own() {
    let dir = project("own", &[("main.leash", EACH_ITS_OWN)]);
    if !sandbox_here() || !landlock_here() {
        return;
    }
    let out = ran(&dir, "a", "cat notes.txt; echo; echo mine > a.txt");
    assert_eq!(done(&out), "of a\n\na.txt notes.txt", "{out:?}");
    // The other's is neither read nor written, however it is named.
    let out = ran(
        &dir,
        "b",
        "cat ../a/a.txt 2>&1 | tail -c 18; ls; echo x 2>/dev/null > ../a/b.txt || echo kept",
    );
    assert_eq!(
        done(&out),
        "Permission denied\nnotes.txt\nkept\n\nnotes.txt",
        "{out:?}"
    );
    for (id, why) in [
        ("../..", "is refused"),
        ("", "wrote"),
        ("x/../../..", "is refused"),
        ("a/notes.txt", "is a file"),
        (".git", "is not one an agent works in"),
    ] {
        let out = ran(&dir, id, "pwd");
        if why == "wrote" {
            // The folder of them all, inside the program's directory.
            assert!(matches!(out, Outcome::Done(_)), "{out:?}");
        } else {
            assert!(
                matches!(&out, Outcome::Failed(m) if m.contains(why)),
                "{id}: {out:?}"
            );
        }
    }
    assert!(!Path::new(&dir).join("work/a/b.txt").exists());
}

#[test]
fn a_folder_of_the_tools_is_the_programs_to_give() {
    let p = Program::parse(EACH_ITS_OWN).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let t = p.test();
    assert!(t[0].failures.is_empty(), "{:?}", t[0].failures);
    assert!(t[1].failures.is_empty(), "{:?}", t[1].failures);
    let code = "tools: [run_shell(folder: \"work/{id}\")]";
    let files = "tools: [read_file(folder: \"work/{id}\"), write_file(folder: \"work/{id}\")]";
    let one = EACH_ITS_OWN
        .split("\ntest ")
        .next()
        .unwrap()
        .replace(files, code);
    assert!(Program::parse(&one).is_ok());
    let none = one.replace("sandbox { root: \"work\"  timeout: 10s }", "");
    assert!(refused(&none).contains("says no folder its code may work on"));
}

#[test]
fn a_repository_is_read_by_the_code_and_not_written() {
    let dir = project("git", &[("main.leash", EACH_ITS_OWN)]);
    let git = |args: &[&str]| {
        let at = Path::new(&dir).join("work/r");
        std::fs::create_dir_all(&at).unwrap();
        let set = ["-c", "user.name=a", "-c", "user.email=a@example.com"];
        let o = std::process::Command::new("git")
            .args(set)
            .args(args)
            .current_dir(at)
            .output();
        o.is_ok_and(|o| o.status.success())
    };
    if !sandbox_here() || !landlock_here() || !git(&["init", "-q", "-b", "main"]) {
        return;
    }
    std::fs::write(Path::new(&dir).join("work/r/data.jsonl"), "{\"kind\":1}\n").unwrap();
    assert!(git(&["add", "."]) && git(&["commit", "-q", "-m", "first"]));
    let out = ran(
        &dir,
        "r",
        "echo more >> data.jsonl; git log --format=%s; git diff --stat | tail -1; git status --short; \
         echo x > .git/hooks/pre-push 2>/dev/null || echo still; git commit -qam no 2>/dev/null || echo kept; \
         mv .git old 2>/dev/null || echo there",
    );
    let said = done(&out);
    for has in [
        "first",
        "1 file changed",
        " M data.jsonl",
        "?? notes.txt",
        "still",
        "kept",
        "there",
    ] {
        assert!(said.contains(has), "{has}: {said}");
    }
    assert!(!Path::new(&dir).join("work/r/.git/hooks/pre-push").exists());
    // One the code makes is taken away: its settings would run commands for
    // whoever next uses git in the folder.
    let out = ran(
        &dir,
        "r",
        "mkdir -p sub/.git; echo '[core]' > sub/.git/config; ls -a sub",
    );
    assert!(done(&out).contains("(taken away: `sub/.git`."), "{out:?}");
    assert!(!Path::new(&dir).join("work/r/sub/.git").exists());
    assert!(Path::new(&dir).join("work/r/.git/HEAD").exists());
    let out = ran(&dir, "new", "git init -q . && echo made");
    assert!(done(&out).contains("(taken away: `.git`."), "{out:?}");
}
