//! `r = try { ... } on fail { ... }`, `run x(...) -> r { on fail { ... } }`:
//! several steps that are one piece of work, and what is done when it fails.
//!
//! Each try is played like an item of a loop, at an address of its own. One
//! that fails puts right what it did, by its `undo`s, and is written down as
//! failed (`item.failed`, with all that is known of the failure): played
//! again for another reason, the run reads back that it failed and why, and
//! does none of it anew. The policy then says what is next: another try,
//! after a wait; or people are told, and the run goes on without it or ends.
//! That it is over is on record too (`tries.spent`).
//!
//! What ends the whole run (a limit it has spent, a person who stops it) is
//! no failure of the piece, and is not dealt with here.

use super::call::NO_WAY;
use super::hands::Given;
use super::*;
use crate::ast::Again;

/// A try under way: its steps stand at `<addr>.<number><idx>[n]`.
#[derive(Clone)]
pub(super) struct Try {
    addr: String,
    idx: String,
    n: u32,
}

impl Try {
    /// Where, in the address of one of its steps, its number stands.
    fn sits(&self, a: &str) -> Option<std::ops::Range<usize>> {
        let rest = a.strip_prefix(self.addr.as_str())?.strip_prefix('.')?;
        let rest = rest.trim_start_matches(|c: char| c.is_ascii_digit());
        let n = self.n.to_string();
        let after = rest.strip_prefix(self.idx.as_str())?.strip_prefix('[')?;
        after.strip_prefix(n.as_str())?.strip_prefix(']')?;
        let at = a.len() - after.len();
        Some(at..at + n.len())
    }
}

/// Whether `b` is the address of the same step as `a`, whatever number stands
/// in it at `sits`.
fn same_step(a: &str, b: &str, sits: &[std::ops::Range<usize>]) -> bool {
    let (mut from, mut rest) = (0, b);
    for s in sits {
        let Some(after) = rest.strip_prefix(&a[from..s.start]) else {
            return false;
        };
        rest = after.trim_start_matches(|c: char| c.is_ascii_digit());
        from = s.end;
    }
    rest == &a[from..]
}

/// The tasks and the workflows among these steps.
fn named<'s>(steps: &'s [Step], out: &mut Vec<&'s str>) {
    for s in steps {
        match s {
            Step::Task(t) => out.push(&t.name),
            Step::Run(r) => out.push(&r.target),
            Step::Workflow(w) => out.push(&w.name),
            _ => {}
        }
        s.blocks().into_iter().for_each(|b| named(b, out));
    }
}

/// What became of a call in an earlier try of the steps it is part of.
pub(super) enum Before {
    /// It failed, and may have done its work all the same: it is the same
    /// call, sent under the same key.
    Unsure(String),
    /// It was answered, and nothing put it right since.
    Done { key: String, answer: Value },
}

impl<'a, 'h> Runtime<'a, 'h> {
    /// What became of this very call the last time these steps were tried.
    pub(super) fn before(&self, a: &str, full: &str, args: &Value) -> Option<Before> {
        if self.trying.iter().all(|t| t.n == 0) {
            return None;
        }
        let mut sits: Vec<_> = self.trying.iter().filter_map(|t| t.sits(a)).collect();
        sits.sort_by_key(|s| s.start);
        self.journal.with(|j| {
            let last = j.events.iter().rev().find(|e| {
                matches!(e["kind"].as_str(), Some("call.done" | "call.failed"))
                    && e["addr"]
                        .as_str()
                        .is_some_and(|b| b != a && same_step(a, b, &sits))
            })?;
            let at = last["addr"].as_str()?;
            let sent = j
                .at(at)
                .rev()
                .find(|e| e["kind"] == "tool.called" || e["kind"] == "once.found")?;
            let sent = as_it_was(sent);
            let d = &sent["data"];
            if d["tool"] != full || canonical(&d["args"]) != canonical(args) {
                return None;
            }
            let key = d["key"].as_str().unwrap_or("").to_string();
            if last["kind"] == "call.failed" {
                return Some(Before::Unsure(key));
            }
            // An `undo` right after it is what puts it right.
            let (head, tail) = at.rsplit_once('.')?;
            let digits = tail.len() - tail.trim_start_matches(|c: char| c.is_ascii_digit()).len();
            let next = tail[..digits].parse::<usize>().ok()? + 1;
            let undo = format!("{head}.{next}{}", &tail[digits..]);
            let undone = j.recorded(&undo, "undo.ready", 0).is_some();
            (!undone).then(|| Before::Done {
                key,
                answer: as_it_was(last)["data"]["output"].clone(),
            })
        })
    }

