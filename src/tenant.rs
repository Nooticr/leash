//! Tenants: one program serving many client businesses.
//!
//! A run belongs to exactly one tenant, from its first line to its last. The
//! isolation is structural, not something each feature remembers: a tenant's
//! state is a folder, `<runs>/tenants/<id>/`, and everything the engine keeps
//! (journals, board, notes, queues, memory, lessons, inbox, versions, asks,
//! autonomy settings, samples) is found *beside the journals*, so it lives in
//! that folder and nowhere else. The folder is derived from the tenant's id
//! here, once, and the id is checked to be a safe identifier before any path
//! is made from it. The implicit tenant, `default`, is the runs folder
//! itself: a program that never says `--tenant` keeps its layout.
//!
//! A program cannot name another tenant: it has no word for a path, and a
//! run's engine is built from the folder of its own journal.

use crate::ast::{File, Type, Window};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

/// The tenant of a program that does not say.
pub const DEFAULT: &str = "default";

/// The folder, under a runs folder, that holds the tenants.
pub const FOLDER: &str = "tenants";

/// Whether a text is a tenant id: 1 to 63 of `a-z`, `0-9`, `-` and `_`, the
/// first a letter or digit. Small letters only, so that two ids are two
/// folders on a file system that ignores case; no dot and no slash, so that
/// no id is a path.
pub fn valid(id: &str) -> bool {
    let mut chars = id.chars();
    let ok_first = chars
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    ok_first
        && id.len() <= 63
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

/// An id, or why it is none.
pub fn check(id: &str) -> Result<(), String> {
    if valid(id) {
        Ok(())
    } else {
        Err(format!(
            "`{id}` is not a tenant id: 1 to 63 of a-z, 0-9, `-` and `_`, beginning with a letter or a digit"
        ))
    }
}

/// The folder of a tenant under a runs folder: the runs folder itself for
/// `default`, `<runs>/tenants/<id>` for the others.
/// The shard that serves a tenant when its tenants are shared out among `n`
/// processes (`leash serve --shard i/n`): FNV-1a over the id and a zero byte,
/// modulo `n` (`schedule::stable_hash`), the same on every machine and in
/// every version, so a proxy in front can send a call to the right one. The
/// default tenant is shard 0's.
pub fn shard_of(id: &str, n: u64) -> u64 {
    if id == "default" || n <= 1 {
        return 0;
    }
    crate::schedule::stable_hash(&[id]) % n
}

pub fn dir_of(runs: &Path, id: &str) -> Result<PathBuf, String> {
    check(id)?;
    Ok(if id == DEFAULT {
        runs.to_path_buf()
    } else {
        runs.join(FOLDER).join(id)
    })
}

/// The runs folder a tenant's folder is in: `<runs>/tenants/<id>` gives
/// `<runs>`, anything else is its own.
pub fn root_of(dir: &Path) -> PathBuf {
    match of_dir(dir) {
        id if id == DEFAULT => dir.to_path_buf(),
        _ => dir
            .parent()
            .and_then(|p| p.parent())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| dir.to_path_buf()),
    }
}

/// The tenant a folder is the folder of. (A program may live in a folder that
/// is called `tenants` too, with its runs in it: those are nobody's own.)
pub fn of_dir(dir: &Path) -> String {
    let a_program = |dir: &Path| dir.parent().is_some_and(|p| p.join("main.leash").is_file());
    let name = dir.file_name().and_then(|n| n.to_str());
    let up = dir
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str());
    match (up, name) {
        (Some(FOLDER), Some(id)) if valid(id) && id != DEFAULT && !a_program(dir) => id.to_string(),
        _ => DEFAULT.to_string(),
    }
}

/// The tenant a journal belongs to by where it is.
pub fn of_journal(journal: &str) -> String {
    let dir = Path::new(journal).parent().unwrap_or(Path::new("."));
    // `tenants/acme/r.jsonl` written as a bare `r.jsonl` is the folder here.
    let dir = if dir.as_os_str().is_empty() {
        Path::new(".")
    } else {
        dir
    };
    let abs = crate::real::path(dir).unwrap_or_else(|_| dir.to_path_buf());
    of_dir(&abs)
}

