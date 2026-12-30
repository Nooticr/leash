//! What keeps events from flooding a program: signals gathered into one run,
//! a cap on the runs an hour, a condition that skips a signal before any
//! model is asked, and what a `watch` has seen.
//!
//! A listener that says `gather 2m` does not begin a run for each signal. The
//! signals are kept in the inbox (the folder `signals/` beside the journals);
//! once the first of them has waited its window, a **batch** is made of all
//! that are waiting, and one run is begun with the list. A batch is a file,
//! written whole and once (`signals/batches/<run id>.json`) before the run is
//! begun, and the run's id is made from the batch: a process that dies between
//! the two begins the run the next time anyone looks, and a batch is never
//! made twice for one signal. What is in no batch of a workflow and not skipped
//! is what waits; `at most 6 per hour` counts the batches of the last hour,
//! and what arrives over it waits for the next. `gather 1d until x.len >= 100`
//! makes the batch before the window is over, of the first of them that the
//! condition holds for.
//!
//! A listener that says `urgent e when ...` makes a batch of one for each
//! signal the condition holds for, as soon as anyone looks: it waits for no
//! window, is not counted by `at most`, and is never in another batch.
//!
//! A listener of several, `on signal order_placed and order_paid where ...`,
//! makes a batch of one of each that belong together, as soon as the last of
//! them is there; what has not met its others yet is what waits.
//!
//! Who looks: `leash serve` every few seconds, `leash tick` when asked, and
//! `leash emit` after it has kept a signal. A signal waits at most a day to be
//! gathered.

use crate::ast::{Expr, File, Listen, Type, Workflow};
use crate::inbox::{FileInbox, Inbox, Signal};
use crate::runtime::Spawn;
use crate::Program;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// A signal that has waited longer than this is not gathered any more.
pub const HORIZON_MS: u64 = 86_400_000;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn hash_of(v: &Value) -> String {
    use sha2::{Digest, Sha256};
    hex(&Sha256::digest(v.to_string().as_bytes())[..8])
}

fn plain(t: &str) -> String {
    t.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}

/// Whether a listener's `urgent` condition holds for this signal: read as
/// `skip` is, with the signal and the program's own values only.
pub fn urgent(
    file: &File,
    bound: &str,
    cond: &Expr,
    src: &str,
    s: &Signal,
) -> Result<bool, String> {
    match crate::testing::eval_in(file, cond, &bound_to(file, bound, s, false)) {
        Ok(Value::Bool(b)) => Ok(b),
        Ok(v) => Err(format!(
            "`urgent {bound} when {src}` is {v}, not true or false"
        )),
        Err(m) => Err(format!("`urgent {bound} when {src}`: {m}")),
    }
}

/// The batches of a workflow made in the last hour that `at most` counts:
/// not those an urgent signal made.
fn counted(runs: &Path, workflow: &str, now: u64) -> Result<usize, String> {
    Ok(batches_of(runs, workflow)?
        .iter()
        .filter(|(_, b)| b["urgent"] != true)
        .filter(|(_, b)| b["at"].as_u64().unwrap_or(0) + 3_600_000 > now)
        .count())
}

/// How many of those that wait are enough for a run, by the listener's
/// `until`: the first so many that it holds for, whoever looks and whenever.
fn enough(
    file: &File,
    w: &Workflow,
    l: &Listen,
    pending: &[Signal],
) -> Result<Option<usize>, String> {
    let (Some((cond, src)), Some(p)) = (&l.enough, w.params.first()) else {
        return Ok(None);
    };
    let least = at_least(cond, &p.name).max(1);
    if pending.len() < least {
        return Ok(None);
    }
    let values: Vec<Value> = pending.iter().map(|s| s.value.clone()).collect();
    let with = |s: &Signal| crate::attributes::record(file, &s.name, &s.brief(), false);
    let with: Vec<Value> = pending.iter().map(with).collect();
    for n in least..=pending.len() {
        let names = json!({ p.name.as_str(): values[..n],
                            crate::attributes::key(&p.name): with[..n] });
        match crate::testing::eval_in(file, cond, &names) {
            Ok(Value::Bool(true)) => return Ok(Some(n)),
            Ok(Value::Bool(false)) => {}
            Ok(v) => {
                return Err(format!(
                    "`gather ... until {src}` is {v}, not true or false"
                ))
            }
            Err(m) => return Err(format!("`gather ... until {src}`: {m}")),
        }
    }
    Ok(None)
}

