//! `listen timeout 7d { on order -> o { ... }  until signal closed -> c }`:
//! takes the signals that come, one after the other in the order they came,
//! and plays for each the steps written for its kind.
//!
//! Each round waits for all of them at once, and takes the one that came
//! first; the line that makes it the run's (`signal.received`, at the wait
//! of its kind) is what decides the round. What comes while it is dealt with
//! is there for the next. A run played again reads back what each round
//! heard, and waits on in the last.
//!
//! A line may ask for one of each of several (`until signal left and moved`):
//! they come when the last of them does, and are taken together, as those of
//! a `wait for signal a and b` are (`several.rs`).

use super::*;

/// How a round of a `listen` began: with the signal of one ear, or not at
/// all, for one of its times was over.
enum Heard {
    Ear(usize),
    Over(&'static str),
}

/// Until when a `listen` goes on, and how long it may be quiet.
struct Times {
    until: Option<u64>,
    quiet: Option<u64>,
    /// `from now`: the moment it began.
    from: Value,
}

/// What its lines read of the rounds before: the list under its name, and
/// which signal this is.
fn so_far(l: &Hearing, all: &[Value], round: usize) -> HashMap<String, Value> {
    let mut scope = HashMap::from([("round".to_string(), json!(round + 1))]);
    if let Some(b) = &l.bind {
        scope.insert(b.clone(), Value::Array(all.to_vec()));
    }
    scope
}

impl<'a, 'h> Runtime<'a, 'h> {
    #[inline(never)]
    pub(super) fn listen(&mut self, l: &'a Hearing, addr: &str, path: &str, idx: &str) -> R<Flow> {
        let at = format!("{addr}{idx}");
        let seq = l.seq as u32;
        let times = self.listens_for(l, &at, path)?;
        let ceiling = match self.file.run_limit(RunLimit::Rounds) {
            Some(Some(n)) => n.max(1) as usize,
            Some(None) => usize::MAX,
            None if l.ears.iter().any(|e| spends(e.does())) => ROUNDS_SPENDING,
            None => ROUNDS_COMPUTING,
        };
        let mut all: Vec<Value> = vec![];
        let mut round = 0;
        let (why, last) = loop {
            let ridx = format!("{idx}[{round}]");
            // (A `where` may read what was heard so far, and which this is.)
            self.scopes.push(so_far(l, &all, round));
            let came = self.which_came(l, addr, path, &ridx, &times);
            self.scopes.pop();
            let k = match came? {
                Heard::Over(why) => break (why, None),
                Heard::Ear(k) => k,
            };
            if round >= ceiling {
                return Err(Stop::Failed(format!(
                    "`{}` has heard {ceiling} signals, the most one step takes here (`limit rounds N` in the policy says another number, `limit rounds unlimited` none); a run that goes on for ever says `begin again(...)`",
                    l.called()
                )));
            }
            let ear = &l.ears[k];
            self.scopes.push(so_far(l, &all, round));
            let around = self.item_at.replace(self.scopes.len() - 1);
            self.scopes.push(HashMap::new());
            self.yields.push(vec![]);
            let body = self.steps(&ear.steps, addr, path, &format!("{ridx}[{k}]"));
            self.scopes.pop();
            all.extend(self.yields.pop().unwrap_or_default());
            let left = match &body {
                Ok(Flow::Return(_)) => Some("return"),
                Ok(Flow::Break) => Some("break"),
                Ok(Flow::Continue) => Some("continue"),
                _ => None,
            };
            let key = key_of(&[&seq.to_string(), &round.to_string()]);
            let met = match (&body, self.journal.recorded(&at, "listen.round", key)) {
                (Err(_), _) => Ok(false),
                // A round already judged keeps its verdict.
                (_, Some(e)) => Ok(e["data"]["met"] == true),
                _ if ear.ends || matches!(left, Some("return" | "break")) => Ok(false),
                _ => self.has_heard_enough(l, &all),
            };
            self.scopes.pop();
            self.item_at = around;
            let flow = body?;
            let met = met?;
            round += 1;
            let signal = ear.wait().map(WaitSignal::signals);
            let mut d = json!({"seq": l.seq, "def": l.def, "round": round, "way": k, "signal": signal, "met": met});
            if let Some(how) = left {
                d["left"] = json!(how);
            }
            self.emit(&at, path, "listen.round", key, d);
            match flow {
                Flow::Return(v) => {
                    self.heard_out(l, &at, path, "return", round, None);
                    return Ok(Flow::Return(v));
                }
                Flow::Break => break ("break", None),
                _ if ear.ends => break ("signal", signal),
                _ if met => break ("until", None),
                _ => {}
            }
        };
        self.heard_out(l, &at, path, why, round, last);
        if let Some(b) = &l.bind {
            self.bind(b, Value::Array(all));
        }
        Ok(Flow::Next)
    }

