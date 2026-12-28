//! What a run knows of other runs, and says to them (`others.rs`): `show`,
//! `account.status(user)`, `cancel account(user)`, `tell account(user)
//! "..."`; and the run of a workflow that is `one per` something, which is
//! begun once while it lives.

use super::*;
use crate::ast::{Keep, KeepOp, Workflow};
use crate::others::{self, Place, Reach};

/// The run of a subject: the one that lives, or the place taken for a new one.
pub(super) enum Of {
    Lives(String),
    Free(Option<Place>),
    /// Free, where runs are kept in memory only: the id it goes by.
    New(String),
}

/// A run a test says there is: of which workflow, by which id or subject,
/// and how it stands.
#[derive(Debug, Clone)]
pub struct Given {
    pub workflow: String,
    pub which: Value,
    pub stands: Value,
    /// When it comes to that, in ms since the epoch: it runs until then.
    pub from: u64,
    /// The same, counted from when it takes the place of the one before.
    pub after: Option<u64>,
    /// Whether a `spawn` has been given it already.
    pub begun: bool,
    /// Whether an agent is at work in it, who hears a word.
    pub at_work: bool,
    /// The id a step began it under, which is not always the one the test
    /// gives it.
    pub asked_as: String,
}

/// How long a run told to stop is waited for by the one that takes its place,
/// in ms: its `on cancel` may call tools.
const TO_END: u64 = 60_000;

impl Given {
    /// How it stands at this moment.
    fn at(&self, now: u64) -> Value {
        if now >= self.from {
            return self.stands.clone();
        }
        let mut s = others::none();
        (s["state"], s["alive"]) = (json!("running"), json!(true));
        for k in ["run", "shown", "began"] {
            s[k] = self.stands[k].clone();
        }
        s
    }
}

/// What a test says of runs, and those a run kept in memory has begun.
#[derive(Debug, Default)]
pub struct Beside {
    pub runs: Vec<Given>,
}

pub type Runs = Arc<Mutex<Beside>>;

/// A run of a test that waits as the next begins is one of those the next
/// can ask after, speak to and stop.
pub fn goes_by(
    runs: &Runs,
    file: &crate::ast::File,
    wf: &Workflow,
    inputs: &Value,
    j: &crate::journal::Journal,
) {
    let Some(id) = j.events.first().and_then(|e| e["data"]["id"].as_str()) else {
        return;
    };
    let mut all = runs.lock().unwrap_or_else(|e| e.into_inner());
    if all.runs.iter().any(|g| g.stands["run"] == id) {
        return;
    }
    let Some(stands) = others::stand_in_memory(j, id) else {
        return;
    };
    let of = others::subject(file, wf, inputs).ok().flatten();
    all.runs.push(Given {
        workflow: wf.name.clone(),
        which: of.unwrap_or_else(|| json!(id)),
        stands,
        from: 0,
        after: None,
        begun: true,
        at_work: !crate::tell::at_work(&j.events).is_empty(),
        asked_as: id.to_string(),
    });
}

/// One that goes on in the place of another (`begin again`) is, from when it
/// is played, the one that is of what that one was.
pub fn takes_over(runs: &Runs, next: &Spawn) {
    if !next.origin["again"].is_u64() {
        return;
    }
    let mut all = runs.lock().unwrap_or_else(|e| e.into_inner());
    let before =
        |g: &&mut Given| g.workflow == next.workflow && g.stands["run"] == next.origin["run"];
    if let Some(g) = all.runs.iter_mut().rev().find(before) {
        g.stands["run"] = json!(next.id);
        g.asked_as = next.id.clone();
        g.from = 0;
    }
}

impl<'a, 'h> Runtime<'a, 'h> {
    /// The runs of other workflows a test speaks of.
    pub fn given_runs(&mut self, runs: Runs) {
        self.others = runs;
    }

    /// How this run reaches another: to stop it, or to say something to its
    /// agents.
    pub fn reacher(&mut self, f: others::Reacher<'a>) {
        self.reacher = Some(f);
    }

    /// The folder this run's journal is in, and those of the others.
    pub(super) fn folder(&self) -> Option<std::path::PathBuf> {
        self.journal.with(|j| j.folder())
    }

