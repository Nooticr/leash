//! How long what a run held is kept: `keep journals 90d` and `redact emails,
//! cards after 7d` in a program's `policy`, carried out on the journals of
//! finished runs by `leash prune` and, hourly, by `leash serve`.
//!
//! Only a run that has ended is touched: a run that waits for a person is
//! read again when they answer. A journal is not edited as it is written;
//! when it is old enough, the text of each event's `data` is rewritten with
//! the personal data in it replaced by a mark (`[email]`), under the turn
//! that answers take, so that nothing is written into it meanwhile. The
//! shape of the journal (its events, their order, their addresses and keys)
//! is not changed, so a scrubbed run still reads as the run it was, and a
//! run forked from it starts from what is left.

use crate::ast::{File, Policy};
use crate::redact::{self, Kind};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// What a program says of how long its journals live.
#[derive(Debug, Clone, Default)]
pub struct Rules {
    /// Finished runs are deleted when this old.
    pub keep: Option<Duration>,
    /// Of each workflow, so many finished runs at most: the older ones go.
    pub last: Option<usize>,
    /// Finished runs lose these kinds of data when this old.
    pub redact: Vec<(Vec<Kind>, Duration)>,
    /// A note nobody has written for this long is cleared (`keep notes`).
    pub keep_notes: Option<Duration>,
    /// A closed item of a queue is dropped this long after it was closed
    /// (`keep carried`).
    pub keep_carried: Option<Duration>,
    /// How long each memory and session is kept, and what it is scrubbed of.
    pub memory: Vec<crate::memory::Rule>,
}

impl Rules {
    pub fn of(file: &File) -> Rules {
        let mut rules = Rules {
            memory: crate::memory::rules(file),
            ..Rules::default()
        };
        let span =
            |d: &str| Duration::from_millis(crate::expr::duration_ms(d).unwrap_or(0).max(0) as u64);
        for rule in &file.policy {
            match rule {
                Policy::KeepJournals(d, _) => {
                    // Several lines: the shortest holds.
                    let d = span(d);
                    rules.keep = Some(rules.keep.map_or(d, |k| k.min(d)));
                }
                Policy::KeepLast(n, _) => {
                    rules.last = Some(rules.last.map_or(*n, |k| k.min(*n)));
                }
                Policy::KeepState(what, d, _) => {
                    let d = span(d);
                    let slot = if what == "notes" {
                        &mut rules.keep_notes
                    } else {
                        &mut rules.keep_carried
                    };
                    *slot = Some(slot.map_or(d, |k| k.min(d)));
                }
                Policy::Redact(kinds, d, _) => {
                    let kinds = kinds.iter().filter_map(|k| Kind::of(k)).collect();
                    rules.redact.push((kinds, span(d)));
                }
                _ => {}
            }
        }
        rules
    }

    pub fn is_empty(&self) -> bool {
        self.keep.is_none()
            && self.last.is_none()
            && self.redact.is_empty()
            && self.keep_notes.is_none()
            && self.keep_carried.is_none()
            && self.memory.is_empty()
    }

    /// What the rules say of what workflows keep between runs, as one
    /// operation on the board: notes and closed items that are old enough
    /// go, and the personal data `redact` names is taken out of those that
    /// are not.
    pub fn kept_op(&self) -> crate::keep::Op {
        let ms = |d: Duration| d.as_millis() as u64;
        crate::keep::Op::Sweep {
            notes_after: self.keep_notes.map(ms),
            carried_after: self.keep_carried.map(ms),
            redact: self
                .redact
                .iter()
                .map(|(k, d)| (k.clone(), ms(*d)))
                .collect(),
            memory: self.memory.clone(),
        }
    }
}

/// What a sweep did, or would do.
#[derive(Debug, Default)]
pub struct Report {
    pub deleted: Vec<PathBuf>,
    pub redacted: Vec<PathBuf>,
    /// Journals left alone though they are old enough, and why.
    pub kept: Vec<(PathBuf, String)>,
}

/// Whether the run has ended: its last event says so.
fn ended(text: &str) -> bool {
    text.lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .and_then(|l| serde_json::from_str::<Value>(l).ok())
        .is_some_and(|ev| {
            matches!(
                ev["kind"].as_str(),
                Some("run.done" | "run.failed" | "run.cancelled" | "score.done")
            )
        })
}

