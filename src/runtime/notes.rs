//! What a run reads of its notes once it has begun.
//!
//! It reads them as it begins, and goes by that to its end. Two things make
//! it read them anew. A lock taken: whoever held it before may have written
//! them, and what is done under a lock is done on what stands there now. And
//! branches that are over (`parallel`, `for … parallel`, `race`): what they
//! wrote is what the run holds from then on. Both are read back from the
//! journal when the run is played again.

use super::*;

/// The notes some steps hold, and the version of each.
pub(super) struct Kept {
    values: Vec<(String, Value)>,
    versions: HashMap<String, u64>,
}

impl<'a, 'h> Runtime<'a, 'h> {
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
        let mut left: HashMap<String, (u64, Value)> = HashMap::new();
        self.journal.with(|j| {
            let mut one = |name: &str, version: &Value, value: &Value| {
                let version = version.as_u64().unwrap_or(0);
                if left.get(name).is_none_or(|(v, _)| *v <= version) {
                    left.insert(name.to_string(), (version, value.clone()));
                }
            };
            let its = |e: &&Value| by(e["addr"].as_str().unwrap_or(""));
            for kind in ["lock.taken", "until.held", "until.timeout"] {
                for e in j.of_kind(kind).filter(its) {
                    for (name, n) in e["data"]["notes"].as_object().into_iter().flatten() {
                        one(name, &n["version"], &n["value"]);
                    }
                }
            }
            for e in j.of_kind("note.written").filter(its) {
                let d = &e["data"];
                one(d["note"].as_str().unwrap_or(""), &d["version"], &d["now"]);
            }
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
