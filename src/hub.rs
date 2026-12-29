//! Models fetched from the Hugging Face hub, once, into a cache on this
//! machine: `huggingface::download("Qwen/Qwen2.5-0.5B-Instruct-GGUF",
//! "q4_k_m")`, or an agent whose model is `huggingface(...)`.

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The hub itself: the only address whose word on a file's checksum is
/// taken without a lock.
const HUB: &str = "https://huggingface.co";

/// Where models are kept: `LEASH_MODELS`, or `~/.cache/leash/models`.
pub fn cache() -> PathBuf {
    if let Some(d) = std::env::var_os("LEASH_MODELS") {
        return PathBuf::from(d);
    }
    // Without a home, the system's temporary folder: never a folder named
    // after wherever the program happens to be started.
    let home = crate::started::home()
        .filter(|h| h.is_absolute())
        .unwrap_or_else(|| std::env::temp_dir().join("leash"));
    home.join(".cache").join("leash").join("models")
}

/// Whether a name that came from elsewhere stays in the folder it is put in,
/// on every system: Windows parts a path at `\` too, and `C:x` is of a drive.
fn is_a_path(said: &str) -> bool {
    !said.contains(['\\', ':']) && !said.split('/').any(|p| matches!(p, "" | "." | ".."))
}

/// A file `leash clean` removes, or would.
pub struct Cleaned {
    pub path: PathBuf,
    pub bytes: u64,
}

/// Removes the downloaded models (and half-done downloads), all of them or
/// all but the files `keep` names (repository, file pattern). Empty folders
/// left behind go too. `dry`: only says what would go.
pub fn clean(root: &Path, keep: &[(String, String)], dry: bool) -> Result<Vec<Cleaned>, String> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        for e in rd.flatten() {
            let p = e.path();
            match e.file_type() {
                Ok(t) if t.is_dir() => walk(&p, out),
                Ok(_) => out.push(p),
                Err(_) => {}
            }
        }
    }
    let mut files = vec![];
    walk(root, &mut files);
    files.sort();
    let mut gone = vec![];
    for f in files {
        let Ok(rel) = f.strip_prefix(root) else {
            continue;
        };
        let rel = rel.to_string_lossy().replace('\\', "/");
        let name = f
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let half_done = name.contains(".part-");
        let kept = !half_done
            && keep.iter().any(|(repo, pattern)| {
                rel.strip_prefix(&format!("{repo}/"))
                    .is_some_and(|file| matches(pattern, file) || matches(pattern, &name))
            });
        if kept {
            continue;
        }
        let bytes = std::fs::symlink_metadata(&f).map(|m| m.len()).unwrap_or(0);
        if !dry {
            std::fs::remove_file(&f).map_err(|e| format!("{}: {e}", f.display()))?;
        }
        gone.push(Cleaned { path: f, bytes });
    }
    if !dry {
        // Folders left empty, deepest first; the cache folder itself stays.
        let mut dirs = vec![];
        fn dirs_of(d: &Path, out: &mut Vec<PathBuf>) {
            let Ok(rd) = std::fs::read_dir(d) else { return };
            for e in rd.flatten() {
                if e.file_type().is_ok_and(|t| t.is_dir()) {
                    dirs_of(&e.path(), out);
                    out.push(e.path());
                }
            }
        }
        dirs_of(root, &mut dirs);
        for d in dirs {
            let _ = std::fs::remove_dir(&d);
        }
    }
    Ok(gone)
}

/// The hub's address: `LEASH_HUB_URL`, for a mirror, or the hub itself.
pub fn base() -> String {
    std::env::var("LEASH_HUB_URL")
        .unwrap_or_else(|_| "https://huggingface.co".into())
        .trim_end_matches('/')
        .to_string()
}

