//! `wait until desk.free > 0 timeout 3d -> held` (`until.rs`): the condition
//! is asked of the notes, the queues and the figures as they stand now, each time the run
//! is played. What it was asked of when it held is what the run goes on with.

use super::*;
use crate::ast::WaitHeld;

impl<'a, 'h> Runtime<'a, 'h> {
    pub(super) fn wait_held(
        &mut self,
        w: &'a WaitHeld,
        addr: &str,
        path: &str,
        idx: &str,
    ) -> R<()> {
        let a = format!("{addr}.{}{idx}", w.num);
        let p = format!("{path}/{}{idx}", w.out_name.as_deref().unwrap_or("wait"));
        let held = match self.held_yet(w, &a) {
            Some(held) => held,
            None => {
                self.stop_here()?;
                self.ask_board(w, &a, &p)?
            }
        };
        self.refresh_figures();
        if let Some(b) = &w.out_name {
            self.bind(b, Value::Bool(held));
        } else if !held {
            return Err(Stop::Failed(format!(
                "`wait until {}`: it did not hold within {}",
                w.cond_src, w.timeout
            )));
        }
        Ok(())
    }

    /// How it ended, if it has: with the notes it ended on.
    fn held_yet(&mut self, w: &WaitHeld, a: &str) -> Option<bool> {
        for (kind, held) in [("until.held", true), ("until.timeout", false)] {
            if let Some(e) = self.journal.recorded(a, kind, 0) {
                if e["data"]["def"].as_u64() == Some(w.def as u64) {
                    self.notes_seen(&e["data"]["notes"]);
                    return Some(held);
                }
            }
        }
        None
    }

    /// Which items and queues its condition reads: the key of each item is
    /// worked out from what the run has.
    fn looked_at(&mut self, w: &WaitHeld) -> Result<Vec<(String, Option<String>)>, String> {
        let mut out = vec![];
        for l in &w.looks {
            let id = match &l.key {
                Some(key) => {
                    let q = self.file.queue(&l.queue).expect("checked at compile time");
                    let of = json!({ q.by.clone(): self.eval(key)? });
                    Some(crate::keep::identity(&of, &q.by)?)
                }
                None => None,
            };
            out.push((l.queue.clone(), id));
        }
        Ok(out)
    }

    /// How each of them stands now, under the name the condition has for it.
    fn queues_now(
        &mut self,
        w: &WaitHeld,
        looks: &[(String, Option<String>)],
    ) -> Result<(), String> {
        for (l, (queue, id)) in w.looks.iter().zip(looks) {
            let board = self
                .board
                .clone()
                .ok_or("nothing is kept between runs here")?;
            let now = self.clock();
            let stands = match id {
                Some(id) => {
                    let q = self.file.queue(queue).expect("checked at compile time");
                    crate::until::status(q, id, &*board, now)?
                }
                None => crate::until::figures(queue, &*board, now)?,
            };
            self.bind(&l.bind, stands);
        }
        Ok(())
    }

    fn ask_board(&mut self, w: &'a WaitHeld, a: &str, p: &str) -> R<bool> {
        let fail = |m: String| Stop::Failed(format!("`wait until {}`: {m}", w.cond_src));
        let looks = self.looked_at(w).map_err(&fail)?;
        // How it stood is read before it is asked: what changes meanwhile is
        // asked again.
        let begins = match self.journal.recorded(a, "until.waiting", 0) {
            Some(_) => None,
            None => {
                let holder = self.holder.clone();
                let reads = crate::until::reads(self.file, &w.cond, &looks, &self.kept_wf, &holder);
                let board = self.board.as_ref();
                let stood = board.map(|b| crate::until::stands(&**b, [&reads], self.clock()));
                Some((reads, stood))
            }
        };
        self.refresh_figures();
        let anew = self.notes_anew().map_err(fail)?;
        let before = self.notes_kept();
        for (full, n) in &anew {
            let (set, name) = match full.split_once('.') {
                Some((set, name)) => (Some(set), name),
                None => (None, full.as_str()),
            };
            self.hold_note(set, name, n["value"].clone());
        }
        let holds = match self.queues_now(w, &looks) {
            Ok(()) => self.ev(&w.cond),
            Err(m) => Err(fail(m)),
        };
        for l in &w.looks {
            self.scopes.last_mut().unwrap().remove(&l.bind);
        }
        self.notes_again(&before);
        let held = match holds? {
            Value::Bool(b) => b,
            v => return Err(fail(format!("it is {v}, not true or false"))),
        };
        let mut d = json!({"def": w.def});
        if !anew.is_empty() {
            d["notes"] = Value::Object(anew);
        }
        if !held {
            if let Some((reads, stood)) = begins {
                let takes = "a condition is waited for up to 10 years (3650d)";
                let (within, said) = self.lasts(
                    &w.long,
                    &w.timeout,
                    "timeout",
                    crate::ast::PARKED_MS as u64,
                    takes,
                )?;
                self.emit(
                    a,
                    p,
                    "until.waiting",
                    0,
                    json!({"cond": w.cond_src, "reads": reads, "stood": stood, "for": said,
                           "until": self.clock() + within, "def": w.def}),
                );
            }
            let begun = self.journal.recorded(a, "until.waiting", 0);
            let until = begun.and_then(|e| e["data"]["until"].as_u64()).unwrap_or(0);
            if self.clock() < until {
                return Err(Stop::Waiting);
            }
            d["after"] = json!(w.timeout);
        }
        self.notes_seen(&d["notes"]);
        self.emit(
            a,
            p,
            if held { "until.held" } else { "until.timeout" },
            0,
            d,
        );
        Ok(held)
    }
}
