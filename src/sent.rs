//! Files a value from outside is about.
//!
//! A file is known to a program by its path, and a path is a text: whoever
//! writes the text says which file is read. So:
//!
//! - a caller of an exposed workflow **sends** a file, `{"name":
//!   "report.pdf", "data": "<base64>"}`, and never names one. What it sends
//!   is kept under the engine's `out/files/`, and the program is given that
//!   path (`received`);
//! - a file an agent hands in, or a service elsewhere answers, is one of the
//!   program's folder, one the engine made, or one the program itself gave
//!   it (`misplaced`);
//! - under `leash serve`, where a text may be any stranger's, no other file
//!   is read at all, save those of the folders in `LEASH_FILES`, and those the
//!   application that began the run named itself (`read_by_a_server`).
//!
//! The keys (`.env`), the journals, the program and `.git` are of none of
//! these.

use crate::ast::{File, Step, Type, Workflow};
use crate::real::Real as _;
use serde_json::{json, Map, Value};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// What one file a caller sends may weigh, once it is read.
pub const MOST: usize = 11 * 1024 * 1024;

pub fn is_file(t: &Type) -> bool {
    matches!(
        t,
        Type::Audio | Type::Image | Type::Video | Type::Document | Type::Model3D | Type::File
    )
}

/// Whether a value of this type may hold a file.
pub fn holds_a_file(t: &Type, f: &File) -> bool {
    !files_of("", t, f).is_empty()
}

/// The files that a value of this type may hold, and what each is: of a `q`
/// of the type `Claim`, `q.photo` and its `Image`.
pub fn files_of(name: &str, t: &Type, f: &File) -> Vec<(String, Type)> {
    fn go(at: &str, t: &Type, f: &File, seen: &mut Vec<String>, out: &mut Vec<(String, Type)>) {
        match f.under(t) {
            t if is_file(t) => out.push((at.to_string(), t.clone())),
            Type::List(i) | Type::Map(i) | Type::Optional(i) => go(at, i, f, seen, out),
            Type::Named(n) if !seen.contains(n) => {
                seen.push(n.clone());
                let Some(d) = f.type_decl(n) else { return };
                let shapes = d.variants.iter().flat_map(|x| x.fields.iter());
                for (field, ty) in d.fields.iter().chain(shapes) {
                    go(&format!("{at}.{field}"), ty, f, seen, out);
                }
            }
            _ => {}
        }
    }
    let mut out = vec![];
    go(name, t, f, &mut vec![], &mut out);
    out
}

/// `v`, with every file in it as `each` makes it.
pub fn each_file(
    v: &Value,
    t: &Type,
    f: &File,
    each: &mut dyn FnMut(&Value, &Type) -> Result<Value, String>,
) -> Result<Value, String> {
    Ok(match (f.under(t), v) {
        (_, Value::Null) => Value::Null,
        (t, v) if is_file(t) => each(v, t)?,
        (Type::List(i), Value::Array(all)) => Value::Array(
            all.iter()
                .map(|x| each_file(x, i, f, each))
                .collect::<Result<_, _>>()?,
        ),
        (Type::Map(i), Value::Object(m)) => Value::Object(
            m.iter()
                .map(|(k, x)| Ok((k.clone(), each_file(x, i, f, each)?)))
                .collect::<Result<_, String>>()?,
        ),
        (Type::Optional(i), v) => each_file(v, i, f, each)?,
        (Type::Named(n), Value::Object(m)) => {
            let Some(decl) = f.type_decl(n) else {
                return Ok(v.clone());
            };
            let fields = match f.variant_of(decl, v) {
                Some(shape) => shape.fields.as_slice(),
                None => decl.fields.as_slice(),
            };
            let mut out: Map<String, Value> = m.clone();
            for (field, ty) in fields {
                if let Some(x) = m.get(field) {
                    let x = each_file(x, ty, f, each).map_err(|m| format!("`{field}`: {m}"))?;
                    out.insert(field.clone(), x);
                }
            }
            Value::Object(out)
        }
        _ => v.clone(),
    })
}

pub(crate) fn is_address(s: &str) -> bool {
    s.starts_with("http://") || s.starts_with("https://")
}

fn kind_of(t: &Type) -> &'static str {
    match t {
        Type::Image => "A picture",
        Type::Audio => "A recording",
        Type::Video => "A video",
        Type::Document => "A document (PDF, Word, Excel, PowerPoint, OpenDocument)",
        Type::Model3D => "A 3D model",
        _ => "A file",
    }
}

