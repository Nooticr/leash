//! The team's board: the figures every workflow of a program reads and moves.
//!
//! The engine does not choose where they live. The command line and the
//! server keep them in a file beside the journals; an application gives its
//! own; a single run with nothing given keeps them in memory.

use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How many posts back a board remembers having applied.
const KEPT: usize = 20_000;

pub trait Board: Send + Sync {
    /// Every figure anyone has posted, as it stands now.
    fn read(&self) -> Result<Map<String, Value>, String>;
    /// Sets a figure, or adds to it, and gives what it is afterwards. `key`
    /// names the step that asks; `from` is what the figure is when nobody has
    /// posted it yet. The same key twice moves it once: a step played again
    /// after a crash does not count double.
    fn post(
        &self,
        key: &str,
        metric: &str,
        add: bool,
        value: &Value,
        from: &Value,
    ) -> Result<Value, String>;
    /// What workflows keep between runs (`keep::Op`): one transaction on the
    /// section of the board that holds notes and carried work. A board that
    /// keeps nothing says so, and a program that keeps something cannot be
    /// played on it.
    fn keep(
        &self,
        _f: &mut dyn FnMut(&mut Value) -> Result<Value, String>,
    ) -> Result<Value, String> {
        Err("this board keeps nothing between runs".into())
    }
}

/// Carries a kept operation out on a board.
pub fn kept(board: &dyn Board, key: &str, op: &crate::keep::Op, now: u64) -> Result<Value, String> {
    board.keep(&mut |doc| crate::keep::apply(doc, key, op, now))
}

fn moved(now: Option<&Value>, add: bool, value: &Value, from: &Value) -> Result<Value, String> {
    if !add {
        return Ok(value.clone());
    }
    let held = now.unwrap_or(from);
    let base = held
        .as_i64()
        .ok_or_else(|| format!("the figure holds {held}, which is not a number to add to"))?;
    let value = &Value::from(
        value
            .as_i64()
            .ok_or_else(|| format!("{value} is not a number to add"))?,
    );
    base.checked_add(value.as_i64().unwrap_or(0))
        .map(Value::from)
        .ok_or_else(|| "the figure is too large to add to".to_string())
}

/// A board that lives as long as the engine that holds it.
#[derive(Default)]
pub struct MemoryBoard(Mutex<(Map<String, Value>, HashSet<String>)>, Mutex<Value>);

impl Board for MemoryBoard {
    fn read(&self) -> Result<Map<String, Value>, String> {
        Ok(self.0.lock().unwrap().0.clone())
    }
    fn post(
        &self,
        key: &str,
        metric: &str,
        add: bool,
        value: &Value,
        from: &Value,
    ) -> Result<Value, String> {
        let mut b = self.0.lock().unwrap();
        if !b.1.insert(key.to_string()) {
            return Ok(b.0.get(metric).cloned().unwrap_or_else(|| from.clone()));
        }
        let now = moved(b.0.get(metric), add, value, from)?;
        b.0.insert(metric.to_string(), now.clone());
        Ok(now)
    }
    fn keep(
        &self,
        f: &mut dyn FnMut(&mut Value) -> Result<Value, String>,
    ) -> Result<Value, String> {
        f(&mut self.1.lock().unwrap())
    }
}

/// A board in a JSON file, shared by every process that is given its path.
/// One writer at a time, by a lock file beside it.
pub struct FileBoard(pub PathBuf);

impl FileBoard {
    fn load(&self) -> Result<Value, String> {
        let empty = || json!({"values": {}, "applied": []});
        let doc: Value = match std::fs::read_to_string(&self.0) {
            Ok(t) if !t.trim().is_empty() => {
                serde_json::from_str(&t).map_err(|e| format!("{}: {e}", self.0.display()))?
            }
            Ok(_) => empty(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => empty(),
            Err(e) => return Err(format!("{}: {e}", self.0.display())),
        };
        // Anyone can put a file there: one that is not a board is refused,
        // not walked into.
        if !doc["values"].is_object() || !doc["applied"].is_array() {
            return Err(format!(
                "{}: not a board (it should hold `values` and `applied`)",
                self.0.display()
            ));
        }
        Ok(doc)
    }
}

impl Board for FileBoard {
    fn read(&self) -> Result<Map<String, Value>, String> {
        Ok(self.load()?["values"]
            .as_object()
            .cloned()
            .unwrap_or_default())
    }
    fn post(
        &self,
        key: &str,
        metric: &str,
        add: bool,
        value: &Value,
        from: &Value,
    ) -> Result<Value, String> {
        self.locked(|| {
            let mut doc = self.load()?;
            let applied = doc["applied"].as_array().cloned().unwrap_or_default();
            if applied.iter().any(|k| k == key) {
                return Ok(doc["values"]
                    .get(metric)
                    .cloned()
                    .unwrap_or_else(|| from.clone()));
            }
            let now = moved(doc["values"].get(metric), add, value, from)?;
            doc["values"][metric] = now.clone();
            let mut applied = applied;
            applied.push(json!(key));
            // The keys only guard a step played again soon after. Kept for
            // ever, the file would grow with every post ever made.
            if applied.len() > KEPT {
                let extra = applied.len() - KEPT;
                applied.drain(..extra);
            }
            doc["applied"] = Value::Array(applied);
            self.store(&doc)?;
            Ok(now)
        })
    }
    fn keep(
        &self,
        f: &mut dyn FnMut(&mut Value) -> Result<Value, String>,
    ) -> Result<Value, String> {
        self.locked(|| {
            let mut doc = self.load()?;
            let before = doc["kept"].clone();
            let mut held = before.clone();
            let out = f(&mut held)?;
            // What only asks writes nothing.
            if held != before {
                doc["kept"] = held;
                self.store(&doc)?;
            }
            Ok(out)
        })
    }
}

impl FileBoard {
    /// Written whole, then moved into place: a reader never sees half.
    fn store(&self, doc: &Value) -> Result<(), String> {
        let tmp = self.0.with_extension("tmp");
        std::fs::write(&tmp, doc.to_string()).map_err(|e| format!("{}: {e}", tmp.display()))?;
        std::fs::rename(&tmp, &self.0).map_err(|e| format!("{}: {e}", self.0.display()))
    }

    /// One writer at a time, by a lock file beside the board.
    fn locked<T>(&self, f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
        let lock = self.0.with_extension("lock");
        let began = Instant::now();
        loop {
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&lock)
            {
                Ok(_) => break,
                Err(_) => {
                    // A lock left by a process that died is not held for ever.
                    let stale = std::fs::metadata(&lock)
                        .and_then(|m| m.modified())
                        .ok()
                        .and_then(|t| t.elapsed().ok())
                        .is_some_and(|age| age > Duration::from_secs(20));
                    if stale {
                        let _ = std::fs::remove_file(&lock);
                    } else if began.elapsed() > Duration::from_secs(30) {
                        return Err(format!("{}: the board is locked", self.0.display()));
                    } else {
                        std::thread::sleep(Duration::from_millis(15));
                    }
                }
            }
        }
        let out = f();
        let _ = std::fs::remove_file(&lock);
        out
    }
}

/// The name under which a day's spending in a currency is kept on the board.
/// Not a metric: no program can declare or post a name that starts with `$`.
pub fn spent_key(currency: &str) -> String {
    format!(
        "$spent:{currency}:{}",
        chrono::Utc::now().format("%Y-%m-%d")
    )
}
