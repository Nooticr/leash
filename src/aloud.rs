//! `streams: [answer]` in an `expose` or a `route`: the caller is sent what those tasks
//! write while they write it, before the answer is whole and before its
//! checks have read it.
//!
//! The pieces are kept beside the run's journal (`<journal>.stream`), written
//! by the server that plays it and read by whichever server its caller asks.
//! `Feed` puts them where they belong among the run's own events: after the
//! attempt that wrote them began, and before it is said to be over.

use crate::ast::{Expose, File, Step, Task, Workflow};
use crate::host::{Piece, Sink};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{Read, Seek};

/// What the events of a run are named: a value told under a name (`say plan:
/// value`) is an event of that name, and takes none of these.
pub const EVENTS: [&str; 16] = [
    "started",
    "said",
    "step",
    "ask",
    "answered",
    "waiting",
    "shown",
    "token",
    "partial",
    "taken_back",
    "done",
    "failed",
    "cancelled",
    "message",
    "error",
    "open",
];

/// The name of an event as it is sent.
pub fn event_name(ev: &Value) -> &str {
    match (ev["type"].as_str(), ev["name"].as_str()) {
        (Some("said"), Some(name)) => name,
        (kind, _) => kind.unwrap_or("event"),
    }
}

/// How often a feed looks for more while words are written, and otherwise.
pub const QUICK: std::time::Duration = std::time::Duration::from_millis(40);
pub const SLOW: std::time::Duration = std::time::Duration::from_millis(200);

/// The tasks of these steps and of the blocks they hold, and the workflows
/// they run.
fn within<'a>(steps: &'a [Step], tasks: &mut Vec<&'a Task>, runs: &mut Vec<&'a str>) {
    for s in steps {
        match s {
            Step::Task(t) => tasks.push(t),
            Step::Workflow(w) => within(&w.body.steps, tasks, runs),
            Step::Run(r) if !r.background && !r.again => runs.push(&r.target),
            _ => {}
        }
        if !matches!(s, Step::Workflow(_)) {
            for b in s.blocks() {
                within(b, tasks, runs);
            }
        }
    }
}

/// The task a name of `streams` speaks of: one of the workflow's own, or
/// `helper.answer`, one of a workflow it runs.
fn named<'a>(file: &'a File, wf: &'a Workflow, name: &str) -> Result<&'a Task, String> {
    let (mut tasks, mut runs) = (vec![], vec![]);
    within(&wf.body.steps, &mut tasks, &mut runs);
    if let Some(t) = tasks.iter().find(|t| t.name == name) {
        return Ok(t);
    }
    let mut known: Vec<String> = tasks.iter().map(|t| t.name.clone()).collect();
    let mut at = 0;
    while at < runs.len() {
        let target = runs[at];
        at += 1;
        if let Some(w) = file.workflows.iter().find(|w| w.name == target) {
            let (mut its, mut more) = (vec![], vec![]);
            within(&w.body.steps, &mut its, &mut more);
            for t in its {
                let full = format!("{}.{}", w.name, t.name);
                if full == name {
                    return Ok(t);
                }
                known.push(full);
            }
            more.retain(|r| !runs.contains(r));
            runs.extend(more);
        }
    }
    let near = crate::check::near(name, known.iter().map(String::as_str));
    Err(match known.is_empty() {
        true => format!("`streams` names tasks, and `{}` has none", wf.name),
        false => format!(
            "`streams` names tasks of `{}` or of a workflow it runs, and `{name}` is not one{near}: `{}`",
            wf.name,
            known.join("`, `")
        ),
    })
}

/// What is wrong with a route that streams, besides the names it says.
pub fn wrong_route(file: &File, wf: &Workflow, r: &crate::ast::Route) -> Vec<String> {
    use crate::ast::{Reply, Type};
    let names = &r.door.streams;
    if names.is_empty() {
        return vec![];
    }
    if r.reply == Reply::Html {
        return vec!["a page is sent whole (`reply: html`): stream to the script in it, from a route with `reply: text`, or with `reply: json`, whose events it reads".into()];
    }
    let of_text = |name: &&String| {
        named(file, wf, name).is_ok_and(|t| !matches!(t.out_type.solid(), Type::Text))
    };
    let other = names
        .iter()
        .find(of_text)
        .filter(|_| r.reply == Reply::Text);
    other
        .map(|name| format!("`{name}` gives no Text, and `reply: text` sends the words as they are written: with `reply: json` the caller is sent events, with what there is of the value"))
        .into_iter()
        .collect()
}

