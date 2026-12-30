//! What a run did is on the disk before anything leaves the run.
//!
//! A line written to a file is with the system: it is there for every reader,
//! and it outlives the process that wrote it. It does not outlive the machine:
//! where the power goes, what was not flushed is gone. A run that forgot the
//! last of what it did is played again from there, which is right for what
//! nobody saw. It is wrong once something was sent: the run would send it
//! again, under a key of a run it no longer knows it was.
//!
//! So the journal is flushed when something is about to leave: a call that is
//! not only a read, a question to a model, a notice, a signal, a run begun, a
//! change of what the runs share, an answer to whoever told the run something.
//! Not at each line: a step that only works something out costs no flush, and
//! many that send at once share one.

use crate::board::{Board, Glance};
use crate::journal::Shared;
use crate::parts::Part;
use crate::rows::Rows;
use serde_json::{Map, Value};
use std::fs::File;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// How far a file is sure to be on the disk, for all who write to it from
/// one handle.
#[derive(Default)]
pub(crate) struct Firm(Mutex<(u64, bool)>);

/// A file, and how much of it is to be on the disk.
pub(crate) struct Loose {
    pub file: Arc<File>,
    pub firm: Arc<Firm>,
    pub path: String,
    pub upto: u64,
}

impl Loose {
    /// Returns once it is. Those who come while another flushes wait for one
    /// flush more, together.
    pub fn settle(&self) -> Result<(), String> {
        let mut firm = self.firm.0.lock().unwrap_or_else(|e| e.into_inner());
        if firm.0 >= self.upto && firm.1 {
            return Ok(());
        }
        let said = |e: std::io::Error| {
            format!(
                "{}: it cannot be flushed to the disk: {e} (nothing leaves a run before what it did is there)",
                self.path
            )
        };
        let there = self.file.metadata().map_err(said)?.len();
        flushed(self.file.sync_data()).map_err(said)?;
        if !firm.1 {
            let dir = Path::new(&self.path).parent();
            let dir = dir.filter(|d| !d.as_os_str().is_empty());
            flushed(crate::durable::sync_dir(dir.unwrap_or(Path::new(".")))).map_err(said)?;
        }
        *firm = (there.max(self.upto), true);
        Ok(())
    }
}

/// A place that has nothing to flush (a pipe, some network drives) says so,
/// and is as sure as it will ever be.
fn flushed(done: std::io::Result<()>) -> std::io::Result<()> {
    match done {
        Err(e) if matches!(e.kind(), ErrorKind::InvalidInput | ErrorKind::Unsupported) => Ok(()),
        done => done,
    }
}

/// What the runs share, changed by a run whose own record is on the disk.
pub(crate) struct Shown<'a> {
    pub board: Arc<dyn Board + 'a>,
    pub journal: Shared,
}

impl Board for Shown<'_> {
    fn read(&self) -> Result<Map<String, Value>, String> {
        self.board.read()
    }
    fn post(
        &self,
        key: &str,
        metric: &str,
        add: bool,
        value: &Value,
        from: &Value,
    ) -> Result<Value, String> {
        self.journal.settle();
        self.board.post(key, metric, add, value, from)
    }
    fn keep(
        &self,
        f: &mut dyn FnMut(&mut Value) -> Result<Value, String>,
    ) -> Result<Value, String> {
        self.journal.settle();
        self.board.keep(f)
    }
    fn keep_at(
        &self,
        of: &dyn Fn(&Value) -> Option<Vec<Part>>,
        f: &mut dyn FnMut(&mut Value) -> Result<Value, String>,
    ) -> Result<Value, String> {
        self.journal.settle();
        self.board.keep_at(of, f)
    }
    fn keep_by(
        &self,
        glance: &dyn Fn(&Value, &Rows) -> Option<Glance>,
        of: &dyn Fn(&Value) -> Option<Vec<Part>>,
        f: &mut dyn FnMut(&mut Value) -> Result<Value, String>,
    ) -> Result<Value, String> {
        self.journal.settle();
        self.board.keep_by(glance, of, f)
    }
    fn keep_op(&self, key: &str, op: &crate::keep::Op, now: u64) -> Result<Value, String> {
        self.journal.settle();
        self.board.keep_op(key, op, now)
    }
    fn settle(&self) -> Result<(), String> {
        self.board.settle()
    }
    fn vectors(&self) -> Option<PathBuf> {
        self.board.vectors()
    }
    fn account(&self, set: &str, whose: &str) -> Option<Value> {
        self.board.account(set, whose)
    }
    fn folder(&self) -> Option<PathBuf> {
        self.board.folder()
    }
    fn is_out_of_reach(&self, why: &str) -> bool {
        self.board.is_out_of_reach(why)
    }
}