/// The form in which a caller is given a file. On this machine it is its path,
/// as everywhere else in the program.
pub fn schema_given(t: &Type) -> Option<Value> {
    (!is_from_here()).then(|| {
        json!({
            "type": "string",
            "description": format!("{}: the address it is fetched at, as in `files`", kind_of(t)),
        })
    })
}

/// The form in which a caller sends a file, for the card of an endpoint.
pub fn schema(t: &Type) -> Value {
    let what = kind_of(t);
    if is_from_here() {
        return json!({
            "type": "string",
            "description": format!("{what}: its path, in the program's folder, or its https:// address"),
        });
    }
    json!({
        "type": "object",
        "description": format!("{what}, sent whole"),
        "properties": {
            "name": {"type": "string", "description": "Its name, like \"report.pdf\""},
            "data": {"type": "string", "contentEncoding": "base64", "description": "Its bytes, in base64"},
        },
        "required": ["name", "data"],
        "additionalProperties": false,
    })
}

/// Files a caller sent, each with where it goes: written once what they came
/// with is accepted, so that a call that is refused leaves nothing.
#[derive(Default)]
pub struct Parcel(Vec<(PathBuf, Vec<u8>)>);

impl Parcel {
    pub fn keep(&self) -> Result<(), String> {
        for (path, bytes) in &self.0 {
            if path.is_file() {
                continue;
            }
            let dir = path.parent().unwrap_or(Path::new("."));
            crate::private::create_dir_all(dir)
                // Whole or not there: one that is there is not written again.
                .and_then(|_| crate::durable::replace(path, bytes))
                .map_err(|e| format!("a file that was sent could not be kept: {e}"))?;
        }
        Ok(())
    }
}

/// Whether an input of an endpoint, as its card describes it, is given files
/// whole. One of an older server takes a path, for whoever shares its disk.
pub fn takes_files(schema: &Value) -> bool {
    match schema {
        Value::Object(m) => {
            m.get("contentEncoding").is_some_and(|e| e == "base64") || m.values().any(takes_files)
        }
        Value::Array(all) => all.iter().any(takes_files),
        _ => false,
    }
}

/// A value with its files as they are sent to another server.
pub fn to_send(v: &Value, t: &Type, f: &File) -> Result<Value, String> {
    each_file(v, t, f, &mut |v, _| {
        let Some(path) = v.as_str().filter(|s| !is_address(s)) else {
            return Ok(v.clone());
        };
        let at = found(path, f);
        let bytes = std::fs::read(&at).map_err(|e| format!("{path}: {e}"))?;
        if bytes.len() > MOST {
            return Err(format!(
                "{path} weighs {}, more than the {} that are sent",
                crate::seen::size_text(bytes.len() as u64),
                crate::seen::size_text(MOST as u64)
            ));
        }
        let name = at.file_name().unwrap_or_default().to_string_lossy();
        Ok(json!({"name": name, "data": crate::endpoint::base64(&bytes)}))
    })
}

/// `v` with the text `was` as `now`, wherever it is a value.
pub fn renamed(v: &Value, was: &str, now: &str) -> Value {
    match v {
        Value::String(s) if s == was => now.into(),
        Value::Array(all) => all.iter().map(|v| renamed(v, was, now)).collect(),
        Value::Object(m) => m
            .iter()
            .map(|(k, v)| (k.clone(), renamed(v, was, now)))
            .collect::<Map<_, _>>()
            .into(),
        v => v.clone(),
    }
}

/// A value a caller gives, with the path each file it sent will have in its
/// place. A path is refused: which files this machine has is not a stranger's
/// to say, nor to find out.
pub fn received(v: &Value, t: &Type, f: &File, parcel: &mut Parcel) -> Result<Value, String> {
    if !holds_a_file(t, f) {
        return Ok(v.clone());
    }
    each_file(v, t, f, &mut |v, t| {
        match v {
        Value::String(s) if is_address(s) => Ok(v.clone()),
        Value::String(s) if is_from_here() => match is_ours(s, f) {
            true if found(s, f).is_file() => Ok(v.clone()),
            true => Err(format!("there is no file `{s}` in the program's folder")),
            false => Err(not_ours(s)),
        },
        Value::Object(m) if m.contains_key("data") => {
            let name = v["name"].as_str().unwrap_or("");
            if name.trim().is_empty() {
                return Err("a file is sent with its name: {\"name\": \"report.pdf\", \"data\": \"...\"}".into());
            }
            let data = v["data"].as_str().ok_or("`data` is a text: the bytes of the file, in base64")?;
            if data.len() / 4 * 3 > MOST {
                return Err(format!(
                    "the file weighs more than {}",
                    crate::seen::size_text(MOST as u64)
                ));
            }
            let bytes = crate::media::decode64(data).map_err(|e| format!("`data` is {e}"))?;
            let path = place(f.root.as_deref(), name, &bytes, t)?;
            let said = path.to_string_lossy().to_string();
            parcel.0.push((path, bytes));
            Ok(Value::String(said))
        }
        _ => Err("a file is sent, not named: {\"name\": \"report.pdf\", \"data\": \"<its bytes, in base64>\"}, or its https:// address".into()),
    }
    })
}

