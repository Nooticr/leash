//! `leash analyze` and `leash lsp`: what the analyzer says of a program,
//! where it says it, and the same said to an editor over the language
//! server's protocol.

use leash::analyze::{analyze, Severity};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("leash-analyze-{}", std::process::id()));
    let p = dir.join(name);
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).unwrap();
    p
}

/// A program of one file, in a folder of its own.
fn program(name: &str, main: &str) -> String {
    let dir = scratch(name);
    std::fs::write(dir.join("main.leash"), main).unwrap();
    dir.to_string_lossy().to_string()
}

/// Each remark as `severity code line:column message`.
fn said(path: &str) -> Vec<String> {
    analyze(path)
        .diagnostics
        .iter()
        .map(|d| {
            format!(
                "{} {} {}:{} {}",
                d.severity.word(),
                d.code,
                d.line,
                d.column,
                d.message
            )
        })
        .collect()
}

fn has(all: &[String], what: &str) {
    assert!(
        all.iter().any(|s| s.contains(what)),
        "nothing said `{what}` among:\n{}",
        all.join("\n")
    );
}

const CLEAN: &str = r#"use roles { owner }
agent a { provider: http url: "http://agent.invalid" on fail { retry 1 notify owner "x" abort } }
type Kind = "billing" | "bug"
enum Out { Sent(to: Text)  Skipped }
rule short(t: Text) = t.len < 100
fn label(o: Out) -> Text = match o { Sent(to) => "to {to}"  Skipped => "-" }

main(kind: Kind = "bug") -> Text {
  access { decide: [owner] }
  agent: a
  task t -> out: Text { goal: "about {kind}" ensure short(out) }
  let shown = label(Sent(out))
  ensure shown.exists
  return shown
}

test "plays" {
  run main() as owner
  task t returns "ok"
  expect done
}
"#;

#[test]
fn a_program_with_nothing_against_it() {
    let path = program("clean", CLEAN);
    let report = analyze(&path);
    assert!(report.diagnostics.is_empty(), "{}", report.text());
    assert!(report
        .text()
        .starts_with("ok: nothing to say about 1 file(s)"));
    assert_eq!(
        report.json()["summary"],
        json!({"errors": 0, "warnings": 0, "hints": 0})
    );
    // Every example of the repository compiles, so none has an error.
    for entry in std::fs::read_dir("examples").unwrap() {
        let dir = entry.unwrap().path();
        let report = analyze(&dir.to_string_lossy());
        assert_eq!(report.count(Severity::Error), 0, "{}", report.text());
    }
}

#[test]
fn every_pass_speaks_not_only_the_first() {
    let path = program(
        "passes",
        r#"use roles { owner }
agent a { provider: http url: "http://agent.invalid" }
type Kind = "billing" | "bug"

main(kind: Kind = "bug", note: Text? = none) -> Text {
  access { decide: [owner] }
  let n = note.len
  let w = match kind { "billing" => 1 }
  let z = missing + 1
  task t -> out: Text { by: a goal: "g" ensure judge "it is good" }
  ensure out.exists
  return out
}
"#,
    );
    let all = said(&path);
    // The compiler alone stops at the pass that finds the names wrong...
    let alone = leash::Program::load(&path).err().unwrap();
    assert_eq!(alone.len(), 2, "{alone:?}");
    // ...the analyzer goes on to the types, on the same program.
    has(
        &all,
        "error rules 9:11 `missing` is read before anything produces it",
    );
    has(&all, "error rules 10:8 task `t` rests on `judge` alone");
    has(
        &all,
        "error types 7:15 `.len` is read of a Text?, which may be none",
    );
    has(
        &all,
        "error types 8:11 this `match` on a Kind leaves out \"bug\"",
    );
    assert_eq!(all.len(), 4, "{all:?}");
    // In the order of the file.
    let lines: Vec<usize> = analyze(&path).diagnostics.iter().map(|d| d.line).collect();
    assert_eq!(lines, [7, 8, 9, 10]);
}

#[test]
fn a_file_that_cannot_be_read_and_files_that_do_not_fit() {
    let path = program("syntax", "use roles { owner }\nmain( {\n");
    let all = said(&path);
    assert_eq!(all.len(), 1, "{all:?}");
    has(&all, "error syntax 2:");

    let path = program("load", "use roles { owner }\nimport \"nope.leash\"\n");
    has(&said(&path), "error load 2:1 import:");

    let report = analyze("/nowhere/at/all.leash");
    assert_eq!(report.count(Severity::Error), 1);
    assert_eq!(report.diagnostics[0].code, "load");
}

