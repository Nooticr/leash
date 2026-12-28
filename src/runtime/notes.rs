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

/// Of steps played side by side: which of them these are, and the shared
/// notes as they stood when all of them began.
///
/// A test plays them one after the other, and a workflow begun in the second
/// would read what the first wrote: in a run both have begun by then, neither
/// has read the other, and the second write is refused.
#[derive(Clone)]
pub(super) struct Beside {
    at: Arc<Sides>,
    mine: usize,
}

pub(super) struct Sides {
    lanes: Vec<crate::race::Places>,
    /// By name (`desk.taken`): `{"value", "version"}`.
    began: HashMap<String, Value>,
}

impl Beside {
    /// Which of them a step at this place is of.
    fn side(&self, addr: &str) -> Option<usize> {
        match &self.at.lanes[..] {
            [items] if items.begin().all(|p| p.ends_with('[')) => items.lane(addr),
            all => all.iter().position(|p| p.has(addr)),
        }
    }
}

/// What a step waited for before it went on: it is not beside the others any
/// more, but after what it heard of.
const AFTER: [&str; 8] = [
    "lock.taken",
    "wait.done",
    "until.held",
    "signal.received",
    "ask.answered",
    "listen.round",
    "follow.done",
    "watch.done",
];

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
    /// holds), by the steps at these places: those whose address begins with
    /// one of `under`, if `by` says so too.
    pub(super) fn notes_left<'p>(
        &mut self,
        under: impl IntoIterator<Item = &'p str>,
        by: impl Fn(&str) -> bool,
    ) {
        if !self.reads_notes() {
            return;
        }
        let left: HashMap<String, (u64, Value)> = self.journal.with(|j| {
            /// What was read, or the line that wrote it and where it stands.
            enum Last<'e> {
                Read(&'e Value),
                Wrote(usize, &'e Value),
            }
            let mut left: HashMap<&str, (u64, Last)> = HashMap::new();
            let j: &crate::journal::Journal = j;
            let mut one = |name, version: &Value, last| {
                let version = version.as_u64().unwrap_or(0);
                if left.get(name).is_none_or(|(v, _)| *v <= version) {
                    left.insert(name, (version, last));
                }
            };
            for (i, e) in j.beginning(under.into_iter()) {
                let kind = e["kind"].as_str().unwrap_or("");
                let reads = matches!(kind, "lock.taken" | "until.held" | "until.timeout");
                if !(reads || kind == "note.written") || !by(e["addr"].as_str().unwrap_or("")) {
                    continue;
                }
                let d = &e["data"];
                if reads {
                    for (name, n) in d["notes"].as_object().into_iter().flatten() {
                        one(name, &n["version"], Last::Read(&n["value"]));
                    }
                } else {
                    let name = d["note"].as_str().unwrap_or("");
                    one(name, &d["version"], Last::Wrote(i, e));
                }
            }
            let whole = |last| match last {
                Last::Read(v) => v.clone(),
                Last::Wrote(i, e) => {
                    crate::until::became(j.of_kind_before("note.written", i).rev(), e)
                }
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

    /// What the workflows that a task's agent called left in the notes. A
    /// task that is read back, or begun again, plays none of them: each gave
    /// its answer already.
    pub(super) fn notes_of_its_tools(&mut self, a: &str) {
        let any = |j: &mut Journal| j.at(a).any(|e| e["kind"] == "workflow.called");
        if self.reads_notes() && self.journal.with(any) {
            let its = crate::race::Places::at(a);
            self.notes_left(its.begin(), |x| its.has(x));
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

    /// The shared notes as steps that are to be played side by side find them:
    /// in a test, where they are played in turn.
    pub(super) fn sides(&mut self, lanes: &[crate::race::Places]) -> Option<Arc<Sides>> {
        if !self.no_sleep || self.file.shared_notes.is_empty() {
            return None;
        }
        let file = self.file;
        let mut began = HashMap::new();
        for set in &file.shared_notes {
            let prefix = format!("{}.", set.name);
            // One that cannot be read says so where it is.
            let Ok(mut held) = self.read_notes(&set.name, &set.notes, &prefix) else {
                continue;
            };
            self.not_seen(&prefix, &mut held);
            began.extend(held.into_iter().map(|(n, v)| (format!("{prefix}{n}"), v)));
        }
        let lanes = lanes.to_vec();
        Some(Arc::new(Sides { lanes, began }))
    }

    /// Goes on as this one of them, from what stood around them all.
    pub(super) fn as_side(&mut self, of: &Option<Arc<Sides>>, mine: usize, depth: usize) {
        self.sides.truncate(depth);
        if let Some(at) = of.clone() {
            self.sides.push(Beside { at, mine });
        }
    }

    /// Of notes just read (`{"desk.taken": {"value", "version"}}`), what steps
    /// beside these wrote: these have not seen it, and hold what stood there
    /// as all of them began.
    pub(super) fn not_seen(&self, prefix: &str, notes: &mut serde_json::Map<String, Value>) {
        if self.sides.is_empty() {
            return;
        }
        for (name, n) in notes.iter_mut() {
            let full = match name.starts_with(prefix) {
                true => name.clone(),
                false => format!("{prefix}{name}"),
            };
            let wrote = self.journal.with(|j| {
                let mut all = j.of_kind("note.written").rev();
                let last = all.find(|e| e["data"]["note"] == full.as_str());
                last.map(|e| e["addr"].as_str().unwrap_or("").to_string())
            });
            let Some(wrote) = wrote else { continue };
            for b in self.sides.iter().rev() {
                let Some(side) = b.side(&wrote) else { continue };
                let waited = || {
                    self.journal.with(|j| {
                        let its = |e: &Value| b.side(e["addr"].as_str().unwrap_or(""));
                        let after = |k: &&str| j.of_kind(k).any(|e| its(e) == Some(b.mine));
                        AFTER.iter().any(after)
                    })
                };
                if side != b.mine && !waited() {
                    if let Some(was) = b.at.began.get(&full) {
                        *n = was.clone();
                    }
                }
                break;
            }
        }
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
