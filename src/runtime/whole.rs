//! `together { ... }`: what its steps keep and say, all of it or nothing.
//!
//! The steps are played twice. The first time nothing is kept: what each
//! would write is gathered, and what it would say is worked out and held to
//! its type. Then all that was gathered is one change of the board. The
//! second time each step finds what it was answered, writes its line on the
//! journal, and the signals are said. A run that dies between the two is
//! played again, finds its change on the board, and says the rest.

use super::*;
use crate::ast::Hold;
use crate::keep::{One, Op};

/// The line that says all of it is kept.
pub(super) const KEPT: &str = "together.kept";

/// What the steps of a `together` have gathered, or what they are answered.
#[derive(Default)]
pub(super) struct Whole {
    /// Nothing is kept yet: what a step would do is taken down.
    pub gathers: bool,
    ops: Vec<One>,
    /// What each was answered, by its key on the board.
    kept: serde_json::Map<String, Value>,
    /// The notes written: a step of the block reads them as they were.
    pub noted: Vec<(Option<String>, String, Value, u64)>,
    /// How many signals it says.
    pub says: usize,
}

impl<'a, 'h> Runtime<'a, 'h> {
    pub(super) fn whole_step(&mut self, h: &'a Hold, addr: &str, path: &str, idx: &str) -> R<Flow> {
        let a = format!("{addr}.{}{idx}", h.num);
        let p = format!("{path}/together{idx}");
        let key = format!("{}:{a}", self.run_id);
        let same = |e: &Value| e["data"]["def"].as_u64() == Some(h.def as u64);
        // What the branches of a run write is one after the other, there as
        // on the journal.
        let turn = self.noting.clone();
        let turn = turn.lock().unwrap_or_else(|e| e.into_inner());
        let kept = match self.journal.recorded(&a, KEPT, 0).filter(same) {
            Some(ev) => ev["data"]["kept"].clone(),
            None => match self.stop_here() {
                Ok(()) => self.whole_kept(h, &key, (&a, &p), (addr, path, idx))?,
                // Told to stop once it was kept, and before it was all said.
                Err(stop) => match self.whole_asked(&key) {
                    Value::Null => return Err(stop),
                    kept => kept,
                },
            },
        };
        let kept = kept.as_object().cloned().unwrap_or_default();
        self.whole = Some(Whole {
            kept,
            ..Whole::default()
        });
        let flow = self.steps(&h.steps, addr, path, idx);
        let done = self.whole.take().unwrap_or_default();
        for (set, name, value, version) in done.noted {
            self.noted(set.as_deref(), &name, value, version);
        }
        drop(turn);
        flow
    }

    /// Plays the steps to learn what they would do, and does it at once.
    fn whole_kept(
        &mut self,
        h: &'a Hold,
        key: &str,
        (a, p): (&str, &str),
        (addr, path, idx): (&str, &str, &str),
    ) -> R<Value> {
        self.whole = Some(Whole {
            gathers: true,
            ..Whole::default()
        });
        // One moment for all of it.
        let before = self.frozen;
        self.frozen = Some(before.unwrap_or_else(now_ms));
        let flow = self.steps(&h.steps, addr, path, idx);
        let now = self.clock();
        self.frozen = before;
        let whole = self.whole.take().unwrap_or_default();
        flow?;
        let n = whole.ops.len();
        let kept = match (n, &self.board) {
            (0, _) => json!({}),
            (_, None) => {
                let why = "`together`: this run has nowhere to keep it";
                return Err(Stop::Failed(why.into()));
            }
            (_, Some(board)) => {
                let op = Op::Whole(whole.ops);
                crate::board::kept(&**board, key, &op, now).map_err(|m| {
                    Stop::Failed(format!(
                        "`together`: nothing of it was kept or said, because of {m}"
                    ))
                })?
            }
        };
        let d = json!({"kept": kept, "changes": n, "signals": whole.says, "def": h.def});
        self.emit(a, p, KEPT, 0, d);
        Ok(kept)
    }

    /// What the board was asked for this block, by a run that then died.
    fn whole_asked(&self, key: &str) -> Value {
        let op = Op::Did { key: key.into() };
        let board = self.board.as_ref();
        let said = board.map(|b| crate::board::kept(&**b, "", &op, self.clock()));
        said.and_then(Result::ok).unwrap_or(Value::Null)
    }

    /// Keeps what a step does. None where it is one of several that are kept
    /// together, and they are still being gathered.
    pub(super) fn keep_here(&mut self, key: &str, label: &str, op: Op) -> R<Option<Value>> {
        if let Some(w) = &mut self.whole {
            if w.gathers {
                let (key, label) = (key.to_string(), label.to_string());
                w.ops.push(One { key, label, op });
                return Ok(None);
            }
            if let Some(said) = w.kept.get(key) {
                return Ok(Some(said.clone()));
            }
        }
        let fail = |m: String| Stop::Failed(format!("`{label}`: {m}"));
        let board = self.board.clone();
        let board = board.ok_or_else(|| fail("this run has nowhere to keep it".into()))?;
        let said = crate::board::kept(&*board, key, &op, self.clock()).map_err(fail)?;
        Ok(Some(said))
    }

    /// How many times a note was written already among those that are being
    /// gathered: each is one version more than the run has seen.
    pub(super) fn gathered_writes(&self, of: &str, note: &str) -> u64 {
        let ops = self.whole.iter().flat_map(|w| &w.ops);
        let same = |o: &&One| matches!(&o.op, Op::Write { workflow, name, .. } if workflow == of && name == note);
        ops.filter(same).count() as u64
    }

    /// Whether what stands here is only being gathered.
    pub(super) fn gathers(&self) -> bool {
        self.whole.as_ref().is_some_and(|w| w.gathers)
    }
}
