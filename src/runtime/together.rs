//! The calls of one turn that only read, made side by side.
//!
//! A model asks for three searches in one answer: none needs what another
//! gives. They are sent together, before the turn's calls are taken in the
//! order they are written, and each finds its answer there when its place
//! comes: the journal reads as it always did. What acts is not among them,
//! nor what the turn asks for after it; nor what the policy asks a person
//! about, shuts, or counts by the hour.

use super::*;
use crate::host::ToolCall;
use crate::policy_scope as ps;
use std::sync::atomic::{AtomicUsize, Ordering};

/// How many are out at once: the others follow as places come free.
const AT_ONCE: usize = 8;

/// What came of a call that went ahead of its place.
pub(super) struct Ahead {
    pub ms: i64,
    pub got: Got,
}

pub(super) enum Got {
    Said(Result<Value, String>),
    /// A workflow that ended: how is on the journal, under the call's key.
    Ended,
    /// A workflow that waits on a person, or for a moment to come.
    Waits,
    Stopped,
}

/// Whose turn it is, and what its calls are held to.
pub(super) struct Turned<'x> {
    pub a: &'x str,
    pub p: &'x str,
    pub task: &'x str,
    pub agent: &'x str,
    pub attempt: u32,
    /// The tools the task may use now.
    pub tools: &'x [String],
    /// What the program gives a tool itself.
    pub fixed: &'x std::collections::BTreeMap<String, Value>,
    pub fence: &'x crate::data_policy::Fence,
    /// How often each call was answered in this attempt, by its words.
    pub asked: &'x HashMap<String, u32>,
    /// How many failures of a workflow the agent was handed, by the key.
    pub fell: &'x HashMap<String, usize>,
    /// The calls whose answer did not fit, which are not made again.
    pub unfit: &'x HashMap<String, String>,
}

struct Pick<'a> {
    full: String,
    args: Value,
    key: String,
    /// A workflow of the program, which is played here.
    plays: Option<&'a Workflow>,
}

