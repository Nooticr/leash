//! What an editor is offered while a line is typed: by the place, and by
//! the type of the value before a `.`.

use leash::offers::offers;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const OFFICE: &str = r##"use roles { owner, editor }

type Fact { source: Url, quote: Text }

type Lead { name: Text, company: Text, fact: Fact?, tags: List<Text> }

enum Verdict {
  Keep(why: Text)
  Drop
}

trait Summary {
  fn line(self) -> Text
}

impl Lead {
  fn label(self) -> Text = "{self.name} of {self.company}"
}

impl Summary for Lead {
  fn line(self) -> Text = self.name
}

agent desk {
  provider: anthropic
  model: "claude-haiku-5-5"
  key: ANTHROPIC_API_KEY
  on fail {
    retry 1
    notify owner "It did not get there"
    abort
  }
}

team {
  goal: "Leads worth writing to"
  metric leads_kept: Int = 0
}

signal kept: Text

fn shout(text: Text) -> Text = text.upper

workflow main(segment: Text, n: Int) -> List<Lead> {
  agent: desk
  access { run: [owner]  decide: [owner] }

  task find -> leads: List<Lead> {
    goal: "Find {n} people in {segment}"
    ensure leads.len >= n
  }
  let best = leads.at(1)
  let line = best.label()
  post leads_kept += leads.len
  emit kept(shout(line))
  ensure line.exists
  return leads
}

test "one lead" {
  run main(segment: "bakers", n: 1) as owner
  task find returns [{ name: "Ana", company: "Nord", fact: none, tags: [] }]
  expect done
  expect leads_kept == 1
}
"##;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("leash-offers-{}", std::process::id()));
    let dir = dir.join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.leash"), OFFICE).unwrap();
    // As an editor does: the program is read whole before a line of it
    // is typed again.
    offers(&dir.join("main.leash"), 0, 0);
    dir
}

/// What is offered where `§` stands, once `old` has become `new` in the
/// program: the labels, in the order they are given.
fn offered(dir: &Path, old: &str, new: &str) -> Vec<String> {
    assert!(OFFICE.contains(old), "`{old}` is not in the program");
    let text = OFFICE.replacen(old, new, 1);
    let off = text.find('§').expect("no place is marked");
    let text = text.replacen('§', "", 1);
    let file = dir.join("main.leash");
    std::fs::write(&file, &text).unwrap();
    let line = text[..off].matches('\n').count();
    let start = text[..off].rfind('\n').map_or(0, |n| n + 1);
    let character = text[start..off].chars().map(char::len_utf16).sum();
    offers(&file, line, character)
        .into_iter()
        .map(|o| o.label)
        .collect()
}

fn has(labels: &[String], all: &[&str]) {
    for w in all {
        assert!(
            labels.iter().any(|l| l == w),
            "`{w}` is not offered: {labels:?}"
        );
    }
}

fn lacks(labels: &[String], none: &[&str]) {
    for w in none {
        assert!(
            !labels.iter().any(|l| l == w),
            "`{w}` is offered: {labels:?}"
        );
    }
}

/// After a `.`, what the value has: by its type, as the compiler knows it.
#[test]
fn a_value_is_offered_its_own_fields_and_methods() {
    let dir = scratch("members");
    // A name a `let` binds: a Lead, with its fields, its methods and its
    // trait's.
    let lead = offered(&dir, "let line = best.label()", "let line = best.§");
    has(
        &lead,
        &["name", "company", "fact", "tags", "label", "line", "exists"],
    );
    lacks(&lead, &["len", "upper", "source", "workflow", "desk"]);
    // The same while its name is half typed.
    let half = offered(&dir, "let line = best.label()", "let line = best.la§");
    assert_eq!(half, lead);
    // What a task gives: a list.
    let list = offered(&dir, "ensure leads.len >= n", "ensure leads.§ >= n");
    has(&list, &["len", "first", "last", "all", "map", "filter"]);
    lacks(&list, &["name", "upper", "sum"]);
    // A field of a field, and a text.
    let text = offered(&dir, "let line = best.label()", "let line = best.name.§");
    has(&text, &["upper", "len", "contains", "words"]);
    lacks(&text, &["company", "first"]);
    // A value that may be none says only whether it is there; read with
    // `?.`, it is what it would be.
    let maybe = offered(&dir, "let line = best.label()", "let line = best.fact.§");
    assert_eq!(maybe, ["exists", "or"]);
    let there = offered(&dir, "let line = best.label()", "let line = best.fact?.§");
    has(&there, &["source", "quote"]);
    lacks(&there, &["name"]);
    // An input, inside a text.
    let input = offered(&dir, "people in {segment}", "people in {segment.§}");
    has(&input, &["upper", "len"]);
    lacks(&input, &["name"]);
    // `self`, in a method.
    let own = offered(&dir, "-> Text = self.name", "-> Text = self.§");
    has(&own, &["name", "company", "label", "line"]);
    lacks(&own, &["upper"]);
    // A test reads the values of the run it plays.
    let played = offered(&dir, "expect done", "expect leads.§\n  expect done");
    has(&played, &["len", "first"]);
    lacks(&played, &["name"]);
    // A value the place alone cannot tell: whatever a value may have.
    let any = offered(&dir, "emit kept(shout(line))", "emit kept(shout(line).§)");
    has(&any, &["name", "quote", "label", "upper", "len", "first"]);
    lacks(&any, &["workflow", "desk", "main"]);
}

