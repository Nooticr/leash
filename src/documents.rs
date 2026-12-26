//! Documents kept at an address: a schema, a service's OpenAPI document or
//! `.proto`, a prompt or a script that a program names by where it is.
//!
//! ```text
//! type Order from "https://schemas.example.com/order.json#/$defs/Order"
//! api shop { url: "..."  openapi: "https://shop.example.com/openapi.yaml" ... }
//! import "https://texts.example.com/tone.md" as tone
//! ```
//!
//! As with packages, `leash fetch` is the only command that goes to the
//! network for them. It reads each one, and those that these name, keeps
//! them in `.leash/documents/` beside the program, and writes the address and
//! a sha256 of each in `packages.lock`. Every other command reads that folder,
//! and refuses a document that is not fetched or not the one that was.

use crate::lexer::{lex, Tok};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Where they are kept, in the program's folder.
pub const CACHE: &str = ".leash/documents";
/// How long one may be.
const LARGEST: usize = 64 * 1024 * 1024;
/// How many a program may lead to.
const MOST: usize = 300;

/// One document as `packages.lock` holds it.
#[derive(Debug, Clone, PartialEq)]
pub struct Locked {
    pub sha256: String,
    /// Where it was, when its address sent the request on: what it names is
    /// found from there.
    pub from: Option<String>,
}

pub type Lock = BTreeMap<String, Locked>;

/// What is read is held to this while a program is loaded.
struct Held {
    dir: PathBuf,
    lock: Lock,
}

thread_local! {
    static HELD: RefCell<Option<Held>> = const { RefCell::new(None) };
}

/// While it lives, the documents of one program can be read.
pub struct Reading(Option<Held>);

impl Drop for Reading {
    fn drop(&mut self) {
        let before = self.0.take();
        HELD.with(|h| *h.borrow_mut() = before);
    }
}

/// The documents of the program in this folder, as its lock has them.
pub fn of(root: &Path) -> Result<Reading, String> {
    let lock = read_lock(root)?;
    let held = Held {
        dir: root.join(CACHE),
        lock,
    };
    Ok(Reading(HELD.with(|h| h.borrow_mut().replace(held))))
}

/// Whether what a program names is at an address, and no file of its own.
pub fn is_address(path: &str) -> bool {
    path.starts_with("https://") || path.starts_with("http://")
}

fn sha(bytes: &[u8]) -> String {
    let sum = Sha256::digest(bytes);
    sum.iter().map(|b| format!("{b:02x}")).collect()
}

/// The last word of an address, as the name of a file.
pub fn name_of(address: &str) -> String {
    let path = address.split(['?', '#']).next().unwrap_or("");
    let rest = path.split_once("://").map_or(path, |(_, r)| r);
    let last = match rest.split_once('/') {
        Some((_, p)) => p.trim_end_matches('/').rsplit('/').next().unwrap_or(""),
        None => "",
    };
    let plain = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
    let name: String = last
        .chars()
        .map(|c| if plain(c) { c } else { '_' })
        .collect();
    let from = name.len().saturating_sub(80);
    match name[from..].trim_start_matches('.') {
        "" => "document".into(),
        n => n.into(),
    }
}

/// The file an address is kept as.
fn file_of(address: &str) -> String {
    format!("{}-{}", &sha(address.as_bytes())[..16], name_of(address))
}

/// Written one way: with no `#...`, and as a server reads it.
fn plain(address: &str) -> Result<String, String> {
    let mut u = url::Url::parse(address).map_err(|e| format!("{address}: no address: {e}"))?;
    u.set_fragment(None);
    if !u.username().is_empty() || u.password().is_some() {
        return Err(format!(
            "{}: a name and a password are not written in an address: `leash fetch --key {}=NAME_OF_A_VARIABLE`",
            crate::net::hide(address),
            u.host_str().unwrap_or("")
        ));
    }
    Ok(u.to_string())
}

/// What a document at `base` names.
pub fn join(base: &str, to: &str) -> Result<String, String> {
    let at = url::Url::parse(base).and_then(|b| b.join(to));
    at.map(|u| u.to_string())
        .map_err(|e| format!("{to}: no address: {e}"))
}

