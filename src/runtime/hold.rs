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

//!
//! A lock of the workspace is held where its members meet (`meet.rs`), which
//! may be a server that does not answer: the step then waits for it as it
//! waits for another run.

use super::*;
use crate::lock::{Lop, Want};
use crate::meet::Meet;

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
                        None => Err(self.late_said(h, &e["data"]["by"])),
                    }
                }
                (_, Some(e)) if e["data"]["ended"] == true => {
                    self.read_under(&a, n);
                    return self.held_steps(h, addr, path, idx);
                }
                (_, Some(e)) if e["data"]["failed"].is_string() => {
                    self.read_under(&a, n);
                    let its = crate::race::Places::under(&h.steps, addr, idx);
                    self.notes_left(|at| its.has(at));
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
        // Told to stop. One that holds them goes on: its steps are wound up
        // under them, and they are let go of. One that never asked has
        // nothing to give back.
        let halted = self.halted().is_some();
        let on_record = |k: &str| self.journal.recorded(&a, k, n).is_some();
        let (took, asked) = (on_record("lock.taken"), on_record("lock.waiting"));
        if halted && !took && !asked {
            return Err(Stop::Cancelled);
        }
        let on = self.wants(h)?;
        let at = self.meet.clone().filter(|_| crate::meet::asked(&on));
        let id = format!("{}:{a}", self.holder(at.as_ref()));
        if halted && !took {
            let _ = self.lock_op(at.as_ref(), Lop::Go { id });
            return Err(Stop::Cancelled);
        }
        self.active.with(|l| l.insert(id.clone()));
        let had = self.have(h, &id, &on, &a, &p, n, at.as_ref());
        let out = match had {
            Ok(Had::Yes(n)) => {
                self.read_under(&a, n);
                self.refresh_figures();
                let out = self.held_steps(h, addr, path, idx);
                // Parked inside: the run goes on later, and holds them still.
                if !matches!(out, Err(Stop::Waiting)) {
                    let mut next = None;
                    let gone = match &at {
                        // What was done under it is done: the run goes on,
                        // and whoever plays it says so later (`unsaid`).
                        Some(m) => Ok(m.let_go(&id, || self.clock()).err()),
                        None => self.lock_op(None, Lop::Go { id: id.clone() }).map(|got| {
                            next = Some(got["next"].clone());
                            None
                        }),
                    };
                    if gone.is_ok() {
                        let next = next.as_ref().and_then(Value::as_array);
                        let next: Option<Vec<&str>> =
                            next.map(|n| n.iter().filter_map(Value::as_str).collect());
                        crate::bell::let_go(&self.house(at.as_ref()), &on, next.as_deref());
                    }
                    match gone {
                        Ok(unsaid) => {
                            let mut d = json!({"locks": slots(&on), "ended": out.is_ok(),
                                               "round": n, "def": h.def});
                            if let Some(why) = unsaid {
                                (d["unsaid"], d["hold"]) = (json!(why), json!(id));
                            }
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
                    let _ = self.lock_op(at.as_ref(), Lop::Go { id: id.clone() });
                }
                Err(stop)
            }
        };
        self.active.with(|l| l.remove(&id));
        out
    }

    /// What its locks belong to, for those of this process that wait for them.
    fn house(&self, at: Option<&Meet>) -> String {
        match at {
            Some(_) => "the workspace".to_string(),
            None => {
                let folder = self.journal.with(|j| j.folder());
                folder.map_or(String::new(), |f| f.display().to_string())
            }
        }
    }

    /// A lock that was not had in time, and who held it: perhaps this run,
    /// in a step of its own.
    fn late_said(&self, h: &Hold, by: &Value) -> Stop {
        let own = [self.holder(None), self.holder(self.meet.as_ref())];
        let mut held = by.as_array().into_iter().flatten().peekable();
        let its = |x: &Value| own.iter().any(|o| x["run"] == o.as_str());
        if held.peek().is_some() && held.all(its) {
            return Stop::Failed(format!(
                "`hold {}`: not had within {}: this run holds it itself, in a step around this one or beside it",
                h.names(),
                h.patience()
            ));
        }
        Stop::Failed(format!(
            "`hold {}`: not had within {}: {}. A run that died without letting go holds it until it is played again, or until a person frees it (`leash locks <program>`)",
            h.names(),
            h.patience(),
            crate::lock::who(by)
        ))
    }

    /// Whose hold it is: the run; for one a test plays, which has no name,
    /// what began it. Where the members of a workspace meet, it says whose
    /// run it is.
    fn holder(&self, at: Option<&Meet>) -> String {
        if self.run_id.is_empty() && self.origin.is_object() {
            return format!("run {:x}", key_of(&[&self.origin.to_string()]));
        }
        match at {
            Some(m) => m.run(&self.run_id),
            None => self.run_id.clone(),
        }
    }

    /// A run that is over holds nothing of the workspace either: asked only
    /// of a run whose journal says that it took or waited for some of it.
    pub(super) fn meet_over(&self) {
        let Some(m) = &self.meet else {
            return;
        };
        let took = |j: &crate::Journal| {
            let mut both = j.of_kind("lock.taken").chain(j.of_kind("lock.waiting"));
            both.any(|e| e["data"]["workspace"] == true)
        };
        if self.journal.with(|j| took(j)) {
            let run = m.run(&self.run_id);
            if let Err(why) = m.op(&Lop::Over { run: run.clone() }, self.clock()) {
                eprintln!(
                    "leash: run {run} is over, and what it may still hold is not let go of: {why}"
                );
            }
        }
    }

    fn lock_op(&self, at: Option<&Meet>, op: Lop) -> Result<Value, String> {
        if let Some(m) = at {
            return m.op(&op, self.clock());
        }
        let board = self.board.clone().expect("set when the run began");
        crate::board::kept(&*board, "", &crate::keep::Op::Lock(op), self.clock())
    }

    /// The notes as they stood when it had its locks: whoever held them
    /// before may have written some.
    fn read_under(&mut self, a: &str, n: u32) {
        if let Some(taken) = self.journal.recorded(a, "lock.taken", n) {
            self.notes_seen(&taken["data"]["notes"]);
        }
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
            let slot = crate::lock::slot(&lock.named(), &key);
            match on.iter_mut().find(|w| w.slot == slot) {
                Some(w) => w.shared &= o.shared,
                None => on.push(Want {
                    slot,
                    shared: o.shared,
                    most: lock.most,
                    workspace: lock.of.is_some(),
                }),
            }
        }
        Ok(on)
    }

    /// Takes them, waiting for as long as the step says.
    #[allow(clippy::too_many_arguments)]
    fn have(
        &mut self,
        h: &'a Hold,
        id: &str,
        on: &[Want],
        a: &str,
        p: &str,
        mut n: u32,
        at: Option<&Meet>,
    ) -> R<Had> {
        // What the journal says of a lock held elsewhere: that it is, and
        // under which name.
        let said = |mut d: Value| {
            if at.is_some() {
                (d["workspace"], d["hold"]) = (json!(true), json!(id));
            }
            d
        };
        let (patience, within) = self.patience(h)?;
        let fail = |m: String| Stop::Failed(format!("`hold {}`: {m}", h.names()));
        let mut taken = self.journal.recorded(a, "lock.taken", n).is_some();
        let began = Instant::now();
        let (mut nap, mut beat) = (20, Instant::now());
        let mut line: Option<crate::bell::Place> = None;
        let mut idle = HashSet::new();
        loop {
            let now = self.clock();
            let (run, by) = (self.holder(at), self.kept_wf.clone());
            let fresh = !taken;
            let take = |next| Lop::Take {
                id: id.to_string(),
                run: run.clone(),
                by: by.clone(),
                on: on.to_vec(),
                next,
                fresh,
            };
            let place = (patience > 0).then_some(now + crate::lock::LOOKING);
            let got = match (self.lock_op(at, take(place)), at) {
                (Ok(got), _) => got,
                // Not had, and by whom it is held cannot be asked.
                (Err(m), Some(_)) => {
                    json!({"held": false, "by": [{"unasked": m}], "unasked": true})
                }
                (Err(m), None) => return Err(fail(m)),
            };
            if taken && got["again"] != true && got["unasked"] != true {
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
                    let mut d = json!({"locks": slots(on), "round": n, "def": h.def});
                    let anew = self.notes_anew().map_err(fail)?;
                    if !anew.is_empty() {
                        d["notes"] = Value::Object(anew);
                    }
                    self.emit(a, p, "lock.taken", n, said(d));
                }
                return Ok(Had::Yes(n));
            }
            if patience > 0 && self.journal.recorded(a, "lock.waiting", n).is_none() {
                self.emit(
                    a,
                    p,
                    "lock.waiting",
                    n,
                    said(
                        json!({"locks": slots(on), "by": got["by"], "within": within,
                                "until": now + patience, "round": n, "def": h.def}),
                    ),
                );
            }
            let until = self
                .journal
                .recorded(a, "lock.waiting", n)
                .and_then(|e| e["data"]["until"].as_u64())
                .unwrap_or(now);
            if now >= until {
                let mut d = json!({"locks": slots(on), "by": got["by"], "within": within, "round": n, "def": h.def});
                match self.lock_op(at, Lop::Go { id: id.to_string() }) {
                    Ok(_) => {}
                    // It may be had after all, by an asking whose answer was
                    // lost: let go of as one that is done.
                    Err(m) if at.is_some() => {
                        (d["unsaid"], d["hold"]) = (json!(m), json!(id));
                    }
                    Err(m) => return Err(fail(m)),
                }
                self.emit(a, p, "lock.timeout", n, d);
                if h.els.is_some() {
                    return Ok(Had::No);
                }
                return Err(self.late_said(h, &got["by"]));
            }
            if self.parks(&got["by"], began, &run, &mut idle) {
                // Its place is kept for as long as whoever plays parked runs
                // takes to come back to it.
                match self.lock_op(at, take(Some(now + crate::lock::PARKED))) {
                    Err(m) if at.is_none() => return Err(fail(m)),
                    _ => return Err(Stop::Waiting),
                }
            }
            self.stop_here()?;
            match self.no_sleep {
                true => std::thread::sleep(Duration::from_millis(1)),
                // Woken when a run of this process lets go of one: what it
                // was told before it had its place, it asks for itself.
                false => {
                    let Some(place) = &line else {
                        line = Some(crate::bell::Place::of(&self.house(at), id, on));
                        continue;
                    };
                    // The slot is free, and another came first: it may not
                    // have heard, where a run of another process let go.
                    let by = got["by"].as_array().map(Vec::as_slice).unwrap_or(&[]);
                    let first = by.iter().find(|h| h["waits"] == true);
                    if let Some(id) = first.and_then(|h| h["id"].as_str()) {
                        crate::bell::turn_of(&self.house(at), &[id]);
                    }
                    let millis = Duration::from_millis;
                    place.nap(millis(nap), millis(until - now));
                }
            }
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
    ///
    /// `idle` is who was in the way and no longer played when it was last
    /// looked at. A step lets go of its locks, and then is played no longer:
    /// one that ended just after the board was asked is seen as if it held
    /// them parked. So the board is asked again, and only one that has them
    /// still is.
    fn parks(&self, by: &Value, began: Instant, me: &str, idle: &mut HashSet<String>) -> bool {
        let by = by.as_array().map(Vec::as_slice).unwrap_or(&[]);
        let id = |h: &Value| h["id"].as_str().unwrap_or("").to_string();
        let sure = by.iter().all(|h| idle.contains(&id(h)));
        *idle = by.iter().map(id).collect();
        self.active.with(|l| idle.retain(|i| !l.contains(i)));
        let played = by.iter().any(|h| !idle.contains(&id(h)));
        let others = by.iter().any(|h| h["run"] != me);
        let time = !self.no_sleep && others;
        let long = began.elapsed().as_millis() as u64 >= self.stay_ms;
        !(played || time) && sure || long || self.wanted.is_some_and(|w| w())
    }

    /// `let id = uuid()`, `let at = now()`, `let n = events()`: made once; a run played again
    /// reads it back.
    pub(super) fn made_step(&mut self, u: &'a Made, addr: &str, path: &str, idx: &str) -> R<()> {
        let a = format!("{addr}.{}{idx}", u.num);
        let made = match self.journal.recorded(&a, u.what.event(), 0) {
            Some(e) => e["data"]["value"].clone(),
            None => {
                self.stop_here()?;
                let value = match u.what {
                    Making::Moment => Value::from(match u.args.is_empty() {
                        true => crate::keep::stamp(self.clock()),
                        false => crate::keep::stamp_ms(self.clock()),
                    }),
                    Making::Id => self.said_or(u, |me| me.new_id(&a).map(Value::from))?,
                    Making::Run => self.said_or(u, |me| {
                        // One of a test has no name of its own to keep: it
                        // is made up, the same wherever the run asks for it.
                        Ok(Value::from(match me.no_sleep {
                            true => me.new_id("run")?,
                            false => me.own_id(),
                        }))
                    })?,
                    Making::Version => {
                        self.said_or(u, |me| Ok(Value::from(me.journal.with(|j| j.plan.clone()))))?
                    }
                    Making::Setting => {
                        let var = self.eval(&u.args[0]).map_err(Stop::Failed)?;
                        let var = expr::text(&var);
                        let other = match u.args.get(1) {
                            Some(e) => Some(expr::text(&self.eval(e).map_err(Stop::Failed)?)),
                            None => None,
                        };
                        let held = self.host.setting(&u.name, &var, other);
                        Value::from(held.ok_or_else(|| {
                            Stop::Failed(format!(
                                "`{}` is what the variable {var} of this machine holds, and it is not set",
                                u.name
                            ))
                        })?)
                    }
                    Making::Chance => {
                        let mut ends = [0i64; 2];
                        for (end, e) in ends.iter_mut().zip(&u.args) {
                            let v = self.eval(e).map_err(Stop::Failed)?;
                            *end = v.as_i64().ok_or_else(|| {
                                Stop::Failed(format!(
                                    "`random` draws between two whole numbers, not {v}"
                                ))
                            })?;
                        }
                        let [low, high] = ends;
                        if low > high {
                            return Err(Stop::Failed(format!(
                                "`random({low}, {high})`: there is no number between them"
                            )));
                        }
                        let v = self.said_or(u, |me| {
                            let seed = me.no_sleep.then(|| me.seed(&a));
                            let n = crate::uuid::between(low, high, seed.as_deref());
                            n.map(Value::from)
                                .map_err(|m| Stop::Failed(format!("`random`: {m}")))
                        })?;
                        let drawn = v.as_i64().is_some_and(|n| (low..=high).contains(&n));
                        if !drawn {
                            return Err(Stop::Failed(format!(
                                "the test gives `{}` {v}, which `random({low}, {high})` never draws",
                                u.name
                            )));
                        }
                        v
                    }
                    Making::Length => Value::from(self.journal.with(|j| j.events.len())),
                };
                self.emit(
                    &a,
                    &format!("{path}/{}{idx}", u.name),
                    u.what.event(),
                    0,
                    json!({"value": value, "def": u.def}),
                );
                value
            }
        };
        self.bind(&u.name, made);
        Ok(())
    }

    /// What the test says is made here, else what is made.
    fn said_or(&mut self, u: &Made, make: impl Fn(&Self) -> R<Value>) -> R<Value> {
        match self.host.id_given(&u.name) {
            Some(said) => Ok(said),
            None => make(self),
        }
    }

    /// What chance is made from in a test, the same each time: what it is
    /// compared with (`leash test --snapshots`) is written down once. Not
    /// the run's own id, which is new at each play: what began it, which is
    /// written in the test.
    fn seed(&self, a: &str) -> String {
        let began = self.journal.with(|j| {
            j.of_kind("run.started")
                .next()
                .map(|e| e["data"].clone())
                .unwrap_or_default()
        });
        let from = &began["origin"];
        json!([
            a,
            began["workflow"],
            began["inputs"],
            from["step"],
            from["signal"]
        ])
        .to_string()
    }

    fn new_id(&self, a: &str) -> R<String> {
        let seed = self.no_sleep.then(|| self.seed(a));
        let at = match (self.no_sleep, self.frozen) {
            (true, None) => 0,
            _ => self.clock(),
        };
        crate::uuid::new(at, seed.as_deref()).map_err(|m| Stop::Failed(format!("`uuid()`: {m}")))
    }
}

/// Why a step without an `else` fails when its time is up.
fn slots(on: &[Want]) -> Vec<String> {
    on.iter()
        .map(|w| format!("{}{}", w.slot, if w.shared { " shared" } else { "" }))
        .collect()
}
