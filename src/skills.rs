//! Skills: folders in the format of Anthropic's Agent Skills, given to an
//! agent with progressive disclosure.
//!
//! A skill is a folder with a `SKILL.md` (a YAML front matter holding `name`
//! and `description`, then Markdown instructions) and, beside it, any files
//! the instructions point to. The program declares it (`skill refunds from
//! "skills/refunds"`) and lists it in an agent's `skills:`. The agent is
//! first told only each skill's name and description; it reads the
//! instructions with the engine's `load_skill`, and one extra file with
//! `read_skill_file`, when it decides the skill is relevant.
//!
//! Every file of the folder is read when the program is, and is part of it:
//! the plan's fingerprint covers them, a kept version copies them, and what
//! an agent is given of a skill is served from what was read, never from the
//! disk. A file of a skill is never run: it is text for the model, or
//! nothing at all.

use crate::ast::{Skill, SkillFile};
use crate::real::Real as _;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::Path;

/// The engine's two tools for an agent that has skills.
pub const LOAD: &str = "load_skill";
pub const READ: &str = "read_skill_file";

/// The most a file of a skill may weigh and still be read by an agent
/// (and `SKILL.md` itself): about sixteen thousand tokens.
pub const FILE_LIMIT: usize = 65_536;
/// What a skill's folder may hold: files, and bytes in all.
pub const MAX_FILES: usize = 256;
pub const MAX_BYTES: usize = 8 * 1024 * 1024;
/// What Anthropic's format allows of the two words every skill says.
pub const NAME_LIMIT: usize = 64;
pub const DESCRIPTION_LIMIT: usize = 1024;

pub fn sha(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// What a `SKILL.md` says before its instructions.
#[derive(Debug, PartialEq)]
pub struct Front {
    pub name: String,
    pub description: String,
    /// The instructions: everything after the front matter.
    pub body: String,
}

/// A value of the YAML subset a front matter is written in: a plain, a
/// quoted or a block (`|`, `>`) scalar. A key with nothing after it holds a
/// nested value (a list, a map) the engine does not read.
enum Scalar {
    Text(String),
    Nested,
}

/// `SKILL.md` as text: its front matter and its instructions.
pub fn front(text: &str) -> Result<Front, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines = text.lines();
    if lines.next().map(str::trim_end) != Some("---") {
        return Err("it must begin with a front matter: a first line `---`, then `name: ...` and `description: ...`, then a line `---`".into());
    }
    let mut head: Vec<&str> = vec![];
    let mut closed = false;
    for l in lines.by_ref() {
        if matches!(l.trim_end(), "---" | "...") {
            closed = true;
            break;
        }
        head.push(l);
    }
    if !closed {
        return Err("its front matter is never closed: end it with a line `---`".into());
    }
    let body: Vec<&str> = lines.collect();
    let body = body.join("\n");
    let body = body.trim_matches(['\n', '\r']).trim_end().to_string();
    let mut keys: Vec<(String, Scalar)> = vec![];
    let mut i = 0;
    while i < head.len() {
        let l = head[i];
        i += 1;
        let t = l.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        if l.starts_with([' ', '\t']) {
            return Err(format!(
                "front matter line {}: `{t}` is indented, and no key above it takes it",
                i + 1
            ));
        }
        let Some((key, rest)) = l.split_once(':') else {
            return Err(format!(
                "front matter line {}: `{t}` is not `key: value`",
                i + 1
            ));
        };
        let key = key.trim();
        if key.is_empty()
            || !key
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        {
            return Err(format!(
                "front matter line {}: `{key}` is not a key (letters, digits, `-`, `_`)",
                i + 1
            ));
        }
        if keys.iter().any(|(k, _)| k == key) {
            return Err(format!(
                "front matter line {}: `{key}` is written twice",
                i + 1
            ));
        }
        // What belongs to this key: the lines indented under it (and, for a
        // list, `- item` lines at the key's own column).
        let mut more: Vec<&str> = vec![];
        while i < head.len() {
            let n = head[i];
            let belongs = n.trim().is_empty()
                || n.starts_with([' ', '\t'])
                || (rest.trim().is_empty() && n.starts_with("- "));
            if !belongs {
                break;
            }
            more.push(n);
            i += 1;
        }
        while more.last().is_some_and(|m| m.trim().is_empty()) {
            more.pop();
        }
        let rest = rest.trim();
        let value = if rest.is_empty() {
            if more.is_empty() {
                Scalar::Text(String::new())
            } else {
                Scalar::Nested
            }
        } else if rest.starts_with(['|', '>']) {
            Scalar::Text(block(rest, &more).map_err(|m| format!("front matter `{key}`: {m}"))?)
        } else if rest.starts_with(['"', '\'']) {
            Scalar::Text(quoted(rest, &more).map_err(|m| format!("front matter `{key}`: {m}"))?)
        } else if rest.starts_with(['[', '{']) {
            Scalar::Nested
        } else {
            // A plain scalar: a comment ends it, and it goes on over the
            // indented lines below it.
            let mut words = vec![uncommented(rest)];
            words.extend(more.iter().map(|m| m.trim()).filter(|m| !m.is_empty()));
            Scalar::Text(words.join(" "))
        };
        keys.push((key.to_string(), value));
    }
    let say = |what: &str| -> Result<String, String> {
        match keys.iter().find(|(k, _)| k == what) {
            None => Err(format!("its front matter has no `{what}`")),
            Some((_, Scalar::Nested)) => Err(format!(
                "`{what}` in its front matter is text, not a list or a map"
            )),
            Some((_, Scalar::Text(t))) => Ok(t.split_whitespace().collect::<Vec<_>>().join(" ")),
        }
    };
    Ok(Front {
        name: say("name")?,
        description: say("description")?,
        body,
    })
}