/// Where a file that was sent goes: under its own name and what it holds, so
/// that the same bytes are the same file. It is of the kind its type says, by
/// its first bytes.
fn place(root: Option<&Path>, name: &str, bytes: &[u8], t: &Type) -> Result<PathBuf, String> {
    use crate::seen::Kind;
    let (kind, mime) = crate::seen::what(name, bytes);
    let fits = match t {
        Type::Image => kind == Kind::Image,
        Type::Audio => kind == Kind::Audio,
        Type::Video => kind == Kind::Video,
        Type::Document => matches!(kind, Kind::Pdf | Kind::Office),
        Type::Model3D => kind == Kind::Model3D,
        _ => true,
    };
    if !fits {
        return Err(format!(
            "it is {}, and {} is wanted",
            kind.word(),
            match t {
                Type::Image => "a picture",
                Type::Audio => "a recording",
                Type::Video => "a video",
                Type::Document => "a document",
                _ => "a 3D model",
            }
        ));
    }
    let safe = |s: &str, most: usize| -> String {
        let s: String = s
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .take(most)
            .collect();
        s.trim_matches('-').to_string()
    };
    // Its name alone, whatever folders it came with.
    let last = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let (stem, end) = last.rsplit_once('.').unwrap_or((last, ""));
    let end = match (safe(end, 8).to_lowercase(), kind) {
        (e, _) if !e.is_empty() => e,
        (_, Kind::Text) => "txt".into(),
        _ => safe(mime.rsplit('/').next().unwrap_or(""), 8),
    };
    let dir = crate::seen::out_dir(root);
    let dir = dir
        .real()
        .or_else(|_| std::path::absolute(&dir))
        .unwrap_or(dir);
    let digest = &crate::seen::sha256(bytes)[..16];
    Ok(dir.join(match safe(stem, 40) {
        s if s.is_empty() => format!("sent-{digest}.{end}"),
        s => format!("{s}-{digest}.{end}"),
    }))
}

/// Keys, for programs and people: no model reads them.
pub fn is_keys(name: &str) -> bool {
    let name = name.to_lowercase();
    name == ".env"
        || name
            .strip_prefix(".env.")
            .is_some_and(|e| !matches!(e, "example" | "sample" | "template" | "dist"))
}

/// Whether a path under the program's folder is one that is shown to
/// nobody: its keys, what the engine keeps of its runs, git's folder, and
/// the program itself.
pub(crate) fn is_private(rel: &Path) -> bool {
    crate::files::kept(rel)
        || rel.components().any(|c| match c {
            Component::Normal(n) => {
                let n = n.to_string_lossy();
                let n = n.split(':').next().filter(|_| cfg!(windows)).unwrap_or(&n);
                is_keys(n) || n.contains(".jsonl") || n.starts_with("board.json")
            }
            _ => false,
        })
}

/// The path with its `.` and `..` worked out, its links followed as far as
/// it exists.
fn real(p: &Path) -> PathBuf {
    if let Ok(p) = p.real() {
        return p;
    }
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            c => out.push(c),
        }
    }
    // What is not there yet is judged by the folder it would be in.
    match (out.parent().map(Path::real), out.file_name()) {
        (Some(Ok(dir)), Some(name)) => dir.join(name),
        _ => out,
    }
}

/// Whether this path is of a file the program may be handed: in its folder or
/// one its tools work in (`root:`), among those the engine made, or in a
/// folder of `LEASH_FILES`.
pub fn is_ours(path: &str, f: &File) -> bool {
    let root = f.root.as_deref().unwrap_or(Path::new("."));
    let works_in = f.tools.iter().filter_map(|e| e.root.as_deref());
    is_in(path, root, &works_in.map(Path::new).collect::<Vec<_>>())
}

