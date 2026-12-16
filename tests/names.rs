//! Find references and rename, as an editor asks for them: every kind of
//! name, across the files of a program. A rename is applied to the files
//! and the program's own `test` blocks are played again: the program says
//! the same thing under its new names.

use leash::names::{references, renamable, rename, Edit};
use leash::Program;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const MODEL: &str = r##"// What a report is made of.
public type Section { title: Text, parts: List<Section> }

public type Source { name: Text, year: Int }

public type Page<T> { items: List<T>, more: Int }

public enum Checked<T> {
  Fine(value: T)
  Off(why: Text)
}

public trait Summary {
  fn line(self) -> Text
  fn bullet(self) -> Text = "- {self.line()}"
}

impl Section {
  fn size(self) -> Int = 1 + self.parts.map(p => p.size()).sum
  fn deeper(self, by: Int) -> Int = self.size() + by
}

impl Summary for Section {
  fn line(self) -> Text = "{self.title} ({self.size() - 1} below)"
}

impl Summary for Source {
  fn line(self) -> Text = "{self.name}, {self.year}"
}

public fn listed<T: Summary>(items: List<T>) -> Text = items.map(i => i.bullet()).join("\n")

public fn first_page<T>(all: List<T>, n: Int) -> Page<T> = Page { items: all.take(n), more: max(all.len - n, 0) }

public fn checked(s: Section, least: Int = 2) -> Checked<Section> {
  if s.parts.len < least {
    Off(why: "fewer than {least} parts")
  } else {
    Checked::Fine(s)
  }
}

public rule long(s: Section, least: Int) = s.parts.len >= least
"##;

const MAIN: &str = r##"use roles { owner }

agent writer(tone: Text = "plain") {
  provider: anthropic
  model: "claude-haiku-5-5"
  key: ANTHROPIC_API_KEY
  system: "Write in a {tone} tone."
  on fail {
    retry 2
    notify owner "The outline could not be written"
    abort
  }
}

workflow titled(section: report::parts::Section, mark: Text = "") -> text: Text {
  access { decide: [owner] }
  let text = "{mark}{section.title}"
  ensure text.exists
  return text
}

main(topic: Text, sources: List<report::parts::Source> = []) -> Text {
  agent: writer(tone: "dry")
  access { run: [owner]  decide: [owner] }

  task draft -> outline: report::parts::Section {
    goal: "Write the outline of a short report on {topic}.\nSources:\n{report::parts::listed(sources)}"
    ensure outline.parts.len >= 2 else "it has at least two parts"
    ensure report::parts::long(outline, 2)
  }

  let page = report::parts::first_page(outline.parts, 2)
  let title = outline.title
  let first = report::parts::Source { name: "none", year: 0 }
  let named = report::parts::Section { title, parts: [] }
  let verdict = match report::parts::checked(outline, least: 2) {
    report::parts::Fine(s) => "{s.size()} sections, {s.deeper(1)}"
    report::parts::Checked::Off(why) => why
  }
  run titled(section: named, mark: "# ") -> head
  ensure page.items.len > 0 else "there is something to show"

  return "{head}: {verdict}\n{report::parts::listed(page.items)}\n({page.more} more) {first.name} {sources.map(s => s.line()).join("; ")}"
}

test "an outline is measured" {
  run main(topic: "Heat pumps", sources: [report::parts::Source { name: "IEA", year: 2024 }, { name: "ADEME", year: 2023 }]) as owner
  task draft returns { title: "Thin", parts: [{ title: "Only", parts: [] }] }
    then returns {
      title: "Heat pumps",
      parts: [
        { title: "Why", parts: [] },
        { title: "How", parts: [{ title: "Air", parts: [] }] }
      ]
    }
  expect done
  expect result == "# Heat pumps: 4 sections, 5\n- Why (0 below)\n- How (1 below)\n(0 more) none IEA, 2024; ADEME, 2023"
  expect event task.attempt_failed in draft
}
"##;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("leash-names-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name);
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).unwrap();
    std::fs::create_dir_all(p.join("report")).unwrap();
    std::fs::write(p.join("report/parts.leash"), MODEL).unwrap();
    std::fs::write(p.join("main.leash"), MAIN).unwrap();
    p
}

/// Where `needle` is written for the `nth` time in a file (from 0), and
/// `into` characters further: a line and a column as an editor counts.
fn at(dir: &Path, file: &str, needle: &str, nth: usize, into: usize) -> (PathBuf, usize, usize) {
    let path = dir.join(file);
    let text = std::fs::read_to_string(&path).unwrap();
    let (off, _) = text
        .match_indices(needle)
        .nth(nth)
        .unwrap_or_else(|| panic!("`{needle}` is not written {} time(s) in {file}", nth + 1));
    let off = off + into;
    let line = text[..off].matches('\n').count();
    let start = text[..off].rfind('\n').map_or(0, |n| n + 1);
    let character = text[start..off].chars().map(char::len_utf16).sum();
    (path, line, character)
}

fn apply(edits: &[Edit]) {
    let mut files: Vec<&str> = edits.iter().map(|e| e.at.file.as_str()).collect();
    files.sort();
    files.dedup();
    for f in files {
        let mut text = std::fs::read_to_string(f).unwrap();
        let mut mine: Vec<&Edit> = edits.iter().filter(|e| e.at.file == f).collect();
        mine.sort_by_key(|e| std::cmp::Reverse(e.at.start));
        for e in mine {
            text.replace_range(e.at.start..e.at.end, &e.text);
        }
        std::fs::write(f, text).unwrap();
    }
}

fn plays(dir: &Path) {
    let p = Program::load(&dir.to_string_lossy())
        .unwrap_or_else(|e| panic!("refused:\n{}", e.join("\n")));
    let reports = p.test();
    assert!(!reports.is_empty());
    for r in reports {
        assert!(
            r.failures.is_empty(),
            "test \"{}\":\n{}",
            r.name,
            r.failures.join("\n")
        );
    }
}

fn read(dir: &Path, file: &str) -> String {
    std::fs::read_to_string(dir.join(file)).unwrap()
}