/// The tenant a journal's first line says (`default` for one from before
/// tenants), if it has a first line.
pub fn recorded(first: &Value) -> String {
    first["data"]["tenant"]
        .as_str()
        .unwrap_or(DEFAULT)
        .to_string()
}

/// The tenants that have a folder under a runs folder, `default` first.
pub fn ids(runs: &Path) -> Vec<String> {
    let mut out = vec![DEFAULT.to_string()];
    let mut rest: Vec<String> = std::fs::read_dir(runs.join(FOLDER))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| e.file_name().to_str().map(String::from))
        .filter(|n| valid(n) && n != DEFAULT)
        .collect();
    rest.sort();
    out.extend(rest);
    out
}

// ---------------------------------------------------------------------------
// The profile

/// Where the profile files of a program are: `tenants/` beside it, or the
/// folder `LEASH_TENANTS` names.
pub fn profiles_dir(file: &File) -> PathBuf {
    match std::env::var("LEASH_TENANTS")
        .ok()
        .filter(|v| !v.is_empty())
    {
        Some(d) => PathBuf::from(d),
        None => file
            .root
            .clone()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("tenants"),
    }
}

/// The ids of the tenants the profile files name.
pub fn profile_ids(file: &File) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(profiles_dir(file))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            (p.extension().is_some_and(|x| x == "json"))
                .then(|| p.file_stem().and_then(|s| s.to_str()).map(String::from))
                .flatten()
        })
        .filter(|n| valid(n))
        .collect();
    out.sort();
    out
}

/// What the profile of `id` is, given what the operator supplied: every field
/// present with the right type, defaults filled in, nothing the profile does
/// not declare. The message says which tenant and which field.
pub fn resolve(file: &File, id: &str, given: &Value) -> Result<Value, String> {
    let Some(decl) = &file.tenant else {
        return Ok(Value::Null);
    };
    let shown = format!("tenant `{id}`");
    let Some(obj) = given.as_object() else {
        return Err(format!(
            "{shown}: the profile must be a JSON object with the fields of `tenant {}`",
            decl.name
        ));
    };
    for k in obj.keys() {
        if !decl.fields.iter().any(|f| &f.name == k) {
            let known: Vec<&str> = decl.fields.iter().map(|f| f.name.as_str()).collect();
            return Err(format!(
                "{shown}: the profile has `{k}`, which `tenant {}` does not declare (it has {})",
                decl.name,
                known.join(", ")
            ));
        }
    }
    let globals = std::collections::HashMap::new();
    let env = crate::expr::Env {
        file,
        globals: &globals,
        scopes: &[],
        agents: &[],
    };
    let mut out = Map::new();
    for f in &decl.fields {
        let mut v = match (obj.get(&f.name), &f.default) {
            (Some(v), _) if !v.is_null() => v.clone(),
            (_, Some(d)) => crate::expr::eval(d, &env, &[], &mut crate::host::NoHost)
                .map_err(|m| format!("{shown}: the default of `{}`: {m}", f.name))?,
            _ if matches!(f.ty, Type::Optional(_)) => Value::Null,
            _ => {
                return Err(format!(
                    "{shown}: the profile lacks `{}` ({}), which `tenant {}` requires and gives no default",
                    f.name,
                    crate::expr::type_name(&f.ty),
                    decl.name
                ))
            }
        };
        crate::expr::fit(&mut v, &f.ty, file)
            .map_err(|m| format!("{shown}: field `{}`: {m}", f.name))?;
        out.insert(f.name.clone(), v);
    }
    // The profile's `zone` is the time zone its runs read their day in: one
    // that is no zone refuses the run, as a value of the wrong type does.
    let out = Value::Object(out);
    if let Some(z) = crate::zone::of_profile(file, &out) {
        crate::zone::parse(&z).map_err(|m| format!("{shown}: field `zone`: {m}"))?;
    }
    Ok(out)
}