/// The file that holds what was read from this address.
pub fn place(address: &str) -> Result<PathBuf, String> {
    let address = plain(address)?;
    HELD.with(|h| {
        let h = h.borrow();
        let known = h.as_ref().filter(|h| h.lock.contains_key(&address));
        let Some(h) = known else {
            return Err(format!(
                "{address} is not fetched: `leash fetch` reads it, keeps it in {CACHE}, and writes its sha256 in {}. Nothing else goes to the network for it",
                crate::packages::LOCK
            ));
        };
        let file = h.dir.join(file_of(&address));
        match file.is_file() {
            true => Ok(file),
            false => Err(format!(
                "{address} is in {} and not in {CACHE}: run `leash fetch`",
                crate::packages::LOCK
            )),
        }
    })
}

/// The address of a file that is kept, as the program or another names it.
pub fn address_of(file: &Path) -> Option<String> {
    held(file, |address, _| address.to_string())
}

/// Where that one was read, which what it names is relative to.
pub fn base_of(file: &Path) -> Option<String> {
    held(file, |address, l| {
        l.from.clone().unwrap_or_else(|| address.to_string())
    })
}

fn held<T>(file: &Path, of: impl Fn(&str, &Locked) -> T) -> Option<T> {
    HELD.with(|h| {
        let h = h.borrow();
        let h = h.as_ref()?;
        let name = file.file_name()?.to_str()?;
        let dir = h.dir.canonicalize().ok()?;
        if file.parent()?.canonicalize().ok()? != dir {
            return None;
        }
        let one = h.lock.iter().find(|(a, _)| file_of(a) == name)?;
        Some(of(one.0, one.1))
    })
}

/// Whether a file is in the folder where they are kept, which may be outside
/// that of the package that names one.
pub fn keeps(file: &Path) -> bool {
    address_of(file).is_some()
}

/// The text of a file: of the program as it is, of a document that was
/// fetched held to its sha256.
pub fn text(file: &Path) -> Result<String, String> {
    let said = |e: std::io::Error| match address_of(file) {
        Some(a) => format!("{a}: {e}"),
        None => format!("{}: {e}", file.display()),
    };
    let Some((address, want)) = held(file, |a, l| (a.to_string(), l.sha256.clone())) else {
        return std::fs::read_to_string(file).map_err(said);
    };
    let bytes = std::fs::read(file).map_err(said)?;
    let now = sha(&bytes);
    if now != want {
        return Err(format!(
            "{address}: the copy in {CACHE} is not what was fetched (sha256 {}, locked {}): run `leash fetch`, which reads it again",
            &now[..12],
            &want[..12]
        ));
    }
    String::from_utf8(bytes).map_err(|_| format!("{address}: not a text in UTF-8"))
}

/// The text a program names, by its address or as a file beside `dir`.
pub fn named(path: &str, dir: &Path) -> Result<String, String> {
    match is_address(path) {
        true => text(&place(path)?),
        false => text(&dir.join(path)),
    }
}

/// The files that hold what this program's lock names, by their path in its
/// folder, and the lock.
pub fn files(root: &Path) -> Result<Vec<String>, String> {
    let lock = read_lock(root)?;
    let there = |a: &String| {
        let file = format!("{CACHE}/{}", file_of(a));
        root.join(&file).is_file().then_some(file)
    };
    let mut all: Vec<String> = lock.keys().filter_map(there).collect();
    if !all.is_empty() {
        all.push(crate::packages::LOCK.to_string());
    }
    Ok(all)
}

/// The `.leash` files that a file which is a program of its own imports.
pub fn imported_files(file: &Path, out: &mut Vec<PathBuf>) {
    let Ok(toks) = crate::read_source(file).map(|src| lex(&src).unwrap_or_default()) else {
        return;
    };
    for w in toks.windows(2) {
        if let (Tok::Ident(i), Tok::Str(p)) = (&w[0].tok, &w[1].tok) {
            let to = file.parent().unwrap_or(Path::new(".")).join(p);
            if i == "import" && p.ends_with(".leash") && to.is_file() && !out.contains(&to) {
                out.push(to.clone());
                imported_files(&to, out);
            }
        }
    }
}

// ---- the lock ----

pub fn read_lock(root: &Path) -> Result<Lock, String> {
    let path = root.join(crate::packages::LOCK);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Ok(Lock::new());
    };
    // (What is wrong with the file as a whole is said by the packages.)
    let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    let mut out = Lock::new();
    for (address, d) in v["documents"].as_object().into_iter().flatten() {
        let hex = |s: &&str| s.len() == 64 && s.chars().all(|c| c.is_ascii_hexdigit());
        let Some(sha256) = d["sha256"].as_str().filter(hex) else {
            return Err(format!(
                "{}: `{address}` is not written as `leash fetch` writes it: write it again with `leash fetch`",
                path.display()
            ));
        };
        let one = Locked {
            sha256: sha256.to_string(),
            from: d["from"].as_str().map(String::from),
        };
        out.insert(address.clone(), one);
    }
    Ok(out)
}

