//! The runs of a folder, as a person goes through them: what each is, where it
//! stands, what it waits for or why it ended, and what it cost.

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The states a run can be in, as `leash status` says them.
pub const STATES: [&str; 8] = [
    "starting",
    "running",
    "waiting",
    "paused",
    "held",
    "done",
    "failed",
    "cancelled",
];

/// Which runs are wanted.
#[derive(Debug, Clone, Default)]
pub struct Wanted {
    pub state: Option<String>,
    pub workflow: Option<String>,
    /// Those whose program or workflow has this tag.
    pub tag: Option<String>,
    /// Those that began at this time or later, in ms since the epoch.
    pub since: Option<u64>,
    /// No more than this many: those written to last. 0: all.
    pub last: usize,
}

/// Every journal under a folder, whichever tenant's or member's, with when it
/// was last written to: the latest first. Hidden folders are the engine's own.
fn journals(dir: &Path, deep: usize, out: &mut Vec<(SystemTime, PathBuf)>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if e.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        if p.is_dir() {
            if deep > 0 {
                journals(&p, deep - 1, out);
            }
        } else if p.extension().is_some_and(|x| x == "jsonl") {
            // (Of the file, not of the list: Windows keeps that one for later.)
            let at = e.path().metadata().and_then(|m| m.modified());
            out.push((at.unwrap_or(SystemTime::UNIX_EPOCH), p));
        }
    }
}

/// The runs wanted, the last written to first, and how many more there are
/// than `last` let through (journals not opened). A file that is not the
/// journal of a run is passed over.
pub fn list(dir: &Path, w: &Wanted) -> (Vec<Value>, usize) {
    let mut files = vec![];
    // `runs/<member>/tenants/<id>` is as deep as the engine lays them.
    journals(dir, 4, &mut files);
    files.sort_by(|a, b| b.cmp(a));
    let (mut out, mut left) = (vec![], files.len());
    for (_, path) in files {
        if w.last > 0 && out.len() == w.last {
            break;
        }
        left -= 1;
        let journal = path.to_string_lossy().to_string();
        let Ok(s) = crate::status(&journal) else {
            continue;
        };
        // A run accepted a moment ago has nothing written yet; a file with
        // lines and no event in them is somebody's own.
        // (Half a first line, of a run whose machine stopped, has beside it what
        // the run will be begun with.)
        if s["state"] == "starting"
            && path.metadata().is_ok_and(|m| m.len() > 0)
            && !std::path::Path::new(&format!("{journal}.launch")).exists()
        {
            continue;
        }
        if w.state.as_ref().is_some_and(|x| s["state"] != x.as_str())
            || w.workflow
                .as_ref()
                .is_some_and(|x| s["workflow"] != x.as_str())
            || (w.tag.as_ref()).is_some_and(|t| !crate::marks::tagged(&s["marks"], t))
            || w.since
                .is_some_and(|t| s["started_at"].as_u64().unwrap_or(0) < t)
        {
            continue;
        }
        let mut run = json!({
            "id": path.file_stem().and_then(|n| n.to_str()).unwrap_or(""),
            "journal": journal,
            "workflow": s["workflow"],
            "state": s["state"],
            "started_at": s["started_at"],
            "ended_at": s["ended_at"],
            "cost": s["cost"],
            "goes_on": s["goes_on"],
            "why": why(&s),
        });
        for k in ["of", "marks"] {
            if !s[k].is_null() {
                run[k] = s[k].clone();
            }
        }
        out.push(run);
    }
    (out, left)
}

/// The runs of a workflow in this folder itself (a tenant's are its own) that
/// have not ended, by their journals: the first begun first.
pub fn under_way(dir: &Path, workflow: &str) -> Vec<PathBuf> {
    those(dir, workflow, |s| {
        let ended = ["done", "failed", "cancelled"];
        !ended.iter().any(|e| s["state"] == *e)
    })
}

/// Those that a step of a run has stopped (`others::Reach::step`).
pub fn stopped_by(dir: &Path, workflow: &str, step: &str) -> Vec<PathBuf> {
    those(dir, workflow, |s| s["cancelled"]["from"] == step)
}