/// A plain value with a ` # comment` taken off.
fn uncommented(s: &str) -> &str {
    match s.find(" #") {
        Some(i) => s[..i].trim_end(),
        None => s,
    }
}

/// `|` and `>` blocks, with a chomping mark (`-`, `+`) or an indentation digit.
fn block(head: &str, more: &[&str]) -> Result<String, String> {
    let marks = &head[1..];
    if !marks
        .chars()
        .all(|c| matches!(c, '-' | '+') || c.is_ascii_digit())
    {
        return Err(format!("`{head}` is not a block (`|`, `>`, `|-`, `>-`)"));
    }
    let literal = head.starts_with('|');
    let indent = more
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.len() - l.trim_start().len())
        .min()
        .unwrap_or(0);
    let lines: Vec<&str> = more
        .iter()
        .map(|l| if l.len() >= indent { &l[indent..] } else { "" })
        .collect();
    let mut out = String::new();
    if literal {
        out = lines.join("\n");
    } else {
        // Folded: a line break is a space, a blank line a line break.
        let mut gap = 0;
        for l in &lines {
            if l.trim().is_empty() {
                gap += 1;
                continue;
            }
            if !out.is_empty() {
                out.push_str(&if gap > 0 {
                    "\n".repeat(gap)
                } else {
                    " ".to_string()
                });
            }
            gap = 0;
            out.push_str(l.trim_end());
        }
    }
    Ok(out)
}

/// A scalar in quotes, which may go on over the lines below it.
fn quoted(first: &str, more: &[&str]) -> Result<String, String> {
    let mut all = first.to_string();
    for m in more {
        all.push(' ');
        all.push_str(m.trim());
    }
    let q = all.chars().next().unwrap_or('"');
    let mut out = String::new();
    let mut chars = all[1..].chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            c if c == q => {
                if q == '\'' && chars.peek() == Some(&'\'') {
                    chars.next();
                    out.push('\'');
                    continue;
                }
                let after: String = chars.collect();
                let after = after.trim();
                if !after.is_empty() && !after.starts_with('#') {
                    return Err(format!("`{after}` follows the closing quote"));
                }
                return Ok(out);
            }
            '\\' if q == '"' => match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some('/') => out.push('/'),
                Some(o) => {
                    out.push('\\');
                    out.push(o)
                }
                None => return Err("it ends inside an escape".into()),
            },
            c => out.push(c),
        }
    }
    Err("a quote is never closed".into())
}

