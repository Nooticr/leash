//! What an `events` block hears at a message broker:
//!
//! ```text
//! events shop {
//!   url: BROKER_URL
//!   hear "parcels/#" as carrier {
//!     on "com.carrier.parcel" p: Parcel emit parcel_arrived(p)
//!   }
//! }
//! ```
//!
//! While a server runs, one listener of its folder holds the connection, and
//! gives each message to the `hear` that names its topic, as a webhook gives
//! what is called. The broker is told that a message was taken once its
//! signal is on disk, so none is lost between the two; one that comes again
//! is known by its id. A message that nothing here can read is written down
//! (`events/<name>.refused.jsonl`), and the next one comes.

use super::registry::{No, Registry};
use super::{folder, var};
use crate::ast::{EventsDecl, File, Webhook};
use crate::broker::{Address, Came, Hearer, Who};
use crate::coded::{Raw, Sort};
use crate::webhook::Event;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// How long a message is waited for before the server is asked whether it
/// still runs.
const TURN: Duration = Duration::from_millis(500);

/// The most that is waited between two tries.
const LONGEST: Duration = Duration::from_secs(60);

/// How often another listener of the same folder looks whether the first is
/// gone.
const LOOK: Duration = Duration::from_secs(2);

/// The most that is kept of what was refused, before it is begun again.
const MOST: u64 = 16 * 1024 * 1024;

/// What became of an event.
pub enum Took {
    Yes,
    /// It never will be: the next one comes.
    Refused(String),
    /// Something here is not ready: it is to come again.
    Yet(String),
}

/// How the listening goes.
enum Up {
    /// The broker let us in; what there is to know of how it gives messages.
    Open(Option<String>),
    /// A message was taken, or none is waiting.
    Well,
}

/// The broker, the topics that are heard there, and what hears them.
type Open = (Address, Vec<String>, Box<dyn Hearer>);

/// What listens for one block.
pub struct Ears {
    file: Arc<File>,
    decl: EventsDecl,
    runs: PathBuf,
    live: crate::live::LiveHost,
}

/// The blocks of a program that hear something.
pub fn all(file: &Arc<File>, runs: &Path) -> Vec<Ears> {
    let hear = file.events.iter().filter(|d| d.hears > 0);
    hear.map(|d| {
        let mut live = crate::live::LiveHost::new(file);
        live.of_tenant(crate::tenant::DEFAULT, Some(runs));
        Ears {
            file: file.clone(),
            decl: d.clone(),
            runs: runs.to_path_buf(),
            live,
        }
    })
    .collect()
}

/// What a broker knows a block of this folder by: the same after a restart.
pub(super) fn own(runs: &Path, block: &str, way: &str) -> Result<String, String> {
    let path = folder(runs).join(format!("{block}.id"));
    let at = |e: std::io::Error| format!("{}: {e}", path.display());
    let read = || {
        let text = std::fs::read_to_string(&path).ok()?;
        let id = text.trim().to_string();
        (id.len() == 12).then_some(id)
    };
    let id = match read() {
        Some(id) => id,
        None => {
            crate::private::create_dir_all(folder(runs)).map_err(at)?;
            // (Two that begin at once must come to the same one.)
            let lock = path.with_extension("id.lock");
            let held = crate::durable::hold(&lock, Duration::from_secs(10), "the events folder")?;
            let id = match read() {
                Some(id) => id,
                None => {
                    let mut b = [0u8; 6];
                    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut b)
                        .map_err(|_| "the system gives no random bytes")?;
                    let id: String = b.iter().map(|b| format!("{b:02x}")).collect();
                    crate::durable::replace(&path, format!("{id}\n").as_bytes()).map_err(at)?;
                    id
                }
            };
            let _ = held.unlock();
            id
        }
    };
    // (A strict MQTT broker takes 23 characters.)
    Ok(format!("leash-{id}-{way}"))
}

impl Ears {
    pub fn name(&self) -> &str {
        &self.decl.name
    }

    fn hooks(&self) -> Vec<&Webhook> {
        let all = self.file.webhooks.iter();
        all.filter(|h| h.of(&self.decl.name)).collect()
    }