/// What is wrong with the names an `expose` says.
pub fn wrong(file: &File, wf: &Workflow, e: &Expose) -> Vec<String> {
    let mut out = vec![];
    for (i, name) in e.streams.iter().enumerate() {
        if e.streams[..i].contains(name) {
            out.push(format!("`streams` names `{name}` twice"));
            continue;
        }
        let t = match named(file, wf, name) {
            Ok(t) => t,
            Err(why) => {
                out.push(why);
                continue;
            }
        };
        if crate::reuse::holds_file(file, &t.out_type, &mut vec![]) {
            out.push(format!(
                "`streams` names `{name}`, whose result holds a file: a caller is given a file once the run is over"
            ));
            continue;
        }
        let of = t.by.as_ref().or(wf.body.agents.first());
        let agent = of.and_then(|r| file.agents.iter().find(|a| a.name == r.name));
        if let Some(a) = agent {
            if a.unrecorded {
                out.push(format!(
                    "`streams` names `{name}`, and what `{}` writes is kept nowhere (`record: result`): its caller cannot be sent it",
                    a.name
                ));
            } else if a.does.is_some() || matches!(a.provider.as_str(), "remote" | "http") {
                out.push(format!(
                    "`streams` names `{name}`, and `{}` gives its answer whole: there is nothing of it to send before",
                    a.name
                ));
            }
        }
    }
    out
}

/// Whether the caller of `e` is sent what is written at this place of a run:
/// `main/round[2]/helper[0]/answer`, a task's name last.
fn heard(file: &File, wf: &Workflow, e: &Expose, path: &str, task: &str) -> bool {
    let mut parts = path.split('/').map(|p| p.split('[').next().unwrap_or(p));
    if parts.next() != Some(wf.name.as_str()) {
        return false;
    }
    let is_one = |p: &&str| file.workflows.iter().any(|w| w.name == *p);
    let mut inside: Vec<&str> = parts.collect();
    inside.pop();
    match inside.into_iter().rfind(is_one) {
        None => e.streams.iter().any(|s| s == task),
        Some(w) => e
            .streams
            .iter()
            .any(|s| s.split_once('.') == Some((w, task))),
    }
}

/// Whether anybody outside is sent what a task of this program writes.
pub fn any(file: &File) -> bool {
    doors(file).next().is_some()
}

fn doors(file: &File) -> impl Iterator<Item = (&Workflow, &Expose)> {
    file.workflows
        .iter()
        .flat_map(|w| {
            let routes = w.body.routes.iter().map(|r| &r.door);
            w.body.exposes.iter().chain(routes).map(move |e| (w, e))
        })
        .filter(|(_, e)| !e.streams.is_empty())
}

/// What the server keeps of the pieces of a run it plays: all of them for the
/// owner's feed (`--stream yes`), or only those a caller is sent.
/// Where a trace tells of them (`--trace-events pieces`), all there are.
pub fn kept(journal: &str, file: &File, all: bool) -> Sink {
    let file = file.clone();
    let traced = crate::trace_out::pieces();
    writer(journal, move |p| {
        let sent = doors(&file).any(|(w, e)| heard(&file, w, e, &p.path, &p.task));
        match p.kind {
            _ if traced => true,
            // A result that is no text, as its JSON comes: for a caller only.
            "part" => sent,
            "text" => all || sent,
            _ => all,
        }
    })
}

/// The shortest beginning of a key that is held back until it is known
/// whether the rest of it follows.
const TELLING: usize = 4;

/// Writes the pieces it is asked to keep beside a journal, one JSON line
/// each, and no key in them, be it cut over several pieces.
pub fn writer(journal: &str, keep: impl Fn(&Piece) -> bool + Send + Sync + 'static) -> Sink {
    let mut to = crate::private::append(format!("{journal}.stream")).ok();
    lines_of(keep, move |line| {
        use std::io::Write;
        if let Some(f) = &mut to {
            let _ = writeln!(f, "{line}");
        }
    })
}

