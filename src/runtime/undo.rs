//! `undo { ... }`: how what a workflow did is put right when it does not come
//! to its end.
//!
//! Where one stands, nothing is played: it is written down (`undo.ready`),
//! with the values its steps read as they are there. A workflow that then
//! fails, or is told to stop, plays those it wrote down, the last one first;
//! an item of an `isolated` loop that fails plays its own, and is set aside.
//!
//! What happens is on the journal. `undo.begun` says that the workflow is
//! over and why: a run cut short from there on, and played again, plays none
//! of its steps again (what failed might pass this time, over things that
//! have been undone), only what is left to put right. Each one ends with
//! `undo.done` or `undo.failed`; one that fails does not keep the others
//! from being played, and people are told of it.

use super::hands::Given;
use super::*;
use crate::ast::Undo;
use crate::race::Places;

/// What a bare `undo` can put back: the event of each, and where it names
/// what was written.
const WRITES: [(&str, &str); 3] = [
    ("note.written", "note"),
    ("memory.written", "memory"),
    ("queue.put", "queue"),
];

/// One that was written down and not played yet.
struct Left {
    addr: String,
    num: usize,
    idx: String,
    with: HashMap<String, Value>,
}

/// Whose steps are over: a workflow's, those of an item of a loop, or of a
/// branch that was stopped.
pub(super) struct Over<'s> {
    pub(super) addr: &'s str,
    pub(super) path: &'s str,
    /// The item or the branch, after those around it.
    pub(super) idx: &'s str,
    /// Which block of its workflow it is an item of (0: the workflow itself).
    /// Two loops, one after the other, both have a first item, at one place.
    pub(super) seq: u32,
    /// What it is called where people are told of it, if it is not the
    /// workflow.
    pub(super) what: Option<String>,
    /// Why it was given up, where it is not what the run is told.
    pub(super) why: Option<String>,
}

/// The `undo` numbered `num` among these steps, however deep in the workflow.
fn find(steps: &[Step], num: usize) -> Option<&Undo> {
    steps.iter().find_map(|s| match s {
        Step::Undo(u) if u.num == num => Some(u),
        s => s.blocks().into_iter().find_map(|b| find(b, num)),
    })
}

/// The numbers of them all.
fn numbers(steps: &[Step], out: &mut Vec<usize>) {
    for s in steps {
        if let Step::Undo(u) = s {
            out.push(u.num);
        }
        s.blocks().into_iter().for_each(|b| numbers(b, out));
    }
}

pub(super) fn any(steps: &[Step]) -> bool {
    steps
        .iter()
        .any(|s| matches!(s, Step::Undo(_)) || s.blocks().into_iter().any(any))
}

impl<'a, 'h> Runtime<'a, 'h> {
    /// Writes one down. A run that was just told to stop does so too: what
    /// stands ahead of it is done.
    pub(super) fn undo_step(&mut self, u: &'a Undo, addr: &str, path: &str, idx: &str) {
        let a = format!("{addr}.{}{idx}", u.num);
        if self.journal.recorded(&a, "undo.ready", 0).is_some() {
            return;
        }
        let mut with = serde_json::Map::new();
        for w in &u.words {
            if let Some(v) = self.scopes.iter().rev().find_map(|s| s.get(w)) {
                with.insert(w.clone(), v.clone());
            }
        }
        // What puts a call right is done on the account it was made on.
        for set in (self.file.tools.iter()).filter(|e| crate::accounts::is_own(e)) {
            if let Some(whose) = self.account_here(&format!("{}.", set.name)) {
                with.insert(crate::accounts::key(set.account()), whose.into());
            }
        }
        self.emit(
            &a,
            &format!("{path}/undo{idx}"),
            "undo.ready",
            0,
            match u.back.is_empty() {
                true => json!({"with": with, "def": u.def}),
                false => {
                    let mut d = json!({"with": {}, "def": u.def, "back": u.back});
                    let under = self.guarded(u, addr, idx);
                    if !under.is_empty() {
                        d["locks"] = json!(under);
                    }
                    d
                }
            },
        );
    }