/// A word says what comes after it.
#[test]
fn a_word_says_what_follows_it() {
    let dir = scratch("words");
    assert_eq!(offered(&dir, "agent: desk", "agent: §"), ["desk"]);
    assert_eq!(offered(&dir, "let best = leads.at(1)", "run §"), ["main"]);
    assert_eq!(
        offered(&dir, "post leads_kept += leads.len", "post §"),
        ["leads_kept"]
    );
    assert_eq!(offered(&dir, "emit kept(shout(line))", "emit §"), ["kept"]);
    assert_eq!(
        offered(&dir, "notify owner \"It", "notify § \"It"),
        ["editor", "owner"]
    );
    assert_eq!(
        offered(&dir, "n: 1) as owner", "n: 1) as §"),
        ["editor", "owner"]
    );
    assert_eq!(
        offered(&dir, "run: [owner]", "run: [§]"),
        ["editor", "owner"]
    );
    // In a test, a step is said by its name.
    assert_eq!(
        offered(&dir, "task find returns", "task § returns"),
        ["find"]
    );
    assert_eq!(
        offered(&dir, "expect done", "expect event task.done in §"),
        ["find"]
    );
    // A run that another began, and one to go back to.
    assert_eq!(
        offered(&dir, "expect done", "run §\n  expect done"),
        ["begun", "above", "main"]
    );
    for word in ["begun", "above"] {
        let line = format!("run {word} §\n  expect done");
        assert_eq!(offered(&dir, "expect done", &line), ["main"]);
    }
    // After `impl`: what a type may answer to, and the types.
    let answers = offered(&dir, "impl Summary for Lead", "impl §");
    has(&answers, &["Summary", "Lead", "Fact"]);
    let whose = offered(&dir, "impl Summary for Lead", "impl Summary for §");
    has(&whose, &["Lead", "Fact", "Text"]);
    lacks(&whose, &["Summary", "desk"]);
}

/// Where a type is written, the types: the language's and the program's.
#[test]
fn a_model_is_offered_by_what_it_does() {
    let dir = scratch("models");
    // After `hub::`, the kinds; after a kind, the catalogue's models of it.
    let kinds = offered(&dir, "model: \"claude-haiku-5-5\"", "model: hub::§");
    assert_eq!(
        kinds,
        [
            "text",
            "speech_to_text",
            "text_to_speech",
            "text_to_image",
            "embedding"
        ]
    );
    let texts = offered(&dir, "model: \"claude-haiku-5-5\"", "model: hub::text::§");
    has(&texts, &["qwen_0_5b", "smollm_360m", "gemma_1b"]);
    lacks(&texts, &["whisper_tiny", "sdxs"]);
    let ears = offered(
        &dir,
        "model: \"claude-haiku-5-5\"",
        "model: hub::speech_to_text::§",
    );
    has(&ears, &["whisper_tiny", "whisper_base"]);
    lacks(&ears, &["qwen_0_5b"]);
    // Half a name typed: still the models of that kind.
    let typed = offered(
        &dir,
        "model: \"claude-haiku-5-5\"",
        "model: hub::text_to_image::sd§",
    );
    has(&typed, &["sdxs", "sd_turbo"]);
    // And at the top of a file, where a model is named for several agents.
    let top = offered(
        &dir,
        "type Fact {",
        "let small = await hub::text_to_speech::§\n\ntype Fact {",
    );
    has(&top, &["tiny_voca", "kokoro"]);
    // What an agent's settings are, where they are written.
    has(
        &offered(&dir, "model: \"claude-haiku-5-5\"", "model: §"),
        &["hub"],
    );
    assert_eq!(
        offered(&dir, "model: \"claude-haiku-5-5\"", "does: §"),
        [
            "text",
            "speech_to_text",
            "text_to_speech",
            "text_to_image",
            "embedding"
        ]
    );
    has(
        &offered(&dir, "provider: anthropic", "provider: §"),
        &["anthropic", "openai", "local"],
    );
    has(
        &offered(&dir, "  model: \"claude-haiku-5-5\"", "  §"),
        &["does", "voice", "size", "language", "model"],
    );
}