/// Renames what is written at a place, applies it, and plays the program.
fn renamed(dir: &Path, file: &str, needle: &str, nth: usize, into: usize, new: &str) -> usize {
    let (path, line, character) = at(dir, file, needle, nth, into);
    let edits = rename(&path, line, character, new)
        .unwrap_or_else(|why| panic!("`{needle}` -> `{new}` refused: {why}"));
    apply(&edits);
    plays(dir);
    edits.len()
}

fn refused(dir: &Path, file: &str, needle: &str, nth: usize, into: usize, new: &str, why: &str) {
    let (path, line, character) = at(dir, file, needle, nth, into);
    match rename(&path, line, character, new) {
        Ok(edits) => panic!(
            "`{needle}` -> `{new}` was given ({} changes), but: {why}",
            edits.len()
        ),
        Err(said) => assert!(said.contains(why), "refused, but not for `{why}`: {said}"),
    }
}

#[test]
fn the_program_plays_as_written() {
    plays(&scratch("as-written"));
}

#[test]
fn a_declaration_is_renamed_in_every_file() {
    let dir = scratch("declarations");
    let parts = "report/parts.leash";
    // A type, from where another file uses it by its path.
    assert_eq!(
        renamed(&dir, "main.leash", "parts::Section,", 0, 7, "Chapter"),
        10
    );
    assert!(read(&dir, parts).contains("public type Chapter { title: Text, parts: List<Chapter> }"));
    assert!(read(&dir, parts).contains("impl Summary for Chapter {"));
    assert!(read(&dir, "main.leash").contains("report::parts::Chapter { title, parts: [] }"));
    // An `fn`, a workflow, an agent, a rule, a trait.
    renamed(&dir, parts, "fn listed", 0, 3, "bulleted");
    assert!(read(&dir, "main.leash").contains("{report::parts::bulleted(sources)}"));
    renamed(&dir, "main.leash", "run titled", 0, 4, "headed");
    assert!(read(&dir, "main.leash").contains("workflow headed(section:"));
    renamed(&dir, "main.leash", "agent writer", 0, 6, "author");
    assert!(read(&dir, "main.leash").contains("agent: author(tone: \"dry\")"));
    renamed(&dir, parts, "rule long", 0, 5, "lengthy");
    assert!(read(&dir, "main.leash").contains("ensure report::parts::lengthy(outline, 2)"));
    renamed(&dir, parts, "trait Summary", 0, 6, "Brief");
    assert!(read(&dir, parts).contains("fn bulleted<T: Brief>(items: List<T>)"));
    assert!(read(&dir, parts).contains("impl Brief for Source {"));
    // An enum, from the middle of a path; then one of its shapes.
    renamed(&dir, "main.leash", "Checked::Off", 0, 0, "Verdict");
    assert!(read(&dir, parts).contains("-> Verdict<Chapter> {"));
    assert!(read(&dir, parts).contains("Verdict::Fine(s)"));
    renamed(&dir, "main.leash", "Verdict::Off", 0, 9, "Refused");
    assert!(read(&dir, parts).contains("  Refused(why: Text)"));
    assert!(read(&dir, parts).contains("Refused(why: \"fewer than {least} parts\")"));
    assert!(read(&dir, "main.leash").contains("report::parts::Verdict::Refused(why) => why"));
}

#[test]
fn an_input_is_renamed_where_it_is_given_by_name() {
    let dir = scratch("inputs");
    let parts = "report/parts.leash";
    // In its header, in its body, in a string, and where a caller gives it.
    assert_eq!(renamed(&dir, parts, "least: Int = 2", 0, 0, "fewest"), 4);
    assert!(read(&dir, parts).contains("\"fewer than {fewest} parts\""));
    assert!(read(&dir, "main.leash").contains("checked(outline, fewest: 2)"));
    // Another declaration's input of the same name is another name.
    assert!(read(&dir, parts)
        .contains("public rule long(s: Section, least: Int) = s.parts.len >= least"));
    // From where a caller gives it.
    renamed(&dir, "main.leash", "tone: \"dry\"", 0, 0, "voice");
    assert!(read(&dir, "main.leash").contains("agent writer(voice: Text = \"plain\") {"));
    assert!(read(&dir, "main.leash").contains("system: \"Write in a {voice} tone.\""));
    renamed(&dir, "main.leash", "sources: List", 0, 0, "cited");
    assert!(read(&dir, "main.leash").contains("run main(topic: \"Heat pumps\", cited: ["));
    assert!(read(&dir, "main.leash").contains("{cited.map(s => s.line()).join(\"; \")}"));
    renamed(&dir, "main.leash", "section: named", 0, 0, "part");
    assert!(read(&dir, "main.leash").contains("workflow titled(part: report::parts::Section,"));
    assert!(read(&dir, "main.leash").contains("\"{mark}{part.title}\""));
    // A part of a shape.
    assert_eq!(renamed(&dir, parts, "Off(why: Text)", 0, 4, "reason"), 2);
    assert!(read(&dir, parts).contains("Off(reason: \"fewer than {fewest} parts\")"));
    // What an arm calls it is the arm's own.
    assert!(read(&dir, "main.leash").contains("Off(why) => why"));
}

#[test]
fn a_local_name_is_renamed_inside_its_item_only() {
    let dir = scratch("locals");
    let main = || read(&dir, "main.leash");
    // What a task gives: where it is named and where it is read. The same
    // word in a text is a word.
    assert_eq!(renamed(&dir, "main.leash", "-> outline", 0, 3, "sketch"), 6);
    assert!(main().contains("task draft -> sketch: report::parts::Section {"));
    assert!(main().contains("The outline could not be written"));
    assert!(main().contains("Write the outline of a short report"));
    // A field given the value of the same name keeps its own.
    assert_eq!(renamed(&dir, "main.leash", "let title", 0, 4, "heading"), 2);
    assert!(main().contains("let heading = sketch.title"));
    assert!(main().contains("Section { title: heading, parts: [] }"));
    // What a run gives, what an arm takes, what a workflow gives back.
    renamed(&dir, "main.leash", "-> head", 0, 3, "top");
    assert!(main().contains("return \"{top}: {verdict}"));
    renamed(&dir, "main.leash", "Fine(s)", 0, 5, "found");
    assert!(main().contains("Fine(found) => \"{found.size()} sections, {found.deeper(1)}\""));
    // (The `s` of a function written inside a text is that function's.)
    assert!(main().contains("sources.map(s => s.line())"));
    renamed(&dir, "main.leash", "s => s.line()", 0, 0, "source");
    assert!(main().contains("sources.map(source => source.line())"));
    assert_eq!(renamed(&dir, "main.leash", "-> text", 0, 3, "shown"), 4);
    assert!(main().contains("let shown = \"{mark}{section.title}\""));
    // In a method: the same name in the method beside it is another.
    renamed(&dir, "report/parts.leash", "p => p.size()", 0, 0, "each");
    assert!(read(&dir, "report/parts.leash").contains("self.parts.map(each => each.size())"));
    renamed(&dir, "report/parts.leash", "by: Int", 0, 0, "more");
    assert!(read(&dir, "report/parts.leash")
        .contains("fn deeper(self, more: Int) -> Int = self.size() + more"));
}