    /// The locks that guard what this one puts back, of those that are held.
    fn guarded(&self, u: &Undo, addr: &str, idx: &str) -> Vec<String> {
        if self.held.is_empty() {
            return vec![];
        }
        let mut wrote: Vec<String> = vec![];
        for num in &u.back {
            let of = format!("{addr}.{num}{idx}");
            for (kind, key) in WRITES {
                let e = self.journal.recorded(&of, kind, 0);
                let name = e.and_then(|e| e["data"][key].as_str().map(String::from));
                wrote.extend(name.map(|n| n.split('.').next().unwrap_or("").to_string()));
            }
        }
        let guards = |slot: &&String| {
            let of = slot.split('(').next().unwrap_or("");
            let mut its = self.file.locks.iter().filter(|l| l.named() == of);
            its.any(|l| l.guards.iter().any(|g| wrote.contains(g)))
        };
        self.held.iter().filter(guards).cloned().collect()
    }

    /// Why the workflow at `at` (or the item) was over, if what it did was
    /// already being put right when the run was cut short. One that was told
    /// to stop is walked again: nothing new is done in it.
    pub(super) fn undone(&self, at: &str, seq: u32) -> Option<Stop> {
        let e = self.journal.recorded(at, "undo.begun", seq)?;
        self.begun_then(&e);
        (e["data"]["stopped"] != true)
            .then(|| Stop::Failed(e["data"]["why"].as_str().unwrap_or("").to_string()))
    }

    /// Why an item (at `<loop>[n]`) was set aside, if the loop came to its
    /// end in an earlier play of the run.
    fn was_set_aside(&self, f: &For, addr: &str, idx: &str) -> Option<String> {
        let (at, item) = idx.strip_suffix(']')?.rsplit_once('[')?;
        let n = key_of(&[&f.seq.to_string(), item]);
        let e = self
            .journal
            .recorded(&format!("{addr}{at}"), "item.failed", n)?;
        Some(e["data"]["reason"].as_str().unwrap_or("").to_string())
    }

    /// The steps of an item of a loop: one that fails in an `isolated` loop is
    /// undone alone, before it is set aside.
    pub(super) fn item_steps(&mut self, f: &'a For, addr: &str, path: &str, idx: &str) -> R<Flow> {
        if !f.apart() {
            return self.steps(&f.steps, addr, path, idx);
        }
        // The loop ended without it: what it did is read back, for the notes
        // it left, and it ends as it did.
        if let Some(why) = self.was_set_aside(f, addr, idx) {
            let around = self.aside_for.replace(why.clone());
            let r = self.steps(&f.steps, addr, path, idx);
            self.aside_for = around;
            self.notes_put_back(&f.steps, addr, idx);
            // On record, if there was any: read back.
            if f.again.is_none() {
                let its = Places::under(&f.steps, addr, idx);
                let at = format!("{addr}{idx}");
                self.out_of_hand(&its, (&at, path, f.seq as u32), Given::Failed(&why))?;
            }
            return match r {
                Err(Stop::Cancelled) => r,
                _ => Err(Stop::Failed(why)),
            };
        }
        let of = Over {
            addr,
            path,
            idx,
            seq: f.seq as u32,
            what: None,
            why: None,
        };
        match f.again {
            // Whether it is tried again is not said yet (`tries.rs`).
            Some(_) => self.apart_steps(&f.steps, &of),
            None => self.set_apart(&f.steps, &of),
        }
    }

    /// Those that are set aside if they fail, and the block goes on.
    pub(super) fn set_apart(&mut self, steps: &'a [Step], of: &Over) -> R<Flow> {
        let r = self.apart_steps(steps, of);
        if let (Err(Stop::Failed(why)), false) = (&r, self.spent_out()) {
            self.hands_back(steps, of, Given::Failed(why))?;
        }
        r
    }

    /// What these steps had taken from a queue goes back.
    pub(super) fn hands_back(&mut self, steps: &[Step], of: &Over, how: Given) -> R<()> {
        let its = Places::under(steps, of.addr, of.idx);
        let at = format!("{}{}", of.addr, of.idx);
        self.out_of_hand(&its, (&at, of.path, of.seq), how)
    }