/// `*` for any run of characters; without one, the pattern is a part of
/// the name. Capitals do not count.
pub fn matches(pattern: &str, name: &str) -> bool {
    let (p, n) = (pattern.to_lowercase(), name.to_lowercase());
    if !p.contains('*') {
        return n.contains(&p);
    }
    let parts: Vec<&str> = p.split('*').collect();
    let mut rest = n.as_str();
    for (i, part) in parts.iter().enumerate() {
        if i == 0 {
            match rest.strip_prefix(part) {
                Some(r) => rest = r,
                None => return false,
            }
        } else if i == parts.len() - 1 {
            return part.is_empty() || rest.ends_with(part);
        } else {
            match rest.find(part) {
                Some(at) => rest = &rest[at + part.len()..],
                None => return false,
            }
        }
    }
    rest.is_empty()
}

fn agent(url: &str) -> ureq::Agent {
    // A mirror on this machine is reached directly, not through a proxy.
    crate::net::on_its_way(ureq::AgentBuilder::new(), url)
        .timeout_connect(Duration::from_secs(30))
        .timeout_read(Duration::from_secs(120))
        .build()
}

fn get(url: &str) -> Result<ureq::Response, String> {
    // What the hub says of a file's checksum is what the file is held to:
    // over plain http to another machine, anyone on the way could change
    // both.
    if url.starts_with("http://") && !crate::net::is_local(url) && !crate::net::plain_http_allowed()
    {
        return Err(format!(
            "{}: the hub's address is not https, and what it says of a file's checksum could be changed on the way. Use an https:// address (`LEASH_HUB_URL`); on a private network, `LEASH_PLAIN_HTTP=allow` says it is meant",
            crate::net::hide(url)
        ));
    }
    let mut req = agent(url).get(url);
    // The token goes to the hub over https only, never to a plain address.
    if let Ok(token) = std::env::var("HF_TOKEN") {
        if !token.is_empty() && url.starts_with("https://") {
            req = req.set("authorization", &format!("Bearer {token}"));
        }
    }
    req.call().map_err(|e| match e {
        ureq::Error::Status(code, _) => {
            format!("the hub answered {code} for {}", crate::net::hide(url))
        }
        other => format!("the hub could not be reached: {other}"),
    })
}

/// A file of the hub, as the hub names it at one revision: what a download
/// is held to.
#[derive(Debug, Clone, PartialEq)]
pub struct Pick {
    pub file: String,
    /// The commit of the repository the listing was read at: the file is
    /// fetched at this one, not at whatever `main` is by then.
    pub revision: Option<String>,
    /// The checksum the hub keeps of the file (every large file is stored
    /// by it), and its size.
    pub sha256: Option<String>,
    pub size: Option<u64>,
}

/// The file of a repository that a pattern names: one, or a refusal that
/// lists what there is.
pub fn pick(repo: &str, pattern: &str) -> Result<String, String> {
    resolve(repo, pattern).map(|p| p.file)
}

fn is_sha256(s: &str) -> bool {
    s.len() == 64 && s.chars().all(|c| c.is_ascii_hexdigit())
}

fn is_revision(s: &str) -> bool {
    s.len() == 40 && s.chars().all(|c| c.is_ascii_hexdigit())
}