#[test]
fn a_method_is_renamed_where_it_is_said_and_called() {
    let dir = scratch("methods");
    let parts = "report/parts.leash";
    assert_eq!(renamed(&dir, "main.leash", "s.size()", 0, 2, "sections"), 5);
    assert!(read(&dir, parts)
        .contains("fn sections(self) -> Int = 1 + self.parts.map(p => p.sections()).sum"));
    // A method of a trait: said by the trait, written by each type.
    assert_eq!(renamed(&dir, parts, "fn line", 0, 3, "one_line"), 5);
    assert!(read(&dir, parts).contains("\"- {self.one_line()}\""));
    assert!(read(&dir, "main.leash").contains("sources.map(s => s.one_line())"));
    refused(
        &dir,
        "main.leash",
        ".map(s",
        0,
        1,
        "each",
        "the language's own",
    );
    refused(&dir, parts, "fn bullet", 0, 3, "join", "the language's own");
    refused(
        &dir,
        parts,
        "fn bullet",
        0,
        3,
        "deeper",
        "already has a method",
    );
}

#[test]
fn a_field_is_renamed_for_its_type() {
    let dir = scratch("fields");
    let parts = "report/parts.leash";
    let main = || read(&dir, "main.leash");
    // Where it is declared, read, given, and handed in by a test.
    assert_eq!(renamed(&dir, parts, "title: Text", 0, 0, "heading"), 11);
    assert!(read(&dir, parts).contains("\"{self.heading} ({self.size() - 1} below)\""));
    assert!(main().contains("let text = \"{mark}{section.heading}\""));
    assert!(main().contains("Section { heading: title, parts: [] }"));
    assert!(
        main().contains("returns { heading: \"Thin\", parts: [{ heading: \"Only\", parts: [] }] }")
    );
    assert!(main().contains("{ heading: \"How\", parts: [{ heading: \"Air\", parts: [] }] }"));
    // From where it is read; a value written without its type's name is
    // known by what it is given to.
    renamed(&dir, "main.leash", "first.name", 0, 6, "label");
    assert!(read(&dir, parts).contains("public type Source { label: Text, year: Int }"));
    assert!(
        main().contains("Source { label: \"IEA\", year: 2024 }, { label: \"ADEME\", year: 2023 }")
    );
    // Of a type that takes a type.
    renamed(&dir, "main.leash", "page.more", 0, 5, "left");
    assert!(read(&dir, parts).contains("public type Page<T> { items: List<T>, left: Int }"));
    assert!(read(&dir, parts).contains("Page { items: all.take(n), left: max(all.len - n, 0) }"));
    // A field named as a folder is: the folder keeps its name.
    renamed(&dir, parts, "parts: List<Section>", 0, 0, "below");
    assert!(main().contains("report::parts::first_page(outline.below, 2)"));
    assert!(main().contains("{ heading: \"Why\", below: [] }"));
}

#[test]
fn a_rename_that_would_confuse_two_names_is_refused() {
    let dir = scratch("refused");
    let parts = "report/parts.leash";
    refused(
        &dir,
        parts,
        "type Section",
        0,
        5,
        "Source",
        "already declares",
    );
    refused(
        &dir,
        parts,
        "type Section",
        0,
        5,
        "section",
        "begins with a capital",
    );
    refused(
        &dir,
        "main.leash",
        "let title",
        0,
        4,
        "Title",
        "begins with a small letter",
    );
    refused(
        &dir,
        "main.leash",
        "let title",
        0,
        4,
        "page",
        "already a name",
    );
    refused(
        &dir,
        "main.leash",
        "let title",
        0,
        4,
        "task",
        "a word of the language",
    );
    refused(
        &dir,
        "main.leash",
        "let title",
        0,
        4,
        "two words",
        "is not a name",
    );
    // `page` is a name of `main`, where `listed` is called.
    refused(
        &dir,
        parts,
        "fn listed",
        0,
        3,
        "page",
        "already a name where",
    );
    refused(
        &dir,
        parts,
        "title: Text",
        0,
        0,
        "parts",
        "already has a field",
    );
    refused(&dir, parts, "least: Int = 2", 0, 0, "s", "already a name");
    // What is not a name of the program.
    refused(
        &dir,
        "main.leash",
        "provider",
        0,
        0,
        "x",
        "a setting of the language",
    );
    refused(
        &dir,
        "main.leash",
        "report::parts",
        0,
        0,
        "x",
        "a folder or a file",
    );
    refused(&dir, "main.leash", "Heat pumps", 0, 0, "x", "no name here");
    refused(
        &dir,
        "main.leash",
        "ensure",
        0,
        0,
        "x",
        "a word of the language",
    );
    // Nothing was written.
    assert_eq!(read(&dir, "main.leash"), MAIN);
    assert_eq!(read(&dir, parts), MODEL);
}

