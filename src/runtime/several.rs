//! `wait for signal order and payment where p.order == o.id timeout 3d ->
//! o, p`: one of each that belong together, whichever comes first.
//!
//! Each signal has a `signal.waiting` of its own at the step's place, told
//! apart by `round`, so that any of them wakes the run. The line that takes
//! the first (`signal.received`) names the others (`with`): from there on the
//! set is the run's, and a run that stopped before it wrote theirs (each with
//! the id of the first, `beside`) does so when it is played again.

use super::*;
use crate::inbox::Signal;

impl<'a, 'h> Runtime<'a, 'h> {
    /// Waits for one of each, and gives each its name: the signal, or none
    /// when the time is over.
    #[inline(never)]
    pub(super) fn wait_for_each(
        &mut self,
        w: &'a WaitSignal,
        a: &str,
        p: &str,
        within_ms: u64,
        said: &str,
    ) -> R<()> {
        let n = w.and.len() + 1;
        if self.journal.recorded(a, "signal.received", 0).is_none()
            && self.journal.recorded(a, "signal.timeout", 0).is_none()
        {
            self.takes_each(w, a, p, within_ms, said)?;
        }
        let first = self.journal.recorded(a, "signal.received", 0);
        let Some(first) = first.map(|e| e["data"].clone()) else {
            if w.open {
                let why = format!("no `{}` that belong together came", w.signals());
                return Err(Stop::Failed(why));
            }
            for (_, name) in w.each() {
                self.bind(name, Value::Null);
                self.bind(&crate::attributes::key(name), Value::Null);
            }
            return Ok(());
        };
        for k in 1..n {
            if self
                .journal
                .recorded(a, "signal.received", k as u32)
                .is_some()
            {
                continue;
            }
            let id = first["with"][k - 1].as_str().unwrap_or("").to_string();
            let kept = self.inbox.as_ref().and_then(|i| i.kept(&id));
            let Some(s) = kept else {
                return Err(Stop::Failed(format!(
                    "`wait for signal {}`: the signal `{id}` it took is not kept any more",
                    w.signals()
                )));
            };
            let mut d = received(&s, k as u32, w.def);
            d["beside"] = first["id"].clone();
            self.emit(a, p, "signal.received", k as u32, d);
        }
        for (k, (signal, name)) in w.each().enumerate() {
            let e = self.journal.recorded(a, "signal.received", k as u32);
            let d = e.map(|e| e["data"].clone()).unwrap_or_default();
            let with = crate::attributes::record(self.file, signal, &d, false);
            self.bind(name, d["value"].clone());
            self.bind(&crate::attributes::key(name), with);
        }
        Ok(())
    }

    /// Looks whether there is one of each that belong together, and takes
    /// them; or writes that the time is over.
    fn takes_each(
        &mut self,
        w: &'a WaitSignal,
        a: &str,
        p: &str,
        within_ms: u64,
        said: &str,
    ) -> R<()> {
        self.stop_here()?;
        let now = self.clock();
        for (k, (signal, name)) in w.each().enumerate() {
            let mut names = vec![name];
            names.extend(w.each().map(|(_, n)| n).filter(|n| *n != name));
            let hints = self.hints(w.cond.as_ref(), &names);
            let mut d = json!({"signal": signal, "match": hints, "for": said, "round": k,
                               "until": now + within_ms, "follow": false, "def": w.def});
            if w.fresh {
                d["from"] = json!(crate::inbox::moment_now(now));
            }
            self.emit(a, p, "signal.waiting", k as u32, d);
        }
        let _one_at_a_time = CLAIM.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(set) = self.whole_set(w, a)? {
            self.takes_set(w, a, p, set);
            return Ok(());
        }
        let waiting = self.journal.recorded(a, "signal.waiting", 0);
        let until = waiting.and_then(|e| e["data"]["until"].as_u64());
        if self.clock() < until.unwrap_or(0) {
            return Err(Stop::Waiting);
        }
        for k in 0..w.each().count() {
            let d = json!({"after": said, "round": k, "def": w.def});
            self.emit(a, p, "signal.timeout", k as u32, d);
        }
        Ok(())
    }

