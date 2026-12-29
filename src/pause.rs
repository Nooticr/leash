//! Pausing: a run, a workflow, or a whole program does nothing new until a
//! person says that it goes on.
//!
//! Who paused what is a line of `.pauses`, a file of the runs folder, and so is
//! who let it go on: nothing in it is ever rewritten. Whoever plays a run, in
//! this process or another, reads it where the run looks for the word to stop:
//! before a step, an attempt, a model turn and a tool call. What is under way is
//! let to finish and is on the journal, so nothing done is lost or done twice.
//!
//! What is paused in a folder is paused in those under it: a program's tenants,
//! a workspace's members.

use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The file of a runs folder that holds the pauses.
pub const FILE: &str = ".pauses";

/// What is paused.
#[derive(Debug, Clone, PartialEq)]
pub enum Of {
    /// Every run of the folder, whatever its workflow.
    All,
    /// The runs that began as this workflow.
    Workflow(String),
    /// One run, by the name of its journal.
    Run(String),
}

impl Of {
    fn json(&self) -> Value {
        match self {
            Of::All => json!({"of": "program"}),
            Of::Workflow(w) => json!({"of": "workflow", "name": w}),
            Of::Run(r) => json!({"of": "run", "name": r}),
        }
    }

    /// As it is said to a person.
    pub fn told(&self) -> String {
        match self {
            Of::All => "the program".into(),
            Of::Workflow(w) => format!("workflow `{w}`"),
            Of::Run(r) => format!("run {r}"),
        }
    }
}

/// A line of the file is of this.
fn is_of(line: &Value, of: &Of) -> bool {
    let its = of.json();
    line["of"] == its["of"] && line["name"] == its["name"]
}

/// The lines of a folder's file. One cut short by a full disk is passed over.
fn lines(dir: &Path) -> Result<Vec<Value>, String> {
    let text = crate::journal::text_if_any(dir.join(FILE))?.unwrap_or_default();
    let all = text.lines().filter_map(|l| serde_json::from_str(l).ok());
    Ok(all.collect())
}

/// The pauses in force in this folder itself, in the order they were made. An
/// error where that cannot be read: who asks must not take it for none.
pub fn in_force(dir: &Path) -> Result<Vec<Value>, String> {
    let mut on: Vec<Value> = vec![];
    for l in lines(dir)? {
        let same = |x: &Value| x["of"] == l["of"] && x["name"] == l["name"];
        if l["do"] == "pause" {
            // The first word stands: who paused it, and why.
            if !on.iter().any(same) {
                on.push(shown(&l));
            }
        } else {
            on.retain(|x| !same(x));
        }
    }
    Ok(on)
}

fn shown(l: &Value) -> Value {
    let mut v = l.clone();
    if let Some(m) = v.as_object_mut() {
        m.remove("do");
    }
    v
}

/// The folders whose pauses hold for the runs of this one: itself, the
/// program's when it is a tenant's, and the workspace's.
fn above(dir: &Path) -> Vec<PathBuf> {
    let dir = match crate::real::path(dir) {
        Ok(d) => d,
        Err(_) => dir.to_path_buf(),
    };
    let root = crate::tenant::root_of(&dir);
    let mut all = vec![dir.clone()];
    if root != dir {
        all.push(root.clone());
    }
    if let Some(up) = root.parent() {
        all.push(up.to_path_buf());
    }
    all
}