pub fn journals(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let Ok(t) = e.file_type() else { continue };
        let p = e.path();
        if t.is_dir() && depth > 0 {
            journals(&p, depth - 1, out);
        } else if t.is_file() && p.extension().is_some_and(|x| x == "jsonl") {
            out.push(p);
        }
    }
}

/// The files that go with a journal: `run.jsonl.stream`, `.stop`..., and the
/// logs of a process that played it in the background (`run.log`).
fn sidecars(journal: &Path) -> Vec<PathBuf> {
    let (Some(dir), Some(name)) = (journal.parent(), journal.file_name()) else {
        return vec![];
    };
    let prefix = format!("{}.", name.to_string_lossy());
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(&prefix))
        .map(|e| e.path())
        .collect();
    let logs = LOGS.iter().map(|x| journal.with_extension(x));
    out.extend(logs.filter(|l| l.is_file()));
    // Its head, kept apart: a journal deleted on purpose leaves none.
    out.push(crate::chain::head_file(journal));
    out
}

/// What a process that plays a run in the background writes its lines to.
const LOGS: [&str; 2] = ["log", "wake.log"];

/// Takes `kinds` out of what is kept beside a journal: the words said to its
/// agents, and the logs. The pieces of the models' answers go whole: a value
/// is cut across them, where nothing would find it, and the journal has the
/// answers. Whether there was anything to take out.
fn scrub_beside(journal: &Path, kinds: &[Kind], dry: bool) -> Result<bool, String> {
    let name = journal.to_string_lossy().to_string();
    let said = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    let mut touched = false;
    let stream = PathBuf::from(format!("{name}.stream"));
    if stream.is_file() {
        touched = true;
        if !dry {
            std::fs::remove_file(&stream).map_err(|e| said(&stream, e))?;
        }
    }
    let told = PathBuf::from(format!("{name}.told"));
    let logs = LOGS.iter().map(|x| journal.with_extension(x));
    for path in std::iter::once(told.clone()).chain(logs) {
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes);
        let mut new = String::with_capacity(text.len());
        for line in text.split_inclusive('\n') {
            // A word is JSON: read as one, so that what is taken out of it
            // leaves it one.
            let word = (path == told)
                .then(|| serde_json::from_str::<Value>(line).ok())
                .flatten();
            match word {
                Some(mut v) => {
                    redact::walk(&mut v, &mut |s| redact::personal(s, kinds));
                    new.push_str(&format!("{v}\n"));
                }
                None => new.push_str(&redact::personal(line, kinds)),
            }
        }
        if new == text {
            continue;
        }
        touched = true;
        if !dry {
            let tmp = PathBuf::from(format!("{}.scrubbing", path.display()));
            crate::private::write(&tmp, new).map_err(|e| said(&tmp, e))?;
            crate::durable::rename(&tmp, &path).map_err(|e| said(&path, e))?;
        }
    }
    Ok(touched)
}