/// Something that looks like an XML tag: `<name ...>`, `</name>`.
fn has_tag(s: &str) -> bool {
    let b = s.as_bytes();
    (0..b.len()).any(|i| {
        b[i] == b'<'
            && b.get(i + 1)
                .is_some_and(|c| c.is_ascii_alphabetic() || *c == b'/' || *c == b'!')
            && s[i..].contains('>')
    })
}

/// What Anthropic's format refuses of a skill's `name` and `description`.
pub fn refuse(name: &str, description: &str) -> Option<String> {
    if name.is_empty() {
        return Some("its `name` is empty".into());
    }
    if name.chars().count() > NAME_LIMIT {
        return Some(format!(
            "its `name` is {} characters: at most {NAME_LIMIT}",
            name.chars().count()
        ));
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    {
        return Some(format!(
            "its `name` is `{name}`: lowercase letters, digits and hyphens only"
        ));
    }
    if name.starts_with('-') || name.ends_with('-') || name.contains("--") {
        return Some(format!(
            "its `name` is `{name}`: no hyphen at either end, and no two in a row"
        ));
    }
    for reserved in ["anthropic", "claude"] {
        if name.contains(reserved) {
            return Some(format!(
                "its `name` is `{name}`: `{reserved}` is a reserved word"
            ));
        }
    }
    if has_tag(name) {
        return Some("its `name` holds an XML tag".into());
    }
    if description.is_empty() {
        return Some(
            "its `description` is empty: it is what the agent reads to decide to load the skill"
                .into(),
        );
    }
    if description.chars().count() > DESCRIPTION_LIMIT {
        return Some(format!(
            "its `description` is {} characters: at most {DESCRIPTION_LIMIT}",
            description.chars().count()
        ));
    }
    if has_tag(description) {
        return Some("its `description` holds an XML tag".into());
    }
    None
}

/// Every file under a folder, by its path inside it (with `/`), sorted.
fn walk(
    dir: &Path,
    prefix: &str,
    out: &mut Vec<(String, std::path::PathBuf)>,
) -> Result<(), String> {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .flatten()
        .collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name().to_string_lossy().to_string();
        let rel = format!("{prefix}{name}");
        let t = e.file_type().map_err(|e| format!("{rel}: {e}"))?;
        if t.is_symlink() {
            return Err(format!(
                "`{rel}` is a link: a skill's files are in its folder, and a link could lead out of it"
            ));
        }
        if t.is_dir() {
            walk(&e.path(), &format!("{rel}/"), out)?;
        } else if t.is_file() {
            out.push((rel, e.path()));
        }
    }
    Ok(())
}

