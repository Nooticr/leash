//! `hold account(id) { ... }`: the steps are played while the run holds the
//! locks named (`lock.rs` says who may have them, on the board).
//!
//! What happens is on the journal: `lock.waiting` when somebody else holds
//! one of them, `lock.taken`, `lock.timeout`, `lock.released`. A run played
//! again goes by it. Where the block has ended, its steps are read back and
//! the board is not asked; where it failed, or its locks were not had in
//! time, so does the step again, for the same reason. Where the run was cut
//! short inside it, the locks are asked for again: the board knows the step,
//! and it holds them still. Where it no longer does (a person let them go),
//! that is one round over, and the next begins.

use super::*;
use crate::lock::{Lop, Want};

/// Whether a step had its locks in time, and in which of its rounds.
enum Had {
    Yes(u32),
    No,
}

/// The steps of this run that wait for a lock or hold one, and are being
/// played now: what they hold will be let go of without anyone coming back.
#[derive(Default, Clone)]
pub(super) struct Active(Arc<Mutex<HashSet<String>>>);

impl Active {
    fn with<T>(&self, f: impl FnOnce(&mut HashSet<String>) -> T) -> T {
        f(&mut self.0.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

impl<'a, 'h> Runtime<'a, 'h> {
    /// `said = hold deploy { ... yield x }`: what its steps hand out, whether
    /// they are those of its block or of its `else`.
    pub(super) fn hold_named(&mut self, h: &'a Hold, addr: &str, path: &str, idx: &str) -> R<Flow> {
        let Some(b) = &h.bind else {
            return self.hold_step(h, addr, path, idx);
        };
        self.yields.push(vec![]);
        let flow = self.hold_step(h, addr, path, idx);
        let out = self.yields.pop().unwrap_or_default();
        let flow = flow?;
        self.bind(b, out.into_iter().last().unwrap_or(Value::Null));
        Ok(flow)
    }

    fn hold_step(&mut self, h: &'a Hold, addr: &str, path: &str, idx: &str) -> R<Flow> {
        let a = format!("{addr}.{}{idx}", h.num);
        let p = format!("{path}/{}{idx}", h.on[0].lock);
        // The rounds over: it holds nothing of them any more.
        let mut n = 0;
        loop {
            let same = |e: &Value| e["data"]["def"].as_u64() == Some(h.def as u64);
            let late = self.journal.recorded(&a, "lock.timeout", n);
            let gone = self.journal.recorded(&a, "lock.released", n);
            match (late.filter(same), gone.filter(same)) {
                (Some(e), _) => {
                    return match &h.els {
                        Some(els) => self.apart(els, addr, path, idx),
                        None => Err(late_said(h, &e["data"]["by"])),
                    }
                }
                (_, Some(e)) if e["data"]["ended"] == true => {
                    return self.held_steps(h, addr, path, idx)
                }
                (_, Some(e)) if e["data"]["failed"].is_string() => {
                    let why = e["data"]["failed"].as_str().unwrap_or("");
                    return Err(Stop::Failed(why.to_string()));
                }
                _ => {}
            }
            let over = ["lock.timeout", "lock.released"]
                .iter()
                .any(|k| self.journal.recorded(&a, k, n).is_some());
            if !over {
                break;
            }
            n += 1;
        }
        self.stop_here()?;
        let id = format!("{}:{a}", self.holder());
        let on = self.wants(h)?;
        self.active.with(|l| l.insert(id.clone()));
        let had = self.have(h, &id, &on, &a, &p, n);
        let out = match had {
            Ok(Had::Yes(n)) => {
                let out = self.held_steps(h, addr, path, idx);
                // Parked inside: the run goes on later, and holds them still.
                if !matches!(out, Err(Stop::Waiting)) {
                    let gone = self.lock_op(Lop::Go { id: id.clone() });
                    match gone {
                        Ok(_) => {
                            let mut d = json!({"locks": slots(&on), "ended": out.is_ok(),
                                               "round": n, "def": h.def});
                            if let Err(Stop::Failed(why)) = &out {
                                d["failed"] = json!(why);
                            }
                            self.emit(&a, &p, "lock.released", n, d);
                        }
                        Err(m) if out.is_ok() => {
                            self.active.with(|l| l.remove(&id));
                            return Err(Stop::Failed(format!(
                                "`hold {}`: it could not be let go of: {m}",
                                h.names()
                            )));
                        }
                        Err(_) => {}
                    }
                }
                out
            }
            Ok(Had::No) => match &h.els {
                Some(els) => self.apart(els, addr, path, idx),
                None => Ok(Flow::Next),
            },
            Err(stop) => {
                // Told to stop, or failed, while it waited: its place goes.
                if !matches!(stop, Stop::Waiting) {
                    let _ = self.lock_op(Lop::Go { id: id.clone() });
                }
                Err(stop)
            }
        };
        self.active.with(|l| l.remove(&id));
        out
    }

    /// Whose hold it is: the run; for one a test plays, which has no name,
    /// what began it.
    fn holder(&self) -> String {
        if self.run_id.is_empty() && self.origin.is_object() {
            return format!("run {:x}", key_of(&[&self.origin.to_string()]));
        }
        self.run_id.clone()
    }

    fn lock_op(&self, op: Lop) -> Result<Value, String> {
        let board = self.board.clone().expect("set when the run began");
        crate::board::kept(&*board, "", &crate::keep::Op::Lock(op), self.clock())
    }

    /// Without an `else`, what the steps make is read after the block.
    fn held_steps(&mut self, h: &'a Hold, addr: &str, path: &str, idx: &str) -> R<Flow> {
        match h.els {
            None => self.steps(&h.steps, addr, path, idx),
            Some(_) => self.apart(&h.steps, addr, path, idx),
        }
    }

    fn apart(&mut self, steps: &'a [Step], addr: &str, path: &str, idx: &str) -> R<Flow> {
        self.scopes.push(HashMap::new());
        let out = self.steps(steps, addr, path, idx);
        self.scopes.pop();
        out
    }

    /// The locks asked for, each with its key: two that come to one are one.
    fn wants(&mut self, h: &'a Hold) -> R<Vec<Want>> {
        let mut on: Vec<Want> = vec![];
        for o in &h.on {
            let lock = self.file.lock(&o.lock).expect("checked at compile time");
            let mut key = vec![];
            for (e, (name, ty)) in o.args.iter().zip(&lock.params) {
                let v = self.ev(e)?;
                conform(&v, ty, self.file)
                    .map_err(|m| Stop::Failed(format!("`hold {}`, `{name}`: {m}", o.lock)))?;
                key.push(v);
            }
            let slot = crate::lock::slot(&o.lock, &key);
            match on.iter_mut().find(|w| w.slot == slot) {
                Some(w) => w.shared &= o.shared,
                None => on.push(Want {
                    slot,
                    shared: o.shared,
                    most: lock.most,
                }),
            }
        }
        Ok(on)
    }

    /// Takes them, waiting for as long as the step says.
    fn have(&mut self, h: &'a Hold, id: &str, on: &[Want], a: &str, p: &str, mut n: u32) -> R<Had> {
        let within = h.within.as_deref().unwrap_or(crate::lock::PATIENCE);
        let patience = expr::duration_ms(within).unwrap_or(0).max(0) as u64;
        let fail = |m: String| Stop::Failed(format!("`hold {}`: {m}", h.names()));
        let mut taken = self.journal.recorded(a, "lock.taken", n).is_some();
        let began = Instant::now();
        let (mut nap, mut beat) = (20, Instant::now());
        loop {
            let now = self.clock();
            let (run, by) = (self.holder(), self.kept_wf.clone());
            let take = |next| Lop::Take {
                id: id.to_string(),
                run: run.clone(),
                by: by.clone(),
                on: on.to_vec(),
                next,
            };
            let place = (patience > 0).then_some(now + crate::lock::LOOKING);
            let got = self.lock_op(take(place)).map_err(fail)?;
            if taken && got["again"] != true {
                // It held them when it was cut short, and does not now.
                self.emit(
                    a,
                    p,
                    "lock.released",
                    n,
                    json!({"locks": slots(on), "ended": false, "lost": true, "round": n, "def": h.def}),
                );
                (n, taken) = (n + 1, false);
            }
            if got["held"] == true {
                if !taken {
                    self.emit(
                        a,
                        p,
                        "lock.taken",
                        n,
                        json!({"locks": slots(on), "round": n, "def": h.def}),
                    );
                }
                return Ok(Had::Yes(n));
            }
            if patience > 0 && self.journal.recorded(a, "lock.waiting", n).is_none() {
                self.emit(
                    a,
                    p,
                    "lock.waiting",
                    n,
                    json!({"locks": slots(on), "by": got["by"], "within": within,
                           "until": now + patience, "round": n, "def": h.def}),
                );
            }
            let until = self
                .journal
                .recorded(a, "lock.waiting", n)
                .and_then(|e| e["data"]["until"].as_u64())
                .unwrap_or(now);
            if now >= until {
                self.lock_op(Lop::Go { id: id.to_string() }).map_err(fail)?;
                self.emit(
                    a,
                    p,
                    "lock.timeout",
                    n,
                    json!({"locks": slots(on), "by": got["by"], "within": within, "round": n, "def": h.def}),
                );
                if h.els.is_some() {
                    return Ok(Had::No);
                }
                return Err(late_said(h, &got["by"]));
            }
            if self.parks(&got["by"], began) {
                // Its place is kept for as long as whoever plays parked runs
                // takes to come back to it.
                self.lock_op(take(Some(now + crate::lock::PARKED)))
                    .map_err(fail)?;
                return Err(Stop::Waiting);
            }
            self.stop_here()?;
            std::thread::sleep(Duration::from_millis(if self.no_sleep {
                1
            } else {
                nap.min(until - now)
            }));
            nap = (nap * 2).min(1000);
            if beat.elapsed().as_secs() >= 30 {
                beat = Instant::now();
                self.journal.beat();
            }
        }
    }

    /// Whether waiting here is of no use: whoever is in the way is this run
    /// itself, parked, which goes on only once all of it is; or it has been
    /// long, or another run waits for the place this one is played in, and
    /// the run is played again when the lock is free. In a test no
    /// time goes by here: only a step of the run that is being played now
    /// can let go.
    fn parks(&self, by: &Value, began: Instant) -> bool {
        let me = self.holder();
        let by = by.as_array().map(Vec::as_slice).unwrap_or(&[]);
        let played = self.active.with(|l| {
            by.iter()
                .any(|h| h["id"].as_str().is_some_and(|i| l.contains(i)))
        });
        let others = by.iter().any(|h| h["run"] != me.as_str());
        let time = !self.no_sleep && others;
        let long = began.elapsed().as_millis() as u64 >= self.stay_ms;
        !(played || time) || long || self.wanted.is_some_and(|w| w())
    }

    /// `let id = uuid()`: made once; a run played again reads it back.
    pub(super) fn uuid_step(&mut self, u: &'a Uuid, addr: &str, path: &str, idx: &str) -> R<()> {
        let a = format!("{addr}.{}{idx}", u.num);
        let id = match self.journal.recorded(&a, "uuid.made", 0) {
            Some(e) => e["data"]["value"].clone(),
            None => {
                self.stop_here()?;
                // In a test, the same each time: what it is compared with
                // (`leash test --snapshots`) is written down once.
                let seed = self.no_sleep.then(|| format!("{}:{a}", self.holder()));
                let at = match (self.no_sleep, self.frozen) {
                    (true, None) => 0,
                    _ => self.clock(),
                };
                let id = crate::uuid::new(at, seed.as_deref())
                    .map_err(|m| Stop::Failed(format!("`uuid()`: {m}")))?;
                let id = Value::String(id);
                self.emit(
                    &a,
                    &format!("{path}/{}{idx}", u.name),
                    "uuid.made",
                    0,
                    json!({"value": id, "def": u.def}),
                );
                id
            }
        };
        self.bind(&u.name, id);
        Ok(())
    }
}

/// Why a step without an `else` fails when its time is up.
fn late_said(h: &Hold, by: &Value) -> Stop {
    Stop::Failed(format!(
        "`hold {}`: not had within {}: {}. A run that died without letting go holds it until it is played again, or until a person frees it (`leash locks <program>`)",
        h.names(),
        h.within.as_deref().unwrap_or(crate::lock::PATIENCE),
        crate::lock::who(by)
    ))
}

fn slots(on: &[Want]) -> Vec<String> {
    on.iter()
        .map(|w| format!("{}{}", w.slot, if w.shared { " shared" } else { "" }))
        .collect()
}