fn is_in(path: &str, root: &Path, works_in: &[&Path]) -> bool {
    let root = root.real().unwrap_or(root.to_path_buf());
    let given = Path::new(path);
    // Read as the engine reads it: from where it was started if there is
    // such a file there, else from the program's folder.
    let found = if given.is_absolute() || given.is_file() {
        std::path::absolute(given).unwrap_or(given.to_path_buf())
    } else {
        root.join(given)
    };
    let found = real(&found);
    let out = crate::seen::out_dir(Some(&root));
    let out = out.parent().unwrap_or(&out);
    if found.starts_with(out.real().unwrap_or(out.to_path_buf())) {
        return !is_private(Path::new(found.file_name().unwrap_or_default()));
    }
    let let_in = std::env::var_os("LEASH_FILES").unwrap_or_default();
    let let_in = std::env::split_paths(&let_in).filter(|d| d.is_absolute());
    std::iter::once(root.clone())
        .chain(works_in.iter().map(|d| root.join(d)))
        .chain(let_in)
        .filter_map(|d| d.real().ok())
        .any(|d| found.strip_prefix(&d).is_ok_and(|rel| !is_private(rel)))
}

/// Whether this file may be handed to a caller: the engine made it, or it is in
/// one of these folders, named from the program's.
fn may_leave(path: &str, f: &File, folders: &[String]) -> bool {
    let root = f.root.as_deref().unwrap_or(Path::new("."));
    let at = real(&std::path::absolute(found(path, f)).unwrap_or_default());
    let made = crate::seen::out_dir(f.root.as_deref());
    let made = made.parent().unwrap_or(&made).to_path_buf();
    std::iter::once(made)
        .chain(folders.iter().map(|d| root.join(d)))
        .filter_map(|d| d.real().ok())
        .any(|d| at.strip_prefix(&d).is_ok_and(|rel| !is_private(rel)))
}

/// Where the engine finds a file by this path: from where it was started, else
/// from the program's folder.
pub fn found(path: &str, f: &File) -> PathBuf {
    let given = Path::new(path);
    if given.is_absolute() || given.is_file() {
        given.to_path_buf()
    } else {
        f.root.as_deref().unwrap_or(Path::new(".")).join(given)
    }
}

/// The files a run hands its caller, as its view (`endpoint::view`) names
/// them: each by a name of its own, and its path. Those of its result, by the
/// workflow's type, and those of what it shows or asks. Only what the engine
/// made, and what is in the folders its endpoint names (`files:`): a stranger's
/// words may have led an agent to hand in any other file of the program.
pub fn handed(
    f: &File,
    workflow: Option<&str>,
    view: &Value,
    folders: &[String],
) -> Vec<(String, String)> {
    let mut paths: Vec<String> = vec![];
    let mut take = |s: &str| {
        if !is_address(s)
            && !paths.iter().any(|p| p == s)
            && found(s, f).is_file()
            && may_leave(s, f, folders)
        {
            paths.push(s.to_string());
        }
    };
    let wf = workflow.and_then(|n| f.workflows.iter().find(|w| w.name == n));
    if let Some(wf) = wf.filter(|w| holds_a_file(&w.out_type, f)) {
        let _ = each_file(&view["result"], &wf.out_type, f, &mut |v, _| {
            v.as_str().into_iter().for_each(&mut take);
            Ok(Value::Null)
        });
    }
    let made = crate::seen::out_dir(f.root.as_deref());
    let made = made.real().unwrap_or(made);
    let shows = view["asks"].as_array().into_iter().flatten();
    for v in shows.map(|q| &q["context"]["show"]).chain([&view["shown"]]) {
        every_text(v, &mut |s| {
            if Path::new(s).starts_with(&made) {
                take(s);
            }
        });
    }
    let mut out: Vec<(String, String)> = vec![];
    for p in paths {
        let name = Path::new(&p)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let mut named = name.clone();
        let mut n = 2;
        while out.iter().any(|(x, _)| *x == named) {
            named = format!("{n}-{name}");
            n += 1;
        }
        out.push((named, p));
    }
    out
}

/// A file of a run, whole: its name, its media type and its bytes.
pub type Whole = (String, String, Vec<u8>);