/// The file of a repository that a pattern names, with the revision it was
/// listed at and the checksum the hub holds for it.
pub fn resolve(repo: &str, pattern: &str) -> Result<Pick, String> {
    let ok = |s: &str, extra: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c) || extra.contains(c))
    };
    if !ok(repo, "/") || repo.matches('/').count() != 1 || repo.contains("..") {
        return Err(format!(
            "`{repo}` is not a repository of the hub: write `owner/name`"
        ));
    }
    if !ok(pattern, "*") {
        return Err(format!("`{pattern}` is not a file name or a part of one"));
    }
    // `blobs`: the size and checksum of each file, with the listing.
    let r = get(&format!("{}/api/models/{repo}?blobs=true", base()))?;
    let v: Value = r
        .into_json()
        .map_err(|e| format!("the hub's answer: {e}"))?;
    let revision = v["sha"]
        .as_str()
        .filter(|s| is_revision(s))
        .map(String::from);
    let all: Vec<String> = v["siblings"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| s["rfilename"].as_str().map(String::from))
        .collect();
    let found = narrow(
        pattern,
        all.iter().filter(|f| matches(pattern, f)).collect(),
    );
    match found.as_slice() {
        [one] => {
            let sibling = v["siblings"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|s| s["rfilename"].as_str() == Some(one.as_str()));
            let lfs = sibling.map(|s| &s["lfs"]);
            let sha256 = lfs
                .and_then(|l| l["sha256"].as_str().or(l["oid"].as_str()))
                .map(|h| h.trim_start_matches("sha256:").to_ascii_lowercase())
                .filter(|h| is_sha256(h));
            let size = lfs
                .and_then(|l| l["size"].as_u64())
                .or_else(|| sibling.and_then(|s| s["size"].as_u64()));
            Ok(Pick {
                file: (*one).clone(),
                revision,
                sha256,
                size,
            })
        }
        [] => Err(format!(
            "no file of `{repo}` matches `{pattern}`. It has: {}",
            all.iter().take(30).cloned().collect::<Vec<_>>().join(", ")
        )),
        many => Err(format!(
            "`{pattern}` matches {} files of `{repo}`: {}. Name one",
            many.len(),
            many.iter()
                .take(12)
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

/// The model on this machine, downloaded the first time it is asked for.
/// Answers its path.
/// A file already in the cache that the pattern names, without asking the
/// hub: a model fetched once is used offline after that.
/// Of the files a pattern matches, the one it means, where it matches
/// several: a model file (`.gguf`) before any other; then, unless the
/// pattern asks for one, not a vision projector (`mmproj-…`, fetched apart
/// beside the model it serves) nor a draft model (`mtp-…`); then the file the pattern names exactly,
/// `.gguf` written or not. `Q8_0` in a repository that holds
/// `Qwen3.5-0.8B-Q8_0.gguf` and `mmproj-Qwen3.5-0.8B-Q8_0.gguf` is the first.
fn narrow<'a>(pattern: &str, mut found: Vec<&'a String>) -> Vec<&'a String> {
    let base = |f: &str| f.rsplit('/').next().unwrap_or(f).to_lowercase();
    let keep = |found: &mut Vec<&'a String>, f: &dyn Fn(&str) -> bool| {
        if found.len() > 1 {
            let kept: Vec<&'a String> = found.iter().copied().filter(|n| f(n)).collect();
            if !kept.is_empty() {
                *found = kept;
            }
        }
    };
    let p = pattern.to_lowercase();
    keep(&mut found, &|n| n.ends_with(".gguf"));
    if !p.contains("mmproj") {
        keep(&mut found, &|n| !base(n).starts_with("mmproj"));
    }
    // Nor the small draft model some repositories keep beside the model
    // for speculative decoding (`mtp-…`, Gemma 4's), unless asked for.
    if !p.contains("mtp") {
        keep(&mut found, &|n| !base(n).starts_with("mtp-"));
    }
    keep(&mut found, &|n| {
        let b = base(n);
        b == p || b.strip_suffix(".gguf") == Some(p.as_str())
    });
    found
}

fn cached(repo: &str, pattern: &str) -> Option<String> {
    let dir = cache().join(repo);
    let mut found: Vec<PathBuf> = Vec::new();
    let mut stack = vec![dir.clone()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).ok()?.flatten() {
            let p = e.path();
            let Ok(t) = e.file_type() else { continue };
            if t.is_dir() {
                stack.push(p);
            } else if t.is_file() && !p.to_string_lossy().contains(".part") {
                let rel = p.strip_prefix(&dir).ok()?.to_string_lossy().to_string();
                if matches(pattern, &rel) && e.metadata().is_ok_and(|m| m.len() > 0) {
                    found.push(p);
                }
            }
        }
    }
    let names: Vec<String> = found
        .iter()
        .map(|p| {
            p.strip_prefix(&dir)
                .unwrap_or(p)
                .to_string_lossy()
                .to_string()
        })
        .collect();
    match narrow(pattern, names.iter().collect()).as_slice() {
        [one] => Some(dir.join(one).to_string_lossy().to_string()),
        _ => None,
    }
}

/// `models.lock`, beside a program: for each model of the hub it names, the
/// file the pattern meant, the commit of the repository it was read at and
/// the checksum of the file. Written by `leash models lock`, read at every
/// run, like `Cargo.lock` or `go.sum`: the model that runs is the model that
/// was looked at, whatever the repository says today.
pub const LOCK: &str = "models.lock";

