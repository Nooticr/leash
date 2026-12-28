//! `wait until desk.free > 0 timeout 3d -> held` (`until.rs`): the condition
//! is asked of the notes, the queues and the figures as they stand now, each time the run
//! is played. What it was asked of when it held is what the run goes on with.
//!
//! `connect calendar for user timeout 2d` is one of them: what it waits for is
//! that a person is signed in at a service (`src/accounts.rs`). So is `wait
//! until !archive.status(id).alive timeout 1d`: another run (`others.rs`).

use super::*;
use crate::ast::WaitHeld;

fn late(why: String) -> Stop {
    Stop::Failed(crate::failure::coded(crate::failure::TIMED_OUT, why))
}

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
        // Whether they came or not: what follows is on nobody else's account.
        let mut who = None;
        if let Some(c) = &w.connect {
            let looks = self.looked_at(w).map_err(Stop::Failed)?;
            if let Some((_, Some(whose))) = looks.into_iter().next() {
                self.acts_for(&c.set, &whose);
                who = Some(whose);
            }
        }
        self.refresh_figures();
        if let Some(b) = &w.out_name {
            self.bind(b, Value::Bool(held));
        } else if let (Some(c), false) = (&w.connect, held) {
            return Err(late(format!(
                "`{}`: {} did not sign in to `{}` within {}",
                w.cond_src,
                who.as_deref().unwrap_or("nobody"),
                c.set,
                w.timeout
            )));
        } else if !held {
            return Err(late(format!(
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
            let id = match (&l.key, self.file.queue(&l.queue)) {
                (Some(key), _) if w.connect.is_some() => {
                    let whose = crate::memory::key_of(&self.eval(key)?)?;
                    if whose.trim().is_empty() {
                        return Err("it says nobody's name".into());
                    }
                    Some(whose)
                }
                (Some(key), Some(q)) => {
                    let of = json!({ q.by.clone(): self.eval(key)? });
                    Some(crate::keep::identity(&of, &q.by)?)
                }
                (Some(which), None) if self.is_run(&l.queue) => Some(self.eval(which)?.to_string()),
                (Some(key), None) => Some(crate::memory::key_of(&self.eval(key)?)?),
                (None, _) => None,
            };
            // Whoever has signed in is written down by the name of the account.
            let its = w.connect.as_ref();
            let its = its.and_then(|c| crate::accounts::of(self.file, &c.set));
            out.push((its.unwrap_or(&l.queue).to_string(), id));
        }
        Ok(out)
    }

    /// Whether what a condition looks at is a run of this workflow.
    fn is_run(&self, name: &str) -> bool {
        self.file.workflow(name).is_some() && self.file.memory(name).is_none()
    }

    /// The runs its condition reads, and what it reads of each.
    fn runs_read(&self, w: &WaitHeld, looks: &[(String, Option<String>)]) -> Vec<Value> {
        let runs = w.looks.iter().zip(looks);
        let runs = runs.filter(|(l, _)| w.connect.is_none() && self.is_run(&l.queue));
        runs.map(|(l, (workflow, which))| {
            let which: Value =
                serde_json::from_str(which.as_deref().unwrap_or("null")).unwrap_or_default();
            json!({"workflow": workflow, "which": which, "one_per": self.is_one_per(workflow),
                   "fields": crate::expr::fields_read(&w.cond, &l.bind)})
        })
        .collect()
    }

    /// How each of them stands now, under the name the condition has for it.
    /// Of the runs among them, what is written down of that.
    fn queues_now(
        &mut self,
        w: &WaitHeld,
        looks: &[(String, Option<String>)],
    ) -> Result<Vec<Value>, String> {
        let mut runs = vec![];
        for (l, (queue, id)) in w.looks.iter().zip(looks) {
            if w.connect.is_some() {
                let is = self.is_connected(queue, id.as_deref().unwrap_or(""));
                self.bind(&l.bind, is.into());
                continue;
            }
            if self.is_run(queue) {
                let which = id.as_deref().unwrap_or("null");
                let which: Value = serde_json::from_str(which).unwrap_or_default();
                let stands = self.stands(queue, &which)?;
                runs.push(
                    json!({"workflow": queue, "which": which, "run": stands["run"],
                                 "state": stands["state"], "alive": stands["alive"]}),
                );
                self.bind(&l.bind, stands);
                continue;
            }
            let board = self
                .board
                .clone()
                .ok_or("nothing is kept between runs here")?;
            let now = self.clock();
            let stands = match (id, self.file.queue(queue)) {
                (Some(id), Some(q)) => crate::until::status(q, id, &*board, now)?,
                (Some(key), None) => {
                    crate::until::record(queue, key, &*board, now)?["value"].clone()
                }
                (None, _) => crate::until::figures(queue, &*board, now)?,
            };
            self.bind(&l.bind, stands);
        }
        Ok(runs)
    }

    fn ask_board(&mut self, w: &'a WaitHeld, a: &str, p: &str) -> R<bool> {
        let shown = w.shown();
        let fail = |m: String| Stop::Failed(format!("`{shown}`: {m}"));
        let looks = self.looked_at(w).map_err(&fail)?;
        // How it stood is read before it is asked: what changes meanwhile is
        // asked again.
        let begins = match self.journal.recorded(a, "until.waiting", 0) {
            Some(_) => None,
            None => {
                let holder = self.holder.clone();
                let mut reads = match &w.connect {
                    Some(_) => json!({"figures": [], "notes": [], "accounts": looks}),
                    None => crate::until::reads(self.file, &w.cond, &looks, &self.kept_wf, &holder),
                };
                let runs = self.runs_read(w, &looks);
                if !runs.is_empty() {
                    reads["runs"] = json!(runs);
                }
                let now = self
                    .journal
                    .with(|j| crate::until::now_of(&j.events, &reads));
                let board = self.board.as_ref();
                let stood = board.map(|b| crate::until::stands(&**b, [&now], self.clock()));
                Some((reads, stood))
            }
        };
        let mut runs = vec![];
        let (holds, anew) = self
            .on_live_notes(|now| {
                let holds = match now.queues_now(w, &looks) {
                    Ok(seen) => {
                        runs = seen;
                        now.ev(&w.cond)
                    }
                    Err(m) => Err(fail(m)),
                };
                for l in &w.looks {
                    now.scopes.last_mut().unwrap().remove(&l.bind);
                }
                holds
            })
            .map_err(fail)?;
        let held = match holds? {
            Value::Bool(b) => b,
            v => return Err(fail(format!("it is {v}, not true or false"))),
        };
        let mut d = json!({"def": w.def});
        if let (Some(c), Some((_, Some(whose)))) = (&w.connect, looks.first()) {
            let set = crate::accounts::of(self.file, &c.set).unwrap_or(&c.set);
            d["connect"] = json!({"set": set, "for": whose});
        }
        if !anew.is_empty() {
            d["notes"] = Value::Object(anew);
        }
        if !runs.is_empty() {
            d["runs"] = json!(runs);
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
                let mut d = json!({"cond": w.cond_src, "reads": reads, "stood": stood, "for": said,
                           "until": self.clock() + within, "def": w.def});
                // Who is asked to sign in, where, and what for: told to
                // whoever shows it to them, with the link (`account.asked`).
                if let (Some(c), Some((_, Some(whose)))) = (&w.connect, looks.first()) {
                    let why = c.why.as_ref().map(|why| self.render(why));
                    let set = crate::accounts::of(self.file, &c.set).unwrap_or(&c.set);
                    d["connect"] = json!({"set": set, "for": whose, "why": why});
                }
                let wait = json!({"addr": a, "connect": d["connect"], "until": d["until"]});
                self.emit(a, p, "until.waiting", 0, d);
                if wait["connect"].is_object() {
                    let mut asked = wait["connect"].clone();
                    let runs = self.board.as_ref().and_then(|b| b.folder());
                    let id = self.own_id();
                    let url = runs.and_then(|r| crate::accounts::link_of(&r, &id, &wait, false));
                    if let Some(url) = url {
                        asked["url"] = url.into();
                    }
                    self.emit(a, p, "account.asked", 0, asked);
                }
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
