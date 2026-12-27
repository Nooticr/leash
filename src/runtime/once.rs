//! A call that does a thing once, across the attempts of a task and across
//! runs: see `crate::once` for what is kept on the board.
//!
//! - Without `by`: a call a task's earlier attempt made, with the same
//!   arguments, and that was answered, is not sent again in a later one (an
//!   `on fail` retry, a person's `retry`, an attempt played again after a
//!   crash). The agent is given what it answered. Its key is the same in
//!   every attempt, so a service can tell too.
//! - With `by`: the value of that input names the thing; the board says
//!   whether any run has done it, and what it answered.

use super::*;
use crate::once::Taken;

/// What the program says of a call to a tool done `once by` an input,
/// before anyone is asked about it.
pub(super) enum Ahead {
    /// Not done by any run: sent, under this key.
    Send {
        key: String,
        by: String,
        value: String,
    },
    /// Done: what it answered, as the agent or the step is told it.
    Done {
        told: String,
        answer: String,
        fit: bool,
    },
    /// Not sent, and why.
    Refused(String),
}

impl<'a, 'h> Runtime<'a, 'h> {
    /// What the agent of this task did outside the program in attempts that
    /// are over (`from` is where the one that goes on begins): the tool, and
    /// what it was given. Not what a tool the task `requires` did, which has
    /// words of its own, nor what only reads.
    pub(super) fn done_for(
        &self,
        t: &Task,
        a: &str,
        from: usize,
        shown: &dyn Fn(&str) -> bool,
    ) -> Vec<(String, Value)> {
        let f = self.file;
        let owed: Vec<String> = t.requires.iter().filter_map(|r| f.full_tool(r)).collect();
        let acts = |full: &str| match full.strip_prefix("leash.") {
            Some(own) => crate::web::acts(own) || crate::files::WRITERS.contains(&own),
            None => crate::unrecorded::acts(f, full),
        };
        self.journal.with(|j| {
            // Not what stands in the conversation it goes on with: the calls
            // of a stretch that ended in other hands.
            let mut all: Vec<&Value> = vec![];
            let mut since = 0;
            for (_, e) in j.placed(a).take_while(|(i, _)| *i < from) {
                match e["kind"].as_str() {
                    Some("task.handed") => {
                        if shown(e["data"]["from"].as_str().unwrap_or("")) {
                            all.truncate(since);
                        }
                        since = all.len();
                    }
                    Some("task.attempt_failed" | "task.attempt_interrupted") => since = all.len(),
                    _ => all.push(e),
                }
            }
            let mine: Vec<_> = (all.into_iter())
                .filter(|e| e["data"]["by"].is_null())
                .filter(|e| e["kind"] == "tool.called" || e["kind"] == "tool.returned")
                .map(crate::journal::as_it_was)
                .collect();
            let mut out: Vec<(String, Value)> = vec![];
            for pair in mine.windows(2) {
                let (called, came) = (&pair[0]["data"], &pair[1]["data"]);
                let answered = pair[0]["kind"] == "tool.called"
                    && pair[1]["kind"] == "tool.returned"
                    && came["ok"] == true
                    && came["tool"] == called["tool"];
                let Some(full) = called["tool"].as_str().filter(|_| answered) else {
                    continue;
                };
                let one = (full.to_string(), called["args"].clone());
                if acts(full) && !owed.contains(&one.0) && !out.contains(&one) {
                    out.push(one);
                }
            }
            out
        })
    }