    /// What it hears, and where: said as the server begins.
    pub fn says(&self) -> String {
        let of = |h: &Webhook| {
            let topics = h.heard.iter().flat_map(|x| &x.topics);
            let all: Vec<String> = topics.map(|t| format!("\"{t}\"")).collect();
            format!("{} as {}", all.join(", "), h.role)
        };
        let all: Vec<String> = self.hooks().into_iter().map(of).collect();
        let at = super::url(&self.decl).unwrap_or_default();
        format!(
            "events {} hears {} at {}",
            self.decl.name,
            all.join("; "),
            crate::net::hide(&at)
        )
    }

    fn open(&self) -> Result<Open, String> {
        let url = super::url(&self.decl)?;
        let door = super::door(&self.live, &self.decl, &url)?;
        let a = super::address(&self.file, &self.decl, &url, door.clone())?;
        let topics: Vec<String> = (self.hooks().into_iter())
            .flat_map(|h| h.heard.iter().flat_map(|x| x.topics.clone()))
            .collect();
        let who = Who {
            own: own(&self.runs, &self.decl.name, "in")?,
            group: self.decl.group.clone(),
            keeps: Some(folder(&self.runs).join(&self.decl.name)),
        };
        let h = crate::broker::hearer(&a, &topics, &who).inspect_err(|why| {
            super::turned_away(&self.live, &self.decl, door.as_deref(), why);
        })?;
        Ok((a, topics, h))
    }

    /// Whose a message is: the `hear` that names its topic, the first of them.
    fn whose(&self, a: &Address, topics: &[String], m: &Came) -> Option<&Webhook> {
        let named = |t: &String| match m.by {
            Some(i) => topics.get(i) == Some(t),
            None => crate::broker::fits(a.kind, t, &m.topic),
        };
        self.hooks()
            .into_iter()
            .find(|h| h.heard.iter().flat_map(|x| &x.topics).any(named))
    }

    /// Listens until the server stops, or the connection does.
    fn hear(
        &self,
        stopping: &dyn Fn() -> bool,
        up: &mut dyn FnMut(Up),
        take: &mut dyn FnMut(&Webhook, &Event) -> Took,
    ) -> Result<(), String> {
        let mut registry = Registry::of(&self.file, &self.decl)?;
        let (a, topics, mut ears) = self.open()?;
        up(Up::Open(ears.note()));
        let mut well = false;
        while !stopping() {
            let Some(m) = ears.next(TURN)? else {
                if !std::mem::replace(&mut well, true) {
                    up(Up::Well);
                }
                continue;
            };
            let Some(h) = self.whose(&a, &topics, &m) else {
                ears.took(&m.mark)?;
                continue;
            };
            let mut events = match crate::webhook::of_message(&m, self.decl.data) {
                Ok(all) => all,
                Err(why) => {
                    self.refused(h, &m, &why)?;
                    ears.threw(&m.mark)?;
                    continue;
                }
            };
            let mut why = None;
            if let Some(registry) = &mut registry {
                for raw in events.iter_mut().filter_map(|e| e.raw.as_mut()) {
                    match registry.open(raw) {
                        Ok(()) => {}
                        Err(No::Refused(m)) => why = why.or(Some(m)),
                        Err(No::Yet(m)) => return Err(m),
                    }
                }
            } else {
                events
                    .iter_mut()
                    .filter_map(|e| e.raw.as_mut())
                    .for_each(bare);
            }
            // (What cannot be read is no event.)
            for e in events.iter().filter(|_| why.is_none()).collect::<Vec<_>>() {
                match take(h, e) {
                    Took::Yes => {}
                    Took::Refused(m) => why = why.or(Some(m)),
                    // (Those before it are known by their ids when it comes
                    // again.)
                    Took::Yet(m) => return Err(m),
                }
            }
            match why {
                None => ears.took(&m.mark)?,
                Some(why) => {
                    self.refused(h, &m, &why)?;
                    ears.threw(&m.mark)?;
                }
            }
            if !std::mem::replace(&mut well, true) {
                up(Up::Well);
            }
        }
        Ok(())
    }