    pub(super) fn tried(
        &mut self,
        f: &'a For,
        again: &'a Again,
        addr: &str,
        path: &str,
        idx: &str,
    ) -> R<Flow> {
        let around = self.apart.replace(self.hooks.len());
        let out = self.tried_apart(f, again, addr, path, idx);
        self.apart = around;
        out
    }

    fn tried_apart(
        &mut self,
        f: &'a For,
        again: &'a Again,
        addr: &str,
        path: &str,
        idx: &str,
    ) -> R<Flow> {
        let at = format!("{addr}{idx}");
        // Where its waits are kept, and who is told.
        let own = format!("{at}#try{}", f.seq);
        let p = format!("{path}/{}{idx}", f.called().replace(' ', "."));
        let policy = again.acts.as_slice();
        let levels = [Level {
            acts: policy,
            agent_owned: false,
        }];
        fn over_of<'s>(f: &For, addr: &'s str, path: &'s str, idx: &'s str) -> undo::Over<'s> {
            undo::Over {
                addr,
                path,
                idx,
                seq: f.seq as u32,
                what: None,
                why: None,
            }
        }
        // How many times it fell under each part of the policy.
        let mut fell: HashMap<String, u32> = HashMap::new();
        for n in 0u32.. {
            let key = key_of(&[&f.seq.to_string(), &n.to_string()]);
            let over = self.journal.recorded(&at, "item.failed", key);
            // A try that had begun is walked all the same: what is under
            // way in it is wound up.
            if let (Err(stop), None) = (self.stop_here(), &over) {
                let begun = crate::race::Places::of([f.steps.as_slice()], addr, idx);
                let its =
                    |e: &Value| begun.lane(e["addr"].as_str().unwrap_or("")) == Some(n as usize);
                if !self.journal.with(|j| j.events.iter().any(its)) {
                    return Err(stop);
                }
            }
            match n {
                0 => self.emit(
                    &at,
                    path,
                    "loop.expanded",
                    f.seq as u32,
                    json!({"seq": f.seq, "def": f.def, "over": f.called(), "count": 1, "parallel": null, "isolated": true}),
                ),
                n => self.emit(
                    &at,
                    path,
                    "loop.grew",
                    key,
                    json!({"seq": f.seq, "def": f.def, "count": n + 1}),
                ),
            }
            self.scopes.push(HashMap::new());
            self.yields.push(vec![]);
            self.trying.push(Try {
                addr: addr.to_string(),
                idx: idx.to_string(),
                n,
            });
            let here = format!("{idx}[{n}]");
            if let Some(last) = n.checked_sub(1) {
                let mut names = vec![];
                named(&f.steps, &mut names);
                let last = format!("{idx}[{last}]");
                self.host.tried_anew(path, &names, &last, &here);
            }
            let r = self.item_steps(f, addr, path, &here);
            self.trying.pop();
            let given = self.yields.pop().unwrap_or_default();
            self.scopes.pop();
            let why = match r {
                Err(Stop::Failed(why)) if !self.spent_out() => why,
                Ok(flow) => {
                    match &f.bind {
                        Some(b) => {
                            let last = given.into_iter().next_back();
                            self.bind(b, last.unwrap_or(Value::Null));
                        }
                        None => self.handed_out(given),
                    }
                    self.piece_done(again, n + 1, None);
                    return Ok(flow);
                }
                Err(stop) => return Err(stop),
            };
            let f_ = match over {
                Some(e) => e["data"]["failure"].clone(),
                None => self.item_failed(f, n as usize, n as usize + 1, &why, (addr, path, idx)),
            };
            // It is over, and was in an earlier play of the run.
            let spent = self.journal.recorded(&at, "tries.spent", f.seq as u32);
            let kind = f_["kind"].as_str().and_then(FailKind::parse);
            let kind = kind.unwrap_or(FailKind::Other);
            let (sect, of) = match self.in_charge(&levels, &f_)? {
                Some(c) => (c.acts, c.counted()),
                None => (failure::plain(policy), "plain".to_string()),
            };
            let nth = fell.entry(of).or_default();
            *nth += 1;
            let nth = *nth;
            let mut r = self.retries(sect, &f_)?;
            let waits = r.waits_ms(&f_, nth, &format!("{}/{own}", self.run_id));
            // No other try of it would be let through, or in time.
            if why.contains(NO_WAY) || self.too_late(&own, n + 1, r.limit, waits, true) {
                r.count = 0;
            }
            let sect = match nth > r.count && failure::hands_on(sect) {
                true => failure::plain(policy),
                false => sect,
            };
            if nth <= r.count {
                self.tried_enough(&f.called(), nth)?;
                if waits > 0 {
                    self.hold(&own, &p, kind, n + 1, nth, waits)?;
                }
                self.hands_back(&f.steps, &over_of(f, addr, path, &here), Given::Again)?;
                continue;
            }
            let skips = failure::skips(sect);
            if spent.is_none() {
                let mut told = HashMap::new();
                for (name, v) in failure_values(&f_, &why) {
                    if !self.scopes.iter().any(|s| s.contains_key(name)) {
                        told.insert(name.to_string(), v);
                    }
                }
                self.fail_words(sect, Some(&told), &own, &p);
                self.emit(
                    &at,
                    path,
                    "tries.spent",
                    f.seq as u32,
                    json!({"seq": f.seq, "def": f.def, "of": f.called(), "tries": n + 1, "reason": why, "skipped": skips}),
                );
            }
            if !skips {
                return Err(Stop::Failed(why));
            }
            self.hands_back(
                &f.steps,
                &over_of(f, addr, path, &here),
                Given::Failed(&why),
            )?;
            if let Some(b) = &f.bind {
                self.bind(b, Value::Null);
            }
            self.piece_done(again, n + 1, Some(&f_));
            return Ok(Flow::Next);
        }
        Ok(Flow::Next)
    }

    /// What steps with no name of their own yielded is of the block around.
    fn handed_out(&mut self, given: Vec<Value>) {
        if let Some(around) = self.yields.last_mut() {
            around.extend(given);
        }
    }

    /// `work(r)`: how the piece of work went.
    fn piece_done(&mut self, again: &Again, tries: u32, failed: Option<&Value>) {
        let Some(name) = again.work.as_deref() else {
            return;
        };
        if self.file.asked.contains(crate::work::WORK) {
            self.bind(name, crate::work::of_a_piece(tries, failed));
        }
    }

    /// What is written of a workflow that failed: why, and all else that is
    /// known of it.
    pub(super) fn failed_with(&self, why: &str) -> Value {
        let mut d = self.failure_of(why);
        if let Some(d) = d.as_object_mut() {
            d.remove("wait_ms");
        }
        d
    }

    /// All that is known of the failure that ended something for this
    /// reason, read from what the journal says of the step it began at: the
    /// kind, the tool, the status, the code.
    pub(super) fn failure_of(&self, why: &str) -> Value {
        let ends = |e: &Value, k: &str| {
            let r = e["data"][k].as_str().filter(|r| !r.is_empty());
            r.is_some_and(|r| why.ends_with(r))
        };
        let step = |d: &mut Value, e: &Value| {
            let last = e["path"].as_str().unwrap_or("").rsplit('/').next();
            let last = last.unwrap_or("").split('[').next().unwrap_or("");
            d["step"] = json!(last);
            d["path"] = e["path"].clone();
        };
        // Several may have said the same (the items of a loop, side by
        // side): the one it is about is the one where this failure began.
        let began = self.beginning(why);
        let there = began.map(|b| b.path.as_str());
        let of = |j: &crate::journal::Journal, kind: &str, k: &str| {
            let mut all = j.of_kind(kind).rev().filter(|e| ends(e, k));
            let last = all.next()?;
            let its = |e: &&Value| {
                let at = e["path"].as_str().unwrap_or("");
                there.is_none_or(|p| p == at || p.starts_with(at) && kind == "fail.given")
            };
            if its(&last) {
                return Some(last.clone());
            }
            Some(all.take(200).find(its).unwrap_or(last).clone())
        };
        let mut given = false;
        let mut f = self.journal.with(|j| {
            // The words of the program itself, and what it says they are.
            if let Some(e) = of(j, "fail.given", "reason") {
                given = true;
                if e["data"]["kind"].is_string() {
                    return Some(e["data"].clone());
                }
            }
            if let Some(e) = &of(j, "task.failed", "reason") {
                let at = e["addr"].as_str().unwrap_or("");
                let last = j.at(at).rev().find(|e| e["kind"] == "task.attempt_failed");
                let mut d = last.map_or(json!({}), |l| l["data"].clone());
                step(&mut d, e);
                if e["data"]["kind"].is_string() {
                    d["kind"] = e["data"]["kind"].clone();
                }
                return Some(d);
            }
            if let Some(e) = &of(j, "call.failed", "reason") {
                let mut d = e["data"].clone();
                step(&mut d, e);
                return Some(d);
            }
            // A signal that a step waited to see sent, and was not.
            if let Some(e) = &of(j, "signal.unsent", "reason") {
                let mut d = e["data"].clone();
                step(&mut d, e);
                return Some(d);
            }
            let refused = |e: &&Value| e["data"]["ok"] == false && ends(e, "result");
            let tool = j.of_kind("tool.returned").rev().find(refused)?;
            let mut d = tool["data"].clone();
            step(&mut d, tool);
            Some(d)
        });
        let was = f.take().unwrap_or(Value::Null);
        let mut out = serde_json::Map::new();
        let kind = was["kind"].as_str().and_then(FailKind::parse);
        out.insert("kind".into(), json!(kind.unwrap_or(FailKind::Other).name()));
        out.insert("reason".into(), json!(why));
        for k in [
            "tool", "source", "status", "code", "title", "step", "path", "at", "wait_ms",
        ] {
            if !was[k].is_null() {
                out.insert(k.into(), was[k].clone());
            }
        }
        for (k, said) in [
            ("status", failure::status_of(why).map(|s| json!(s))),
            ("code", failure::code_of(why).map(|s| json!(s))),
            ("title", failure::title_of(why).map(|s| json!(s))),
            ("wait_ms", failure::retry_after_ms(why).map(|s| json!(s))),
        ] {
            if let (Some(said), false) = (said, out.contains_key(k)) {
                out.insert(k.into(), said);
            }
        }
        // A loop that its breaker stopped: what the last item met is beside it.
        let tripped = self.journal.with(|j| {
            let mut all = j.of_kind("loop.tripped").rev();
            all.any(|e| ends(e, "reason"))
        });
        if tripped {
            out.insert("code".into(), json!(failure::TRIPPED));
        }
        super::began::told(began, given, &mut out);
        Value::Object(out)
    }
}
