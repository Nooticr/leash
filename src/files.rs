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

/// Files an agent does not write: the program itself, its lock, its keys,
/// its journals, and git's own folder (whose hooks and settings run commands).
fn kept(rel: &Path) -> bool {
    // Compared as a case-insensitive system that drops trailing dots and
    // spaces (macOS, Windows) would see them: `.Git`, `MAIN.LEASH.`.
    let plain = |s: &str| s.trim_end_matches(['.', ' ']).to_lowercase();
    let name = plain(rel.file_name().and_then(|n| n.to_str()).unwrap_or(""));
    let name = name.as_str();
    rel.components()
        .any(|c| matches!(c, Component::Normal(n) if plain(&n.to_string_lossy()) == ".git"))
        || matches!(name, "tools.lock" | ".env")
        || name.ends_with(".leash")
        || name.ends_with(".jsonl")
        || name.ends_with(".playing")
        || name.contains(".leash-part")
}

/// What a file may weigh to be read whole.
const MOST_BYTES: u64 = 10_000_000;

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
    // No link on the way, whether it leads out or not: a path is read the
    // way it is written, so what is checked is what is used.
    let mut at = root.clone();
    for part in rel.components() {
        if let Component::Normal(name) = part {
            at.push(name);
            if std::fs::symlink_metadata(&at).is_ok_and(|m| m.file_type().is_symlink()) {
                return Err(format!(
                    "`{given}` goes through a link: the file tools follow none"
                ));
            }
        }
    }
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

/// A file read as text: a text file as it is, a PDF by the text it shows,
/// a Word file (`.docx`) by its paragraphs.
pub fn text_of(path: &str, bytes: Vec<u8>) -> Result<String, String> {
    if bytes.starts_with(b"%PDF") {
        return pdf_text(path, &bytes);
    }
    if bytes.starts_with(b"PK\x03\x04") {
        if let Some(t) = docx_text(&bytes) {
            return Ok(t);
        }
    }
    String::from_utf8(bytes).map_err(|_| {
        format!("`{path}` is not a text file (text, PDF and Word .docx files are read)")
    })
}

/// The text a PDF shows, page after page. One that holds only pictures of
/// pages (a scan) shows none: that is said, rather than an empty text.
fn pdf_text(path: &str, bytes: &[u8]) -> Result<String, String> {
    // A PDF the reader cannot follow ends in an error, not in a stopped run.
    let read = std::panic::catch_unwind(|| pdf_extract::extract_text_from_mem(bytes));
    let t = match read {
        Ok(Ok(t)) => t,
        Ok(Err(e)) => return Err(format!("`{path}`: the PDF could not be read: {e}")),
        Err(_) => return Err(format!("`{path}`: the PDF could not be read")),
    };
    // Lines as the pages set them, without the blank runs between.
    let mut out = String::new();
    let mut blank = 0;
    for line in t.lines().map(str::trim_end) {
        if line.trim().is_empty() {
            blank += 1;
            continue;
        }
        if !out.is_empty() {
            out.push_str(if blank > 0 { "\n\n" } else { "\n" });
        }
        blank = 0;
        out.push_str(line);
    }
    if out.trim().is_empty() {
        return Err(format!(
            "`{path}` is a PDF with no text in it (pictures of pages, perhaps a scan): give it to an agent that reads images"
        ));
    }
    Ok(out)
}

/// The paragraphs of a Word file, one a line; None when it is another zip.
fn docx_text(bytes: &[u8]) -> Option<String> {
    use std::io::Read;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).ok()?;
    let mut xml = String::new();
    zip.by_name("word/document.xml")
        .ok()?
        .read_to_string(&mut xml)
        .ok()?;
    let mut out = String::new();
    let mut rest = xml.as_str();
    while let Some(i) = rest.find('<') {
        let Some(j) = rest[i..].find('>') else { break };
        let tag = &rest[i + 1..i + j];
        let after = &rest[i + j + 1..];
        let name = tag.split([' ', '/']).next().unwrap_or("");
        match name {
            "w:t" if !tag.ends_with('/') => {
                let end = after.find("</w:t>").unwrap_or(after.len());
                out.push_str(&unescape(&after[..end]));
                rest = &after[end..];
                continue;
            }
            "w:tab" => out.push('\t'),
            "w:br" | "w:cr" => out.push('\n'),
            "" if tag == "/w:p" => out.push('\n'),
            _ => {}
        }
        rest = after;
    }
    Some(out.trim_end().to_string())
}

