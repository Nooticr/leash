//! A program is one program, whether its files end their lines with `\n` or,
//! as git hands them out on many a Windows machine, with `\r\n`: it has one
//! plan, its agents read the same words, and `leash fmt` leaves the ends be.

use std::path::{Path, PathBuf};
use std::process::Command;

const PROGRAM: &str = r####"use roles { owner }
import "words/plain.md" as plain
import "words/given.md" as given(name: Text)
skill refunds from "skills/refunds"
knowledge policy { from: ["policy/*.md"] }
type Bill from "bill.json"

fn over() -> Text = "one
two"
fn block() -> Text = """
  one
    two
  """
fn raw() -> Text = r"""
  {one}
  two
  """
fn written() -> Text = "one\r\ntwo"

workflow w(name: Text) -> List<Text> {
  access { run: [owner]  decide: [owner] }
  return [over(), block(), raw(), written(), plain, given(name)]
}

test "its texts are the same" {
  run w(name: "Ana") as owner
  expect result.at(1) == "one\ntwo"
  expect result.at(2) == "one\n  two"
  expect result.at(3) == "\{one\}\ntwo"
  expect result.at(4) == "one\r\ntwo"
  expect result.at(4).len == 8
  expect result.at(5) == "# Plain\n\nTwo lines."
  expect result.at(6) == "Dear Ana,\nhello."
}
"####;

fn folder(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("leash-line-ends-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    let files = [
        ("main.leash", PROGRAM),
        ("words/plain.md", "# Plain\n\nTwo lines.\n"),
        ("words/given.md", "Dear {name},\nhello.\n"),
        (
            "skills/refunds/SKILL.md",
            "---\nname: refunds\ndescription: How a refund is made.\n---\n\nAsk for\nthe order.\n",
        ),
        ("policy/refunds.md", "# Refunds\n\nWithin 30 days.\n"),
        (
            "bill.json",
            "{\n  \"type\": \"object\",\n  \"required\": [\"cents\"],\n  \"properties\": {\"cents\": {\"type\": \"integer\"}}\n}\n",
        ),
    ];
    for (file, text) in files {
        let text = match name {
            "windows" | "laid-out" => text.replace('\n', "\r\n"),
            _ => text.to_string(),
        };
        let p = d.join(file);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    d
}

fn leash(at: &Path, args: &[&str]) -> (i32, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_leash"))
        .current_dir(at)
        .args(args)
        .output()
        .unwrap();
    let said = [o.stdout, o.stderr].map(|b| String::from_utf8_lossy(&b).to_string());
    (o.status.code().unwrap_or(-1), said.concat())
}

#[test]
fn a_program_has_one_plan_and_one_set_of_words_whatever_ends_its_lines() {
    let load = |d: &Path| match leash::Program::load(&d.to_string_lossy()) {
        Ok(p) => p,
        Err(e) => panic!("{}", e.join("\n")),
    };
    let (unix, windows) = (folder("unix"), folder("windows"));
    let (a, b) = (load(&unix), load(&windows));
    assert_eq!(a.plan, b.plan);
    let read = |p: &leash::Program| -> Vec<String> {
        let skills = p.file.skills.iter().flat_map(|s| &s.files);
        let policy = p.file.knowledge.iter().flat_map(|k| &k.files);
        let skills = skills.map(|f| format!("{} {} {:?}", f.path, f.sha, f.text));
        let policy = policy.map(|f| format!("{} {} {:?}", f.path, f.sha, f.text));
        skills.chain(policy).collect()
    };
    assert_eq!(read(&a).len(), 2);
    assert_eq!(read(&a), read(&b));
    for d in [&unix, &windows] {
        let (code, said) = leash(d, &["test", "."]);
        assert_eq!(code, 0, "{said}");
    }
}

#[test]
fn a_file_laid_out_keeps_the_ends_its_lines_have() {
    let d = folder("laid-out");
    let file = d.join("main.leash");
    let laid = || {
        let (code, said) = leash(&d, &["fmt", "main.leash"]);
        assert_eq!(code, 0, "{said}");
        std::fs::read_to_string(&file).unwrap()
    };
    let once = laid();
    assert!(once.lines().count() > 30);
    assert_eq!(once.matches('\n').count(), once.matches("\r\n").count());
    assert!(!once.contains("\r\r"));
    assert_eq!(laid(), once);
    assert_eq!(leash(&d, &["fmt", "--check", "main.leash"]).0, 0);
    // As the same file with the other ends is.
    std::fs::write(&file, PROGRAM).unwrap();
    assert_eq!(laid(), once.replace("\r\n", "\n"));
}