/// The profile of a tenant from its file, `tenants/<id>.json`, resolved.
pub fn from_file(file: &File, id: &str) -> Result<Value, String> {
    check(id)?;
    let path = profiles_dir(file).join(format!("{id}.json"));
    let text = std::fs::read_to_string(&path).map_err(|e| {
        format!(
            "tenant `{id}`: no profile: {}: {e} (the program declares `tenant {}`: its values are in a file `tenants/{id}.json`, or served by a tool{})",
            path.display(),
            file.tenant.as_ref().map(|t| t.name.as_str()).unwrap_or(""),
            if id == DEFAULT {
                "; a run that says no tenant is the default tenant's: `--tenant ID` says which client it is for"
            } else {
                ""
            }
        )
    })?;
    let v: Value = serde_json::from_str(&text)
        .map_err(|e| format!("tenant `{id}`: {}: not JSON: {e}", path.display()))?;
    resolve(file, id, &v)
}

/// A tenant's share of the server among them all: the quota's `weight`, or
/// the number its profile holds under the name the quota reads. It is read
/// as each run is taken up, so a profile changed counts from the next one.
pub fn share(file: &File, id: &str) -> u64 {
    let Some(q) = &file.quota else { return 1 };
    let own = q.weight_of.as_ref().and_then(|name| {
        let profile = from_file(file, id).ok()?;
        profile[name.as_str()].as_u64()
    });
    own.unwrap_or(q.weight.max(1) as u64).max(1)
}

/// Whether the program can serve a tenant: it declares no profile, one is
/// served by a tool, or the file has one that holds.
pub fn from_file_ok(file: &File, id: &str) -> bool {
    match &file.tenant {
        None => true,
        Some(d) if d.tool.is_some() => true,
        Some(_) => from_file(file, id).is_ok(),
    }
}

/// The profile of a tenant as the program says it is served: by the tool the
/// declaration names (called with `{"tenant": id}`), or from the file.
pub fn fetch(file: &File, id: &str, host: &mut dyn crate::host::Host) -> Result<Value, String> {
    let Some(decl) = &file.tenant else {
        return Ok(Value::Null);
    };
    match &decl.tool {
        Some(tool) => {
            let got = host
                .tool(tool, &json!({"tenant": id}))
                .map_err(|m| format!("tenant `{id}`: the profile tool `{tool}`: {m}"))?;
            resolve(file, id, &got)
        }
        None => from_file(file, id),
    }
}

// ---------------------------------------------------------------------------
// The tenant's own keys

/// Where a tenant's own keys are kept: a file of its folder, readable by this
/// user alone, never in a journal. Written by `PUT /tenants/{id}` (`keys`).
pub const KEYS_FILE: &str = ".keys.json";

/// Keeps the tenant's own keys, by the name of the variable each stands for
/// (`{"NOOTICR_TOKEN": "nk_..."}`), beside those it has; an empty value takes
/// one away. Written whole and then moved into place, so a reader never sees
/// half a file.
pub fn set_keys(folder: &Path, keys: &serde_json::Map<String, Value>) -> Result<(), String> {
    // (Not known: they would all be written over with these.)
    let mut kept = read_keys(folder)?;
    for (name, v) in keys {
        let named = !name.is_empty()
            && name.len() <= 64
            && name
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
        if !named {
            return Err(format!(
                "keys: `{name}` is not the name of a variable (A_NAME_LIKE_THIS)"
            ));
        }
        match v.as_str() {
            Some("") => {
                kept.remove(name);
            }
            Some(k) if k.len() <= 4096 && !k.chars().any(char::is_control) => {
                kept.insert(name.clone(), Value::String(k.to_string()));
            }
            _ => return Err(format!("keys: the value of `{name}` is not a key")),
        }
    }
    crate::durable::create_dir_all(folder).map_err(|e| format!("keys: {e}"))?;
    let path = folder.join(KEYS_FILE);
    let tmp = folder.join(format!("{KEYS_FILE}.tmp"));
    crate::private::write(&tmp, Value::Object(kept).to_string())
        .and_then(|_| crate::durable::rename(&tmp, &path))
        .map_err(|e| format!("keys: cannot keep them: {e}"))
}

fn read_keys(folder: &Path) -> Result<serde_json::Map<String, Value>, String> {
    let text = crate::journal::text_if_any(folder.join(KEYS_FILE))?;
    let v = text.and_then(|t| serde_json::from_str::<Value>(&t).ok());
    Ok(v.and_then(|v| v.as_object().cloned()).unwrap_or_default())
}

