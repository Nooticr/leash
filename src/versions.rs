//! The versions of a program that runs began on, kept by the engine so that a
//! run finishes on the program it started on.
//!
//! A run may wait for days. The program may be edited meanwhile and the server
//! restarted. The plan of a run is fixed before it begins, so the run has to
//! go on under the files it began with: the engine keeps them, beside the
//! journals, in `.versions/<plan>/`:
//!
//! ```text
//! runs/
//!   r1.jsonl
//!   .versions/
//!     3fa9…/            the plan: a hash of the program's words and texts
//!       version.json    its files with a checksum each, and when it was kept
//!       tree/           the program's files, laid out as they were
//!         main.leash
//!         prompts/brief.md
//!         skills/refunds/SKILL.md
//!         tools.lock
//!         models.lock
//! ```
//!
//! A version is kept the first time a run is played on it. It is read back as
//! any program is (the same compiler, the same checks), from its own copy of
//! the files, and held to its checksums: a copy that was touched is refused.
//! What a version holds is what the program is: its `.leash` files, the texts
//! they import, and its locks. The data it works on (the files its tools read
//! and write) stay where they are.

use crate::real::Real as _;
use crate::Program;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The folder, beside the journals, where versions are kept.
pub const DIR: &str = ".versions";
const MANIFEST: &str = "version.json";
const TREE: &str = "tree";

/// The locks: they are part of a version, and are kept as they were last
/// played with.
const LOCKS: [&str; 3] = ["tools.lock", crate::hub::LOCK, crate::knowledge::LOCK];

/// Where the versions of the runs beside `journal` are kept.
pub fn store_of(journal: &str) -> PathBuf {
    let dir = Path::new(journal)
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    dir.join(DIR)
}