#[test]
fn a_field_the_server_cannot_place_is_not_renamed() {
    // One step reads `.name` of two types.
    let dir = scratch("two-types");
    let parts = "report/parts.leash";
    let model = format!("{MODEL}\npublic type Person {{ name: Text }}\n");
    std::fs::write(dir.join(parts), &model).unwrap();
    let both = MAIN.replace(
        "  let title = outline.title\n",
        "  let title = outline.title\n  let ana = report::parts::Person { name: \"Ana\" }\n  let both = \"{ana.name} {sources.at(1).name}\"\n  ensure both.exists\n",
    );
    std::fs::write(dir.join("main.leash"), &both).unwrap();
    plays(&dir);
    refused(
        &dir,
        parts,
        "name: Text, year",
        0,
        0,
        "label",
        "more than one type",
    );
    // Named apart, each is told from the other.
    let apart = both.replace(
        "  let both = \"{ana.name} {sources.at(1).name}\"\n",
        "  let hers = ana.name\n  let both = \"{hers} {sources.at(1).name}\"\n",
    );
    std::fs::write(dir.join("main.leash"), &apart).unwrap();
    renamed(&dir, parts, "name: Text, year", 0, 0, "label");
    assert!(read(&dir, "main.leash").contains("let hers = ana.name\n"));
    assert!(read(&dir, "main.leash").contains("{sources.at(1).label}"));
    assert!(read(&dir, parts).contains("public type Person { name: Text }"));

    // A value with no type named, given to nothing that says its type.
    let dir = scratch("loose");
    let loose = MAIN.replace(
        "  let title = outline.title\n",
        "  let title = outline.title\n  let loose = { name: \"x\" }\n  ensure loose.exists\n",
    );
    std::fs::write(dir.join("main.leash"), &loose).unwrap();
    plays(&dir);
    refused(
        &dir,
        parts,
        "name: Text, year",
        0,
        0,
        "label",
        "with no type named",
    );
}

#[test]
fn a_program_with_errors_says_where_a_name_is_and_keeps_it() {
    let dir = scratch("errors");
    let broken = MAIN.replace("let title = outline.title", "let title = outline.titel");
    std::fs::write(dir.join("main.leash"), &broken).unwrap();
    let (path, line, character) = at(&dir, "report/parts.leash", "type Section", 0, 5);
    assert_eq!(references(&path, line, character).len(), 10);
    // `Section` is written in main.leash, which has the error: it keeps its
    // name, and the editor is told why in a few words.
    let why = renamable(&path, line, character).unwrap_err();
    assert!(why.starts_with("main.leash has an error (line "), "{why}");
    assert!(why.ends_with("): fix it, then rename"), "{why}");
    let why = rename(&path, line, character, "Chapter").unwrap_err();
    assert!(why.starts_with("main.leash has an error"), "{why}");
}

/// A column is counted as an editor counts it, in the units of UTF-16:
/// `é` is one and two bytes, `🎉` is two and four bytes.
#[test]
fn a_name_in_any_alphabet_is_placed_as_an_editor_counts() {
    let dir = std::env::temp_dir().join(format!("leash-names-{}", std::process::id()));
    let dir = dir.join("accents");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src = "use roles { owner }\nfn salut(rédacteur: Text) -> Text = \"🎉 é {rédacteur}\"\nworkflow main(nom: Text = \"Zoé\") -> Text {\n  access { decide: [owner] }\n  let dit = salut(rédacteur: nom)\n  ensure dit.exists\n  return dit\n}\ntest \"salut\" {\n  run main() as owner\n  expect done\n  expect result == \"🎉 é Zoé\"\n}\n";
    std::fs::write(dir.join("main.leash"), src).unwrap();
    plays(&dir);
    let (path, line, character) = at(&dir, "main.leash", "{rédacteur}", 0, 1);
    assert_eq!((line, character), (1, 43));
    let found = references(&path, line, character);
    let places: Vec<(usize, usize, usize, bool)> = found
        .iter()
        .map(|s| (s.line, s.from, s.to, s.declares))
        .collect();
    assert_eq!(
        places,
        vec![(1, 9, 18, true), (1, 43, 52, false), (4, 18, 27, false)]
    );
    let spot = renamable(&path, line, character).unwrap();
    assert_eq!((spot.line, spot.from, spot.to), (1, 43, 52));
    let edits = rename(&path, line, character, "auteur").unwrap();
    apply(&edits);
    plays(&dir);
    assert!(read(&dir, "main.leash").contains("fn salut(auteur: Text) -> Text = \"🎉 é {auteur}\""));
    assert!(read(&dir, "main.leash").contains("salut(auteur: nom)"));
}

// ------------------------------------------------------------- an editor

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
            // What the server says of the files on the way is not the answer.
            if reply.get("id").is_some_and(|i| *i == json!(id)) {
                return reply;
            }
        }
    }
}