/// The names of the keys a tenant has of its own (never their values).
pub fn key_names(folder: &Path) -> Vec<String> {
    let its = read_keys(folder).unwrap_or_default();
    its.keys().cloned().collect()
}

/// The tenant's own key for what the variable `var` stands for: the one kept
/// in its folder, else the variable `<VAR>__<TENANT>` (the tenant in
/// capitals, `-` as `_`), as an endpoint's key is. None: it has none, and the
/// shared variable is not a stand-in for it.
///
/// `acme-corp` and `acme_corp` both name `<VAR>__ACME_CORP`: while both are
/// tenants, neither takes its key from the variable (one would be given the
/// other's database or account), and each is given its own by `PUT /tenants`.
pub fn key(folder: Option<&Path>, tenant: &str, var: &str) -> Option<String> {
    if let Some(k) = folder
        .and_then(|f| read_keys(f).ok())
        .and_then(|m| m.get(var).and_then(Value::as_str).map(str::to_string))
        .filter(|k| !k.is_empty())
    {
        return Some(k);
    }
    let root = folder.map(root_of);
    key_var(root.as_deref(), tenant, var)
        .and_then(|name| std::env::var(name).ok().filter(|v| !v.is_empty()))
}

/// The variable that holds a tenant's own key for `var`: `<VAR>__<TENANT>`,
/// the tenant in capitals and `-` as `_`. None when another tenant under
/// `root` (the runs folder) names the same variable (see `key`).
pub fn key_var(root: Option<&Path>, tenant: &str, var: &str) -> Option<String> {
    let upper = |id: &str| id.to_ascii_uppercase().replace('-', "_");
    let mine = upper(tenant);
    let all = root.map(|r| std::fs::read_dir(r.join(FOLDER)));
    // Whether another has the same is not known.
    let unread = |e: &std::io::Error| e.kind() != std::io::ErrorKind::NotFound;
    if (all.as_ref()).is_some_and(|r| r.as_ref().is_err_and(unread)) {
        return None;
    }
    let shared = all
        .and_then(Result::ok)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .any(|id| id != tenant && valid(&id) && upper(&id) == mine);
    (!shared).then(|| format!("{var}__{mine}"))
}

// ---------------------------------------------------------------------------
// Quotas

/// What a tenant has begun lately: one line of milliseconds for each run
/// begun, in a file of the tenant's folder (so that it is the tenant's own).
fn starts_path(dir: &Path) -> PathBuf {
    dir.join("quota.starts")
}

fn starts(dir: &Path) -> Result<Vec<u64>, String> {
    let text = crate::journal::text_if_any(starts_path(dir))?.unwrap_or_default();
    let all = text.lines().filter_map(|l| l.trim().parse().ok());
    Ok(all.collect())
}

/// A run is about to begin in the tenant's folder `dir` at `now`: whether its
/// quota lets it. If so, the start is counted. `playing` is how many of the
/// tenant's runs are being played now, for a caller that refuses past the
/// quota's `concurrent`; `leash serve` passes 0 and has a run past it wait
/// its turn instead (`Gate::take_within`).
pub fn admit(file: &File, id: &str, dir: &Path, now: u64, playing: usize) -> Result<(), String> {
    admit_for(file, id, dir, now, playing, false)
}