fn sha(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// A path inside a program, as it is written inside its folder.
pub(crate) fn relative(root: &Path, file: &Path) -> Option<String> {
    let canon = file.real().ok()?;
    let rel = canon.strip_prefix(root).ok()?;
    Some(
        rel.components()
            .map(|c| c.as_os_str().to_string_lossy().to_string())
            .collect::<Vec<_>>()
            .join("/"),
    )
}

/// Every file the program is made of, by its path inside its folder: the
/// `.leash` files it read, the texts they import, and the files of its skills.
fn members(program: &Program) -> Result<Vec<String>, String> {
    let root = program
        .root
        .real()
        .map_err(|e| format!("{}: {e}", program.root.display()))?;
    // A package's files are kept with the package, whole (`build`).
    let own: Vec<String> = program
        .files
        .iter()
        .filter(|f| {
            let canon = Path::new(f).real().unwrap_or_else(|_| PathBuf::from(f));
            !program
                .file
                .packages_used
                .iter()
                .any(|p| canon.starts_with(&p.dir))
        })
        .cloned()
        .collect();
    let mut all = files_of(&root, &own)?;
    // The skills' folders: every file of each is part of the program.
    for skill in program.file.skills.iter().filter(|s| s.package.is_none()) {
        for f in &skill.files {
            let rel = format!("{}/{}", skill.path, f.path);
            if !all.contains(&rel) {
                all.push(rel);
            }
        }
    }
    // The knowledge's files, too.
    for k in &program.file.knowledge {
        for f in &k.files {
            if !all.contains(&f.path) {
                all.push(f.path.clone());
            }
        }
    }
    Ok(all)
}

/// The same for any program: the files it read (as they were shown) and
/// the texts they import, by their path inside its folder.
pub(crate) fn files_of(root: &Path, files: &[String]) -> Result<Vec<String>, String> {
    let mut all: Vec<String> = vec![];
    let _documents = crate::documents::of(root)?;
    for shown in files {
        let path = Path::new(shown);
        let rel = relative(root, path)
            .ok_or_else(|| format!("{shown}: is not inside the program's folder"))?;
        if !all.contains(&rel) {
            all.push(rel);
        }
        // The texts it imports: `import "prompts/brief.md" as brief`.
        let text = crate::read_source(path).map_err(|e| format!("{shown}: {e}"))?;
        let Ok(toks) = crate::lexer::lex(&text) else {
            continue;
        };
        // The schemas its types are read from (`type Pet from "pet.json"`).
        let dir = path.parent().unwrap_or(Path::new("."));
        let read = crate::openapi::held::written_out(&text, dir, root)
            .map_err(|(line, why)| format!("{shown}:{line}: {why}"))?;
        for (file, _) in &read.files {
            let rel = relative(root, file).filter(|r| !all.contains(r));
            all.extend(rel);
        }
        for w in toks.windows(3) {
            use crate::lexer::Tok;
            // The document of a service whose operations its tools name.
            if let (Tok::Ident(i), Tok::Sym(":"), Tok::Str(p)) = (&w[0].tok, &w[1].tok, &w[2].tok) {
                let p = p.replace([crate::lexer::OPEN, crate::lexer::CLOSE], "");
                if i == "openapi" && dir.join(&p).is_file() {
                    let rel = relative(root, &dir.join(&p)).filter(|r| !all.contains(r));
                    all.extend(rel);
                }
            }
            // The certificates it shows or believes (`tls bank { … }`).
            if let (Tok::Ident(i), Tok::Sym(":"), Tok::Str(p)) = (&w[0].tok, &w[1].tok, &w[2].tok) {
                if matches!(i.as_str(), "cert" | "ca") && dir.join(p).is_file() {
                    let rel = relative(root, &dir.join(p)).filter(|r| !all.contains(r));
                    all.extend(rel);
                }
            }
            // What the document of a broker says, with the files it names.
            if let (Tok::Ident(i), Tok::Sym(":"), Tok::Str(p)) = (&w[0].tok, &w[1].tok, &w[2].tok) {
                let p = p.replace([crate::lexer::OPEN, crate::lexer::CLOSE], "");
                if i == "asyncapi" && dir.join(&p).is_file() {
                    let its = crate::asyncapi::files(&p, dir, root);
                    all.extend(its.iter().filter_map(|f| relative(root, f)));
                }
            }
            // What a gRPC service says of itself, with what that imports.
            if let (Tok::Ident(i), Tok::Sym(":"), Tok::Str(p)) = (&w[0].tok, &w[1].tok, &w[2].tok) {
                let p = p.replace([crate::lexer::OPEN, crate::lexer::CLOSE], "");
                if i == "proto" && p.ends_with(".proto") && dir.join(&p).is_file() {
                    let read = crate::proto::read(&p, dir, root)
                        .map_err(|why| format!("{shown}:{}: {why}", w[0].line))?;
                    for (file, _) in &read.files {
                        let rel = relative(root, file).filter(|r| !all.contains(r));
                        all.extend(rel);
                    }
                }
            }
            if let (Tok::Ident(i), Tok::Str(p), Tok::Ident(a)) = (&w[0].tok, &w[1].tok, &w[2].tok) {
                if i != "import" || a != "as" {
                    continue;
                }
                let p = p.replace([crate::lexer::OPEN, crate::lexer::CLOSE], "");
                if p.ends_with(".leash") {
                    continue;
                }
                let target = path.parent().unwrap_or(Path::new(".")).join(&p);
                if let Some(rel) = relative(root, &target) {
                    if !all.contains(&rel) {
                        all.push(rel);
                    }
                }
            }
        }
    }
    // What it names by an address, with the lock that holds them.
    all.extend(crate::documents::files(root)?);
    let mut met = std::collections::HashSet::new();
    all.retain(|f| met.insert(f.clone()));
    Ok(all)
}

fn lock_bytes(root: &Path, name: &str) -> Option<Vec<u8>> {
    std::fs::read(root.join(name)).ok()
}

/// What `keep` found and did.
#[derive(Debug, PartialEq)]
pub enum Kept {
    /// There was nothing to keep: the program was not read from files.
    Nothing,
    /// Kept before.
    Already,
    /// Kept now, for the first time.
    New,
}

/// Keeps the version `program` is, beside `journal`, unless it is kept
/// already. A version kept is not written over; only its locks follow what
/// the program was last played with (a person may lock the tools again
/// without the plan changing).
pub fn keep(program: &Program, journal: &str) -> Result<Kept, String> {
    if program.files.is_empty() || program.root.as_os_str().is_empty() {
        return Ok(Kept::Nothing);
    }
    let store = store_of(journal);
    let dir = store.join(&program.plan);
    let root = program
        .root
        .real()
        .map_err(|e| format!("{}: {e}", program.root.display()))?;
    if dir.join(MANIFEST).is_file() {
        refresh_locks(&dir, &root);
        return Ok(Kept::Already);
    }
    crate::private::create_dir_all(&store).map_err(|e| format!("{}: {e}", store.display()))?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    // Two that keep theirs at the same moment have a folder each.
    static NTH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let nth = NTH.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = store.join(format!(".keeping-{}-{stamp}-{nth}", std::process::id()));
    let built = build(program, &root, &tmp);
    let result = match built {
        Ok(()) => match crate::durable::settle_tree(&tmp)
            .and_then(|()| crate::durable::rename(&tmp, &dir))
        {
            Ok(()) => Ok(Kept::New),
            // Another process kept it in the meantime: the same version.
            Err(_) if dir.join(MANIFEST).is_file() => Ok(Kept::Already),
            Err(e) => Err(format!("{}: {e}", dir.display())),
        },
        Err(e) => Err(e),
    };
    if tmp.exists() {
        let _ = std::fs::remove_dir_all(&tmp);
    }
    result
}

/// The files of the versions this process has read back, by plan: see `build`.
static READ_BACK: Mutex<BTreeMap<String, BTreeMap<String, String>>> = Mutex::new(BTreeMap::new());

fn build(program: &Program, root: &Path, tmp: &Path) -> Result<(), String> {
    // One at a time in a process: reading a large program takes hundreds of
    // megabytes, and after a new version the runs of many tenants begin at
    // once, each keeping it.
    let mut read_back = READ_BACK.lock().unwrap_or_else(|e| e.into_inner());
    let tree = tmp.join(TREE);
    crate::private::create_dir_all(&tree).map_err(|e| format!("{}: {e}", tree.display()))?;
    let mut sums: BTreeMap<String, String> = BTreeMap::new();
    let entry = members(program)?;
    let first = entry
        .first()
        .cloned()
        .ok_or("the program has no file to keep")?;
    let mut copy = |rel: &str, bytes: &[u8]| -> Result<(), String> {
        let to = tree.join(rel);
        if let Some(parent) = to.parent() {
            crate::private::create_dir_all(parent)
                .map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        crate::private::write(&to, bytes).map_err(|e| format!("{}: {e}", to.display()))?;
        sums.insert(rel.to_string(), sha(bytes));
        Ok(())
    };
    for rel in &entry {
        let bytes = std::fs::read(root.join(rel)).map_err(|e| format!("{rel}: {e}"))?;
        copy(rel, &bytes)?;
    }
    for lock in LOCKS {
        if let Some(bytes) = lock_bytes(root, lock) {
            copy(lock, &bytes)?;
        }
    }
    // The members of its workspace it takes declarations from: a run goes on
    // under the interfaces it began with.
    for (rel, bytes) in crate::workspace::vendored(program)? {
        copy(&rel, &bytes)?;
    }
    // Its packages, each whole, where the copy reads them, with the lock
    // that holds them: the copy reads the code the run began on, fetched or
    // read from a folder, and never the network.
    if !program.file.packages_used.is_empty() {
        if let Some(bytes) = lock_bytes(root, crate::packages::LOCK) {
            copy(crate::packages::LOCK, &bytes)?;
        }
        for p in &program.file.packages_used {
            let home = crate::packages::cached_as(&p.name, p.commit.as_deref());
            for (rel, path) in crate::packages::files(&p.dir)? {
                let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                copy(&format!("{home}/{rel}"), &bytes)?;
            }
        }
        copy(
            &format!("{}/{}", crate::packages::CACHE, crate::packages::KEPT),
            b"kept by the engine\n",
        )?;
    }
    // The program changed under the copy: what was read is not what was
    // kept. Read back, the copy must be the plan it is kept under. Once in a
    // process for the same files: a copy that holds, byte for byte, what one
    // already read back held reads the same, and a server keeps the version
    // beside the runs of each of its tenants.
    if read_back.get(&program.plan) != Some(&sums) {
        let back = Program::load(&tree.join(&first).to_string_lossy()).map_err(|e| {
            format!(
                "the copy of the program does not read as it did: {}",
                e.join("; ")
            )
        })?;
        if back.plan != program.plan {
            return Err(
                "the program changed while its version was being kept: begin the run again".into(),
            );
        }
        read_back.insert(program.plan.clone(), sums.clone());
    }
    drop(read_back);
    let kept_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let manifest = json!({
        "plan": program.plan, "kept_at": kept_at, "entry": first, "files": sums,
        "workflows": program.file.workflows.iter().map(|w| w.name.clone()).collect::<Vec<_>>(),
    });
    crate::private::write(tmp.join(MANIFEST), manifest.to_string())
        .map_err(|e| format!("{}: {e}", tmp.display()))
}

/// The locks of a kept version follow the ones the program was last played
/// with.
fn refresh_locks(dir: &Path, root: &Path) {
    let Ok(text) = std::fs::read_to_string(dir.join(MANIFEST)) else {
        return;
    };
    let Ok(mut manifest) = serde_json::from_str::<Value>(&text) else {
        return;
    };
    let mut changed = false;
    for lock in LOCKS {
        let now = lock_bytes(root, lock);
        let kept = dir.join(TREE).join(lock);
        match now {
            Some(bytes) => {
                let sum = sha(&bytes);
                if manifest["files"][lock] != sum && crate::durable::replace(&kept, &bytes).is_ok()
                {
                    manifest["files"][lock] = json!(sum);
                    changed = true;
                }
            }
            None if manifest["files"].get(lock).is_some()
                && std::fs::remove_file(&kept).is_ok() =>
            {
                manifest["files"].as_object_mut().map(|m| m.remove(lock));
                changed = true;
            }
            None => {}
        }
    }
    if changed {
        let _ = crate::durable::replace(&dir.join(MANIFEST), manifest.to_string().as_bytes());
    }
}

/// Whether a version is kept beside this journal.
pub fn is_kept(journal: &str, plan: &str) -> bool {
    store_of(journal).join(plan).join(MANIFEST).is_file()
}

/// The manifest of a kept version whose every file is as it was kept.
fn unchanged(store: &Path, plan: &str) -> Result<Value, String> {
    if !plan.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(format!("`{plan}` is not a plan"));
    }
    let dir = store.join(plan);
    let text = std::fs::read_to_string(dir.join(MANIFEST))
        .map_err(|_| format!("version {} is not kept", plan.get(..12).unwrap_or(plan)))?;
    let manifest: Value = serde_json::from_str(&text)
        .map_err(|e| format!("{}: {e}", dir.join(MANIFEST).display()))?;
    let tree = dir.join(TREE);
    for (rel, want) in manifest["files"].as_object().into_iter().flatten() {
        let bytes = std::fs::read(tree.join(rel))
            .map_err(|e| format!("kept version {}: {rel}: {e}", &plan[..12.min(plan.len())]))?;
        if Some(sha(&bytes).as_str()) != want.as_str() {
            return Err(format!(
                "kept version {}: `{rel}` is not as it was kept: the copy was changed",
                &plan[..12.min(plan.len())]
            ));
        }
    }
    Ok(manifest)
}

/// What a kept version holds, in one word: two copies that say the same
/// (its locks included) read as the same program.
fn holds(manifest: &Value) -> String {
    sha(format!("{} {}", manifest["entry"], {
        let mut files: Vec<(String, String)> = manifest["files"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(f, s)| (f.clone(), s.to_string()))
            .collect();
        files.sort();
        json!(files)
    })
    .as_bytes())
}

/// A kept version, read back as a program. `now` is the program as it stands:
/// the old one works in the same folder (its files, its data), and keeps its
/// own locks.
pub fn load(store: &Path, plan: &str, now: &Program) -> Result<Program, String> {
    let dir = store.join(plan);
    let manifest = unchanged(store, plan)?;
    let tree = dir.join(TREE);
    let entry = manifest["entry"].as_str().unwrap_or("main.leash");
    let read = || Program::load_earlier(&tree.join(entry).to_string_lossy());
    let mut old = read().map_err(|e| {
        let more = match e.len() {
            0..=3 => String::new(),
            n => format!("; and {} more", n - 3),
        };
        format!(
            "kept version {} no longer reads with this engine: {}{more}",
            &plan[..12.min(plan.len())],
            e[..e.len().min(3)].join("; ")
        )
    })?;
    if old.plan != plan {
        // Kept by a version that read `\r\n` in a text as it stood.
        let then = crate::endings::as_it_stands(read);
        old = then.ok().filter(|p| p.plan == plan).unwrap_or(old);
    }
    if old.plan != plan {
        return Err(format!(
            "kept version {} reads as another plan ({}) with this engine",
            &plan[..12.min(plan.len())],
            &old.plan[..12]
        ));
    }
    // It works where the program works, with its own locks.
    let file = std::sync::Arc::make_mut(&mut old.file);
    file.pins = Some(tree);
    file.root = now.file.root.clone();
    old.root = now.root.clone();
    // On the model the program is on (`--model`): a run that resumes on its
    // own version after a restart asks the model this machine was given, not
    // the paid one its version names.
    if let Some(spec) = &now.on_model {
        crate::on_model::put_on(&mut old, spec)?;
    }
    Ok(old)
}

/// The plan a run is on now: the one it began on, or the one it was carried
/// over to last. Read from the text of its journal.
pub fn plan_of(text: &str) -> Option<String> {
    let first: Value = serde_json::from_str(text.lines().find(|l| !l.trim().is_empty())?).ok()?;
    let mut plan = first["plan"].as_str()?.to_string();
    for line in text.lines() {
        if line.contains("\"kind\":\"run.migrated\"") {
            if let Some(to) = serde_json::from_str::<Value>(line)
                .ok()
                .and_then(|e| e["data"]["to"].as_str().map(String::from))
            {
                plan = to;
            }
        }
    }
    Some(plan)
}

/// Whether the journal's last line says the run ended.
fn ended(text: &str) -> bool {
    text.lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .and_then(|l| serde_json::from_str::<Value>(l).ok())
        .is_some_and(|ev| {
            matches!(
                ev["kind"].as_str(),
                Some("run.done" | "run.failed" | "run.cancelled")
            )
        })
}

/// The program the run in `journal` is on, when that is not `now`: a kept
/// version, read back. `None`: it is on `now`, or on nothing yet, or on a
/// version that is not kept (the engine then says so when it is played).
pub fn on(now: &Program, journal: &str) -> Result<Option<Program>, String> {
    let Ok(text) = crate::journal::text(journal) else {
        return Ok(None);
    };
    let Some(plan) = plan_of(&text) else {
        return Ok(None);
    };
    if plan == now.plan || !is_kept(journal, &plan) {
        return Ok(None);
    }
    load(&store_of(journal), &plan, now).map(Some)
}

/// An earlier version held in memory, and what it was read from.
struct Held {
    plan: String,
    root: PathBuf,
    /// Or why it does not read: kept as the program is, so that a version
    /// this engine refuses is read once, and not for each of its runs at each
    /// look at it.
    program: Result<Arc<Program>, String>,
    /// What its copy holds (`holds`), and that copy's store: its locks are
    /// read from there while it plays.
    holds: String,
    store: PathBuf,
    /// The model the program was put on when it was read.
    on_model: Option<String>,
    used: Instant,
}

/// The earlier versions this process holds: see `on_shared`.
static HELD: Mutex<Vec<Held>> = Mutex::new(vec![]);

/// How long a copy found as it was kept is taken to be so still: a list of a
/// thousand runs that are on one version checks its files once.
const CHECKED_FOR: Duration = Duration::from_secs(5);

/// A copy whose files were checked: its store, its plan, what it holds, when.
type Checked = (PathBuf, String, String, Instant);

/// What the copy of this version holds, its files as they were kept.
fn checked(store: &Path, plan: &str) -> Result<String, String> {
    static CHECKED: Mutex<Vec<Checked>> = Mutex::new(vec![]);
    let mut known = CHECKED.lock().unwrap_or_else(|e| e.into_inner());
    known.retain(|(_, _, _, at)| at.elapsed() < CHECKED_FOR);
    if let Some((_, _, holds, _)) = known.iter().find(|(s, p, _, _)| s == store && p == plan) {
        return Ok(holds.clone());
    }
    drop(known);
    let holds = holds(&unchanged(store, plan)?);
    let mut known = CHECKED.lock().unwrap_or_else(|e| e.into_inner());
    known.push((
        store.to_path_buf(),
        plan.to_string(),
        holds.clone(),
        Instant::now(),
    ));
    Ok(holds)
}

/// The same as `on`, the program shared by everything that asks for it: a
/// server that starts on a new version has, for each of its tenants, runs
/// that wait on the one before, and asks for it at each look at each of
/// them. It is read once for every copy that holds the same files and the
/// same locks; each copy is still held to its checksums (`checked`).
pub fn on_shared(now: &Program, journal: &str) -> Result<Option<Arc<Program>>, String> {
    let Ok(text) = crate::journal::text(journal) else {
        return Ok(None);
    };
    let Some(plan) = plan_of(&text) else {
        return Ok(None);
    };
    drop(text);
    on_plan(now, journal, plan)
}

/// The same, where it is known which version the run is on.
pub(crate) fn on_plan(
    now: &Program,
    journal: &str,
    plan: String,
) -> Result<Option<Arc<Program>>, String> {
    if plan == now.plan || !is_kept(journal, &plan) {
        return Ok(None);
    }
    let store = store_of(journal);
    let holds = checked(&store, &plan)?;
    let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
    // From this very copy, or from one still there and still the same.
    let found = held.iter_mut().find(|h| {
        h.plan == plan
            && h.holds == holds
            && h.root == now.root
            && h.on_model == now.on_model
            && (h.store == store
                || unchanged(&h.store, &plan).is_ok_and(|m| self::holds(&m) == holds))
    });
    if let Some(h) = found {
        h.used = Instant::now();
        return h.program.clone().map(Some);
    }
    let program = load(&store, &plan, now).map(|mut p| {
        crate::footprint::slim(&mut p);
        Arc::new(p)
    });
    held.push(Held {
        plan,
        root: now.root.clone(),
        program: program.clone(),
        holds,
        store,
        on_model: now.on_model.clone(),
        used: Instant::now(),
    });
    program.map(Some)
}

/// Why the run of this journal can no longer go on: the version it is on was
/// not kept, or no longer reads with this engine. `None` for one that can.
pub fn stuck(now: &Program, journal: &str) -> Option<String> {
    let text = crate::journal::text(journal).ok()?;
    if ended(&text) {
        return None;
    }
    let plan = plan_of(&text)?;
    match on_shared(now, journal) {
        Err(e) => Some(e),
        Ok(None) if plan != now.plan => Some(format!(
            "version {} of the program, which this run is on, was not kept",
            &plan[..12.min(plan.len())]
        )),
        Ok(_) => None,
    }
}

/// How often this version is held in memory, read or refused.
pub fn held(plan: &str) -> usize {
    let held = HELD.lock().unwrap_or_else(|e| e.into_inner());
    held.iter().filter(|h| h.plan == plan).count()
}

/// Lets go of the earlier versions nothing has asked for since `idle`, but
/// for those a run is being played on.
pub fn let_go(idle: Duration) {
    HELD.lock().unwrap_or_else(|e| e.into_inner()).retain(|h| {
        let playing = (h.program.as_ref()).is_ok_and(|p| Arc::strong_count(p) > 1);
        playing || h.used.elapsed() < idle
    });
}

/// A kept version, and the runs beside it that are on it.
#[derive(Debug, Clone)]
pub struct Row {
    pub plan: String,
    /// Kept, and when (milliseconds since 1970). `None`: runs are on it
    /// and the version was never kept (begun by a Leash that kept none).
    pub kept_at: Option<u64>,
    pub workflows: Vec<String>,
    pub newest: bool,
    /// Ids of the runs not ended.
    pub live: Vec<String>,
    /// Ids of the runs that ended.
    pub ended: Vec<String>,
}

impl Row {
    pub fn kept(&self) -> bool {
        self.kept_at.is_some()
    }
    /// Nothing is under way on it, nothing waits on it.
    pub fn idle(&self) -> bool {
        self.live.is_empty()
    }
    pub fn json(&self) -> Value {
        json!({
            "plan": self.plan, "kept": self.kept(), "kept_at": self.kept_at,
            "newest": self.newest, "workflows": self.workflows,
            "live": self.live.len(), "ended": self.ended.len(),
            "live_runs": self.live, "prunable": !self.newest && self.live.is_empty(),
        })
    }
}

/// Where each run in `dir` stands: its id, its plan, whether it ended.
fn runs_in(dir: &Path) -> Vec<(String, String, bool)> {
    runs_read(dir).0
}

/// The same, and what of it could not be read, if anything: which versions
/// the runs of the folder are on is then not known.
type Runs = (Vec<(String, String, bool)>, Option<String>);
fn runs_read(dir: &Path) -> Runs {
    let gone = |e: &std::io::Error| e.kind() == std::io::ErrorKind::NotFound;
    let mut out = vec![];
    let mut unread = None;
    let all = std::fs::read_dir(dir).map_err(|e| {
        if !gone(&e) {
            unread = Some(format!("{}: {e}", dir.display()));
        }
    });
    for e in all.into_iter().flatten() {
        let e = match e {
            Ok(e) => e,
            Err(e) => {
                unread = Some(format!("{}: {e}", dir.display()));
                continue;
            }
        };
        let p = e.path();
        if p.extension().is_none_or(|x| x != "jsonl") || !p.is_file() {
            continue;
        }
        let Some(id) = p.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let text = match std::fs::read(&p) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(e) => {
                if !gone(&e) {
                    unread = Some(format!("{}: {e}", p.display()));
                }
                continue;
            }
        };
        if let Some(plan) = plan_of(&text) {
            out.push((id.to_string(), plan, ended(&text)));
        }
    }
    out.sort();
    (out, unread)
}