#[test]
fn a_type_is_offered_where_a_type_is_written() {
    let dir = scratch("types");
    for (old, new) in [
        ("main(segment: Text, n: Int)", "main(segment: §, n: Int)"),
        ("-> leads: List<Lead> {", "-> leads: § {"),
        ("-> leads: List<Lead> {", "-> leads: List<§> {"),
        ("-> List<Lead> {", "-> § {"),
        ("type Fact { source: Url,", "type Fact { source: §,"),
        ("Keep(why: Text)", "Keep(why: §)"),
        ("signal kept: Text", "signal kept: §"),
        ("fn shout(text: Text)", "fn shout(text: §)"),
    ] {
        let types = offered(&dir, old, new);
        has(&types, &["Text", "Int", "List", "Lead", "Fact", "Verdict"]);
        lacks(&types, &["desk", "main", "owner", "let", "segment", "Keep"]);
    }
    // A key of a task is not a type's place.
    let goal = offered(&dir, "goal: \"Find {n} people in {segment}\"", "goal: §");
    lacks(&goal, &["Int", "List"]);
    has(&goal, &["segment", "n", "shout"]);
}

/// At the beginning of a line, the words that begin a line there.
#[test]
fn a_line_begins_with_the_words_of_its_place() {
    let dir = scratch("lines");
    // The top of a file.
    let top = offered(&dir, "signal kept: Text", "signal kept: Text\n§");
    has(&top, &["workflow", "type", "enum", "agent", "test", "impl"]);
    lacks(&top, &["ensure", "expect", "provider", "desk", "Lead"]);
    // A test.
    let test = offered(&dir, "  expect done", "  §\n  expect done");
    assert_eq!(
        test,
        [
            "run", "fork", "given", "tool", "task", "judge", "trusted", "answer", "later",
            "cancel", "expect", "tenant", "trial", "webhook", "events", "connect"
        ]
    );
    // An agent.
    let agent = offered(&dir, "  provider: anthropic", "  §\n  provider: anthropic");
    has(&agent, &["provider", "model", "key", "on", "max_turns"]);
    lacks(&agent, &["task", "goal", "desk"]);
    // A task.
    let task = offered(&dir, "    ensure leads.len >= n", "    §");
    has(
        &task,
        &["goal", "tools", "ensure", "label", "leads", "segment"],
    );
    lacks(&task, &["workflow", "provider", "expect"]);
    // What a `call` does when its tool fails, and what is said of a failure.
    let call = "  call look(q: segment) -> seen: Text? {\n    §\n  }\n  let line = best.label()";
    let call = offered(&dir, "  let line = best.label()", call);
    assert_eq!(call, ["within", "quiet", "on"]);
    let fails = "  on fail transient {\n    §\n  }\n  let line = best.label()";
    let fails = offered(&dir, "  let line = best.label()", fails);
    has(&fails, &["retry", "backoff", "wait", "notify", "skip"]);
    lacks(&fails, &["task", "goal"]);
    // A type declares its own names: nothing is offered for one.
    assert!(offered(&dir, "{ source: Url,", "{ §source: Url,").is_empty());
    // A workflow: its steps, the names bound above the line, and what the
    // program declares. A name bound below is not yet one.
    let step = offered(
        &dir,
        "  let line = best.label()",
        "  §\n  let line = best.label()",
    );
    has(
        &step,
        &[
            "task",
            "let",
            "ensure",
            "return",
            "segment",
            "n",
            "leads",
            "best",
            "leads_kept",
            "shout",
            "Lead",
            "Keep",
        ],
    );
    lacks(
        &step,
        &["line", "provider", "expect", "owner", "label", "type"],
    );
    // A value in the middle of a line: no word that begins a step.
    let value = offered(&dir, "let line = best.label()", "let line = §");
    has(&value, &["best", "leads", "segment", "shout", "none", "if"]);
    lacks(&value, &["task", "ensure", "line", "owner"]);
}

/// A text and a comment are not the program: nothing is offered in them.
#[test]
fn nothing_is_offered_in_a_text_or_a_comment() {
    let dir = scratch("prose");
    assert!(offered(&dir, "goal: \"Find {n}", "goal: \"Fi§nd {n}").is_empty());
    assert!(offered(&dir, "agent: desk", "agent: desk // the de§").is_empty());
    // Inside a value of the text, it is the program again.
    let value = offered(&dir, "people in {segment}", "people in {§}");
    has(&value, &["segment", "n", "shout"]);
}