#[test]
fn what_is_legal_and_probably_not_meant() {
    let path = program(
        "lints",
        r#"use roles { owner, visitor }

agent desk {
  provider: http
  url: "http://models.example.org/v1"
  key: DESK_KEY
}

agent spare(tone: Text) { provider: http url: "http://localhost:8080" key: SPARE_KEY }

type Unused { a: Int }
enum Verdict { Yes(why: Text)  No }
enum Used { Kept(n: Int)  Dropped }
rule short(t: Text) = t.len < 10
fn twice(n: Int, extra: Int = 0) -> Int = n * 2
fn never(n: Int) -> Int = n
fn kept() -> Used = Kept(1)

main(goal: Text, spare_input: Int = 1) -> Text {
  expose "/desk" as visitor { open: yes }
  access { run: [owner, visitor]  decide: [owner] }
  agent: desk
  on fail { retry 1 notify owner "x" abort }
  let n = twice(goal.len)
  let token = "sk-ant-REDACTEDREDACTEDREDACTEDREDACTED"
  let forgotten = n + 1
  let _spare = kept()
  if 1 == 1 {
    say "always"
  }
  task t -> out: Text { goal: "{goal} {token}" ensure out.exists ensure true }
  ensure 2 > 1
  return out
}

workflow other(x: Int) -> Int {
  access { decide: [owner] }
  let y = x + 1
  ensure y > 0
  return y
}

test "plays main" {
  run main(goal: "g") as owner
  task t returns "ok"
  expect done
}
"#,
    );
    let report = analyze(&path);
    assert_eq!(report.count(Severity::Error), 0, "{}", report.text());
    let all = said(&path);
    for what in [
        "warning clear-text 3:7 agent `desk` sends its key to `models.example.org` over plain http",
        "warning unused 9:7 agent `spare` is given no task and handed to nobody",
        "warning unused 9:13 `tone`, an input of agent `spare`, is never read",
        "warning unused 11:6 type `Unused` is never used",
        "warning unused 12:6 enum `Verdict` is never used",
        "warning unused 14:6 rule `short` is never asked",
        "warning unused 15:18 `extra`, an input of fn `twice`, is never read",
        "warning unused 16:4 fn `never` is never called",
        "warning unused 19:18 `spare_input`, an input of workflow `main`, is never read",
        "warning open-door 20:11 `/desk` is open to anyone and has no `limit`",
        "hint undescribed 20:11 `/desk` does not say what it does",
        "warning secret 25:15 this looks like a key written in the program",
        "warning unused 26:7 `forgotten` is given a value and never read",
        "warning constant 28:3 `if 1 == 1` is always the same",
        "warning constant 31:66 `ensure true` is always the same",
        "warning constant 32:3 `ensure 2 > 1` is always the same",
        "hint untested 36:10 no test plays workflow `other`",
    ] {
        has(&all, what);
    }
    assert_eq!(all.len(), 17, "{}", all.join("\n"));
    // What it must not say: an enum used through a shape, a key sent to
    // this machine, a name that begins with `_`.
    for quiet in ["`Used`", "`spare` sends", "`_spare`"] {
        assert!(!all.iter().any(|s| s.contains(quiet)), "{quiet}: {all:?}");
    }
    // The key itself is in no remark.
    assert!(!report.json().to_string().contains("REDACTED"));
    // The text shows each line with the place under it.
    let text = report.text();
    assert!(
        text.contains("warning[unused]: fn `never` is never called\n  --> "),
        "{text}"
    );
    assert!(
        text.contains("    16 | fn never(n: Int) -> Int = n\n       |    ^^^^^\n"),
        "{text}"
    );
    assert!(
        text.ends_with("0 error(s), 15 warning(s), 2 hint(s)\n"),
        "{text}"
    );
}

#[test]
fn what_a_run_would_take_unread_and_what_a_task_is_told_unsaid() {
    let path = program(
        "unsaid",
        r#"agent a { provider: http url: "http://agent.invalid" }
use roles { owner }
workflow main(topic: Text) -> Text {
  agent: a
  on fail { retry 1 then notify owner "x" then abort }
  let idea = task "An idea about {topic}"
  final = repeat up to 3 until draft.words <= 20 {
    task write -> draft: Text { goal: "Write {idea} out." ensure draft.words >= 3 else "three words or more" }
    yield draft
  }
  free = repeat up to 2 until line.words <= 20 {
    task say -> line: Text { goal: "Say it.\n{rounds}" unchecked: ok ensure line.exists }
    yield line
  }
  return "{final} {free}"
}
test "t" {
  task write returns "one two three"
  task say returns "a line"
  run main(topic: "x")
  expect done
}
"#,
    );
    let all = said(&path);
    // No check written: whatever comes back is the result.
    has(
        &all,
        "warning unchecked 6:7 task `idea` writes no check: whatever comes back as `idea` is its result, right or wrong, and the run goes on (it says so at its end); hold it with an `ensure`, or say `unchecked: ok`",
    );
    // Told the rounds by the engine, with no line of the program saying so.
    assert!(
        all.iter().any(|l| l.starts_with("hint unsaid-rounds 8:")
            && l.contains("task `write` is told the rounds of its `repeat`")
            && l.contains("name `{rounds}` in its goal to say it there")),
        "{all:#?}"
    );
    // Said in the program: nothing to remark.
    assert!(!all.iter().any(|l| l.contains("`say`")), "{all:#?}");
}

#[test]
fn a_goal_that_shows_four_digits_and_sends_the_whole_number() {
    let with = |goal: &str, before: &str| {
        let path = program(
            "shown-whole",
            &format!(
                r#"use roles {{ owner }}
type Client {{ name: Text, card: Text }}
agent w {{ provider: http  url: "http://agent.invalid"  on fail {{ notify owner "x" }} }}
main(c: Client, code: Text) -> Text {{
  say "{{code}}"
  {before}
  task t -> note: Text {{
    by: w
    goal: "{goal}"
    ensure note.len > 0 else "empty"
  }}
  return note
}}
test "t" {{
  run main(c: Client {{ name: "Ana", card: "4242424242424242" }}, code: "abcdef") as owner
  task t returns "x"
  expect done
}}
"#
            ),
        );
        let all = said(&path);
        all.into_iter()
            .filter(|l| l.contains("shown-whole"))
            .collect::<Vec<_>>()
    };
    let all = with("Tell {c.name}: {c.card.last_chars(4)}", "");
    assert_eq!(all.len(), 1, "{all:#?}");
    has(
        &all,
        "warning shown-whole 9:11 the goal shows a part of `c.card`, and the agent reads all of `c` beside it",
    );
    assert!(all[0].contains("whatever else it says of `c`"), "{all:#?}");
    let all = with("The code begins {code.first_chars(2)}", "");
    has(
        &all,
        "warning shown-whole 9:11 the goal shows a part of `code`",
    );
    assert!(!all[0].contains("whatever else"), "{all:#?}");
    // Shown whole as well, on purpose; named before; and no part at all.
    for (goal, before) in [
        ("The code {code} begins {code.first_chars(2)}", ""),
        ("It ends in {end}", "let end = c.card.last_chars(4)"),
        ("Tell {c.name.upper}", ""),
    ] {
        let all = with(goal, before);
        assert!(all.is_empty(), "{goal}: {all:#?}");
    }
}