    /// A call with these arguments that an earlier attempt of the task at
    /// this address made and was answered: (that attempt, its key, the answer).
    pub(super) fn done_before(
        &self,
        a: &str,
        full: &str,
        again: &str,
        attempt: u32,
    ) -> Option<(u32, String, String)> {
        self.journal.with(|j| {
            // What was done before this attempt began: by earlier attempts,
            // and by this one before it waited on a person and went on.
            let since = j
                .placed(a)
                .rev()
                .find(|(_, e)| e["kind"] == "task.started")
                .map_or(j.events.len(), |(i, _)| i);
            let mine: Vec<_> = j
                .placed(a)
                .take_while(|(i, _)| *i < since)
                .map(|(_, e)| e)
                .filter(|e| e["data"]["by"].is_null())
                .filter(|e| {
                    matches!(
                        e["kind"].as_str(),
                        Some("tool.called" | "tool.returned" | "once.found")
                    )
                })
                .filter_map(|e| {
                    let n = e["k"].as_str()?.rsplit('|').nth(1)?.parse::<u32>().ok()?;
                    (n <= attempt).then(|| (crate::journal::as_it_was(e), n))
                })
                .collect();
            let same = |e: &Value| {
                e["data"]["tool"] == full
                    && format!("{full} {}", canonical(&e["data"]["args"])) == again
            };
            for (i, (e, n)) in mine.iter().enumerate() {
                if e["kind"] == "once.found" && same(e) {
                    return Some((
                        *n,
                        e["data"]["key"].as_str().unwrap_or("").to_string(),
                        e["data"]["answer"].as_str().unwrap_or("").to_string(),
                    ));
                }
                if e["kind"] != "tool.called" || !same(e) {
                    continue;
                }
                let Some((r, _)) = mine.get(i + 1) else {
                    continue;
                };
                if r["kind"] == "tool.returned"
                    && r["data"]["ok"] == true
                    && r["data"]["tool"] == full
                {
                    let d = &r["data"];
                    let answer = if d["answer"].is_string() {
                        &d["answer"]
                    } else {
                        &d["result"]
                    };
                    return Some((
                        *n,
                        e["data"]["key"].as_str().unwrap_or("").to_string(),
                        answer
                            .as_str()
                            .map(String::from)
                            .unwrap_or_else(|| answer.to_string()),
                    ));
                }
            }
            None
        })
    }

