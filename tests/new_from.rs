//! `leash new --list` and `leash new <dir> --from <example>`: the examples
//! are inside the binary.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn leash(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(args)
        .output()
        .unwrap()
}

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("leash-newfrom-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

/// Every file under `root`, relative, with its bytes; dot-directories left out.
fn tree(root: &Path) -> Vec<(String, Vec<u8>)> {
    fn walk(dir: &Path, rel: &str, out: &mut Vec<(String, Vec<u8>)>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            let here = if rel.is_empty() {
                name.clone()
            } else {
                format!("{rel}/{name}")
            };
            if e.file_type().unwrap().is_dir() {
                if !name.starts_with('.') && name != "runs" {
                    walk(&e.path(), &here, out);
                }
            } else if name != ".env" && !name.ends_with(".jsonl") {
                out.push((here, std::fs::read(e.path()).unwrap()));
            }
        }
    }
    let mut v = vec![];
    walk(root, "", &mut v);
    v.sort();
    v
}

fn examples() -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir("examples")
        .unwrap()
        .flatten()
        .filter(|e| e.file_type().unwrap().is_dir())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| !n.starts_with('.'))
        .collect();
    v.sort();
    v
}

#[test]
fn list_names_the_examples_with_a_line_each() {
    let o = leash(&["new", "--list"]);
    assert!(o.status.success(), "{}", text(&o));
    let out = text(&o);
    for (name, word) in [
        ("welcome", "first agent"),
        ("hello", "smallest"),
        ("packages", "package"),
        ("org", "organization"),
    ] {
        let line = out
            .lines()
            .find(|l| l.split_whitespace().next() == Some(name))
            .unwrap_or_else(|| panic!("{name} is not listed:\n{out}"));
        assert!(line.contains(word), "{line}");
    }
    // Every example has a description.
    for n in examples() {
        let line = out
            .lines()
            .find(|l| l.split_whitespace().next() == Some(n.as_str()));
        let line = line.unwrap_or_else(|| panic!("{n} is not listed"));
        assert!(
            line.trim_start_matches(n.as_str()).trim().len() > 5,
            "{n} has no description: {line}"
        );
    }
}

#[test]
fn from_welcome_writes_the_example_as_it_is() {
    let dir = scratch("welcome");
    let o = leash(&["new", dir.to_str().unwrap(), "--from", "welcome"]);
    assert!(o.status.success(), "{}", text(&o));
    let out = text(&o);
    assert!(
        out.contains("leash check") && out.contains("leash test") && out.contains("cd "),
        "{out}"
    );
    assert_eq!(tree(&dir), tree(Path::new("examples/welcome")));
    let c = leash(&["check", dir.to_str().unwrap()]);
    assert!(c.status.success(), "{}", text(&c));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn every_example_is_written_and_checks() {
    for name in examples() {
        let dir = scratch(&format!("all-{name}"));
        let o = leash(&["new", dir.to_str().unwrap(), "--from", &name]);
        assert!(o.status.success(), "{name}: {}", text(&o));
        assert_eq!(
            tree(&dir),
            tree(&Path::new("examples").join(&name)),
            "{name}"
        );
        let c = leash(&["check", dir.to_str().unwrap()]);
        assert!(c.status.success(), "{name}: {}", text(&c));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn next_steps_mention_the_env_file_when_there_is_one() {
    let dir = scratch("outreach");
    let o = leash(&["new", dir.to_str().unwrap(), "--from", "outreach"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("cp .env.example .env"), "{}", text(&o));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn refusals() {
    // A folder with something in it.
    let dir = scratch("full");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("keep.txt"), "mine").unwrap();
    let o = leash(&["new", dir.to_str().unwrap(), "--from", "welcome"]);
    assert!(!o.status.success());
    assert!(text(&o).contains("not an empty folder"), "{}", text(&o));
    assert_eq!(
        std::fs::read_to_string(dir.join("keep.txt")).unwrap(),
        "mine"
    );
    assert!(!dir.join("main.leash").exists());
    // An empty one is fine.
    std::fs::remove_file(dir.join("keep.txt")).unwrap();
    let o = leash(&["new", dir.to_str().unwrap(), "--from", "welcome"]);
    assert!(o.status.success(), "{}", text(&o));
    let _ = std::fs::remove_dir_all(&dir);

    // An unknown name: the names, and the nearest.
    let dir = scratch("unknown");
    let o = leash(&["new", dir.to_str().unwrap(), "--from", "welcom"]);
    assert!(!o.status.success());
    let t = text(&o);
    assert!(
        t.contains("did you mean `welcome`") && t.contains("hello"),
        "{t}"
    );
    assert!(!dir.exists());

    // With --agent.
    let o = leash(&[
        "new",
        dir.to_str().unwrap(),
        "--from",
        "welcome",
        "--agent",
        "local",
    ]);
    assert!(!o.status.success());
    assert!(text(&o).contains("--agent"), "{}", text(&o));
    assert!(!dir.exists());
}