    /// Tells the runs beside this one, kept in memory as it is, how it stands
    /// now that it has been played as far as it goes.
    pub fn stands_now(&self) {
        // One that had ended already was not played again, and has its id from
        // its first line.
        let first = |j: &crate::Journal| j.events.first()?["data"]["id"].as_str().map(String::from);
        let id = Some(self.own_id()).filter(|id| !id.is_empty());
        let Some(id) = id.or_else(|| self.journal.with(|j| first(j))) else {
            return;
        };
        let mut all = self.others.lock().unwrap_or_else(|e| e.into_inner());
        let own = |g: &&mut Given| g.begun && g.stands["run"] == id.as_str();
        let Some(one) = all.runs.iter_mut().rev().find(own) else {
            return;
        };
        let (stands, at_work) = self.journal.with(|j| {
            (
                others::stand_in_memory(j, &id),
                !crate::tell::at_work(&j.events).is_empty(),
            )
        });
        if let Some(s) = stands {
            (one.stands, one.from, one.at_work) = (s, 0, at_work);
        }
    }

    fn given(&self, workflow: &str, which: &Value) -> Option<Value> {
        let all = self.others.lock().unwrap_or_else(|e| e.into_inner());
        let meant =
            |g: &&Given| g.workflow == workflow && (g.which == *which || g.stands["run"] == *which);
        // Of several that are of the same, the last that has begun.
        let one = (all.runs.iter().filter(meant))
            .rev()
            .find(|g| g.begun)
            .or_else(|| all.runs.iter().find(meant));
        one.map(|g| g.at(self.clock()))
    }

    /// The run a step has begun under this id already, in a process that ended
    /// before it said so on record: it is the same run, as it is on disk.
    fn begun_as(&self, wf: &Workflow, id: &str) -> Option<String> {
        let all = self.others.lock().unwrap_or_else(|e| e.into_inner());
        let mut all = all.runs.iter();
        let one = all.find(|g| g.workflow == wf.name && g.asked_as == id)?;
        one.stands["run"].as_str().map(String::from)
    }

    /// A run kept in memory only begins another: which one that is for a
    /// test, the next it speaks of, or one of its own.
    fn in_memory(&self, wf: &Workflow, of: Option<Value>, id: &str) -> String {
        let mut all = self.others.lock().unwrap_or_else(|e| e.into_inner());
        let now = self.clock();
        let next = all
            .runs
            .iter_mut()
            .find(|g| {
                g.workflow == wf.name && !g.begun && of.as_ref().is_none_or(|o| g.which == *o)
            })
            .and_then(|g| {
                g.begun = true;
                g.asked_as = id.to_string();
                // What comes of one that takes another's place is counted
                // from when it does.
                if let Some(ms) = g.after {
                    g.from = now + ms;
                }
                g.stands["run"].as_str().map(String::from)
            });
        if let Some(run) = next {
            return run;
        }
        let mut stands = others::none();
        (stands["state"], stands["alive"], stands["run"]) =
            (json!("running"), json!(true), json!(id));
        all.runs.push(Given {
            workflow: wf.name.clone(),
            which: of.unwrap_or_else(|| json!(id)),
            stands,
            from: 0,
            after: None,
            begun: true,
            at_work: true,
            asked_as: id.to_string(),
        });
        id.to_string()
    }

    /// Whether a run of `wf` with these inputs may begin as `id`, or one
    /// lives already for what it is `one per` of.
    pub(super) fn one_of(&self, wf: &Workflow, inputs: &Value, id: &str) -> Result<Of, String> {
        if let (None, false) = (self.folder(), id.is_empty()) {
            if let Some(run) = self.begun_as(wf, id) {
                return Ok(Of::New(run));
            }
        }
        let Some(of) = others::subject(self.file, wf, inputs)? else {
            return Ok(match self.folder() {
                Some(_) => Of::Free(None),
                None => Of::New(self.in_memory(wf, None, id)),
            });
        };
        if let Some(s) = self.given(&wf.name, &of) {
            if let (true, Some(run)) = (s["alive"] == true, s["run"].as_str()) {
                return Ok(Of::Lives(run.to_string()));
            }
        }
        let Some(dir) = self.folder() else {
            return Ok(Of::New(self.in_memory(wf, Some(of), id)));
        };
        let place = others::place_of(wf, &of, &dir);
        match place.claim(id, self.clock())? {
            Some(run) => Ok(Of::Lives(run)),
            None => Ok(Of::Free(Some(place))),
        }
    }