#[test]
fn an_undo_that_a_time_limit_can_keep_from_being_written_down() {
    let src = r#"use roles { owner }
tools t {
  url: "http://127.0.0.1:1"
  tool book(key: Text) -> Text once "Books."
  tool free(key: Text) -> Text once "Frees."
}
main() -> Text {
  let key = uuid()
  _a = try within 2h {
    call book(key: "a") -> a: Text
    undo { call free(key: a) }
    yield a
  } on fail { skip }
  call book(key: "b") -> b: Text { within: 5m }
  undo { call free(key: b) }
  _c = try within 2h {
    undo { call free(key: key) }
    call book(key: key) -> c: Text
    yield c
  } on fail { skip }
  call book(key: "d") -> d: Text
  undo { call free(key: d) }
  return "x"
}
test "it plays" {
  run main() as owner
  tool book returns "B"
  expect result == "x"
}
"#;
    let all = said(&program("late-undo", src));
    assert_eq!(all.len(), 2, "{all:#?}");
    has(
        &all,
        "hint late-undo 10:10 `book` is given up when the `try within 2h` is over",
    );
    has(&all, "hint late-undo 14:8 `book` is given up after 5m");
}

#[test]
fn a_workflow_that_ended_before_the_race_did() {
    let src = r#"use roles { owner }
tools t {
  url: "http://127.0.0.1:1"
  tool book(key: Text) -> Text once "Books."
  tool free(key: Text) -> Text once "Frees."
}
workflow place(key: Text) -> Text {
  call book(key: key) -> a: Text
  undo { call free(key: a) }
  return a
}
workflow outer(key: Text) -> Text {
  run place(key: key) -> a
  return a
}
workflow plain(key: Text) -> Text {
  call book(key: key) -> a: Text
  return a
}
main() -> Text {
  got = race {
    run place(key: "1") -> a
    yield a
  } or {
    run place(key: "2") -> a
    undo { call free(key: "2") }
    yield a
  } or {
    run plain(key: "3") -> a
    yield a
  }
  some = for k in ["4", "5"] parallel 2 first 1 {
    if k == "4" { run outer(key: k) -> a  yield a }
  }
  all = for k in ["6", "7"] parallel 2 {
    run place(key: k) -> a
    yield a
  }
  parallel early {
    run place(key: "8") -> b
    say b
  } and last {
    run place(key: "9") -> c
  } and choice {
    if all.len > 1 { run place(key: "10") } else { say "one" }
  } and {
    stop early, last, choice
  }
  return "{got} {some.len} {all.len} {c ?? "none"}"
}
test "it plays" {
  run main() as owner
  tool book returns "B"
  tool free returns "F"
  expect called book(key: "1")
}
"#;
    let all = said(&program("run-undo", src));
    assert_eq!(all.len(), 3, "{all:#?}");
    has(
        &all,
        "hint run-undo 22:9 where `place` has come to its end before another way of the `race` comes in first",
    );
    has(
        &all,
        "hint run-undo 33:23 where `outer` has come to its end before the loop has enough",
    );
    has(
        &all,
        "hint run-undo 40:9 where `place` has come to its end before the branch is stopped",
    );
}

#[test]
fn a_program_with_no_test_is_told_once() {
    let path = program("untested", &CLEAN[..CLEAN.find("test \"plays\"").unwrap()]);
    let all = said(&path);
    assert_eq!(all.len(), 1, "{all:?}");
    has(&all, "hint untested 8:1 this program has no `test`");
}

#[test]
fn the_command_says_it_as_text_or_json_and_its_exit_says_how_it_went() {
    let run = |args: &[&str]| {
        let o = Command::new(env!("CARGO_BIN_EXE_leash"))
            .args(args)
            .output()
            .unwrap();
        (
            o.status.code().unwrap(),
            String::from_utf8_lossy(&o.stdout).to_string(),
        )
    };
    let clean = program("cmd-clean", CLEAN);
    let (code, text) = run(&["analyze", &clean]);
    assert_eq!(
        (code, text.trim()),
        (0, "ok: nothing to say about 1 file(s)")
    );

    let warned = program(
        "cmd-warned",
        &CLEAN.replace("fn label", "fn spare(n: Int) -> Int = n\nfn label"),
    );
    let (code, text) = run(&["analyze", &warned]);
    assert_eq!(code, 0, "{text}");
    assert!(
        text.contains("warning[unused]: fn `spare` is never called"),
        "{text}"
    );
    let (code, _) = run(&["analyze", &warned, "--deny", "warnings"]);
    assert_eq!(code, 1, "a warning refused on request");
    let (code, text) = run(&["analyze", &warned, "--json", "yes"]);
    assert_eq!(code, 0);
    let v: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        v["summary"],
        json!({"errors": 0, "warnings": 1, "hints": 0})
    );
    let d = &v["diagnostics"][0];
    assert_eq!(
        (
            d["severity"].as_str(),
            d["code"].as_str(),
            d["line"].as_u64(),
            d["column"].as_u64(),
            d["end_column"].as_u64()
        ),
        (Some("warning"), Some("unused"), Some(6), Some(4), Some(9))
    );
    assert!(d["file"].as_str().unwrap().ends_with("main.leash"));

    let broken = program("cmd-broken", &CLEAN.replace("short(out)", "short(out, 3)"));
    let (code, text) = run(&["analyze", &broken]);
    assert_eq!(code, 1, "{text}");
    assert!(text.contains("error["), "{text}");
}

// ------------------------------------------------------- the language server

struct Editor {
    child: std::process::Child,
    out: BufReader<std::process::ChildStdout>,
    next: u64,
}

