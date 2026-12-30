//! Secrets that a run is given (`token: Secret`, SPEC §2): somebody's own
//! key or token, which comes with the run and not from the machine.
//!
//! What a run holds of one is a name, `secret:3f…`. The secret itself is kept
//! beside the runs, for this user alone, and sealed where
//! `LEASH_ACCOUNTS_KEY` holds a key; it is read back as a request is written,
//! and forgotten once every run that was given it is over. So no journal,
//! message, page or model ever has it, whatever a program does with the value.
//!
//! The name is made from the secret with a number that only this folder has:
//! the same secret has the same name in it, and the name tells nothing.

use crate::ast::{ApiTool, Endpoint, File, Step, Type, Workflow};
use ring::hmac;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// How the name of one begins.
pub const MARK: &str = "secret:";
/// Where they are, beside the runs.
const FOLDER: &str = "secrets";
/// What stands in its place where it is cut out of a text, with the end of its
/// name: a run that is played again has back the one that was there.
pub const GIVEN: &str = "given to the run ";
/// How long one that no run holds is left there, in milliseconds: it was put
/// there for a run that is about to begin.
const MEANWHILE: u64 = 3_600_000;

/// Whether a text is such a name.
pub fn is_name(text: &str) -> bool {
    text.strip_prefix(MARK)
        .is_some_and(|n| n.len() == 32 && n.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Those of a run that is kept nowhere.
fn held_here() -> std::sync::MutexGuard<'static, HashMap<String, String>> {
    static HELD: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    let all = HELD.get_or_init(Default::default).lock();
    all.unwrap_or_else(|e| e.into_inner())
}

/// The number that names are made with: this folder's own, or this process's.
fn salt(runs: Option<&Path>) -> Result<String, String> {
    static HERE: OnceLock<String> = OnceLock::new();
    let Some(runs) = runs else {
        return Ok(HERE.get_or_init(crate::login::own_number).clone());
    };
    let folder = runs.join(FOLDER);
    let path = folder.join(".salt");
    let said = |e: std::io::Error| format!("{}: {e}", path.display());
    let read = || match std::fs::read_to_string(&path) {
        Ok(t) if t.len() == 32 => Ok(Some(t)),
        Ok(_) => Err(format!("{}: it is broken", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(said(e)),
    };
    if let Some(t) = read()? {
        return Ok(t);
    }
    // Written whole beside it, and linked into place: of two that begin at
    // once, both go by the one that was first.
    crate::private::create_dir_all(&folder).map_err(said)?;
    let tmp = folder.join(format!("{}.tmp", crate::login::own_number()));
    crate::private::write(&tmp, crate::login::own_number()).map_err(said)?;
    let there = crate::durable::link(&tmp, &path);
    let _ = std::fs::remove_file(&tmp);
    match there {
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => Err(said(e)),
        _ => read()?.ok_or_else(|| format!("{}: it is gone", path.display())),
    }
}

fn file(runs: &Path, name: &str) -> PathBuf {
    let own = name.strip_prefix(MARK).unwrap_or(name);
    runs.join(FOLDER).join(format!("{own}.json"))
}

/// Who holds one: a folder with an empty file for each run.
fn holders(runs: &Path, name: &str) -> PathBuf {
    file(runs, name).with_extension("runs")
}

/// From here on it is cut out of whatever is written down or shown: as it is,
/// and as an address has it (`/bot{token}/send`).
fn hide(name: &str, secret: &str) {
    let own = name.strip_prefix(MARK).unwrap_or(name);
    crate::redact::register_tenant_key(&format!("{GIVEN}{own}"), secret);
    let sent = crate::live::encoded(secret);
    if sent != secret {
        crate::redact::register_tenant_key(&format!("{GIVEN}{own} as sent"), &sent);
    }
}

/// The secret that was cut out of a text, by what stands in its place.
pub fn cut_out(said: &str, runs: Option<&Path>) -> Option<String> {
    let own = said.strip_prefix(GIVEN)?;
    read(runs, &format!("{MARK}{own}")).ok()
}

/// The name that a secret goes by.
fn named(runs: Option<&Path>, secret: &str) -> Result<String, String> {
    let salt = salt(runs)?;
    let key = hmac::Key::new(hmac::HMAC_SHA256, salt.as_bytes());
    let all = hmac::sign(&key, secret.as_bytes());
    let own = all.as_ref()[..16].iter();
    let own: String = own.map(|b| format!("{b:02x}")).collect();
    Ok(format!("{MARK}{own}"))
}

/// Puts a secret away for a run, and gives the name it goes by.
pub fn keep(runs: Option<&Path>, run: &str, secret: &str) -> Result<String, String> {
    if secret.trim().is_empty() {
        return Err(EMPTY.into());
    }
    let name = named(runs, secret)?;
    hide(&name, secret);
    let Some(runs) = runs else {
        held_here().insert(name.clone(), secret.to_string());
        return Ok(name);
    };
    // The run first: whatever another that ends forgets, it is not this one.
    hold(runs, run, &name)?;
    let path = file(runs, &name);
    let now = crate::inbox::now_ms();
    let v = match crate::accounts::sealed_with() {
        None => json!({"since": now, "held": secret}),
        Some(key) => {
            let place = format!("{name} {now} {}", crate::login::own_number());
            json!({"since": now, "sealed": crate::seals::seal(secret, &key, &place)?})
        }
    };
    let tmp = path.with_extension(format!("{}.tmp", crate::login::own_number()));
    crate::private::write(&tmp, v.to_string())
        .and_then(|()| crate::durable::rename(&tmp, &path))
        .map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(name)
}

/// The secret that goes by a name.
pub fn read(runs: Option<&Path>, name: &str) -> Result<String, String> {
    let gone = || {
        "a secret that this run was given is no longer kept: it is forgotten once the runs that were given it are over. Begin a run with it again".to_string()
    };
    if !is_name(name) {
        // In a test it is what the test gave.
        return Err(gone());
    }
    // Of a run that writes nothing down, whatever folder it is asked for in.
    if let Some(secret) = held_here().get(name) {
        return Ok(secret.clone());
    }
    let path = file(runs.ok_or_else(gone)?, name);
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(gone()),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let v: Value =
        serde_json::from_str(&text).map_err(|_| format!("{}: it is broken", path.display()))?;
    let secret = match v["sealed"].as_str() {
        None => v["held"].as_str().map(str::to_string),
        Some(sealed) => {
            let var = crate::accounts::KEY;
            let key = crate::accounts::sealed_with()
                .ok_or_else(|| format!("the secrets of runs are sealed, and {var} is not set"))?;
            let open = crate::seals::unseal(sealed, &[key])?;
            Some(open.ok_or_else(|| {
                format!("the secrets of runs are sealed with another key than {var} holds")
            })?)
        }
    };
    let secret = secret.ok_or_else(|| format!("{}: it is broken", path.display()))?;
    hide(name, &secret);
    Ok(secret)
}

/// This run holds one: it is kept until the run is over.
fn hold(runs: &Path, run: &str, name: &str) -> Result<(), String> {
    let folder = holders(runs, name);
    let own = if run.is_empty() { "unnamed" } else { run };
    crate::private::create_dir_all(&folder)
        .and_then(|()| crate::durable::replace(&folder.join(own), b""))
        .map_err(|e| format!("{}: {e}", folder.display()))
}

/// Forgets what no run holds any more that still goes on.
pub fn sweep(runs: &Path) {
    let now = crate::inbox::now_ms();
    sweep_by(runs, now, |run, since| {
        !crate::others::lives(runs, run, since, now)
    });
}

/// The same, where `over` says of a run, and since when it holds one,
/// whether it is over.
fn sweep_by(runs: &Path, now: u64, over: impl Fn(&str, u64) -> bool) {
    use std::io::ErrorKind::NotFound;
    let all = std::fs::read_dir(runs.join(FOLDER)).into_iter().flatten();
    for f in all.flatten() {
        let path = f.path();
        if path.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let folder = path.with_extension("runs");
        let (mut held, mut any) = (false, false);
        let by = std::fs::read_dir(&folder);
        // Who holds it is not known: it stays.
        if by.as_ref().is_err_and(|e| e.kind() != NotFound) {
            continue;
        }
        for by in by.into_iter().flatten() {
            any = true;
            let Ok(by) = by else {
                held = true;
                continue;
            };
            let at = by.metadata().and_then(|m| m.modified()).ok();
            let at = at.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
            let since = at.map_or(0, |d| d.as_millis() as u64);
            match over(&by.file_name().to_string_lossy(), since) {
                true => drop(std::fs::remove_file(by.path())),
                false => held = true,
            }
        }
        let since = || {
            let Ok(text) = std::fs::read_to_string(&path) else {
                return now;
            };
            let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
            v["since"].as_u64().unwrap_or(0)
        };
        if held || !any && now.saturating_sub(since()) < MEANWHILE {
            continue;
        }
        // The folder first, which goes only while it is empty: a run that
        // took hold of it meanwhile keeps the secret.
        if !any || std::fs::remove_dir(&folder).is_ok() {
            let _ = std::fs::remove_file(&path);
        }
    }
}

// ---- where they stand in values -------------------------------------------------

/// Whether a value of this type is a secret, or has one in it.
pub fn within(ty: &Type, f: &File) -> bool {
    fn of(ty: &Type, f: &File, seen: &mut Vec<String>) -> bool {
        match f.under(ty) {
            Type::Secret => true,
            Type::Optional(t) | Type::List(t) | Type::Map(t) => of(t, f, seen),
            Type::Tuple(all) => all.iter().any(|t| of(t, f, seen)),
            Type::Named(n) => {
                if seen.contains(n) {
                    return false;
                }
                seen.push(n.clone());
                let Some(d) = f.type_decl(n) else {
                    return false;
                };
                let shapes = d.variants.iter().flat_map(|v| &v.fields);
                (d.fields.iter().chain(shapes)).any(|(_, t)| of(t, f, seen))
            }
            _ => false,
        }
    }
    of(ty, f, &mut vec![])
}

/// The value with each secret in it as `with` makes it.
pub fn each<E>(
    v: Value,
    ty: &Type,
    f: &File,
    with: &mut impl FnMut(&str) -> Result<String, E>,
) -> Result<Value, E> {
    Ok(match (f.under(ty), v) {
        (Type::Secret, Value::String(s)) => Value::String(with(&s)?),
        (Type::Optional(t), v) => each(v, t, f, with)?,
        (Type::List(t), Value::Array(all)) => {
            let all: Result<Vec<_>, E> = all.into_iter().map(|v| each(v, t, f, with)).collect();
            Value::Array(all?)
        }
        (Type::Map(t), Value::Object(m)) => {
            let all: Result<_, E> = (m.into_iter())
                .map(|(k, v)| Ok((k, each(v, t, f, with)?)))
                .collect();
            Value::Object(all?)
        }
        (Type::Tuple(ts), Value::Array(all)) => {
            let all: Result<Vec<_>, E> = (all.into_iter().zip(ts))
                .map(|(v, t)| each(v, t, f, with))
                .collect();
            Value::Array(all?)
        }
        (Type::Named(n), v) => {
            let Some(d) = f.type_decl(n) else {
                return Ok(v);
            };
            let shape = f.variant_of(d, &v).filter(|_| !d.variants.is_empty());
            let fields = shape.map_or(&d.fields, |s| &s.fields);
            let Value::Object(mut m) = v else {
                return Ok(v);
            };
            for (k, t) in fields {
                if let Some(v) = m.get_mut(k) {
                    *v = each(v.take(), t, f, with)?;
                }
            }
            Value::Object(m)
        }
        (_, v) => v,
    })
}

/// The same value with each secret put away for this run and its name in its
/// place. One that is a name already is held by this run too.
pub fn put_away(
    v: Value,
    ty: &Type,
    f: &File,
    runs: Option<&Path>,
    run: &str,
) -> Result<Value, String> {
    each(v, ty, f, &mut |s| match is_name(s) {
        true => {
            read(runs, s)?;
            if let Some(runs) = runs {
                hold(runs, run, s)?;
            }
            Ok(s.to_string())
        }
        false => keep(runs, run, s),
    })
}

/// What a workflow is given, with each secret put away for the run. Only
/// another run (`ours`) gives one by its name: whoever reads the name in a
/// record would else have the secret to act with.
pub fn inputs(
    f: &File,
    wf: &Workflow,
    given: &Value,
    runs: Option<&Path>,
    run: &str,
    ours: bool,
) -> Result<Value, String> {
    if !ours {
        may_be(f, wf, given)?;
    }
    of_each(f, wf, given, |v, ty| put_away(v, ty, f, runs, run))
}

/// Whether what somebody gives as a secret is one.
pub fn may_be(f: &File, wf: &Workflow, given: &Value) -> Result<(), String> {
    of_each(f, wf, given, |v, ty| {
        each(v, ty, f, &mut |s| match s {
            s if s.starts_with(MARK) => {
                Err("this is the name of a secret in the record of a run, not a secret".into())
            }
            s if s.trim().is_empty() => Err(EMPTY.into()),
            _ => Ok(String::new()),
        })
    })
    .map(|_| ())
}

const EMPTY: &str = "a `Secret` is given, and it is an empty text";

/// What a tool answers, with each secret put away for the run before anybody
/// is shown it: that of a sign-in, say (`tool login(...) -> Login`).
pub fn answered(
    f: &File,
    full: &str,
    said: Value,
    runs: Option<&Path>,
    run: &str,
) -> Result<Value, String> {
    let gives = f.contract(full).and_then(|c| c.output.as_ref());
    let Some(ty) = gives.filter(|t| within(t, f)) else {
        return Ok(said);
    };
    match crate::expr::conform_answer(&said, ty, f) {
        Ok(v) => put_away(v, ty, f, runs, run),
        // Which of its texts is the secret is not known.
        Err(why) => {
            let read = |t: &str| serde_json::from_str::<Value>(t).ok();
            let whole = said.as_str().and_then(read);
            let why = without(&why, &whole.unwrap_or(Value::Null));
            Err(without(&why, &said))
        }
    }
}

/// A sentence without the texts of a value.
fn without(why: &str, v: &Value) -> String {
    match v {
        Value::String(s) if s.len() > 3 => why.replace(s.as_str(), "…"),
        Value::Array(all) => all.iter().fold(why.to_string(), |w, v| without(&w, v)),
        Value::Object(m) => m.values().fold(why.to_string(), |w, v| without(&w, v)),
        _ => why.to_string(),
    }
}

/// What a tool is given, with the secrets themselves in it.
pub fn opened(
    f: &File,
    tool: &ApiTool,
    given: &Value,
    runs: Option<&Path>,
) -> Result<Value, String> {
    let mut given = given.clone();
    for (n, ty) in tool.inputs.iter().filter(|(_, ty)| within(ty, f)) {
        if let Some(v) = given.get_mut(n) {
            *v = each(v.take(), ty, f, &mut |s| read(runs, s))?;
        }
    }
    Ok(given)
}

/// Whether a tool is given one.
pub fn takes(f: &File, tool: &ApiTool) -> bool {
    tool.inputs.iter().any(|(_, ty)| within(ty, f))
}

/// The same inputs with the names their secrets have, and nothing kept: to
/// compare them with those of a run.
pub fn named_inputs(f: &File, wf: &Workflow, given: &Value, runs: Option<&Path>) -> Value {
    let named = |v: Value, ty: &Type| {
        each(v, ty, f, &mut |s| match is_name(s) {
            true => Ok(s.to_string()),
            false => named(runs, s),
        })
    };
    of_each(f, wf, given, named).unwrap_or_else(|_| given.clone())
}

fn of_each(
    f: &File,
    wf: &Workflow,
    given: &Value,
    mut with: impl FnMut(Value, &Type) -> Result<Value, String>,
) -> Result<Value, String> {
    let mut given = given.clone();
    for p in wf.params.iter().filter(|p| within(&p.ty, f)) {
        if let Some(v) = given.get_mut(&p.name) {
            *v = with(v.take(), &p.ty).map_err(|m| format!("input `{}`: {m}", p.name))?;
        }
    }
    Ok(given)
}

/// Whether anything of the program is a secret that a run holds.
pub fn any(f: &File) -> bool {
    let given = f.workflows.iter().flat_map(|w| &w.params);
    let tools = f
        .tools
        .iter()
        .flat_map(|e| e.apis.iter().chain(&e.contracts));
    given.map(|p| &p.ty).any(|t| within(t, f))
        || (tools.filter_map(|t| t.output.as_ref())).any(|t| within(t, f))
}

// ---- where a program may have one ---------------------------------------------------

/// What a tool is given of them is the program's to give: an agent is not
/// told of it.
pub fn settle(f: &mut File) {
    let mut ours = vec![];
    for (i, e) in f.tools.iter().enumerate() {
        for (k, t) in e.apis.iter().chain(&e.contracts).enumerate() {
            for (n, _) in t.inputs.iter().filter(|(_, ty)| within(ty, f)) {
                ours.push((i, k, n.clone()));
            }
        }
    }
    for (i, k, n) in ours {
        let e = &mut f.tools[i];
        if let Some(t) = e.apis.iter_mut().chain(&mut e.contracts).nth(k) {
            if !t.own.contains(&n) {
                t.own.push(n);
            }
        }
    }
}

/// Where one stands and has no place: it is given on, by the program, to what
/// a service is asked with, and neither kept, told nor shown.
pub fn misplaced(f: &File) -> Vec<String> {
    let mut out = vec![];
    let mut no = |line: usize, what: String, ty: &Type, why: &str| {
        if within(ty, f) {
            let own = matches!(f.solid(ty), Type::Secret);
            let its = if own { "is" } else { "holds" };
            out.push(format!("line {line}: {what} {its} a `Secret`: {why}"));
        }
    };
    const TOLD: &str = "it is given to a run as it begins, or by a tool, and a run only gives it on (`connect shop with token`, an input of a tool)";
    for t in &f.types {
        if let Some(is) = &t.held.is {
            no(
                t.line,
                format!("type `{}`", t.name),
                is,
                "what it holds is seen by nobody, and so held to nothing: write `Secret` itself",
            );
        }
    }
    for s in &f.signals {
        no(s.line, format!("signal `{}`", s.name), &s.ty, "a signal is kept as it came, and read by whoever may read the runs. Begin a run with the secret");
    }
    for q in &f.queues {
        no(q.line, format!("queue `{}`", q.name), &q.ty, TOLD);
    }
    for m in &f.memories {
        no(m.line, format!("memory `{}`", m.name), &m.ty, TOLD);
    }
    for l in &f.locks {
        for (n, ty) in &l.params {
            no(l.line, format!("`{n}` of lock `{}`", l.name), ty, TOLD);
        }
    }
    for a in &f.agents {
        for p in &a.params {
            no(
                a.line,
                format!("`{}` of agent `{}`", p.name, a.name),
                &p.ty,
                "an agent is told nothing of it: give it to the tool, `tools: [send(key: token)]`",
            );
        }
    }
    for e in &f.tools {
        // The calls of these go to a service, and nothing of them is seen on
        // this machine by anybody else.
        let away = !e.cli && !e.db && !e.hub && !e.builtin && e.command.is_none();
        for t in e
            .apis
            .iter()
            .chain(&e.contracts)
            .filter(|_| !away && !e.workflows)
        {
            for (n, ty) in &t.inputs {
                no(t.line, format!("`{n}` of tool `{}`", t.name), ty, "a program of this machine is given its keys with `env: [...]`: what it is called with is seen by the others");
            }
        }
    }
    for w in &f.workflows {
        for n in &w.body.notes {
            no(n.line, format!("note `{}`", n.name), &n.ty, TOLD);
        }
        if !w.body.exposes.is_empty() || !w.body.routes.is_empty() {
            no(w.line, format!("what workflow `{}` answers at its door", w.name), &w.out_type, "who asks would be given a name that says nothing. A run gives it on, and answers something else");
        }
        fn steps(all: &[Step], no: &mut dyn FnMut(usize, String, &Type, &str)) {
            for s in all {
                match s {
                    Step::Task(t) => no(t.line, format!("the result of task `{}`", t.name), &t.out_type, "a model is never given one, and what it makes up is none"),
                    Step::Ask(a) => no(a.line, "the answer to this `ask`".into(), &a.out_type, "what a person answers is kept with the run. Take it as an input, `token: Secret`"),
                    _ => {}
                }
                for b in s.blocks() {
                    steps(b, no);
                }
            }
        }
        steps(&w.body.steps, &mut no);
    }
    out
}

// ---- the sets that are asked with one ---------------------------------------------

/// The set of this name that is asked with a key of the run (`key: per
/// run`), or whose sign-in has it.
pub fn set<'f>(f: &'f File, name: &str) -> Option<&'f Endpoint> {
    let of = |e: &&Endpoint| e.per_run() && e.account() == name;
    let own = |e: &&Endpoint| e.per_run() && e.name == name;
    f.tools.iter().find(of).or_else(|| f.tools.iter().find(own))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_is_kept_by_a_name_and_forgotten_when_no_run_holds_it() {
        let runs = std::env::temp_dir().join(format!("leash-secrets-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&runs);
        std::fs::create_dir_all(&runs).unwrap();
        let at = Some(runs.as_path());
        let a = keep(at, "r1", "tok-abcdefgh").unwrap();
        assert!(is_name(&a) && !a.contains("abcdefgh"));
        assert_eq!(a, keep(at, "r2", "tok-abcdefgh").unwrap());
        assert_ne!(a, keep(at, "r1", "tok-other-one").unwrap());
        assert_ne!(a, keep(None, "r1", "tok-abcdefgh").unwrap());
        assert_eq!(read(at, &a).unwrap(), "tok-abcdefgh");
        let now = crate::inbox::now_ms();
        sweep_by(&runs, now, |run, _| run == "r1");
        assert_eq!(read(at, &a).unwrap(), "tok-abcdefgh");
        sweep_by(&runs, now, |_, _| true);
        assert!(read(at, &a).unwrap_err().contains("no longer kept"));
        std::fs::remove_dir_all(&runs).unwrap();
    }
}