#[test]
fn an_editor_asks_where_a_name_is_and_gives_it_another() {
    let dir = scratch("editor");
    let main_uri = leash::lsp::uri_of(&dir.join("main.leash"));
    let parts_uri = leash::lsp::uri_of(&dir.join("report/parts.leash"));
    let mut ed = Editor::start();
    let hello = ed.ask("initialize", json!({"capabilities": {}}));
    let can = &hello["result"]["capabilities"];
    assert_eq!(can["referencesProvider"], true, "{hello}");
    assert_eq!(can["renameProvider"]["prepareProvider"], true, "{hello}");
    ed.say("initialized", json!({}));
    ed.say(
        "textDocument/didOpen",
        json!({"textDocument": {"uri": main_uri, "languageId": "leash", "version": 1, "text": MAIN}}),
    );
    let (_, line, character) = at(&dir, "main.leash", "parts::Section,", 0, 7);
    let here = json!({"textDocument": {"uri": main_uri}, "position": {"line": line, "character": character}});

    // Where the name is written: with the declaration, then without.
    let mut asked = here.clone();
    asked["context"] = json!({"includeDeclaration": true});
    let all = ed.ask("textDocument/references", asked.clone());
    let all = all["result"].as_array().unwrap().clone();
    assert_eq!(all.len(), 10, "{all:?}");
    assert_eq!(
        all.iter().filter(|l| l["uri"] == main_uri.as_str()).count(),
        3
    );
    assert_eq!(
        all.iter()
            .filter(|l| l["uri"] == parts_uri.as_str())
            .count(),
        7
    );
    asked["context"] = json!({"includeDeclaration": false});
    let used = ed.ask("textDocument/references", asked);
    assert_eq!(used["result"].as_array().unwrap().len(), 9, "{used}");

    // Where a name that is not a declaration's is given: an input, from
    // where a text reads it.
    let (_, l, c) = at(&dir, "main.leash", "{tone}", 0, 1);
    let home = ed.ask(
        "textDocument/definition",
        json!({"textDocument": {"uri": main_uri}, "position": {"line": l, "character": c}}),
    );
    assert_eq!(home["result"]["uri"], main_uri.as_str(), "{home}");
    assert_eq!(
        home["result"]["range"]["start"],
        json!({"line": 2, "character": 13})
    );

    // Whether it can be given another name: where it stands, and as what.
    let ready = ed.ask("textDocument/prepareRename", here.clone());
    assert_eq!(ready["result"]["placeholder"], "Section", "{ready}");
    assert_eq!(
        ready["result"]["range"],
        json!({"start": {"line": line, "character": character}, "end": {"line": line, "character": character + 7}})
    );
    // A word of the language cannot: the editor is told why.
    let (_, l, c) = at(&dir, "main.leash", "ensure", 0, 0);
    let no = ed.ask(
        "textDocument/prepareRename",
        json!({"textDocument": {"uri": main_uri}, "position": {"line": l, "character": c}}),
    );
    assert!(
        no["error"]["message"]
            .as_str()
            .unwrap()
            .contains("a word of the language"),
        "{no}"
    );

    // The changes, for each file: applied, the program plays as before.
    let mut asked = here.clone();
    asked["newName"] = json!("Chapter");
    let reply = ed.ask("textDocument/rename", asked);
    let changes = reply["result"]["changes"].as_object().unwrap().clone();
    assert_eq!(changes.len(), 2, "{reply}");
    for (uri, edits) in &changes {
        let path = leash::lsp::path_of(uri).unwrap();
        let mut text = std::fs::read_to_string(&path).unwrap();
        let mut edits = edits.as_array().unwrap().clone();
        edits.sort_by_key(|e| {
            let at = &e["range"]["start"];
            std::cmp::Reverse((
                at["line"].as_u64().unwrap(),
                at["character"].as_u64().unwrap(),
            ))
        });
        for e in edits {
            let (l, from, to) = (
                e["range"]["start"]["line"].as_u64().unwrap() as usize,
                e["range"]["start"]["character"].as_u64().unwrap() as usize,
                e["range"]["end"]["character"].as_u64().unwrap() as usize,
            );
            let begin: usize = text.split_inclusive('\n').take(l).map(str::len).sum();
            text.replace_range(begin + from..begin + to, e["newText"].as_str().unwrap());
        }
        std::fs::write(&path, text).unwrap();
    }
    assert!(read(&dir, "report/parts.leash").contains("public type Chapter {"));
    assert!(!read(&dir, "main.leash").contains("Section"));
    plays(&dir);

    // A rename that cannot be made is an error with its reason, and what
    // the editor holds unsaved is what is renamed.
    let held = read(&dir, "main.leash")
        .replace("let title", "let heading")
        .replace("{ title, parts: [] }", "{ title: heading, parts: [] }");
    ed.say(
        "textDocument/didChange",
        json!({"textDocument": {"uri": main_uri, "version": 2}, "contentChanges": [{"text": held}]}),
    );
    let line = held
        .lines()
        .position(|l| l.contains("let heading"))
        .unwrap();
    let mut asked =
        json!({"textDocument": {"uri": main_uri}, "position": {"line": line, "character": 7}});
    asked["newName"] = json!("page");
    let no = ed.ask("textDocument/rename", asked.clone());
    assert!(
        no["error"]["message"]
            .as_str()
            .unwrap()
            .contains("already a name"),
        "{no}"
    );
    asked["newName"] = json!("top_title");
    let yes = ed.ask("textDocument/rename", asked);
    let edits = yes["result"]["changes"][main_uri.as_str()]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(edits.len(), 2, "{yes}");

    assert!(ed.ask("shutdown", json!(null))["result"].is_null());
    ed.say("exit", json!(null));
    assert!(ed.child.wait().unwrap().success());
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let (p, t) = (e.path(), to.join(e.file_name()));
        if p.is_dir() {
            copy(&p, &t);
        } else {
            std::fs::copy(&p, &t).unwrap();
        }
    }
}

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            sources(&p, out);
        } else if p.extension().is_some_and(|x| x == "leash") {
            out.push(p);
        }
    }
}

fn passing(dir: &Path) -> Result<usize, String> {
    let p = Program::load(&dir.to_string_lossy()).map_err(|e| e.join("\n"))?;
    let reports = p.test();
    for r in &reports {
        if !r.failures.is_empty() {
            return Err(format!("test \"{}\": {}", r.name, r.failures.join("; ")));
        }
    }
    Ok(reports.len())
}

/// Every name of an example that the server says it can rename is given
/// another, one at a time, in a copy of the example: the copy still
/// passes the example's own tests. Returns how many names were renamed.
fn every_name(example: &str) -> usize {
    let from = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("examples")
        .join(example);
    let base = std::env::temp_dir().join(format!("leash-names-{}", std::process::id()));
    let seed = base.join(format!("every-{example}"));
    let _ = std::fs::remove_dir_all(&seed);
    copy(&from, &seed);
    let tests = passing(&seed).unwrap_or_else(|e| panic!("{example} as written: {e}"));
    let mut files = vec![];
    sources(&seed, &mut files);
    files.sort();
    let mut seen: std::collections::HashSet<Vec<(String, usize)>> = Default::default();
    let mut done = 0;
    for file in &files {
        let text = std::fs::read_to_string(file).unwrap();
        let mut places = vec![];
        let mut start = None;
        for (k, c) in text.char_indices().chain([(text.len(), ' ')]) {
            let part = c.is_alphanumeric() || c == '_';
            match (part, start) {
                (true, None) => start = Some(k),
                (false, Some(a)) => {
                    places.push(a);
                    start = None;
                }
                _ => {}
            }
        }
        for off in places {
            let line = text[..off].matches('\n').count();
            let begin = text[..off].rfind('\n').map_or(0, |n| n + 1);
            let character: usize = text[begin..off].chars().map(char::len_utf16).sum();
            let Ok(spot) = renamable(file, line, character) else {
                continue;
            };
            let found = references(file, line, character);
            assert!(
                !found.is_empty(),
                "{example}: {}:{}: can be renamed, but is written nowhere",
                file.display(),
                line + 1
            );
            let mut key: Vec<(String, usize)> =
                found.iter().map(|s| (s.file.clone(), s.start)).collect();
            key.sort();
            if !seen.insert(key) {
                continue;
            }
            let old = &text[spot.start..spot.end];
            let capital = old.chars().next().is_some_and(char::is_uppercase);
            let new = if capital { "Zzrenamed" } else { "zz_renamed" };
            let work = base.join(format!("every-{example}-work"));
            let _ = std::fs::remove_dir_all(&work);
            copy(&seed, &work);
            let there = work.join(file.strip_prefix(&seed).unwrap());
            let edits = match rename(&there, line, character, new) {
                Ok(edits) => edits,
                Err(why) => {
                    if std::env::var("WHY").is_ok() {
                        println!(
                            "ZZ   refused `{old}` {}:{}: {}",
                            file.file_name().unwrap().to_string_lossy(),
                            line + 1,
                            why
                        );
                    }
                    continue;
                }
            };
            apply(&edits);
            match passing(&work) {
                Ok(n) if n == tests => done += 1,
                Ok(n) => panic!(
                    "{example}: `{old}` at {}:{}: {n} tests where there were {tests}",
                    file.display(),
                    line + 1
                ),
                Err(why) => panic!(
                    "{example}: `{old}` at {}:{} renamed ({} changes), and then: {why}",
                    file.display(),
                    line + 1,
                    edits.len()
                ),
            }
        }
    }
    done
}

