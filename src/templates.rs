//! The examples, inside the binary: `leash new <dir> --from <example>` and
//! `leash new --list`. The table is made by build.rs from `examples/`.

include!(concat!(env!("OUT_DIR"), "/templates.rs"));

use std::path::{Component, Path, PathBuf};

/// The names of the examples, in order.
pub fn names() -> Vec<&'static str> {
    let mut v: Vec<&'static str> = vec![];
    for (name, _, _) in EXAMPLE_FILES {
        if v.last() != Some(name) {
            v.push(name);
        }
    }
    v
}

/// The files of one example: (path inside it, bytes).
pub fn files(example: &str) -> Vec<(&'static str, &'static [u8])> {
    EXAMPLE_FILES
        .iter()
        .filter(|(n, _, _)| *n == example)
        .map(|(_, p, b)| (*p, *b))
        .collect()
}

/// One line on what an example is: the first sentence of the comment that
/// opens its `main.leash` (or `workspace.leash`).
pub fn describe(example: &str) -> String {
    let text = files(example)
        .into_iter()
        .find(|(p, _)| *p == "main.leash")
        .or_else(|| {
            files(example)
                .into_iter()
                .find(|(p, _)| *p == "workspace.leash")
        })
        .map(|(_, b)| String::from_utf8_lossy(b).to_string())
        .unwrap_or_default();
    first_sentence(&text)
}

fn first_sentence(source: &str) -> String {
    let mut words: Vec<&str> = vec![];
    for line in source.lines() {
        let t = line.trim();
        let Some(body) = t.strip_prefix("//") else {
            if words.is_empty() && t.is_empty() {
                continue;
            }
            break;
        };
        let body = body.strip_prefix('/').unwrap_or(body).trim();
        if body.is_empty() {
            if words.is_empty() {
                continue;
            }
            break;
        }
        words.extend(body.split_whitespace());
        if body.ends_with('.') {
            break;
        }
    }
    let joined = words.join(" ");
    // The first sentence: up to a full stop followed by a space.
    let sentence = match joined.find(". ") {
        Some(i) => &joined[..=i],
        None => &joined,
    };
    let sentence = sentence.trim_end_matches('.');
    if sentence.chars().count() <= 100 {
        return sentence.to_string();
    }
    // Too long for a line: at the last clause that fits, else the last word.
    let head: String = sentence.chars().take(100).collect();
    let clause = [", ", ": ", "; "]
        .iter()
        .filter_map(|m| head.rfind(m))
        .max();
    match clause {
        Some(i) if i >= 40 => head[..i].to_string(),
        _ => match head.rsplit_once(' ') {
            Some((a, _)) => format!("{a}..."),
            None => head,
        },
    }
}

/// A path from the table, joined under `root` only if it stays inside.
fn inside(root: &Path, rel: &str) -> Result<PathBuf, String> {
    let mut out = root.to_path_buf();
    for c in Path::new(rel).components() {
        match c {
            Component::Normal(p) => out.push(p),
            _ => return Err(format!("{rel}: a path that leaves the folder")),
        }
    }
    Ok(out)
}

/// Writes the files of an example under `dir`; the paths written.
pub fn write(example: &str, dir: &str) -> Result<Vec<String>, String> {
    let root = Path::new(dir);
    let mut written = vec![];
    for (rel, bytes) in files(example) {
        let path = inside(root, rel)?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::write(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        written.push(rel.to_string());
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sentence_of_the_opening_comment() {
        assert_eq!(
            first_sentence("// A first line,\n// carried on. More.\n\nx"),
            "A first line, carried on"
        );
        assert_eq!(first_sentence("\n/// Doc.\nworkflow"), "Doc");
        assert_eq!(first_sentence("workflow"), "");
    }

    #[test]
    fn a_path_stays_inside() {
        assert!(inside(Path::new("d"), "../x").is_err());
        assert!(inside(Path::new("d"), "/x").is_err());
        assert_eq!(
            inside(Path::new("d"), "a/b.leash").unwrap(),
            Path::new("d/a/b.leash")
        );
    }
}