    /// The same, for a run that is about to begin: one that was told to stop,
    /// and is still ending, makes room for it.
    pub(super) fn one_of_next(
        &self,
        wf: &Workflow,
        inputs: &Value,
        id: &str,
    ) -> Result<Of, String> {
        let mut waited = 0;
        loop {
            let of = self.one_of(wf, inputs, id)?;
            let ending = match &of {
                Of::Lives(run) if *run != self.own_id() => self.folder().is_some_and(|dir| {
                    crate::cancelling(&dir.join(format!("{run}.jsonl")).to_string_lossy())
                }),
                _ => false,
            };
            if !ending || self.halted().is_some() {
                return Ok(of);
            }
            if waited >= TO_END {
                let Of::Lives(run) = of else { return Ok(of) };
                return Err(format!(
                    "run `{run}` was told to stop, and is still ending after {}s",
                    TO_END / 1000
                ));
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
            waited += 50;
        }
    }

    /// The run of that id, where the workflow is `one per` of something and is
    /// named by a run of it all the same (what a `spawn` gave).
    fn by_id<'w>(&self, wf: &Workflow, which: &'w Value) -> Option<&'w str> {
        let id = which.as_str().filter(|id| others::an_id(id))?;
        let is = self.folder().is_some_and(|dir| {
            others::accepted(&dir, id) && others::stand(&dir, id, &wf.name).is_ok()
        });
        is.then_some(id)
    }

    /// The id of the run a step speaks of: what it is given, or the run that
    /// is of it.
    fn run_meant(&self, workflow: &str, which: &Value) -> R<Option<String>> {
        let said = |m: String| Stop::Failed(m);
        let wf = self
            .file
            .workflow(workflow)
            .expect("checked at compile time");
        if let Some(s) = self.given(workflow, which) {
            return Ok(s["run"].as_str().map(String::from));
        }
        if let Some(id) = self.by_id(wf, which) {
            return Ok(Some(id.to_string()));
        }
        if wf.body.one_per.is_none() {
            let id = which
                .as_str()
                .ok_or_else(|| said(format!("the id of a run is a text, and this is {which}")))?;
            return Ok(Some(id.to_string()));
        }
        Ok(self
            .folder()
            .and_then(|dir| others::place_of(wf, which, &dir).run()))
    }

    /// The runs of a workflow that have not ended, this one left out: those
    /// begun first come first.
    fn living(&self, workflow: &str) -> Vec<String> {
        let now = self.clock();
        let mut out: Vec<String> = {
            let all = self.others.lock().unwrap_or_else(|e| e.into_inner());
            let alive = all
                .runs
                .iter()
                .filter(|g| g.workflow == workflow && g.at(now)["alive"] == true);
            alive
                .filter_map(|g| g.stands["run"].as_str().map(String::from))
                .collect()
        };
        if let Some(dir) = self.folder() {
            for path in crate::runs::under_way(&dir, workflow) {
                if let Some(id) = path.file_stem().and_then(|s| s.to_str()) {
                    out.push(id.to_string());
                }
            }
        }
        let own = self.own_id();
        let mut seen = std::collections::HashSet::new();
        out.retain(|id| *id != own && seen.insert(id.clone()));
        out
    }

    /// The runs of `workflow` that this step had stopped when the process
    /// died, before it had that on record.
    fn stopped_from(&self, workflow: &str, step: &str) -> Vec<String> {
        if self.journal.with(|j| j.loaded == 0) {
            return vec![];
        }
        let all = self.others.lock().unwrap_or_else(|e| e.into_inner());
        let given = (all.runs.iter())
            .filter(|g| g.workflow == workflow && g.stands["stopped_from"] == step)
            .filter_map(|g| g.stands["run"].as_str().map(String::from));
        let mut out: Vec<String> = given.collect();
        drop(all);
        if let Some(dir) = self.folder() {
            for path in crate::runs::stopped_by(&dir, workflow, step) {
                out.extend(path.file_stem().and_then(|s| s.to_str()).map(String::from));
            }
        }
        out
    }

    /// Whether this step has stopped that run already (the same, of one).
    fn stopped_it(&self, run: &str, step: &str) -> bool {
        if self.journal.with(|j| j.loaded == 0) {
            return false;
        }
        let all = self.others.lock().unwrap_or_else(|e| e.into_inner());
        let given =
            (all.runs.iter()).any(|g| g.stands["run"] == run && g.stands["stopped_from"] == step);
        drop(all);
        given || (self.folder()).is_some_and(|dir| others::stopped_by(&dir, run, step))
    }

    /// What a program calls this run of `workflow`: what it is `one per` of,
    /// or its id.
    fn of_what(&self, workflow: &str, run: &str) -> Value {
        let given = {
            let all = self.others.lock().unwrap_or_else(|e| e.into_inner());
            let one = (all.runs.iter())
                .find(|g| g.workflow == workflow && g.stands["run"].as_str() == Some(run));
            one.map(|g| g.which.clone())
        };
        let read = || {
            let wf = self.file.workflow(workflow)?;
            let path = self.folder()?.join(format!("{run}.jsonl"));
            let j = crate::journal::Journal::existing(&path.to_string_lossy()).ok()?;
            others::subject(self.file, wf, &j.events.first()?["data"]["inputs"]).ok()?
        };
        given.or_else(read).unwrap_or_else(|| json!(run))
    }

    fn stands(&self, workflow: &str, which: &Value) -> R<Value> {
        if let Some(s) = self.given(workflow, which) {
            return Ok(s);
        }
        let wf = self.file.workflow(workflow);
        let by_id = wf.is_some_and(|w| self.by_id(w, which).is_some());
        let of = wf.filter(|w| w.body.one_per.is_some() && !by_id);
        if let (Some(wf), Some(dir)) = (of, self.folder()) {
            let now = self.clock();
            let place = others::place_of(wf, which, &dir);
            return place.stand(workflow, now).map_err(Stop::Failed);
        }
        let (Some(id), Some(dir)) = (self.run_meant(workflow, which)?, self.folder()) else {
            return Ok(others::none());
        };
        others::stand(&dir, &id, workflow).map_err(Stop::Failed)
    }

    /// Plays a step that speaks of runs; `true`: read back from the journal.
    pub(super) fn of_runs(&mut self, k: &'a Keep, a: &str, p: &str) -> R<()> {
        let event = k.event();
        let heard = |ev: &Value| ev["data"]["heard"].clone();
        if let Some(ev) = self.journal.recorded(a, event, 0) {
            match &k.op {
                KeepOp::Stand { bind, .. } => self.bind(bind, ev["data"]["status"].clone()),
                KeepOp::Stop { bind: Some(b), .. } | KeepOp::Tell { bind: Some(b), .. } => {
                    self.bind(b, heard(&ev))
                }
                KeepOp::StopEvery { bind: Some(b), .. } => {
                    let runs = ev["data"]["runs"].as_array().map_or(0, Vec::len);
                    self.bind(b, json!(runs))
                }
                _ => {}
            }
            return Ok(());
        }
        self.stop_here()?;
        let label = k.label();
        let fail = |m: String| Stop::Failed(format!("`{label}`: {m}"));
        match &k.op {
            KeepOp::Show { value } => {
                let mut v = self.ev(value)?;
                let ty = self
                    .file
                    .workflow(&self.kept_wf)
                    .and_then(|w| w.body.shows.as_ref())
                    .map(|(t, _)| t);
                if let Some(ty) = ty {
                    expr::fit(&mut v, ty, self.file).map_err(fail)?;
                }
                self.emit(a, p, event, 0, json!({"value": v, "def": k.def}));
            }
            KeepOp::Stand {
                workflow,
                which,
                bind,
            } => {
                let which = self.ev(which)?;
                let status = self.stands(workflow, &which).map_err(|s| match s {
                    Stop::Failed(m) => fail(m),
                    s => s,
                })?;
                self.emit(
                    a,
                    p,
                    event,
                    0,
                    json!({"workflow": workflow, "which": which, "status": status, "def": k.def}),
                );
                self.bind(bind, status);
            }
            KeepOp::StopEvery {
                workflow,
                reason,
                bind,
            } => {
                let why = match reason {
                    Some(e) => self.ev(e)?.as_str().unwrap_or("").to_string(),
                    None => String::new(),
                };
                let Some(reach) = self.reacher.clone() else {
                    return Err(fail("nothing here can reach another run".into()));
                };
                // Each is on record as it is told: a run killed in between
                // goes on with those that are left.
                let mut told: Vec<String> = vec![];
                let mut n = 1;
                while let Some(ev) = self.journal.recorded(a, "run.stopped", n) {
                    told.extend(ev["data"]["run"].as_str().map(String::from));
                    n += 1;
                }
                let from = format!("{} {a}", self.own_id());
                let before = self.stopped_from(workflow, &from);
                for run in before.iter().cloned().chain(self.living(workflow)) {
                    if told.contains(&run) {
                        continue;
                    }
                    let ask = Reach {
                        workflow: workflow.clone(),
                        run: run.clone(),
                        tell: None,
                        reason: why.clone(),
                        role: self.role.clone(),
                        from: self.own_id(),
                        at: a.to_string(),
                    };
                    // One that ended a moment ago was not stopped.
                    if !before.contains(&run) && !reach(&ask).map_err(fail)? {
                        continue;
                    }
                    let which = self.of_what(workflow, &run);
                    let data = json!({"workflow": workflow, "which": which, "run": run, "heard": true,
                        "reason": why, "def": k.def});
                    self.emit(a, p, "run.stopped", n, data);
                    n += 1;
                    told.push(run);
                }
                let many = told.len();
                let data = json!({"workflow": workflow, "runs": told, "reason": why, "def": k.def});
                self.emit(a, p, event, 0, data);
                if let Some(b) = bind {
                    self.bind(b, json!(many));
                }
            }
            KeepOp::Stop {
                workflow, which, ..
            }
            | KeepOp::Tell {
                workflow, which, ..
            } => {
                let which = self.ev(which)?;
                let (tell, reason, bind) = match &k.op {
                    KeepOp::Tell { text, bind, .. } => {
                        let t = self.ev(text)?.as_str().unwrap_or("").to_string();
                        (Some(t), String::new(), bind)
                    }
                    KeepOp::Stop { reason, bind, .. } => {
                        let why = match reason {
                            Some(e) => self.ev(e)?.as_str().unwrap_or("").to_string(),
                            None => String::new(),
                        };
                        (None, why, bind)
                    }
                    _ => unreachable!(),
                };
                let status = self.stands(workflow, &which)?;
                let run = status["run"].as_str().unwrap_or("").to_string();
                let mut heard = false;
                if status["alive"] == true {
                    if run == self.own_id() {
                        return Err(fail("a run does not speak to itself".into()));
                    }
                    let ask = Reach {
                        workflow: workflow.clone(),
                        run: run.clone(),
                        tell: tell.clone(),
                        reason: reason.clone(),
                        role: self.role.clone(),
                        from: self.own_id(),
                        at: a.to_string(),
                    };
                    heard = match &self.reacher {
                        Some(f) => f(&ask).map_err(fail)?,
                        None => return Err(fail("nothing here can reach another run".into())),
                    };
                } else if tell.is_none() {
                    heard = self.stopped_it(&run, &format!("{} {a}", self.own_id()));
                }
                let mut data = json!({"workflow": workflow, "which": which, "run": run, "heard": heard,
                    "def": k.def});
                match &tell {
                    Some(t) => data["text"] = json!(t),
                    None => data["reason"] = json!(reason),
                }
                self.emit(a, p, event, 0, data);
                match bind {
                    Some(b) => self.bind(b, json!(heard)),
                    // A word nobody was there to hear is not said in silence.
                    None if tell.is_some() && !heard => {
                        return Err(fail(format!(
                            "{}: `-> heard` takes whether it was, and the run goes on",
                            match status["alive"] == true {
                                true => "no agent is at work in that run",
                                false => "that run is not going on",
                            }
                        )))
                    }
                    None => {}
                }
            }
            _ => unreachable!("a step of the board"),
        }
        Ok(())
    }

    /// The id others know this run by: the name of its journal.
    pub(super) fn own_id(&self) -> String {
        self.journal
            .with(|j| j.named())
            .unwrap_or_else(|| self.run_id.clone())
    }

    /// When this run took the place of what it is of.
    pub(super) fn place_since(&self, wf: &Workflow, inputs: &Value) -> Option<u64> {
        wf.body.one_per.as_ref()?;
        let dir = self.folder()?;
        let place = others::place(self.file, wf, inputs, &dir).ok()??;
        place.since(&self.own_id())
    }

    /// The run is about to end, and is of something: a signal that came for
    /// that while it lived began no other run, and one it did not take begins
    /// one now, in its place. Whoever brings a signal waits until the end is
    /// on record: it finds this run at work, and the signal is seen here; or
    /// it finds the next, which hears it.
    pub(super) fn follow_on(&mut self, wf: &Workflow) -> Option<others::Turn> {
        if self.next_run.is_some() || !wf.body.listens.iter().any(|l| !l.gathers()) {
            return None;
        }
        let first = self.journal.with(|j| j.events.first().cloned())?;
        let dir = self.folder()?;
        let place = others::place(self.file, wf, &first["data"]["inputs"], &dir).ok()??;
        let turn = match place.turn() {
            Ok(t) => t,
            Err(m) => {
                eprintln!("leash: run {}: {m}", self.own_id());
                return None;
            }
        };
        // The next one has the place; unless this one ended here before, gave
        // it the place, and died before it was begun.
        if (place.run()).is_some_and(|r| r != self.own_id() && others::accepted(&dir, &r)) {
            return Some(turn);
        }
        if let Err(m) = self.begin_left(wf, &place, &first["data"]["inputs"]) {
            eprintln!(
                "leash: run {}: a signal that came for the next one began no run: {m}",
                self.own_id()
            );
        }
        Some(turn)
    }

    fn begin_left(&mut self, wf: &Workflow, place: &Place, inputs: &Value) -> Result<(), String> {
        let (Some(inbox), Some(of)) = (self.inbox.clone(), others::subject(self.file, wf, inputs)?)
        else {
            return Ok(());
        };
        let now = self.clock();
        let (began, had, at) = self.journal.with(|j| {
            (
                crate::inbox::began(&j.events),
                crate::inbox::taken(&j.events),
                crate::inbox::taken_at(&j.events),
            )
        });
        let mut left = vec![];
        for l in wf.body.listens.iter().filter(|l| !l.gathers()) {
            for s in inbox.list(&l.signal, began, now, &had)? {
                if s.gone(now) {
                    continue;
                }
                let with = json!({wf.params[0].name.clone(): s.value});
                if others::subject(self.file, wf, &with).ok().flatten() != Some(of.clone()) {
                    continue;
                }
                if let Some((bound, cond, src)) = &l.skip {
                    if crate::events::skips(self.file, bound, cond, src, &s)? {
                        continue;
                    }
                }
                left.push((s.moment(), s.brief(), with, l));
            }
        }
        left.sort_by(|a, b| a.0.cmp(&b.0));
        let Some(((since, _, id), brief, with, l)) = left.into_iter().next() else {
            return Ok(());
        };
        let taken: serde_json::Map<String, Value> = at
            .into_iter()
            .filter(|(id, at)| *at >= since && had.contains(id))
            .map(|(id, at)| (id, json!(at)))
            .collect();
        let next = Spawn {
            id: crate::run_of_signal(&l.signal, &id, &wf.name),
            workflow: wf.name.clone(),
            inputs: with,
            context: json!({}),
            role: l.role.clone(),
            origin: json!({"signal": l.signal, "from": "outside", "by": brief["by"], "after": self.own_id(),
                "since": since, "taken": taken,
                "signals": [brief]}),
        };
        place.hand_over(&self.own_id(), &next.id, now)?;
        match (&self.spawner, self.folder()) {
            (Some(begin), _) => begin(&next)?,
            // Stopped from the command line, where no other run is played: it
            // waits to be begun, as one a server had accepted when it stopped.
            (None, Some(dir)) => others::accept(&dir, &next, now)?,
            (None, None) => return Err("nothing here can begin it".into()),
        }
        self.followed_by = Some(next.id);
        Ok(())
    }

    /// The last thing the run showed, for the one that goes on in its place.
    pub(super) fn shown(&self) -> Option<Value> {
        self.journal.with(|j| crate::others::shown(&j.events))
    }
}