/// The versions kept beside the journals of `dir`, and the versions runs there
/// are on, each with its runs. `newest` is the plan of the program as it is
/// now: the one new runs begin on.
pub fn list(dir: &Path, newest: Option<&str>) -> Vec<Row> {
    let mut rows: BTreeMap<String, Row> = BTreeMap::new();
    let store = dir.join(DIR);
    for e in std::fs::read_dir(&store).into_iter().flatten().flatten() {
        let plan = e.file_name().to_string_lossy().to_string();
        // One that somebody is still writing, or taking away.
        if plan.starts_with('.') {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(e.path().join(MANIFEST)) else {
            continue;
        };
        let m: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        rows.insert(
            plan.clone(),
            Row {
                plan: plan.clone(),
                kept_at: Some(m["kept_at"].as_u64().unwrap_or(0)),
                workflows: m["workflows"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|w| w.as_str().map(String::from))
                    .collect(),
                newest: newest == Some(plan.as_str()),
                live: vec![],
                ended: vec![],
            },
        );
    }
    for (id, plan, ended) in runs_in(dir) {
        let row = rows.entry(plan.clone()).or_insert_with(|| Row {
            plan: plan.clone(),
            kept_at: None,
            workflows: vec![],
            newest: newest == Some(plan.as_str()),
            live: vec![],
            ended: vec![],
        });
        if ended {
            row.ended.push(id);
        } else {
            row.live.push(id);
        }
    }
    // The newest first, then the most recently kept.
    let mut rows: Vec<Row> = rows.into_values().collect();
    rows.sort_by(|a, b| {
        b.newest
            .cmp(&a.newest)
            .then(b.kept_at.cmp(&a.kept_at))
            .then(a.plan.cmp(&b.plan))
    });
    rows
}

/// What `prune` did, or would do.
#[derive(Debug, Default)]
pub struct Pruned {
    pub removed: Vec<String>,
    /// Versions left, and why.
    pub kept: Vec<(String, String)>,
}

/// Removes the versions nothing needs. The newest is never removed. By
/// default a version is needed while any journal beside it is on it: a run
/// that ended is still read, audited and replayed on its own version, until
/// `keep journals` has deleted it. With `ended`, only a run that has not
/// ended needs its version.
pub fn prune(dir: &Path, newest: Option<&str>, ended: bool, dry: bool) -> Pruned {
    let mut out = Pruned::default();
    let unread = runs_read(dir).1;
    for row in list(dir, newest) {
        if !row.kept() {
            continue;
        }
        let why = if let Some(m) = &unread {
            Some(format!("which versions the runs are on is not known: {m}"))
        } else if row.newest {
            Some("it is the newest version: new runs begin on it".to_string())
        } else if !row.live.is_empty() {
            Some(format!("{} run(s) not ended are on it", row.live.len()))
        } else if !ended && !row.ended.is_empty() {
            Some(format!(
                "{} run(s) that ended are on it, and are read on their own version",
                row.ended.len()
            ))
        } else {
            None
        };
        match why {
            Some(w) => out.kept.push((row.plan, w)),
            None => match dry || take_away(dir, &row.plan, ended) {
                true => out.removed.push(row.plan),
                false => out.kept.push((
                    row.plan,
                    "a run has just begun on it, or it could not be removed".into(),
                )),
            },
        }
    }
    if !dry {
        leftovers(&dir.join(DIR));
    }
    out
}

/// Takes a version away that no journal is on. A run may begin on it at that very
/// moment, in this process or in another server of the folder: it writes its first line,
/// then looks whether its version is there, and keeps it again if not (`hold`). So the
/// version is put aside first, and the journals are read once more: whichever of the two
/// comes second sees what the other did.
fn take_away(dir: &Path, plan: &str, ended: bool) -> bool {
    let store = dir.join(DIR);
    let (at, aside) = (
        store.join(plan),
        store.join(format!(
            ".removing-{}-{}",
            std::process::id(),
            &plan[..12.min(plan.len())]
        )),
    );
    if crate::durable::rename(&at, &aside).is_err() {
        return false;
    }
    let (runs, unread) = runs_read(dir);
    let needed =
        unread.is_some() || (runs.iter()).any(|(_, on, over)| on == plan && !(*over && ended));
    if needed && crate::durable::rename(&aside, &at).is_ok() {
        return false;
    }
    let _ = std::fs::remove_dir_all(&aside);
    !needed
}

/// What a process that died left half written or half removed.
fn leftovers(store: &Path) {
    let old = std::time::Duration::from_secs(3600);
    for e in std::fs::read_dir(store).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let ours = [".keeping-", ".carrying-", ".removing-"];
        let age = e.metadata().and_then(|m| m.modified()).ok();
        if ours.iter().any(|o| name.starts_with(o))
            && age.is_some_and(|t| t.elapsed().is_ok_and(|a| a > old))
        {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

/// Called once a run has written its first line: its version is kept again if it was taken
/// away since `keep`, when no run was on it yet.
pub(crate) fn hold(program: &Program, journal: &str) {
    if !is_kept(journal, &program.plan) {
        if let Err(e) = keep(program, journal) {
            eprintln!("leash: the version run {journal} is on is not kept: {e}");
        }
    }
}

/// Brings the version the run in `from` is on along to the journal `to`,
/// beside which it is to be played (a fork written elsewhere).
pub fn carry(from: &str, to: &str) -> Result<(), String> {
    let text = crate::journal::text(from).map_err(|e| format!("{from}: {e}"))?;
    let Some(plan) = plan_of(&text) else {
        return Ok(());
    };
    let (a, b) = (store_of(from).join(&plan), store_of(to).join(&plan));
    if !a.join(MANIFEST).is_file() || b.join(MANIFEST).is_file() {
        return Ok(());
    }
    fn copy(a: &Path, b: &Path) -> std::io::Result<()> {
        crate::private::create_dir_all(b)?;
        for e in std::fs::read_dir(a)? {
            let e = e?;
            let to = b.join(e.file_name());
            if e.file_type()?.is_dir() {
                copy(&e.path(), &to)?;
            } else {
                crate::private::write(&to, std::fs::read(e.path())?)?;
            }
        }
        Ok(())
    }
    let tmp = store_of(to).join(format!(
        ".carrying-{}-{}",
        std::process::id(),
        &plan[..12.min(plan.len())]
    ));
    let _ = std::fs::remove_dir_all(&tmp);
    copy(&a, &tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
    crate::durable::place(&tmp, &b).map_err(|e| {
        let _ = std::fs::remove_dir_all(&tmp);
        format!("{}: {e}", b.display())
    })
}