    /// Steps that fail without the workflow failing: an item, a `try`, a way
    /// of a `race ... isolated`. What they had done is put right first.
    pub(super) fn apart_steps(&mut self, steps: &'a [Step], of: &Over) -> R<Flow> {
        if !any(steps) {
            return self.steps(steps, of.addr, of.path, of.idx);
        }
        let r = self.steps_of(steps, of);
        // Stopped, or out of what the whole run may spend: the workflow is
        // over, and undoes all it did.
        if !matches!(r, Err(Stop::Failed(_))) || self.spent_out() {
            return r;
        }
        self.wind_back(steps, of, r)
    }

    /// Its steps, or why it was over in an earlier play of the run.
    fn steps_of(&mut self, steps: &'a [Step], of: &Over) -> R<Flow> {
        match self.undone(&format!("{}{}", of.addr, of.idx), of.seq) {
            Some(why) => Err(why),
            None => self.steps(steps, of.addr, of.path, of.idx),
        }
    }

    /// The steps of a `hold`. What ends them ends what they stand in, too: it
    /// is undone, and what was done under the lock before the lock is let go
    /// of. Whoever has it next finds things as they were.
    pub(super) fn held_undone(&mut self, h: &'a crate::ast::Hold, of: Over) -> R<Flow> {
        if h.whole || !any(&h.steps) {
            return self.steps(&h.steps, of.addr, of.path, of.idx);
        }
        match self.steps_of(&h.steps, &of) {
            r @ Err(Stop::Failed(_) | Stop::Cancelled) => self.wind_back(&h.steps, &of, r),
            r => r,
        }
    }

    /// A branch that was stopped is over, however its last step ended: what it
    /// had done is put right as a run told to stop does it, and not at the end
    /// of the workflow, which goes on without it.
    pub(super) fn branch_back(&mut self, steps: &'a [Step], of: &Over, r: R<Flow>) -> R<Flow> {
        match r {
            Err(Stop::Waiting) => r,
            r => match self.wind_back(steps, of, Err::<(), _>(Stop::Cancelled)) {
                Err(Stop::Waiting) => Err(Stop::Waiting),
                _ => {
                    let why = of.why.as_deref().unwrap_or("it was stopped");
                    self.hands_back(steps, of, Given::Up(why))?;
                    r
                }
            },
        }
    }