    /// One of each that is there and belongs together, by the waits that are
    /// open at `a`: of several such sets, the one that was whole first,
    /// however late it is looked at. It is not taken yet.
    pub(super) fn whole_set(&mut self, w: &'a WaitSignal, a: &str) -> R<Option<Vec<Signal>>> {
        let mut there: Vec<Vec<Signal>> = vec![];
        for (k, (signal, _)) in w.each().enumerate() {
            let waiting = self.journal.recorded(a, "signal.waiting", k as u32);
            let waiting = waiting.map(|e| e["data"].clone()).unwrap_or_default();
            there.push(self.all_there(signal, &waiting)?);
        }
        let of = |signal: &str| self.file.signal(signal).map(|s| &s.ty);
        let names: Vec<(&str, &Type)> = (w.each()).filter_map(|(s, n)| Some((n, of(s)?))).collect();
        let file = self.file;
        let mut fits = |of: &[&Signal]| self.belong(w, of);
        let cond = w.cond.as_ref();
        let sets = crate::events::matched(file, &names, cond, &there, &mut fits);
        let sets = sets.map_err(Stop::Failed)?;
        Ok(sets.into_iter().min_by_key(|set| whole_at(set)))
    }

    /// Makes a set this run's: the line of the first is the commit, and names
    /// the others.
    pub(super) fn takes_set(&mut self, w: &WaitSignal, a: &str, p: &str, mut set: Vec<Signal>) {
        let rest = set.split_off(1.min(set.len()));
        if let Some(first) = set.pop() {
            let mut d = received(&first, 0, w.def);
            d["with"] = rest.iter().map(|s| json!(s.id)).collect();
            self.emit(a, p, "signal.received", 0, d);
        }
    }

    /// The signals of one name that a wait may take, the earliest first.
    fn all_there(&mut self, name: &str, waiting: &Value) -> R<Vec<Signal>> {
        let Some(inbox) = self.inbox.clone() else {
            return Ok(vec![]);
        };
        let until = waiting["until"].as_u64().unwrap_or(0);
        let since = self.journal.with(|j| crate::inbox::began(&j.events));
        let taken = self.journal.with(|j| j.taken());
        let now = self.clock();
        let mut out = vec![];
        inbox
            .look(name, since, until, &taken, &mut |s| {
                if s.fits(&waiting["match"]) && s.since(&waiting["from"]) && !s.gone(now) {
                    out.push(s.clone());
                }
                true
            })
            .map_err(|m| Stop::Failed(format!("`wait for signal {name}`: {m}")))?;
        Ok(out)
    }

    /// Whether these belong together, by the `where` of the wait.
    fn belong(&mut self, w: &WaitSignal, of: &[&Signal]) -> Result<bool, String> {
        let Some(cond) = &w.cond else {
            return Ok(true);
        };
        let mut names = HashMap::new();
        for ((signal, name), s) in w.each().zip(of) {
            let with = crate::attributes::record(self.file, signal, &s.brief(), false);
            names.insert(name.to_string(), s.value.clone());
            names.insert(crate::attributes::key(name), with);
        }
        self.scopes.push(names);
        let r = self.eval(cond);
        self.scopes.pop();
        match r {
            Ok(Value::Bool(yes)) => Ok(yes),
            Ok(v) => Err(format!("`where {}` is {v}, not true or false", w.cond_src)),
            Err(m) => Err(format!("`where {}`: {m}", w.cond_src)),
        }
    }
}

/// When the last of a set came.
pub(super) fn whole_at(set: &[Signal]) -> Option<crate::inbox::Moment> {
    set.iter().map(Signal::moment).max()
}

/// What a journal says of a signal that is taken.
pub(super) fn received(s: &Signal, round: u32, def: u32) -> Value {
    let mut d = json!({"signal": s.name, "id": s.id, "value": s.value, "at": s.at,
                       "n": s.nth, "by": s.by, "round": round, "def": def});
    s.about.write(&mut d);
    d
}