    /// Writes down a message that is not what the program reads, whole.
    fn refused(&self, h: &Webhook, m: &Came, why: &str) -> Result<(), String> {
        let why = crate::redact::text(why);
        eprintln!(
            "leash: {}: a message at \"{}\" is not taken: {why}",
            h.what(),
            m.topic
        );
        let path = folder(&self.runs).join(format!("{}.refused.jsonl", self.decl.name));
        let at = |e: std::io::Error| format!("{}: {e}", path.display());
        crate::private::create_dir_all(folder(&self.runs)).map_err(at)?;
        if std::fs::metadata(&path).is_ok_and(|x| x.len() > MOST) {
            let old = path.with_extension("old.jsonl");
            crate::durable::rename(&path, old).map_err(at)?;
        }
        let mut line = json!({
            "at": crate::keep::stamp(crate::inbox::now_ms()),
            "topic": m.topic, "id": m.id, "headers": m.headers, "why": why,
        });
        match std::str::from_utf8(&m.body) {
            Ok(text) => line["body"] = json!(text),
            Err(_) => {
                use base64::Engine as _;
                let b = base64::engine::general_purpose::STANDARD.encode(&m.body);
                line["body_base64"] = json!(b);
            }
        }
        let mut f = crate::private::options()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(at)?;
        use std::io::Write;
        f.write_all(format!("{line}\n").as_bytes()).map_err(at)?;
        f.sync_data().map_err(at)
    }

    /// Listens for as long as the server runs, and begins again when the
    /// broker was away. Of several servers of one folder, one at a time.
    pub fn keep(
        self,
        who: &str,
        stopping: impl Fn() -> bool,
        mut take: impl FnMut(&Webhook, &Event) -> Took,
    ) {
        let name = self.decl.name.clone();
        let lock = folder(&self.runs).join(format!("{name}.hear.lock"));
        let (mut told, mut tries) = (String::new(), 0u32);
        let mut noted = false;
        while !stopping() {
            let held = match crate::durable::hold(&lock, Duration::ZERO, "what is heard") {
                Ok(held) => held,
                Err(m) => {
                    if !crate::durable::busy(&m) && m != told {
                        eprintln!("leash: {who}events {name}: {m}");
                        told = m;
                    }
                    std::thread::sleep(LOOK);
                    continue;
                }
            };
            let said = self.hear(
                &stopping,
                &mut |up| match up {
                    Up::Open(Some(n)) if !noted => {
                        eprintln!("leash: {who}events {name}: {n}");
                        noted = true;
                    }
                    Up::Open(_) => {}
                    Up::Well => {
                        if !told.is_empty() {
                            eprintln!("leash: {who}events {name}: hears again");
                            told.clear();
                        }
                        tries = 0;
                    }
                },
                &mut take,
            );
            let _ = held.unlock();
            let Err(m) = said else { return };
            let m = crate::redact::text(&m);
            if m != told {
                eprintln!("leash: {who}events {name}: {m}; it is tried again");
                told = m;
            }
            tries += 1;
            let mut left = Duration::from_secs(1u64 << (tries - 1).min(6)).min(LONGEST);
            while !left.is_zero() && !stopping() {
                let one = left.min(TURN);
                std::thread::sleep(one);
                left -= one;
            }
        }
    }
}

/// A Protobuf value never begins with a 0: one that does has the number of its
/// schema before it, which nothing here asks about.
fn bare(raw: &mut Raw) {
    if raw.sort != Sort::Protobuf {
        return;
    }
    let of = raw.bytes.as_deref().and_then(crate::coded::head);
    if let Some((_, rest)) = of.and_then(|(_, rest)| crate::coded::steps(rest)) {
        raw.bytes = Some(rest.to_vec());
    }
}

/// The variable a block's key stands in, read.
pub(super) fn key(d: &EventsDecl) -> Result<Option<String>, String> {
    match &d.key {
        None => Ok(None),
        Some(name) => match var(name) {
            Some(v) => Ok(Some(v.trim().to_string())),
            None => Err(format!("`{name}` is not set")),
        },
    }
}
