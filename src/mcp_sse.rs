//! The Model Context Protocol as it was first spoken over HTTP (2024-11-05):
//! two addresses for one conversation. The caller opens a stream of events
//! and leaves it open; the first event names the address that its messages
//! are sent to, and the answers come back on the stream. Every version since
//! answers a message where it was sent (`mcp.rs`), and has given this one up;
//! clients and servers that speak no other are still about.
//!
//! Here is what a stream is on either side. Who may open one, and what is
//! answered, is `serve.rs`'s; when a server is taken for one of these, and
//! what is asked of it, `live.rs`'s.

use serde_json::Value;
use std::collections::HashMap;
use std::io::BufRead;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

/// Where a caller opens its stream, beside the tools' own address.
pub const PATH: &str = "/mcp/sse";

/// How long a stream says nothing before it says that it is still there.
pub const STILL: Duration = Duration::from_secs(15);

// ---- the streams that callers have open here ----

static OPEN: LazyLock<Mutex<HashMap<String, Sender<Value>>>> = LazyLock::new(Mutex::default);

/// A caller's stream: what is to be said on it, until it is dropped.
pub struct Feed {
    id: String,
    pub says: Receiver<Value>,
}

impl Feed {
    pub fn open() -> Result<Feed, String> {
        let (to, says) = channel();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        let id = crate::uuid::new(now, None)?;
        if let Ok(mut all) = OPEN.lock() {
            all.insert(id.clone(), to);
        }
        Ok(Feed { id, says })
    }

    /// Where the messages of this conversation are sent, under what the
    /// server is reached under.
    pub fn address(&self, under: &str) -> String {
        format!("{under}{PATH}?session={}", self.id)
    }

    /// No other message is taken: the stream ends once those under way are
    /// answered.
    pub fn no_more(&self) {
        if let Ok(mut all) = OPEN.lock() {
            all.remove(&self.id);
        }
    }
}

impl Drop for Feed {
    fn drop(&mut self) {
        self.no_more();
    }
}

/// The stream of a conversation, if this server holds it.
pub fn stream_of(session: &str) -> Option<Sender<Value>> {
    OPEN.lock().ok()?.get(session).cloned()
}

// ---- a stream that is open to a server ----

/// A conversation with a server: where it is spoken to, and what it says.
pub struct Talk {
    pub post: String,
    heard: Mutex<Receiver<Value>>,
    /// Let go of with the conversation: what reads the stream then stops.
    _alive: Arc<()>,
}

/// The longest message that is read from a server.
const LONGEST: usize = crate::amount::STEP;

impl Talk {
    /// Reads the address that a stream begins with, and goes on reading what
    /// follows. `None`: it is no stream of this kind.
    pub fn read(url: &str, resp: ureq::Response, within: Duration) -> Option<Talk> {
        if resp.content_type() != "text/event-stream" {
            return None;
        }
        let (to, events) = channel();
        let alive = Arc::new(());
        let still = Arc::downgrade(&alive);
        std::thread::Builder::new()
            .name("mcp-stream".into())
            .spawn(move || {
                let mut from = std::io::BufReader::new(resp.into_reader());
                each_event(&mut from, |name, data| {
                    still.strong_count() > 0 && to.send((name.to_string(), data)).is_ok()
                });
            })
            .ok()?;
        let until = Instant::now() + within;
        let post = loop {
            let left = until.saturating_duration_since(Instant::now());
            let (name, data) = events.recv_timeout(left).ok()?;
            if name == "endpoint" {
                break same_place(url, data.trim())?;
            }
        };
        // From here on, only what is a message is of interest.
        let (say, heard) = channel();
        std::thread::Builder::new()
            .name("mcp-heard".into())
            .spawn(move || {
                for (_, data) in events {
                    if let Ok(v) = serde_json::from_str::<Value>(&data) {
                        if say.send(v).is_err() {
                            return;
                        }
                    }
                }
            })
            .ok()?;
        Some(Talk {
            post,
            heard: Mutex::new(heard),
            _alive: alive,
        })
    }

