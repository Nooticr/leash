//! Work taken from a queue by steps that are given up on, while the run goes
//! on without them: a `try` that is begun again or skipped, an item that an
//! `isolated` loop goes on without, a way that lost its race, a branch that
//! was stopped, a workflow whose failure is told to the agent that called it.
//!
//! What they had taken and not dealt with goes back to its queue there and
//! then (`queue.released`), and not as the run ends: another try would find
//! the queue empty, do nothing and say that all went well. What a run still
//! holds as it ends is let go of there (`Runtime::lets_go`).

use super::*;
use crate::race::Places;

/// Why it goes back.
#[derive(Clone, Copy)]
pub(super) enum Given<'w> {
    /// The steps are tried again, and take it anew.
    Again,
    /// They failed. What they had begun waits, and the failure is counted, as
    /// after a run that failed.
    Failed(&'w str),
    /// They were stopped, or came too late: nothing is counted as a failure.
    Up(&'w str),
}

/// What deals with an item of a queue: it is in hand no more.
const DEALT: [&str; 4] = ["queue.closed", "queue.handed", "queue.refused", "queue.put"];

impl<'a, 'h> Runtime<'a, 'h> {
    pub(super) fn out_of_hand(
        &mut self,
        places: &Places,
        (at, path, key): (&str, &str, u32),
        how: Given,
    ) -> R<()> {
        if self.file.queues.is_empty() {
            return Ok(());
        }
        if let Some(e) = self.journal.recorded(at, "queue.released", key) {
            self.fell_no_more(&e["data"]);
            return Ok(());
        }
        let its = self.in_hand_at(places);
        if its.is_empty() {
            return Ok(());
        }
        let fail = |m: String| Stop::Failed(format!("what was taken is not given back: {m}"));
        let board = self.board.clone();
        let board = board.ok_or_else(|| fail("this run has nowhere to keep it".into()))?;
        let key_of_op = |what: &str| format!("{}:{at}#{key}{what}", self.run_id);
        let (key_failed, key_back) = (key_of_op("failed"), key_of_op("released"));
        let mut said = json!({});
        let mut told = String::new();
        if let Given::Failed(why) = how {
            told = crate::expr::short(&json!(crate::expr::one_line(why)), 300);
            let begun: Vec<(String, String)> = {
                let h = self.hands.lock().unwrap_or_else(|e| e.into_inner());
                its.iter()
                    .filter(|i| h.begun.contains(i))
                    .cloned()
                    .collect()
            };
            // None begun: what had it all in hand failed on all of it.
            let named = if begun.is_empty() { its.clone() } else { begun };
            if let Some(wf) = self.file.workflow(&self.kept_wf) {
                self.tell_set_aside(wf, &named, &told, (at, path));
            }
            let mut why = json!(told);
            crate::redact::value(&mut why);
            let op = crate::keep::Op::Failed {
                run: self.run_id.clone(),
                items: Some(named),
                why: why.as_str().unwrap_or("").to_string(),
                wait: retry_first_ms(),
                tries: self.tries(),
            };
            let failed = crate::board::kept(&*board, &key_failed, &op, self.clock());
            said["failed"] = failed.map_err(fail)?;
        }
        let why = match how {
            // What a program reads of the item is as it was for the first try.
            Given::Again => "",
            Given::Failed(_) => "the steps that had it open failed",
            Given::Up(_) => "the steps that had it open were given up",
        };
        let op = crate::keep::Op::HandBack {
            run: self.run_id.clone(),
            items: its,
            why: why.to_string(),
            idle: matches!(how, Given::Up(_)),
        };
        let back = crate::board::kept(&*board, &key_back, &op, self.clock());
        said["items"] = back.map_err(fail)?;
        said["why"] = match how {
            Given::Again => json!("it is tried again"),
            Given::Failed(_) => json!(told),
            Given::Up(why) => json!(why),
        };
        self.fell_no_more(&said);
        if super::race::list(&said["items"]).next().is_none()
            && super::race::list(&said["failed"]).next().is_none()
        {
            return Ok(());
        }
        self.wrote(at, path, crate::when::Wrote::Queues)?;
        self.emit(at, path, "queue.released", key, said);
        Ok(())
    }

    /// The items that steps at these places took last, and that the run has
    /// not dealt with since.
    fn in_hand_at(&self, places: &Places) -> Vec<(String, String)> {
        let text = |v: &Value| v.as_str().unwrap_or("").to_string();
        self.journal.with(|j| {
            let its = |e: &Value| {
                let a = e["addr"].as_str().unwrap_or("");
                places.has(a) || places.lane(a).is_some()
            };
            if !j.of_kind("queue.taken").any(its) {
                return vec![];
            }
            let mut held: Vec<(String, String)> = vec![];
            for e in &j.events {
                let (kind, d) = (e["kind"].as_str().unwrap_or(""), &e["data"]);
                if kind == "queue.taken" {
                    let queue = text(&d["queue"]);
                    let here = its(e);
                    for i in super::race::list(&d["items"]) {
                        let one = (queue.clone(), text(&i["id"]));
                        held.retain(|h| *h != one);
                        if here {
                            held.push(one);
                        }
                    }
                } else if kind == "queue.released" {
                    for i in super::race::list(&d["items"]).chain(super::race::list(&d["failed"])) {
                        let one = (text(&i["queue"]), text(&i["id"]));
                        held.retain(|h| *h != one);
                    }
                } else if DEALT.contains(&kind) {
                    let from = if kind == "queue.handed" {
                        "from"
                    } else {
                        "queue"
                    };
                    let one = (text(&d[from]), text(&d["id"]));
                    held.retain(|h| *h != one);
                }
            }
            held
        })
    }

    /// With what ends these steps goes which items they had begun: read back,
    /// it is not played again, and nothing else would say so.
    pub(super) fn had_begun(&self, places: &Places, d: &mut Value) {
        if self.file.queues.is_empty() {
            return;
        }
        let mut its = self.in_hand_at(places);
        let h = self.hands.lock().unwrap_or_else(|e| e.into_inner());
        its.retain(|i| h.begun.contains(i));
        if !its.is_empty() {
            d["open"] = json!(its);
        }
    }

    /// What such a line says is known again.
    pub(super) fn begun_then(&self, e: &Value) {
        let mut h = self.hands.lock().unwrap_or_else(|e| e.into_inner());
        for i in super::race::list(&e["data"]["open"]) {
            let text = |n: usize| i[n].as_str().unwrap_or("").to_string();
            let one = (text(0), text(1));
            if !h.begun.contains(&one) {
                h.begun.push(one);
            }
        }
    }

    /// Those that failed in a loop that went on without them are counted as
    /// the run ends, if it still has them.
    fn fell_no_more(&self, said: &Value) {
        let mut h = self.hands.lock().unwrap_or_else(|e| e.into_inner());
        for i in super::race::list(&said["items"]).chain(super::race::list(&said["failed"])) {
            h.failed
                .retain(|(q, id)| i["queue"] != q.as_str() || i["id"] != id.as_str());
        }
    }
}