    /// What `steps` had written down is played, if `result` says that they
    /// did not come to their end.
    pub(super) fn wind_back<T>(&mut self, steps: &'a [Step], of: &Over, result: R<T>) -> R<T> {
        let Over {
            addr, path, idx, ..
        } = *of;
        let (key, mut its) = (of.seq, vec![]);
        numbers(steps, &mut its);
        let halted = self.halted().unwrap_or_default();
        let (why, stopped) = match &result {
            Err(Stop::Failed(why)) => (why.clone(), false),
            Err(Stop::Cancelled) => (of.why.clone().unwrap_or(halted.reason), true),
            _ => return result,
        };
        if its.is_empty() {
            return result;
        }
        let at = format!("{addr}{idx}");
        let whose = format!("{at}#{key}");
        let mut left = self.left_to_undo(addr, idx, &its);
        // Another run goes on from a point of this one: what was done before
        // it stays done.
        if let (Some(next), true) = (&halted.next, stopped) {
            left.retain(|l| !next.keeps.contains(&l.addr));
        }
        match self.journal.recorded(&at, "undo.begun", key) {
            Some(_) => self.notes_put_back(steps, addr, idx),
            None if left.is_empty() => return result,
            None => {}
        }
        let mut d = json!({"why": why, "stopped": stopped, "of": left.len()});
        if self.journal.recorded(&at, "undo.begun", key).is_none() {
            self.had_begun(&Places::under(steps, addr, idx), &mut d);
        }
        self.emit(&at, path, "undo.begun", key, d);
        // As it was written down: one that goes on after a restart reads the
        // same.
        let begun = self.journal.recorded(&at, "undo.begun", key);
        let told = begun.map(|e| e["data"].clone()).unwrap_or_default();
        let told = [
            (
                crate::failure::REASON,
                json!(told["why"].as_str().unwrap_or(&why)),
            ),
            (crate::failure::STOPPED, json!(told["stopped"] == true)),
        ];
        // What fails while things are put right is not where the workflow broke.
        let mut began = self.began.clone();
        // Played to the end, whoever says stop meanwhile: this is how it stops.
        let winding = std::mem::replace(&mut self.winding, true);
        // Nobody comes back for what was stopped: it is waited for here.
        let at_once = self.at_once;
        self.at_once |= stopped;
        // The time the steps around had was for what they do, not for this.
        let until = self.until.take();
        let own_time = crate::quiet::Due::of(Default::default());
        let mut waits = false;
        for l in left {
            let Some(u) = find(steps, l.num) else {
                continue;
            };
            let p = format!("{path}/undo{}", l.idx);
            let mut with = l.with.clone();
            for (n, v) in &told {
                with.entry(n.to_string()).or_insert_with(|| v.clone());
            }
            match self.undo_one(u, addr, path, l.idx.clone(), with) {
                Ok(()) => self.emit(&l.addr, &p, "undo.done", 0, json!({"def": u.def})),
                Err(Stop::Waiting) if !stopped || self.wants_a_lock(u, addr, &l) => {
                    waits = true;
                    break;
                }
                Err(e) => {
                    let why = match e {
                        Stop::Failed(m) => m,
                        _ => "it waits for an answer, and the run was told to stop".into(),
                    };
                    self.emit(
                        &l.addr,
                        &p,
                        "undo.failed",
                        0,
                        json!({"reason": why, "line": u.line, "of": whose, "def": u.def}),
                    );
                }
            }
        }
        drop(own_time);
        self.until = until;
        (self.winding, self.at_once) = (winding, at_once);
        if waits {
            return Err(Stop::Waiting);
        }
        let not = self.not_undone(&whose);
        if not.is_empty() {
            self.hands_up(began);
            return result;
        }
        // What was done and could not be put right is for a person to see to.
        let said = not.join("; ");
        let roles = self.who_hears();
        let name = self.flows.last().cloned().unwrap_or_default();
        let name = match &of.what {
            Some(what) => format!("{what} of `{name}`"),
            None => format!("`{name}`"),
        };
        let over = match stopped {
            true => "was stopped".to_string(),
            false => format!("failed ({why})"),
        };
        for role in roles {
            let words =
                format!("{name} {over}, and what it had done could not all be put right: {said}");
            self.note(&at, path, &role, &words);
            // The run fails for the same reason: they have been told.
            if at == "1" {
                self.told.store(true, Ordering::SeqCst);
            }
        }
        let after = format!(" (and not put right: {said})");
        if let Some(b) = &mut began {
            b.after = format!("{}{after}", b.after);
        }
        self.hands_up(began);
        result.map_err(|e| match e {
            Stop::Failed(why) => Stop::Failed(format!("{why}{after}")),
            e => e,
        })
    }

    /// Whether this one waits for a lock: it is played once it may be had.
    fn wants_a_lock(&self, u: &Undo, addr: &str, l: &Left) -> bool {
        let its = match u.back.is_empty() {
            true => crate::race::Places::under(&u.steps, addr, &l.idx),
            false => crate::race::Places::at(&l.addr),
        };
        self.undo_waits(|a| its.has(a))
    }

    /// The notes as these steps, and those of their `undo`s that were played,
    /// have left them: a run cut short is not played through them again.
    fn notes_put_back(&mut self, steps: &[Step], addr: &str, idx: &str) {
        let its = crate::race::Places::under(steps, addr, idx);
        self.notes_left(its.begin(), |at| its.has(at));
    }

