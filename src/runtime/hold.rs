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
//! `hold desk(one of team) -> who { ... }` is given one of several (`lock.rs`
//! says which). It is on the journal (`one`, on `lock.taken`), and is the same
//! from then on: a run that comes back, or that finds it held no more, waits
//! for that one and for no other.
//!
//! A workflow played by a run that holds a lock may take it itself: whoever
//! begins it, it has what it needs. Held around it already, it is not asked of
//! the board, and is held until the step around is over (`around`, on the
//! journal). One of another key is not waited for: two runs that did so would
//! wait for each other.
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
                        None => Err(self.late_said(h, &e["data"])),
                    }
                }
                (_, Some(e)) if e["data"]["ended"] == true => {
                    self.read_under(&a, n);
                    let on = self.wants(h, &a).map_or(vec![], |w| w.0);
                    return self.held_steps(h, &on, &a, addr, path, idx);
                }
                (_, Some(e)) if e["data"]["failed"].is_string() => {
                    self.read_under(&a, n);
                    let its = crate::race::Places::under(&h.steps, addr, idx);
                    self.notes_left(its.begin(), |at| its.has(at));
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
        let (mut on, among) = self.wants(h, &a)?;
        if h.who.is_some() && among.is_empty() {
            let d = json!({"locks": [], "by": [], "none": true, "within": "0s", "round": n, "def": h.def});
            self.emit(&a, &p, "lock.timeout", n, d);
            return match &h.els {
                Some(els) => self.apart(els, addr, path, idx),
                None => Err(self.late_said(h, &json!({"none": true}))),
            };
        }
        if let Some((other, slot)) = self.of_another_key(&on) {
            return Err(Stop::Failed(format!(
                "`hold {}`: it asks for `{slot}` while this run holds `{other}`, around the workflow it plays: two runs that did so the other way round would wait for each other for ever. Take both where the first is taken",
                h.names()
            )));
        }
        let all = on.clone();
        on.retain(|w| !self.held.iter().any(|slot| w.slots().eq([slot])));
        if on.is_empty() {
            if !took {
                let d = json!({"locks": slots(&all), "around": true, "round": n, "def": h.def});
                self.emit(&a, &p, "lock.taken", n, d);
            }
            let out = self.held_steps(h, &all, &a, addr, path, idx);
            if !matches!(out, Err(Stop::Waiting)) {
                let mut d = json!({"locks": slots(&all), "around": true, "ended": out.is_ok(),
                                   "round": n, "def": h.def});
                if let Err(Stop::Failed(why)) = &out {
                    d["failed"] = json!(why);
                }
                self.emit(&a, &p, "lock.released", n, d);
            }
            return out;
        }
        let at = self.meet.clone().filter(|_| crate::meet::asked(&on));
        let id = format!("{}:{a}", self.holder(at.as_ref()));
        if halted && !took {
            let _ = self.lock_op(at.as_ref(), Lop::Go { id });
            return Err(Stop::Cancelled);
        }
        self.active.with(|l| l.insert(id.clone()));
        let had = self.have(h, &id, &on, &among, &a, &p, n, at.as_ref());
        let out = match had {
            Ok(Had::Yes(n)) => {
                self.read_under(&a, n);
                self.refresh_figures();
                if h.who.is_some() {
                    on = self.wants(h, &a)?.0;
                }
                let has = if h.who.is_some() { &on } else { &all };
                let out = self.held_steps(h, has, &a, addr, path, idx);
                // Parked inside: the run goes on later, and holds them still.
                // Another run goes on in the place of this one, and has it
                // still: given to it once this one is over (`Op::Release`).
                let handed = (self.halted().and_then(|s| s.next))
                    .filter(|n| matches!(out, Err(Stop::Cancelled)) && n.holds.contains(&a));
                if let Some(to) = handed.filter(|_| at.is_none()) {
                    let d = json!({"locks": slots(&on), "ended": false, "goes_on": to.run,
                                   "round": n, "def": h.def});
                    self.emit(&a, &p, "lock.released", n, d);
                } else if !matches!(out, Err(Stop::Waiting)) {
                    // On record first: what was to be done under them is done,
                    // and is not looked at again under notes that others may
                    // have written since. A process that dies before the locks
                    // are let go of does so when it comes back (`done_with`).
                    let mut d = json!({"locks": slots(&on), "ended": out.is_ok(),
                                       "round": n, "def": h.def});
                    if at.is_some() {
                        d["hold"] = json!(id);
                    }
                    if let Err(Stop::Failed(why)) = &out {
                        d["failed"] = json!(why);
                    }
                    self.emit(&a, &p, "lock.released", n, d);
                    match self.lets_go_of(at.as_ref(), &id, &on) {
                        Ok(()) => {}
                        // The run goes on, and whoever plays it says so later.
                        Err(why) if at.is_some() => {
                            let d = json!({"locks": slots(&on), "hold": id, "unsaid": why,
                                           "round": n, "def": h.def});
                            self.emit(&a, &p, "lock.kept", n, d);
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

    /// The step of this name has them no more, and whoever waits for one is
    /// woken.
    fn lets_go_of(&self, at: Option<&Meet>, id: &str, on: &[Want]) -> Result<(), String> {
        let next = match at {
            Some(m) => m.let_go(id, || self.clock()).map(|_| Value::Null)?,
            None => self.lock_op(None, Lop::Go { id: id.into() })?["next"].take(),
        };
        let next = next.as_array();
        let next: Option<Vec<&str>> = next.map(|n| n.iter().filter_map(Value::as_str).collect());
        crate::bell::let_go(&self.house(at), on, next.as_deref());
        Ok(())
    }

    /// A run that is taken up again lets go of what its record says it was done
    /// with: the process ended after that line, and before the locks were.
    pub(super) fn done_with(&self) {
        if self.file.locks.is_empty() {
            return;
        }
        // How the record leaves each step that had locks of its own.
        let mut last: HashMap<String, bool> = HashMap::new();
        let mut shared = false;
        self.journal.with(|j| {
            for e in &j.events {
                let done = match e["kind"].as_str() {
                    Some("lock.taken") => false,
                    // (One handed to the run that goes on is that run's.)
                    Some("lock.released") => e["data"]["goes_on"].is_null(),
                    _ => continue,
                };
                shared |= e["data"]["hold"].is_string();
                last.insert(e["addr"].as_str().unwrap_or("").to_string(), done);
            }
        });
        if !last.values().any(|done| *done) {
            return;
        }
        for at in [None, self.meet.as_ref().filter(|_| shared)] {
            if at.is_none() && self.board.is_none() {
                continue;
            }
            let run = self.holder(at);
            let held = self.lock_op(at, Lop::Held { of: run.clone() });
            // One that cannot be asked is asked by whoever looks after them.
            let held = held.unwrap_or_default();
            for h in held.as_array().into_iter().flatten() {
                let id = h["id"].as_str().unwrap_or("");
                let step = id.strip_prefix(&run).and_then(|r| r.strip_prefix(':'));
                if h["run"] == run.as_str() && step.is_some_and(|a| last.get(a) == Some(&true)) {
                    let _ = self.lets_go_of(at, id, &[]);
                }
            }
            if self.meet.is_none() {
                break;
            }
        }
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
    fn late_said(&self, h: &Hold, d: &Value) -> Stop {
        let late = |why| Stop::Failed(failure::coded(failure::TIMED_OUT, why));
        if d["none"] == true {
            return Stop::Failed(format!(
                "`hold {}`: there is none to choose from: the list is empty",
                h.names()
            ));
        }
        let by = &d["by"];
        let own = [self.holder(None), self.holder(self.meet.as_ref())];
        let mut held = by.as_array().into_iter().flatten().peekable();
        let its = |x: &Value| own.iter().any(|o| x["run"] == o.as_str());
        if held.peek().is_some() && held.all(its) {
            return late(format!(
                "`hold {}`: not had within {}: this run holds it itself, in a step around this one or beside it",
                h.names(),
                h.patience()
            ));
        }
        late(format!(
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

    /// What is asked for of a lock that is held around, by another key: the
    /// slot held, and the one asked for.
    fn of_another_key(&self, on: &[Want]) -> Option<(String, String)> {
        let lock = |slot: &str| slot.split('(').next().unwrap_or("").to_string();
        on.iter().find_map(|w| {
            let mut its = self.held.iter().filter(|s| lock(s) == lock(&w.slot));
            let other = its.clone().next()?;
            let had = its.any(|slot| w.slots().eq([slot]));
            (!had).then(|| (other.clone(), w.slot.clone()))
        })
    }

    /// Its steps are played, with these held.
    fn held_steps(
        &mut self,
        h: &'a Hold,
        on: &[Want],
        a: &str,
        addr: &str,
        path: &str,
        idx: &str,
    ) -> R<Flow> {
        let before = self.held.len();
        self.held.extend(on.iter().map(|w| w.slot.clone()));
        let out = self.steps_under(h, a, addr, path, idx);
        self.held.truncate(before);
        out
    }

    /// Without an `else`, what the steps make is read after the block.
    fn steps_under(&mut self, h: &'a Hold, a: &str, addr: &str, path: &str, idx: &str) -> R<Flow> {
        let who = h.who.as_ref().and_then(|who| {
            let one = self.one_had(a)?;
            Some((who.clone(), one))
        });
        self.scopes.extend(h.els.as_ref().map(|_| HashMap::new()));
        if let Some((who, one)) = who {
            self.bind(&who, one);
        }
        let of = undo::Over {
            addr,
            path,
            idx,
            seq: key_of(&["hold", &h.num.to_string()]),
            what: None,
            why: None,
        };
        let out = self.held_undone(h, of);
        if h.els.is_some() {
            self.scopes.pop();
        }
        out
    }

    /// Something is put back after the `hold` it was changed in: under the
    /// same locks, which are asked for again (a wait like any other).
    pub(super) fn under_again(
        &mut self,
        under: &[String],
        (num, line, def): (usize, usize, u32),
        (a, p): (&str, &str),
        put: impl FnOnce(&mut Self) -> R<()>,
    ) -> R<()> {
        let decl = |slot: &str| {
            let of = slot.split('(').next().unwrap_or("").to_string();
            self.file.locks.iter().find(|l| l.named() == of)
        };
        let on: Vec<Want> = (under.iter())
            .map(|slot| Want {
                slot: slot.clone(),
                among: vec![],
                shared: false,
                most: decl(slot).and_then(|l| l.most),
                workspace: decl(slot).is_some_and(|l| l.of.is_some()),
            })
            .collect();
        let mut n = 0;
        while let Some(e) = self.journal.recorded(a, "lock.released", n) {
            if e["data"]["ended"] == true {
                return put(self);
            }
            n += 1;
        }
        let as_said = (under.iter())
            .map(|slot| crate::ast::HoldOn {
                lock: slot.clone(),
                args: vec![],
                one: None,
                shared: false,
            })
            .collect();
        let h = Hold {
            bind: None,
            whole: false,
            on: as_said,
            within: None,
            who: None,
            steps: vec![],
            els: None,
            line,
            else_line: 0,
            num,
            def,
        };
        let at = self.meet.clone().filter(|_| crate::meet::asked(&on));
        let id = format!("{}:{a}", self.holder(at.as_ref()));
        self.active.with(|l| l.insert(id.clone()));
        let out = match self.have(&h, &id, &on, &[], a, p, n, at.as_ref()) {
            Ok(Had::Yes(n)) => {
                self.read_under(a, n);
                let out = put(self);
                let mut d = json!({"locks": slots(&on), "ended": true, "round": n, "def": def});
                if at.is_some() {
                    d["hold"] = json!(id);
                }
                self.emit(a, p, "lock.released", n, d);
                if let Err(why) = self.lets_go_of(at.as_ref(), &id, &on) {
                    let d = json!({"locks": slots(&on), "hold": id, "unsaid": why,
                                   "round": n, "def": def});
                    self.emit(a, p, "lock.kept", n, d);
                }
                out
            }
            Ok(Had::No) => Ok(()),
            Err(Stop::Waiting) => Err(Stop::Waiting),
            Err(stop) => {
                let _ = self.lock_op(at.as_ref(), Lop::Go { id: id.clone() });
                Err(stop)
            }
        };
        self.active.with(|l| l.remove(&id));
        out
    }

    /// The one of several that a test says it is given (`given who = "ben"`),
    /// by its slot. A step played again while it waits is told by what it
    /// waits for.
    fn one_said(&mut self, h: &Hold, a: &str, among: &[(String, Value)]) -> R<Option<String>> {
        let Some(who) = &h.who else {
            return Ok(None);
        };
        let waits = self.journal.with(|j| {
            let mut all = j.at(a).filter(|e| e["kind"] == "lock.waiting");
            all.next_back().map(|e| e["data"].clone())
        });
        if let Some(d) = waits {
            let one = d["locks"][0].as_str().filter(|_| d["any"] != true);
            return Ok(one.map(String::from));
        }
        let said = self.host.id_given(who).filter(|v| !v.is_null());
        let Some(said) = said else {
            return Ok(None);
        };
        let key = expr::as_key(said.clone(), self.file);
        let one = among.iter().find(|(_, v)| *v == key);
        one.map(|(s, _)| Some(s.clone())).ok_or_else(|| {
            Stop::Failed(format!(
                "`hold {}`: the test gives `{who}` {}, which is not one of the list",
                h.names(),
                expr::short(&said, 100)
            ))
        })
    }

    /// Which of several it was given, the last time it had one.
    fn one_had(&self, a: &str) -> Option<Value> {
        self.journal.with(|j| {
            let mut taken = j.at(a).filter(|e| e["kind"] == "lock.taken");
            taken
                .next_back()
                .map(|e| e["data"]["one"].clone())
                .filter(|v| !v.is_null())
        })
    }

    fn apart(&mut self, steps: &'a [Step], addr: &str, path: &str, idx: &str) -> R<Flow> {
        self.scopes.push(HashMap::new());
        let out = self.steps(steps, addr, path, idx);
        self.scopes.pop();
        out
    }

    /// The locks asked for, each with its key: two that come to one are one.
    /// Beside them, of a `one of`, each slot it may be given and which of the
    /// list it is; once it was given one, that one.
    #[allow(clippy::type_complexity)]
    fn wants(&mut self, h: &'a Hold, a: &str) -> R<(Vec<Want>, Vec<(String, Value)>)> {
        let mut on: Vec<Want> = vec![];
        let mut among: Vec<(String, Value)> = vec![];
        let had = self.one_had(a);
        for o in &h.on {
            let lock = self.file.lock(&o.lock).expect("checked at compile time");
            let mut key = vec![];
            let mut any = None;
            for (i, (e, (name, ty))) in o.args.iter().zip(&lock.params).enumerate() {
                let fits = |v: Value, f: &File| match conform(&v, ty, f) {
                    Ok(_) if *ty == Type::Agent => Ok(expr::as_key(v, f)),
                    Ok(_) => Ok(v),
                    Err(m) => Err(Stop::Failed(format!("`hold {}`, `{name}`: {m}", o.lock))),
                };
                if o.one != Some(i) {
                    let v = self.ev(e)?;
                    key.push(fits(v, self.file)?);
                    continue;
                }
                let all = match &had {
                    Some(one) => vec![one.clone()],
                    None => match self.ev(e)? {
                        Value::Array(all) => all,
                        other => vec![other],
                    },
                };
                let all = all.into_iter().map(|v| fits(v, self.file));
                any = Some((i, all.collect::<R<Vec<Value>>>()?));
                key.push(Value::Null);
            }
            let mut want = Want {
                slot: String::new(),
                among: vec![],
                shared: o.shared,
                most: lock.most,
                workspace: lock.of.is_some(),
            };
            if let Some((i, all)) = any {
                for v in all {
                    key[i] = v.clone();
                    let slot = crate::lock::slot(&lock.named(), &key);
                    if !among.iter().any(|(s, _)| *s == slot) {
                        among.push((slot, v));
                    }
                }
                if had.is_none() {
                    if let Some(one) = self.one_said(h, a, &among)? {
                        among.retain(|(s, _)| *s == one);
                    }
                }
                want.slot = among.first().map(|(s, _)| s.clone()).unwrap_or_default();
                if among.len() > 1 {
                    want.among = among.iter().map(|(s, _)| s.clone()).collect();
                }
                on.push(want);
                continue;
            }
            want.slot = crate::lock::slot(&lock.named(), &key);
            match on.iter_mut().find(|w| w.slot == want.slot) {
                Some(w) => w.shared &= o.shared,
                None => on.push(want),
            }
        }
        Ok((on, among))
    }

    /// Takes them, waiting for as long as the step says.
    #[allow(clippy::too_many_arguments)]
    fn have(
        &mut self,
        h: &Hold,
        id: &str,
        on: &[Want],
        among: &[(String, Value)],
        a: &str,
        p: &str,
        mut n: u32,
        at: Option<&Meet>,
    ) -> R<Had> {
        // What the journal says of a lock held elsewhere: that it is, and
        // under which name.
        let said = |mut d: Value| {
            if among.len() > 1 && d["one"].is_null() {
                d["any"] = json!(true);
            }
            if at.is_some() {
                (d["workspace"], d["hold"]) = (json!(true), json!(id));
            }
            d
        };
        // An `undo` played after a stop: what it is of is over, and it is
        // looked at again all the same.
        let undoing = self.at_once;
        let (patience, within) = self.patience(h)?;
        let fail = |m: String| Stop::Failed(format!("`hold {}`: {m}", h.names()));
        let mut taken = self.journal.recorded(a, "lock.taken", n).is_some();
        let began = Instant::now();
        let (mut nap, mut beat) = (20, Instant::now());
        let mut line: Option<crate::bell::Place> = None;
        let mut idle = HashSet::new();
        // What the board answered last, when it was asked, and whether it is
        // to be asked again now.
        let (mut got, mut asked, mut ask) = (Value::Null, began, true);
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
            let keeps = line.as_ref().map_or(0, crate::bell::Place::keeps);
            let place = (patience > 0).then_some(now + crate::lock::LOOKING.max(keeps));
            if ask {
                asked = Instant::now();
                got = match (self.lock_op(at, take(place)), at) {
                    (Ok(got), _) => got,
                    // Not had, and by whom it is held cannot be asked.
                    (Err(m), Some(_)) => {
                        json!({"held": false, "by": [{"unasked": m}], "unasked": true})
                    }
                    (Err(m), None) => return Err(fail(m)),
                };
            }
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
                    if h.who.is_some() {
                        let slot = got["slots"][0].as_str().unwrap_or(&on[0].slot);
                        let one = among.iter().find(|(s, _)| s == slot);
                        d["locks"] = json!([slot]);
                        d["one"] = json!(one.map(|(_, v)| v));
                    }
                    let anew = self.notes_anew().map_err(fail)?;
                    if !anew.is_empty() {
                        d["notes"] = Value::Object(anew);
                    }
                    self.emit(a, p, "lock.taken", n, said(d));
                }
                return Ok(Had::Yes(n));
            }
            if patience > 0 && self.journal.recorded(a, "lock.waiting", n).is_none() {
                let mut d = json!({"locks": slots(on), "by": got["by"], "within": within,
                                "until": now + patience, "round": n, "def": h.def});
                if undoing {
                    d["undoing"] = json!(true);
                }
                self.emit(a, p, "lock.waiting", n, said(d));
            }
            let until = self
                .journal
                .recorded(a, "lock.waiting", n)
                .and_then(|e| e["data"]["until"].as_u64())
                .unwrap_or(now);
            if now >= until {
                let mut d = json!({"locks": slots(on), "by": got["by"], "within": within, "round": n, "def": h.def});
                if among.len() > 1 {
                    d["any"] = json!(true);
                }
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
                return Err(self.late_said(h, &got));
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
            // In `--orders`, whoever holds it goes on first; where nobody can,
            // each of them waits for another.
            if let Some(o) = &self.orders {
                if o.stuck() {
                    continue;
                }
                match self.lock_op(at, take(Some(now + crate::lock::PARKED))) {
                    Err(m) if at.is_none() => return Err(fail(m)),
                    _ => return Err(Stop::Waiting),
                }
            }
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
                    let first = by.iter().find(|h| ask && h["waits"] == true);
                    if let Some(id) = first.and_then(|h| h["id"].as_str()) {
                        crate::bell::turn_of(&self.house(at), &[id]);
                    }
                    let millis = Duration::from_millis;
                    ask = place.nap(asked, millis(nap), millis(until - now));
                    // What this very run holds in another step is always
                    // looked at anew (`parks`).
                    ask |= !by.iter().any(|h| h["run"] != run.as_str());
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
        let place = || long || self.wanted.is_some_and(|w| w());
        !(played || time) && sure || !self.at_once && place()
    }

    /// `let id = uuid()`, `let at = now()`, `let n = events()`: made once; a run played again
    /// reads it back.
    pub(super) fn made_step(&mut self, u: &'a Made, addr: &str, path: &str, idx: &str) -> R<()> {
        if u.what == Making::Talk {
            return self.joins(u, addr, path, idx);
        }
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
                    Making::Id => {
                        let of_chance = !u.args.is_empty();
                        self.said_or(u, |me| me.new_id(&a, of_chance).map(Value::from))?
                    }
                    Making::Run => self.said_or(u, |me| Ok(Value::from(me.own_id())))?,
                    Making::Version => {
                        self.said_or(u, |me| Ok(Value::from(me.journal.with(|j| j.plan.clone()))))?
                    }
                    Making::This => match self.host.given_whole(&u.name) {
                        Some(said) => said,
                        None => self.this_run(),
                    },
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
                    _ if u.of_list().is_some() => self.one_of_list(u, &a)?,
                    Making::Seal | Making::Unseal | Making::Sign | Making::Signed => {
                        match self.host.id_given(&u.name) {
                            Some(said) => said,
                            None => self.with_a_key(u, &a)?,
                        }
                    }
                    Making::Turn | Making::Least | Making::Talk => {
                        unreachable!("it is given one list, or a session")
                    }
                    Making::Worked => match self.host.given_whole(&u.name) {
                        Some(said) => said,
                        None => self.worked(u)?,
                    },
                    Making::Present => match self.host.given_whole(&u.name) {
                        Some(said) => said,
                        None => {
                            let all = self.eval(&u.args[0]).map_err(Stop::Failed)?;
                            let all = all.as_array().cloned().unwrap_or_default();
                            json!(self
                                .there(&all)
                                .into_iter()
                                .map(|i| &all[i])
                                .collect::<Vec<_>>())
                        }
                    },
                    Making::Chance | Making::Seeded => {
                        let sown = self.sown(u)?;
                        let mut ends = [0i64; 2];
                        let from = usize::from(sown.is_some());
                        for (end, e) in ends.iter_mut().zip(&u.args[from..]) {
                            let v = self.eval(e).map_err(Stop::Failed)?;
                            *end = v.as_i64().ok_or_else(|| {
                                nap::not_taken(format!(
                                    "`random` draws between two whole numbers, not {v}"
                                ))
                            })?;
                        }
                        let [low, high] = ends;
                        if low > high {
                            return Err(nap::not_taken(format!(
                                "`random({low}, {high})`: there is no number between them"
                            )));
                        }
                        let v = self.said_or(u, |me| {
                            let seed = me.no_sleep.then(|| me.seed(&a));
                            let seed = sown.as_deref().or(seed.as_deref());
                            let n = crate::uuid::between(low, high, seed);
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

    /// `seal(text, key: BOX_KEY)`, `unseal`, `sign` and `signed`.
    fn with_a_key(&mut self, u: &'a Made, a: &str) -> R<Value> {
        let word = u.what.word();
        let fail = |m: String| Stop::Failed(format!("`let {} = {word}(...)`: {m}", u.name));
        let mut given = vec![];
        for e in &u.args {
            given.push(expr::text(&self.eval(e).map_err(Stop::Failed)?));
        }
        let mut keys = vec![];
        for k in &u.keys {
            keys.push(crate::seals::Held {
                var: k.var.clone(),
                text: self.host.key(k).map_err(fail)?,
            });
        }
        let text = &given[0];
        match u.what {
            Making::Seal => {
                let place = match self.no_sleep {
                    true => self.seed(a),
                    false => format!("{} {a}", self.own_id()),
                };
                crate::seals::seal(text, &keys[0], &place).map(Value::from)
            }
            Making::Unseal => crate::seals::unseal(text, &keys).map(Value::from),
            Making::Sign => crate::seals::sign(text, &keys[0]).map(Value::from),
            _ => crate::seals::signed(text, &given[1], &keys).map(Value::from),
        }
        .map_err(fail)
    }

    /// `worked(team)`: how much each of them has open, and has done.
    fn worked(&mut self, u: &'a Made) -> R<Value> {
        let fail = |m: String| Stop::Failed(format!("`let {} = worked(...)`: {m}", u.name));
        let all = match u.args.first() {
            Some(e) => self.eval(e).map_err(Stop::Failed)?,
            None => Value::Null,
        };
        let each = all.as_array().map_or(&[][..], Vec::as_slice);
        let agent = |v: &Value| v["agent"].as_str().map(crate::staff::as_agent);
        let among = each.iter().map(|v| match agent(v) {
            Some(a) => Ok(a),
            None => Ok(Self::names_of(std::slice::from_ref(v))?.remove(0)),
        });
        let among = among
            .collect::<Result<Vec<String>, String>>()
            .map_err(fail)?;
        let of = match u.args.get(1) {
            Some(e) => match self.eval(e).map_err(Stop::Failed)? {
                Value::Null => None,
                v => Some(expr::text(&v)),
            },
            None => None,
        };
        let days = match u.args.get(2) {
            Some(Expr::Lit(v)) => v.as_u64(),
            _ => None,
        };
        self.uncount_withdrawn(false);
        self.count_people("", crate::staff::Sop::Worked { among, of, days })
            .map_err(fail)
    }

    /// Which of a list are there: those whose name is nobody's who is away.
    fn there(&self, all: &[Value]) -> Vec<usize> {
        let away = match &self.board {
            Some(board) => crate::away::all(&**board, self.clock()),
            None => vec![],
        };
        let name = |v: &Value| crate::staff::name_of(v).map(String::from);
        let gone = |v: &Value| name(v).is_some_and(|n| crate::away::mark_of(&away, &n).is_some());
        (0..all.len()).filter(|i| !gone(&all[*i])).collect()
    }

    fn names_of(all: &[Value]) -> Result<Vec<String>, String> {
        let one = |v: &Value| {
            crate::staff::name_of(v)
                .map(String::from)
                .ok_or_else(|| format!("one of them has no name: {}", expr::short(v, 80)))
        };
        all.iter().map(one).collect()
    }

    /// What a draw with a `seed` is made of.
    fn sown(&mut self, u: &'a Made) -> R<Option<String>> {
        let Some(e) = u.seed() else { return Ok(None) };
        let v = self.eval(e).map_err(Stop::Failed)?;
        if v.is_null() {
            let why = format!("`let {} = random(...)`: its `seed` is none", u.name);
            return Err(Stop::Failed(why));
        }
        Ok(Some(expr::text(&v)))
    }

    /// One of a list: drawn, or the one this step gave longest ago.
    fn one_of_list(&mut self, u: &'a Made, a: &str) -> R<Value> {
        let word = u.what.word();
        let fail = |m: String| Stop::Failed(format!("`let {} = {word}(...)`: {m}", u.name));
        let list = u.of_list().expect("it is given a list");
        let all = match self.eval(list).map_err(Stop::Failed)? {
            Value::Array(all) if !all.is_empty() => all,
            _ => {
                return Err(fail(
                    "there is none to choose from: the list is empty".into(),
                ))
            }
        };
        let file = self.file;
        let keys: Vec<Value> = all.iter().map(|v| expr::as_key(v.clone(), file)).collect();
        if let Some(said) = self.host.id_given(&u.name) {
            let key = expr::as_key(said.clone(), file);
            let nth = keys.iter().position(|k| *k == key);
            return nth.map(|i| all[i].clone()).ok_or_else(|| {
                fail(format!(
                    "the test gives {}, which is not one of the list",
                    expr::short(&said, 100)
                ))
            });
        }
        // Of those who are there; of all, where nobody is.
        let there = match self.there(&all) {
            none if none.is_empty() => (0..all.len()).collect(),
            there => there,
        };
        let keys: Vec<&Value> = there.iter().map(|i| &keys[*i]).collect();
        let nth = match (u.what, self.board.clone()) {
            (Making::Turn, Some(board)) => {
                let op = crate::keep::Op::Turn {
                    of: crate::memory::place_of(file, u),
                    among: keys.iter().map(|k| k.to_string()).collect(),
                };
                // Asked again by a run that died before it wrote it down, it
                // is told what it was told then.
                let key = format!("{}:{a}", self.run_id);
                let out = crate::board::kept(&*board, &key, &op, self.clock()).map_err(fail)?;
                out["nth"].as_u64().unwrap_or(0) as usize
            }
            (Making::Least, _) => {
                let among = Self::names_of(&all).map_err(fail)?;
                let among = there.iter().map(|i| among[*i].clone()).collect();
                self.uncount_withdrawn(false);
                let op = crate::staff::Sop::Least { among };
                let out = self.count_people(&format!("{a}:given"), op).map_err(fail)?;
                out["nth"].as_u64().unwrap_or(0) as usize
            }
            (Making::Turn, None) => {
                return Err(fail(
                    "whose turn it is, is kept between runs on a board, and there is none here"
                        .into(),
                ))
            }
            _ => {
                let seed = self.no_sleep.then(|| self.seed(a));
                let sown = self.sown(u)?;
                let seed = sown.as_deref().or(seed.as_deref());
                let last = there.len() as i64 - 1;
                crate::uuid::between(0, last, seed).map_err(fail)? as usize
            }
        };
        let nth = there.get(nth).copied().unwrap_or(0);
        Ok(all.into_iter().nth(nth).unwrap_or(Value::Null))
    }

    /// What the test says is made here, else what is made.
    fn said_or(&mut self, u: &Made, make: impl Fn(&Self) -> R<Value>) -> R<Value> {
        match self.host.id_given(&u.name) {
            Some(said) => Ok(said),
            None => make(self),
        }
    }

    /// What `this_run()` gives: read from the first line of the record, so
    /// that a run taken up by a program with another version says still what
    /// it began as.
    fn this_run(&self) -> Value {
        let (began, plan) = self.journal.with(|j| {
            let first = j.of_kind("run.started").next();
            let first = first.map(|e| (e["ts"].as_u64(), e["data"].clone()));
            (first, j.plan.clone())
        });
        let (at, data) = began.unwrap_or_default();
        let marks = &data["marks"];
        let or = |v: &Value, other: Value| if v.is_null() { other } else { v.clone() };
        let mut me = json!({
            "id": self.own_id(),
            "workflow": data["workflow"],
            "started": crate::keep::stamp(at.unwrap_or_else(|| self.clock())),
            "tags": or(&marks["tags"], json!([])),
            "metadata": or(&marks["metadata"], json!({})),
            "plan": plan,
            "leash": crate::marks::LEASH,
        });
        for field in ["program", "version"] {
            if marks[field].is_string() {
                me[field] = marks[field].clone();
            }
        }
        me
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
        self.seed_of(a, &began)
    }

    fn seed_of(&self, a: &str, began: &Value) -> String {
        let from = &began["origin"];
        let mut of = json!([
            a,
            began["workflow"],
            began["inputs"],
            from["step"],
            from["signal"]
        ]);
        // Two runs of one test make nothing alike.
        if let (Some(k), Some(of)) = (self.nth.filter(|k| *k > 0), of.as_array_mut()) {
            of.push(json!(k));
        }
        of.to_string()
    }

    /// The name of a run that is about to begin. One of a test is the same
    /// each time it is played, and no other run of the test has it.
    pub(super) fn a_name(&self, wf: &Workflow, inputs: &Value) -> String {
        if self.nth.is_none() {
            return super::new_run_id();
        }
        let began = json!({"workflow": wf.name, "inputs": inputs, "origin": self.origin});
        let seed = self.seed_of("run", &began);
        let made = self.made_id(Some(seed));
        made.unwrap_or_else(|_| super::new_run_id())
    }

    fn new_id(&self, a: &str, of_chance: bool) -> R<String> {
        let seed = self.no_sleep.then(|| self.seed(a));
        if of_chance {
            let made = crate::uuid::chance(seed.as_deref());
            return made.map_err(|m| Stop::Failed(format!("`uuid(4)`: {m}")));
        }
        self.made_id(seed)
    }

    fn made_id(&self, seed: Option<String>) -> R<String> {
        let at = match self.no_sleep && (self.unsaid || self.frozen.is_none()) {
            true => 0,
            false => self.clock(),
        };
        crate::uuid::new(at, seed.as_deref()).map_err(|m| Stop::Failed(format!("`uuid()`: {m}")))
    }
}

/// Why a step without an `else` fails when its time is up.
fn slots(on: &[Want]) -> Vec<String> {
    on.iter()
        .flat_map(|w| {
            let shared = if w.shared { " shared" } else { "" };
            w.slots().map(move |s| format!("{s}{shared}"))
        })
        .collect()
}
