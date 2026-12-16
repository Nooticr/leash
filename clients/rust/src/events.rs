//! The live feed of a run: `GET /runs/{id}/events`, server-sent events.
//!
//! The server sends each line of the run's journal as an event whose `id` is
//! its place in the run (1, 2, 3, ...), and, where the run is streamed
//! (`leash serve --stream yes`), each piece of a model's answer as an
//! `event: token` with no id. The feed ends when the run does.

use crate::error::{Error, Result};
use crate::models::Question;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// One event of a run's feed.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum Event {
    /// A line of the run's journal: what happened, in order.
    Journal(RunEvent),
    /// A piece of a model's answer as it comes (`leash serve --stream yes`).
    /// Not the record: the journal keeps each turn once it is whole.
    Token(Token),
}

impl Event {
    /// The journal line, if this is one.
    pub fn as_journal(&self) -> Option<&RunEvent> {
        match self {
            Event::Journal(e) => Some(e),
            Event::Token(_) => None,
        }
    }
}

/// A line of a run's journal.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RunEvent {
    /// Its place in the run, from 1: the SSE `id`.
    #[serde(skip)]
    pub id: u64,
    /// What happened: `run.started`, `task.done`, `ask.waiting`,
    /// `ask.answered`, `say`, `run.done`, `run.failed`, `run.cancelled`, ...
    #[serde(default)]
    pub kind: String,
    /// When, in ms since the epoch.
    #[serde(default)]
    pub ts: u64,
    /// The version of the program it was played on.
    #[serde(default)]
    pub plan: String,
    /// The step's address (`1.2`).
    #[serde(default)]
    pub addr: String,
    /// The step's path by name (`reply/write`).
    #[serde(default)]
    pub path: String,
    /// What the event says; its shape depends on `kind`.
    #[serde(default)]
    pub data: Value,
    /// Everything else of the line (its key, its hash chain, ...).
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl RunEvent {
    /// `run.done`, `run.failed` or `run.cancelled`: the feed ends after it.
    pub fn is_terminal(&self) -> bool {
        matches!(
            self.kind.as_str(),
            "run.done" | "run.failed" | "run.cancelled"
        )
    }

    /// The question, when the run asks a person something (`ask.waiting`).
    pub fn question(&self) -> Option<Question> {
        if self.kind != "ask.waiting" {
            return None;
        }
        serde_json::from_value(self.data.clone()).ok()
    }

    /// The run's result, on `run.done`.
    pub fn output(&self) -> Option<&Value> {
        (self.kind == "run.done").then(|| &self.data["output"])
    }

    /// Why it failed or was stopped, on `run.failed` / `run.cancelled`.
    pub fn reason(&self) -> Option<&Value> {
        matches!(self.kind.as_str(), "run.failed" | "run.cancelled").then(|| &self.data["reason"])
    }
}

/// A piece of a model's answer, as it comes.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Token {
    /// The step that asked.
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub task: String,
    #[serde(default)]
    pub attempt: u64,
    /// `text`, `thinking` or `tool`.
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub text: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// One message of a `text/event-stream`, as read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct SseMessage {
    pub id: Option<String>,
    pub event: Option<String>,
    pub data: String,
}

/// Reads a `text/event-stream` as its bytes come, in pieces of any size.
#[derive(Debug, Default)]
pub(crate) struct SseParser {
    /// Bytes of a line not yet ended.
    partial: Vec<u8>,
    id: Option<String>,
    event: Option<String>,
    data: Option<String>,
}

impl SseParser {
    /// Takes in bytes; gives the messages they complete.
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<SseMessage> {
        let mut out = vec![];
        self.partial.extend_from_slice(bytes);
        let mut start = 0;
        while let Some(nl) = self.partial[start..].iter().position(|b| *b == b'\n') {
            let end = start + nl;
            let mut line = &self.partial[start..end];
            if line.last() == Some(&b'\r') {
                line = &line[..line.len() - 1];
            }
            let line = String::from_utf8_lossy(line).into_owned();
            start = end + 1;
            if let Some(m) = self.line(&line) {
                out.push(m);
            }
        }
        self.partial.drain(..start);
        out
    }

    fn line(&mut self, line: &str) -> Option<SseMessage> {
        if line.is_empty() {
            // A blank line ends a message; one with no data is no message.
            let data = self.data.take();
            let (id, event) = (self.id.take(), self.event.take());
            return data.map(|data| SseMessage { id, event, data });
        }
        if line.starts_with(':') {
            return None; // a comment: the server's keep-alive
        }
        let (field, value) = match line.split_once(':') {
            Some((f, v)) => (f, v.strip_prefix(' ').unwrap_or(v)),
            None => (line, ""),
        };
        match field {
            "data" => match &mut self.data {
                Some(d) => {
                    d.push('\n');
                    d.push_str(value);
                }
                None => self.data = Some(value.to_string()),
            },
            "id" => self.id = Some(value.to_string()),
            "event" => self.event = Some(value.to_string()),
            _ => {}
        }
        None
    }
}

/// An SSE message read as an event of a run.
pub(crate) fn to_event(m: &SseMessage) -> Result<Event> {
    let decode = |e: serde_json::Error| Error::Decode {
        message: format!("event: {e}"),
        body: m.data.clone(),
    };
    match m.event.as_deref() {
        Some("token") => Ok(Event::Token(serde_json::from_str(&m.data).map_err(decode)?)),
        _ => {
            let mut ev: RunEvent = serde_json::from_str(&m.data).map_err(decode)?;
            ev.id =
                m.id.as_deref()
                    .and_then(|i| i.trim().parse().ok())
                    .unwrap_or(0);
            Ok(Event::Journal(ev))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_are_read_across_pieces_of_any_size() {
        let text = "id: 1\ndata: {\"kind\":\"run.started\"}\n\n: waiting\n\nevent: token\r\ndata: {\"text\":\"Hé\"}\r\n\r\nid: 2\ndata: a\ndata: b\n\n";
        for size in 1..text.len() {
            let mut p = SseParser::default();
            let mut got = vec![];
            for piece in text.as_bytes().chunks(size) {
                got.extend(p.feed(piece));
            }
            assert_eq!(got.len(), 3, "size {size}");
            assert_eq!(got[0].id.as_deref(), Some("1"));
            assert_eq!(got[1].event.as_deref(), Some("token"));
            assert_eq!(got[1].data, "{\"text\":\"Hé\"}");
            assert_eq!(got[2].data, "a\nb");
        }
    }

    #[test]
    fn a_journal_line_and_a_token_are_told_apart() {
        let j = to_event(&SseMessage {
            id: Some("7".into()),
            event: None,
            data: r#"{"kind":"ask.waiting","addr":"1.2","data":{"id":"1.2","n":0,"roles":["owner"],"message":"Send it?","choices":["approve","reject"]},"h":"x"}"#.into(),
        })
        .unwrap();
        let Event::Journal(j) = j else { panic!() };
        assert_eq!(j.id, 7);
        assert_eq!(j.question().unwrap().choices, ["approve", "reject"]);
        assert_eq!(j.extra["h"], "x");
        let t = to_event(&SseMessage {
            id: None,
            event: Some("token".into()),
            data: r#"{"path":"a/b","kind":"text","text":"Hel"}"#.into(),
        })
        .unwrap();
        assert!(matches!(t, Event::Token(t) if t.text == "Hel"));
    }
}
