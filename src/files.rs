//! The machine's files, as the engine's own tools: `use tools { read_file,
//! write_file, list_files, find_files, grep, file_exists }`.
//!
//! Written here, in the engine, rather than handed to the programs of the
//! machine: they answer the same on every machine, need nothing installed,
//! and keep to the program's directory. A path is given from there; one that
//! is absolute, that climbs out with `..`, or that a link carries outside is
//! refused before anything is read or written.

use serde_json::{json, Value};
use std::path::{Component, Path, PathBuf};

/// The engine's tools that touch the machine's files.
pub const NAMES: [&str; 6] = [
    "read_file",
    "write_file",
    "list_files",
    "find_files",
    "grep",
    "file_exists",
];

/// What is read or listed at most: an agent reads it all.
const MOST_TEXT: usize = 200_000;
const MOST_ITEMS: usize = 2_000;
const MOST_LINES: usize = 500;

/// The place a path names, inside `root`, or why it is refused.
fn inside(root: &Path, given: &str) -> Result<PathBuf, String> {
    let rel = Path::new(given);
    if given.is_empty() {
        return Err("give a path from the program's directory, like \"notes/today.md\"".into());
    }
    if rel.is_absolute()
        || given.starts_with('~')
        || rel.components().any(|c| {
            matches!(
                c,
                Component::ParentDir | Component::Prefix(_) | Component::RootDir
            )
        })
    {
        return Err(format!(
            "`{given}` is outside the program's directory: give a path from there, without `..`"
        ));
    }
    let root = root
        .canonicalize()
        .map_err(|e| format!("the program's directory: {e}"))?;
    let full = root.join(rel);
    // Through links: what exists must really be inside; what does not yet
    // exist is judged by the folder it would be in.
    let real = match full.canonicalize() {
        Ok(p) => p,
        Err(_) => match full.parent().map(Path::canonicalize) {
            Some(Ok(parent)) => parent.join(full.file_name().unwrap_or_default()),
            _ => full.clone(),
        },
    };
    if !real.starts_with(&root) {
        return Err(format!("`{given}` leads outside the program's directory"));
    }
    Ok(real)
}

fn relative(root: &Path, p: &Path) -> String {
    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    p.strip_prefix(&root)
        .unwrap_or(p)
        .to_string_lossy()
        .replace('\\', "/")
}

/// Every file under a folder, in order, without the folders tools keep for
/// themselves.
fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = read.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if out.len() >= MOST_ITEMS * 10 {
            return;
        }
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if matches!(name, ".git" | "target" | "node_modules") {
            continue;
        }
        // A link is not followed: it could lead anywhere.
        let Ok(meta) = std::fs::symlink_metadata(&p) else {
            continue;
        };
        if meta.is_dir() {
            walk(&p, out);
        } else if meta.is_file() {
            out.push(p);
        }
    }
}

/// The answer of a file tool, or None for a tool that is not one.
pub fn call(name: &str, args: &Value, root: Option<&Path>) -> Option<Result<Value, String>> {
    if !NAMES.contains(&name) {
        return None;
    }
    let Some(root) = root else {
        return Some(Err(
            "files are read in a program's directory, and there is none here".into(),
        ));
    };
    let text = |k: &str| args[k].as_str().unwrap_or("").to_string();
    Some((|| match name {
        "read_file" => {
            let p = inside(root, &text("path"))?;
            let bytes = std::fs::read(&p).map_err(|e| format!("`{}`: {e}", text("path")))?;
            let t = String::from_utf8(bytes)
                .map_err(|_| format!("`{}` is not a text file", text("path")))?;
            Ok(json!(if t.chars().count() > MOST_TEXT {
                let kept: String = t.chars().take(MOST_TEXT).collect();
                format!("{kept}\n… (cut: more than {MOST_TEXT} characters)")
            } else {
                t
            }))
        }
        "write_file" => {
            let p = inside(root, &text("path"))?;
            if let Some(dir) = p.parent() {
                std::fs::create_dir_all(dir).map_err(|e| format!("`{}`: {e}", text("path")))?;
            }
            let body = text("text");
            // Whole or not at all: written beside it, then put in its place.
            let part = p.with_extension("spina-part");
            std::fs::write(&part, &body).map_err(|e| format!("`{}`: {e}", text("path")))?;
            std::fs::rename(&part, &p).map_err(|e| format!("`{}`: {e}", text("path")))?;
            Ok(json!(format!(
                "wrote {} ({} characters)",
                text("path"),
                body.chars().count()
            )))
        }
        "list_files" => {
            let p = inside(root, &text("path"))?;
            let mut names: Vec<String> = std::fs::read_dir(&p)
                .map_err(|e| format!("`{}`: {e}", text("path")))?
                .flatten()
                .map(|e| {
                    let n = e.file_name().to_string_lossy().to_string();
                    if e.file_type().is_ok_and(|t| t.is_dir()) {
                        format!("{n}/")
                    } else {
                        n
                    }
                })
                .collect();
            names.sort();
            names.truncate(MOST_ITEMS);
            Ok(json!(names))
        }
        "find_files" => {
            let pattern = text("pattern");
            let mut all = vec![];
            walk(&root.canonicalize().map_err(|e| e.to_string())?, &mut all);
            let found: Vec<String> = all
                .iter()
                .map(|p| relative(root, p))
                .filter(|r| glob(&pattern, r))
                .take(MOST_ITEMS)
                .collect();
            Ok(json!(found))
        }
        "grep" => {
            let needle = text("text");
            if needle.is_empty() {
                return Err("give the text to look for".into());
            }
            let p = inside(root, &text("path"))?;
            let mut files = vec![];
            if p.is_dir() {
                walk(&p, &mut files);
            } else {
                files.push(p);
            }
            let mut lines = vec![];
            'files: for f in &files {
                let Ok(body) = std::fs::read_to_string(f) else {
                    continue;
                };
                for (i, line) in body.lines().enumerate() {
                    if line.contains(&needle) {
                        lines.push(format!(
                            "{}:{}: {}",
                            relative(root, f),
                            i + 1,
                            line.trim_end()
                        ));
                        if lines.len() >= MOST_LINES {
                            lines.push(format!("… (more than {MOST_LINES} lines)"));
                            break 'files;
                        }
                    }
                }
            }
            Ok(json!(lines.join("\n")))
        }
        _ => {
            let p = inside(root, &text("path"));
            Ok(json!(p.is_ok_and(|p| p.exists())))
        }
    })())
}

/// `*` for any characters, a folder's `/` included; the whole path must match.
fn glob(pattern: &str, path: &str) -> bool {
    let pattern = pattern.trim_start_matches("./");
    if !pattern.contains('*') {
        return path == pattern || path.ends_with(&format!("/{pattern}"));
    }
    // A pattern with no folder in it names files in any folder.
    let whole = if pattern.contains('/') {
        path.to_string()
    } else {
        path.rsplit('/').next().unwrap_or(path).to_string()
    };
    let parts: Vec<&str> = pattern.split('*').collect();
    let mut rest = whole.as_str();
    for (i, part) in parts.iter().enumerate() {
        if i == 0 {
            match rest.strip_prefix(part) {
                Some(r) => rest = r,
                None => return false,
            }
        } else if i == parts.len() - 1 {
            return rest.ends_with(part);
        } else {
            match rest.find(part) {
                Some(at) => rest = &rest[at + part.len()..],
                None => return false,
            }
        }
    }
    rest.is_empty()
}