/// While a line is half typed the program cannot be put together: what
/// is offered comes from the program as it last could.
#[test]
fn a_program_that_is_half_typed_is_answered_from_what_it_was() {
    let dir = scratch("half");
    // Two lines broken at once, and the place is in the second.
    let text = OFFICE
        .replace("ensure line.exists", "ensure (")
        .replace("agent: desk", "agent: ");
    let file = dir.join("main.leash");
    std::fs::write(&file, &text).unwrap();
    let off = text.find("agent: ").unwrap() + "agent: ".len();
    let line = text[..off].matches('\n').count();
    let start = text[..off].rfind('\n').map_or(0, |n| n + 1);
    let labels: Vec<String> = offers(&file, line, off - start)
        .into_iter()
        .map(|o| o.label)
        .collect();
    assert_eq!(labels, ["desk"]);
}

/// An editor, as the server sees one: messages on its stdin, answers on
/// its stdout.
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
        loop {
            let reply = self.read();
            if reply.get("id").is_some_and(|i| *i == json!(id)) {
                return reply;
            }
        }
    }

    /// Types `new` where `old` was, and asks what could be written where
    /// `§` stands: the labels, and what is said of each.
    fn types(&mut self, uri: &str, old: &str, new: &str) -> Vec<(String, String)> {
        let text = OFFICE.replacen(old, new, 1);
        let off = text.find('§').unwrap();
        let text = text.replacen('§', "", 1);
        let line = text[..off].matches('\n').count();
        let start = text[..off].rfind('\n').map_or(0, |n| n + 1);
        let character: usize = text[start..off].chars().map(char::len_utf16).sum();
        self.say(
            "textDocument/didChange",
            json!({"textDocument": {"uri": uri}, "contentChanges": [{"text": text}]}),
        );
        let reply = self.ask(
            "textDocument/completion",
            json!({"textDocument": {"uri": uri}, "position": {"line": line, "character": character}}),
        );
        reply["result"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| {
                (
                    i["label"].as_str().unwrap().to_string(),
                    i["detail"].as_str().unwrap_or("").to_string(),
                )
            })
            .collect()
    }
}

/// The same over the wire: the editor holds a text the disk does not, a
/// `.` asks, and the answer says what each thing is.
#[test]
fn an_editor_is_offered_what_fits_the_place() {
    let dir = scratch("wire");
    let uri = leash::lsp::uri_of(&dir.join("main.leash"));
    let mut ed = Editor::start();
    let hello = ed.ask("initialize", json!({"capabilities": {}}));
    assert_eq!(
        hello["result"]["capabilities"]["completionProvider"]["triggerCharacters"],
        json!([".", ":"])
    );
    ed.say("initialized", json!({}));
    ed.say(
        "textDocument/didOpen",
        json!({"textDocument": {"uri": uri, "text": OFFICE}}),
    );
    let lead = ed.types(&uri, "let line = best.label()", "let line = best.§");
    let said = |label: &str| {
        lead.iter()
            .find(|(l, _)| l == label)
            .map(|(_, d)| d.as_str())
    };
    assert_eq!(said("company"), Some("Text"));
    assert_eq!(said("fact"), Some("Fact?"));
    assert_eq!(said("label"), Some("fn label() -> Text"));
    assert_eq!(said("upper"), None);
    // The line was never whole in this editor: the agents come from the
    // program as it was opened.
    let agents = ed.types(&uri, "agent: desk", "agent: §");
    assert_eq!(agents, [("desk".to_string(), "agent".to_string())]);
    // And the names of a workflow, each with its type.
    let names = ed.types(&uri, "let line = best.label()", "let line = §");
    let said = |label: &str| {
        names
            .iter()
            .find(|(l, _)| l == label)
            .map(|(_, d)| d.as_str())
    };
    assert_eq!(said("best"), Some("Lead"));
    assert_eq!(said("leads"), Some("List<Lead>"));
    assert_eq!(said("n"), Some("Int"));
    assert_eq!(said("leads_kept"), Some("metric: Int"));
    assert_eq!(said("shout"), Some("fn shout(text: Text) -> Text"));
    let _ = ed.ask("shutdown", json!({}));
    ed.say("exit", json!({}));
    let _ = ed.child.wait();
}

/// Asked at every line's end and after every `.` of every example, the
/// server answers: a place it cannot read is a place with nothing to offer.
#[test]
fn every_place_of_the_examples_has_an_answer() {
    let every = std::env::var("EVERY").is_ok();
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    let mut asked = 0;
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(&examples)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .collect();
    dirs.sort();
    for dir in dirs {
        let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "leash"))
            .collect();
        files.sort();
        for file in files {
            let text = std::fs::read_to_string(&file).unwrap();
            for (n, row) in text.lines().enumerate() {
                let mut units = 0;
                for c in row.chars() {
                    units += c.len_utf16();
                    if every || c == '.' {
                        offers(&file, n, units);
                        asked += 1;
                    }
                }
                offers(&file, n, units);
                asked += 1;
            }
        }
    }
    assert!(asked > 1000, "only {asked} places were asked");
}