/// The first line of a journal, and its last: read without what is between.
fn ends(path: &Path) -> Option<(String, String)> {
    use std::io::{BufRead, Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(path).ok()?;
    let mut first = String::new();
    std::io::BufReader::new(&f).read_line(&mut first).ok()?;
    let size = f.metadata().ok()?.len();
    let mut back = 8 * 1024;
    loop {
        let from = size.saturating_sub(back);
        f.seek(SeekFrom::Start(from)).ok()?;
        let mut tail = vec![];
        f.read_to_end(&mut tail).ok()?;
        let tail = String::from_utf8_lossy(&tail).trim_end().to_string();
        if let Some((_, last)) = tail.rsplit_once('\n') {
            return Some((first, last.to_string()));
        }
        if from == 0 {
            return Some((first, tail));
        }
        back *= 8;
    }
}

/// The journals of finished runs beyond the last `n` of their workflow, in
/// the folder they are in: one of a tenant never makes room for another's.
fn older(all: &[PathBuf], n: usize) -> std::collections::HashSet<PathBuf> {
    let mut by: std::collections::HashMap<(PathBuf, String), Vec<(SystemTime, &PathBuf)>> =
        Default::default();
    for p in all {
        let Some((first, last)) = ends(p) else {
            continue;
        };
        if !ended(&last) {
            continue;
        }
        let first: Value = serde_json::from_str(&first).unwrap_or(Value::Null);
        let Some(workflow) = first["data"]["workflow"].as_str() else {
            continue;
        };
        let at = std::fs::metadata(p).and_then(|m| m.modified());
        let folder = p.parent().unwrap_or(Path::new("")).to_path_buf();
        by.entry((folder, workflow.to_string()))
            .or_default()
            .push((at.unwrap_or(SystemTime::UNIX_EPOCH), p));
    }
    let mut out = std::collections::HashSet::new();
    for runs in by.values_mut() {
        runs.sort_by(|a, b| b.cmp(a));
        out.extend(runs.iter().skip(n).map(|(_, p)| (*p).clone()));
    }
    out
}

/// The journals under `dir` (and the folders in it, to a depth of three),
/// kept, scrubbed or deleted as the rules say. With `dry`, nothing is done.
pub fn sweep(dir: &Path, rules: &Rules, dry: bool) -> Report {
    sweep_at(dir, rules, dry, SystemTime::now())
}

pub fn sweep_at(dir: &Path, rules: &Rules, dry: bool, now: SystemTime) -> Report {
    let mut report = Report::default();
    if rules.is_empty() {
        return report;
    }
    let mut all = vec![];
    journals(dir, 3, &mut all);
    all.sort();
    let too_many = rules.last.map(|n| older(&all, n)).unwrap_or_default();
    for path in all {
        let age = std::fs::metadata(&path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| now.duration_since(t).ok())
            .unwrap_or_default();
        let wants_keep = rules.keep.is_some_and(|k| age >= k) || too_many.contains(&path);
        let kinds: Vec<Kind> = rules
            .redact
            .iter()
            .filter(|(_, after)| age >= *after)
            .flat_map(|(k, _)| k.iter().copied())
            .collect();
        if !wants_keep && kinds.is_empty() {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        if !ended(&text) {
            report
                .kept
                .push((path, "the run has not ended".to_string()));
            continue;
        }
        if sidecars(&path)
            .iter()
            .any(|s| s.to_string_lossy().ends_with(".playing"))
        {
            report
                .kept
                .push((path, "a process is playing it".to_string()));
            continue;
        }
        if wants_keep {
            if !dry {
                for s in sidecars(&path) {
                    let _ = std::fs::remove_file(s);
                }
                if std::fs::remove_file(&path).is_err() {
                    continue;
                }
            }
            report.deleted.push(path);
            continue;
        }
        let own = scrub(&path, &text, &kinds, dry);
        let beside = scrub_beside(&path, &kinds, dry);
        match (own, beside) {
            (Err(why), _) | (_, Err(why)) => report.kept.push((path, why)),
            (Ok(false), Ok(false)) => {}
            _ => report.redacted.push(path),
        }
    }
    // What was of a run that is gone is of nobody.
    let mut folders: Vec<&Path> = report.deleted.iter().filter_map(|p| p.parent()).collect();
    folders.dedup();
    if !dry {
        for f in folders {
            crate::others::sweep(f, crate::inbox::now_ms());
        }
    }
    report
}

/// The text of a journal with `kinds` of personal data taken out of what
/// its events hold. `None` when there is nothing to take out.
pub fn scrubbed(text: &str, kinds: &[Kind]) -> Option<String> {
    let mut changed = false;
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let rewritten = serde_json::from_str::<Value>(line)
            .ok()
            .filter(|v| v.is_object() && v.get("data").is_some())
            .and_then(|mut ev| {
                let mut touched = false;
                redact::walk(&mut ev["data"], &mut |s| {
                    let t = redact::personal(s, kinds);
                    touched |= t != s;
                    t
                });
                touched.then(|| ev.to_string())
            });
        match rewritten {
            Some(l) => {
                changed = true;
                out.push_str(&l);
            }
            None => out.push_str(line),
        }
        out.push('\n');
    }
    changed.then_some(out)
}

fn scrub(path: &Path, text: &str, kinds: &[Kind], dry: bool) -> Result<bool, String> {
    if scrubbed(text, kinds).is_none() {
        return Ok(false);
    }
    if dry {
        return Ok(true);
    }
    let name = path.to_string_lossy().to_string();
    // The turn answers take, so that nothing is added while it is rewritten;
    // and what is read is read again under it.
    let _turn = crate::journal::take_turn(&name)?;
    let text = std::fs::read_to_string(path).map_err(|e| format!("{name}: {e}"))?;
    let Some(new) = scrubbed(&text, kinds) else {
        return Ok(false);
    };
    // A chained journal is chained again, and says it was changed.
    let words: Vec<String> = kinds
        .iter()
        .map(|k| format!("{k:?}").to_lowercase())
        .collect();
    let new = crate::chain::resealed(&text, &new, "redact", serde_json::json!({"kinds": words}))
        .map_err(|e| format!("{name}: {e}"))?;
    let head = crate::chain::last_hash(&new);
    let signer = crate::chain::signer_of(&new).ok().flatten();
    // How long it is kept is counted from its last line: this is not one.
    let written = std::fs::metadata(path).and_then(|m| m.modified());
    let tmp = PathBuf::from(format!("{name}.scrubbing"));
    let _ = std::fs::remove_file(&tmp);
    crate::private::write(&tmp, new).map_err(|e| format!("{}: {e}", tmp.display()))?;
    crate::durable::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("{name}: {e}")
    })?;
    if let (Ok(t), Ok(f)) = (written, std::fs::File::options().append(true).open(path)) {
        let _ = f.set_modified(t);
    }
    // Changed on purpose: the head it is held to is the new chain's.
    if let Some(h) = head {
        crate::chain::keep_head(&name, &h, signer.as_ref())?;
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn line(kind: &str, data: Value) -> String {
        json!({"ts": 1, "plan": "p", "addr": "a", "path": "w", "kind": kind, "k": "a|x|0|0", "data": data}).to_string()
    }

    fn journal(dir: &Path, name: &str, ended: bool, body: &str) -> PathBuf {
        let p = dir.join(name);
        let mut text = line("run.started", json!({"inputs": {"to": body}}));
        text.push('\n');
        text.push_str(&line(
            "agent.turn",
            json!({"text": format!("I will write to {body} now")}),
        ));
        text.push('\n');
        if ended {
            text.push_str(&line("run.done", json!({"output": "sent"})));
            text.push('\n');
        }
        std::fs::write(&p, text).unwrap();
        p
    }

    #[test]
    fn a_finished_run_loses_its_personal_data_and_keeps_its_shape() {
        let dir = std::env::temp_dir().join(format!("leash-retention-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let done = journal(&dir, "done.jsonl", true, "ada@example.org");
        let open = journal(&dir, "open.jsonl", false, "ada@example.org");
        let rules = Rules {
            keep: None,
            redact: vec![(vec![Kind::Emails], Duration::from_secs(7 * 86400))],
            ..Default::default()
        };
        // Not old enough: nothing changes.
        assert!(sweep(&dir, &rules, false).redacted.is_empty());
        let later = SystemTime::now() + Duration::from_secs(8 * 86400);
        // Dry: said, not done.
        let r = sweep_at(&dir, &rules, true, later);
        assert_eq!(r.redacted, vec![done.clone()]);
        assert!(std::fs::read_to_string(&done)
            .unwrap()
            .contains("ada@example.org"));
        let r = sweep_at(&dir, &rules, false, later);
        assert_eq!(r.redacted, vec![done.clone()]);
        assert_eq!(r.kept.len(), 1, "{:?}", r.kept);
        let text = std::fs::read_to_string(&done).unwrap();
        assert!(!text.contains("ada@example.org"), "{text}");
        let events: Vec<Value> = text
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(events[0]["data"]["inputs"]["to"], "[email]");
        assert_eq!(events[1]["data"]["text"], "I will write to [email] now");
        assert_eq!(events[1]["addr"], "a");
        assert_eq!(events[2]["kind"], "run.done");
        // A run that has not ended is left to the person it waits for.
        assert!(std::fs::read_to_string(&open)
            .unwrap()
            .contains("ada@example.org"));
        // Done once: nothing more to do.
        assert!(sweep_at(&dir, &rules, false, later).redacted.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn what_is_kept_beside_a_journal_is_scrubbed_with_it() {
        let dir = std::env::temp_dir().join(format!("leash-beside-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut files = vec![];
        // The second journal holds nothing of the kind: what is beside it does.
        for (name, who) in [("r1", "ada@example.org"), ("r2", "nobody")] {
            journal(&dir, &format!("{name}.jsonl"), true, who);
            let word = json!({"to": ["1.1"], "by": "owner", "text": "write to ada@example.org"});
            std::fs::write(dir.join(format!("{name}.jsonl.told")), format!("{word}\n")).unwrap();
            // An address comes in pieces: no line of it holds one.
            std::fs::write(
                dir.join(format!("{name}.jsonl.stream")),
                "{\"text\":\"ada@\"}\n{\"text\":\"example.org\"}\n",
            )
            .unwrap();
            std::fs::write(
                dir.join(format!("{name}.log")),
                "said ada@example.org\nend\n",
            )
            .unwrap();
            files.push(dir.join(format!("{name}.jsonl")));
        }
        let rules = Rules {
            keep: None,
            redact: vec![(vec![Kind::Emails], Duration::from_secs(60))],
            ..Default::default()
        };
        let written = std::fs::metadata(&files[0]).unwrap().modified().unwrap();
        let later = SystemTime::now() + Duration::from_secs(3600);
        assert_eq!(sweep_at(&dir, &rules, true, later).redacted, files);
        assert!(dir.join("r2.jsonl.stream").exists(), "only looked at");
        assert_eq!(sweep_at(&dir, &rules, false, later).redacted, files);
        for e in std::fs::read_dir(&dir).unwrap().flatten() {
            if e.path().is_file() {
                let text = std::fs::read_to_string(e.path()).unwrap();
                let name = e.file_name();
                assert!(!text.contains("ada@"), "{name:?}: {text}");
            }
        }
        let told = crate::tell::said(&files[0].to_string_lossy());
        assert_eq!(told[0].text, "write to [email]");
        assert_eq!(
            std::fs::read_to_string(dir.join("r1.log")).unwrap(),
            "said [email]\nend\n"
        );
        // How long it is kept is counted from its last line, not from this.
        let now = std::fs::metadata(&files[0]).unwrap().modified().unwrap();
        assert_eq!(now, written);
        assert!(sweep_at(&dir, &rules, false, later).redacted.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_finished_run_is_deleted_with_what_goes_with_it() {
        let dir = std::env::temp_dir().join(format!("leash-keep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let done = journal(&dir, "r1.jsonl", true, "x");
        let open = journal(&dir, "r2.jsonl", false, "x");
        std::fs::write(dir.join("r1.jsonl.stream"), "{}").unwrap();
        std::fs::write(dir.join("r1.log"), "what it said").unwrap();
        std::fs::write(dir.join("r10.jsonl"), "not a journal").unwrap();
        let rules = Rules {
            keep: Some(Duration::from_secs(3600)),
            redact: vec![],
            ..Default::default()
        };
        let later = SystemTime::now() + Duration::from_secs(7200);
        let r = sweep_at(&dir, &rules, false, later);
        assert_eq!(r.deleted, vec![done.clone()]);
        assert!(!done.exists() && !dir.join("r1.jsonl.stream").exists());
        assert!(!dir.join("r1.log").exists());
        assert!(open.exists(), "a run that has not ended stays");
        // `r1.jsonl`'s sidecars are `r1.jsonl.*`: not `r10.jsonl`.
        assert!(dir.join("r10.jsonl").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_rules_are_read_from_the_policy() {
        let p = crate::Program::parse(
            r#"
use roles { owner }
policy {
  keep journals 90d
  keep journals for 30d
  redact emails, cards after 7d
  redact phones after 1d
}
agent a { provider: openai model: "m" }
workflow main() -> Text {
  agent: a
  on fail { retry 0 then notify owner "x" then abort }
  task t -> note: Text { goal: "Say hello" ensure note.exists }
  return note
}"#,
        );
        let p = p.unwrap_or_else(|e| panic!("{}", e.join("\n")));
        let rules = Rules::of(&p.file);
        assert_eq!(rules.keep, Some(Duration::from_secs(30 * 86400)));
        assert_eq!(rules.redact.len(), 2);
        assert_eq!(rules.redact[0].0, vec![Kind::Emails, Kind::Cards]);
    }
}