pub fn lock_json(lock: &Lock) -> Value {
    let one = |l: &Locked| match &l.from {
        Some(f) => json!({"sha256": l.sha256, "from": f}),
        None => json!({"sha256": l.sha256}),
    };
    let all = lock.iter().map(|(a, l)| (a.clone(), one(l)));
    Value::Object(all.collect())
}

// ---- which ones a program names ----

/// How a document is read, and so what it may name in turn.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Kind {
    /// A JSON Schema, in JSON or YAML.
    Schema,
    /// The OpenAPI document of a service.
    Service,
    Proto,
    /// A prompt, a script, a table.
    Text,
}

/// What a file of a program names, and on which line.
pub fn names(src: &str) -> Vec<(usize, Kind, String)> {
    let Ok(toks) = lex(src) else { return vec![] };
    let word = |i: usize| match toks.get(i).map(|t| &t.tok) {
        Some(Tok::Ident(w)) => w.as_str(),
        _ => "",
    };
    let mut out = vec![];
    for i in 0..toks.len() {
        let Tok::Str(s) = &toks[i].tok else { continue };
        let s = s.replace(crate::lexer::OPEN, "{");
        let s = s.replace(crate::lexer::CLOSE, "}");
        let colon = i > 1 && toks[i - 1].tok == Tok::Sym(":");
        let kind = match i {
            _ if i > 2 && word(i - 1) == "from" && word(i - 3) == "type" => {
                let file = s.split('#').next().unwrap_or("");
                match file.ends_with(".proto") {
                    true => Kind::Proto,
                    // The schema itself stands there.
                    false if file.trim_start().starts_with('{') || file.contains('\n') => continue,
                    false => Kind::Schema,
                }
            }
            _ if colon && word(i - 2) == "openapi" => Kind::Service,
            _ if colon && word(i - 2) == "asyncapi" => Kind::Schema,
            _ if colon && word(i - 2) == "proto" => Kind::Proto,
            _ if i > 0 && word(i - 1) == "import" && word(i + 1) == "as" => Kind::Text,
            _ => continue,
        };
        out.push((toks[i].line, kind, s));
    }
    out
}

/// What a document names by an address or a path.
fn leads_to(kind: Kind, text: &str) -> Vec<String> {
    fn refs(v: &Value, deep: usize, out: &mut Vec<String>) {
        if deep > 200 {
            return;
        }
        match v {
            Value::Array(all) => all.iter().for_each(|v| refs(v, deep + 1, out)),
            Value::Object(all) => {
                if let Some(Value::String(r)) = all.get("$ref") {
                    let file = r.split('#').next().unwrap_or("");
                    if !file.is_empty() && !file.starts_with("urn:") {
                        out.push(file.to_string());
                    }
                }
                all.values().for_each(|v| refs(v, deep + 1, out));
            }
            _ => {}
        }
    }
    let mut out = vec![];
    match kind {
        Kind::Schema => {
            if let Ok(v) = crate::openapi::value_of(text) {
                refs(&v, 0, &mut out);
            }
        }
        Kind::Proto => out.extend(crate::proto::imports(text)),
        Kind::Service | Kind::Text => {}
    }
    out
}

/// Why a document is not of its kind, if so: a page that says "not found"
/// with a 200 is no schema.
fn wrong(kind: Kind, text: &str) -> Option<String> {
    match kind {
        Kind::Schema => match crate::openapi::value_of(text) {
            Ok(v) if v.is_object() => None,
            Ok(_) => Some("a schema is an object, and this is none".into()),
            Err(why) => Some(why),
        },
        Kind::Service => crate::openapi::parse(text).err(),
        Kind::Proto => crate::proto::wrong(text),
        Kind::Text => None,
    }
}

// ---- fetching ----

/// What was read from an address, and where it was in the end.
struct Got {
    bytes: Vec<u8>,
    from: String,
}

/// Who asks for what, while a program's documents are fetched.
struct Need {
    address: String,
    kind: Kind,
    /// "main.leash:3", or the address of the document that names it.
    by: String,
    /// Named by the program: without it, nothing can be read.
    must: bool,
}