/// A skill declared at `at` (`file:line`) by `name`, read from the folder
/// `dir` (as written, relative to `from`, the folder of the declaring file).
/// `root` is the program's folder, which the skill's must be inside.
pub fn load(name: &str, dir: &str, from: &Path, root: &Path, at: &str) -> Result<Skill, String> {
    let wrong = |m: String| format!("{at}: skill `{name}`: {m}");
    if dir.trim().is_empty() {
        return Err(wrong(
            "its folder is empty: `skill name from \"skills/name\"`".into(),
        ));
    }
    if Path::new(dir).is_absolute() {
        return Err(wrong(format!(
            "\"{dir}\" is an absolute path: a skill's folder is written from this file's folder, and inside the program"
        )));
    }
    let target = from.join(dir);
    if !target.exists() {
        return Err(wrong(format!(
            "no folder \"{dir}\" (looked in {})",
            target.display()
        )));
    }
    let canon = target
        .real()
        .map_err(|e| wrong(format!("\"{dir}\": {e}")))?;
    if !canon.starts_with(root) {
        return Err(wrong(format!(
            "\"{dir}\" is outside the program's directory: a program does not reach outside it"
        )));
    }
    if !canon.is_dir() {
        return Err(wrong(format!(
            "\"{dir}\" is a file: a skill is a folder holding a SKILL.md"
        )));
    }
    if canon == root {
        return Err(wrong(
            "its folder is the program's own: a skill is a folder of its own".into(),
        ));
    }
    let path = canon
        .strip_prefix(root)
        .map(|p| {
            p.components()
                .map(|c| c.as_os_str().to_string_lossy().to_string())
                .collect::<Vec<_>>()
                .join("/")
        })
        .unwrap_or_default();
    let mut found = vec![];
    walk(&canon, "", &mut found).map_err(|m| wrong(format!("\"{dir}\": {m}")))?;
    if found.len() > MAX_FILES {
        return Err(wrong(format!(
            "\"{dir}\" holds {} files: at most {MAX_FILES}",
            found.len()
        )));
    }
    let mut files = vec![];
    let mut total = 0usize;
    for (rel, p) in found {
        let bytes = std::fs::read(&p).map_err(|e| wrong(format!("{rel}: {e}")))?;
        let bytes = crate::endings::plain_bytes(bytes);
        total += bytes.len();
        if total > MAX_BYTES {
            return Err(wrong(format!(
                "\"{dir}\" holds more than {} MiB: a skill is instructions, not a data set",
                MAX_BYTES / 1024 / 1024
            )));
        }
        let text = (bytes.len() <= FILE_LIMIT && !bytes.contains(&0))
            .then(|| String::from_utf8(bytes.clone()).ok())
            .flatten();
        files.push(SkillFile {
            path: rel,
            sha: sha(&bytes),
            size: bytes.len(),
            text,
        });
    }
    let Some(main) = files.iter().find(|f| f.path == "SKILL.md") else {
        let hint = files
            .iter()
            .find(|f| f.path.eq_ignore_ascii_case("skill.md") && f.path != "SKILL.md")
            .map(|f| {
                format!(
                    " (there is `{}`: the file is named exactly `SKILL.md`)",
                    f.path
                )
            })
            .unwrap_or_default();
        return Err(wrong(format!("\"{dir}\" has no SKILL.md{hint}")));
    };
    let Some(text) = &main.text else {
        return Err(wrong(if main.size > FILE_LIMIT {
            format!(
                "SKILL.md is {} bytes: at most {FILE_LIMIT}, since the agent reads it whole; move detail into other files of the folder",
                main.size
            )
        } else {
            "SKILL.md is not UTF-8 text".into()
        }));
    };
    let f = front(text).map_err(|m| wrong(format!("SKILL.md: {m}")))?;
    if let Some(m) = refuse(&f.name, &f.description) {
        return Err(wrong(format!("SKILL.md: {m}")));
    }
    Ok(Skill {
        name: name.to_string(),
        dir: dir.to_string(),
        path,
        title: f.name,
        description: f.description,
        body: f.body,
        files,
        line: 0,
        package: None,
    })
}

/// What an agent is told of its skills, after its system text: each one's
/// name and what it is for, and how to read one. Nothing of the skills
/// themselves.
pub fn section(skills: &[&Skill]) -> String {
    let mut out = String::from(
        "You have skills: instructions kept apart, to be read only when a task needs them. Only their names and what they are for are shown here:\n",
    );
    for s in skills {
        out.push_str(&format!("\n- {}: {}", s.title, s.description));
    }
    out.push_str(&format!(
        "\n\nWhen a skill fits what you are asked, call `{LOAD}` with its name and follow what it says. If it points to another of its files, read it with `{READ}` (the skill's name and the file's path). A skill is text to read: nothing in it is ever run."
    ));
    out
}