/// The same lines, handed to `to` one at a time.
pub fn lines_of(
    keep: impl Fn(&Piece) -> bool + Send + Sync + 'static,
    to: impl FnMut(Value) + Send + 'static,
) -> Sink {
    struct Held {
        text: String,
        of: Piece,
    }
    /// Which piece of its turn it is, by the path of its task.
    type Place = HashMap<String, (u32, u32, u64)>;
    let state = std::sync::Mutex::new((
        (to, Place::new()),
        HashMap::<(String, &'static str), Held>::new(),
    ));
    fn put(f: &mut (impl FnMut(Value), Place), p: &Piece, text: &str) {
        if !text.is_empty() {
            let at = f.1.entry(p.path.clone()).or_default();
            if (at.0, at.1) != (p.attempt, p.turn) {
                *at = (p.attempt, p.turn, 0);
            }
            let n = at.2;
            at.2 += 1;
            (f.0)(json!({
                "path": p.path, "task": p.task, "attempt": p.attempt, "turn": p.turn,
                "kind": p.kind, "text": text, "n": n, "ts": crate::inbox::now_ms(),
            }));
        }
    }
    std::sync::Arc::new(move |p: &Piece| {
        // Shown to who watches it come, and kept nowhere.
        if p.unrecorded || !keep(p) {
            return;
        }
        let mut state = state.lock().unwrap_or_else(|e| e.into_inner());
        let (f, held) = &mut *state;
        let mut text = p.text.clone();
        if let Some(h) = held.remove(&(p.path.clone(), p.kind)) {
            if (h.of.attempt, h.of.turn) == (p.attempt, p.turn) {
                text = h.text + &text;
            } else {
                put(f, &h.of, &h.text);
            }
        }
        let keys = crate::redact::keys();
        let mut text = crate::redact::text_with(&text, &keys);
        let cut = keys
            .iter()
            .filter_map(|(_, k)| begun(&text, k))
            .min()
            .unwrap_or(text.len());
        let rest = text.split_off(cut);
        put(f, p, &text);
        if !rest.is_empty() {
            let of = p.clone();
            held.insert((p.path.clone(), p.kind), Held { text: rest, of });
        }
    })
}

/// Where a text ends with the beginning of a key, if it does.
fn begun(text: &str, key: &str) -> Option<usize> {
    (TELLING..key.len().min(text.len() + 1))
        .rev()
        .filter(|n| key.is_char_boundary(*n))
        .find(|n| text.ends_with(&key[..*n]))
        .map(|n| text.len() - n)
}

/// A file read as it grows, whole lines at a time.
pub struct Tail {
    path: String,
    /// How much of it was read, and what of that is no whole line yet.
    at: u64,
    part: Vec<u8>,
}

impl Tail {
    pub fn new(path: &str) -> Tail {
        Tail {
            path: path.to_string(),
            at: 0,
            part: vec![],
        }
    }

    /// Read from the byte `at` on, where a line begins.
    pub fn from(path: &str, at: u64) -> Tail {
        Tail {
            at,
            ..Tail::new(path)
        }
    }

    /// How far whole lines were read.
    pub fn whole(&self) -> u64 {
        self.at - self.part.len() as u64
    }

    /// What is there now is taken as already sent.
    pub fn skip_all(&mut self) {
        let _ = self.more();
    }

    /// The whole lines written since the last look.
    pub fn more(&mut self) -> Vec<String> {
        let len = std::fs::metadata(&self.path).map_or(0, |m| m.len());
        if len < self.at {
            // Written shorter: a half line, cut after a crash. It is read
            // again from where that line began.
            self.at = len.min(self.at - self.part.len() as u64);
            self.part.clear();
        }
        if len == self.at {
            return vec![];
        }
        let Ok(mut f) = std::fs::File::open(&self.path) else {
            return vec![];
        };
        if f.seek(std::io::SeekFrom::Start(self.at)).is_err() {
            return vec![];
        }
        let mut bytes = vec![];
        if f.take(len - self.at).read_to_end(&mut bytes).is_err() {
            return vec![];
        }
        self.at += bytes.len() as u64;
        self.part.append(&mut bytes);
        let Some(end) = self.part.iter().rposition(|b| *b == b'\n') else {
            return vec![];
        };
        let whole: Vec<u8> = self.part.drain(..=end).collect();
        String::from_utf8_lossy(&whole[..end])
            .split('\n')
            .map(|l| l.trim_end_matches('\r').to_string())
            .collect()
    }
}

/// A turn that the journal says is over.
struct Turn<'a> {
    path: &'a str,
    attempt: u64,
    turn: u64,
}