impl Need {
    /// A document from elsewhere does not say what is read on this machine.
    fn wrong(&self) -> Option<&'static str> {
        let far = is_address(&self.by) && !crate::net::is_local(&self.by);
        (far && crate::net::is_local(&self.address))
            .then_some("it is on this machine, and a document from elsewhere names it")
    }
}

/// The key that goes along to an address: that of its host and port,
/// `localhost:8080`, before that of its host.
fn key_of<'k>(keys: &'k HashMap<String, String>, address: &str) -> Option<&'k String> {
    let host = crate::net::host_of(address);
    let port = url::Url::parse(address)
        .ok()
        .and_then(|u| u.port_or_known_default());
    let whole = port.and_then(|p| keys.get(&format!("{host}:{p}")));
    whole.or_else(|| keys.get(&host))
}

/// The keys that no address of the program wants, by their hosts.
fn idle<'k>(keys: &'k HashMap<String, String>, asked: &[String]) -> Vec<&'k String> {
    let wanted = |k: &&String| {
        let own = HashMap::from([((*k).clone(), String::new())]);
        asked.iter().any(|a| key_of(&own, a).is_some())
    };
    let mut idle: Vec<&String> = keys.keys().filter(|k| !wanted(k)).collect();
    idle.sort();
    idle
}

/// Reads an address. `keys`: what goes along to a host, and to no other.
fn get(address: &str, keys: &HashMap<String, String>) -> Result<Got, String> {
    let mut at = address.to_string();
    for _ in 0..6 {
        let host = crate::net::host_of(&at);
        if !at.starts_with("https://") && !crate::net::is_local(&at) {
            return Err(format!("{} is not `https://`", crate::net::hide(&at)));
        }
        let client = crate::net::on_its_way(ureq::AgentBuilder::new(), &at)
            .timeout(Duration::from_secs(60))
            .redirects(0)
            .user_agent(concat!("leash/", env!("CARGO_PKG_VERSION"), " (fetch)"));
        let client = match crate::net::is_local(&at) {
            true => client.resolver(crate::net::found),
            false => client,
        };
        let mut ask = client.build().get(&at).set("accept", "*/*");
        if let Some(k) = key_of(keys, &at) {
            ask = match k.contains(' ') {
                // `Basic ...`, `token ...`: as it is.
                true => ask.set("authorization", k),
                false => ask.set("authorization", &format!("Bearer {k}")),
            };
        }
        let answer = ask.call().map_err(|e| match e {
            ureq::Error::Status(n @ (401 | 403), _) if key_of(keys, &at).is_none() => {
                format!("it answered {n}. If it wants a key: `leash fetch --key {host}=NAME_OF_A_VARIABLE`")
            }
            ureq::Error::Status(n, _) => format!("it answered {n}"),
            e => crate::net::hide_in(&format!("{e}{}", crate::net::way(&at))),
        })?;
        if (300..400).contains(&answer.status()) {
            let to = answer.header("location").unwrap_or("").to_string();
            let next = plain(&join(&at, &to)?)?;
            if crate::net::is_local(&next) && !crate::net::is_local(&at) {
                return Err("it sends the request on to this machine".into());
            }
            at = next;
            continue;
        }
        let mut bytes = vec![];
        use std::io::Read;
        (answer.into_reader().take(LARGEST as u64 + 1))
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() > LARGEST {
            return Err("it is longer than 64 MB".into());
        }
        return Ok(Got { bytes, from: at });
    }
    Err("it sends the request on more than five times".into())
}

