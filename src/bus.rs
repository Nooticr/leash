//! What a program tells other programs: an `events` block.
//!
//! ```text
//! events shop {
//!   url: EVENTS_URL
//!   key: EVENTS_KEY
//!   source: "https://shop.example"
//!   send order_placed as "com.example.order.placed"
//! }
//! ```
//!
//! Each signal named, when a run emits it, is posted to the address as a
//! CloudEvent. **The journal is the outbox**, as it is between members
//! (`transport.rs`): the run writes `signal.emitted` and goes on, and what is
//! not sent yet is found there again, after a crash or when the other side
//! was down for a day. What has been sent is written beside the journals
//! (`events/<name>.jsonl`), after the other side said it has it: a crash
//! between the two sends the event again under the same id, by which whoever
//! receives it knows it.
//!
//! An event that the other side cannot read (400, 413, 415, 422) is written
//! down as refused, and the next one goes. Anything else that is not a yes
//! says something of the address or the key, not of the event: it waits, in
//! order, and is sent again.

use crate::ast::{EventsDecl, File};
use crate::cloudevents::Sent;
use crate::transport::{emitted, own_id, Envelope};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// How long one event may take to be answered.
const ANSWER: Duration = Duration::from_secs(30);

/// The most that is waited between two tries, unless the other side says.
const LONGEST: Duration = Duration::from_secs(60);

/// How often the journals are looked at when nobody says that there is
/// something new.
const LOOK: Duration = Duration::from_secs(5);

pub fn folder(runs: &Path) -> PathBuf {
    runs.join("events")
}

/// What has been done with each event of a block, on disk.
#[derive(Default)]
struct Ledger {
    path: PathBuf,
    /// Signals said before the block was there are not sent.
    from: u64,
    done: HashSet<String>,
    read: u64,
}

impl Ledger {
    /// The one of this block, begun now if there is none.
    fn open(path: PathBuf) -> Result<Ledger, String> {
        let mut l = Ledger {
            path,
            ..Ledger::default()
        };
        l.look()?;
        if l.from == 0 {
            l.add(json!({ "from": crate::inbox::now_ms() }))?;
            l.look()?;
        }
        Ok(l)
    }

    /// Reads what was added since, by whoever added it. Half a line left by a
    /// crash is no line.
    fn look(&mut self) -> Result<(), String> {
        let at = |e: std::io::Error| format!("{}: {e}", self.path.display());
        let mut f = match std::fs::File::open(&self.path) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(at(e)),
        };
        f.seek(SeekFrom::Start(self.read)).map_err(at)?;
        let mut bytes = vec![];
        f.read_to_end(&mut bytes).map_err(at)?;
        let whole = bytes.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
        for line in bytes[..whole].split(|b| *b == b'\n') {
            let Ok(v) = serde_json::from_slice::<Value>(line) else {
                continue;
            };
            if let (0, Some(from)) = (self.from, v["from"].as_u64()) {
                self.from = from;
            }
            if let Some(id) = v["id"].as_str() {
                self.done.insert(id.to_string());
            }
        }
        self.read += whole as u64;
        Ok(())
    }

    fn add(&self, line: Value) -> Result<(), String> {
        let at = |e: std::io::Error| format!("{}: {e}", self.path.display());
        if let Some(dir) = self.path.parent() {
            crate::private::create_dir_all(dir).map_err(at)?;
        }
        let mut f = crate::private::options()
            .read(true)
            .create(true)
            .append(true)
            .open(&self.path)
            .map_err(at)?;
        // What a crash cut short is left as a line of its own.
        let mut text = format!("{line}\n");
        if f.seek(SeekFrom::End(-1)).is_ok() {
            let mut last = [0u8; 1];
            if f.read_exact(&mut last).is_ok() && last[0] != b'\n' {
                text.insert(0, '\n');
            }
        }
        f.write_all(text.as_bytes()).map_err(at)?;
        f.sync_data().map_err(at)
    }
}

/// Why an event was not taken.
enum Not {
    /// It is not what the other side reads: the next one goes.
    Refused(String),
    /// It is sent again, after this long if the other side said so.
    Yet(String, Option<Duration>),
}

