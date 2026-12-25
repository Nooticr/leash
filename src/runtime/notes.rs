//! What a run reads of its notes once it has begun.
//!
//! It reads them as it begins, and goes by that to its end. Two things make
//! it read them anew. A lock taken: whoever held it before may have written
//! them, and what is done under a lock is done on what stands there now. And
//! branches that are over (`parallel`, `for … parallel`, `race`): what they
//! wrote is what the run holds from then on. Both are read back from the
//! journal when the run is played again.

use super::*;

/// The data of this case: the sets that each run has of its own (`notes
/// claim per run`). What is written goes on the run's journal, and is taken up
/// from there by whoever plays the run on.
#[derive(Default)]
pub(super) struct Case {
    board: crate::board::MemoryBoard,
    /// How many times something was written, for a branch that waits for it;
    /// and whether any step of the program does.
    wrote: std::sync::atomic::AtomicU64,
    watched: AtomicBool,
}

impl Case {
    pub fn wrote(&self) -> u64 {
        self.wrote.load(Ordering::SeqCst)
    }
}

/// The notes some steps hold, and the version of each.
pub(super) struct Kept {
    values: Vec<(String, Value)>,
    versions: HashMap<String, u64>,
}

impl<'a, 'h> Runtime<'a, 'h> {
    /// Asks this of where the notes of a set are: the run, or the board.
    pub(super) fn kept_where(
        &self,
        set: Option<&str>,
        key: &str,
        op: &crate::keep::Op,
    ) -> Result<Value, String> {
        use crate::keep::Op;
        if !set.is_some_and(|s| self.file.per_run(s)) {
            let board = self
                .board
                .as_ref()
                .ok_or("this run has nowhere to keep it")?;
            return crate::board::kept(&**board, key, op, self.clock());
        }
        // (Its board goes with this process: what a step was answered is on
        // the run's own record, and is not kept a second time by its key.)
        let done = crate::board::kept(&self.case.board, "", op, self.clock())?;
        if matches!(op, Op::Write { .. }) && self.case.watched.load(Ordering::SeqCst) {
            self.case.wrote.fetch_add(1, Ordering::SeqCst);
        }
        Ok(done)
    }

    /// The case as the journal has it, for one that is played on.
    pub(super) fn case_taken_up(&mut self) {
        use crate::board::Board;
        if !self.file.shared_notes.iter().any(|s| s.per_run) {
            return;
        }
        let watched = crate::until::waited_for(self.file);
        self.case.watched.store(watched, Ordering::SeqCst);
        let left = self.journal.with(|j| crate::until::case(&j.events, None));
        let taken = self.case.board.keep(&mut |m| {
            if !m.is_object() {
                *m = json!({});
            }
            m["notes"] = left.clone();
            Ok(Value::Null)
        });
        taken.expect("it is in memory");
    }

    /// What the board holds now of the notes this workflow reads, where it is
    /// not what the run holds: `{"known.users": {"value", "version"}}`.
    pub(super) fn notes_anew(&mut self) -> Result<serde_json::Map<String, Value>, String> {
        let seen = self.note_versions.lock().unwrap().clone();
        let mut now = serde_json::Map::new();
        if seen.is_empty() {
            return Ok(now);
        }
        let file = self.file;
        if seen.keys().any(|n| !n.contains('.')) {
            if let Some(wf) = file.workflow(&self.kept_wf) {
                let holder = self.holder.clone();
                now.extend(self.read_notes(&holder, &wf.body.notes, "")?);
            }
        }
        for set in &file.shared_notes {
            let prefix = format!("{}.", set.name);
            if seen.keys().any(|n| n.starts_with(&prefix)) {
                let held = self.read_notes(&set.name, &set.notes, &prefix)?;
                now.extend(held.into_iter().map(|(n, v)| (format!("{prefix}{n}"), v)));
            }
        }
        now.retain(|name, n| {
            self.note_held(name) != Some(&n["value"])
                || seen.get(name) != n["version"].as_u64().as_ref()
        });
        Ok(now)
    }

    /// The run holds these from here on.
    pub(super) fn notes_seen(&mut self, notes: &Value) {
        for (full, n) in notes.as_object().into_iter().flatten() {
            let version = n["version"].as_u64().unwrap_or(0);
            let (set, name) = match full.split_once('.') {
                Some((set, name)) => (Some(set), name),
                None => (None, full.as_str()),
            };
            self.hold_note(set, name, n["value"].clone());
            self.version_seen(full, version);
        }
    }

    /// What a note became by a line of this run that is read back.
    pub(super) fn note_became(&mut self, line: &Value) -> Value {
        let d = &line["data"];
        if let Some(now) = d.get("now") {
            return now.clone();
        }
        // One more than this run holds of it.
        let full = d["note"].as_str().unwrap_or("");
        let seen = self.note_versions.lock().unwrap().get(full).copied();
        if seen.is_some_and(|v| Some(v + 1) == d["version"].as_u64()) {
            if let Some(mut had) = self.note_held(full).cloned() {
                crate::until::grow(&mut had, &d["value"]);
                return had;
            }
        }
        self.journal
            .with(|j| crate::until::became(j.of_kind("note.written").rev(), line))
    }