/// Writes one line, whole: two people at once leave two lines.
fn write(dir: &Path, line: &Value) -> Result<(), String> {
    crate::private::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = dir.join(FILE);
    // As in the journal: no key of this machine is written down.
    let mut line = line.clone();
    crate::redact::value(&mut line);
    let mut f = crate::private::append(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    f.write_all(format!("{line}\n").as_bytes())
        .and_then(|_| f.sync_data())
        .map_err(|e| format!("{}: {e}", path.display()))
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Pauses. What is paused already stays as it was paused: `false`.
pub fn pause(dir: &Path, of: &Of, by: &str, reason: &str) -> Result<bool, String> {
    if in_force(dir)?.iter().any(|l| is_of(l, of)) {
        return Ok(false);
    }
    let mut line = of.json();
    line["do"] = json!("pause");
    line["by"] = json!(by);
    line["reason"] = json!(reason);
    line["at"] = json!(now_ms());
    write(dir, &line)?;
    Ok(true)
}

/// Lets it go on. `false`: it was not paused.
pub fn resume(dir: &Path, of: &Of, by: &str) -> Result<bool, String> {
    if !in_force(dir)?.iter().any(|l| is_of(l, of)) {
        return Ok(false);
    }
    let mut line = of.json();
    line["do"] = json!("resume");
    line["by"] = json!(by);
    line["at"] = json!(now_ms());
    write(dir, &line)?;
    Ok(true)
}

fn folder(journal: &str) -> PathBuf {
    match Path::new(journal).parent() {
        Some(d) if !d.as_os_str().is_empty() => d.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

/// What holds one run, asked again and again while it is played: a file is
/// read again only when it has changed.
pub struct Brake {
    dirs: Vec<PathBuf>,
    run: String,
    workflow: String,
    read: Mutex<Vec<(Seen, Vec<Value>)>>,
}

/// How a file was when it was last read: its length, and when it changed.
type Seen = Option<(u64, Option<std::time::SystemTime>)>;

impl Brake {
    pub fn of(journal: &str, workflow: &str) -> Brake {
        let dirs = above(&folder(journal));
        let read = dirs.iter().map(|_| (None, vec![])).collect();
        Brake {
            dirs,
            run: Path::new(journal)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_string(),
            workflow: workflow.to_string(),
            read: Mutex::new(read),
        }
    }

    /// Who let the run go on, once nothing holds it: the last word said of
    /// what had paused it (`was`, what its journal says).
    pub fn let_go(&self, was: &Value) -> Value {
        self.dirs
            .iter()
            .flat_map(|d| lines(d).unwrap_or_default())
            .filter(|l| l["do"] == "resume" && l["of"] == was["of"] && l["name"] == was["name"])
            .max_by_key(|l| l["at"].as_u64())
            .map(|l| l["by"].clone())
            .unwrap_or(Value::Null)
    }

    /// The pause that holds the run, if one does: who, why, since when, and
    /// what was paused. An error where that cannot be read.
    pub fn on(&self) -> Result<Option<Value>, String> {
        let mut read = self.read.lock().unwrap_or_else(|e| e.into_inner());
        for (dir, (seen, held)) in self.dirs.iter().zip(read.iter_mut()) {
            let now = match std::fs::metadata(dir.join(FILE)) {
                Ok(m) => Some((m.len(), m.modified().ok())),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(e) => return Err(format!("{}: {e}", dir.join(FILE).display())),
            };
            if now != *seen {
                *held = match now {
                    Some(_) => in_force(dir)?,
                    None => vec![],
                };
                *seen = now;
            }
            let its = held.iter().find(|l| {
                is_of(l, &Of::All)
                    || is_of(l, &Of::Workflow(self.workflow.clone()))
                    // A run's name is its own folder's.
                    || (Some(dir) == self.dirs.first() && is_of(l, &Of::Run(self.run.clone())))
            });
            if let Some(l) = its {
                return Ok(Some(l.clone()));
            }
        }
        Ok(None)
    }
}

/// Whether anything was ever paused where this run is: most folders have no
/// such file, and nothing more is asked of their runs.
pub fn ever(journal: &str) -> bool {
    above(&folder(journal))
        .iter()
        .any(|d| d.join(FILE).try_exists().unwrap_or(true))
}

/// What holds a run that is not being played, asked once.
pub fn holding(journal: &str, workflow: &str) -> Result<Option<Value>, String> {
    Brake::of(journal, workflow).on()
}

/// What holds the runs a workflow would begin in this folder, asked before a
/// clock begins one.
pub fn holds_workflow(runs: &Path, workflow: &str) -> Result<Option<Value>, String> {
    let its = |l: &Value| is_of(l, &Of::All) || is_of(l, &Of::Workflow(workflow.to_string()));
    for d in above(runs) {
        if let Some(l) = in_force(&d)?.into_iter().find(|l| its(l)) {
            return Ok(Some(l));
        }
    }
    Ok(None)
}

/// `lead: the prices are wrong`, as a line of text says it.
pub fn told(pause: &Value) -> String {
    let what = match pause["of"].as_str() {
        Some("program") => " (the whole program)".to_string(),
        Some("workflow") => format!(" (workflow `{}`)", pause["name"].as_str().unwrap_or("")),
        _ => String::new(),
    };
    let by = pause["by"].as_str().unwrap_or("");
    match pause["reason"].as_str().unwrap_or("") {
        "" => format!("{by}{what}"),
        why => format!("{by}{what}: {why}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir()
            .join(format!("leash-pause-{}", std::process::id()))
            .join(name);
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn what_is_paused_holds_its_runs_and_no_others_until_it_is_let_go() {
        let runs = dir("of");
        let journal = |id: &str| {
            runs.join(format!("{id}.jsonl"))
                .to_string_lossy()
                .to_string()
        };
        let a = Brake::of(&journal("a"), "triage");
        assert_eq!(a.on(), Ok(None));
        assert_eq!(
            pause(&runs, &Of::Run("a".into()), "lead", "look first"),
            Ok(true)
        );
        assert_eq!(a.on().unwrap().unwrap()["reason"], "look first");
        assert_eq!(holding(&journal("b"), "triage"), Ok(None));
        // The first word stands, and one pause does not lift another.
        assert_eq!(
            pause(&runs, &Of::Run("a".into()), "other", "me too"),
            Ok(false)
        );
        assert_eq!(pause(&runs, &Of::All, "owner", ""), Ok(true));
        assert_eq!(resume(&runs, &Of::Run("a".into()), "lead"), Ok(true));
        assert_eq!(resume(&runs, &Of::Run("a".into()), "lead"), Ok(false));
        assert_eq!(a.on().unwrap().unwrap()["of"], "program");
        assert_eq!(resume(&runs, &Of::All, "owner"), Ok(true));
        assert_eq!(a.on(), Ok(None));
        assert_eq!(a.let_go(&json!({"of": "program"})), "owner");
        assert_eq!(
            pause(&runs, &Of::Workflow("bill".into()), "lead", ""),
            Ok(true)
        );
        assert_eq!(a.on(), Ok(None));
        assert!(holds_workflow(&runs, "bill").unwrap().is_some());
        assert!(holds_workflow(&runs, "triage").unwrap().is_none());
    }

    /// What cannot be read is no word that nothing is paused, nor that what
    /// was paused goes on.
    #[test]
    fn a_pause_that_cannot_be_read_is_not_none() {
        let runs = dir("unread");
        let journal = runs.join("a.jsonl").to_string_lossy().to_string();
        let a = Brake::of(&journal, "triage");
        std::fs::create_dir(runs.join(FILE)).unwrap();
        assert!(a.on().is_err() && holding(&journal, "triage").is_err());
        assert!(ever(&journal) && holds_workflow(&runs, "triage").is_err());
        std::fs::remove_dir(runs.join(FILE)).unwrap();
        assert_eq!(a.on(), Ok(None));
    }

    #[test]
    fn a_folder_above_holds_the_runs_of_those_under_it() {
        let top = dir("above");
        let member = top.join("care");
        let tenant = member.join("tenants").join("acme");
        std::fs::create_dir_all(&tenant).unwrap();
        let run = tenant.join("r.jsonl").to_string_lossy().to_string();
        for d in [&top, &member, &tenant] {
            assert_eq!(holding(&run, "w"), Ok(None));
            pause(d, &Of::All, "owner", "").unwrap();
            assert!(holding(&run, "w").unwrap().is_some(), "{}", d.display());
            resume(d, &Of::All, "owner").unwrap();
        }
        // A run of another folder that has the same name is another run.
        pause(&member, &Of::Run("r".into()), "owner", "").unwrap();
        assert_eq!(holding(&run, "w"), Ok(None));
    }
}