/// The number that `x.len >= 100` asks for, where a condition is that or needs
/// it: fewer need not be asked about.
fn at_least(cond: &Expr, name: &str) -> usize {
    let len = |e: &Expr| matches!(e, Expr::Field(of, f) if f == "len" && matches!(&**of, Expr::Var(v) if v == name));
    let whole = |v: &Value| {
        v.as_u64()
            .map_or(0, |n| usize::try_from(n).unwrap_or(usize::MAX))
    };
    match cond {
        Expr::Binary(a, op, b) if *op == "&&" => at_least(a, name).max(at_least(b, name)),
        Expr::Binary(a, op, b) if len(a) => match (&**b, *op) {
            (Expr::Lit(n), ">=" | "==") => whole(n),
            (Expr::Lit(n), ">") => whole(n).saturating_add(1),
            _ => 0,
        },
        _ => 0,
    }
}

/// What a condition on a signal reads: the signal under the name it is given
/// there, and what came with it.
pub(crate) fn bound_to(file: &File, bound: &str, s: &Signal, urgent: bool) -> Value {
    let with = crate::attributes::record(file, &s.name, &s.brief(), urgent);
    json!({ bound: s.value, crate::attributes::key(bound): with })
}

/// Whether a listener's `skip` condition holds for this signal. Read with
/// the signal and the program's own values only: nothing is asked of a model,
/// a tool or a person.
pub fn skips(file: &File, bound: &str, cond: &Expr, src: &str, s: &Signal) -> Result<bool, String> {
    match crate::testing::eval_in(file, cond, &bound_to(file, bound, s, false)) {
        Ok(Value::Bool(b)) => Ok(b),
        Ok(v) => Err(format!(
            "`skip {bound} when {src}` is {v}, not true or false"
        )),
        Err(m) => Err(format!("`skip {bound} when {src}`: {m}")),
    }
}

// ---------------------------------------------------------------- watch

/// What the `watch` workflows have seen: for each, the key of every item and
/// a hash of what it held. Kept between runs, and only added to.
pub trait Seen: Send + Sync {
    fn get(&self, name: &str) -> Result<Option<BTreeMap<String, String>>, String>;
    fn put(&self, name: &str, items: &BTreeMap<String, String>) -> Result<(), String>;
}

impl<T: Seen + ?Sized> Seen for std::sync::Arc<T> {
    fn get(&self, name: &str) -> Result<Option<BTreeMap<String, String>>, String> {
        (**self).get(name)
    }
    fn put(&self, name: &str, items: &BTreeMap<String, String>) -> Result<(), String> {
        (**self).put(name, items)
    }
}

#[derive(Default)]
pub struct MemorySeen(Mutex<BTreeMap<String, BTreeMap<String, String>>>);