/// Reads every document that the files name, and those that these name;
/// gives the lock, and a line for each. One that is in the lock keeps to what
/// it says (`update`: each is read again, whatever it is now). `alone`: the
/// folder holds other programs, and what they name stays in the lock.
pub fn fetch(
    root: &Path,
    files: &[PathBuf],
    alone: bool,
    update: bool,
    keys: &HashMap<String, String>,
    lines: &mut Vec<String>,
) -> Result<Lock, String> {
    let prior = read_lock(root)?;
    let dir = root.join(CACHE);
    let mut todo: VecDeque<Need> = VecDeque::new();
    let mut seen_files: HashSet<PathBuf> = HashSet::new();
    for f in files {
        let Ok(src) = crate::read_source(f) else {
            continue;
        };
        let real = f.canonicalize().unwrap_or_else(|_| f.clone());
        let own = real.strip_prefix(root).unwrap_or(f).display().to_string();
        let folder = f.parent().unwrap_or(root);
        for (line, kind, path) in names(&src) {
            let by = format!("{own}:{line}");
            let path = path.split('#').next().unwrap_or("").to_string();
            match is_address(&path) {
                true => todo.push_back(Need {
                    address: plain(&path).map_err(|e| format!("{by}: {e}"))?,
                    kind,
                    by,
                    must: true,
                }),
                // A schema of the program may name one at an address.
                false if kind == Kind::Schema => {
                    beside(&folder.join(&path), &by, &mut seen_files, &mut todo)
                }
                false => {}
            }
        }
    }
    let mut lock = Lock::new();
    let mut read: HashSet<(String, Kind)> = HashSet::new();
    while let Some(n) = todo.pop_front() {
        if !read.insert((n.address.clone(), n.kind)) {
            continue;
        }
        if lock.len() >= MOST {
            return Err(format!(
                "{}: the documents name one another on and on: more than {MOST}",
                n.by
            ));
        }
        // (Read already, as a document of another kind: a schema, and a text.)
        let again = lock.get(&n.address).cloned();
        let pinned = match &again {
            Some(l) => Some(l),
            None => prior.get(&n.address).filter(|_| !update),
        };
        let file = dir.join(file_of(&n.address));
        let there = pinned.and_then(|l| {
            let bytes = std::fs::read(&file).ok()?;
            (sha(&bytes) == l.sha256).then(|| (bytes, l.clone()))
        });
        let (bytes, one, how) = match there {
            Some((bytes, l)) => (bytes, l, "(fetched before)"),
            None => {
                let got = n.wrong().map_or(Ok(()), |w| Err(w.to_string()));
                let got = got.and_then(|()| get(&n.address, keys));
                let got = got.and_then(|g| {
                    let text = std::str::from_utf8(&g.bytes);
                    let text = text.map_err(|_| "it is no text in UTF-8".to_string())?;
                    wrong(n.kind, text).map_or(Ok(()), Err)?;
                    Ok(g)
                });
                let got = match got {
                    Ok(g) => g,
                    Err(why) if n.must => {
                        return Err(format!("{}: {}: {why}", n.by, n.address));
                    }
                    // What needs it says so when it is read.
                    Err(why) => {
                        lines.push(format!(
                            "{:<16} {}  not fetched: {why} (named by {})",
                            "document", n.address, n.by
                        ));
                        continue;
                    }
                };
                let one = Locked {
                    sha256: sha(&got.bytes),
                    from: Some(got.from).filter(|f| *f != n.address),
                };
                if let Some(l) = pinned.filter(|l| l.sha256 != one.sha256) {
                    return Err(format!(
                        "{}: {} is not what {} says it was (sha256 {}, locked {}): `leash fetch --update yes` locks it as it is now, after reading what changed",
                        n.by,
                        n.address,
                        crate::packages::LOCK,
                        &one.sha256[..12],
                        &l.sha256[..12]
                    ));
                }
                crate::private::create_dir_all(&dir)
                    .map_err(|e| format!("{}: {e}", dir.display()))?;
                crate::private::write(&file, &got.bytes)
                    .map_err(|e| format!("{}: {e}", file.display()))?;
                (got.bytes, one, "fetched")
            }
        };
        if again.is_none() {
            lines.push(format!(
                "{:<16} {}  {}  {how}",
                "document",
                n.address,
                &one.sha256[..12]
            ));
        } else if let Some(why) = wrong(n.kind, &String::from_utf8_lossy(&bytes)) {
            return Err(format!("{}: {}: {why}", n.by, n.address));
        }
        let base = one.from.clone().unwrap_or_else(|| n.address.clone());
        lock.insert(n.address.clone(), one);
        let text = String::from_utf8_lossy(&bytes);
        for to in leads_to(n.kind, &text) {
            // A `.proto` is imported by its path from a folder that is above
            // the one that names it, and nothing says which.
            if n.kind == Kind::Proto {
                todo.extend(imported(&base, &to, &n, &prior, &lock, keys, lines));
                continue;
            }
            let Ok(address) = join(&base, &to).and_then(|a| plain(&a)) else {
                continue;
            };
            todo.push_back(Need {
                address,
                kind: n.kind,
                by: n.address.clone(),
                must: false,
            });
        }
    }
    let asked: Vec<String> = lock.keys().cloned().collect();
    lines.extend(idle(keys, &asked).into_iter().map(|host| {
        format!("--key {host}: no document of this program is at that address, and the key went nowhere")
    }));
    if alone {
        for (a, l) in prior {
            lock.entry(a).or_insert(l);
        }
    }
    // What nothing names any more goes.
    for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if !lock.keys().any(|a| file_of(a) == name) {
            let _ = std::fs::remove_file(e.path());
        }
    }
    Ok(lock)
}