/// The runs of a workflow that stand so, the first begun first.
fn those(dir: &Path, workflow: &str, so: impl Fn(&Value) -> bool) -> Vec<PathBuf> {
    let mut files = vec![];
    journals(dir, 0, &mut files);
    let mut out: Vec<(u64, PathBuf)> = files
        .into_iter()
        .filter_map(|(_, path)| {
            let s = crate::status(&path.to_string_lossy()).ok()?;
            let of = s["workflow"] == workflow && so(&s);
            of.then(|| (s["started_at"].as_u64().unwrap_or(0), path))
        })
        .collect();
    out.sort();
    out.into_iter().map(|(_, p)| p).collect()
}

fn cut(text: &str, most: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(most) {
        Some((i, _)) => format!("{}…", &line[..i]),
        None => line,
    }
}

/// What a value is, in a few words.
fn said(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => cut(s, 80),
        v => cut(&v.to_string(), 80),
    }
}

fn hour(ms: &Value) -> String {
    ms.as_i64()
        .and_then(chrono::DateTime::from_timestamp_millis)
        .map(|t| t.format("%Y-%m-%d %H:%M UTC").to_string())
        .unwrap_or_default()
}

/// The one thing to know of a run where it stands: what it waits for, who
/// holds it, why it failed, what it gave.
fn why(s: &Value) -> String {
    let first = |k: &str| s[k].as_array().and_then(|a| a.first()).cloned();
    match s["state"].as_str().unwrap_or("") {
        // What it says of itself comes first, where it says something.
        "running" | "starting" if !s["shown"].is_null() => said(&s["shown"]),
        "done" | "cancelled" if s["goes_on"].is_string() => {
            format!("goes on as {}", s["goes_on"].as_str().unwrap_or(""))
        }
        "done" => said(&s["output"]),
        "cancelled" => {
            let by = s["cancelled"]["by"].as_str().unwrap_or("");
            match s["cancelled"]["reason"].as_str().filter(|r| !r.is_empty()) {
                Some(r) => format!("by {by}: {}", cut(r, 80)),
                None => format!("by {by}"),
            }
        }
        "paused" if s["paused"].is_object() => format!("by {}", crate::pause::told(&s["paused"])),
        "paused" => "goes on when it is next played".into(),
        "waiting" => {
            if let Some(q) = first("pending") {
                let d = if q["data"].is_object() {
                    &q["data"]
                } else {
                    &q
                };
                let roles: Vec<&str> = d["roles"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .collect();
                let more = s["pending"].as_array().map_or(0, |p| p.len() - 1);
                let more = if more > 0 {
                    format!(" (and {more} more)")
                } else {
                    String::new()
                };
                let text = d["message"].as_str().unwrap_or("");
                return format!("asks {}: {}{more}", roles.join(", "), cut(text, 80));
            }
            if let Some(l) = first("waits_lock") {
                return format!("for a lock, {}", crate::lock::who(&l["by"]));
            }
            if let Some(w) = first("waits_until") {
                if let (Some(set), whose) = (w["connect"]["set"].as_str(), &w["connect"]["for"]) {
                    let whose = whose.as_str().unwrap_or("");
                    return format!("for {whose} to sign in to `{set}`");
                }
                return format!("until {}", w["cond"].as_str().unwrap_or(""));
            }
            if let Some(w) = first("waits_room") {
                let line = w["limit"].as_str().unwrap_or("");
                return format!("for room under `{line}`, until {}", hour(&w["until"]));
            }
            if let Some(w) = first("waits_for") {
                if let Some(signal) = w["signal"].as_str() {
                    let until = match crate::inbox::looked_at(s, &w) {
                        Some(at) => format!(", until {}", hour(&at.into())),
                        None => String::new(),
                    };
                    return format!("for the signal {signal}{until}");
                }
            }
            match hour(&s["wakes_at"]) {
                h if h.is_empty() => String::new(),
                h => format!("until {h}"),
            }
        }
        _ => said(&s["reason"]),
    }
}