impl Editor {
    fn start() -> Editor {
        let mut child = Command::new(env!("CARGO_BIN_EXE_leash"))
            .arg("lsp")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let out = BufReader::new(child.stdout.take().unwrap());
        Editor {
            child,
            out,
            next: 0,
        }
    }
    fn send(&mut self, message: Value) {
        let body = message.to_string();
        let stdin = self.child.stdin.as_mut().unwrap();
        write!(stdin, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        stdin.flush().unwrap();
    }
    fn read(&mut self) -> Value {
        let mut length = 0;
        loop {
            let mut line = String::new();
            assert!(
                self.out.read_line(&mut line).unwrap() > 0,
                "the server went away"
            );
            let line = line.trim();
            if line.is_empty() {
                break;
            }
            if let Some(n) = line.strip_prefix("Content-Length:") {
                length = n.trim().parse().unwrap();
            }
        }
        let mut body = vec![0; length];
        self.out.read_exact(&mut body).unwrap();
        serde_json::from_slice(&body).unwrap()
    }
    fn say(&mut self, method: &str, params: Value) {
        self.send(json!({"jsonrpc": "2.0", "method": method, "params": params}));
    }
    fn ask(&mut self, method: &str, params: Value) -> Value {
        self.next += 1;
        let id = self.next;
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        let reply = self.read();
        assert_eq!(reply["id"], id, "{reply}");
        reply
    }
    /// What the server says of each file after something changed: one
    /// message for each of `files`.
    fn told(&mut self, files: usize) -> std::collections::HashMap<String, Vec<Value>> {
        (0..files)
            .map(|_| {
                let m = self.read();
                assert_eq!(m["method"], "textDocument/publishDiagnostics", "{m}");
                (
                    m["params"]["uri"].as_str().unwrap().to_string(),
                    m["params"]["diagnostics"].as_array().unwrap().clone(),
                )
            })
            .collect()
    }
}

#[test]
fn an_editor_is_told_what_the_analyzer_says_as_the_text_changes() {
    let dir = scratch("editor");
    std::fs::create_dir_all(dir.join("lib")).unwrap();
    let main = r#"use roles { owner }
enum Out { Sent(to: Text)  Skipped }

main(note: Text? = none) -> Text {
  access { decide: [owner] }
  let shown = lib::helper::shout(note ?? "é")
    ensure shown.exists
  return shown
}

test "plays" {
  run main() as owner
  expect done
}
"#;
    std::fs::write(dir.join("main.leash"), main).unwrap();
    std::fs::write(
        dir.join("lib/helper.leash"),
        "public fn shout(t: Text) -> Text = t.upper\n",
    )
    .unwrap();
    let uri = leash::lsp::uri_of(&dir.join("main.leash"));
    let helper = leash::lsp::uri_of(&dir.join("lib/helper.leash"));
    assert_eq!(
        leash::lsp::path_of(&uri).unwrap(),
        leash::real::path(dir.join("main.leash")).unwrap()
    );
    let doc = json!({"uri": uri});

    let mut ed = Editor::start();
    let hello = ed.ask("initialize", json!({"capabilities": {}}));
    let can = &hello["result"]["capabilities"];
    assert_eq!(can["textDocumentSync"]["change"], 1);
    for what in [
        "hoverProvider",
        "definitionProvider",
        "documentSymbolProvider",
        "documentFormattingProvider",
    ] {
        assert_eq!(can[what], true, "{what}");
    }
    ed.say("initialized", json!({}));

    // Opened: the whole program is read, and each of its files spoken of.
    ed.say(
        "textDocument/didOpen",
        json!({"textDocument": {"uri": uri, "text": main}}),
    );
    let told = ed.told(2);
    assert!(told[&helper].is_empty());
    assert_eq!(told[&uri].len(), 1, "{:?}", told[&uri]);
    assert_eq!(told[&uri][0]["code"], "unused");
    assert_eq!(told[&uri][0]["severity"], 2);
    assert_eq!(
        told[&uri][0]["range"],
        json!({"start": {"line": 1, "character": 5}, "end": {"line": 1, "character": 8}})
    );

    // Typed, and not saved: the text in the editor is the one read.
    let typed = main.replace("note ?? \"é\"", "note");
    ed.say(
        "textDocument/didChange",
        json!({"textDocument": doc, "contentChanges": [{"text": typed}]}),
    );
    let told = ed.told(2);
    assert_eq!(told[&uri].len(), 1, "{:?}", told[&uri]);
    assert_eq!(told[&uri][0]["severity"], 1);
    assert_eq!(told[&uri][0]["code"], "types");
    assert!(told[&uri][0]["message"]
        .as_str()
        .unwrap()
        .contains("may be none"));
    assert_eq!(told[&uri][0]["range"]["start"]["line"], 5);
    assert_eq!(
        std::fs::read_to_string(dir.join("main.leash")).unwrap(),
        main,
        "nothing is written"
    );

    // What a name is, and where it is declared: in another file.
    let at = json!({"textDocument": doc, "position": {"line": 5, "character": 28}});
    let hover = ed.ask("textDocument/hover", at.clone());
    assert_eq!(
        hover["result"]["contents"]["value"],
        "```leash\nfn lib::helper::shout(t: Text) -> Text\n```"
    );
    let def = ed.ask("textDocument/definition", at);
    assert_eq!(def["result"]["uri"], helper.as_str());
    assert_eq!(
        def["result"]["range"],
        json!({"start": {"line": 0, "character": 10}, "end": {"line": 0, "character": 15}})
    );
    // A shape says which enum it is of; a word that names nothing, nothing.
    let shape = ed.ask(
        "textDocument/hover",
        json!({"textDocument": doc, "position": {"line": 1, "character": 12}}),
    );
    assert_eq!(
        shape["result"]["contents"]["value"],
        "```leash\nSent(to: Text)    // a shape of enum Out\n```"
    );
    let nothing = ed.ask(
        "textDocument/hover",
        json!({"textDocument": doc, "position": {"line": 4, "character": 3}}),
    );
    assert!(nothing["result"].is_null(), "{nothing}");

    // The outline, the layout, and what could be written.
    let outline = ed.ask("textDocument/documentSymbol", json!({"textDocument": doc}));
    let names: Vec<(&str, &str)> = outline["result"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| (s["detail"].as_str().unwrap(), s["name"].as_str().unwrap()))
        .collect();
    assert_eq!(
        names,
        [("enum", "Out"), ("workflow", "main"), ("test", "plays")]
    );
    let laid = ed.ask("textDocument/formatting", json!({"textDocument": doc}));
    let edits = laid["result"].as_array().unwrap();
    assert_eq!(edits.len(), 1, "one line is out of place");
    assert!(edits[0]["newText"]
        .as_str()
        .unwrap()
        .contains("\n  ensure shown.exists\n"));
    let offered = ed.ask(
        "textDocument/completion",
        json!({"textDocument": doc, "position": {"line": 5, "character": 3}}),
    );
    let labels: Vec<&str> = offered["result"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["label"].as_str().unwrap())
        .collect();
    // At the beginning of a line of a workflow: a step, a name bound
    // above, what the program declares. A role is not a value.
    for word in ["match", "lib::helper::shout", "Sent", "note"] {
        assert!(labels.contains(&word), "{word} is not offered");
    }
    for word in ["owner", "test", "enum"] {
        assert!(!labels.contains(&word), "{word} is offered");
    }

    // A question it does not know is answered so, and it goes on.
    let unknown = ed.ask("workspace/somethingElse", json!({}));
    assert_eq!(unknown["error"]["code"], -32601);

    // A character that takes two units of the editor's counting does not
    // shift what comes after it.
    let wide = main.replace("note ?? \"é\"", "\"😀\" + nope");
    ed.say(
        "textDocument/didChange",
        json!({"textDocument": doc, "contentChanges": [{"text": wide}]}),
    );
    let told = ed.told(2);
    let range = &told[&uri][0]["range"];
    assert_eq!(told[&uri][0]["code"], "rules", "{:?}", told[&uri]);
    assert_eq!(
        range,
        &json!({"start": {"line": 5, "character": 40}, "end": {"line": 5, "character": 44}})
    );

    // Half a word typed: the file cannot be read, and that is all it says.
    ed.say(
        "textDocument/didChange",
        json!({"textDocument": doc, "contentChanges": [{"text": "use roles { owner }\nmain( {\n"}]}),
    );
    let told = ed.told(1);
    assert_eq!(told[&uri][0]["code"], "syntax");

    // Closed: the file on disk is the one read again.
    ed.say("textDocument/didClose", json!({"textDocument": doc}));
    let told = ed.told(2);
    assert_eq!(told[&uri][0]["code"], "unused");

    let bye = ed.ask("shutdown", Value::Null);
    assert!(bye["result"].is_null());
    ed.say("exit", Value::Null);
    assert_eq!(ed.child.wait().unwrap().code(), Some(0));
}

#[test]
fn an_editor_that_leaves_without_a_word_ends_the_server() {
    let mut ed = Editor::start();
    ed.ask("initialize", json!({}));
    ed.say("exit", Value::Null);
    assert_eq!(
        ed.child.wait().unwrap().code(),
        Some(1),
        "left without `shutdown`"
    );

    let mut ed = Editor::start();
    ed.ask("initialize", json!({}));
    drop(ed.child.stdin.take());
    assert_eq!(ed.child.wait().unwrap().code(), Some(0), "the pipe closed");
}

/// A mistake inside the body of a task is shown where it is written, not on
/// the line that opens the task: the compiler names the statement, and the
/// analyzer finds in it the name the message quotes.
#[test]
fn a_mistake_in_an_ensure_points_at_the_ensure() {
    let p = program(
        "ensure-place",
        r#"use roles { owner }
agent a { provider: http url: "http://agent.invalid" on fail { retry 1 notify owner "x" abort } }

workflow w(name: Text) -> Text {
  agent: a
  note: Text = task draft {
    goal: "a note for {name}"
    ensure note.contains(name) else "names the person"
    ensure note.words >= 8 else "two sentences"
    ensure note.wrds <= 40 else "at most forty words"
  }
  return note
}
"#,
    );
    let all = said(&p);
    has(&all, "error types 10:16 a Text has no `.wrds`");
}

/// A remark that names the fix (`did you mean `words`?`) comes with it as a
/// quick fix: the name put right, and what stands before it kept.
#[test]
fn a_did_you_mean_comes_with_its_fix() {
    let dir = scratch("quickfix");
    let main = r#"use roles { owner }
agent a { provider: http url: "http://agent.invalid" on fail { retry 1 notify owner "x" abort } }

workflow w(name: Text) -> Text {
  agent: a
  note: Text = task draft {
    goal: "a note for {name}"
    ensure note.wrds <= 40 else "at most forty words"
  }
  return note
}
"#;
    std::fs::write(dir.join("main.leash"), main).unwrap();
    let uri = leash::lsp::uri_of(&dir.join("main.leash"));
    let mut ed = Editor::start();
    let hello = ed.ask("initialize", json!({"capabilities": {}}));
    assert_eq!(
        hello["result"]["capabilities"]["codeActionProvider"]["codeActionKinds"],
        json!(["quickfix"])
    );
    ed.say("initialized", json!({}));
    ed.say(
        "textDocument/didOpen",
        json!({"textDocument": {"uri": uri, "text": main}}),
    );
    let told = ed.told(1);
    let d = told[&uri]
        .iter()
        .find(|d| d["message"].as_str().unwrap().contains("did you mean"))
        .expect("a did-you-mean remark")
        .clone();
    assert_eq!(
        d["range"],
        json!({"start": {"line": 7, "character": 15}, "end": {"line": 7, "character": 20}})
    );
    let reply = ed.ask(
        "textDocument/codeAction",
        json!({"textDocument": {"uri": uri}, "range": d["range"], "context": {"diagnostics": [d]}}),
    );
    let actions = reply["result"].as_array().unwrap();
    assert_eq!(actions.len(), 1, "{reply}");
    assert_eq!(actions[0]["title"], "Change to `words`");
    assert_eq!(actions[0]["kind"], "quickfix");
    let edit = &actions[0]["edit"]["changes"][uri.as_str()][0];
    assert_eq!(edit["newText"], ".words");
}

// ------------------------------------------- what the editors found wanting

/// The binary, with what it is given on its standard input: its exit, its
/// standard output and its standard error.
fn leash(args: &[&str], input: Option<&str>) -> (i32, String, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    if let Some(text) = input {
        stdin.write_all(text.as_bytes()).unwrap();
    }
    drop(stdin);
    let o = child.wait_with_output().unwrap();
    (
        o.status.code().unwrap(),
        String::from_utf8_lossy(&o.stdout).to_string(),
        String::from_utf8_lossy(&o.stderr).to_string(),
    )
}

/// A file of a folder, as this system writes it.
fn within(folder: &str, file: &str) -> String {
    let at = std::path::Path::new(folder).join(file);
    at.to_str().unwrap().to_string()
}

/// A mistake of the types in an `ensure`, and one of the rules lower down.
const TWO_PASSES: &str = r#"use roles { owner }
agent a { provider: http url: "http://agent.invalid" on fail { retry 1 notify owner "x" abort } }

workflow w(name: Text) -> Text {
  agent: a
  note: Text = task draft {
    goal: "a note for {name}"
    ensure note.contains(name) else "names the person"
    ensure note.wrds <= 40 else "at most forty words"
  }
  let z = missing + 1
  return note
}
"#;

/// `leash check` says each error where it is written, with its column and
/// the line marked under it; and every pass that can still be made speaks,
/// not only the first, with what could not be checked said.
#[test]
fn check_says_every_error_where_it_is_written() {
    let p = program("check-place", TWO_PASSES);
    let (code, out, err) = leash(&["check", &p], None);
    assert_eq!(code, 1, "{out}{err}");
    let main = within(&p, "main.leash");
    let want = format!(
        "{main}:9:16: a Text has no `.wrds` (did you mean `words`?)\n       9 |     ensure note.wrds <= 40 else \"at most forty words\"\n         |                ^^^^^\n{main}:11:11: `missing` is read before anything produces it\n      11 |   let z = missing + 1\n         |           ^^^^^^^\nnot checked until these are fixed: where each agent's failure goes, where text from outside goes\n2 error(s): nothing was run\n"
    );
    assert_eq!(err, want);
    // A command that runs the program says it the same way.
    let (code, _, err) = leash(&["plan", &p], None);
    assert_eq!(code, 1);
    assert!(err.contains(&format!("{main}:9:16: ")), "{err}");
}

/// A file with no program around it is a program of its own: the files
/// beside it are not read. A folder with no `main.leash` is not a program,
/// and is told so. A file of a program is checked with its program.
#[test]
fn a_file_alone_is_a_program_and_a_folder_without_main_is_not() {
    let dir = scratch("alone");
    std::fs::write(dir.join("alone.leash"), CLEAN).unwrap();
    std::fs::write(dir.join("broken.leash"), "use roles { owner }\nmain( {\n").unwrap();
    let alone = dir.join("alone.leash").to_string_lossy().to_string();
    let (code, out, err) = leash(&["check", &alone], None);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.starts_with("ok: 1 workflow(s)"), "{out}");
    let report = analyze(&alone);
    assert!(report.diagnostics.is_empty(), "{}", report.text());

