//! `emit order_placed(o) sent within 10s`: the step ends once the `events`
//! blocks that send the signal have handed it over, and fails if one cannot.
//!
//! The journal stays the outbox (`crate::bus`): the signal is written there
//! first, and whoever sends it, this run or the server beside it, does so under
//! one lock. What became of it goes on record (`signal.sent`, `signal.unsent`),
//! so a run played again does not wait again.

use super::*;
use crate::ast::Emit;
use crate::bus::{Awaited, Bus, Fate};
use crate::failure::{FailKind, Failure};

/// The blocks of the program, opened by whichever branch waits first, and
/// lent to one at a time: each holds a connection of its own.
pub(super) type Buses = std::sync::Arc<std::sync::Mutex<Vec<Vec<Bus>>>>;

impl<'a, 'h> Runtime<'a, 'h> {
    /// What is on record of a signal that is waited for: whether there is
    /// anything, or why it was not taken.
    pub(super) fn seen_off(&self, a: &str) -> R<bool> {
        if let Some(e) = self.journal.recorded(a, "signal.unsent", 0) {
            if e["data"]["stopped"] == true {
                self.stop_here()?;
            }
            let why = e["data"]["reason"].as_str().unwrap_or("").to_string();
            return Err(Stop::Failed(why));
        }
        Ok(self.journal.recorded(a, "signal.sent", 0).is_some())
    }

    /// The blocks that send this signal. They are there before it is said:
    /// one that nobody opened yet sends what is said from then on.
    pub(super) fn buses_for(&self, signal: &str) -> R<Vec<Bus>> {
        if self.no_sleep || !self.host.live() {
            return Ok(vec![]);
        }
        let there = self.buses.lock().unwrap_or_else(|e| e.into_inner()).pop();
        let all = match there {
            Some(all) => all,
            None => {
                let file = std::sync::Arc::new(self.file.clone());
                let tenant = match self.tenant.as_str() {
                    "" => crate::tenant::DEFAULT,
                    t => t,
                };
                crate::bus::all(&file, self.folder().as_deref(), &self.member, tenant)
                    .map_err(|m| Stop::Failed(format!("`emit {signal}`: {m}")))?
            }
        };
        Ok(all)
    }

    /// Waits until each block that sends it has handed the signal over.
    pub(super) fn see_off(
        &mut self,
        em: &'a Emit,
        mut buses: Vec<Bus>,
        (a, p): (&str, &str),
    ) -> R<()> {
        let within = em.sent.as_deref();
        let long = within.map_or("", |w| w.time.as_str());
        let limit = self.limit_of("sent within", within)?.unwrap_or(0);
        let said = self.journal.recorded(a, "signal.emitted", 0);
        let said = said.unwrap_or(Value::Null);
        // From when it was said: a run that was cut off meanwhile has what is
        // left of it, and one try.
        let since = said["ts"].as_u64().unwrap_or_else(|| self.clock());
        let gone = self.clock().saturating_sub(since);
        let mut left = limit.saturating_sub(gone);
        // (The steps it is one of have a time together: it is over first.)
        if let Some((all, _)) = self.until {
            left = left.min(all.saturating_sub(self.clock()) + super::nap::PAST_MS);
        }
        let left = std::time::Duration::from_millis(left);
        let until = std::time::Instant::now() + left;
        let id = match said["data"]["id"].as_str() {
            Some(own) => own.to_string(),
            None => crate::transport::signal_id(&self.run_id, a),
        };
        let journal = self
            .journal
            .with(|j| j.path.clone().map(std::path::PathBuf::from));
        let first = self.journal.with(|j| j.events.first().cloned());
        let mut to = vec![];
        let blocks: Vec<&str> = (self.file.events.iter())
            .filter(|d| d.sends(&em.signal).is_some())
            .map(|d| d.name.as_str())
            .collect();
        let run = self.run_id.clone();
        let (id, run) = (id.as_str(), run.as_str());
        let its = Awaited { id, run, step: a };
        let mut failed = None;
        for block in blocks {
            // (In a test, the block does as the test says.)
            let fate = match buses.iter_mut().find(|b| b.name() == block) {
                None => match self.host.hands_over(block) {
                    Ok(()) => Fate::Taken,
                    Err(why) => Fate::Late(why),
                },
                Some(bus) => {
                    let mut goes_on = || self.stop_here().is_ok();
                    let fate = match &journal {
                        Some(path) => bus.see_off(path, its, until, &mut goes_on),
                        None => {
                            let lines = [first.clone().unwrap_or(Value::Null), said.clone()];
                            bus.see_said(&lines, its, until, &mut goes_on)
                        }
                    };
                    match fate {
                        Some(fate) => fate,
                        // Told to stop. A run that is paused goes on with it
                        // later; for any other it is over.
                        None => {
                            let stop = self.stop_here().err().unwrap_or(Stop::Waiting);
                            if !matches!(stop, Stop::Waiting) {
                                let why = "the run was told to stop, or its time was over";
                                if journal.is_some() {
                                    bus.let_go(its, why.into());
                                }
                                let data = json!({"signal": em.signal, "source": block,
                                                  "stopped": true, "reason": why});
                                self.emit(a, p, "signal.unsent", 0, data);
                            }
                            self.puts_back(buses);
                            return Err(stop);
                        }
                    }
                }
            };
            let refused = matches!(fate, Fate::Refused(_));
            let (why, reason) = match fate {
                Fate::Taken => {
                    to.push(block);
                    continue;
                }
                Fate::Refused(why) => {
                    let m = format!(
                        "`emit {}`: `events {block}` sent it, and it is refused: {why}",
                        em.signal
                    );
                    (why, m)
                }
                Fate::Late(why) => {
                    let m = format!("`emit {}`: `events {block}` could not hand it over within {long}, and does not send it any more: {why}", em.signal);
                    (why, m)
                }
                Fate::Unsure(why) => {
                    let m = format!("`emit {}`: `events {block}` has not handed it over within {long}, and is still sending it: {why}", em.signal);
                    (why, m)
                }
            };
            let mut kind = Failure::of_tool(&format!("{block}.{}", em.signal), &why, &[]).kind;
            // What the other side does not read will not be read next time.
            if refused && kind == FailKind::Other {
                kind = FailKind::Validation;
            }
            failed = Some(
                json!({"signal": em.signal, "source": block, "kind": kind.name(),
                                 "why": why, "reason": reason}),
            );
            break;
        }
        self.puts_back(buses);
        if let Some(mut data) = failed {
            if !to.is_empty() {
                data["to"] = json!(to);
            }
            let reason = data["reason"].as_str().unwrap_or("").to_string();
            self.emit(a, p, "signal.unsent", 0, data);
            return Err(Stop::Failed(reason));
        }
        let data = json!({"signal": em.signal, "to": to, "def": em.def});
        self.emit(a, p, "signal.sent", 0, data);
        Ok(())
    }

    fn puts_back(&self, buses: Vec<Bus>) {
        if !buses.is_empty() {
            let mut all = self.buses.lock().unwrap_or_else(|e| e.into_inner());
            all.push(buses);
        }
    }
}