fn unescape(t: &str) -> String {
    t.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

fn relative(root: &Path, p: &Path) -> String {
    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    p.strip_prefix(&root)
        .unwrap_or(p)
        .to_string_lossy()
        .replace('\\', "/")
}

/// Every file under a folder, in order, without the folders tools keep for
/// themselves: git's, a build's, and the engine's own (`.leash`, where runs
/// and evals are kept, and `.versions`, the copies of the program each
/// version of it was, beside the journals).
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
        if matches!(name, ".git" | "target" | "node_modules" | ".leash" | ".versions") {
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
pub fn call(
    name: &str,
    args: &Value,
    root: Option<&Path>,
    writes: bool,
) -> Option<Result<Value, String>> {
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
            let meta = std::fs::metadata(&p).map_err(|e| format!("`{}`: {e}", text("path")))?;
            if !meta.is_file() {
                return Err(format!("`{}` is not a file", text("path")));
            }
            if meta.len() > MOST_BYTES {
                return Err(format!(
                    "`{}` is {} bytes: more than a file tool reads ({MOST_BYTES})",
                    text("path"),
                    meta.len()
                ));
            }
            let bytes = std::fs::read(&p).map_err(|e| format!("`{}`: {e}", text("path")))?;
            let t = text_of(&text("path"), bytes)?;
            Ok(json!(if t.chars().count() > MOST_TEXT {
                let kept: String = t.chars().take(MOST_TEXT).collect();
                format!("{kept}\n… (cut: more than {MOST_TEXT} characters)")
            } else {
                t
            }))
        }
        "write_file" => {
            if !writes {
                return Err(
                    "a test writes no file: say what `write_file` answers (`tool write_file returns \"...\"`)"
                        .into(),
                );
            }
            let given = text("path");
            if kept(Path::new(&given)) {
                return Err(format!(
                    "`{given}` is not written by an agent: the program, its lock, its keys, its journals and `.git` are kept"
                ));
            }
            let p = inside(root, &given)?;
            if p.is_dir() || p == root.canonicalize().unwrap_or_default() {
                return Err(format!("`{given}` is a folder: give a file's path"));
            }
            if let Some(dir) = p.parent() {
                std::fs::create_dir_all(dir).map_err(|e| format!("`{given}`: {e}"))?;
            }
            let body = text("text");
            // Whole or not at all: written beside it, under a name of its
            // own, then put in its place.
            let mut part = p.clone().into_os_string();
            part.push(format!(
                ".leash-part-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0)
            ));
            let part = PathBuf::from(part);
            std::fs::write(&part, &body).map_err(|e| format!("`{given}`: {e}"))?;
            std::fs::rename(&part, &p).map_err(|e| {
                let _ = std::fs::remove_file(&part);
                format!("`{given}`: {e}")
            })?;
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
                // Text files of a reasonable size; a model's weights are not
                // searched.
                if std::fs::metadata(f)
                    .map(|m| !m.is_file() || m.len() > MOST_BYTES)
                    .unwrap_or(true)
                {
                    continue;
                }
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

/// The place a file an agent writes goes, inside `root`, or why it may not:
/// a kept file, a folder, a path outside. For a tool that writes besides
/// `write_file` (`download_file`).
pub fn writable(root: &Path, given: &str) -> Result<PathBuf, String> {
    if kept(Path::new(given)) {
        return Err(format!(
            "`{given}` is not written by an agent: the program, its lock, its keys, its journals and `.git` are kept"
        ));
    }
    let p = inside(root, given)?;
    if p.is_dir() || p == root.canonicalize().unwrap_or_default() {
        return Err(format!("`{given}` is a folder: give a file's path"));
    }
    Ok(p)
}

/// The bytes written whole at a place `writable` gave, or not at all:
/// beside it under a name of its own, then put in its place.
pub fn put(p: &Path, given: &str, bytes: &[u8]) -> Result<(), String> {
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("`{given}`: {e}"))?;
    }
    let mut part = p.to_path_buf().into_os_string();
    part.push(format!(
        ".leash-part-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let part = PathBuf::from(part);
    std::fs::write(&part, bytes).map_err(|e| format!("`{given}`: {e}"))?;
    std::fs::rename(&part, p).map_err(|e| {
        let _ = std::fs::remove_file(&part);
        format!("`{given}`: {e}")
    })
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