    /// One of them, with the values it was written down with.
    fn undo_one(
        &mut self,
        u: &'a Undo,
        addr: &str,
        path: &str,
        idx: String,
        with: HashMap<String, Value>,
    ) -> R<()> {
        // Where the workflow failed may be deep in it: none of what stood
        // around that step stands around this one.
        let depth = self.scopes.len();
        if !u.back.is_empty() {
            let at = format!("{addr}.{}{idx}", u.num);
            let ready = self.journal.recorded(&at, "undo.ready", 0);
            let under: Vec<String> = ready
                .iter()
                .flat_map(|e| e["data"]["locks"].as_array().into_iter().flatten())
                .filter_map(|l| l.as_str().map(String::from))
                .filter(|l| !self.held.contains(l))
                .collect();
            if under.is_empty() {
                return self.put_back(u, addr, path, &idx);
            }
            let p = format!("{path}/undo{idx}");
            return self.under_again(&under, (u.num, u.line, u.def), (&at, &p), |me| {
                me.put_back(u, addr, path, &idx)
            });
        }
        self.scopes.push(with);
        let item_at = self.item_at.take();
        let rounds = std::mem::take(&mut self.rounds);
        let reads = std::mem::take(&mut self.round_reads);
        let measures = std::mem::take(&mut self.round_measures);
        let r = self.steps(&u.steps, addr, path, &idx).map(|_| ());
        (self.rounds, self.round_reads, self.round_measures) = (rounds, reads, measures);
        self.item_at = item_at;
        self.scopes.truncate(depth);
        r
    }

    /// `undo` alone: the engine puts back what it kept by the steps it is of,
    /// the last one first. What somebody has changed since stays as it is, and
    /// is said; the others are put back all the same.
    fn put_back(&mut self, u: &'a Undo, addr: &str, path: &str, idx: &str) -> R<()> {
        let at = format!("{addr}.{}{idx}", u.num);
        let p = format!("{path}/undo{idx}");
        let mut not = vec![];
        for (i, num) in u.back.iter().rev().enumerate() {
            let of = format!("{addr}.{num}{idx}");
            let wrote = (WRITES.iter()).find_map(|(k, _)| self.journal.recorded(&of, k, 0));
            // (It never came to that one.)
            let Some(e) = wrote else { continue };
            let done = match e["kind"].as_str() {
                Some("note.written") => self.note_back(&e["data"], &at, &p, i as u32),
                Some("memory.written") => self.memory_back(&e["data"], &at, &p, i as u32),
                _ => self.item_back(&e["data"], &at, &p),
            };
            match done {
                Err(Stop::Failed(why)) => not.push(why),
                other => other?,
            }
        }
        match not.is_empty() {
            true => Ok(()),
            false => Err(Stop::Failed(not.join("; "))),
        }
    }

    fn note_back(&mut self, d: &Value, at: &str, p: &str, n: u32) -> R<()> {
        let full = d["note"].as_str().unwrap_or("").to_string();
        let (set, name) = match full.split_once('.') {
            Some((set, name)) => (Some(set), name),
            None => (None, full.as_str()),
        };
        if self.journal.recorded(at, "note.written", n).is_none() {
            // Written by the program as it was, with no `undo` under it.
            if d["add"] != true && d.get("was").is_none() {
                return Err(Stop::Failed(format!(
                    "`note {full}`: what stood there before was not written down"
                )));
            }
            let op = crate::keep::Op::NoteBack {
                workflow: set.unwrap_or(&self.holder).to_string(),
                name: name.to_string(),
                wrote: d["value"].clone(),
                add: d["add"] == true,
                was: d["was"].clone(),
                run: self.run_id.clone(),
            };
            let key = format!("{}:{at}#back{n}", self.run_id);
            let turn = self.noting.clone();
            let turn = crate::orders::gesture(&turn, &self.orders);
            let res = self.kept_where(set, &key, &op);
            let res = res.map_err(|m| Stop::Failed(format!("`note {full}`: {m}")))?;
            let mut now = json!({"note": full, "add": false, "value": res["value"], "now": res["value"],
                "version": res["version"], "back": true});
            for k in ["shared", "per_run"] {
                if !d[k].is_null() {
                    now[k] = d[k].clone();
                }
            }
            self.emit(at, p, "note.written", n, now);
            drop(turn);
            if let (Some(set), true) = (set, d["per_run"] != true) {
                self.wrote(at, p, crate::when::Wrote::Notes(set))?;
            }
        }
        let e = self.journal.recorded(at, "note.written", n);
        let d = e.map(|e| e["data"].clone()).unwrap_or_default();
        let version = d["version"].as_u64().unwrap_or(0);
        self.hold_note(set, name, d["now"].clone());
        self.version_seen(&full, version);
        Ok(())
    }