    /// For a tool done `once by` an input: whether this call is sent, and
    /// under what key, or what was done already. Read only: the thing is
    /// claimed by `once_take`, right before the call goes.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn once_ahead(
        &mut self,
        a: &str,
        p: &str,
        n: u32,
        name: &str,
        full: &str,
        by: &str,
        args: &Value,
    ) -> Ahead {
        let Some(value) = self.once_value(full, args, by) else {
            return Ahead::Refused(format!(
                "`{name}` is done once by `{by}`, and this call gives no `{by}`: it is not sent"
            ));
        };
        let Some(board) = self.board.clone() else {
            return Ahead::Refused(format!(
                "`{name}` is done once by `{by}`, and this run has nowhere to keep what was done"
            ));
        };
        let held = match crate::once::peek(&*board, full, &value) {
            Ok(h) => h,
            Err(m) => {
                return Ahead::Refused(format!("`{name}`: what was done once cannot be read: {m}"))
            }
        };
        match held {
            None => Ahead::Send {
                key: call_key(&self.run_id, "once", full, &json!({ by: value }), 0),
                by: by.to_string(),
                value,
            },
            Some(r) if r["state"] == "done" && self.is_there(full, &r) => {
                self.once_found(a, p, n, name, full, by, &value, &r)
            }
            Some(r) if r["state"] == "sent" && r["run"] != self.run_id.as_str() => {
                Ahead::Refused(busy(name, full, by, &value, &r))
            }
            // Sent by this run and cut, failed, or done in another database
            // than the one the program has now: the same call again.
            Some(r) => Ahead::Send {
                key: r["key"].as_str().unwrap_or("").to_string(),
                by: by.to_string(),
                value,
            },
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn once_found(
        &mut self,
        a: &str,
        p: &str,
        n: u32,
        name: &str,
        full: &str,
        by: &str,
        value: &str,
        r: &Value,
    ) -> Ahead {
        // What was answered to somebody else's key is theirs.
        let own = r["with"].as_str() == self.once_with(full).as_deref();
        let answer = r["answer"].as_str().filter(|_| own);
        let answer = answer.unwrap_or("").to_string();
        let fit = own && r["fit"] != false;
        let when = r["updated"]
            .as_u64()
            .map(crate::keep::show)
            .unwrap_or_default();
        let whose = match r["run"].as_str() {
            Some(run) if run == self.run_id => "earlier in this run".to_string(),
            Some(run) if !run.is_empty() => format!("by run {run}, {when}"),
            _ => when.clone(),
        };
        self.emit(
            a,
            p,
            "once.found",
            n,
            json!({"tool": full, "input": by, "value": value, "run": r["run"], "key": r["key"],
                "version": r["version"], "at": r["updated"],
                "answer": expr::short(&Value::from(answer.clone()), 400)}),
        );
        let told = if !own {
            format!("`{name}` was already done for {by} {value} ({whose}), with another key than this run was given: it is not done again, and what it answered is not this run's to read")
        } else if fit {
            format!("`{name}` was already done for {by} {value} ({whose}): it is not done again. It answered: {answer}")
        } else {
            format!("`{name}` was already done for {by} {value} ({whose}): it is not done again. What it answered is not shown")
        };
        Ahead::Done { told, answer, fit }
    }

    /// Whether what is said to be done is done where the program looks. A
    /// database keeps the word beside the change, so it is the one to say:
    /// this one may be another than the change was made in, or the same one
    /// made anew. (What a test or a person said is done has no key.)
    fn is_there(&mut self, full: &str, r: &Value) -> bool {
        match r["key"].as_str() {
            Some(key) if !key.is_empty() => self.host.in_database(full, key).unwrap_or(true),
            _ => true,
        }
    }

    /// Right before the call goes: the thing is claimed for this run, or,
    /// if another run got there meanwhile, found.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn once_take(
        &mut self,
        a: &str,
        p: &str,
        n: u32,
        name: &str,
        full: &str,
        by: &str,
        value: &str,
        key: &str,
        args: &Value,
    ) -> Ahead {
        let Some(board) = self.board.clone() else {
            return Ahead::Refused(format!(
                "`{name}`: this run has nowhere to keep what was done"
            ));
        };
        let with = self.once_with(full);
        let run = &self.run_id.clone();
        let take = |void| {
            crate::once::take(
                &*board,
                full,
                by,
                value,
                run,
                key,
                args,
                with.as_deref(),
                void,
            )
        };
        let mut taken = take(None);
        if let Ok(Taken::Found(r)) = &taken {
            if !self.is_there(full, r) {
                taken = take(r["version"].as_u64());
            }
        }
        match taken {
            Ok(Taken::Go { key, version }) => {
                self.emit(
                    a,
                    p,
                    "once.claimed",
                    n,
                    json!({"tool": full, "input": by, "value": value, "key": key, "version": version}),
                );
                Ahead::Send {
                    key,
                    by: by.to_string(),
                    value: value.to_string(),
                }
            }
            Ok(Taken::Found(r)) => self.once_found(a, p, n, name, full, by, value, &r),
            Ok(Taken::Busy(r)) => Ahead::Refused(busy(name, full, by, value, &r)),
            Err(m) => Ahead::Refused(format!("`{name}`: what was done once cannot be kept: {m}")),
        }
    }

    /// What the call answered, kept for every run after this one.
    pub(super) fn once_settle(
        &mut self,
        full: &str,
        value: &str,
        answer: Result<(&str, bool), &str>,
    ) -> Value {
        let Some(board) = self.board.clone() else {
            return Value::Null;
        };
        match crate::once::settle(&*board, full, value, &self.run_id, answer) {
            Ok(v) => json!(v),
            Err(m) => json!(m),
        }
    }
}

fn busy(name: &str, full: &str, by: &str, value: &str, r: &Value) -> String {
    format!(
        "`{name}` for {by} {value} is under way in run {} (since {}), and its answer is not in yet: it is not sent twice. If that run is gone, a person clears it: `leash once <program> clear {full} {value}`",
        r["run"].as_str().unwrap_or("?"),
        r["updated"].as_u64().map(crate::keep::show).unwrap_or_default()
    )
}