/// As `admit`; `asked`: somebody asked for this run and waits for it (a start
/// over HTTP, and what such a run begins). It is counted like any other, and
/// a window shorter than a day does not refuse it: the runs begun by events
/// and schedules cannot use up the hour of the person in front of the
/// screen. A day's window, and any longer, holds for it too.
pub fn admit_for(
    file: &File,
    id: &str,
    dir: &Path,
    now: u64,
    playing: usize,
    asked: bool,
) -> Result<(), String> {
    let Some(q) = &file.quota else {
        return Ok(());
    };
    if let Some(c) = q.concurrent {
        if playing as i64 >= c {
            return Err(format!(
                "tenant `{id}`: {playing} run(s) are being played, and the quota is {c} at a time"
            ));
        }
    }
    let _guard = STARTS.lock().unwrap_or_else(|e| e.into_inner());
    let mut seen = starts(dir)?;
    for (w, most) in &q.runs {
        let (from, to) = w.bounds(now);
        let used = seen.iter().filter(|t| **t >= from && **t < to).count() as i64;
        if used >= *most && !(asked && w.length() < 86_400_000) {
            return Err(format!(
                "tenant `{id}`: {used} run(s) begun this {}, and the quota is {most} (the window ends {})",
                w.word(),
                chrono::DateTime::from_timestamp_millis(to as i64)
                    .map(|t| t.format("%Y-%m-%d %H:%M UTC").to_string())
                    .unwrap_or_default()
            ));
        }
    }
    seen.push(now);
    // Only the longest window is kept: a month and a little.
    let keep_from = now.saturating_sub(32 * 86_400_000);
    seen.retain(|t| *t >= keep_from);
    let text: String = seen.iter().map(|t| format!("{t}\n")).collect();
    crate::durable::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    crate::durable::replace(&starts_path(dir), text.as_bytes())
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(())
}

/// Until when the tenant's quota lets no run begin, if a window of it is full
/// at `now`: the end of the last of them to turn.
pub fn full_until(file: &File, dir: &Path, now: u64) -> Option<u64> {
    let q = file.quota.as_ref()?;
    let seen = starts(dir).unwrap_or_default();
    q.runs
        .iter()
        .filter_map(|(w, most)| {
            let (from, to) = w.bounds(now);
            let used = seen.iter().filter(|t| **t >= from && **t < to).count() as i64;
            (used >= *most).then_some(to)
        })
        .max()
}

static STARTS: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The runs a tenant has begun in each window of its quota, for `leash
/// tenants show`.
pub fn used(file: &File, dir: &Path, now: u64) -> Vec<(Window, i64, i64)> {
    let Some(q) = &file.quota else {
        return vec![];
    };
    let seen = starts(dir).unwrap_or_default();
    q.runs
        .iter()
        .map(|(w, most)| {
            let (from, to) = w.bounds(now);
            (
                w.clone(),
                seen.iter().filter(|t| **t >= from && **t < to).count() as i64,
                *most,
            )
        })
        .collect()
}

// ---------------------------------------------------------------------------
// What a tenant is, for the people who run the server

/// The runs of a folder by state.
pub fn runs_by_state(dir: &Path) -> Value {
    let mut counts: std::collections::BTreeMap<String, u64> = Default::default();
    let mut total = 0u64;
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.extension().is_none_or(|x| x != "jsonl") {
            continue;
        }
        total += 1;
        let state = crate::status(&p.to_string_lossy())
            .ok()
            .and_then(|s| s["state"].as_str().map(String::from))
            .unwrap_or_else(|| "unknown".into());
        *counts.entry(state).or_default() += 1;
    }
    let mut out = json!({"total": total});
    for (k, v) in counts {
        out[k] = json!(v);
    }
    out
}

/// A tenant as the operator sees it: its folder, its profile (or why it has
/// none), its runs by state, and what it has used of its quota.
pub fn summary(file: &File, id: &str, dir: &Path, now: u64, serving: bool) -> Value {
    let profile = match &file.tenant {
        None => Value::Null,
        Some(d) if d.tool.is_some() => {
            json!({"from": format!("tool {}", d.tool.as_deref().unwrap_or(""))})
        }
        Some(_) => match from_file(file, id) {
            Ok(v) => json!({"ok": true, "values": v}),
            Err(m) => json!({"ok": false, "error": m}),
        },
    };
    json!({
        "id": id,
        "folder": dir.to_string_lossy(),
        "exists": dir.is_dir(),
        "serving": serving,
        "profile": profile,
        "runs": runs_by_state(dir),
        "quota": used(file, dir, now).into_iter().map(|(w, used, most)| json!({
            "runs_per": w.word(), "used": used, "most": most})).collect::<Vec<_>>(),
    })
}

// ---------------------------------------------------------------------------
// The fair queue

