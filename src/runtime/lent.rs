//! The shared notes of a workflow begun within a run: by `run`, or by an
//! agent it is offered to as a tool. It reads them as it begins, as a run
//! does, and they go on the record there: played again, it reads the same.
//! What it wrote is what the workflow that began it holds from then on.

use super::*;

/// What stood before it: the record of each set, and the versions.
pub(super) struct Lent {
    sets: Vec<(String, Option<Value>)>,
    before: Arc<Mutex<HashMap<String, u64>>>,
    /// The version of each note as the workflow read it.
    read: HashMap<String, u64>,
}

impl<'a, 'h> Runtime<'a, 'h> {
    /// One that runs itself has room for it: every other time it goes down
    /// it goes on with a stack of its own, whatever that of the thread that
    /// began it.
    pub(super) fn workflow(&mut self, wf: &'a Workflow, addr: &str, path: &str) -> R<Value> {
        if !crate::deep::wants_room(wf, path) {
            return self.workflow_lent(wf, addr, path);
        }
        // It goes on for this thread: under the limits that end its waits.
        let (limits, turn) = (crate::quiet::carried(), crate::orders::carried());
        std::thread::scope(|sc| {
            std::thread::Builder::new()
                .stack_size(crate::deep::ROOM)
                .spawn_scoped(sc, || {
                    limits.here();
                    turn();
                    self.workflow_lent(wf, addr, path)
                })
                .map(|played| match played.join() {
                    Ok(v) => v,
                    Err(p) => std::panic::resume_unwind(p),
                })
                .unwrap_or_else(|e| {
                    Err(Stop::Failed(format!("`{}` cannot go deeper: {e}", wf.name)))
                })
        })
    }

    fn workflow_lent(&mut self, wf: &'a Workflow, addr: &str, path: &str) -> R<Value> {
        // The run itself read them as it began.
        if addr == "1" || wf.body.shared.is_empty() {
            return self.workflow_played(wf, addr, path);
        }
        if self.journal.recorded(addr, "workflow.started", 0).is_none() {
            self.stop_here()?;
        }
        let lent = self.lend(wf, addr, path)?;
        let out = self.workflow_played(wf, addr, path);
        self.hand_back(lent);
        out
    }

    fn lend(&mut self, wf: &'a Workflow, addr: &str, path: &str) -> R<Lent> {
        let held = match self.journal.recorded(addr, "notes.read", 0) {
            Some(ev) => ev["data"]["shared"].clone(),
            None => {
                let mut held = serde_json::Map::new();
                for name in &wf.body.shared {
                    let Some(set) = self.file.shared(name) else {
                        continue;
                    };
                    let prefix = format!("{}.", set.name);
                    match self.read_notes(&set.name, &set.notes, &prefix) {
                        Ok(mut n) => {
                            self.not_seen(&prefix, &mut n);
                            held.insert(set.name.clone(), Value::Object(n));
                        }
                        Err(why) => {
                            self.emit(addr, path, "workflow.failed", 0, json!({"reason": why}));
                            return Err(Stop::Failed(why));
                        }
                    }
                }
                let held = Value::Object(held);
                self.emit(addr, path, "notes.read", 0, json!({"shared": held}));
                held
            }
        };
        let mut read = HashMap::new();
        let mut sets = vec![];
        for (set, notes) in held.as_object().into_iter().flatten() {
            let mut record = serde_json::Map::new();
            for (name, n) in notes.as_object().into_iter().flatten() {
                record.insert(name.clone(), n["value"].clone());
                read.insert(format!("{set}.{name}"), n["version"].as_u64().unwrap_or(0));
            }
            let before = self.globals.insert(set.clone(), Value::Object(record));
            sets.push((set.clone(), before));
        }
        let own = Arc::new(Mutex::new(read.clone()));
        Ok(Lent {
            sets,
            before: std::mem::replace(&mut self.note_versions, own),
            read,
        })
    }

    fn hand_back(&mut self, lent: Lent) {
        let wrote: Vec<(String, u64)> = {
            let now = self.note_versions.lock().unwrap();
            now.iter()
                .filter(|(note, v)| lent.read.get(*note) != Some(v))
                .map(|(note, v)| (note.clone(), *v))
                .collect()
        };
        self.note_versions = lent.before;
        for (set, before) in lent.sets {
            let left = match before {
                Some(b) => self.globals.insert(set.clone(), b),
                None => self.globals.remove(&set),
            };
            // A set the one that began it does not read is not held there.
            if !self.globals.contains_key(&set) {
                continue;
            }
            for (note, version) in &wrote {
                let Some(name) = note.strip_prefix(&format!("{set}.")) else {
                    continue;
                };
                if let Some(v) = left.as_ref().map(|l| l[name].clone()) {
                    self.hold_note(Some(&set), name, v);
                    self.version_seen(note, *version);
                }
            }
        }
    }
}