impl<'a> Runtime<'a, '_> {
    /// Sends those of a turn's calls, from this one on, that may go together,
    /// up to the first that acts: what is asked for after it is sent when it
    /// is done. Gives what came of each by its key (nothing where there are
    /// not two of them), and where to look again. `had`: whether the answer
    /// to this call is on record.
    pub(super) fn sent_ahead(
        &mut self,
        t: &'a Task,
        turn: &Turned,
        calls: &[ToolCall],
        from: usize,
        had: impl Fn(&Self, usize, &str, &Value) -> bool,
    ) -> (HashMap<String, Ahead>, usize) {
        if calls.len() < from + 2 || self.debug.is_some() {
            return (HashMap::new(), calls.len());
        }
        let (picks, upto) = self.picked(t, turn, calls, from, had);
        let sent = match self.no_sleep {
            _ if picks.len() < 2 => HashMap::new(),
            true => self.played_in_a_test(turn, &picks),
            false => self.sent_together(turn, &picks),
        };
        (sent, upto)
    }

    fn picked(
        &mut self,
        t: &'a Task,
        turn: &Turned,
        calls: &[ToolCall],
        from: usize,
        had: impl Fn(&Self, usize, &str, &Value) -> bool,
    ) -> (Vec<Pick<'a>>, usize) {
        let file: &'a File = self.file;
        let mut picks: Vec<Pick<'a>> = vec![];
        // The calls of the turn so far, which a limit counts first.
        let mut before: Vec<(String, Value)> = vec![];
        for (i, call) in calls.iter().enumerate().skip(from) {
            let Some(call) = self.as_sent(call, turn.fixed) else {
                continue;
            };
            let Some(full) = file.full_tool(&call.name) else {
                continue;
            };
            // The attempt ends there: nothing after it is asked for.
            if !turn.tools.contains(&call.name) {
                return (picks, calls.len());
            }
            if !self.fits(&call, &full, turn.fixed) {
                continue;
            }
            let acts = match file.contract(&full) {
                Some(c) => crate::taint::acts(c),
                None => file.short_contract(&full).is_none_or(|(acts, _)| acts),
            };
            // What is read after something was done is to see what was done.
            if acts || file.is_once(&full) {
                return (picks, i + 1);
            }
            let same = format!("{full} {}", canonical(&call.args));
            let twice = before.iter().any(|(f, x)| *f == full && *x == call.args);
            let goes = !twice
                && !turn.unfit.contains_key(&same)
                && !had(self, i, &full, &call.args)
                && self.not_to_send(&full, &call.args, Some(t)).is_none()
                && self.may_go_beside(turn, &full, &call.args, &before);
            before.push((full.clone(), call.args.clone()));
            if !goes {
                continue;
            }
            let nth = turn.asked.get(&same).copied().unwrap_or(0);
            let key = call_key(self.asks_as(turn.a), turn.a, &full, &call.args, nth);
            picks.push(Pick {
                plays: file.offered_workflow(&full),
                full,
                args: call.args,
                key,
            });
        }
        (picks, calls.len())
    }

    /// The call as it will be made: under the tool's own name, with what the
    /// program gives the tool and what may be left out. None for arguments
    /// that cannot be read.
    fn as_sent(
        &self,
        call: &ToolCall,
        fixed: &std::collections::BTreeMap<String, Value>,
    ) -> Option<ToolCall> {
        if call.garbled().is_some() {
            return None;
        }
        let mut call = call.clone();
        let own = crate::offered::unshown(&call.name)
            .filter(|n| self.file.offered_workflow(n).is_some())
            .map(String::from);
        if let Some(n) = own {
            call.name = n;
        }
        if let Some(own) = fixed.get(&call.name) {
            call = own_inputs(&call, own);
        }
        Some(self.with_none(&call).unwrap_or(call))
    }

    /// Whether its arguments are what the tool takes.
    fn fits(
        &self,
        call: &ToolCall,
        full: &str,
        fixed: &std::collections::BTreeMap<String, Value>,
    ) -> bool {
        let Some(c) = self.file.contract(full) else {
            return true;
        };
        let given = |n: &str| fixed.get(&call.name).and_then(|g| g.get(n)).is_some();
        let own =
            (c.own.iter()).any(|n| !given(n) && call.args.get(n).is_some_and(|v| !v.is_null()));
        let told = |n: &str| !c.own.iter().any(|o| o == n) && !given(n);
        !own && expr::conform_told(&call.args, c, self.file, &told).is_ok()
    }

    /// Whether nothing that is said of this call has to be looked at in its
    /// turn: a question to a person, a gate, the hour, a limit it may meet.
    fn may_go_beside(
        &mut self,
        turn: &Turned,
        full: &str,
        args: &Value,
        before: &[(String, Value)],
    ) -> bool {
        let file: &'a File = self.file;
        let agent = Some(turn.agent);
        // The engine's own answer at once, but for those that read the web.
        if full.starts_with("leash.") && !crate::web::reads_the_web(full)
            || crate::made::is(full)
            || self.tool_out(full).is_some()
        {
            return false;
        }
        if let Some(wf) = file.offered_workflow(full) {
            // One that writes the notes of the program hands them on to the
            // next, and one that is not begun says why in its place.
            if !wf.body.shared.is_empty()
                || self.may_begin(wf, full, turn.a, turn.p).is_err()
                || turn.fence.call(file, agent, full, args).is_err()
            {
                return false;
            }
        }
        if !ps::needs(file, agent, full).is_empty()
            || !crate::autonomy::rules_for_agent(file, full, agent).is_empty()
            || ps::denied(file, turn.agent, full).is_some()
            || ps::uncapped(file, full, args, agent).is_some()
            || self.reads_clock(full, agent)
        {
            return false;
        }
        for c in ps::counted_for(file, agent) {
            if !c.counts(full, args) {
                continue;
            }
            let ahead = before.iter().filter(|(t, x)| c.counts(t, x));
            let ahead: i64 = ahead.map(|(_, x)| c.adds(x)).sum();
            let so_far = self.run_used(c, full, "", args) + ahead;
            if c.window.is_some() || so_far + c.adds(args) > c.most {
                return false;
            }
        }
        let met = file.policy.iter().any(|rule| match rule {
            Policy::LimitTotal(tool, ..) => tool == full,
            Policy::LimitCalls(pattern, most, _) if tool_matches(pattern, full) => {
                let ahead = before.iter().filter(|(t, _)| tool_matches(pattern, t));
                self.journal.calls_to(pattern, "") + ahead.count() as i64 >= *most
            }
            _ => false,
        });
        !met && self.gate_for(full, agent).is_none()
    }

    /// In a test nothing is sent, and the clock stands still: the waits of the
    /// tools that take their time begin together, and the workflows are played
    /// one after the other, the same each time.
    fn played_in_a_test(&mut self, turn: &Turned, picks: &[Pick<'a>]) -> HashMap<String, Ahead> {
        let mut out = HashMap::new();
        for k in picks {
            if let Some(wf) = k.plays {
                out.insert(k.key.clone(), self.play_ahead(turn, k, wf));
                continue;
            }
            let ms = self.host.tool_takes(&k.full, &k.args);
            let at = format!("{}#answer.{}", turn.a, k.key);
            // Whether it is there is asked again in its place.
            let out = self.on_its_way(Some(turn.agent), &k.full, &k.args, &k.key);
            let _ = self.answer_after(&at, turn.p, ms, None, out);
        }
        out
    }

    fn sent_together(&mut self, turn: &Turned, picks: &[Pick<'a>]) -> HashMap<String, Ahead> {
        // This host may do one thing at a time.
        if self.host.fork().is_none() {
            return HashMap::new();
        }
        let names: Vec<&str> = picks.iter().map(|k| k.full.as_str()).collect();
        let n = key_of(&[&turn.attempt.to_string(), &picks[0].key]);
        self.emit(turn.a, turn.p, "tools.together", n, json!({"tools": names}));
        // The place each workflow is played at, in the order of the turn.
        let mut begun = vec![];
        for k in picks {
            if let Some(wf) = k.plays {
                if self.begin_ahead(turn, k, wf) {
                    begun.push(k.key.clone());
                }
            }
        }
        let next = AtomicUsize::new(0);
        let done: Mutex<HashMap<String, Ahead>> = Mutex::default();
        let carried = crate::quiet::carried();
        let places = 0..picks.len().min(AT_ONCE);
        let mut forks: Vec<_> = places.filter_map(|_| self.host.fork()).collect();
        let mut workers: Vec<Runtime> = forks.iter_mut().map(|h| self.worker(&mut **h)).collect();
        std::thread::scope(|sc| {
            for w in workers.iter_mut() {
                w.beside = true;
                w.begun_ahead = begun.clone();
                let (next, done, carried) = (&next, &done, carried.clone());
                let played = move || {
                    carried.here();
                    while let Some(k) = picks.get(next.fetch_add(1, Ordering::SeqCst)) {
                        let ahead = match k.plays {
                            Some(wf) => Some(w.play_ahead(turn, k, wf)),
                            None => w.send_ahead(turn, k),
                        };
                        if let Some(ahead) = ahead {
                            let mut done = done.lock().unwrap_or_else(|e| e.into_inner());
                            done.insert(k.key.clone(), ahead);
                        }
                    }
                };
                sc.spawn(|| crate::journal::lane(played));
            }
        });
        self.journal.or_leave();
        let clocks = workers.iter().map(|w| w.skew_ms);
        self.skew_ms = clocks.fold(self.skew_ms, u64::max);
        let words: Vec<Word> = workers.into_iter().flat_map(|w| w.words).collect();
        self.words.extend(words);
        drop(forks);
        if !begun.is_empty() {
            let under = format!("{}.tool", turn.a);
            self.notes_left([under.as_str()], |_| true);
        }
        done.into_inner().unwrap_or_else(|e| e.into_inner())
    }

    /// Writes that this workflow is begun, unless there is nothing to begin:
    /// how it ended is on record.
    fn begin_ahead(&mut self, turn: &Turned, k: &Pick<'a>, wf: &Workflow) -> bool {
        let fell = turn.fell.get(&k.key).copied().unwrap_or(0);
        let (done, open, count) = self.stands_at(turn.a, &k.key, false);
        if done.is_some() || self.fallen(turn.a, &k.key).len() > fell {
            return false;
        }
        let child = open.unwrap_or_else(|| format!("{}.tool{}", turn.a, count + 1));
        let said = json!({"workflow": wf.name, "tool": k.full, "key": k.key, "child": child,
            "args": k.args, "task": turn.task, "agent": turn.agent});
        self.emit(turn.a, turn.p, "workflow.called", turn.attempt, said);
        true
    }

    /// None for one the policy keeps from going where it would go: its place
    /// says so.
    fn send_ahead(&mut self, turn: &Turned, k: &Pick<'a>) -> Option<Ahead> {
        if self.halted().is_some() {
            return None;
        }
        // The address it was checked for is held for this thread's requests.
        let agent = Some(turn.agent);
        let _pin = turn.fence.call(self.file, agent, &k.full, &k.args).ok()?;
        let began = Instant::now();
        let said = self.tool_from(turn.a, agent, &k.full, &k.args, &k.key);
        Some(Ahead {
            ms: began.elapsed().as_millis() as i64,
            got: Got::Said(said),
        })
    }

    fn play_ahead(&mut self, turn: &Turned, k: &Pick<'a>, wf: &'a Workflow) -> Ahead {
        let began = Instant::now();
        let place = (turn.a, turn.p, turn.task, turn.agent);
        let fell = turn.fell.get(&k.key).copied().unwrap_or(0);
        let told = (turn.attempt, fell);
        let got = match self.workflow_tool(wf, &k.full, &k.args, place, &k.key, told) {
            Ok(_) | Err(Stop::Failed(_)) => Got::Ended,
            Err(Stop::Waiting) => Got::Waits,
            Err(Stop::Cancelled) => Got::Stopped,
        };
        Ahead {
            ms: began.elapsed().as_millis() as i64,
            got,
        }
    }
}