    let (code, _, err) = leash(&["check", &dir.to_string_lossy()], None);
    assert_eq!(code, 1);
    assert!(
        err.contains("no main.leash here, so this folder is not a program: a program is a folder whose entry is its `main.leash`"),
        "{err}"
    );
    assert!(!err.contains("No such file"), "{err}");

    let prog = program("whole", CLEAN);
    std::fs::create_dir_all(format!("{prog}/lib")).unwrap();
    std::fs::write(
        format!("{prog}/lib/twice.leash"),
        "public fn twice(n: Int) -> Int = n * 2\n",
    )
    .unwrap();
    let (code, out, err) = leash(&["check", &format!("{prog}/lib/twice.leash")], None);
    assert_eq!(code, 0, "{out}{err}");
    assert!(
        out.starts_with(&format!(
            "checking the program in {prog}, which {prog}/lib/twice.leash is part of\nok: 1 workflow(s)"
        )),
        "{out}"
    );
    // The analyzer reads it with its program too.
    let (_, out, _) = leash(
        &[
            "analyze",
            &format!("{prog}/lib/twice.leash"),
            "--json",
            "yes",
        ],
        None,
    );
    let v: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["files"][0], within(&prog, "main.leash"), "{v}");
}

/// `leash fmt -` lays out its standard input on its standard output; `fmt`
/// takes several paths.
#[test]
fn fmt_reads_standard_input_and_several_paths() {
    let messy = "workflow main() -> Int {\nreturn 1\n}\n";
    let laid = "workflow main() -> Int {\n  return 1\n}\n";
    assert_eq!(
        leash(&["fmt", "-"], Some(messy)),
        (0, laid.to_string(), String::new())
    );
    assert_eq!(leash(&["fmt", "-", "--check", "yes"], Some(messy)).0, 1);
    assert_eq!(leash(&["fmt", "--check", "-"], Some(laid)).0, 0);
    let (code, out, err) = leash(&["fmt", "-"], Some("say \"open\n"));
    assert_eq!((code, out.as_str()), (1, ""), "{err}");
    assert!(err.starts_with("<stdin>: "), "{err}");

    let dir = scratch("fmt-paths");
    std::fs::write(dir.join("a.leash"), messy).unwrap();
    std::fs::write(dir.join("b.leash"), laid).unwrap();
    let (a, b) = (dir.join("a.leash"), dir.join("b.leash"));
    let (code, out, _) = leash(
        &[
            "fmt",
            &a.to_string_lossy(),
            &b.to_string_lossy(),
            "--check",
            "yes",
        ],
        None,
    );
    assert_eq!(code, 1);
    assert!(out.ends_with("2 file(s), 1 to format\n"), "{out}");
    let (code, _, _) = leash(&["fmt", &a.to_string_lossy(), &b.to_string_lossy()], None);
    assert_eq!(code, 0);
    assert_eq!(std::fs::read_to_string(&a).unwrap(), laid);
}