/// An `events` block, with its address and what it has sent.
pub struct Bus {
    file: Arc<File>,
    decl: EventsDecl,
    live: crate::live::LiveHost,
    ledger: Ledger,
    runs: PathBuf,
    member: String,
    tenant: String,
    /// How long each journal was when all it says had been dealt with.
    seen: HashMap<PathBuf, u64>,
}

/// The blocks of a program, for the runs in this folder. Each begins to count
/// from the first time this is asked: what was said before is not sent. With
/// no folder, for a run that is kept nowhere.
pub fn all(
    file: &Arc<File>,
    runs: Option<&Path>,
    member: &str,
    tenant: &str,
) -> Result<Vec<Bus>, String> {
    let of = |decl: &EventsDecl| {
        Ok(Bus {
            file: file.clone(),
            decl: decl.clone(),
            live: crate::live::LiveHost::new(file),
            ledger: match runs {
                Some(runs) => Ledger::open(folder(runs).join(format!("{}.jsonl", decl.name)))?,
                None => Ledger::default(),
            },
            runs: runs.unwrap_or(Path::new("")).to_path_buf(),
            member: member.to_string(),
            tenant: tenant.to_string(),
            seen: HashMap::new(),
        })
    };
    file.events.iter().map(of).collect()
}

/// The signals (by their ids) that this block has sent and that were taken.
pub fn sent(runs: &Path, block: &str) -> HashSet<String> {
    let text = std::fs::read_to_string(folder(runs).join(format!("{block}.jsonl")));
    let text = text.unwrap_or_default();
    let lines = (text.lines()).filter_map(|l| serde_json::from_str::<Value>(l).ok());
    lines
        .filter(|l| l["code"].is_u64())
        .filter_map(|l| Some(own_id(l["id"].as_str()?).to_string()))
        .collect()
}