impl MemorySeen {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Seen for MemorySeen {
    fn get(&self, name: &str) -> Result<Option<BTreeMap<String, String>>, String> {
        Ok(self
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(name)
            .cloned())
    }
    fn put(&self, name: &str, items: &BTreeMap<String, String>) -> Result<(), String> {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(name.to_string(), items.clone());
        Ok(())
    }
}

/// In a folder (`watch/<workflow>.json`), written whole and renamed into
/// place.
pub struct FileSeen(pub PathBuf);

impl FileSeen {
    /// Beside a run's journal.
    pub fn beside(journal: &str) -> FileSeen {
        let dir = Path::new(journal)
            .parent()
            .filter(|d| !d.as_os_str().is_empty())
            .map(|d| d.to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."));
        FileSeen(dir.join("watch"))
    }
}

impl Seen for FileSeen {
    fn get(&self, name: &str) -> Result<Option<BTreeMap<String, String>>, String> {
        let path = self.0.join(format!("{}.json", plain(name)));
        match std::fs::read_to_string(&path) {
            Ok(t) => serde_json::from_str(&t)
                .map(Some)
                .map_err(|e| format!("{}: {e}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }
    fn put(&self, name: &str, items: &BTreeMap<String, String>) -> Result<(), String> {
        crate::private::create_dir_all(&self.0)
            .map_err(|e| format!("{}: {e}", self.0.display()))?;
        let path = self.0.join(format!("{}.json", plain(name)));
        let tmp = self
            .0
            .join(format!(".{}.{}.tmp", plain(name), std::process::id()));
        crate::private::write(&tmp, serde_json::to_string(items).unwrap_or_default())
            .map_err(|e| format!("{}: {e}", tmp.display()))?;
        crate::durable::rename(&tmp, &path).map_err(|e| format!("{}: {e}", path.display()))
    }
}

// --------------------------------------------------------------- gather

/// The gathering listeners of the program: the workflow and what it says.
pub fn gatherers(file: &File) -> Vec<(&Workflow, &Listen)> {
    file.workflows
        .iter()
        .flat_map(|w| w.body.listens.iter().map(move |l| (w, l)))
        .filter(|(_, l)| l.gathers())
        .collect()
}

/// Whether one of them may begin a run before its window is over.
pub fn hurries(file: &File) -> bool {
    let soon = |l: &Listen| l.enough.is_some() || l.urgent.is_some();
    gatherers(file).iter().any(|(_, l)| soon(l))
}

fn batches_dir(runs: &Path) -> PathBuf {
    runs.join("signals").join("batches")
}

fn skipped_dir(runs: &Path) -> PathBuf {
    runs.join("signals").join("skipped")
}

/// The batches made for a workflow: (file, ids, made at).
///
/// An error where they cannot be read: what they hold is not to be gathered
/// a second time.
fn batches_of(runs: &Path, workflow: &str) -> Result<Vec<(PathBuf, Value)>, String> {
    let folder = batches_dir(runs);
    let said = |e: std::io::Error| format!("{}: {e}", folder.display());
    let dir = match std::fs::read_dir(&folder) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        dir => dir.map_err(said)?,
    };
    let mut out = vec![];
    for e in dir {
        let path = e.map_err(said)?.path();
        if path.extension().is_none_or(|x| x != "json") {
            continue;
        }
        let text = crate::journal::text_if_any(&path)?;
        let v = text.and_then(|t| serde_json::from_str::<Value>(&t).ok());
        if let Some(v) = v.filter(|v| v["workflow"] == workflow) {
            out.push((path, v));
        }
    }
    Ok(out)
}

/// Writes a file whole, and only if there is none by that name.
fn create_once(path: &Path, text: &str) -> Result<bool, String> {
    let dir = path.parent().unwrap_or(Path::new("."));
    crate::private::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let tmp = dir.join(format!(
        ".{}.{}.tmp",
        std::process::id(),
        N.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
    ));
    crate::private::write(&tmp, text).map_err(|e| format!("{}: {e}", tmp.display()))?;
    let linked = crate::durable::link(&tmp, path);
    let _ = std::fs::remove_file(&tmp);
    match linked {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// What waits for each gathering listener, as it stands at `now`: the signals
/// that are in no batch of its workflow and were not skipped. Skipped ones are
/// marked on the way.
fn waiting(
    program: &Program,
    runs: &Path,
    w: &Workflow,
    l: &Listen,
    now: u64,
) -> Result<Vec<Signal>, String> {
    let inbox = FileInbox(runs.join("signals"));
    let mut all = inbox.list(
        &l.signal,
        now.saturating_sub(HORIZON_MS),
        now,
        &HashSet::new(),
    )?;
    let batched: HashSet<String> = batches_of(runs, &w.name)?
        .iter()
        .flat_map(|(_, b)| b["ids"].as_array().cloned().unwrap_or_default())
        .filter_map(|i| i.as_str().map(String::from))
        .collect();
    all.retain(|s| !batched.contains(&s.id) && !s.gone(now));
    let mut keep = vec![];
    for s in all {
        let mark = skipped_dir(runs).join(format!("{}.{}", plain(&w.name), hash_of(&json!(s.id))));
        if mark.exists() {
            continue;
        }
        if let Some((bound, cond, src)) = &l.skip {
            if skips(&program.file, bound, cond, src, &s)? {
                create_once(&mark, &s.id)?;
                continue;
            }
        }
        keep.push(s);
    }
    Ok(keep)
}

/// Two signals that a `where` holds to be the same: `p.order == o.id`, each
/// side a path from one of them to a text or a whole number.
struct Same {
    a: (usize, Vec<String>),
    b: (usize, Vec<String>),
}

/// Those of a condition whose parts must all hold. `names`: what each signal
/// is called there, and its type.
fn sames(file: &File, names: &[(&str, &Type)], cond: &Expr, out: &mut Vec<Same>) {
    let Expr::Binary(x, op, y) = cond else { return };
    if *op == "&&" {
        sames(file, names, x, out);
        sames(file, names, y, out);
        return;
    }
    if *op != "==" {
        return;
    }
    if let (Some((a, s)), Some((b, t))) = (path(file, names, x), path(file, names, y)) {
        // What reads alike is alike only where the two are of one type.
        if a.0 != b.0 && s == t && matches!(s, Type::Text | Type::Int) {
            out.push(Same { a, b });
        }
    }
}

/// `o.customer.id`: which signal it starts from, the fields it goes through,
/// and the type it ends at.
fn path(file: &File, names: &[(&str, &Type)], e: &Expr) -> Option<((usize, Vec<String>), Type)> {
    match e {
        Expr::Var(name) => {
            let i = names.iter().position(|(n, _)| n == name)?;
            Some(((i, vec![]), names[i].1.clone()))
        }
        Expr::Field(of, name) => {
            let ((i, mut at), ty) = path(file, names, of)?;
            let fields = crate::expr::fields_of(&ty, file)?;
            let (_, ty) = fields.iter().find(|(n, _)| n == name)?;
            at.push(name.clone());
            Some(((i, at), ty.clone()))
        }
        _ => None,
    }
}

/// Whether the inputs belong together, by the listener's `where`.
fn together(file: &File, w: &Workflow, l: &Listen, of: &[&Signal]) -> Result<bool, String> {
    let Some((cond, src)) = &l.joins else {
        return Ok(true);
    };
    let mut names = serde_json::Map::new();
    for (p, s) in w.params.iter().zip(of) {
        if let Value::Object(more) = bound_to(file, &p.name, s, false) {
            names.extend(more);
        }
    }
    match crate::testing::eval_in(file, cond, &Value::Object(names)) {
        Ok(Value::Bool(b)) => Ok(b),
        Ok(v) => Err(format!("`where {src}` is {v}, not true or false")),
        Err(m) => Err(format!("`where {src}`: {m}")),
    }
}

/// `on signal a and b`: one of each that belong together, for as many runs as
/// there are. `waiting` holds those of each signal, the first that came first:
/// each of the first signal is given the earliest of the others that fit it,
/// and none is given twice.
pub fn joined(
    file: &File,
    w: &Workflow,
    l: &Listen,
    waiting: &[Vec<Signal>],
) -> Result<Vec<Vec<Signal>>, String> {
    let names: Vec<(&str, &Type)> = (w.params.iter().zip(waiting))
        .map(|(p, _)| (p.name.as_str(), &p.ty))
        .collect();
    let within = l.within.as_deref().and_then(crate::expr::duration_ms);
    let mut fits = |of: &[&Signal]| {
        let (first, last) = (
            of.iter().map(|s| s.at).min().unwrap_or(0),
            of.iter().map(|s| s.at).max().unwrap_or(0),
        );
        if within.is_some_and(|ms| last - first > ms as u64) {
            return Ok(false);
        }
        together(file, w, l, of)
    };
    let cond = l.joins.as_ref().map(|(cond, _)| cond);
    matched(file, &names, cond, waiting, &mut fits)
}

/// One of each that `fits` holds to belong together, as often as there are: each of the first signal is given the earliest of
/// the others that fit it, and none is given twice. What `cond` says to be
/// the same is looked up, and not compared one by one.
pub(crate) fn matched(
    file: &File,
    names: &[(&str, &Type)],
    cond: Option<&Expr>,
    waiting: &[Vec<Signal>],
    fits: &mut dyn FnMut(&[&Signal]) -> Result<bool, String>,
) -> Result<Vec<Vec<Signal>>, String> {
    let mut same = vec![];
    if let Some(cond) = cond {
        sames(file, names, cond, &mut same);
    }
    let read = |s: &Signal, at: &[String]| -> String {
        let v = at.iter().fold(&s.value, |v, k| &v[k.as_str()]);
        v.to_string()
    };
    // For each signal but the first: by what it is found, where an earlier
    // one says it, and those that have each value.
    type Found = ((usize, Vec<String>), BTreeMap<String, Vec<usize>>);
    let found: Vec<Option<Found>> = (0..waiting.len())
        .map(|k| {
            let (mine, theirs) = same.iter().find_map(|s| match (s.a.0, s.b.0) {
                (a, b) if a == k && b < k => Some((&s.a.1, &s.b)),
                (a, b) if b == k && a < k => Some((&s.b.1, &s.a)),
                _ => None,
            })?;
            let mut by: BTreeMap<String, Vec<usize>> = BTreeMap::new();
            for (n, s) in waiting[k].iter().enumerate() {
                by.entry(read(s, mine)).or_default().push(n);
            }
            Some((theirs.clone(), by))
        })
        .collect();
    struct Search<'s> {
        waiting: &'s [Vec<Signal>],
        found: &'s [Option<Found>],
        used: Vec<HashSet<usize>>,
        read: &'s dyn Fn(&Signal, &[String]) -> String,
        fits: &'s mut dyn FnMut(&[&Signal]) -> Result<bool, String>,
    }
    impl<'s> Search<'s> {
        fn go(&mut self, with: &mut Vec<usize>) -> Result<bool, String> {
            let k = with.len();
            if k == self.waiting.len() {
                let waiting = self.waiting;
                let of = with.iter().enumerate();
                let of: Vec<&Signal> = of.map(|(i, n)| &waiting[i][*n]).collect();
                return (self.fits)(&of);
            }
            let all: Vec<usize> = match &self.found[k] {
                Some(((i, at), by)) => {
                    let key = (self.read)(&self.waiting[*i][with[*i]], at);
                    by.get(&key).cloned().unwrap_or_default()
                }
                None => (0..self.waiting[k].len()).collect(),
            };
            for n in all {
                if self.used[k].contains(&n) {
                    continue;
                }
                with.push(n);
                if self.go(with)? {
                    return Ok(true);
                }
                with.pop();
            }
            Ok(false)
        }
    }
    let mut search = Search {
        waiting,
        found: &found,
        used: vec![HashSet::new(); waiting.len()],
        read: &read,
        fits,
    };
    let mut out = vec![];
    for n in 0..waiting.first().map_or(0, Vec::len) {
        let mut with = vec![n];
        if search.go(&mut with)? {
            for (k, n) in with.iter().enumerate() {
                search.used[k].insert(*n);
            }
            let of = with.iter().enumerate();
            out.push(of.map(|(k, n)| waiting[k][*n].clone()).collect());
        }
    }
    Ok(out)
}

/// The signals that no run of a listener of several was given yet, of each.
fn apart(
    file: &File,
    runs: &Path,
    w: &Workflow,
    l: &Listen,
    now: u64,
) -> Result<Vec<Vec<Signal>>, String> {
    let given: HashSet<String> = batches_of(runs, &w.name)?
        .iter()
        .flat_map(|(_, b)| b["ids"].as_array().cloned().unwrap_or_default())
        .filter_map(|i| i.as_str().map(String::from))
        .collect();
    let inbox = FileInbox(runs.join("signals"));
    l.signals()
        .map(|name| {
            let kept = file.signal(name).map_or(0, |s| s.kept_ms());
            let mut all = inbox.list(name, now.saturating_sub(kept), now, &given)?;
            all.retain(|s| !s.gone(now));
            Ok(all)
        })
        .collect()
}

/// The batches of a listener of several that can be made now are: the run of
/// each. Two processes that look at once make each of them once.
pub fn join(
    file: &File,
    runs: &Path,
    w: &Workflow,
    l: &Listen,
    now: u64,
) -> Result<Vec<Spawn>, String> {
    if l.and.is_empty() {
        return Ok(vec![]);
    }
    let dir = batches_dir(runs);
    crate::private::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let _turn = crate::others::Turn::at(dir.join(format!(".{}.lock", plain(&w.name))))?;
    let mut out = vec![];
    for of in joined(file, w, l, &apart(file, runs, w, l, now)?)? {
        let ids: Vec<&str> = of.iter().map(|s| s.id.as_str()).collect();
        let id = format!("joined-{}-{}", plain(&w.name), hash_of(&json!(ids)));
        let inputs: serde_json::Map<String, Value> = (w.params.iter().zip(&of))
            .map(|(p, s)| (p.name.clone(), s.value.clone()))
            .collect();
        let briefs: Vec<Value> = (of.iter())
            .map(|s| {
                let mut b = s.brief();
                b["signal"] = json!(s.name);
                b
            })
            .collect();
        let batch = json!({
            "id": id, "workflow": w.name, "role": l.role, "signal": l.signal,
            "ids": ids, "at": now, "inputs": inputs,
            "origin": {"signal": l.signals().collect::<Vec<_>>().join(" and "), "from": "joined",
                       "signals": briefs},
        });
        create_once(&dir.join(format!("{id}.json")), &batch.to_string())?;
        out.push(spawn_of(&batch));
    }
    Ok(out)
}

/// The run of a batch.
fn spawn_of(b: &Value) -> Spawn {
    Spawn {
        id: b["id"].as_str().unwrap_or("").to_string(),
        workflow: b["workflow"].as_str().unwrap_or("").to_string(),
        inputs: b["inputs"].clone(),
        context: json!({}),
        role: b["role"].as_str().unwrap_or("").to_string(),
        origin: b["origin"].clone(),
    }
}

/// One look: the batches that are due are made, and every batch whose run has
/// not begun is begun. `begin` is given each run to begin (the server starts a
/// thread, the command line a process); it is told of a run that may be begun
/// already and must then begin nothing twice. Returns the ids of the runs it
/// was asked to begin.
pub fn tick(
    program: &Program,
    runs: &Path,
    now: u64,
    begin: &dyn Fn(&Spawn) -> Result<(), String>,
) -> Result<Vec<String>, String> {
    let mut asked = vec![];
    for (w, l) in gatherers(&program.file) {
        join(&program.file, runs, w, l, now)?;
        let window =
            crate::expr::duration_ms(l.gather.as_deref().unwrap_or("0s")).unwrap_or(0) as u64;
        let mut pending = match l.and.is_empty() {
            true => waiting(program, runs, w, l, now)?,
            false => vec![],
        };
        // One look at a time makes batches: what waits is read again, now
        // that nobody else takes of it.
        let mut turn = None;
        if !pending.is_empty() {
            let dir = batches_dir(runs);
            crate::private::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            let lock = dir.join(format!(".{}.lock", plain(&w.name)));
            turn = Some(crate::others::Turn::at(lock)?);
            pending = waiting(program, runs, w, l, now)?;
        }
        // An urgent signal is a batch of its own, made now, named by the
        // signal: it waits for no window and no `at most`, and it is never
        // in a batch of the others, which are made from what is left.
        if let Some((bound, cond, src)) = &l.urgent {
            let mut rest = vec![];
            for s in pending {
                if !urgent(&program.file, bound, cond, src, &s)? {
                    rest.push(s);
                    continue;
                }
                let id = format!("urgent-{}-{}", plain(&w.name), hash_of(&json!(s.id)));
                let batch = json!({
                    "id": id, "workflow": w.name, "role": l.role, "signal": l.signal,
                    "ids": [s.id], "at": now, "urgent": true,
                    "inputs": {w.params[0].name.clone(): [s.value]},
                    "origin": {"signal": l.signal, "from": "urgent", "gathered": 1,
                               "first": s.at, "last": s.at, "urgent": src,
                               "signals": [s.brief()]},
                });
                create_once(
                    &batches_dir(runs).join(format!("{id}.json")),
                    &batch.to_string(),
                )?;
            }
            pending = rest;
        }
        while let Some(first) = pending.first() {
            let due = first.at + window <= now;
            let made = counted(runs, &w.name, now)? as i64;
            let room = l.cap.is_none_or(|cap| made < cap);
            let enough = match room {
                true => enough(&program.file, w, l, &pending)?,
                false => None,
            };
            if !room || !(due || enough.is_some()) {
                break;
            }
            let rest = pending.split_off(enough.unwrap_or(pending.len()));
            if let Some(first) = pending.first() {
                let id = format!("gather-{}-{}", plain(&w.name), hash_of(&json!(first.id)));
                let ids: Vec<&str> = pending.iter().map(|s| s.id.as_str()).collect();
                let values: Vec<&Value> = pending.iter().map(|s| &s.value).collect();
                let mut batch = json!({
                    "id": id, "workflow": w.name, "role": l.role, "signal": l.signal,
                    "ids": ids, "at": now,
                    "inputs": {w.params[0].name.clone(): values},
                    "origin": {"signal": l.signal, "from": "gather", "gathered": pending.len(),
                               "first": first.at, "last": pending.last().map(|s| s.at),
                               "signals": pending.iter().map(Signal::brief).collect::<Vec<_>>()},
                });
                if let (Some(_), Some((_, src))) = (enough, &l.enough) {
                    batch["origin"]["until"] = json!(src);
                }
                create_once(
                    &batches_dir(runs).join(format!("{id}.json")),
                    &batch.to_string(),
                )?;
            }
            pending = rest;
        }
        drop(turn);
        // Every batch of the workflow whose run has not begun, begins, in the
        // order they were made and their first signals came.
        let mut made = batches_of(runs, &w.name)?;
        made.sort_by_key(|(_, b)| (b["at"].as_u64(), b["origin"]["first"].as_u64()));
        for (path, b) in made {
            let at = b["at"].as_u64().unwrap_or(0);
            // As long as the longest of them.
            let kept = l.signals().filter_map(|s| program.file.signal(s));
            let kept = kept.map(|s| s.kept_ms()).max();
            // Remembered for as long as what it holds may be there, so that
            // it is not gathered again.
            if at + kept.unwrap_or(crate::inbox::KEPT_MS) < now {
                let _ = std::fs::remove_file(&path);
                continue;
            }
            let id = b["id"].as_str().unwrap_or("").to_string();
            let journal = runs.join(format!("{id}.jsonl"));
            if id.is_empty() || std::fs::metadata(&journal).is_ok_and(|m| m.len() > 0) {
                continue;
            }
            begin(&spawn_of(&b))?;
            asked.push(id);
        }
    }
    Ok(asked)
}

/// For `leash status` and the server: what each gathering listener holds
/// back now.
pub fn held(program: &Program, runs: &Path, now: u64) -> Vec<Value> {
    gatherers(&program.file)
        .into_iter()
        .filter_map(|(w, l)| {
            if !l.and.is_empty() {
                let apart = apart(&program.file, runs, w, l, now).ok()?;
                let first = apart.iter().filter_map(|a| a.first().map(|s| s.at)).min();
                let each: serde_json::Map<String, Value> = (l.signals().zip(&apart))
                    .map(|(s, a)| (s.to_string(), json!(a.len())))
                    .collect();
                return Some(json!({
                    "workflow": w.name, "signal": l.said(), "since": first,
                    "waiting": apart.iter().map(Vec::len).sum::<usize>(), "waiting_of": each,
                }));
            }
            let pending = waiting(program, runs, w, l, now).ok()?;
            let made = counted(runs, &w.name, now).ok()?;
            let urgent = batches_of(runs, &w.name)
                .ok()?
                .iter()
                .filter(|(_, b)| b["urgent"] == true)
                .filter(|(_, b)| b["at"].as_u64().unwrap_or(0) + 3_600_000 > now)
                .count();
            let mut v = json!({
                "workflow": w.name, "signal": l.signal, "waiting": pending.len(),
                "since": pending.first().map(|s| s.at),
                "runs_last_hour": made, "at_most_per_hour": l.cap,
            });
            if let Some((_, src)) = &l.enough {
                v["until"] = json!(src);
            }
            if let Some((_, _, src)) = &l.urgent {
                v["urgent_when"] = json!(src);
                v["urgent_last_hour"] = json!(urgent);
            }
            Some(v)
        })
        .collect()
}