    /// Its times, worked out once: a run played again goes by what it wrote.
    fn listens_for(&mut self, l: &'a Hearing, at: &str, path: &str) -> R<Times> {
        let seq = l.seq as u32;
        if self.journal.recorded(at, "listen.begun", seq).is_none() {
            self.stop_here()?;
            let until = match &l.timeout {
                Some((t, said)) => Some(self.clock() + self.heard_within(t, said, "timeout")?),
                None => None,
            };
            let quiet = match &l.quiet {
                Some((t, said)) => Some(self.heard_within(t, said, "quiet")?),
                None => None,
            };
            let ears = l.ears.iter().filter_map(|e| e.wait());
            let hears: Vec<String> = ears.map(WaitSignal::signals).collect();
            let mut d =
                json!({"seq": l.seq, "def": l.def, "hears": hears, "until": until, "quiet": quiet});
            if l.fresh {
                d["from"] = json!(crate::inbox::moment_now(self.clock()));
            }
            self.emit(at, path, "listen.begun", seq, d);
        }
        let begun = self.journal.recorded(at, "listen.begun", seq);
        let d = begun.map(|e| e["data"].clone()).unwrap_or_default();
        Ok(Times {
            until: d["until"].as_u64(),
            quiet: d["quiet"].as_u64(),
            from: d["from"].clone(),
        })
    }

