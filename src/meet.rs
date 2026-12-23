//! Where the members of a workspace meet over the locks they share: a
//! `public lock` of one, which the others `use`.
//!
//! The locks of a program are on its board, beside its runs, which no other
//! member reads. Those of a workspace are in one place that all of them read
//! and change, by the same transaction (`lock::run`):
//!
//! * **over a transport**, a document of the transport (`Transport::change`),
//!   so that members on machines with nothing else in common see one lock;
//! * **on one machine**, a file beside the folders of the members' runs:
//!   `runs/.locks/<tenant>.json` for `runs/care` and `runs/finance`.
//!
//! A program that holds a lock of the workspace is not played where neither
//! can be told: a lock nobody else sees is no lock.
//!
//! **A place that does not answer is a lock not had yet.** A step waits for
//! it as it waits for another run, for as long as it says (`within`). A step
//! that is done and cannot say so goes on: the lock stays held, which stops
//! the others and harms nothing, and the server lets go of it, by what the
//! run's journal says, once the place answers (`serve::settle_locks`).
//! Nothing is ever taken from a holder because of the time: clocks of two
//! machines, or a machine cut off that still works, make nobody hold a lock
//! twice.

use crate::board::{Board, FileBoard};
use crate::lock::{Lop, Want};
use crate::parts::part;
use crate::transport::Transport;
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// For how long a step that is done tries to say so before it goes on.
const LETTING_GO: Duration = Duration::from_secs(10);

/// The place, as one member's runs know it.
#[derive(Clone)]
pub struct Meet {
    /// The member: two members may each have a run of one name.
    me: String,
    at: At,
}

#[derive(Clone)]
enum At {
    File(PathBuf),
    Wire {
        transport: Arc<dyn Transport>,
        workspace: String,
        tenant: String,
    },
}

impl Meet {
    /// Over a transport: every member that names the same one.
    pub fn over(transport: Arc<dyn Transport>, workspace: &str, tenant: &str, me: &str) -> Meet {
        Meet {
            me: me.to_string(),
            at: At::Wire {
                transport,
                workspace: workspace.to_string(),
                tenant: named(tenant).to_string(),
            },
        }
    }

    /// In a file under `root`, the folder that holds the members' folders.
    pub fn beside(root: &Path, tenant: &str, me: &str) -> Meet {
        Meet {
            me: me.to_string(),
            at: At::File(root.join(".locks").join(format!("{}.json", named(tenant)))),
        }
    }

    /// Where the runs kept in `runs` meet those of the other members: over
    /// the transport if there is one, beside them if the folder is that of
    /// the member among others (`runs/care`), and otherwise it cannot be told.
    pub fn of(
        file: &crate::ast::File,
        membership: Option<(String, String)>,
        transport: Option<Arc<dyn Transport>>,
        runs: &Path,
        tenant: &str,
    ) -> Result<Option<Meet>, String> {
        let Some(lock) = file.locks.iter().find(|l| l.of.is_some()) else {
            return Ok(None);
        };
        // A version kept of a program may be read with no workspace above it.
        let (workspace, me) = match membership {
            Some(m) => m,
            None => return Err("the locks of a workspace are held by its members, and this program is listed by no `workspace.leash` above it".into()),
        };
        if let Some(t) = transport {
            return Ok(Some(Meet::over(t, &workspace, tenant, &me)));
        }
        let mut home = runs;
        if let (false, Some(up)) = (named(tenant) == "default", home.parent()) {
            home = up.parent().unwrap_or(up);
        }
        if home.file_name().is_some_and(|n| n == me.as_str()) {
            let root = home.parent().unwrap_or(Path::new("."));
            return Ok(Some(Meet::beside(root, tenant, &me)));
        }
        if crate::lock::meets(file).is_empty() {
            return Ok(None);
        }
        Err(unmet(&lock.named(), Some((&workspace, &me))))
    }

    /// Under which name a run of this member holds a lock.
    pub fn run(&self, run: &str) -> String {
        format!("{}/{run}", self.me)
    }

    /// The run of this member that a name says, if it is one.
    pub fn run_of<'a>(&self, name: &'a str) -> Option<&'a str> {
        name.strip_prefix(self.me.as_str())?.strip_prefix('/')
    }

    /// Where it is, for a line on the console.
    pub fn describe(&self) -> String {
        match &self.at {
            At::File(p) => p.display().to_string(),
            At::Wire { transport, .. } => transport.describe(),
        }
    }

    /// One operation on the locks, one transaction.
    pub fn op(&self, op: &Lop, now: u64) -> Result<Value, String> {
        let mut one = |doc: &mut Value| {
            let mut m: Map<String, Value> = doc.as_object().cloned().unwrap_or_default();
            let out = crate::lock::run(&mut m, op, now);
            if op.changes() && !m.is_empty() {
                *doc = Value::Object(m);
            }
            Ok(out)
        };
        let said = |m: String| {
            format!(
                "the locks of the workspace are kept at {}, which does not answer: {m}",
                self.describe()
            )
        };
        match &self.at {
            At::File(p) => {
                if let Some(dir) = p.parent() {
                    crate::private::create_dir_all(dir)
                        .map_err(|e| said(format!("{}: {e}", dir.display())))?;
                }
                let of = |_: &Value| Some(vec![part(&["locks"])]);
                FileBoard(p.clone()).keep_at(&of, &mut one).map_err(said)
            }
            At::Wire {
                transport,
                workspace,
                tenant,
            } => transport.change(workspace, tenant, &mut one).map_err(said),
        }
    }

    /// A step lets go of what it held, tried for a while where the place does
    /// not answer.
    pub fn let_go(&self, id: &str, now: impl Fn() -> u64) -> Result<Value, String> {
        let began = Instant::now();
        let mut nap = 100;
        loop {
            match self.op(&Lop::Go { id: id.to_string() }, now()) {
                Err(_) if began.elapsed() < LETTING_GO => {
                    std::thread::sleep(Duration::from_millis(nap));
                    nap = (nap * 2).min(1000);
                }
                said => return said,
            }
        }
    }
}

fn named(tenant: &str) -> &str {
    match tenant {
        "" => "default",
        t => t,
    }
}

/// Whether what a step asks for is held where the members meet.
pub fn asked(on: &[Want]) -> bool {
    on.iter().any(|w| w.workspace)
}

/// Why a program that holds a lock of the workspace is not played here.
pub fn unmet(lock: &str, who: Option<(&str, &str)>) -> String {
    let (of, folder) = match who {
        Some((ws, me)) => (format!(" `{ws}`"), me.to_string()),
        None => (String::new(), "<member>".to_string()),
    };
    format!(
        "this program holds `{lock}`, a lock of the workspace{of}, and nothing says where its members look for it, so none would see it held. Give them a transport (`--transport nats://host:4222`, or LEASH_TRANSPORT), or, on one machine, keep the runs of each member in a folder of its name, side by side (this one's in `runs/{folder}`)"
    )
}