/// The files a run gives (`endpoint::files`), whole: as many as one answer may
/// carry. The rest are fetched one by one.
pub fn whole(files: &[(String, String)], f: &File) -> Vec<Whole> {
    let mut left = MOST;
    let mut out = vec![];
    for (name, path) in files {
        let path = found(path, f);
        let weighs = std::fs::metadata(&path).map_or(u64::MAX, |m| m.len());
        if weighs > left as u64 {
            continue;
        }
        if let Ok(bytes) = std::fs::read(path) {
            left = left.saturating_sub(bytes.len());
            let (_, mime) = crate::seen::what(name, &bytes);
            out.push((name.clone(), mime, bytes));
        }
    }
    out
}

fn every_text(v: &Value, each: &mut dyn FnMut(&str)) {
    match v {
        Value::String(s) => each(s),
        Value::Array(all) => all.iter().for_each(|v| every_text(v, each)),
        Value::Object(m) => m.values().for_each(|v| every_text(v, each)),
        _ => {}
    }
}

/// The first file of a value that is not of the program, and that nobody the
/// program trusts named (`known`): what an agent handed in, or a service of
/// another machine answered.
pub fn misplaced(v: &Value, t: &Type, f: &File, known: &dyn Fn(&str) -> bool) -> Option<String> {
    if !holds_a_file(t, f) {
        return None;
    }
    let mut first = None;
    let _ = each_file(v, t, f, &mut |v, _| {
        if let Some(s) = v.as_str() {
            if first.is_none() && !is_address(s) && !is_ours(s, f) && !known(s) {
                first = Some(s.to_string());
            }
        }
        Ok(v.clone())
    });
    first
}

/// Whether two texts are one path. On Windows a model may well write
/// `C:/Users/ana/a.csv` for the `C:\Users\ana\a.csv` it was given.
pub fn same(a: &str, b: &str) -> bool {
    let plain = |s: &str| s.replace('\\', "/").to_lowercase();
    a == b || (cfg!(windows) && plain(a) == plain(b))
}

/// Whether this path is a value somewhere in `v`, whole.
pub fn says(v: &Value, path: &str) -> bool {
    match v {
        Value::String(s) => same(s, path),
        Value::Array(all) => all.iter().any(|v| says(v, path)),
        Value::Object(m) => m.values().any(|v| says(v, path)),
        _ => false,
    }
}

static SERVING: AtomicBool = AtomicBool::new(false);
static HERE: AtomicBool = AtomicBool::new(false);
static TAKING: AtomicBool = AtomicBool::new(false);

/// The caller is an assistant of this machine (`leash mcp`). Its model cannot
/// write out the bytes of a file, so it names one of the program's folder.
pub fn from_here() {
    HERE.store(true, Ordering::Relaxed);
}

pub fn is_from_here() -> bool {
    HERE.load(Ordering::Relaxed)
}

/// This process answers others for this program: `leash serve`.
pub fn a_server(f: &File) {
    SERVING.store(true, Ordering::Relaxed);
    // What a caller is asked for in the middle of a run may be a file too:
    // the types of the program say whether one is ever taken.
    let door = |w: &Workflow| !w.body.exposes.is_empty() || !w.body.routes.is_empty();
    let sends = f.workflows.iter().any(|w| {
        door(w)
            && (w.params.iter().any(|p| holds_a_file(&p.ty, f)) || asks_for_one(&w.body.steps, f))
    });
    if sends {
        TAKING.store(true, Ordering::Relaxed);
    }
}

fn asks_for_one(steps: &[Step], f: &File) -> bool {
    steps.iter().any(|s| {
        matches!(s, Step::Ask(a) if holds_a_file(&a.out_type, f))
            || s.blocks().iter().any(|b| asks_for_one(b, f))
    })
}

/// Whether a caller of this server may send a file: what it sends is then
/// allowed to weigh more.
pub fn are_taken() -> bool {
    TAKING.load(Ordering::Relaxed)
}

/// What a caller gives to begin a workflow, and the files to keep if it does.
pub fn inputs(f: &File, wf: &Workflow, given: &Value) -> Result<(Value, Parcel), String> {
    let mut parcel = Parcel::default();
    let mut out = given.clone();
    for p in &wf.params {
        if let Some(v) = given.get(&p.name) {
            out[&p.name] =
                received(v, &p.ty, f, &mut parcel).map_err(|m| format!("`{}`: {m}", p.name))?;
        }
    }
    Ok((out, parcel))
}