/// Every remark has a place: what the language declares itself (the type
/// of `version_deployed`) is not said to be unused, with no line.
#[test]
fn every_remark_has_a_line() {
    for entry in std::fs::read_dir("examples").unwrap() {
        let dir = entry.unwrap().path();
        let report = analyze(&dir.to_string_lossy());
        for d in &report.diagnostics {
            assert!(d.line > 0, "{}: {} has no line", d.file, d.message);
        }
    }
    let p = program(
        "unused-type",
        &CLEAN.replace("rule short", "type Spare { x: Int }\nrule short"),
    );
    has(&said(&p), "warning unused 5:6 type `Spare` is never used");
}

/// An editor's session on a program of two files, one of which has an
/// error.
fn open(ed: &mut Editor, files: &[(&std::path::Path, &str)]) {
    ed.ask("initialize", json!({"capabilities": {}}));
    ed.say("initialized", json!({}));
    for (path, text) in files {
        ed.say(
            "textDocument/didOpen",
            json!({"textDocument": {"uri": leash::lsp::uri_of(path), "text": text}}),
        );
        ed.told(files.len());
    }
}

const HOVERED: &str = r#"use roles { owner }
agent a { provider: http url: "http://agent.invalid" on fail { retry 1 notify owner "x" abort } }

workflow w(name: Text) -> Text {
  agent: a
  note: Text = task draft {
    goal: "a note for {name}"
    ensure note.words <= 40 else "at most forty words"
  }
  let shout = note.upper
  return shout
}
"#;

