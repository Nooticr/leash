//! Snapshots: `expect snapshot` in a test holds when the value, as the run
//! left it, is the one kept in a file beside the program. The first run of
//! a new one fails and writes what it saw next to where it will be kept;
//! `leash test --snapshots accept` keeps it. A file is read by a person, and
//! a change is shown line by line.

use crate::ast::{Expectation, File, TestDecl, TestStep};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

/// What a test took of its run, for a snapshot: where it is written, the
/// file it is kept in, what it is of, and the value (or why there is none).
#[derive(Debug, Clone)]
pub struct Taken {
    pub line: usize,
    pub file: String,
    pub of: String,
    pub value: Result<Value, String>,
}

/// What became of the snapshots of the tests played.
#[derive(Debug, Default, Clone)]
pub struct Tally {
    /// The same as kept.
    pub matched: usize,
    /// Kept by no file yet.
    pub new: usize,
    /// Not the same as kept.
    pub changed: usize,
    /// Written, under `--snapshots accept`.
    pub accepted: usize,
    /// Files of `snapshots/` no test keeps a snapshot in.
    pub orphans: Vec<String>,
    /// Those removed, under `--snapshots accept`.
    pub removed: usize,
}

impl Tally {
    /// Nothing to say: no snapshot was checked and none is left over.
    pub fn is_empty(&self) -> bool {
        self.matched + self.new + self.changed + self.accepted == 0 && self.orphans.is_empty()
    }

    /// `snapshots: 3 checked, 1 new, 1 changed`.
    pub fn line(&self) -> String {
        let checked = self.matched + self.new + self.changed + self.accepted;
        let mut parts = vec![format!("{checked} checked")];
        if self.accepted > 0 {
            parts.push(format!("{} accepted", self.accepted));
        }
        if self.new > 0 {
            parts.push(format!("{} new", self.new));
        }
        if self.changed > 0 {
            parts.push(format!("{} changed", self.changed));
        }
        if self.removed > 0 {
            parts.push(format!("{} unused removed", self.removed));
        } else if !self.orphans.is_empty() {
            parts.push(format!("{} unused", self.orphans.len()));
        }
        format!("snapshots: {}", parts.join(", "))
    }
}

/// A test's name as part of a file name: `A refund, too big!` is
/// `a-refund-too-big`.
pub fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-').to_string();
    if out.is_empty() {
        "test".into()
    } else {
        out
    }
}

/// The file of each snapshot of a test, in the order written: its name's
/// slug for the first that has no name, then `-2`, `-3`; `-<name>` for one
/// that has a name.
pub fn of_test(t: &TestDecl) -> Vec<(String, usize)> {
    let base = slug(&t.name);
    let mut unnamed = 0;
    let mut out = vec![];
    for s in t.plays().flat_map(|t| &t.steps) {
        if let TestStep::Expect(Expectation::Snapshot { name, .. }, line) = s {
            let file = match name {
                Some(n) => format!("{base}-{}.snap", slug(n)),
                None => {
                    unnamed += 1;
                    if unnamed == 1 {
                        format!("{base}.snap")
                    } else {
                        format!("{base}-{unnamed}.snap")
                    }
                }
            };
            out.push((file, *line));
        }
    }
    out
}

/// Every snapshot of the program: its file, its test, its line.
pub fn files(f: &File) -> Vec<(String, String, usize)> {
    f.tests
        .iter()
        .flat_map(|t| {
            of_test(t)
                .into_iter()
                .map(|(file, line)| (file, t.name.clone(), line))
        })
        .collect()
}

/// Where a program keeps its snapshots: `snapshots/` beside its
/// `main.leash`; for a program that is a single other file,
/// `snapshots/<its name>/` beside it, so that two such programs in one
/// folder keep theirs apart.
pub fn dir(root: &Path, entry: Option<&str>) -> PathBuf {
    let base = root.join("snapshots");
    match entry.map(Path::new) {
        Some(e) if e.file_name().is_some_and(|n| n != "main.leash") => {
            let stem = e
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            base.join(stem)
        }
        _ => base,
    }
}

/// A value with the keys of every record in order, so that a file does
/// not move with the order the run happened to fill them in.
fn sorted(v: &Value) -> Value {
    match v {
        Value::Object(m) => {
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort();
            let mut out = Map::new();
            for k in keys {
                out.insert(k.clone(), sorted(&m[k]));
            }
            Value::Object(out)
        }
        Value::Array(a) => Value::Array(a.iter().map(sorted).collect()),
        v => v.clone(),
    }
}

