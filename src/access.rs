//! Who may call a served program's own routes for one tenant.
//!
//! `LEASH_TOKEN` is the operator's: the application that hosts the tenants
//! (it makes them, starts their runs, reads all of them). Before tenant
//! tokens it was the only one, so whoever held it held every tenant. A tenant
//! token opens one tenant's routes (`/tenants/<id>/...`) and nothing else:
//! not another tenant's, not the default tenant's, not the routes that make
//! tenants or issue tokens, not `/metrics`.
//!
//! The operator issues one (`POST /tenants/<id>/tokens`, or `leash tenants
//! <program> token <id> --runs <runs>`) and is shown it once. What is kept is
//! its SHA-256, in `<runs>/.access/<id>.json`: beside the tenants and not in
//! a tenant's own folder, so that nothing that reads or copies a tenant's
//! folder carries a way in. A workspace served in one process has one store
//! for every member; a member served alone has its own, in its runs folder.
//! A token says whose it is (`lt1.<tenant>.<secret>`), so a call reads one
//! tenant's file and never compares against another's.

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// The folder of the stores, under the runs folder `leash serve` was given.
pub const FOLDER: &str = ".access";

/// The prefix of a tenant token, and its version.
const PREFIX: &str = "lt1";

/// How long issuing or revoking waits for another writer of the same store.
const LOCK_WAIT: std::time::Duration = std::time::Duration::from_secs(30);

/// Issuing and revoking are read-modify-writes of one file, by the server
/// and by `leash tenants` alike: one at a time, under the system's lock on
/// a file beside it, so a revoke that ran while a token was issued is never
/// written over with the token it took back.
fn writing<T>(path: &Path, f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    let mut lock = path.as_os_str().to_owned();
    lock.push(".lock");
    crate::durable::locked(
        Path::new(&lock),
        LOCK_WAIT,
        &format!("the token store {}", path.display()),
        f,
    )
}

fn store(root: &Path, tenant: &str) -> Result<PathBuf, String> {
    crate::tenant::check(tenant)?;
    if tenant == crate::tenant::DEFAULT {
        return Err(
            "the default tenant has no tokens of its own: its routes are the operator's (`LEASH_TOKEN`)"
                .into(),
        );
    }
    Ok(root.join(FOLDER).join(format!("{tenant}.json")))
}

/// The tokens a store holds: none when there is no store yet, an error when
/// there is one that cannot be read, so that nothing is written over it (an
/// issue would otherwise keep only the new token, and every other one would
/// be gone without a word).
fn read(path: &Path) -> Result<Vec<Value>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    serde_json::from_str::<Value>(&text)
        .ok()
        .and_then(|v| v["tokens"].as_array().cloned())
        .ok_or_else(|| {
            format!(
                "{}: not a token store (`{{\"tokens\": [...]}}`); it is left as it is: mend or remove it",
                path.display()
            )
        })
}

fn digest(token: &str) -> String {
    Sha256::digest(token.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Every byte compared, whatever the first difference.
pub(crate) fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

/// The tenant a token was issued for, if it is one the store holds now.
pub fn tenant_of(root: &Path, token: &str) -> Option<String> {
    let mut parts = token.splitn(3, '.');
    let (Some(PREFIX), Some(tenant), Some(secret)) = (parts.next(), parts.next(), parts.next())
    else {
        return None;
    };
    if secret.len() < 32 {
        return None;
    }
    let path = store(root, tenant).ok()?;
    let d = digest(token);
    // A store that cannot be read opens nothing.
    read(&path)
        .ok()?
        .iter()
        .any(|t| t["sha256"].as_str().is_some_and(|h| same(h, &d)))
        .then(|| tenant.to_string())
}

/// A new token for a tenant: `{id, tenant, token, made, label}`. The token
/// is in this answer and nowhere else.
pub fn issue(root: &Path, tenant: &str, label: Option<&str>, now: u64) -> Result<Value, String> {
    let path = store(root, tenant)?;
    let mut bytes = [0u8; 32];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut bytes)
        .map_err(|_| "no randomness to make a token from".to_string())?;
    let secret: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let token = format!("{PREFIX}.{tenant}.{secret}");
    let d = digest(&token);
    let id = d[..12].to_string();
    let label = label.map(|l| {
        l.chars()
            .filter(|c| !c.is_control())
            .take(80)
            .collect::<String>()
    });
    writing(&path, || {
        let mut all = read(&path)?;
        all.push(json!({"id": id, "sha256": d, "made": now, "label": label}));
        write(&path, &all)
    })?;
    Ok(json!({"id": id, "tenant": tenant, "token": token, "made": now, "label": label}))
}

/// The tokens of a tenant, never their value or digest.
pub fn list(root: &Path, tenant: &str) -> Result<Vec<Value>, String> {
    let path = store(root, tenant)?;
    Ok(read(&path)?
        .iter()
        .map(|t| json!({"id": t["id"], "made": t["made"], "label": t["label"]}))
        .collect())
}

/// Takes one token back (`Some(id)`), or all of a tenant's: how many went.
pub fn revoke(root: &Path, tenant: &str, id: Option<&str>) -> Result<usize, String> {
    let path = store(root, tenant)?;
    writing(&path, || {
        let mut all = read(&path)?;
        let before = all.len();
        all.retain(|t| id.is_some_and(|id| t["id"] != id));
        let gone = before - all.len();
        if gone > 0 {
            write(&path, &all)?;
        }
        // A revoke is answered only once it would outlive a power cut: a
        // token taken back must not come back with the folder's old entry.
        // Asked again, it flushes again (nothing left to take back).
        let dir = path.parent().expect("a store is in a folder");
        if dir.exists() {
            crate::durable::sync_dir(dir).map_err(|e| {
                format!(
                    "{}: taken back, but the folder could not be flushed ({e}): a power cut now could bring the token back; ask again",
                    dir.display()
                )
            })?;
        }
        Ok(gone)
    })
}

fn write(path: &Path, all: &[Value]) -> Result<(), String> {
    let dir = path.parent().expect("a store is in a folder");
    crate::private::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let text = serde_json::to_string_pretty(&json!({"tokens": all})).unwrap_or_default();
    crate::durable::replace(path, text.as_bytes()).map_err(|e| format!("{}: {e}", path.display()))
}