/// Hover on a name an item binds says what it is and its type.
#[test]
fn hover_on_a_local_says_what_it_is() {
    let dir = scratch("hover-local");
    let main = dir.join("main.leash");
    std::fs::write(&main, HOVERED).unwrap();
    let mut ed = Editor::start();
    open(&mut ed, &[(&main, HOVERED)]);
    let uri = leash::lsp::uri_of(&main);
    let mut hover = |line: u64, character: u64| {
        let r = ed.ask(
            "textDocument/hover",
            json!({"textDocument": {"uri": uri}, "position": {"line": line, "character": character}}),
        );
        r["result"]["contents"]["value"]
            .as_str()
            .unwrap_or("")
            .to_string()
    };
    assert_eq!(
        hover(9, 15),
        "```leash\nnote: Text\n```\nthe result of task `draft`"
    );
    assert_eq!(
        hover(5, 3),
        "```leash\nnote: Text\n```\nthe result of task `draft`"
    );
    assert_eq!(hover(10, 10), "```leash\nshout: Text\n```\na `let`");
    assert_eq!(
        hover(6, 25),
        "```leash\nname: Text\n```\nan input of workflow `w`"
    );
    // A declaration is still said as it is declared.
    assert_eq!(hover(3, 9), "```leash\nworkflow w(name: Text) -> Text\n```");
}

/// The edit that lays a file out ends at the file's last character, not
/// past it.
#[test]
fn the_formatting_edit_ends_where_the_text_does() {
    let dir = scratch("format-range");
    let main = dir.join("main.leash");
    for (text, end) in [
        (
            "workflow main() -> Int {\nreturn 1\n}\n",
            json!({"line": 3, "character": 0}),
        ),
        (
            "workflow main() -> Int {\nreturn 1\n}",
            json!({"line": 2, "character": 1}),
        ),
        (
            "workflow main() -> Text {\nreturn \"é😀\"\n  }",
            json!({"line": 2, "character": 3}),
        ),
    ] {
        std::fs::write(&main, text).unwrap();
        let mut ed = Editor::start();
        open(&mut ed, &[(&main, text)]);
        let laid = ed.ask(
            "textDocument/formatting",
            json!({"textDocument": {"uri": leash::lsp::uri_of(&main)}}),
        );
        assert_eq!(laid["result"][0]["range"]["end"], end, "{text:?}");
    }
}

/// A rename in a program with an error is made where no file it writes in
/// has one; elsewhere it is refused, in a few words an editor can show.
#[test]
fn a_rename_is_made_where_the_errors_are_not() {
    let dir = scratch("rename-errors");
    std::fs::create_dir_all(dir.join("lib")).unwrap();
    let main = r#"use roles { owner }

main(topic: Text) -> Text {
  access { decide: [owner] }
  let title = topic.upper
  return title
}

test "plays" {
  run main(topic: "x") as owner
  expect done
}
"#;
    let other = "public fn broken() -> Int = missing + 1\n";
    std::fs::write(dir.join("main.leash"), main).unwrap();
    std::fs::write(dir.join("lib/other.leash"), other).unwrap();
    let (m, o) = (dir.join("main.leash"), dir.join("lib/other.leash"));
    let mut ed = Editor::start();
    open(&mut ed, &[(&m, main), (&o, other)]);
    let at = |path: &std::path::Path, line: u64, character: u64| json!({"textDocument": {"uri": leash::lsp::uri_of(path)}, "position": {"line": line, "character": character}});
    let ready = ed.ask("textDocument/prepareRename", at(&m, 4, 7));
    assert_eq!(ready["result"]["placeholder"], "title", "{ready}");
    let mut asked = at(&m, 4, 7);
    asked["newName"] = json!("heading");
    let renamed = ed.ask("textDocument/rename", asked);
    let edits = &renamed["result"]["changes"][leash::lsp::uri_of(&m)];
    assert_eq!(edits.as_array().map(Vec::len), Some(2), "{renamed}");

    let refused = ed.ask("textDocument/prepareRename", at(&o, 0, 12));
    assert_eq!(refused["error"]["code"], -32803, "{refused}");
    assert_eq!(
        refused["error"]["message"],
        "other.leash has an error (line 1): fix it, then rename"
    );
}

/// The program of a file, as the editors find it: the nearest folder with
/// a `main.leash`; a `workspace.leash` is the workspace of its folder.
#[test]
fn the_program_of_a_file_is_found_as_the_editors_find_it() {
    let dir = scratch("roots");
    std::fs::create_dir_all(dir.join("care/tasks")).unwrap();
    std::fs::write(
        dir.join("workspace.leash"),
        "workspace w { members: [\"care\"] }\n",
    )
    .unwrap();
    std::fs::write(dir.join("care/main.leash"), CLEAN).unwrap();
    std::fs::write(dir.join("care/tasks/t.leash"), "").unwrap();
    std::fs::write(dir.join("loose.leash"), "").unwrap();
    assert_eq!(leash::program_of(&dir.join("workspace.leash")), dir);
    assert_eq!(
        leash::program_of(&dir.join("care/tasks/t.leash")),
        dir.join("care")
    );
    assert_eq!(
        leash::program_of(&dir.join("care/main.leash")),
        dir.join("care")
    );
    assert_eq!(
        leash::program_of(&dir.join("loose.leash")),
        dir.join("loose.leash")
    );
}