/// The value of a variable, or none where it is empty.
fn var(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

/// What a block lacks before it can send: said as a server begins.
pub fn lacks(d: &EventsDecl) -> Option<String> {
    let names = [&d.url_var, &d.key].into_iter().flatten();
    let gone: Vec<String> = names
        .filter(|n| var(n).is_none())
        .map(|n| format!("`{n}`"))
        .collect();
    (!gone.is_empty()).then(|| format!("events {}: {} is not set", d.name, gone.join(" and ")))
}

impl Bus {
    pub fn name(&self) -> &str {
        &self.decl.name
    }

    fn url(&self) -> Result<String, String> {
        match (&self.decl.url, &self.decl.url_var) {
            (Some(u), _) => Ok(u.clone()),
            (None, Some(v)) => var(v).ok_or_else(|| format!("`{v}` is not set")),
            _ => Err("it has no `url`".into()),
        }
    }

    /// Sends what the journals of the folder say that was not sent yet, or
    /// what one of them says; stops at the first that is not taken yet, so
    /// that they arrive in the order they were said. Answers how many went.
    pub fn send(
        &mut self,
        only: Option<&Path>,
    ) -> Result<usize, (usize, String, Option<Duration>)> {
        let mut n = 0;
        let paths = match only {
            Some(p) => vec![p.to_path_buf()],
            None => self.journals(),
        };
        if paths.is_empty() {
            return Ok(0);
        }
        // One sender at a time: another process may serve the same folder.
        let lock = self.ledger.path.with_extension("lock");
        let wait = Duration::from_secs(if only.is_some() { 10 } else { 0 });
        let held = match crate::durable::hold(&lock, wait, "the sending of events") {
            Ok(held) => held,
            Err(m) if crate::durable::busy(&m) && only.is_none() => return Ok(0),
            Err(m) => return Err((0, m, None)),
        };
        let said = self.send_held(&paths, &mut n);
        let _ = held.unlock();
        match said {
            Ok(()) => Ok(n),
            Err((m, wait)) => Err((n, m, wait)),
        }
    }

    /// The journals that may say something new, those written to longest ago
    /// first.
    fn journals(&self) -> Vec<PathBuf> {
        let Ok(dir) = std::fs::read_dir(&self.runs) else {
            return vec![];
        };
        let mut all: Vec<(u64, PathBuf)> = vec![];
        for e in dir.flatten() {
            let path = e.path();
            if path.extension().is_none_or(|x| x != "jsonl") {
                continue;
            }
            let Ok(meta) = e.metadata() else { continue };
            if self.seen.get(&path) == Some(&meta.len()) {
                continue;
            }
            let at = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(u64::MAX, |d| d.as_millis() as u64);
            // (A file system may keep whole seconds only.)
            if at.saturating_add(2000) >= self.ledger.from {
                all.push((at, path));
            }
        }
        all.sort();
        all.into_iter().map(|(_, p)| p).collect()
    }

    fn send_held(
        &mut self,
        paths: &[PathBuf],
        n: &mut usize,
    ) -> Result<(), (String, Option<Duration>)> {
        self.ledger.look().map_err(|m| (m, None))?;
        // What several journals say goes in the order it was said.
        let mut out: Vec<Envelope> = vec![];
        let mut read = vec![];
        for path in paths {
            let Ok(bytes) = std::fs::read(path) else {
                continue;
            };
            let whole = bytes.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
            let text = String::from_utf8_lossy(&bytes[..whole]);
            out.extend(self.wanted(emitted(&self.member, &text)));
            if whole == bytes.len() {
                read.push((path.clone(), bytes.len() as u64));
            }
        }
        out.sort_by_key(|e| e.at);
        let kept = crate::inbox::FileInbox(self.runs.join("signals"));
        for env in out {
            let mut line = json!({"id": env.id, "signal": env.signal, "run": env.run,
                                  "step": env.step, "at": crate::inbox::now_ms()});
            // Taken back while it waited: it does not go. That is written
            // down, for it is not remembered for ever that it was.
            if kept.is_back(env.own_id()) {
                line["back"] = json!(true);
                self.ledger.add(line).map_err(|m| (m, None))?;
                self.ledger.done.insert(env.id);
                continue;
            }
            match self.one(&env) {
                Ok(code) => {
                    line["code"] = json!(code);
                    *n += 1;
                }
                Err(Not::Refused(why)) => {
                    eprintln!(
                        "leash: events {}: `{}` of run {} is not taken: {why}",
                        self.decl.name, env.signal, env.run
                    );
                    line["refused"] = json!(why);
                }
                Err(Not::Yet(why, wait)) => return Err((why, wait)),
            }
            self.ledger.add(line).map_err(|m| (m, None))?;
            self.ledger.done.insert(env.id);
        }
        self.seen.extend(read);
        Ok(())
    }

    /// Those this block sends and has not sent.
    fn wanted(&self, all: Vec<Envelope>) -> Vec<Envelope> {
        let now = crate::inbox::now_ms();
        let ours = |e: &Envelope| {
            e.at >= self.ledger.from
                && self.decl.kind_of(&e.signal).is_some()
                && !self.ledger.done.contains(&e.id)
                // It is for nobody any more.
                && e.about.until.is_none_or(|t| t > now)
        };
        all.into_iter().filter(ours).collect()
    }

    /// Sends what a run with no journal said, once: nothing holds it for
    /// another time.
    pub fn send_said(&mut self, events: &[Value]) -> Result<usize, String> {
        let text: Vec<String> = events.iter().map(Value::to_string).collect();
        let all = self.wanted(emitted(&self.member, &text.join("\n")));
        let n = all.len();
        for env in all {
            self.one(&env).map_err(|not| match not {
                Not::Refused(m) | Not::Yet(m, _) => format!("`{}`: {m}", env.signal),
            })?;
        }
        Ok(n)
    }

    /// Posts one event, and answers with the status it was taken under.
    fn one(&self, env: &Envelope) -> Result<u16, Not> {
        let yet = |m: String| Not::Yet(crate::redact::text(&m), None);
        let url = self.url().map_err(yet)?;
        let what = format!("events {}", self.decl.name);
        let denied = crate::data_policy::denied_to_tool(
            &self.file,
            None,
            &format!("{}.{}", self.decl.name, env.signal),
        );
        // What it says of itself is sent too.
        let mut all = json!({"data": env.value});
        env.about.write(&mut all);
        let held = crate::data_policy::count_in_value(&all, &denied);
        if !held.is_empty() {
            return Err(Not::Refused(format!(
                "it holds {}, which the policy does not let it have",
                crate::data_policy::said_kinds(&held)
            )));
        }
        let fence = crate::data_policy::Fence::new(&self.file, None, true);
        let _pin = fence.url(&what, &url).map_err(|r| yet(r.why))?;
        let mut about = env.about.clone();
        if self.tenant != crate::tenant::DEFAULT {
            about
                .more
                .entry("tenant".into())
                .or_insert_with(|| self.tenant.clone());
        }
        // The member and the tenant are in it: two of them may give one id.
        let id = match (&env.about.id, self.tenant.as_str()) {
            // `ids: own`: as the program says it, whose matter it then is.
            (Some(own), _) if self.decl.own_ids => own.clone(),
            (_, crate::tenant::DEFAULT) => env.id.trim_start_matches(':').to_string(),
            (_, t) => format!("{t}~{}", env.id.trim_start_matches(':')),
        };
        let sent = Sent {
            id: &id,
            source: &self.decl.source,
            // (The signal says which, where one line sends several sorts.)
            kind: (env.about.kind.as_deref())
                .or(self.decl.kind_of(&env.signal))
                .unwrap_or(&env.signal),
            at: env.at,
            about: &about,
            data: &env.value,
        };
        let (mut headers, body) = match self.decl.by_headers {
            true => sent.by_headers().map_err(Not::Refused)?,
            false => {
                let (kind, body) = sent.whole().map_err(Not::Refused)?;
                (vec![("content-type".into(), kind.to_string())], body)
            }
        };
        if let Some(name) = &self.decl.key {
            let key = var(name).ok_or_else(|| yet(format!("`{name}` is not set")))?;
            let key = key.trim();
            headers.push(match &self.decl.header {
                Some(h) => (h.clone(), key.to_string()),
                None => ("authorization".into(), format!("Bearer {key}")),
            });
        }
        let said = self
            .live
            .post_bytes(&url, &headers, self.decl.key.is_some(), &body, ANSWER)
            .map_err(yet)?;
        let (code, words, wait) = said;
        let why = || {
            let words: String = words.split_whitespace().collect::<Vec<_>>().join(" ");
            let words: String = words.chars().take(300).collect();
            let at = crate::net::hide(&url);
            crate::redact::text(
                match words.is_empty() {
                    true => format!("{at} answered {code}"),
                    false => format!("{at} answered {code}: {words}"),
                }
                .as_str(),
            )
        };
        match code {
            200..=299 => Ok(code),
            400 | 413 | 415 | 422 => Err(Not::Refused(why())),
            _ => Err(Not::Yet(why(), wait)),
        }
    }
}

/// Sends, for as long as the server runs: at once when `wake` says that a run
/// said something, and now and then by itself, which finds what a process of
/// another kind (`leash run`) wrote and could not send.
pub fn keep_sending(mut bus: Bus, wake: std::sync::mpsc::Receiver<()>, who: &str) {
    let (mut told, mut tries) = (String::new(), 0u32);
    loop {
        match bus.send(None) {
            Ok(_) => {
                if !told.is_empty() {
                    eprintln!("leash: {who}events {}: sent again", bus.name());
                    told.clear();
                }
                tries = 0;
            }
            Err((n, m, wait)) => {
                if m != told {
                    let name = bus.name();
                    eprintln!("leash: {who}events {name}: {m}; it waits, and is sent again");
                    told = m;
                }
                tries = if n > 0 { 1 } else { tries + 1 };
                let own = Duration::from_secs(1u64 << (tries - 1).min(6)).min(LONGEST);
                std::thread::sleep(wait.map_or(own, |w| w.clamp(own, LONGEST * 10)));
                continue;
            }
        }
        // (Nobody left to wake it: the look now and then stays.)
        if let Err(std::sync::mpsc::RecvTimeoutError::Disconnected) = wake.recv_timeout(LOOK) {
            std::thread::sleep(LOOK);
        }
    }
}