/// The examples are the widest programs at hand: whatever the server
/// says can be renamed in them is renamed, and each still passes its tests.
#[test]
fn every_name_of_the_examples_can_be_given_another() {
    let mut renamed = 0;
    for example in ["outline", "triage", "hello", "company", "verified"] {
        renamed += every_name(example);
    }
    assert!(renamed > 120, "only {renamed} names were renamed");
}

const DESK: &str = r##"use roles { owner }

enum Verdict {
  Answer(reply: Text)
  Refund(amount: Int)
}

type Sorted { kind: Text, verdict: Verdict }

agent desk {
  provider: anthropic
  model: "claude-haiku-5-5"
  key: ANTHROPIC_API_KEY
  on fail {
    retry 2
    notify owner "The message could not be sorted"
    abort
  }
}

workflow main(message: Text) -> Text {
  agent: desk
  access { run: [owner]  decide: [owner] }

  task sort -> sorted: Sorted {
    goal: "Sort this message: {message}"
    ensure sorted.kind.exists
  }
  task echo -> said: Text {
    goal: "Say it again: {message}"
    ensure said.exists
  }

  let answered = if sorted.verdict.is == "Answer" { "answered" } else { "not answered" }
  let out = match sorted.verdict {
    Answer(reply) => "answer: {reply}"
    Refund(amount) => "refund: {amount}"
  }
  ensure out.exists
  return "{out} / {said} / {answered}"
}

test "a question" {
  run main(message: "When are you open?") as owner
  task sort returns { kind: "question", verdict: { is: "Answer", reply: "Nine to five" } }
  task echo returns message
  expect done
  expect result == "answer: Nine to five / When are you open? / answered"
}
"##;

fn desk(name: &str, src: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("leash-names-{}", std::process::id()));
    let dir = dir.join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.leash"), src).unwrap();
    plays(&dir);
    dir
}

/// A test names the values of the run it plays, and says a shape by its
/// name in a text: neither is checked by the compiler, both are followed.
#[test]
fn what_a_test_says_of_a_run_follows_a_rename() {
    let dir = desk("desk", DESK);
    let main = || read(&dir, "main.leash");
    // An input: where the test gives it, and where the test reads it back.
    assert_eq!(
        renamed(&dir, "main.leash", "message: Text", 0, 0, "letter"),
        5
    );
    assert!(main().contains("run main(letter: \"When are you open?\") as owner"));
    assert!(main().contains("task echo returns letter"));
    // A shape: where it is declared, taken, and said as a text.
    assert_eq!(
        renamed(&dir, "main.leash", "Answer(reply)", 0, 0, "Reply"),
        4
    );
    assert!(main().contains("  Reply(reply: Text)"));
    assert!(main().contains("if sorted.verdict.is == \"Reply\" {"));
    assert!(main().contains("verdict: { is: \"Reply\", reply: \"Nine to five\" }"));
    // A part of a shape, from where a test hands it in.
    assert_eq!(
        renamed(&dir, "main.leash", "reply: \"Nine", 0, 0, "words"),
        2
    );
    assert!(main().contains("  Reply(words: Text)"));
    assert!(main().contains("Reply(reply) => \"answer: {reply}\""));
    // A field, from where a test hands it in.
    assert_eq!(
        renamed(&dir, "main.leash", "kind: \"question\"", 0, 0, "sort"),
        3
    );
    assert!(main().contains("ensure sorted.sort.exists"));
}

#[test]
fn what_only_a_run_could_tell_is_not_renamed() {
    // A text that is the shape's name, where nothing says it is the shape.
    let src = DESK.replace(
        "  ensure out.exists\n",
        "  let label = \"Answer\"\n  ensure out.exists && label.exists\n",
    );
    let dir = desk("desk-text", &src);
    refused(
        &dir,
        "main.leash",
        "Answer(reply)",
        0,
        0,
        "Reply",
        "may say this shape by its name",
    );
    // Where the program starts.
    refused(
        &dir,
        "main.leash",
        "workflow main",
        0,
        9,
        "start",
        "where the program starts",
    );
    refused(
        &dir,
        "main.leash",
        "run main",
        0,
        4,
        "start",
        "where the program starts",
    );
    // A rename is tried before it is given: a spread that brings a field
    // under its name no longer would.
    let src = DESK
        .replace("type Sorted {", "type Kept { kind: Text }\ntype Sorted {")
        .replace("  ensure out.exists\n", "  let kept = Kept { kind: \"k\" }\n  let again = Sorted { ...kept, verdict: sorted.verdict }\n  ensure out.exists && again.kind.exists\n");
    let dir = desk("desk-spread", &src);
    refused(
        &dir,
        "main.leash",
        "type Kept { kind",
        0,
        12,
        "sort",
        "the program would be refused",
    );
    assert_eq!(read(&dir, "main.leash"), src);
}