/// The value as a file keeps it: pretty JSON, keys in order.
pub fn body(v: &Value) -> String {
    serde_json::to_string_pretty(&sorted(v)).unwrap_or_default() + "\n"
}

/// A snapshot's file: a few lines saying what it is, `---`, the value.
pub fn render(test: &str, of: &str, plan: &str, v: &Value) -> String {
    format!("test: {test}\nof: {of}\nplan: {plan}\n---\n{}", body(v))
}

/// The value a file keeps: what follows its `---` line.
pub fn kept_body(text: &str) -> &str {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    match text.split_once("\n---\n") {
        Some((_, rest)) => rest,
        None => text.strip_prefix("---\n").unwrap_or(text),
    }
}

/// Compares each snapshot the tests took with the file that keeps it,
/// says in the test's failures what differs, and writes what is asked:
/// `<file>.snap.new` for one not accepted, the file itself under `accept`
/// (for a test that passes otherwise). `known` is every snapshot's file
/// the program has, played or not: the others in the folder are unused.
pub fn settle(
    dir: &Path,
    shown: &str,
    plan: &str,
    known: &[String],
    reports: &mut [crate::testing::TestReport],
    accept: bool,
) -> Tally {
    let mut tally = Tally::default();
    let rel = |file: &str| format!("{shown}/{file}");
    for r in reports.iter_mut() {
        let passes = r.failures.is_empty();
        let mut failures = vec![];
        for t in &r.snapshots {
            let path = dir.join(&t.file);
            let pending = dir.join(format!("{}.new", t.file));
            let v = match &t.value {
                Ok(v) => v,
                Err(m) => {
                    failures.push(format!("line {}: snapshot of {}: {m}", t.line, t.of));
                    continue;
                }
            };
            let text = render(&r.name, &t.of, plan, v);
            let now = body(v);
            let kept = std::fs::read_to_string(&path).ok();
            let same = kept
                .as_deref()
                .is_some_and(|k| kept_body(k).trim_end() == now.trim_end());
            if same {
                tally.matched += 1;
                let _ = std::fs::remove_file(&pending);
                continue;
            }
            if accept && passes {
                let wrote = std::fs::create_dir_all(dir)
                    .and_then(|_| crate::durable::rewrite(&path, text.as_bytes()))
                    .map_err(|e| format!("line {}: {}: {e}", t.line, rel(&t.file)));
                match wrote {
                    Ok(()) => {
                        tally.accepted += 1;
                        let _ = std::fs::remove_file(&pending);
                    }
                    Err(m) => failures.push(m),
                }
                continue;
            }
            let _ = std::fs::create_dir_all(dir).and_then(|_| std::fs::write(&pending, &text));
            let why = if accept {
                ", and is not accepted while the test fails"
            } else {
                ""
            };
            match kept {
                None => {
                    tally.new += 1;
                    failures.push(format!(
                        "line {}: new snapshot, not yet accepted: {} written{why} (`leash test --snapshots accept` keeps it)",
                        t.line,
                        rel(&format!("{}.new", t.file)),
                    ));
                }
                Some(k) => {
                    tally.changed += 1;
                    let diff = crate::edits::unified(
                        kept_body(&k),
                        &now,
                        &format!("{} (accepted)", rel(&t.file)),
                        "this run",
                    );
                    failures.push(format!(
                        "line {}: snapshot {} changed{why} (`leash test --snapshots accept` keeps the new one):\n{}",
                        t.line,
                        rel(&t.file),
                        diff.trim_end()
                    ));
                }
            }
        }
        r.failures.extend(failures);
    }
    // What is in the folder that no test keeps.
    let mut found: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_file())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| {
            let base = n.strip_suffix(".new").unwrap_or(n);
            base.ends_with(".snap") && !known.iter().any(|k| k == base)
        })
        .collect();
    found.sort();
    for n in found {
        if accept && std::fs::remove_file(dir.join(&n)).is_ok() {
            tally.removed += 1;
        }
        tally.orphans.push(rel(&n));
    }
    tally
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn slugs() {
        assert_eq!(slug("A refund, too big!"), "a-refund-too-big");
        assert_eq!(slug("  --  "), "test");
        assert_eq!(slug("Été 2026"), "été-2026");
    }

    #[test]
    fn keys_in_order_and_body_after_the_line() {
        let v = json!({"b": 1, "a": {"d": 2, "c": [ {"z": 1, "y": 2} ]}});
        let text = render("t", "result", "p", &v);
        assert!(text.find("\"a\"").unwrap() < text.find("\"b\"").unwrap());
        assert!(text.find("\"y\"").unwrap() < text.find("\"z\"").unwrap());
        assert_eq!(kept_body(&text), body(&v));
    }
}