/// The addresses that a schema of the program, or one beside it, names.
fn beside(file: &Path, by: &str, seen: &mut HashSet<PathBuf>, todo: &mut VecDeque<Need>) {
    let Ok(real) = file.canonicalize() else {
        return;
    };
    if seen.len() > 500 || !seen.insert(real.clone()) {
        return;
    }
    let Ok(text) = std::fs::read_to_string(&real) else {
        return;
    };
    let folder = real.parent().unwrap_or(Path::new("."));
    for to in leads_to(Kind::Schema, &text) {
        match is_address(&to) {
            true => todo.extend(plain(&to).ok().map(|address| Need {
                address,
                kind: Kind::Schema,
                by: by.to_string(),
                must: false,
            })),
            false => beside(&folder.join(&to), by, seen, todo),
        }
    }
}

/// The addresses at which `import "shop/v1/common.proto"` may be, from the
/// folder of the file that says it up to the top of its host.
pub fn above(base: &str, name: &str) -> Vec<String> {
    let Ok(at) = url::Url::parse(base) else {
        return vec![];
    };
    let mut out = vec![];
    let mut dir = at.join(".").ok();
    while let Some(d) = dir {
        out.extend(d.join(name).ok().map(|u| u.to_string()));
        dir = match d.path() {
            "/" | "" => None,
            _ => d.join("..").ok(),
        };
    }
    out
}

/// Finds an imported `.proto`: the first place above that has one.
fn imported(
    base: &str,
    name: &str,
    by: &Need,
    prior: &Lock,
    lock: &Lock,
    keys: &HashMap<String, String>,
    lines: &mut Vec<String>,
) -> Option<Need> {
    let all = above(base, name);
    if all.iter().any(|a| lock.contains_key(a)) {
        return None;
    }
    let there = |a: &&String| {
        let got = get(a, keys).ok();
        let text = got.and_then(|g| String::from_utf8(g.bytes).ok());
        text.is_some_and(|t| wrong(Kind::Proto, &t).is_none())
    };
    let known = all.iter().find(|a| prior.contains_key(*a));
    let Some(address) = known.or_else(|| all.iter().find(there)) else {
        lines.push(format!(
            "{:<16} \"{name}\"  not found in the folder of {}, nor in one above it",
            "document", by.address
        ));
        return None;
    };
    Some(Need {
        address: address.clone(),
        kind: Kind::Proto,
        by: by.address.clone(),
        must: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_program_names_is_found() {
        let src = "type A from \"https://a.example/a.json#/x\"\npublic type B from \"b.json\"\ntype C from \"https://a.example/c.proto#shop.C\"\ntype D from \"\"\"{\"type\": \"object\"}\"\"\"\napi s { url: \"https://s.example\"  openapi: \"https://a.example/s.yaml\" }\nimport \"https://a.example/t.md\" as t\nimport \"u.md\" as u(x: Text)\npackage p from \"https://a.example/p\" at \"v1\"\n";
        let all: Vec<(usize, Kind)> = names(src).iter().map(|(l, k, _)| (*l, *k)).collect();
        use Kind::*;
        assert_eq!(
            all,
            [
                (1, Schema),
                (2, Schema),
                (3, Proto),
                (5, Service),
                (6, Text),
                (7, Text)
            ]
        );
    }

    #[test]
    fn an_import_is_looked_for_from_the_nearest_folder_up() {
        assert_eq!(
            above("https://h.example/p/shop/v1/o.proto", "shop/v1/c.proto"),
            [
                "https://h.example/p/shop/v1/shop/v1/c.proto",
                "https://h.example/p/shop/shop/v1/c.proto",
                "https://h.example/p/shop/v1/c.proto",
                "https://h.example/shop/v1/c.proto",
            ]
        );
    }

    #[test]
    fn an_address_is_kept_as_a_file_of_a_plain_name() {
        assert_eq!(
            name_of("https://a.example/x/pet.schema.json?v=2#/a"),
            "pet.schema.json"
        );
        assert_eq!(name_of("https://a.example/a%2F..%2Fb"), "a_2F.._2Fb");
        assert_eq!(name_of("https://a.example/.."), "document");
        assert_eq!(name_of("https://a.example"), "document");
        assert_ne!(
            file_of("https://a.example/x"),
            file_of("https://b.example/x")
        );
    }
}
