//! A file that a tool of the engine changes is changed once, wherever the
//! process or the machine stops.
//!
//! A call whose answer is not on record is made again when the run goes on: a
//! service tells the two apart by their key. A file knows no keys: the edit
//! would find its text gone, and a line would be added a second time. So how
//! the file was goes on record first (`file.changing`), with what the tool is
//! about to answer. A call made again looks at the file: as it was, the change
//! is made now; otherwise it was made, and its answer is the one on record.

use crate::journal::Shared;
use crate::real::Real as _;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::path::Path;

pub(crate) const KIND: &str = "file.changing";

/// Which call it is that a thread makes, for the tool it reaches.
struct Call {
    journal: Shared,
    addr: String,
    path: String,
    key: String,
    /// Which attempt, or try, it is part of.
    attempt: u32,
    /// Read back from the record of an attempt that was cut off, and not
    /// asked for now: one that was answered then is not made at all.
    replayed: bool,
    /// Its words are not kept (`unrecorded`).
    unsaid: bool,
}

thread_local! {
    static CALL: RefCell<Option<Call>> = const { RefCell::new(None) };
}

/// While it stands, the tools that change files put on record what they do.
pub(crate) struct Changing(Option<Call>);

impl Changing {
    pub(crate) fn by(
        journal: &Shared,
        (addr, path): (&str, &str),
        (key, attempt, replayed): (&str, u32, bool),
        unsaid: bool,
    ) -> Changing {
        let call = Call {
            journal: journal.clone(),
            addr: addr.into(),
            path: path.into(),
            key: key.into(),
            attempt,
            replayed,
            unsaid,
        };
        Changing(CALL.with(|c| c.borrow_mut().replace(call)))
    }
}

impl Drop for Changing {
    fn drop(&mut self) {
        let before = self.0.take();
        CALL.with(|c| *c.borrow_mut() = before);
    }
}

/// The change is made now: how the file is goes on the disk first. `was` is
/// what tells whether it was made (`made`), `answer` what the tool will say.
pub(crate) fn begins(tool: &str, given: &str, was: Value, answer: &Value) {
    CALL.with(|c| {
        let c = c.borrow();
        let Some(c) = c.as_ref() else { return };
        let mut data = json!({"tool": format!("leash.{tool}"), "key": c.key, "path": given,
            "was": was, "answer": answer});
        if c.unsaid {
            data = crate::unrecorded::stripped(KIND, data);
        }
        let n = crate::journal::key_of(&[&c.key, &c.attempt.to_string()]);
        c.journal.emit_event(&c.addr, &c.path, KIND, n, data);
        c.journal.settle();
    })
}

/// What the tool answers, if this very call changed the file before the run
/// was stopped. `made` looks at the file, with how it was.
pub(crate) fn made(made: impl Fn(&Value) -> Result<bool, String>) -> Option<Result<Value, String>> {
    let (was, answered) = CALL.with(|c| {
        let c = c.borrow();
        let c = c.as_ref()?;
        let (was, answered) = c.journal.with(|j| {
            // Nothing was read back: no call was cut off.
            if j.loaded == 0 {
                return None;
            }
            let (mut last, mut under_way) = (None, false);
            for e in j.at(&c.addr) {
                let d = &e["data"];
                match e["kind"].as_str().unwrap_or("") {
                    // (An answer does not say of which call it is.)
                    "tool.called" => under_way = d["key"] == c.key.as_str(),
                    KIND if d["key"] == c.key.as_str() => last = Some((d.clone(), false)),
                    "tool.returned" if under_way => match d["ok"] == true {
                        true => last = last.map(|(d, _)| (d, true)),
                        false => last = None,
                    },
                    _ => {}
                }
            }
            last
        })?;
        // Answered in an attempt that is over, and asked for anew.
        (!answered || c.replayed).then_some((was, answered))
    })?;
    match answered
        .then_some(true)
        .map_or_else(|| made(&was["was"]), Ok)
    {
        Ok(false) => None,
        Err(why) => Some(Err(why)),
        Ok(true) => Some(Ok(match was["answer"].as_str() {
            None | Some("") => json!("done, before the run was stopped"),
            Some(answer) => json!(answer),
        })),
    }
}

/// A file as it is: by what it holds, or by its size and its time where that
/// is too much to read.
pub(crate) fn stamp(p: &Path) -> Value {
    let Ok(meta) = std::fs::symlink_metadata(p) else {
        return Value::Null;
    };
    if !meta.is_file() {
        return json!("a folder");
    }
    if meta.len() <= crate::files::MOST_BYTES {
        if let Ok(bytes) = std::fs::read(p) {
            return json!(format!("{:x}", Sha256::digest(&bytes)));
        }
    }
    let at = (meta.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
    json!(format!(
        "{} bytes of {:?}",
        meta.len(),
        at.unwrap_or_default()
    ))
}

/// Whether the text was added to the file since it was `was` bytes long. What
/// a power cut left of it (its first half, or zeros) is taken away again.
pub(crate) fn added(p: &Path, was: &Value, text: &str) -> std::io::Result<bool> {
    use std::io::{Read, Seek, SeekFrom};
    let was = was.as_u64().unwrap_or(0);
    let mut f = match std::fs::File::options().read(true).write(true).open(p) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        f => f?,
    };
    if f.metadata()?.len() <= was {
        return Ok(false);
    }
    f.seek(SeekFrom::Start(was))?;
    let mut since = vec![];
    f.read_to_end(&mut since)?;
    let text = text.as_bytes();
    if text.is_empty() || since.windows(text.len()).any(|w| w == text) {
        return Ok(true);
    }
    let of_it = since.iter().zip(text).take_while(|(a, b)| a == b).count();
    if since.len() <= text.len() && since[of_it..].iter().all(|b| *b == 0) {
        f.set_len(was)?;
        f.sync_all()?;
    }
    Ok(false)
}

/// Whether a file, or a folder, has gone from one place to the other.
pub(crate) fn gone(from: &Path, to: &Path) -> bool {
    let there = |p: &Path| std::fs::symlink_metadata(p).is_ok();
    // (One name in another case, where both are the same file, is not told.)
    let one = from.real().ok().is_some_and(|a| to.real().ok() == Some(a));
    !there(from) || there(to) && !one
}