/// What the naming of a module must not take for one of its declarations:
/// a field read with `?.`, an input read past a brace of its `fn`, and a
/// type built by its path.
#[test]
fn a_declaration_is_not_taken_for_a_field_or_an_input_of_the_same_name() {
    let dir = std::env::temp_dir().join(format!("leash-names-{}", std::process::id()));
    let dir = dir.join("same-name");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("m")).unwrap();
    let a = r##"public type Lead { name: Text, company: Text? }
public rule company(l: Lead) = l.company != none
public fn firm(l: Lead?) -> Text = l?.company ?? "none"
public fn shown(company: Text, long: Bool) -> Text = if long { "at {company}" } else { company }
public fn pick(n: Int) -> Lead = if n > 0 { Lead { name: "a", company: "b" } } else { Lead { name: "z", company: none } }
"##;
    let main = r##"use roles { owner }
workflow main(n: Int = 1) -> Text {
  access { decide: [owner] }
  let lead = m::a::pick(n)
  let other = m::a::Lead { name: "o", company: none }
  let out = "{m::a::firm(lead)} {m::a::firm(other)} {m::a::shown("x", false)} {m::a::company(lead)}"
  ensure out.exists
  return out
}
test "names" {
  run main() as owner
  expect done
  expect result == "b none x true"
}
"##;
    std::fs::write(dir.join("m/a.leash"), a).unwrap();
    std::fs::write(dir.join("main.leash"), main).unwrap();
    plays(&dir);
    // And each is renamed apart from the other.
    renamed(&dir, "m/a.leash", "rule company", 0, 5, "has_company");
    assert!(read(&dir, "m/a.leash").contains("l?.company ?? \"none\""));
    assert!(read(&dir, "m/a.leash").contains("{ \"at {company}\" } else { company }"));
    renamed(&dir, "m/a.leash", "shown(company", 0, 6, "firm_name");
    assert!(read(&dir, "m/a.leash").contains("{ \"at {firm_name}\" } else { firm_name }"));
    assert!(read(&dir, "m/a.leash").contains("public type Lead { name: Text, company: Text? }"));
}

const TWO: &str = r##"use roles { owner }

type Lead { name: Text, company: Text }
type Firm { name: Text }

impl Lead {
  fn label(self) -> Text = "L:{self.name}"
}

impl Firm {
  fn label(self) -> Text = "F:{self.name}"
}

agent desk {
  provider: anthropic
  model: "claude-haiku-5-5"
  key: ANTHROPIC_API_KEY
  on fail {
    retry 2
    notify owner "Nobody was greeted"
    abort
  }
}

workflow main(lead: Lead) -> Text {
  agent: desk
  access { run: [owner]  decide: [owner] }

  let firm = Firm { name: lead.company }
  task greet -> said: Text {
    goal: "Greet {lead.name} of {firm.name}"
    ensure said.exists
  }
  let both = "{lead.label()} {firm.label()}"
  ensure both.exists
  return "{both} {said}"
}

test "both are greeted" {
  run main(lead: { name: "Ana", company: "Nord" }) as owner
  task greet returns "hi {lead.name} at {firm.name}"
  expect done
  expect result == "L:Ana F:Nord hi Ana at Nord"
}
"##;

/// Two types with a field and a method of one name each: each is renamed
/// for its own type, where one step reads both, and where a test reads
/// them of the run's values.
#[test]
fn a_name_two_types_share_is_renamed_for_one_of_them() {
    let dir = desk("two", TWO);
    let main = || read(&dir, "main.leash");
    // The method of one type: said once, called once.
    assert_eq!(renamed(&dir, "main.leash", "lead.label()", 0, 5, "tag"), 2);
    assert!(main().contains("impl Lead {\n  fn tag(self) -> Text"));
    assert!(main().contains("impl Firm {\n  fn label(self) -> Text"));
    assert!(main().contains("\"{lead.tag()} {firm.label()}\""));
    // The field of one type: in its type, where a value is built, in the
    // goal that reads both, and in the test that reads the run's `firm`.
    assert_eq!(
        renamed(&dir, "main.leash", "type Firm { name", 0, 12, "title"),
        5
    );
    assert!(main().contains("type Lead { name: Text, company: Text }"));
    assert!(main().contains("let firm = Firm { title: lead.company }"));
    assert!(main().contains("goal: \"Greet {lead.name} of {firm.title}\""));
    assert!(main().contains("returns \"hi {lead.name} at {firm.title}\""));
    assert!(main().contains("fn label(self) -> Text = \"F:{self.title}\""));
    // And the other's, from where the test reads it.
    assert_eq!(
        renamed(&dir, "main.leash", "hi {lead.name}", 0, 9, "first_name"),
        5
    );
    assert!(main().contains("run main(lead: { first_name: \"Ana\", company: \"Nord\" })"));
    assert!(main().contains("fn tag(self) -> Text = \"L:{self.first_name}\""));
}

const LETTERS: &str = r##"use roles { owner }

agent desk {
  provider: anthropic
  model: "claude-haiku-5-5"
  key: ANTHROPIC_API_KEY
  on fail {
    retry 1
    notify owner "The letter did not get there"
    abort
  }
}

team {
  goal: "Letters that go out"
  metric letters_sent: Int = 0
  target letters_sent >= 1
}

workflow main(topics: List<Text>) -> List<Text> {
  agent: desk
  access { run: [owner]  decide: [owner] }

  task plan -> order: Text {
    goal: "Say in which order to write about {topics.len} topics"
    ensure order.exists
  }
  let letters = for topic in topics {
    workflow one -> letter: Text {
      task draft -> text: Text {
        goal: "Write a letter about {topic}"
        ensure text.exists
      }
      ensure text.exists
      return text
    }
    yield letter
  }
  ask owner -> ok: Approval {
    label: "Send the letters?"
    show:  letters
  }
  post letters_sent += letters.len
  let sent = letters_sent
  ensure sent >= 1
  return letters
}

test "two letters" {
  run main(topics: ["spring", "summer"]) as owner
  task plan returns "As given"
  task draft returns "Dear all, {topic}"
  answer ok with approve
  expect done
  expect event task.done in plan
  expect event task.done in draft
  expect letters_sent == 2
  expect result == ["Dear all, spring", "Dear all, summer"]
}
"##;