    /// The answer to the message of that id. What else is said meanwhile
    /// (progress, a change that is announced) is passed over.
    pub fn answer(&self, id: u64, within: Duration) -> Result<Value, String> {
        let until = Instant::now() + within;
        let heard = self.heard.lock().map_err(|_| "its reader died")?;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            match heard.recv_timeout(left) {
                Ok(v) if v["id"] == id && v.get("method").is_none() => return Ok(v),
                Ok(_) => {}
                Err(RecvTimeoutError::Timeout) => {
                    return Err(format!("no answer within {}s", within.as_secs()))
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return Err("the stream broke off before the answer".into())
                }
            }
        }
    }

    /// Whether its stream still stands. What it said of its own accord since
    /// the last answer is let go.
    pub fn stands(&self) -> bool {
        use std::sync::mpsc::TryRecvError;
        let Ok(heard) = self.heard.lock() else {
            return false;
        };
        loop {
            match heard.try_recv() {
                Ok(_) => {}
                Err(TryRecvError::Empty) => return true,
                Err(TryRecvError::Disconnected) => return false,
            }
        }
    }
}

/// Hands each event of a stream to `take`, its name and its data, until the
/// stream ends, says too much at once, or `take` wants no more.
fn each_event(from: &mut impl BufRead, mut take: impl FnMut(&str, String) -> bool) {
    use std::io::Read;
    let (mut name, mut data) = (String::new(), String::new());
    loop {
        let mut line = vec![];
        let read = from
            .by_ref()
            .take(LONGEST as u64)
            .read_until(b'\n', &mut line);
        if !matches!(read, Ok(n) if n > 0 && line.ends_with(b"\n")) {
            return;
        }
        let line = String::from_utf8_lossy(&line);
        let line = line.trim_end_matches(['\n', '\r']);
        if line.is_empty() {
            // The end of an event. A sign of life is one of nothing: it is
            // what tells the reader that nobody listens any more.
            if !take(&name, std::mem::take(&mut data)) {
                return;
            }
            name.clear();
        } else if let Some(v) = line.strip_prefix("event:") {
            name = v.trim().to_string();
        } else if let Some(v) = line.strip_prefix("data:") {
            if data.len() + v.len() > LONGEST {
                return;
            }
            if !data.is_empty() {
                data.push('\n');
            }
            data.push_str(v.strip_prefix(' ').unwrap_or(v));
        }
    }
}

/// The address a server names for its messages, which is one of its own: a
/// key is not sent to another place because a stream says so.
fn same_place(url: &str, said: &str) -> Option<String> {
    let base = url::Url::parse(url).ok()?;
    let to = base.join(said).ok()?;
    (to.origin() == base.origin() && to.username().is_empty() && to.password().is_none())
        .then(|| to.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stream_names_a_place_of_its_own_and_no_other() {
        let at = |said| same_place("https://tools.example/a/sse?k=1", said);
        assert_eq!(
            at("/messages?s=2").as_deref(),
            Some("https://tools.example/messages?s=2")
        );
        assert_eq!(
            at("?s=2").as_deref(),
            Some("https://tools.example/a/sse?s=2")
        );
        assert_eq!(at("https://evil.example/messages"), None);
        assert_eq!(at("//evil.example/messages"), None);
        assert_eq!(at("http://tools.example/messages"), None);
        assert_eq!(at("https://me@tools.example/messages"), None);
    }

    #[test]
    fn events_are_read_with_their_names_and_all_their_lines() {
        let text = "event: endpoint\r\ndata: /m\r\n\r\n: still here\n\ndata: {\"a\":\ndata: 1}\n\nevent: message\ndata: cut";
        let mut all = vec![];
        each_event(&mut text.as_bytes(), |name, data| {
            all.push((name.to_string(), data));
            true
        });
        let is = |n: &str, d: &str| (n.to_string(), d.to_string());
        assert_eq!(
            all,
            [is("endpoint", "/m"), is("", ""), is("", "{\"a\":\n1}")]
        );
    }

    #[test]
    fn a_conversation_is_known_while_its_stream_is_open() {
        let feed = Feed::open().unwrap();
        let at = feed.address("/tenants/acme");
        let (_, id) = at.split_once("/tenants/acme/mcp/sse?session=").unwrap();
        stream_of(id).unwrap().send(Value::from(1)).unwrap();
        assert_eq!(feed.says.recv().unwrap(), 1);
        drop(feed);
        assert!(stream_of(id).is_none());
    }
}