/// How many runs are played at once on a server, shared by its tenants: when
/// there are more ready runs than places, the next place goes to the tenant
/// that has had the least for its weight, so that one tenant with a hundred
/// runs cannot keep another with one waiting behind them. Within a tenant, a
/// run somebody asked for goes before those that began by themselves.
pub struct Gate {
    capacity: Option<usize>,
    state: std::sync::Mutex<GateState>,
    freed: std::sync::Condvar,
}

#[derive(Default)]
struct GateState {
    playing: usize,
    /// For each tenant: runs waiting, runs taken so far, its weight.
    tenants: std::collections::BTreeMap<String, Lane>,
    /// Arrival order, to break ties.
    ticket: u64,
}

#[derive(Default)]
struct Lane {
    waiting: Vec<Waiter>,
    taken: u64,
    weight: u64,
    playing: usize,
    /// The tenant's own `concurrent`: past it, its runs wait, and the
    /// others go by.
    cap: Option<usize>,
}

/// A run that waits for a place.
struct Waiter {
    ticket: u64,
    run: String,
    /// Somebody waits for it: before the tenant's others, whenever they came.
    ahead: bool,
}

impl Lane {
    /// The one of its runs that goes next: the oldest of those that go
    /// ahead, else the oldest.
    fn front(&self) -> Option<u64> {
        let oldest = |ahead: bool| {
            self.waiting
                .iter()
                .find(|w| w.ahead || !ahead)
                .map(|w| w.ticket)
        };
        oldest(true).or_else(|| oldest(false))
    }
}

/// A place in the gate; given back when dropped.
pub struct Place<'g> {
    gate: &'g Gate,
    tenant: String,
}

impl Gate {
    /// `capacity`: how many runs at once; none: no limit, and no waiting.
    pub fn new(capacity: Option<usize>) -> Gate {
        Gate {
            capacity: capacity.map(|c| c.max(1)),
            state: Default::default(),
            freed: Default::default(),
        }
    }

    /// Waits for a place for a run of `tenant`, of the given weight.
    pub fn take(&self, tenant: &str, weight: u64) -> Place<'_> {
        self.take_within(tenant, weight, None)
    }

    /// Waits for a place for a run of `tenant`, of the given weight, with at
    /// most `cap` of the tenant's runs played at once (its quota's
    /// `concurrent`): a run past it waits for one of the tenant's own to
    /// end, and the other tenants' runs go by it meanwhile.
    pub fn take_within(&self, tenant: &str, weight: u64, cap: Option<usize>) -> Place<'_> {
        self.take_for(tenant, weight, cap, "", || false)
    }

    /// As `take_within`, for the run named `run`. `ahead`, asked once as it
    /// gets in line: whether somebody waits for it, so that it goes before
    /// the tenant's other runs. Which tenant's turn it is stays what it was.
    pub fn take_for(
        &self,
        tenant: &str,
        weight: u64,
        cap: Option<usize>,
        run: &str,
        ahead: impl Fn() -> bool,
    ) -> Place<'_> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let me = st.ticket;
        st.ticket += 1;
        {
            let lane = st.tenants.entry(tenant.to_string()).or_default();
            lane.weight = weight.max(1);
            lane.cap = cap.map(|c| c.max(1));
            lane.waiting.push(Waiter {
                ticket: me,
                run: run.to_string(),
                ahead: ahead(),
            });
        }
        loop {
            let free = self.capacity.is_none_or(|c| st.playing < c);
            if free && Self::next(&st).is_some_and(|(t, n)| t == tenant && n == me) {
                let lane = st.tenants.get_mut(tenant).expect("lane");
                lane.waiting.retain(|w| w.ticket != me);
                lane.taken += 1;
                lane.playing += 1;
                st.playing += 1;
                // One place taken: the next waiter may be able to go too.
                self.freed.notify_all();
                return Place {
                    gate: self,
                    tenant: tenant.to_string(),
                };
            }
            st = self.freed.wait(st).unwrap_or_else(|e| e.into_inner());
        }
    }

    /// The run that goes next: of the tenants with a run waiting, the one
    /// that has had the least for its weight; the oldest ticket among its
    /// own, the oldest tenant on a tie.
    fn next(st: &GateState) -> Option<(&str, u64)> {
        st.tenants
            .iter()
            // A tenant at its own `concurrent` waits, whatever its share.
            .filter(|(_, l)| l.cap.is_none_or(|c| l.playing < c))
            .filter_map(|(t, l)| l.front().map(|n| (t.as_str(), l, n)))
            // taken / weight, compared without division: a/b < c/d
            .min_by(|(_, a, an), (_, b, bn)| {
                (a.taken * b.weight)
                    .cmp(&(b.taken * a.weight))
                    .then(an.cmp(bn))
            })
            .map(|(t, _, n)| (t, n))
    }

    /// Somebody now waits for this run (it was answered while it stood in
    /// line): it goes before the tenant's others from here on.
    pub fn hurry(&self, tenant: &str, run: &str) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(l) = st.tenants.get_mut(tenant) {
            for w in l.waiting.iter_mut().filter(|w| w.run == run) {
                w.ahead = true;
            }
        }
        self.freed.notify_all();
    }

    /// Whether a run waits for the place one of `tenant`'s would leave: any
    /// tenant's where the server is full, its own where it is at its
    /// `concurrent`.
    pub fn wanted(&self, tenant: &str) -> bool {
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let full = self.capacity.is_some_and(|c| st.playing >= c);
        st.tenants
            .iter()
            .any(|(t, l)| !l.waiting.is_empty() && (full || t == tenant))
    }

    /// How many runs of a tenant are being played, and how many wait.
    pub fn load(&self, tenant: &str) -> (usize, usize) {
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.tenants
            .get(tenant)
            .map(|l| (l.playing, l.waiting.len()))
            .unwrap_or((0, 0))
    }
}

