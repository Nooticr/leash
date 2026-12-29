//! Packages: the code of another repository, reached by a name.
//!
//! A program says what it needs in its `main.leash`:
//!
//! ```text
//! package support from "https://github.com/acme/leash-support" at "v1.2.0"
//! package lib from "../shared/lib"
//! ```
//!
//! A package is a program's folder (a `main.leash`, its modules). Its
//! `public` declarations are reached under its name, `support::tasks::classify`,
//! as the program's own modules are under theirs.
//!
//! `leash fetch` is the only command that goes to the network for them. It
//! clones each package from git (the `git` command, given its arguments
//! directly), turns the tag or branch into a full commit, puts the files of
//! that commit in `.leash/packages/<name>-<commit>/` beside the program and
//! writes `packages.lock`: for each package its address, what was asked
//! (`at`), the commit, and a sha256 of its files. Every other command reads
//! the lock and that folder and nothing else: a package not fetched, or
//! whose files are not the ones fetched, is refused.
//!
//! A package read from a folder (`from "../shared/lib"`) is for working on
//! it: it is read as it is, every time, and is not in the lock.

use crate::ast::PackageDecl;
use crate::lexer::{lex, Tok};
use crate::real::Real as _;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The lock beside the program.
pub const LOCK: &str = "packages.lock";
/// Where fetched packages are kept, in the program's folder.
pub const CACHE: &str = ".leash/packages";
/// Written in the cache of a program the engine kept (`versions.rs`): its
/// packages read from folders are read from the copies kept with it.
pub const KEPT: &str = "KEPT";

/// One package as `packages.lock` holds it.
#[derive(Debug, Clone, PartialEq)]
pub struct Locked {
    pub source: String,
    pub at: String,
    pub commit: String,
    pub sha256: String,
}

/// A package the program is read with.
#[derive(Debug, Clone)]
pub struct Mount {
    pub name: String,
    pub source: String,
    pub at: Option<String>,
    /// The commit of a package from git.
    pub commit: Option<String>,
    pub sha256: Option<String>,
    /// Its folder, as the filesystem names it.
    pub dir: PathBuf,
    /// The packages it declares itself.
    pub deps: Vec<String>,
    /// Who asked for it first: "the program", or "the package `x`".
    pub by: String,
}

/// Where a package is in the program's folder: fetched, `<name>-<commit>`;
/// in a kept version, a package read from a folder is `<name>-path`.
pub fn cached_as(name: &str, commit: Option<&str>) -> String {
    match commit {
        Some(c) => format!("{CACHE}/{name}-{c}"),
        None => format!("{CACHE}/{name}-path"),
    }
}

/// Whether a package is fetched with git, or read from a folder.
pub fn is_git(source: &str) -> bool {
    ["https://", "http://", "ssh://", "git://", "file://", "git@"]
        .iter()
        .any(|p| source.starts_with(p))
        || source.ends_with(".git")
}

/// The packages a file declares at its top, read from its words alone: what
/// `leash fetch` and the loader need before the program can be read.
pub fn declared(src: &str) -> Vec<PackageDecl> {
    let Ok(toks) = lex(src) else {
        return vec![];
    };
    let word =
        |i: usize, w: &str| matches!(toks.get(i).map(|t| &t.tok), Some(Tok::Ident(x)) if x == w);
    let mut out = vec![];
    let mut depth = 0i32;
    for i in 0..toks.len() {
        match &toks[i].tok {
            Tok::Sym("{") => depth += 1,
            Tok::Sym("}") => depth -= 1,
            _ => {}
        }
        if depth != 0 || !word(i, "package") || !word(i + 2, "from") {
            continue;
        }
        let (Some(Tok::Ident(name)), Some(Tok::Str(source))) = (
            toks.get(i + 1).map(|t| &t.tok),
            toks.get(i + 3).map(|t| &t.tok),
        ) else {
            continue;
        };
        let at = match (word(i + 4, "at"), toks.get(i + 5).map(|t| &t.tok)) {
            (true, Some(Tok::Str(a))) => Some(plain(a)),
            _ => None,
        };
        out.push(PackageDecl {
            name: name.clone(),
            source: plain(source),
            at,
            brings: None,
            line: toks[i].line,
        });
    }
    out
}

fn plain(s: &str) -> String {
    s.replace(crate::lexer::OPEN, "{")
        .replace(crate::lexer::CLOSE, "}")
}

