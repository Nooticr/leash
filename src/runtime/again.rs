//! `begin again(...)`: a run that ends, and another of the same workflow
//! that goes on in its place (SPEC §6). A run is played from its journal, so
//! one that lives for a year would read a year each time something wakes it.
//! What must go on is given to the next run as its inputs; its journal
//! begins empty, and it is, for all else, a run like any other.
//!
//! Three things are handed over that inputs do not hold: the signals the run
//! has not taken (one that arrives as one run ends and the other begins is
//! lost by neither), who began it, and its day.

use super::*;

/// How far behind the hand-over the next run looks for signals: one kept by
/// another process, or another machine, is seen a moment after it was said.
const MARGIN_MS: u64 = 120_000;
/// A run shorter than this did nothing but begin again.
const QUICK_MS: u64 = 1_000;

impl<'a, 'h> Runtime<'a, 'h> {
    /// Begins the run that goes on after this one. Played again after a
    /// crash, it asks for the same run, and one that has begun is not begun
    /// a second time.
    pub(super) fn goes_on(&mut self, addr: &str, path: &str, mut next: Spawn) -> R<()> {
        let a = next.origin["step"].as_str().unwrap_or("").to_string();
        if let Some(ev) = self.journal.recorded(&a, "run.spawned", 0) {
            self.next_run = ev["data"]["child"].as_str().map(String::from);
            return Ok(());
        }
        self.stop_here()?;
        if addr != "1" {
            return Err(Stop::Failed(format!(
                "`begin again` ends a whole run, and `{}` is a step of this one: `spawn` it",
                next.workflow
            )));
        }
        let first = self
            .journal
            .with(|j| j.events.first().cloned())
            .unwrap_or(Value::Null);
        let mine = &first["data"]["origin"];
        let now = self.clock();
        let lived = now.saturating_sub(first["ts"].as_u64().unwrap_or(now));
        let quick = match lived < QUICK_MS {
            true => mine["quick"].as_u64().unwrap_or(0) + 1,
            false => 0,
        };
        let ceiling = match self.file.run_limit(RunLimit::Rounds) {
            Some(Some(n)) => n.max(1) as u64,
            Some(None) => u64::MAX,
            None => ROUNDS_SPENDING as u64,
        };
        if quick > ceiling {
            return Err(Stop::Failed(format!(
                "`begin again`: {ceiling} runs in a row began the next one within a second, waiting for nothing: that is the policy's `limit rounds` (the default is {ROUNDS_SPENDING}; `limit rounds N` raises it, `limit rounds unlimited` lifts it)"
            )));
        }
        let nth = mine["again"].as_u64().unwrap_or(1) + 1;
        let whole = mine["first"].as_str().unwrap_or(&self.run_id).to_string();
        let (since, taken) = self
            .left_over(&next.workflow, now)
            .map_err(|m| Stop::Failed(format!("`begin again`: {m}")))?;
        next.id = format!("{whole}-r{nth}");
        next.origin = self.in_its_day(json!({
            "run": self.run_id, "step": a, "again": nth, "first": whole,
            "since": since, "taken": taken, "quick": quick,
        }));
        // What led to it led to the next: not all that it heard since.
        if crate::attributes::hands_on(self.file) {
            next.origin["trail"] = self.trail_among(&[&self.globals]);
        }
        if mine["line"].is_object() {
            next.origin["line"] = mine["line"].clone();
        }
        if let Some(who) = &self.who {
            next.origin["who"] = json!(who);
        } else if first["data"]["who"].is_string() {
            next.origin["who"] = first["data"]["who"].clone();
        }
        // What it showed is shown until the next one says otherwise; and it is
        // the next one that is now of what this one was.
        if let Some(v) = self.shown() {
            next.origin["shown"] = v;
        }
        let wf = self.file.workflow(&next.workflow);
        if let (Some(wf), Some(dir)) = (wf, self.journal.with(|j| j.folder())) {
            let place = crate::others::place(self.file, wf, &next.inputs, &dir)
                .map_err(|m| Stop::Failed(format!("`begin again`: {m}")))?;
            if let Some(place) = place {
                self.engines(place.hand_over(&self.own_id(), &next.id, now))
                    .map_err(|m| Stop::Failed(format!("`begin again`: {m}")))?;
            }
        }
        let begun = match &self.spawner {
            Some(begin) => begin(&next),
            None => Err("nothing here can begin a run".to_string()),
        };
        (self.engines(begun)).map_err(|m| Stop::Failed(format!("`begin again`: {m}")))?;
        self.emit(
            &a,
            path,
            "run.spawned",
            0,
            json!({"workflow": next.workflow, "inputs": next.inputs, "child": next.id, "again": nth}),
        );
        self.next_run = Some(next.id);
        Ok(())
    }

    /// From when the next run reads the signals it waits for, and those since
    /// then that are this run's, or were another's before it.
    fn left_over(
        &self,
        workflow: &str,
        now: u64,
    ) -> Result<(u64, serde_json::Map<String, Value>), String> {
        let (began, had, at) = self.journal.with(|j| {
            (
                crate::inbox::began(&j.events),
                crate::inbox::taken(&j.events),
                crate::inbox::taken_at(&j.events),
            )
        });
        let mut since = now.saturating_sub(MARGIN_MS).max(began);
        if let Some(inbox) = &self.inbox {
            let mut names = HashSet::new();
            waited(self.file, workflow, &mut HashSet::new(), &mut names);
            for name in names {
                // The earliest comes first.
                let left = self.engines(inbox.list(&name, began, now, &had))?;
                if let Some(s) = left.iter().find(|s| !s.gone(now)) {
                    since = since.min(s.at);
                }
            }
        }
        let taken = at
            .into_iter()
            .filter(|(id, at)| *at >= since && had.contains(id))
            .map(|(id, at)| (id, json!(at)))
            .collect();
        Ok((since, taken))
    }
}

/// The signals a run of this workflow may wait for, in it and in all it plays.
fn waited(file: &File, name: &str, met: &mut HashSet<String>, out: &mut HashSet<String>) {
    fn steps(file: &File, list: &[Step], met: &mut HashSet<String>, out: &mut HashSet<String>) {
        for s in list {
            match s {
                Step::WaitSignal(w) => {
                    out.extend(w.each().map(|(s, _)| s.to_string()));
                }
                Step::Follow(f) => out.extend(f.wake.as_ref().map(|w| w.signal.clone())),
                Step::For(f) => out.extend(f.more.as_ref().map(|m| m.signal.clone())),
                Step::Workflow(w) => steps(file, &w.body.steps, met, out),
                Step::Run(r) if !r.background => waited(file, &r.target, met, out),
                Step::Task(t) => {
                    for tool in &t.tools {
                        waited(file, tool, met, out);
                    }
                }
                _ => {}
            }
            for b in s.blocks() {
                steps(file, b, met, out);
            }
        }
    }
    if let (Some(w), true) = (file.workflow(name), met.insert(name.to_string())) {
        steps(file, &w.body.steps, met, out);
    }
}