    /// The value of a note as the run holds it.
    fn note_held(&self, full: &str) -> Option<&Value> {
        match full.split_once('.') {
            Some((set, name)) => self.globals.get(set)?.get(name),
            None => self.globals.get(full),
        }
    }

    /// A note of its own is read by its name, a shared one in its set's
    /// record.
    pub(super) fn hold_note(&mut self, set: Option<&str>, name: &str, value: Value) {
        match set {
            Some(s) => {
                let rec = self
                    .globals
                    .entry(s.to_string())
                    .or_insert_with(|| json!({}));
                if !rec.is_object() {
                    *rec = json!({});
                }
                rec[name] = value;
            }
            None => {
                self.globals.insert(name.to_string(), value);
            }
        }
    }

    /// The version of a note these steps last read or wrote.
    pub(super) fn version_seen(&self, full: &str, version: u64) {
        let mut seen = self.note_versions.lock().unwrap();
        seen.insert(full.to_string(), version);
    }

    /// For a branch to go on from, on its own.
    pub(super) fn versions_alone(&self) -> Arc<Mutex<HashMap<String, u64>>> {
        Arc::new(Mutex::new(self.note_versions.lock().unwrap().clone()))
    }

    /// Whether the workflow being played reads any note.
    pub(super) fn reads_notes(&self) -> bool {
        !self.note_versions.lock().unwrap().is_empty()
    }

    /// What steps played apart left in the notes: the last that each of them
    /// was written, or read again (under a lock, in a wait until something
    /// holds), by the steps at these places.
    pub(super) fn notes_left(&mut self, by: impl Fn(&str) -> bool) {
        if !self.reads_notes() {
            return;
        }
        let left: HashMap<String, (u64, Value)> = self.journal.with(|j| {
            /// What was read, or the line that wrote it.
            enum Last<'e> {
                Read(&'e Value),
                Wrote(&'e Value),
            }
            let mut left: HashMap<&str, (u64, Last)> = HashMap::new();
            let j: &crate::journal::Journal = j;
            let mut one = |name, version: &Value, last| {
                let version = version.as_u64().unwrap_or(0);
                if left.get(name).is_none_or(|(v, _)| *v <= version) {
                    left.insert(name, (version, last));
                }
            };
            let its = |e: &&Value| by(e["addr"].as_str().unwrap_or(""));
            for kind in ["lock.taken", "until.held", "until.timeout"] {
                for e in j.of_kind(kind).filter(its) {
                    for (name, n) in e["data"]["notes"].as_object().into_iter().flatten() {
                        one(name, &n["version"], Last::Read(&n["value"]));
                    }
                }
            }
            for e in j.of_kind("note.written").filter(its) {
                let d = &e["data"];
                one(
                    d["note"].as_str().unwrap_or(""),
                    &d["version"],
                    Last::Wrote(e),
                );
            }
            let whole = |last| match last {
                Last::Read(v) => v.clone(),
                Last::Wrote(e) => crate::until::became(j.of_kind("note.written").rev(), e),
            };
            let left = left.into_iter();
            left.map(|(name, (version, last))| (name.to_string(), (version, whole(last))))
                .collect()
        });
        for (full, (version, value)) in left {
            // One of a workflow begun in there, which this one does not read;
            // or one that these steps have read since, as it is now.
            let had = self.note_versions.lock().unwrap().get(&full).copied();
            if had.is_some_and(|had| had <= version) {
                let (set, name) = match full.split_once('.') {
                    Some((set, name)) => (Some(set), name),
                    None => (None, full.as_str()),
                };
                self.hold_note(set, name, value);
                self.version_seen(&full, version);
            }
        }
    }

    /// The notes as the run holds them, for branches played one after the
    /// other to begin alike.
    pub(super) fn notes_kept(&self) -> Kept {
        let versions = self.note_versions.lock().unwrap().clone();
        let seen = &versions;
        let mut all: Vec<String> = seen
            .keys()
            .map(|n| n.split('.').next().unwrap_or(n).to_string())
            .collect();
        all.sort_unstable();
        all.dedup();
        let values = (all.into_iter())
            .filter_map(|n| self.globals.get(&n).cloned().map(|v| (n, v)))
            .collect();
        Kept { values, versions }
    }

    pub(super) fn notes_again(&mut self, kept: &Kept) {
        for (name, v) in &kept.values {
            self.globals.insert(name.clone(), v.clone());
        }
        (*self.note_versions.lock().unwrap()).clone_from(&kept.versions);
    }

    /// Something is asked of the notes as they stand now, on the board, and
    /// of the figures: what the steps go on with stays what they had. The
    /// notes that had changed come with the answer.
    pub(super) fn on_live_notes<T>(
        &mut self,
        ask: impl FnOnce(&mut Self) -> T,
    ) -> Result<(T, serde_json::Map<String, Value>), String> {
        self.refresh_figures();
        let anew = self.notes_anew()?;
        let before = self.notes_kept();
        for (full, n) in &anew {
            let (set, name) = match full.split_once('.') {
                Some((set, name)) => (Some(set), name),
                None => (None, full.as_str()),
            };
            self.hold_note(set, name, n["value"].clone());
        }
        let out = ask(self);
        self.notes_again(&before);
        Ok((out, anew))
    }
}