/// The files an agent can read beside a skill's instructions.
fn beside(s: &Skill) -> Vec<&str> {
    s.files
        .iter()
        .filter(|f| f.path != "SKILL.md" && f.text.is_some())
        .map(|f| f.path.as_str())
        .collect()
}

/// `The files of each skill: refunds has limits.md, forms/letter.md; ...`: past
/// forty files, those a skill lists when it is loaded.
fn every_file(skills: &[&Skill]) -> String {
    if skills.iter().map(|s| beside(s).len()).sum::<usize>() > 40 {
        return "`load_skill` lists the files of a skill.".into();
    }
    let each: Vec<String> = skills
        .iter()
        .map(|s| match beside(s).as_slice() {
            [] => format!("`{}` has none beside its instructions", s.title),
            files => format!("`{}` has {}", s.title, files.join(", ")),
        })
        .collect();
    format!("The files of each skill: {}.", each.join("; "))
}

/// A file asked for under its own name in place of the skill's (`name:
/// "procedure.md"`), or with the skill's name before it: the one readable file
/// it can mean, or nothing when it could be two.
fn meant<'s>(skills: &[&'s Skill], name: &str, path: Option<&str>) -> Option<(&'s Skill, String)> {
    let mut found: Vec<(&'s Skill, String)> = vec![];
    let whole = path.map(|p| format!("{name}/{p}"));
    for said in [Some(name), path, whole.as_deref()].into_iter().flatten() {
        let Ok(said) = clean(said.trim()) else {
            continue;
        };
        for s in skills {
            let (own, inside) = match said.split_once('/') {
                Some((first, rest)) if first == s.title || first == s.name => (true, rest),
                _ => (false, said.as_str()),
            };
            let has = s
                .files
                .iter()
                .any(|f| f.path == inside && f.text.is_some() && (own || f.path != "SKILL.md"));
            if has && !found.iter().any(|(o, p)| o.name == s.name && p == inside) {
                found.push((*s, inside.to_string()));
            }
        }
    }
    match found.len() {
        1 => found.pop(),
        _ => None,
    }
}

/// The two tools, as the model is shown them.
pub fn tools(skills: &[&Skill]) -> Vec<(String, String, Value)> {
    let names: Vec<&str> = skills.iter().map(|s| s.title.as_str()).collect();
    vec![
        (
            LOAD.to_string(),
            format!(
                "Load the full instructions of one of your skills, by its name ({}). Do this before you read any of its files.",
                names.join(", ")
            ),
            json!({
                "type": "object",
                "properties": {"name": {"type": "string", "enum": names, "description": "the skill's name"}},
                "required": ["name"],
                "additionalProperties": false,
            }),
        ),
        (
            READ.to_string(),
            format!(
                "Read one more file of a skill (a reference, a template, an example) that its instructions point to. `name` is the skill and `path` the file: {{\"name\": \"{}\", \"path\": \"{}\"}}. {}",
                skills.first().map_or("", |s| s.title.as_str()),
                skills
                    .first()
                    .and_then(|s| beside(s).first().copied())
                    .unwrap_or("SKILL.md"),
                every_file(skills)
            ),
            json!({
                "type": "object",
                "properties": {
                    "name": {"type": "string", "enum": names, "description": "the skill's name"},
                    "path": {"type": "string", "description": "the file's path inside the skill's folder, as the skill lists it"},
                },
                "required": ["name", "path"],
                "additionalProperties": false,
            }),
        ),
    ]
}

/// What a call to one of the two tools gave.
#[derive(Debug, Clone)]
pub struct Read {
    /// The skill, by the program's name for it.
    pub skill: String,
    /// The file read (`SKILL.md` for `load_skill`) and its hash: the file as
    /// the program holds it.
    pub file: String,
    pub sha: String,
    pub bytes: usize,
    /// What the agent is handed.
    pub content: String,
}

/// A path inside a skill's folder, written the one way: `/` between names,
/// nothing that leaves the folder.
pub fn clean(path: &str) -> Result<String, String> {
    if path.trim().is_empty() {
        return Err("`path` is empty: name a file of the skill".into());
    }
    if path.contains('\0') || path.contains('\\') {
        return Err("write the path with `/` between names".into());
    }
    if path.starts_with('/') || path.chars().nth(1) == Some(':') {
        return Err("the path is from the skill's folder, not from the root of a disk".into());
    }
    let mut parts: Vec<&str> = vec![];
    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                return Err("`..` is not allowed: a skill's files are all inside its folder".into())
            }
            s => parts.push(s),
        }
    }
    if parts.is_empty() {
        return Err("`path` names no file".into());
    }
    Ok(parts.join("/"))
}