#[derive(Debug, Clone, PartialEq)]
pub struct Locked {
    pub file: String,
    pub revision: String,
    pub sha256: String,
    pub size: u64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Lock(pub BTreeMap<String, Locked>);

fn lock_key(repo: &str, pattern: &str) -> String {
    format!("{repo}::{pattern}")
}

impl Lock {
    /// The lock beside a program, if it has one.
    pub fn read(root: &Path) -> Result<Option<Lock>, String> {
        let path = root.join(LOCK);
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        let bad = |why: String| {
            format!(
                "{}: {why}: write it again with `leash models lock`",
                path.display()
            )
        };
        let v: Value = serde_json::from_str(&text).map_err(|e| bad(format!("not JSON ({e})")))?;
        let Some(models) = v["models"].as_object() else {
            return Err(bad("no `models`".into()));
        };
        let mut lock = Lock::default();
        for (key, e) in models {
            let (Some(file), Some(revision), Some(sha256), Some(size)) = (
                e["file"].as_str(),
                e["revision"].as_str().filter(|r| is_revision(r)),
                e["sha256"].as_str().filter(|h| is_sha256(h)),
                e["size"].as_u64(),
            ) else {
                return Err(bad(format!(
                    "`{key}` lacks its file, revision, sha256 or size"
                )));
            };
            if !is_a_path(file) {
                return Err(bad(format!("`{key}`: `{file}` is not a file name")));
            }
            lock.0.insert(
                key.clone(),
                Locked {
                    file: file.to_string(),
                    revision: revision.to_string(),
                    sha256: sha256.to_ascii_lowercase(),
                    size,
                },
            );
        }
        Ok(Some(lock))
    }

    pub fn write(&self, root: &Path) -> Result<(), String> {
        let models: serde_json::Map<String, Value> = self
            .0
            .iter()
            .map(|(k, l)| {
                (
                    k.clone(),
                    json!({"file": l.file, "revision": l.revision, "sha256": l.sha256, "size": l.size}),
                )
            })
            .collect();
        let text = serde_json::to_string_pretty(&json!({ "models": models })).unwrap_or_default();
        let path = root.join(LOCK);
        crate::durable::rewrite(&path, format!("{text}\n").as_bytes())
            .map_err(|e| format!("{}: {e}", path.display()))
    }