    fn item_back(&mut self, d: &Value, at: &str, p: &str) -> R<()> {
        let of = |k: &str| d[k].as_str().unwrap_or("").to_string();
        let shown = format!("`add {}`", of("queue"));
        if d["created"] != true {
            // It was there before, and nothing was added.
            if d["changed"] != true && d["newer"] != true {
                return Ok(());
            }
            return Err(Stop::Failed(format!(
                "{shown}: `{}` was there before this run wrote over it, and stays as it is",
                of("id")
            )));
        }
        let op = crate::keep::Op::ItemBack {
            queue: of("queue"),
            id: of("id"),
            run: self.run_id.clone(),
            by: of("by"),
        };
        let fail = |m: String| Stop::Failed(format!("{shown}: {m}"));
        let board = self.board.clone();
        let board = board.ok_or_else(|| fail("this run has nowhere to keep it".into()))?;
        let key = format!("{}:{at}#back", self.run_id);
        crate::board::kept(&*board, &key, &op, self.clock()).map_err(fail)?;
        self.wrote(at, p, crate::when::Wrote::Queues)
    }

    /// Those written down by the workflow at `addr` (by its item `idx`) and
    /// not played yet, the last one first: of the steps numbered `its`.
    fn left_to_undo(&self, addr: &str, idx: &str, its: &[usize]) -> Vec<Left> {
        self.journal.with(|j| {
            j.of_kind("undo.ready")
                .rev()
                .filter_map(|e| {
                    let a = e["addr"].as_str()?;
                    let (num, at) = own(a, addr, idx)?;
                    if !its.contains(&num) {
                        return None;
                    }
                    let over = ["undo.done", "undo.failed"]
                        .iter()
                        .any(|k| j.recorded(a, k, 0).is_some());
                    (!over).then(|| Left {
                        addr: a.to_string(),
                        num,
                        idx: at.to_string(),
                        with: e["data"]["with"]
                            .as_object()
                            .into_iter()
                            .flatten()
                            .map(|(k, v)| (k.clone(), v.clone()))
                            .collect(),
                    })
                })
                .collect()
        })
    }

    /// What could not be put right as this one was wound up, and why.
    fn not_undone(&self, whose: &str) -> Vec<String> {
        self.journal.with(|j| {
            j.of_kind("undo.failed")
                .filter(|e| e["data"]["of"] == whose)
                .map(|e| {
                    format!(
                        "line {}: {}",
                        e["data"]["line"],
                        e["data"]["reason"].as_str().unwrap_or("")
                    )
                })
                .collect()
        })
    }
}

/// The number and the items of a step at `a`, if it is one of the workflow at
/// `addr` itself, played in its item `idx`.
fn own<'s>(a: &'s str, addr: &str, idx: &str) -> Option<(usize, &'s str)> {
    let rest = a.strip_prefix(addr)?.strip_prefix('.')?;
    let (num, at) = rest.split_at(rest.find('[').unwrap_or(rest.len()));
    (!at.contains('.') && at.starts_with(idx)).then_some((num.parse().ok()?, at))
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_step_is_known_as_the_workflow_s_own() {
        use super::own;
        assert_eq!(own("1.4", "1", ""), Some((4, "")));
        assert_eq!(own("1.4[2]", "1", ""), Some((4, "[2]")));
        assert_eq!(own("1.4[2][0]", "1", "[2]"), Some((4, "[2][0]")));
        assert_eq!(own("1.4[20]", "1", "[2]"), None);
        // One of a workflow it runs is that workflow's.
        assert_eq!(own("1.4.1", "1", ""), None);
        assert_eq!(own("1.4[1].2", "1", ""), None);
        assert_eq!(own("10.4", "1", ""), None);
    }
}