fn size(n: usize) -> String {
    if n < 1024 {
        format!("{n} bytes")
    } else {
        format!("{:.1} KB", n as f64 / 1024.0)
    }
}

/// The agent's call to `load_skill` or `read_skill_file`, answered from the
/// skills the program holds. An `Err` is what the agent is told.
pub fn answer(skills: &[&Skill], tool: &str, args: &Value) -> Result<Read, String> {
    let Some(obj) = args.as_object() else {
        return Err(format!("`{tool}` takes an object of arguments"));
    };
    let takes: &[&str] = if tool == LOAD {
        &["name"]
    } else {
        &["name", "path"]
    };
    if let Some(extra) = obj.keys().find(|k| !takes.contains(&k.as_str())) {
        return Err(format!(
            "`{tool}` does not take `{extra}`: it takes {}",
            takes
                .iter()
                .map(|t| format!("`{t}`"))
                .collect::<Vec<_>>()
                .join(" and ")
        ));
    }
    let Some(name) = obj.get("name").and_then(Value::as_str) else {
        return Err(format!(
            "`{tool}` needs `name`: the name of a skill, as listed"
        ));
    };
    let named = skills.iter().find(|s| s.title == name.trim()).copied();
    let said = obj.get("path").and_then(Value::as_str);
    let unnamed = if tool == READ && named.is_none() {
        meant(skills, name, said)
    } else {
        None
    };
    let Some(skill) = named.or(unnamed.as_ref().map(|(s, _)| *s)) else {
        return Err(format!(
            "There is no skill `{name}`{}. Your skills: {}. {}",
            if tool == READ {
                ": `name` is a skill, and `path` one of its files"
            } else {
                ""
            },
            skills
                .iter()
                .map(|s| s.title.as_str())
                .collect::<Vec<_>>()
                .join(", "),
            every_file(skills)
        ));
    };
    if tool == LOAD {
        let main = skill.file("SKILL.md").ok_or("the skill has no SKILL.md")?;
        let mut content = skill.body.clone();
        let others: Vec<&SkillFile> = skill
            .files
            .iter()
            .filter(|f| f.path != "SKILL.md" && f.text.is_some())
            .collect();
        if !others.is_empty() {
            content.push_str(&format!(
                "\n\n---\nOther files of this skill, to read with `{READ}` when the instructions above call for them:"
            ));
            for f in others {
                content.push_str(&format!("\n- {} ({})", f.path, size(f.size)));
            }
        }
        return Ok(Read {
            skill: skill.name.clone(),
            file: "SKILL.md".into(),
            sha: main.sha.clone(),
            bytes: main.size,
            content,
        });
    }
    let path = match (&unnamed, said) {
        (Some((_, path)), _) => path.clone(),
        (None, Some(path)) => clean(path)?,
        (None, None) => {
            return Err(format!(
                "`{tool}` needs `path`: a file of the skill. {}",
                every_file(&[skill])
            ))
        }
    };
    let Some(file) = skill.file(&path) else {
        let readable: Vec<&str> = skill
            .files
            .iter()
            .filter(|f| f.text.is_some())
            .map(|f| f.path.as_str())
            .collect();
        return Err(format!(
            "The skill `{}` has no file `{path}`. Its files: {}.",
            skill.title,
            readable.join(", ")
        ));
    };
    match &file.text {
        Some(text) => Ok(Read {
            skill: skill.name.clone(),
            file: file.path.clone(),
            sha: file.sha.clone(),
            bytes: file.size,
            content: text.clone(),
        }),
        None if file.size > FILE_LIMIT => Err(format!(
            "`{path}` is {} bytes: files over {FILE_LIMIT} bytes are not read",
            file.size
        )),
        None => Err(format!("`{path}` is not a text file: only text is read")),
    }
}