impl Drop for Place<'_> {
    fn drop(&mut self) {
        let mut st = self.gate.state.lock().unwrap_or_else(|e| e.into_inner());
        st.playing = st.playing.saturating_sub(1);
        if let Some(l) = st.tenants.get_mut(&self.tenant) {
            l.playing = l.playing.saturating_sub(1);
        }
        self.gate.freed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_safe_identifiers() {
        for ok in ["acme", "a", "shop-1", "shop_1", "0abc", "default"] {
            assert!(valid(ok), "{ok}");
        }
        for bad in [
            "",
            "A",
            "-a",
            "_a",
            "a/b",
            "a b",
            "..",
            ".",
            "a.b",
            "a\\b",
            "é",
            "tenants/x",
            &"a".repeat(64),
        ] {
            assert!(!valid(bad), "{bad}");
        }
    }

    #[test]
    fn folders_follow_the_id() {
        let runs = Path::new("/r");
        assert_eq!(dir_of(runs, "default").unwrap(), PathBuf::from("/r"));
        assert_eq!(
            dir_of(runs, "acme").unwrap(),
            PathBuf::from("/r/tenants/acme")
        );
        assert!(dir_of(runs, "../x").is_err());
        assert_eq!(of_dir(Path::new("/r/tenants/acme")), "acme");
        assert_eq!(of_dir(Path::new("/r")), "default");
        assert_eq!(of_dir(Path::new("/r/other/acme")), "default");
        assert_eq!(root_of(Path::new("/r/tenants/acme")), PathBuf::from("/r"));
    }

    #[test]
    fn the_gate_serves_tenants_in_turn() {
        use std::sync::{Arc, Mutex};
        let gate = Arc::new(Gate::new(Some(1)));
        let order = Arc::new(Mutex::new(vec![]));
        // One place, held while the others queue up.
        let held = gate.take("noisy", 1);
        let mut threads = vec![];
        for (i, t) in ["noisy", "noisy", "noisy", "quiet"].iter().enumerate() {
            let (g, o) = (gate.clone(), order.clone());
            let t = t.to_string();
            threads.push(std::thread::spawn(move || {
                let _p = g.take(&t, 1);
                o.lock().unwrap().push(t);
                std::thread::sleep(std::time::Duration::from_millis(20));
            }));
            // Arrive in this order.
            std::thread::sleep(std::time::Duration::from_millis(30 + i as u64));
        }
        drop(held);
        for t in threads {
            t.join().unwrap();
        }
        let order = order.lock().unwrap().clone();
        // `noisy` had a place already: `quiet`, who had none, goes first.
        assert_eq!(order[0], "quiet", "{order:?}");
    }
}