    pub fn get(&self, repo: &str, pattern: &str) -> Option<&Locked> {
        self.0.get(&lock_key(repo, pattern))
    }
}

/// What the hub says of a model today, as an entry of the lock: read from
/// the listing, nothing downloaded. A file the hub keeps no checksum of
/// cannot be locked: the lock would hold nothing to hold it to.
pub fn lock_entry(repo: &str, pattern: &str) -> Result<(String, Locked), String> {
    let p = resolve(repo, pattern)?;
    let (Some(revision), Some(sha256), Some(size)) = (p.revision, p.sha256, p.size) else {
        return Err(format!(
            "the hub keeps no checksum of `{}` in `{repo}` (only files it stores as large files have one): it cannot be locked",
            p.file
        ));
    };
    Ok((
        lock_key(repo, pattern),
        Locked {
            file: p.file,
            revision,
            sha256,
            size,
        },
    ))
}

/// Where the engine notes that a file of the cache was checked against its
/// checksum, so that it is not read through again at every run.
fn note_of(path: &Path) -> PathBuf {
    let rel = path.strip_prefix(cache()).unwrap_or(path);
    let mut note = cache().join(".checked").join(rel).into_os_string();
    note.push(".sha256");
    PathBuf::from(note)
}

fn sha256_of(path: &Path) -> std::io::Result<String> {
    use std::io::Read;
    let mut f = std::fs::File::open(path)?;
    let mut hash = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    Ok(hex(&hash.finalize()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// What a file looked like when it was checked: its size and the time it was
/// last written. A note of a check is good for the file it was made for, as
/// long as it is not written again.
fn stamp(path: &Path) -> String {
    let m = std::fs::metadata(path).ok();
    let nanos = m
        .as_ref()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{} {nanos}", m.map(|m| m.len()).unwrap_or(0))
}

fn note(path: &Path, sha256: &str) {
    let note = note_of(path);
    if let Some(dir) = note.parent() {
        let _ = crate::private::create_dir_all(dir);
    }
    let _ = crate::private::write(&note, format!("{sha256} {}\n", stamp(path)));
}

/// Whether the file in the cache is the one with this checksum and size:
/// read through once, then remembered (until the file is written again).
fn holds(path: &Path, sha256: &str, size: u64) -> bool {
    if !path
        .metadata()
        .is_ok_and(|m| m.is_file() && m.len() == size)
    {
        return false;
    }
    if std::fs::read_to_string(note_of(path))
        .is_ok_and(|t| t.trim() == format!("{sha256} {}", stamp(path)))
    {
        return true;
    }
    if sha256_of(path).is_ok_and(|h| h == sha256) {
        note(path, sha256);
        return true;
    }
    false
}

/// The model on this machine, downloaded the first time it is asked for.
pub fn download(repo: &str, pattern: &str) -> Result<String, String> {
    download_in(repo, pattern, None)
}

/// The same, for a program: held to the `models.lock` beside it, if it has
/// one, so that the file is the one that was locked, fetched at the commit
/// that was locked, and checked against the checksum that was locked.
pub fn download_in(repo: &str, pattern: &str, root: Option<&Path>) -> Result<String, String> {
    if !is_a_path(repo) {
        return Err(format!("`{repo}` is not a repository's name"));
    }
    let lock = match root {
        Some(r) => Lock::read(r)?,
        None => None,
    };
    let locked = match &lock {
        Some(l) => Some(l.get(repo, pattern).cloned().ok_or_else(|| {
            format!(
                "{LOCK} has no entry for `{repo}` `{pattern}`: the model was let in after the lock was written. Read what it is, then `leash models lock`"
            )
        })?),
        None => None,
    };
    let pick = match &locked {
        Some(l) => {
            let path = cache().join(repo).join(&l.file);
            if holds(&path, &l.sha256, l.size) {
                return Ok(path.to_string_lossy().to_string());
            }
            Pick {
                file: l.file.clone(),
                revision: Some(l.revision.clone()),
                sha256: Some(l.sha256.clone()),
                size: Some(l.size),
            }
        }
        None => {
            if let Some(path) = cached(repo, pattern) {
                return Ok(path);
            }
            resolve(repo, pattern)?
        }
    };
    let file = &pick.file;
    if !is_a_path(file) {
        return Err(format!("`{file}` is not a file name"));
    }
    let path = cache().join(repo).join(file);
    if path.metadata().is_ok_and(|m| m.len() > 0) {
        match (&pick.sha256, pick.size) {
            (Some(h), Some(n)) if holds(&path, h, n) => {
                return Ok(path.to_string_lossy().to_string())
            }
            // The hub keeps no checksum of it: it is what it was.
            (None, _) => return Ok(path.to_string_lossy().to_string()),
            _ => {}
        }
    }
    fetch(repo, &pick, &path)
}

/// Whether a file the hub gave no checksum for may be kept: from a mirror
/// the person chose, yes, said once; from the hub itself, no.
fn unverified_ok() -> bool {
    let off = std::env::var("LEASH_HUB_VERIFY").is_ok_and(|v| v.trim().eq_ignore_ascii_case("off"));
    off || base() != HUB
}

/// A model being fetched, for whoever shows progress: the run's screen draws
/// it as a bar; without a screen, `fetch` draws it itself on stderr.
#[derive(Clone, Debug)]
pub struct Fetching {
    pub what: String,
    pub got: u64,
    pub total: Option<u64>,
    pub began: std::time::Instant,
}

static FETCHING: std::sync::Mutex<Option<Fetching>> = std::sync::Mutex::new(None);
/// Set while a run's screen is drawn, so the bar goes there and not under it.
pub static SCREEN_SHOWS_FETCH: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

static BUSY: std::sync::Mutex<Option<(String, std::time::Instant)>> = std::sync::Mutex::new(None);

/// Something long the engine does before a run can go on (building the local
/// model server), for the run's screen to show while it lasts.
pub struct Busy;

impl Busy {
    pub fn start(what: String) -> Busy {
        *BUSY.lock().unwrap_or_else(|e| e.into_inner()) = Some((what, std::time::Instant::now()));
        Busy
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        *BUSY.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

/// What the engine is busy with now, and since when.
pub fn busy() -> Option<(String, std::time::Instant)> {
    BUSY.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The model being fetched now, if any.
pub fn fetching() -> Option<Fetching> {
    FETCHING.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn set_fetching(f: Option<Fetching>) {
    *FETCHING.lock().unwrap_or_else(|e| e.into_inner()) = f;
}

/// `[██████░░░░░░]  42%  1.2 of 2.9 GB · 18.4 MB/s · 1 min 32 s left`
pub fn fetch_bar(f: &Fetching, width: usize) -> String {
    let secs = f.began.elapsed().as_secs_f64().max(0.001);
    let rate = f.got as f64 / secs;
    let mb = |n: u64| {
        if n >= 1_000_000_000 {
            format!("{:.1} GB", n as f64 / 1e9)
        } else {
            format!("{} MB", n / 1_000_000)
        }
    };
    let speed = format!("{:.1} MB/s", rate / 1e6);
    match f.total {
        Some(all) if all > 0 => {
            let frac = (f.got as f64 / all as f64).clamp(0.0, 1.0);
            let left = if rate > 0.0 {
                let s = ((all - f.got.min(all)) as f64 / rate) as u64;
                if s >= 60 {
                    format!(" · {} min {} s left", s / 60, s % 60)
                } else {
                    format!(" · {s} s left")
                }
            } else {
                String::new()
            };
            let tail = format!(
                " {:>3}%  {} of {} · {speed}{left}",
                (frac * 100.0) as u32,
                mb(f.got),
                mb(all)
            );
            let bar_w = width.saturating_sub(tail.chars().count() + 2).clamp(10, 40);
            let full = (frac * bar_w as f64).round() as usize;
            format!("[{}{}]{tail}", "█".repeat(full), "░".repeat(bar_w - full))
        }
        _ => format!("{} · {speed}", mb(f.got)),
    }
}

fn fetch(repo: &str, pick: &Pick, path: &Path) -> Result<String, String> {
    let file = &pick.file;
    std::fs::create_dir_all(path.parent().unwrap())
        .map_err(|e| format!("{}: {e}", path.display()))?;
    // A name of this download's own: two runs fetching the same model at
    // once each write their own copy, and the second rename is harmless.
    let mut part = path.to_path_buf().into_os_string();
    part.push(format!(
        ".part-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let part = PathBuf::from(part);
    // At the commit the listing was read at, not at the head of `main` by
    // the time the file is asked for.
    let at = pick.revision.as_deref().unwrap_or("main");
    let r = get(&format!("{}/{repo}/resolve/{at}/{file}", base()))?;
    let expected: Option<u64> = r.header("content-length").and_then(|v| v.parse().ok());
    let mut reader = r.into_reader();
    let mut out = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&part)
        .map_err(|e| format!("{}: {e}", part.display()))?;
    // A model is hundreds of megabytes: said when it begins, and now and
    // then how far it is, so that nobody wonders what is going on.
    let size = match expected {
        Some(n) => format!(" ({} MB)", n / 1_000_000),
        None => String::new(),
    };
    let on_screen = SCREEN_SHOWS_FETCH.load(std::sync::atomic::Ordering::Relaxed);
    if !on_screen {
        eprintln!("leash: fetching the model {repo}/{file}{size}, once");
    }
    let began = std::time::Instant::now();
    let what = format!("{repo}/{file}");
    set_fetching(Some(Fetching {
        what: what.clone(),
        got: 0,
        total: expected,
        began,
    }));
    // Without a run's screen: a bar redrawn in place on a terminal, and a
    // line now and then anywhere else (a log, a pipe).
    let tty = {
        use std::io::IsTerminal;
        std::io::stderr().is_terminal() && std::env::var("TERM").map_or(true, |t| t != "dumb")
    };
    let mut hash = Sha256::new();
    let mut barred = false;
    let copied = (|| -> std::io::Result<u64> {
        use std::io::Read;
        let mut buf = vec![0u8; 1 << 16];
        let (mut got, mut told, mut drew) =
            (0u64, std::time::Instant::now(), std::time::Instant::now());
        loop {
            let n = reader.read(&mut buf)?;
            if n == 0 {
                return Ok(got);
            }
            out.write_all(&buf[..n])?;
            hash.update(&buf[..n]);
            got += n as u64;
            let now = Fetching {
                what: what.clone(),
                got,
                total: expected,
                began,
            };
            set_fetching(Some(now.clone()));
            let screen = SCREEN_SHOWS_FETCH.load(std::sync::atomic::Ordering::Relaxed);
            if screen {
                continue;
            }
            if tty {
                if drew.elapsed() >= Duration::from_millis(150) {
                    drew = std::time::Instant::now();
                    let cols = std::env::var("COLUMNS")
                        .ok()
                        .and_then(|c| c.parse().ok())
                        .unwrap_or(100usize);
                    eprint!(
                        "\r\x1b[2Kleash: {}",
                        fetch_bar(&now, cols.saturating_sub(8))
                    );
                    barred = true;
                }
            } else if told.elapsed() >= Duration::from_secs(15) {
                told = std::time::Instant::now();
                match expected {
                    Some(all) if all > 0 => eprintln!(
                        "leash: fetching the model: {} of {} MB",
                        got / 1_000_000,
                        all / 1_000_000
                    ),
                    _ => eprintln!("leash: fetching the model: {} MB", got / 1_000_000),
                }
            }
        }
    })();
    set_fetching(None);
    if barred {
        eprint!("\r\x1b[2K");
    }
    let got = copied.map_err(|e| {
        let _ = std::fs::remove_file(&part);
        format!("downloading `{file}`: {e}")
    })?;
    if !on_screen && (began.elapsed() >= Duration::from_secs(15) || barred) {
        eprintln!(
            "leash: the model is fetched ({} MB in {} s)",
            got / 1_000_000,
            began.elapsed().as_secs()
        );
    }
    out.flush().map_err(|e| e.to_string())?;
    // Without a size announced, a download cut short could not be told
    // from a whole one: it is not kept.
    if expected != Some(got) || got == 0 {
        let _ = std::fs::remove_file(&part);
        return Err(format!(
            "downloading `{file}`: {got} bytes came, {} were announced",
            expected.map(|n| n.to_string()).unwrap_or("more".into())
        ));
    }
    // What came is what the hub keeps under that name: the same size, the
    // same checksum. Anything else is not kept, nor run.
    let sum = hex(&hash.finalize());
    if pick.size.is_some_and(|n| n != got) {
        let _ = std::fs::remove_file(&part);
        return Err(format!(
            "downloading `{file}`: {got} bytes came, and the hub lists {}",
            pick.size.unwrap_or(0)
        ));
    }
    match &pick.sha256 {
        Some(want) if *want != sum => {
            let _ = std::fs::remove_file(&part);
            return Err(format!(
                "`{repo}/{file}` is not the file that was asked for: its checksum is {sum}, not {want}. Nothing of it was kept or run"
            ));
        }
        Some(_) => {}
        None if unverified_ok() => eprintln!(
            "leash: the hub gave no checksum for {repo}/{file}: the file is not verified (its checksum is {sum})"
        ),
        None => {
            let _ = std::fs::remove_file(&part);
            return Err(format!(
                "the hub gave no checksum for `{repo}/{file}`, so what came cannot be verified; nothing was kept. (`LEASH_HUB_VERIFY=off` takes the file as it comes.)"
            ));
        }
    }
    // Only a whole file takes the name: a download cut halfway is fetched
    // again, not mistaken for the model.
    crate::durable::rename(&part, path).map_err(|e| format!("{}: {e}", path.display()))?;
    if pick.sha256.is_some() {
        note(path, &sum);
    }
    Ok(path.to_string_lossy().to_string())
}

#[cfg(test)]
mod tests {
    use super::{matches, narrow, unverified_ok};

    /// A file the hub keeps no checksum for is taken from a mirror that was
    /// named, and never from the hub itself unless the person says so.
    #[test]
    fn the_hub_itself_is_never_taken_unverified() {
        std::env::remove_var("LEASH_HUB_VERIFY");
        std::env::remove_var("LEASH_HUB_URL");
        assert!(!unverified_ok());
        std::env::set_var("LEASH_HUB_URL", "https://huggingface.co/");
        assert!(!unverified_ok());
        std::env::set_var("LEASH_HUB_URL", "https://mirror.example.com");
        assert!(unverified_ok());
        std::env::remove_var("LEASH_HUB_URL");
        std::env::set_var("LEASH_HUB_VERIFY", "off");
        assert!(unverified_ok());
        std::env::remove_var("LEASH_HUB_VERIFY");
    }

    fn pick<'a>(pattern: &str, files: &'a [String]) -> Vec<&'a str> {
        narrow(
            pattern,
            files.iter().filter(|f| matches(pattern, f)).collect(),
        )
        .into_iter()
        .map(|s| s.as_str())
        .collect()
    }

    #[test]
    fn a_pattern_that_matches_a_model_and_its_projector_means_the_model() {
        let files: Vec<String> = [
            "Qwen3.5-0.8B-Q8_0.gguf",
            "mmproj-Qwen3.5-0.8B-Q8_0.gguf",
            "README.md",
        ]
        .map(String::from)
        .to_vec();
        assert_eq!(pick("Q8_0", &files[..2]), ["Qwen3.5-0.8B-Q8_0.gguf"]);
        assert_eq!(
            pick("Qwen3.5-0.8B-Q8_0.gguf", &files[..2]),
            ["Qwen3.5-0.8B-Q8_0.gguf"]
        );
        // Asked for, the projector is the one.
        assert_eq!(
            pick("mmproj-*", &files[1..2]),
            ["mmproj-Qwen3.5-0.8B-Q8_0.gguf"]
        );
        // Two models still need a choice: none is guessed.
        let two: Vec<String> = ["m-Q4_K_M.gguf", "m-Q4_K_S.gguf"]
            .map(String::from)
            .to_vec();
        assert_eq!(pick("Q4_K", &two).len(), 2);
        // Named exactly, one of them is.
        assert_eq!(pick("m-Q4_K_M", &two), ["m-Q4_K_M.gguf"]);
    }

    /// ggml-org's Gemma 4 repositories hold, for each quantization, the
    /// model, its projector and a draft model for speculative decoding.
    #[test]
    fn a_pattern_that_matches_a_model_and_its_draft_means_the_model() {
        let files: Vec<String> = [
            "gemma-4-E2B-it-Q8_0.gguf",
            "mmproj-gemma-4-E2B-it-Q8_0.gguf",
            "mtp-gemma-4-E2B-it-Q8_0.gguf",
            "gemma-4-E2B-it-Q4_0.gguf",
        ]
        .map(String::from)
        .to_vec();
        assert_eq!(pick("Q8_0", &files), ["gemma-4-E2B-it-Q8_0.gguf"]);
        assert_eq!(
            pick("gemma-4-E2B-it-Q8_0", &files),
            ["gemma-4-E2B-it-Q8_0.gguf"]
        );
        // Asked for, the draft is the one.
        assert_eq!(pick("mtp-*Q8_0*", &files), ["mtp-gemma-4-E2B-it-Q8_0.gguf"]);
    }
}

#[cfg(test)]
mod bar {
    use super::*;

    #[test]
    fn fetch_bar_shows_share_sizes_and_speed() {
        let f = Fetching {
            what: "a/b".into(),
            got: 1_200_000_000,
            total: Some(2_400_000_000),
            began: std::time::Instant::now() - Duration::from_secs(60),
        };
        let b = fetch_bar(&f, 100);
        assert!(b.starts_with('['), "{b}");
        assert!(b.contains(" 50%"), "{b}");
        assert!(b.contains("1.2 GB of 2.4 GB"), "{b}");
        assert!(b.contains("MB/s"), "{b}");
        assert!(b.contains("left"), "{b}");
        let open = Fetching { total: None, ..f };
        assert!(fetch_bar(&open, 100).starts_with("1.2 GB"));
    }
}