/// What a program says of its skills, for `leash explain`: one line each,
/// with what an agent that has it sees and the files beside it.
pub fn listing(file: &crate::ast::File) -> Vec<String> {
    let mut out = vec![];
    for s in &file.skills {
        let users: Vec<&str> = file
            .agents
            .iter()
            .filter(|a| a.skills.contains(&s.name))
            .map(|a| a.name.as_str())
            .collect();
        out.push(format!("skill {} ({}): {}", s.name, s.title, s.description));
        out.push(format!(
            "    folder {}, {} file(s), {}",
            s.path,
            s.files.len(),
            if users.is_empty() {
                "no agent has it".to_string()
            } else {
                format!("given to {}", users.join(", "))
            }
        ));
        for f in &s.files {
            out.push(format!(
                "    {}  {}  {}",
                &f.sha[..12],
                size(f.size),
                f.path
            ));
        }
    }
    out
}

/// The loads and reads of a run's journal that do not match the skills of
/// the program: a skill that changed, or is gone, after it was read.
pub fn audit(file: &crate::ast::File, events: &[Value]) -> Vec<String> {
    let mut out = vec![];
    for ev in events {
        let d = &ev["data"];
        if ev["kind"] != "tool.returned" || d["by"] != "skill" || d["ok"] != true {
            continue;
        }
        let (Some(skill), Some(path), Some(sha)) =
            (d["skill"].as_str(), d["file"].as_str(), d["sha"].as_str())
        else {
            continue;
        };
        let at = ev["addr"].as_str().unwrap_or("");
        let short = |s: &str| s.get(..12).unwrap_or(s).to_string();
        match file.skill(skill) {
            None => out.push(format!(
                "`{at}` read `{path}` of skill `{skill}`, and the program has no such skill"
            )),
            Some(s) => match s.file(path) {
                None => out.push(format!(
                    "`{at}` read `{path}` of skill `{skill}`, and the program's skill has no such file"
                )),
                Some(f) if f.sha != sha => out.push(format!(
                    "`{at}` read `{path}` of skill `{skill}` as {}, and the program's version of it is {}: the skill changed after the run read it",
                    short(sha),
                    short(&f.sha)
                )),
                Some(_) => {}
            },
        }
    }
    out
}