    /// Which of them came first in this round. Every one of them is waited
    /// for, on the journal; the others are waited for no more once one is
    /// taken, or the time is over.
    fn which_came(
        &mut self,
        l: &'a Hearing,
        addr: &str,
        path: &str,
        ridx: &str,
        times: &Times,
    ) -> R<Heard> {
        let waits: Vec<(String, String, &'a WaitSignal)> = l
            .ears
            .iter()
            .enumerate()
            .filter_map(|(k, e)| {
                let w = e.wait()?;
                let own = format!("{ridx}[{k}]");
                Some((
                    format!("{addr}.{}{own}", w.num),
                    format!("{path}/{}{own}", w.called()),
                    w,
                ))
            })
            .collect();
        let came = |own: &Self| {
            let mut all = waits.iter();
            all.position(|(a, ..)| own.journal.recorded(a, "signal.received", 0).is_some())
        };
        if came(self).is_none() {
            let done = waits
                .first()
                .and_then(|(a, ..)| self.journal.recorded(a, "signal.timeout", 0));
            if let Some(e) = done {
                return Ok(Heard::Over(match e["data"]["quiet"] == true {
                    true => "quiet",
                    false => "timeout",
                }));
            }
            self.stop_here()?;
        }
        // Which of its two times is over first.
        let now = self.clock();
        let silent = times.quiet.map(|q| now + q);
        let ends = match (times.until, silent) {
            (Some(u), Some(s)) if s < u => (s, true),
            (Some(u), _) => (u, false),
            (None, Some(s)) => (s, true),
            (None, None) => (now + crate::ast::PARKED_MS as u64, false),
        };
        let said = match (ends.1, &l.timeout, &l.quiet) {
            (true, _, Some((_, t))) | (false, Some((_, t)), _) => t.as_str(),
            _ => crate::inbox::NO_END,
        };
        if came(self).is_none() {
            for (a, p, w) in &waits {
                for (n, (signal, name)) in w.each().enumerate() {
                    let mut names = vec![name];
                    names.extend(w.each().map(|(_, o)| o).filter(|o| *o != name));
                    let hints = self.hints(w.cond.as_ref(), &names);
                    let mut d = json!({"signal": signal, "match": hints, "for": said, "round": n,
                                       "until": ends.0, "quiet": ends.1, "follow": false, "def": w.def});
                    if !times.from.is_null() {
                        d["from"] = times.from.clone();
                    }
                    self.emit(a, p, "signal.waiting", n as u32, d);
                }
            }
            let _one_at_a_time = crate::orders::gesture(&CLAIM, &self.orders);
            type Came = (crate::inbox::Moment, usize, Vec<crate::inbox::Signal>);
            let mut first: Option<Came> = None;
            let mut until = (0, false);
            for (k, (a, _, w)) in waits.iter().enumerate() {
                let waiting = self.journal.recorded(a, "signal.waiting", 0);
                let waiting = waiting.map(|e| e["data"].clone()).unwrap_or_default();
                until = (
                    waiting["until"].as_u64().unwrap_or(0),
                    waiting["quiet"] == true,
                );
                let wait = SigWait {
                    again: false,
                    signal: Some(&w.signal),
                    bind: &w.out_name,
                    cond: w.cond.as_ref(),
                    within_ms: 0,
                    for_text: said,
                    def: w.def,
                    follow: false,
                    fresh: false,
                };
                let set = match w.and.is_empty() {
                    true => self.there_for(&wait, &waiting)?.map(|(s, _)| vec![s]),
                    false => self.whole_set(w, a)?,
                };
                let Some(set) = set else { continue };
                // One that two of them would take is the first one's.
                let at = several::whole_at(&set);
                if let Some(at) = at.filter(|at| first.as_ref().is_none_or(|(m, ..)| at < m)) {
                    first = Some((at, k, set));
                }
            }
            match first {
                Some((_, k, mut set)) => {
                    let (a, p, w) = &waits[k];
                    match set.pop() {
                        Some(s) if w.and.is_empty() => _ = self.takes(a, p, 0, w.def, s),
                        last => {
                            set.extend(last);
                            self.takes_set(w, a, p, set);
                        }
                    }
                }
                None if self.clock() >= until.0 => {
                    for (a, p, w) in &waits {
                        for n in 0..w.each().count() {
                            let d =
                                json!({"after": said, "round": n, "def": w.def, "quiet": until.1});
                            self.emit(a, p, "signal.timeout", n as u32, d);
                        }
                    }
                    return Ok(Heard::Over(if until.1 { "quiet" } else { "timeout" }));
                }
                None => return Err(Stop::Waiting),
            }
        }
        let k = came(self).unwrap_or(0);
        for (a, p, w) in waits
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != k)
            .map(|x| x.1)
        {
            for n in 0..w.each().count() {
                let d = json!({"after": "", "round": n, "def": w.def, "over": true});
                self.emit(a, p, "signal.timeout", n as u32, d);
            }
        }
        Ok(Heard::Ear(k))
    }

    /// Whether its `until` holds, of what was heard by now.
    fn has_heard_enough(&mut self, l: &'a Hearing, all: &[Value]) -> R<bool> {
        let Some((until, src)) = &l.until else {
            return Ok(false);
        };
        if let (Some(b), Some(here)) = (&l.bind, self.scopes.last_mut()) {
            here.insert(b.clone(), Value::Array(all.to_vec()));
        }
        match self.eval(until) {
            Ok(Value::Bool(b)) => Ok(b),
            Ok(v) => Err(Stop::Failed(format!(
                "`until {src}` is {v}, not true or false"
            ))),
            Err(m) => Err(Stop::Failed(format!("`until {src}`: {m}"))),
        }
    }

    fn heard_out(
        &mut self,
        l: &Hearing,
        at: &str,
        path: &str,
        why: &str,
        rounds: usize,
        last: Option<String>,
    ) {
        let mut d = json!({"seq": l.seq, "def": l.def, "why": why, "rounds": rounds});
        if let Some(signal) = last {
            d["signal"] = json!(signal);
        }
        if let ("until", Some((_, src))) = (why, &l.until) {
            d["until"] = json!(src);
        }
        self.emit(at, path, "listen.over", l.seq as u32, d);
    }
}