/// A step is said by its name alone in a test (`task plan returns`,
/// `answer ok with approve`, `expect event ... in draft`): the compiler
/// checks none of it, and all of it follows.
#[test]
fn a_step_is_renamed_where_a_test_says_it() {
    let dir = desk("letters", LETTERS);
    let main = || read(&dir, "main.leash");
    // A task, from where it is written.
    assert_eq!(renamed(&dir, "main.leash", "task plan", 0, 5, "outline"), 3);
    assert!(main().contains("  task outline -> order: Text {"));
    assert!(main().contains("  task outline returns \"As given\""));
    assert!(main().contains("  expect event task.done in outline"));
    // A task of a workflow inside a workflow, from where a test says it.
    assert_eq!(
        renamed(&dir, "main.leash", "task draft returns", 0, 5, "write"),
        3
    );
    assert!(main().contains("      task write -> text: Text {"));
    assert!(main().contains("  expect event task.done in write"));
    // What an `ask` gives is a name of the workflow and the step's at once.
    assert_eq!(renamed(&dir, "main.leash", "answer ok", 0, 7, "yes"), 2);
    assert!(main().contains("  ask owner -> yes: Approval {"));
    assert!(main().contains("  answer yes with approve"));
    // The workflow inside the workflow is a step too.
    assert_eq!(renamed(&dir, "main.leash", "workflow one", 0, 9, "each"), 1);
    // A test says a step by its name alone: two steps cannot share one.
    refused(
        &dir,
        "main.leash",
        "task write ->",
        0,
        5,
        "outline",
        "a step is already named `outline`",
    );
    // What a task gives is not the task: each has its own name.
    assert_eq!(renamed(&dir, "main.leash", "-> order", 0, 3, "sequence"), 2);
    assert!(main().contains("  task outline -> sequence: Text {"));
}

/// Two steps of one name: a test that says the name says both, and the
/// server will not choose. Where no test says it, each is its own.
#[test]
fn two_steps_of_one_name_are_told_apart_or_left() {
    let again = "\nworkflow again(topic: Text) -> Text {\n  agent: desk\n  access { run: [owner] }\n  task draft -> text: Text {\n    goal: \"Write once more about {topic}\"\n    ensure text.exists\n  }\n  ensure text.exists\n  return text\n}\n";
    let dir = desk("letters-twice", &format!("{LETTERS}{again}"));
    refused(
        &dir,
        "main.leash",
        "task draft ->",
        1,
        5,
        "write",
        "more than one step has that name",
    );
    let both = "\nworkflow first(topic: Text) -> Text {\n  agent: desk\n  access { run: [owner] }\n  task look -> text: Text {\n    goal: \"Look into {topic}\"\n    ensure text.exists\n  }\n  ensure text.exists\n  return text\n}\n\nworkflow second(topic: Text) -> Text {\n  agent: desk\n  access { run: [owner] }\n  task look -> text: Text {\n    goal: \"Look again into {topic}\"\n    ensure text.exists\n  }\n  ensure text.exists\n  return text\n}\n";
    let dir = desk("letters-apart", &format!("{LETTERS}{both}"));
    assert_eq!(renamed(&dir, "main.leash", "task look", 1, 5, "search"), 1);
    let main = read(&dir, "main.leash");
    assert!(main.contains("  task look -> text: Text {\n    goal: \"Look into {topic}\""));
    assert!(main.contains("  task search -> text: Text {\n    goal: \"Look again into {topic}\""));
}

/// A figure of the team is declared once and read by its bare name in
/// any workflow, in a policy and in a test.
#[test]
fn a_figure_of_the_team_is_renamed_where_it_is_kept_and_read() {
    let dir = desk("letters-figure", LETTERS);
    let main = || read(&dir, "main.leash");
    assert_eq!(
        renamed(&dir, "main.leash", "post letters_sent", 0, 5, "sent_out"),
        5
    );
    assert!(main().contains("  metric sent_out: Int = 0"));
    assert!(main().contains("  target sent_out >= 1"));
    assert!(main().contains("  post sent_out += letters.len"));
    assert!(main().contains("  let sent = sent_out"));
    assert!(main().contains("  expect sent_out == 2"));
    // A name of the workflow would hide it.
    refused(
        &dir,
        "main.leash",
        "metric sent_out",
        0,
        7,
        "sent",
        "one would be taken for the other",
    );
    refused(
        &dir,
        "main.leash",
        "let sent",
        0,
        4,
        "sent_out",
        "is one of the team's metrics",
    );
}

/// A set of tools served elsewhere is named in `tools.lock`, before each
/// of its tools: the lock follows, and the tools stay the ones looked at.
#[test]
fn a_set_of_tools_is_renamed_in_the_lock_too() {
    let dir = std::env::temp_dir().join(format!("leash-names-{}", std::process::id()));
    let dir = dir.join("locked");
    let _ = std::fs::remove_dir_all(&dir);
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/verified"),
        &dir,
    );
    plays(&dir);
    assert_eq!(renamed(&dir, "main.leash", "tools web", 0, 6, "site"), 2);
    assert!(read(&dir, "main.leash").contains("tools site {"));
    let lock = read(&dir, "tools.lock");
    assert!(lock.contains("\"site.fetch_page\": {"));
    assert!(!lock.contains("web.fetch_page"));
    // The tool's own name is its server's.
    refused(
        &dir,
        "main.leash",
        "tool fetch_page",
        0,
        5,
        "read_page",
        "it is not the program's to change",
    );
    // Nor is a tool an `api` declares renamed: it says why.
    let tour = dir.parent().unwrap().join("tour");
    let _ = std::fs::remove_dir_all(&tour);
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/tour"),
        &tour,
    );
    refused(
        &tour,
        "main.leash",
        "tool add_note",
        0,
        5,
        "note_down",
        "the server does not rename a tool",
    );
    // Without the lock's entry the program would be refused: the rename
    // was tried with it.
    std::fs::write(dir.join("tools.lock"), lock.replace("site.", "web.")).unwrap();
    assert!(Program::load(&dir.to_string_lossy()).is_err());
}