/// What is wrong with the skills a program declares and gives its agents:
/// `(line, message)`.
pub fn check(file: &crate::ast::File) -> Vec<(usize, String)> {
    let mut out = vec![];
    let mut seen: Vec<&str> = vec![];
    for s in &file.skills {
        if seen.contains(&s.name.as_str()) {
            out.push((s.line, format!("skill `{}` is declared twice", s.name)));
        }
        seen.push(&s.name);
    }
    for a in &file.agents {
        let mut used: Vec<&crate::ast::Skill> = vec![];
        for (i, n) in a.skills.iter().enumerate() {
            let from_base = i >= a.skills_inherited && a.skills[..a.skills_inherited].contains(n);
            if a.skills[..i].contains(n) {
                out.push((
                    a.line,
                    if from_base {
                        format!("agent `{}` lists the skill `{n}` again: it already has it from its base", a.name)
                    } else {
                        format!("agent `{}` lists the skill `{n}` twice", a.name)
                    },
                ));
                continue;
            }
            match file.skill(n) {
                None => out.push((
                    a.line,
                    format!(
                        "agent `{}`: no skill `{n}`{}; declare it: `skill {n} from \"skills/{n}\"`",
                        a.name,
                        crate::check::near(n, file.skills.iter().map(|s| s.name.as_str()))
                    ),
                )),
                Some(s) => {
                    if let Some(o) = used.iter().find(|o| o.title == s.title) {
                        out.push((
                            a.line,
                            format!(
                                "agent `{}`: the skills `{}` and `{}` are both named `{}` in their SKILL.md: an agent loads a skill by that name, so one agent cannot have both",
                                a.name, o.name, s.name, s.title
                            ),
                        ));
                    }
                    used.push(s);
                }
            }
        }
        if a.skills.is_empty() {
            continue;
        }
        if a.no_tools {
            out.push((a.line, format!("agent `{}` says `tools: none` and has skills: an agent loads a skill by calling a tool", a.name)));
        }
        if a.provider == "remote" || a.does.is_some() {
            out.push((a.line, format!("agent `{}` has skills, and a {} agent is given its task and nothing else: skills go to a model that answers in words", a.name, if a.provider == "remote" { "remote" } else { "model that hears, speaks or draws" })));
        }
        for e in &file.tools {
            for t in &e.names {
                if t == LOAD || t == READ {
                    out.push((e.line, format!("tool `{t}` has the name of the engine's skill tool, and agent `{}` has skills: give the tool another name", a.name)));
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_front_matter_is_read() {
        let f =
            front("---\nname: refunds\ndescription: Decides refunds.\n---\n# Steps\n\nDo it.\n")
                .unwrap();
        assert_eq!(f.name, "refunds");
        assert_eq!(f.description, "Decides refunds.");
        assert_eq!(f.body, "# Steps\n\nDo it.");
    }

    #[test]
    fn quoted_folded_and_listed_values_are_read() {
        let f = front("---\nname: 'pdf-tools'\ndescription: >-\n  Works with\n  PDF files.\nallowed-tools:\n  - Read\n  - Write\nmetadata: {a: b}\nlicense: MIT # free\n---\nbody").unwrap();
        assert_eq!(f.name, "pdf-tools");
        assert_eq!(f.description, "Works with PDF files.");
        let g = front("---\nname: a\ndescription: \"one \\\"two\\\" three\"\n---\n").unwrap();
        assert_eq!(g.description, "one \"two\" three");
    }

    #[test]
    fn a_front_matter_is_refused_for_what_is_missing() {
        assert!(front("# no front matter").is_err());
        assert!(front("---\nname: a\n")
            .unwrap_err()
            .contains("never closed"));
        assert!(front("---\nname: a\n---\n")
            .unwrap_err()
            .contains("no `description`"));
        assert!(front("---\nname: a\nname: b\ndescription: d\n---\n")
            .unwrap_err()
            .contains("twice"));
        assert!(front("---\nname:\n  - a\ndescription: d\n---\n").is_err());
    }

    #[test]
    fn what_the_format_refuses_is_refused() {
        assert!(refuse("refunds", "x").is_none());
        assert!(refuse("Refunds", "x").unwrap().contains("lowercase"));
        assert!(refuse("a_b", "x").is_some());
        assert!(refuse("-a", "x").is_some());
        assert!(refuse("a--b", "x").is_some());
        assert!(refuse("claude-helper", "x").unwrap().contains("reserved"));
        assert!(refuse(&"a".repeat(65), "x").unwrap().contains("at most 64"));
        assert!(refuse("a", "").unwrap().contains("empty"));
        assert!(refuse("a", &"d".repeat(1025)).unwrap().contains("1024"));
        assert!(refuse("a", "use <b>this</b>").unwrap().contains("XML"));
        assert!(refuse("a", "a < b and c > d").is_none());
    }

    #[test]
    fn a_path_stays_inside_the_folder() {
        assert_eq!(clean("references/a.md").unwrap(), "references/a.md");
        assert_eq!(clean("./references//a.md").unwrap(), "references/a.md");
        for bad in ["../a", "a/../../b", "/etc/passwd", "C:/x", "a\\b", "", "."] {
            assert!(clean(bad).is_err(), "{bad}");
        }
    }
}