/// A schedule at a shift has its moments from there: the analyzer said its
/// `cron` was empty, on every program that has one.
#[test]
fn a_schedule_at_a_shift_is_not_said_to_have_no_moment() {
    let at = |shift: &str, last: &str| {
        format!(
            "use roles {{ owner }}\n\nshift day cron \"30 7 * * *\"\n\nworkflow a() -> Text {{\n  schedule shift {shift} as owner\n  return {last}\n}}\n"
        )
    };
    let sound = said(&program("shift", &at("day", "\"x\"")));
    assert!(!sound.iter().any(|s| s.contains("error")), "{sound:#?}");
    // Nor beside another mistake, which is the one to read.
    let other = said(&program("shift-other", &at("day", "nobody")));
    has(&other, "nobody");
    assert!(
        !other.iter().any(|s| s.contains("five fields")),
        "{other:#?}"
    );
    has(
        &said(&program("shift-unknown", &at("night", "\"x\""))),
        "no shift `night` is declared",
    );
}

/// A mistake in a test is shown on the line it is on, not where the test or
/// its run begins, though the same word stands earlier as a name of a field.
#[test]
fn a_mistake_in_a_test_points_at_its_own_line() {
    let main = r#"use roles { owner }
type Pair { x: Int, y: Int }
main(p: Pair) -> Int {
  return p.x + p.y
}
test "adds" {
  run main(p: Pair { x: 1, y: 2 }) as owner
  expect result == 3
  run main(p: Pair { x: 1, y: x }) as owner
  expect result == 2
}
"#;
    let all = said(&program("test-line", main));
    has(&all, " 9:31 test \"adds\": `x` is not defined here");
}

/// `/// Deprecated: use reserve`: told wherever it is still used, and not
/// where it is declared or played by a test.
#[test]
fn what_is_on_its_way_out_is_told_where_it_is_still_used() {
    let path = program(
        "going",
        r#"use roles { owner }

/// How long a stay is.
///
/// Deprecated: use `nights`,
/// which counts them right.
fn length(n: Int) -> Int = n
fn nights(n: Int) -> Int = n

/// Books a room.
/// Deprecated: use reserve
workflow book(n: Int) -> Int {
  access { run: [owner] }
  return length(n)
}
workflow reserve(n: Int) -> Int {
  access { run: [owner] }
  return nights(n)
}

api hotel {
  url: "https://hotel.example.com"
  tool rooms(city: Text) -> Text get "/rooms" "The rooms that are not Deprecated: all of them."
  tool search(city: Text) -> Text get "/search" "Deprecated: use rooms"
}

main(n: Int, city: Text) -> Int {
  access { run: [owner] }
  run book(n: n) -> a
  run reserve(n: n) -> b
  call search(city: city) -> found: Text
  call rooms(city: city) -> all: Text
  let length = 3
  return a + b + found.len + all.len + length
}

test "still played" {
  tool search returns "x"
  tool rooms returns "y"
  run book(n: 1) as owner
  expect result == 1
}
"#,
    );
    let all: Vec<String> = said(&path)
        .into_iter()
        .filter(|l| l.contains("deprecated"))
        .collect();
    let want = [
        "warning deprecated 14:10 fn `length` is on its way out: use `nights`, which counts them right.",
        "warning deprecated 29:7 workflow `book` is on its way out: use reserve",
        "warning deprecated 31:8 tool `search` is on its way out: use rooms",
    ];
    for w in want {
        has(&all, w);
    }
    assert_eq!(all.len(), 3, "{all:#?}");
}

#[test]
fn an_endpoint_says_that_it_is_on_its_way_out() {
    let program = |above: &str| {
        let text = format!("use roles {{ web }}\n{above}main(n: Int) -> Int {{ access {{ run: [web] }} expose \"/n\" as web {{ key: K }} return n }}");
        let p = leash::Program::parse(&text).unwrap();
        let w = &p.file.workflows[0];
        leash::endpoint::openapi(&p.file, w, &w.body.exposes[0], &p.plan)
    };
    let said = program("/// Counts.\n/// Deprecated: use /m\n");
    assert_eq!(said["paths"]["/n"]["post"]["deprecated"], true);
    let said = program("/// Counts.\n");
    assert!(said["paths"]["/n"]["post"]["deprecated"].is_null());
}

/// A `stop` that names a call ends that call alone, and an `undo` ahead of it
/// is of what is around them.
#[test]
fn a_stop_of_a_call_whose_undo_is_ahead_of_it() {
    let src = r#"use roles { owner }
tools t {
  url: "http://127.0.0.1:1"
  tool book(key: Text) -> Text once "Books."
  tool cancel(key: Text) -> Text once "Cancels by the key."
}

main() {
  parallel {
    let key = uuid()
    undo { call cancel(key: key) }
    call book(key: key) -> booked: Text
    say "booked: {booked ?? "nothing"}"
  } and {
    ask owner -> no: Text { show: "Stop?" }
    stop booked
  }
  parallel {
    parallel trip { let other = uuid()  undo { call cancel(key: other) }  call book(key: other) -> second: Text }
    call book(key: "a") -> third: Text
    undo { call cancel(key: "a") }
    call book(key: "b") -> fourth: Text
    undo { call cancel(key: "b") }
  } and {
    ask owner -> off: Text { show: "Stop?" }
    stop trip
    stop fourth
  }
}

test "it plays" {
  run main() as owner
  tool book returns "B"
  answer no with provide "x"
  answer off with provide "x"
  expect called book 4 times
}
"#;
    let all = said(&program("stop-ahead", src));
    let late: Vec<_> = all.iter().filter(|a| a.contains("late-undo")).collect();
    assert_eq!(late.len(), 1, "{all:#?}");
    has(
        &all,
        "hint late-undo 12:10 `stop booked` ends this call alone, and the `undo` ahead of it belongs to what is around them",
    );
}