impl<'a> Turn<'a> {
    fn over(ev: &'a Value) -> Option<Turn<'a>> {
        let of_a_task = ev["kind"] == "agent.turn" && ev["data"]["judge"] != true;
        Some(Turn {
            path: ev["path"].as_str().filter(|_| of_a_task)?,
            attempt: ev["k"].as_str()?.split('|').nth(2)?.parse().ok()?,
            turn: ev["data"]["turn"].as_u64()?,
        })
    }

    /// Whether a piece is of this turn, or of one before it.
    fn wrote(&self, path: &str, attempt: u64, turn: u64) -> bool {
        path == self.path && attempt == self.attempt && turn <= self.turn
    }
}

/// The events of a run with the pieces of its answers among them, for whoever
/// follows all of it: the words of a turn come before what the turn is
/// followed by. `lines` was read from the journal before `pieces` was.
pub fn together(lines: Vec<String>, pieces: Vec<String>) -> Vec<(bool, String)> {
    let mut left: Vec<(Value, String)> = pieces
        .into_iter()
        .filter_map(|l| Some((serde_json::from_str(&l).ok()?, l)))
        .collect();
    let mut out = vec![];
    for line in lines {
        let ev: Value = match left.is_empty() {
            true => Value::Null,
            false => serde_json::from_str(&line).unwrap_or_default(),
        };
        let turn = Turn::over(&ev);
        let run = matches!(
            ev["kind"].as_str(),
            Some("run.done" | "run.failed" | "run.cancelled")
        );
        if turn.is_some() || run {
            let of = |v: &Value, k: &str| v[k].as_u64().unwrap_or(0);
            let (now, later): (Vec<_>, Vec<_>) = left.into_iter().partition(|(v, _)| {
                let path = v["path"].as_str().unwrap_or("");
                turn.as_ref()
                    .is_none_or(|t| t.wrote(path, of(v, "attempt"), of(v, "turn")))
            });
            left = later;
            out.extend(now.into_iter().map(|(_, l)| (true, l)));
        }
        out.push((false, line));
    }
    out.extend(left.into_iter().map(|(_, l)| (true, l)));
    out
}

/// A piece as it is read back.
struct Bit {
    path: String,
    task: String,
    attempt: u64,
    turn: u64,
    json: bool,
    text: String,
}

/// What was sent of one task's answer.
#[derive(Default)]
struct Sent {
    attempt: u64,
    turn: u64,
    /// The JSON of a result that is no text, and its value as last sent.
    json: String,
    value: Value,
}

/// A run as its caller is shown it, read as it happens.
pub struct Feed<'a> {
    pub id: String,
    file: &'a File,
    wf: &'a Workflow,
    e: &'a Expose,
    runs: std::path::PathBuf,
    journal: Tail,
    pieces: Option<Tail>,
    /// The events read, and those the reader had already.
    n: usize,
    after: usize,
    /// Pieces of an attempt the journal has not told of yet: they wait for
    /// one more look at it.
    held: Vec<Bit>,
    /// The attempt each task is at.
    open: HashMap<String, u64>,
    sent: HashMap<String, Sent>,
    pub over: bool,
}