fn sha(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Every file of a package, by its path inside it with `/`, in order. What
/// is hidden (a name that begins with a dot: `.git`, `.leash`) is no part of
/// it; a symbolic link is refused, so that nothing outside the package is
/// read as part of it.
pub fn files(dir: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    fn walk(dir: &Path, rel: &str, out: &mut Vec<(String, PathBuf)>) -> Result<(), String> {
        let mut entries: Vec<_> = std::fs::read_dir(dir)
            .map_err(|e| format!("{}: {e}", dir.display()))?
            .flatten()
            .collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            let p = e.path();
            let inner = if rel.is_empty() {
                name.clone()
            } else {
                format!("{rel}/{name}")
            };
            let t = std::fs::symlink_metadata(&p)
                .map_err(|e| format!("{}: {e}", p.display()))?
                .file_type();
            if t.is_symlink() {
                return Err(format!(
                    "{}: a package holds no symbolic link: what it is made of is its own files",
                    p.display()
                ));
            }
            if t.is_dir() {
                walk(&p, &inner, out)?;
            } else if t.is_file() {
                out.push((inner, p));
            }
        }
        Ok(())
    }
    let mut out = vec![];
    walk(dir, "", &mut out)?;
    Ok(out)
}

/// The sha256 of a package's files: each path and the sha256 of its bytes.
pub fn content_hash(dir: &Path) -> Result<String, String> {
    let mut h = Sha256::new();
    for (rel, p) in files(dir)? {
        let bytes = std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        h.update(rel.as_bytes());
        h.update([0]);
        h.update(sha(&bytes).as_bytes());
        h.update([0]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// `packages.lock`, if the program has one.
pub fn read_lock(root: &Path) -> Result<BTreeMap<String, Locked>, String> {
    let path = root.join(LOCK);
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let v: Value = serde_json::from_str(&text).map_err(|e| {
        format!(
            "{}: not JSON: {e}: write it again with `leash fetch`",
            path.display()
        )
    })?;
    let Some(all) = v["packages"].as_object() else {
        return Err(format!(
            "{}: no `packages`: write it again with `leash fetch`",
            path.display()
        ));
    };
    let mut out = BTreeMap::new();
    for (name, e) in all {
        let field = |k: &str| e[k].as_str().map(String::from);
        let hex = |s: &Option<String>, n: &[usize]| {
            s.as_ref()
                .is_some_and(|s| n.contains(&s.len()) && s.chars().all(|c| c.is_ascii_hexdigit()))
        };
        let (source, at, commit, sha256) = (
            field("source"),
            field("at"),
            field("commit"),
            field("sha256"),
        );
        if source.is_none() || at.is_none() || !hex(&commit, &[40, 64]) || !hex(&sha256, &[64]) {
            return Err(format!(
                "{}: `{name}` is not written as `leash fetch` writes it: write it again with `leash fetch`",
                path.display()
            ));
        }
        out.insert(
            name.clone(),
            Locked {
                source: source.unwrap_or_default(),
                at: at.unwrap_or_default(),
                commit: commit.unwrap_or_default(),
                sha256: sha256.unwrap_or_default(),
            },
        );
    }
    Ok(out)
}

fn write_lock(
    root: &Path,
    lock: &BTreeMap<String, Locked>,
    documents: &crate::documents::Lock,
) -> Result<(), String> {
    let path = root.join(LOCK);
    if lock.is_empty() && documents.is_empty() {
        if path.exists() {
            std::fs::remove_file(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        }
        return Ok(());
    }
    let mut all = serde_json::Map::new();
    for (name, l) in lock {
        all.insert(
            name.clone(),
            json!({"source": l.source, "at": l.at, "commit": l.commit, "sha256": l.sha256}),
        );
    }
    let mut whole = json!({"version": 1, "packages": all});
    if !documents.is_empty() {
        whole["documents"] = crate::documents::lock_json(documents);
    }
    let text = serde_json::to_string_pretty(&whole).unwrap_or_default();
    crate::durable::rewrite(&path, (text + "\n").as_bytes())
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// Where a package from git was found, and what it is.
struct Found {
    dir: PathBuf,
    commit: String,
    sha256: String,
}

/// Each package of the program, its own and theirs, in the order they are
/// declared: one version of each, no ring, a package from git never naming a
/// folder. `git` finds a package from git.
fn walk(
    root: &Path,
    entry: &Path,
    git: &mut dyn FnMut(&PackageDecl, &str) -> Result<Found, String>,
) -> Result<Vec<Mount>, String> {
    let src = crate::read_source(entry).map_err(|e| format!("{}: {e}", entry.display()))?;
    let decls = declared(&src);
    let kept = root.join(CACHE).join(KEPT).is_file();
    let mut mounts: Vec<Mount> = vec![];
    let shown = entry.to_string_lossy().to_string();
    let base = entry
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| root.to_path_buf());
    for d in &decls {
        visit(d, root, &base, &shown, None, &[], kept, git, &mut mounts)?;
    }
    Ok(mounts)
}

#[allow(clippy::too_many_arguments)]
fn visit(
    d: &PackageDecl,
    root: &Path,
    base: &Path,
    shown: &str,
    parent: Option<(&str, bool)>,
    chain: &[String],
    kept: bool,
    git: &mut dyn FnMut(&PackageDecl, &str) -> Result<Found, String>,
    mounts: &mut Vec<Mount>,
) -> Result<(), String> {
    let at = format!("{shown}:{}", d.line);
    let by = match parent {
        None => "the program".to_string(),
        Some((p, _)) => format!("the package `{p}`"),
    };
    if chain.contains(&d.name) {
        let mut ring: Vec<String> = chain.to_vec();
        ring.push(d.name.clone());
        return Err(format!(
            "{at}: a ring of packages: {}: a package cannot need itself, through however many others",
            ring.join(" -> ")
        ));
    }
    let from_git = is_git(&d.source);
    if !from_git {
        if let Some((p, true)) = parent {
            return Err(format!(
                "{at}: the package `{p}` is fetched from git and reads `{}` from a folder (\"{}\"): a package from git names the packages it needs by their git address and `at`, so that what is fetched is all there is",
                d.name, d.source
            ));
        }
        if d.at.is_some() {
            return Err(format!(
                "{at}: `package {} from \"{}\" at ...`: `at` is for a package from git; a folder is read as it is",
                d.name, d.source
            ));
        }
    } else if d.at.as_deref().is_none_or(str::is_empty) {
        return Err(format!(
            "{at}: `package {} from \"{}\"` needs `at \"v1.0.0\"`: the tag, branch or full commit to fetch, so that every machine reads the same code",
            d.name, d.source
        ));
    }
    let (dir, commit, sha256) = if from_git {
        let f = git(d, &at)?;
        (f.dir, Some(f.commit), Some(f.sha256))
    } else {
        let dir = if kept {
            root.join(CACHE).join(format!("{}-path", d.name))
        } else {
            base.join(&d.source)
        };
        if !dir.join("main.leash").is_file() {
            return Err(format!(
                "{at}: the package `{}` is read from \"{}\", and {} holds no main.leash: a package is a program's folder",
                d.name,
                d.source,
                dir.display()
            ));
        }
        (dir, None, None)
    };
    let dir = dir
        .real()
        .map_err(|e| format!("{at}: {}: {e}", dir.display()))?;
    if root.real().is_ok_and(|r| r == dir) {
        return Err(format!(
            "{at}: the package `{}` is this program's own folder: a program is not its own package",
            d.name
        ));
    }
    let what = |source: &str, at: &Option<String>, commit: &Option<String>| match (at, commit) {
        (Some(a), Some(c)) => format!("\"{source}\" at \"{a}\" ({})", &c[..12.min(c.len())]),
        _ => format!("the folder \"{source}\""),
    };
    if let Some(m) = mounts.iter().find(|m| m.name == d.name) {
        let same = match (&m.commit, &commit) {
            (Some(a), Some(b)) => a == b && m.source == d.source,
            (None, None) => m.dir == dir,
            _ => false,
        };
        if same {
            return Ok(());
        }
        return Err(format!(
            "{at}: two versions of the package `{}`: {} wants {}, and {by} wants {}. A program reads one version of each package: make them agree, then `leash fetch`",
            d.name,
            m.by,
            what(&m.source, &m.at, &m.commit),
            what(&d.source, &d.at, &commit),
        ));
    }
    let main = dir.join("main.leash");
    let src = crate::read_source(&main).map_err(|e| format!("{}: {e}", main.display()))?;
    let deps = declared(&src);
    mounts.push(Mount {
        name: d.name.clone(),
        source: d.source.clone(),
        at: d.at.clone(),
        commit,
        sha256,
        dir: dir.clone(),
        deps: deps.iter().map(|x| x.name.clone()).collect(),
        by,
    });
    let mut inner = chain.to_vec();
    inner.push(d.name.clone());
    let shown = main.to_string_lossy().to_string();
    let git_here = from_git || parent.is_some_and(|(_, g)| g);
    for dep in &deps {
        visit(
            dep,
            root,
            &dir,
            &shown,
            Some((&d.name, git_here)),
            &inner,
            kept,
            git,
            mounts,
        )?;
    }
    Ok(())
}

/// The packages of the program whose entry is `entry`, as the lock and the
/// fetched copies say: nothing is fetched. A package not fetched, or whose
/// files changed since, is refused with what to do.
pub fn resolve(root: &Path, entry: &Path) -> Result<Vec<Mount>, String> {
    let src = crate::read_source(entry).unwrap_or_default();
    if declared(&src).is_empty() {
        return Ok(vec![]);
    }
    let lock = read_lock(root)?;
    let mut locate = |d: &PackageDecl, at: &str| -> Result<Found, String> {
        let want = d.at.clone().unwrap_or_default();
        let Some(l) = lock.get(&d.name) else {
            return Err(format!(
                "{at}: the package `{}` is not fetched: `leash fetch` fetches it, and writes {LOCK}",
                d.name
            ));
        };
        if l.source != d.source || l.at != want {
            return Err(format!(
                "{at}: the package `{}` is declared from \"{}\" at \"{want}\", and {LOCK} holds \"{}\" at \"{}\": run `leash fetch`",
                d.name, d.source, l.source, l.at
            ));
        }
        let dir = root.join(CACHE).join(format!("{}-{}", d.name, l.commit));
        if !dir.join("main.leash").is_file() {
            return Err(format!(
                "{at}: the package `{}` ({}) is in {LOCK} and not in {CACHE}: run `leash fetch`",
                d.name,
                &l.commit[..12]
            ));
        }
        let now = content_hash(&dir).map_err(|e| format!("{at}: {e}"))?;
        if now != l.sha256 {
            return Err(format!(
                "{at}: the files of the package `{}` in {} are not the ones fetched (sha256 {}, locked {}): a fetched package is not edited in place. `leash fetch` fetches it again; to work on it, declare it from a folder",
                d.name,
                dir.display(),
                &now[..12],
                &l.sha256[..12]
            ));
        }
        Ok(Found {
            dir,
            commit: l.commit.clone(),
            sha256: l.sha256.clone(),
        })
    };
    walk(root, entry, &mut locate)
}

/// What `leash fetch` did, a line for each package.
pub struct Fetched {
    pub lines: Vec<String>,
}

fn git_cmd(dir: Option<&Path>, args: &[&str]) -> Result<String, String> {
    let mut c = Command::new("git");
    // The files as they were committed, on every system: their hash is locked.
    c.args(["-c", "core.autocrlf=false", "-c", "core.eol=lf"]);
    if let Some(d) = dir {
        c.arg("-C").arg(d);
    }
    let out = c
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| {
            format!("git could not be started: {e}: `leash fetch` needs the `git` command")
        })?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if err.is_empty() {
            format!("git {} failed", args.first().copied().unwrap_or(""))
        } else {
            err
        });
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn stamp() -> String {
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{}-{n}", std::process::id())
}

/// Where the packages fetched on this machine are kept, by commit, for every
/// program on it: `LEASH_PACKAGES`, or `~/.cache/leash/packages`.
pub fn shared_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("LEASH_PACKAGES").filter(|v| !v.is_empty()) {
        return PathBuf::from(d);
    }
    crate::server_build::dir()
        .parent()
        .map(|p| p.join("packages"))
        .unwrap_or_else(|| std::env::temp_dir().join("leash-packages"))
}

/// The files of a package, copied: the same files `content_hash` reads.
fn copy_files(from: &Path, to: &Path) -> Result<(), String> {
    for (rel, p) in files(from)? {
        let dest = to.join(&rel);
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::copy(&p, &dest).map_err(|e| format!("{}: {e}", dest.display()))?;
    }
    Ok(())
}

fn is_full_commit(at: &str) -> bool {
    (at.len() == 40 || at.len() == 64) && at.chars().all(|c| c.is_ascii_hexdigit())
}

/// The refs a server has, as `git ls-remote` says them: name, commit. An
/// annotated tag is given by the commit it points to.
fn remote_refs(source: &str, patterns: &[&str]) -> Result<Vec<(String, String)>, String> {
    let mut args = vec!["ls-remote", "--", source];
    args.extend_from_slice(patterns);
    let out = git_cmd(None, &args)?;
    let mut refs: Vec<(String, String)> = vec![];
    for line in out.lines() {
        let Some((sha, name)) = line.split_once('\t') else {
            continue;
        };
        match name.strip_suffix("^{}") {
            Some(base) => {
                refs.retain(|(n, _)| n != base);
                refs.push((base.to_string(), sha.to_string()));
            }
            None if !refs.iter().any(|(n, _)| n == name) => {
                refs.push((name.to_string(), sha.to_string()))
            }
            None => {}
        }
    }
    Ok(refs)
}

/// The tag or branch `at` names on the server, and its commit.
fn tip(source: &str, at: &str) -> Result<Option<(String, String)>, String> {
    let tag = format!("refs/tags/{at}");
    let head = format!("refs/heads/{at}");
    let peeled = format!("{tag}^{{}}");
    let refs = remote_refs(source, &[&tag, &peeled, &head])?;
    Ok(refs
        .iter()
        .find(|(n, _)| *n == tag)
        .or_else(|| refs.iter().find(|(n, _)| *n == head))
        .cloned())
}

/// A version as a tag writes it: `v1.2.3` or `1.2.3`. A pre-release
/// (`1.3.0-rc1`) is no version a range takes.
fn version_of(tag: &str) -> Option<[u64; 3]> {
    let t = tag.strip_prefix('v').unwrap_or(tag);
    let parts: Vec<&str> = t.split('.').collect();
    if parts.len() != 3 {
        return None;
    }
    let mut v = [0u64; 3];
    for (i, p) in parts.iter().enumerate() {
        if p.is_empty() || !p.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        v[i] = p.parse().ok()?;
    }
    Some(v)
}

/// What a range asks of a version: each bound must hold.
pub type Range = Vec<(&'static str, [u64; 3])>;

/// `at "^1.2"`, `"~1.4.0"`, `">=1.2.0, <2.0.0"`: a range of versions, read
/// as Cargo reads one. `None`: `at` is a tag, a branch or a commit.
pub fn range_of(at: &str) -> Option<Result<Range, String>> {
    let at = at.trim();
    if !at.starts_with(['^', '~', '>', '<', '=']) {
        return None;
    }
    let read = |s: &str| -> Result<(Vec<u64>, usize), String> {
        let s = s.trim().trim_start_matches('v');
        let parts: Vec<&str> = s.split('.').collect();
        if parts.is_empty() || parts.len() > 3 {
            return Err(format!("`{s}` is not a version (`1`, `1.2` or `1.2.3`)"));
        }
        let mut v = vec![];
        for p in &parts {
            v.push(
                p.parse::<u64>()
                    .map_err(|_| format!("`{s}` is not a version (`1`, `1.2` or `1.2.3`)"))?,
            );
        }
        let n = v.len();
        v.resize(3, 0);
        Ok((v, n))
    };
    let full = |v: &[u64]| [v[0], v[1], v[2]];
    let mut out: Range = vec![];
    for part in at.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let (op, rest) = ["^", "~", ">=", "<=", ">", "<", "="]
            .iter()
            .find_map(|op| part.strip_prefix(op).map(|r| (*op, r)))
            .unwrap_or(("", part));
        if op.is_empty() {
            return Some(Err(format!(
                "`{part}` says no bound: write `^1.2`, `~1.2.0`, `>=1.2.0` or `<2.0.0`"
            )));
        }
        let (v, n) = match read(rest) {
            Ok(x) => x,
            Err(e) => return Some(Err(e)),
        };
        match op {
            // The versions that do not break what `^v` names: the first
            // number that is not zero stays.
            "^" => {
                let upper = if v[0] > 0 || n == 1 {
                    [v[0] + 1, 0, 0]
                } else if v[1] > 0 || n == 2 {
                    [0, v[1] + 1, 0]
                } else {
                    [0, 0, v[2] + 1]
                };
                out.push((">=", full(&v)));
                out.push(("<", upper));
            }
            // `~1.2.3` and `~1.2`: that minor version; `~1`: that major.
            "~" => {
                let upper = if n == 1 {
                    [v[0] + 1, 0, 0]
                } else {
                    [v[0], v[1] + 1, 0]
                };
                out.push((">=", full(&v)));
                out.push(("<", upper));
            }
            op => out.push((op, full(&v))),
        }
    }
    if out.is_empty() {
        return Some(Err("it names no version".into()));
    }
    Some(Ok(out))
}

/// Whether a version is in a range.
pub fn in_range(v: [u64; 3], r: &Range) -> bool {
    r.iter().all(|(op, b)| match *op {
        ">=" => v >= *b,
        "<=" => v <= *b,
        ">" => v > *b,
        "<" => v < *b,
        _ => v == *b,
    })
}

/// The highest tag of the server a range takes, and its commit.
fn highest(source: &str, r: &Range) -> Result<Option<(String, String)>, String> {
    let refs = remote_refs(source, &["refs/tags/*"])?;
    Ok(refs
        .into_iter()
        .filter_map(|(name, sha)| {
            let tag = name.strip_prefix("refs/tags/")?.to_string();
            let v = version_of(&tag)?;
            in_range(v, r).then_some((v, tag, sha))
        })
        .max_by_key(|(v, _, _)| *v)
        .map(|(_, tag, sha)| (tag, sha)))
}

/// The commit `at` names in a clone: a tag, a branch, or a full commit.
fn commit_of(repo: &Path, at: &str, source: &str) -> Result<String, String> {
    let full = (at.len() == 40 || at.len() == 64) && at.chars().all(|c| c.is_ascii_hexdigit());
    let tries: Vec<String> = if full {
        vec![format!("{at}^{{commit}}")]
    } else {
        vec![
            format!("refs/tags/{at}^{{commit}}"),
            format!("refs/remotes/origin/{at}^{{commit}}"),
        ]
    };
    for t in &tries {
        if let Ok(c) = git_cmd(Some(repo), &["rev-parse", "--verify", "--quiet", t]) {
            if !c.is_empty() {
                return Ok(c);
            }
        }
    }
    Err(format!(
        "\"{source}\" has no tag, branch or commit `{at}` (a commit is written in full)"
    ))
}

/// Fetches every package from git the program needs, and writes the lock.
/// A package whose lock line still says what the program declares is kept
/// at its commit (`update`: every tag and branch is looked up again).
/// Then the documents it names by an address (`documents.rs`), with `keys`
/// for the hosts that want one.
pub fn fetch(
    root: &Path,
    entry: &Path,
    update: bool,
    keys: &std::collections::HashMap<String, String>,
) -> Result<Fetched, String> {
    let prior = read_lock(root)?;
    let cache = root.join(CACHE);
    let mut lines: Vec<String> = vec![];
    let mut locked: BTreeMap<String, Locked> = BTreeMap::new();
    let mut get = |d: &PackageDecl, at_line: &str| -> Result<Found, String> {
        let at = d.at.clone().unwrap_or_default();
        let range = match range_of(&at) {
            Some(r) => Some(r.map_err(|e| format!("{at_line}: `at \"{at}\"`: {e}"))?),
            None => None,
        };
        if range.is_none()
            && (at.starts_with('-') || at.chars().any(|c| c.is_whitespace() || c.is_control()))
        {
            return Err(format!(
                "{at_line}: `at \"{at}\"` is not a tag, a branch, a commit or a range of versions"
            ));
        }
        if d.source.starts_with('-') {
            return Err(format!("{at_line}: \"{}\" is not an address", d.source));
        }
        let pinned = prior
            .get(&d.name)
            .filter(|l| !update && l.source == d.source && l.at == at)
            .cloned();
        if let Some(l) = &pinned {
            let dir = cache.join(format!("{}-{}", d.name, l.commit));
            if dir.join("main.leash").is_file()
                && content_hash(&dir).ok().as_deref() == Some(&l.sha256)
            {
                lines.push(format!(
                    "{:<16} {} at {}  {}  (fetched before)",
                    d.name,
                    d.source,
                    at,
                    &l.commit[..12]
                ));
                locked.insert(d.name.clone(), l.clone());
                return Ok(Found {
                    dir,
                    commit: l.commit.clone(),
                    sha256: l.sha256.clone(),
                });
            }
        }
        crate::private::create_dir_all(&cache).map_err(|e| format!("{}: {e}", cache.display()))?;
        let clone = cache.join(format!(".clone-{}-{}", d.name, stamp()));
        let stage = cache.join(format!(".stage-{}-{}", d.name, stamp()));
        let mut how = "fetched";
        let mut picked: Option<String> = None;
        let result = (|| -> Result<Found, String> {
            // Relative to the program's folder, as everything it names is.
            let source_path = if is_git(&d.source)
                && !d.source.contains("://")
                && !d.source.starts_with("git@")
            {
                root.join(&d.source).to_string_lossy().to_string()
            } else {
                d.source.clone()
            };
            let unreachable = |e: String| {
                format!(
                    "{at_line}: the package `{}` could not be fetched from \"{}\": {e}",
                    d.name, d.source
                )
            };
            // What to fetch: the commit the lock holds; else the highest
            // tag a range takes; else the tag or branch `at` names, asked
            // of the server without fetching anything.
            let (commit, by_ref): (Option<String>, Option<String>) = match (&pinned, &range) {
                (Some(l), _) => (Some(l.commit.clone()), None),
                (None, Some(r)) => {
                    let (tag, commit) = highest(&source_path, r)
                        .map_err(unreachable)?
                        .ok_or_else(|| {
                            format!(
                                "{at_line}: \"{}\" has no tag in the range `{at}` (a tag is a version: `v1.2.0` or `1.2.0`)",
                                d.source
                            )
                        })?;
                    picked = Some(tag.clone());
                    (Some(commit), Some(format!("refs/tags/{tag}")))
                }
                (None, None) if is_full_commit(&at) => (Some(at.to_lowercase()), None),
                (None, None) => {
                    let (r, c) = tip(&source_path, &at).map_err(unreachable)?.ok_or_else(|| {
                        format!(
                            "{at_line}: the package `{}`: \"{}\" has no tag, branch or commit `{at}` (a commit is written in full)",
                            d.name, d.source
                        )
                    })?;
                    (Some(c), Some(r))
                }
            };
            // Fetched before for another program of this machine: the same
            // commit's files, held to the lock where there is one.
            if let Some(c) = &commit {
                let shared = shared_dir().join(c);
                if shared.join("main.leash").is_file() {
                    if let Ok(sha) = content_hash(&shared) {
                        if pinned.as_ref().is_none_or(|l| l.sha256 == sha) {
                            copy_files(&shared, &stage)?;
                            if content_hash(&stage).ok().as_deref() == Some(sha.as_str()) {
                                how = "from the machine's cache";
                                let dir = cache.join(format!("{}-{c}", d.name));
                                if dir.exists() {
                                    crate::durable::remove_dir_all(&dir)
                                        .map_err(|e| format!("{}: {e}", dir.display()))?;
                                }
                                crate::durable::rename(&stage, &dir)
                                    .map_err(|e| format!("{}: {e}", dir.display()))?;
                                return Ok(Found {
                                    dir,
                                    commit: c.clone(),
                                    sha256: sha,
                                });
                            }
                            let _ = crate::durable::remove_dir_all(&stage);
                        }
                    }
                }
            }
            // The one commit, without its history; a server that will not
            // give a commit by its hash is cloned whole.
            let shallow = (|| -> Result<String, String> {
                let want = by_ref
                    .clone()
                    .or(commit.clone())
                    .ok_or("nothing to fetch")?;
                git_cmd(None, &["init", "--quiet", &clone.to_string_lossy()])?;
                git_cmd(
                    Some(&clone),
                    &[
                        "fetch",
                        "--quiet",
                        "--depth",
                        "1",
                        "--",
                        &source_path,
                        &want,
                    ],
                )?;
                git_cmd(
                    Some(&clone),
                    &["rev-parse", "--verify", "FETCH_HEAD^{commit}"],
                )
            })();
            let commit = match shallow {
                Ok(c) if commit.as_deref().is_none_or(|w| w == c) => c,
                _ => {
                    let _ = crate::durable::remove_dir_all(&clone);
                    git_cmd(
                        None,
                        &[
                            "clone",
                            "--quiet",
                            "--no-checkout",
                            "--",
                            &source_path,
                            &clone.to_string_lossy(),
                        ],
                    )
                    .map_err(unreachable)?;
                    how = "fetched whole";
                    let want = commit.clone().unwrap_or_else(|| at.clone());
                    commit_of(&clone, &want, &d.source)
                        .map_err(|e| format!("{at_line}: the package `{}`: {e}", d.name))?
                }
            };
            crate::private::create_dir_all(&stage)
                .map_err(|e| format!("{}: {e}", stage.display()))?;
            let tree = stage.to_string_lossy().to_string();
            git_cmd(
                Some(&clone),
                &[
                    "--work-tree",
                    &tree,
                    "checkout",
                    "--quiet",
                    "-f",
                    &commit,
                    "--",
                    ".",
                ],
            )
            .map_err(|e| {
                format!(
                    "{at_line}: the package `{}` at {}: {e}",
                    d.name,
                    &commit[..12]
                )
            })?;
            if !stage.join("main.leash").is_file() {
                return Err(format!(
                    "{at_line}: \"{}\" at \"{at}\" holds no main.leash at its top: a package is a program's folder",
                    d.source
                ));
            }
            let sha256 = content_hash(&stage)
                .map_err(|e| format!("{at_line}: the package `{}`: {e}", d.name))?;
            if let Some(l) = pinned.as_ref().filter(|l| l.sha256 != sha256) {
                return Err(format!(
                    "{at_line}: the package `{}` at {} is not what {LOCK} says it was (sha256 {}, locked {}): run `leash fetch --update yes` to lock it again, after reading what changed",
                    d.name,
                    &commit[..12],
                    &sha256[..12],
                    &l.sha256[..12]
                ));
            }
            // Kept for the other programs of this machine; one that cannot
            // be kept costs only a fetch later.
            let shared = shared_dir().join(&commit);
            if !shared.exists() {
                let part = shared_dir().join(format!(".part-{}", stamp()));
                if copy_files(&stage, &part).is_ok()
                    && crate::durable::rename(&part, &shared).is_ok()
                {
                } else {
                    let _ = crate::durable::remove_dir_all(&part);
                }
            }
            let dir = cache.join(format!("{}-{commit}", d.name));
            if dir.exists() {
                crate::durable::remove_dir_all(&dir)
                    .map_err(|e| format!("{}: {e}", dir.display()))?;
            }
            crate::durable::rename(&stage, &dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            Ok(Found {
                dir,
                commit,
                sha256,
            })
        })();
        let _ = crate::durable::remove_dir_all(&clone);
        let _ = crate::durable::remove_dir_all(&stage);
        let f = result?;
        lines.push(format!(
            "{:<16} {} at {}{}  {}  {how}",
            d.name,
            d.source,
            at,
            picked.map(|t| format!(" ({t})")).unwrap_or_default(),
            &f.commit[..12]
        ));
        locked.insert(
            d.name.clone(),
            Locked {
                source: d.source.clone(),
                at: at.clone(),
                commit: f.commit.clone(),
                sha256: f.sha256.clone(),
            },
        );
        Ok(f)
    };
    let mounts = walk(root, entry, &mut get)?;
    for m in mounts.iter().filter(|m| m.commit.is_none()) {
        lines.push(format!(
            "{:<16} {}  (a folder, read as it is: not locked)",
            m.name, m.source
        ));
    }
    // The files of the program, and those of its packages. A file that is a
    // program of its own shares its folder, and the lock, with others: what
    // they hold stays.
    let alone = entry.file_name().is_some_and(|n| n != "main.leash");
    let mut files = vec![entry.to_path_buf()];
    match alone {
        true => {
            crate::documents::imported_files(entry, &mut files);
            for (name, l) in &prior {
                locked.entry(name.clone()).or_insert_with(|| l.clone());
            }
        }
        false => crate::leash_files(root, &mut files),
    }
    let own = files.len();
    for m in &mounts {
        files.push(m.dir.join("main.leash"));
        crate::leash_files(&m.dir, &mut files);
    }
    let documents = crate::documents::fetch(root, &files, own, alone, update, keys, &mut lines)?;
    write_lock(root, &locked, &documents)?;
    if mounts.is_empty() && documents.is_empty() {
        lines.push(
            "no package in this program, and nothing it names is at an address: nothing to fetch"
                .to_string(),
        );
    }
    Ok(Fetched { lines })
}

/// The words that begin what a package keeps for itself: its agents,
/// models, tools, policy, tests and the rest the program does not read.
pub const OWN: [&str; 24] = [
    "tls",
    "program",
    "trial",
    "webhook",
    "agent",
    "let",
    "tools",
    "api",
    "handlers",
    "policy",
    "team",
    "test",
    "eval",
    "use",
    "sandbox",
    "zone",
    "shift",
    "tenant",
    "quota",
    "moderation",
    "injection_scan",
    "web_search",
    "lessons",
    "around",
];

/// The declarations at the top of a file, by their lines: from the line of
/// the word that begins each to the line before the next, with that word
/// (`public task` is `task`).
pub fn spans(src: &str) -> Vec<(usize, usize, String)> {
    const BEGINS: [&str; 58] = [
        "tls",
        "program",
        "trial",
        "webhook",
        "workflow",
        "task",
        "agent",
        "type",
        "enum",
        "fn",
        "trait",
        "impl",
        "rule",
        "rules",
        "rubric",
        "failures",
        "oauth",
        "basic",
        "digest",
        "aws",
        "oci",
        "tools",
        "api",
        "signal",
        "handlers",
        "policy",
        "team",
        "test",
        "eval",
        "use",
        "import",
        "let",
        "main",
        "skill",
        "package",
        "memory",
        "knowledge",
        "session",
        "queue",
        "lock",
        "notes",
        "sandbox",
        "zone",
        "shift",
        "tenant",
        "quota",
        "moderation",
        "injection_scan",
        "web_search",
        "lessons",
        "around",
        "public",
        "private",
        "///",
        "egress",
        "mask",
        "deny",
        "allow",
    ];
    let Ok(toks) = lex(src) else {
        return vec![];
    };
    let mut starts: Vec<(usize, String)> = vec![];
    let mut depth = 0i32;
    for i in 0..toks.len() {
        let first_on_line = i == 0 || toks[i - 1].line < toks[i].line;
        if depth == 0 && first_on_line {
            if let Tok::Ident(w) = &toks[i].tok {
                if BEGINS.contains(&w.as_str()) {
                    let kind = if matches!(w.as_str(), "public" | "private") {
                        match toks.get(i + 1).map(|t| &t.tok) {
                            Some(Tok::Ident(n)) => n.clone(),
                            _ => w.clone(),
                        }
                    } else {
                        w.clone()
                    };
                    starts.push((toks[i].line, kind));
                }
            }
        }
        match &toks[i].tok {
            Tok::Sym("{") => depth += 1,
            Tok::Sym("}") => depth -= 1,
            _ => {}
        }
    }
    let mut out = vec![];
    for (k, (line, kind)) in starts.iter().enumerate() {
        let end = starts.get(k + 1).map(|(l, _)| l - 1).unwrap_or(usize::MAX);
        out.push((*line, end.max(*line), kind.clone()));
    }
    out
}