/// What a caller answers to a question of a run (`{ask, answer, value,
/// edits}`), and the files to keep if the answer is taken.
pub fn answer(f: &File, journal: &str, b: &Value) -> Result<(Value, Parcel), String> {
    let mut parcel = Parcel::default();
    let any = |v: &Value| v.is_object() || v.is_string() || v.is_array();
    let (Some(ask), true) = (b["ask"].as_str(), any(&b["value"]) || any(&b["edits"])) else {
        return Ok((b.clone(), parcel));
    };
    // Whether it is open still or was answered: the same answer sent twice is
    // read the same way both times.
    let text = crate::journal::text(journal).unwrap_or_default();
    let asked = text
        .lines()
        .filter(|l| l.contains("\"ask.waiting\""))
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .rfind(|e| e["kind"] == "ask.waiting" && e["data"]["id"] == ask);
    let mut out = b.clone();
    let wants = asked.and_then(|e| crate::endpoint::answer_type(f, &e["data"]["context"]));
    if let Some(ty) = wants {
        out["value"] = received(&b["value"], &ty, f, &mut parcel)?;
    }
    // A call let through as changed: its inputs are of the tool's types.
    if let Some(edits) = b["edits"].as_object() {
        let first: Option<Value> = text
            .lines()
            .next()
            .and_then(|l| serde_json::from_str(l).ok());
        let tool = first
            .as_ref()
            .and_then(|e| e["data"]["origin"]["queued"]["tool"].as_str())
            .and_then(|t| f.contract(t));
        for (k, v) in edits {
            let ty = tool.and_then(|t| t.inputs.iter().find(|(n, _)| n == k));
            if let Some((_, ty)) = ty {
                out["edits"][k] =
                    received(v, ty, f, &mut parcel).map_err(|m| format!("`{k}`: {m}"))?;
            }
        }
    }
    Ok((out, parcel))
}

/// Refuses, in a server, to read a file that is not the program's: a text of
/// a run may be anybody's. `named` says whether the application that began
/// the run named this very file. It does not say whether the file is there.
pub fn read_by_a_server(path: &str, f: &File, named: impl Fn(&str) -> bool) -> Result<(), String> {
    if !SERVING.load(Ordering::Relaxed) || is_address(path) || is_ours(path, f) || named(path) {
        return Ok(());
    }
    Err(not_ours(path))
}

fn not_ours(path: &str) -> String {
    format!(
        "`{path}` is not in the program's folder, nor a file the engine made: a server reads no other, since what names it may come from anybody. To let it, start it with `LEASH_FILES={}`",
        Path::new(path)
            .parent()
            .filter(|d| d.is_absolute())
            .map_or("/the/folder".into(), |d| d.display().to_string())
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_the_programs_is_told_from_what_is_not() {
        let dir = std::env::temp_dir().join(format!("leash-sent-{}", std::process::id()));
        let root = dir.join("app");
        std::fs::create_dir_all(root.join("docs")).unwrap();
        std::fs::create_dir_all(root.join("runs")).unwrap();
        std::fs::create_dir_all(root.join("out/files")).unwrap();
        std::fs::write(dir.join("secret.txt"), "x").unwrap();
        std::fs::write(root.join("docs/a.pdf"), "x").unwrap();
        std::fs::write(root.join(".env"), "K=1").unwrap();
        let ours = |p: &str| is_in(p, &root, &[]);
        let at = |p: &str| root.join(p).to_string_lossy().to_string();
        for p in [
            "docs/a.pdf",
            "docs/../docs/a.pdf",
            "docs/not-there.pdf",
            "out/files/x.png",
            ".env.example",
        ] {
            assert!(ours(p), "{p}");
            assert!(ours(&at(p)), "{p}");
        }
        for p in [
            "../secret.txt",
            "docs/../../secret.txt",
            ".env",
            "docs/.ENV",
            ".env.local",
            "main.leash",
            "runs/r1.jsonl",
            "runs/r1.jsonl.launch",
            "runs/board.json",
            ".git/config",
            "out/../.env",
        ] {
            assert!(!ours(p), "{p}");
            assert!(!ours(&at(p)), "{p}");
        }
        assert!(!ours("/etc/passwd"));
        // Beside the program, where its tools were said to work.
        assert!(is_in("../secret.txt", &root, &[Path::new("..")]));
        assert!(!is_in(".env", &root, &[Path::new("..")]));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.join("secret.txt"), root.join("docs/link.txt")).unwrap();
            assert!(!ours("docs/link.txt"));
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