impl<'a> Feed<'a> {
    pub fn new(
        file: &'a File,
        (wf, e): (&'a Workflow, &'a Expose),
        path: &str,
        id: &str,
        after: usize,
    ) -> Feed<'a> {
        Feed {
            id: id.to_string(),
            file,
            wf,
            e,
            runs: std::path::Path::new(path)
                .parent()
                .map_or_else(Default::default, |p| p.to_path_buf()),
            journal: Tail::new(path),
            pieces: (!e.streams.is_empty()).then(|| Tail::new(&format!("{path}.stream"))),
            n: 0,
            after,
            held: vec![],
            open: HashMap::new(),
            sent: HashMap::new(),
            over: false,
        }
    }

    /// How long to wait before the next look.
    pub fn pace(&self) -> std::time::Duration {
        match self.pieces.is_some() {
            true => QUICK,
            false => SLOW,
        }
    }

    /// What happened since the last look, each event with its place in the
    /// run (`n`), and the pieces, which have none.
    pub fn more(&mut self) -> Vec<(Option<usize>, Value)> {
        let lines = self.journal.more();
        // Read after the journal: what was written before an event of it is
        // there to be sent before that event.
        let fresh = self.pieces.as_mut().map_or(vec![], Tail::more);
        let waited = self.held.len();
        let mut bits = std::mem::take(&mut self.held);
        bits.extend(fresh.iter().filter_map(|l| self.bit(l)));
        let mut out = vec![];
        let mut old = waited;
        for line in lines {
            if line.trim().is_empty() {
                continue;
            }
            self.n += 1;
            let had = self.n <= self.after;
            let Ok(ev) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            let kind = ev["kind"].as_str().unwrap_or("");
            let path = ev["path"].as_str().unwrap_or("");
            let mut shown = match had {
                true => None,
                false => crate::endpoint::caller_event(
                    self.file,
                    &self.wf.name,
                    (self.e, &self.runs),
                    &self.id,
                    &ev,
                ),
            };
            if let (true, Some(turn)) = (self.pieces.is_some(), Turn::over(&ev)) {
                // All it wrote was kept before the turn was put on record: it
                // is sent before what the turn brought about.
                let (now, later): (Vec<Bit>, Vec<Bit>) = bits
                    .into_iter()
                    .partition(|b| turn.wrote(&b.path, b.attempt, b.turn));
                bits = later;
                old = old.min(bits.len());
                if !had {
                    out.extend(self.say(now));
                }
            }
            if self.pieces.is_some() && (kind.starts_with("task.") || kind.starts_with("run.")) {
                let task = path.rsplit('/').next().unwrap_or("");
                let task = task.split('[').next().unwrap_or(task);
                let ours = heard(self.file, self.wf, self.e, path, task);
                let attempt = ev["k"]
                    .as_str()
                    .and_then(|k| k.split('|').nth(2)?.parse().ok());
                let attempt: u64 = attempt.unwrap_or(0);
                let ends_run = matches!(kind, "run.done" | "run.failed" | "run.cancelled");
                // An attempt that was refused, or whose server died: another
                // begins, and nothing of this one comes after that.
                let cut = matches!(
                    kind,
                    "task.attempt_failed" | "task.attempt_interrupted" | "task.handed"
                ) && !crate::desks::by_person(&ev);
                let ends = cut || matches!(kind, "task.done" | "task.failed");
                if ends_run || (ours && ends) {
                    let (now, later): (Vec<Bit>, Vec<Bit>) = bits.into_iter().partition(|b| {
                        ends_run || (b.path == path && (!cut || b.attempt <= attempt))
                    });
                    bits = later;
                    old = old.min(bits.len());
                    // Of what the reader saw end, nothing is sent again.
                    if !had {
                        out.extend(self.say(now));
                    }
                }
                match kind {
                    "task.started" if ours => {
                        self.open.insert(path.to_string(), attempt.max(1));
                    }
                    _ if cut && ours => {
                        self.open.insert(path.to_string(), attempt + 1);
                        if !had && self.sent.get(path).is_some_and(|s| s.attempt == attempt) {
                            shown = Some(self.at("taken_back", path, attempt));
                        }
                    }
                    "task.done" | "task.failed" if ours => {
                        self.open.remove(path);
                        if let (Some(v), "task.done") = (&mut shown, kind) {
                            v["path"] = json!(self.place(path));
                            v["result"] = ev["data"]["output"].clone();
                        }
                    }
                    _ => {}
                }
            }
            if let Some(v) = shown {
                self.over |= matches!(v["type"].as_str(), Some("done" | "failed" | "cancelled"));
                out.push((Some(self.n), v));
            }
        }
        let mut now = vec![];
        for (i, b) in bits.into_iter().enumerate() {
            match i < old || self.open.get(&b.path) == Some(&b.attempt) {
                true => now.push(b),
                false => self.held.push(b),
            }
        }
        out.extend(self.say(now));
        out
    }

    fn bit(&self, line: &str) -> Option<Bit> {
        let v: Value = serde_json::from_str(line).ok()?;
        let text = |k: &str| v[k].as_str().map(str::to_string);
        let b = Bit {
            path: text("path")?,
            task: text("task")?,
            attempt: v["attempt"].as_u64()?,
            turn: v["turn"].as_u64().unwrap_or(0),
            json: v["kind"] == "part",
            text: text("text")?,
        };
        let shown = b.json || v["kind"] == "text";
        (shown && heard(self.file, self.wf, self.e, &b.path, &b.task)).then_some(b)
    }

    /// Where a step is, without the name of the workflow the caller asked.
    fn place(&self, path: &str) -> String {
        path.split_once('/').map_or(path, |(_, p)| p).to_string()
    }

    fn at(&self, kind: &str, path: &str, attempt: u64) -> Value {
        json!({"type": kind, "step": path.rsplit('/').next(), "path": self.place(path), "attempt": attempt})
    }

    /// The pieces as events, those of one turn that came together as one.
    fn say(&mut self, bits: Vec<Bit>) -> Vec<(Option<usize>, Value)> {
        let mut out: Vec<Value> = vec![];
        let mut parts: Vec<String> = vec![];
        for b in bits {
            let had = self.sent.contains_key(&b.path);
            let s = self.sent.entry(b.path.clone()).or_default();
            let begins = !had || (s.attempt, s.turn) != (b.attempt, b.turn);
            if begins {
                *s = Sent {
                    attempt: b.attempt,
                    turn: b.turn,
                    ..Default::default()
                };
            }
            if b.json {
                s.json.push_str(&b.text);
                if !parts.contains(&b.path) {
                    parts.push(b.path);
                }
                continue;
            }
            match out.last_mut() {
                Some(v) if !begins && v["path"] == json!(self.place(&b.path)) => {
                    let so_far = v["text"].as_str().unwrap_or("").to_string();
                    v["text"] = json!(so_far + &b.text);
                }
                _ => {
                    let mut v = self.at("token", &b.path, b.attempt);
                    v["turn"] = json!(b.turn);
                    v["begins"] = json!(begins);
                    v["text"] = json!(b.text);
                    out.push(v);
                }
            }
        }
        // Of a result that is no text, how far it has come.
        for path in parts {
            let s = &self.sent[&path];
            let (attempt, turn) = (s.attempt, s.turn);
            let Some(value) = crate::work::begun_value(&s.json).filter(|v| *v != s.value) else {
                continue;
            };
            let mut v = self.at("partial", &path, attempt);
            v["turn"] = json!(turn);
            v["value"] = value.clone();
            out.push(v);
            if let Some(s) = self.sent.get_mut(&path) {
                s.value = value;
            }
        }
        out.into_iter().map(|v| (None, v)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A server that died in the middle of an answer: the next one begins the
    /// answer again. Who reads it from the top reads the two in their order.
    #[test]
    fn what_a_dead_attempt_wrote_comes_before_the_next_and_is_taken_back() {
        let src = r#"use roles { owner }
agent a { provider: openai  model: "m"  key: K }
main() -> Text {
  expose "/x" as owner { key: DOOR  streams: [say] }
  agent: a
  task say -> r: Text { prompt: "Say"  ensure r.exists }
  return r
}
"#;
        let p = crate::Program::parse(src).unwrap_or_else(|e| panic!("{e:?}"));
        let dir = std::env::temp_dir().join(format!("leash-aloud-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let at = dir.join("dead.jsonl").to_string_lossy().to_string();
        let event = |kind: &str, n: u64, data: Value| {
            json!({"addr": "1.1", "path": "main/say", "kind": kind,
                "k": format!("1.1|{kind}|{n}|0"), "data": data})
            .to_string()
        };
        let piece = |attempt: u64, text: &str| {
            json!({"path": "main/say", "task": "say", "attempt": attempt, "turn": 0,
                "kind": "text", "text": text})
            .to_string()
        };
        let journal = [
            event("task.started", 1, json!({"attempt": 1})),
            event("task.attempt_interrupted", 1, json!({"attempt": 1})),
            event("task.started", 2, json!({"attempt": 2})),
        ];
        std::fs::write(&at, journal.join("\n") + "\n").unwrap();
        let pieces = [piece(1, "The mo"), piece(2, "The "), piece(2, "sun")];
        std::fs::write(format!("{at}.stream"), pieces.join("\n") + "\n").unwrap();
        let wf = &p.file.workflows[0];
        let read = |after: usize| -> Vec<String> {
            let mut feed = Feed::new(&p.file, (wf, &wf.body.exposes[0]), &at, "r", after);
            let all = feed.more().into_iter().chain(feed.more());
            all.map(|(_, v)| {
                let said = v["text"].as_str().or(v["state"].as_str()).unwrap_or("");
                format!("{} {} {said}", v["type"].as_str().unwrap(), v["attempt"])
            })
            .collect()
        };
        assert_eq!(
            read(0),
            [
                "step null started",
                "token 1 The mo",
                "taken_back 1 ",
                "step null started",
                "token 2 The sun"
            ]
        );
        // One who had read as far as the crash is sent the new answer alone.
        assert_eq!(read(2), ["step null started", "token 2 The sun"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Read in one look, a turn's words come before what the turn asked for,
    /// for a caller and for who follows the whole run.
    #[test]
    fn the_words_of_a_turn_come_before_what_it_brought_about() {
        let src = r#"use roles { owner }
agent a { provider: openai  model: "m"  key: K }
/// Looks it up.
workflow look() -> Text { say "looking"  return "found" }
main() -> Text {
  expose "/x" as owner { key: DOOR  streams: [say] }
  agent: a
  task say -> r: Text { prompt: "Say"  tools: [look]  ensure r.exists }
  return r
}
"#;
        let p = crate::Program::parse(src).unwrap_or_else(|e| panic!("{e:?}"));
        let dir = std::env::temp_dir().join(format!("leash-aloud-turn-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let at = dir.join("turn.jsonl").to_string_lossy().to_string();
        let event = |path: &str, kind: &str, nth: u64, data: Value| {
            json!({"addr": "1.1", "path": path, "kind": kind,
                "k": format!("1.1|{kind}|1|{nth}"), "data": data})
            .to_string()
        };
        let piece = |turn: u64, text: &str| {
            json!({"path": "main/say", "task": "say", "attempt": 1, "turn": turn,
                "kind": "text", "text": text})
            .to_string()
        };
        let journal = vec![
            event("main/say", "task.started", 0, json!({"attempt": 1})),
            event("main/say", "agent.turn", 0, json!({"turn": 0})),
            event(
                "main/say",
                "tool.called",
                0,
                json!({"tool": "workflow.look"}),
            ),
            event("main/look", "said", 0, json!({"text": "looking"})),
        ];
        let pieces = vec![piece(0, "I will "), piece(0, "look."), piece(1, "It is")];
        std::fs::write(&at, journal.join("\n") + "\n").unwrap();
        std::fs::write(format!("{at}.stream"), pieces.join("\n") + "\n").unwrap();
        let wf = p.file.workflows.iter().find(|w| w.name == "main").unwrap();
        let mut feed = Feed::new(&p.file, (wf, &wf.body.exposes[0]), &at, "r", 0);
        let words: Vec<String> = feed
            .more()
            .into_iter()
            .filter_map(|(_, v)| v["text"].as_str().map(str::to_string))
            .collect();
        assert_eq!(words, ["I will look.", "looking", "It is"]);
        let all: Vec<bool> = together(journal, pieces).into_iter().map(|p| p.0).collect();
        assert_eq!(all, [false, true, true, false, false, false, true]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
