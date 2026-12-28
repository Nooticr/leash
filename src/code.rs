//! Code the model writes, run by the engine: `use tools { run_python,
//! run_shell, run_js }`.
//!
//! A model that works a date out in its head, or a sum, or the gap between
//! two prices, gets it wrong often enough to matter, and a check that
//! refuses numbers no source gives refuses it whether it is right or not.
//! With these tools it writes the few lines that work it out, the engine
//! runs them, and what they print is the answer the model reads. The task's
//! values are there to read, as they are: `inputs` in Python and
//! JavaScript, the file `$HOME/inputs.json` for a shell script.
//!
//! Each piece of code runs in the sandbox: a folder of its own that is
//! removed afterwards, no network (a user and network namespace of its own,
//! with one way out if the program names hosts: `way_out.rs`),
//! none of the engine's environment, a time limit, and limits on memory,
//! processor time, file size, open files and processes. Where the kernel
//! has Landlock, it also reads nothing of the machine but its system
//! folders, and writes nothing but its own folder. Where the namespaces
//! cannot be made (not Linux, or a machine that forbids them) the call is
//! refused and says why: it does not run with less.
//!
//! A program can give the code a folder of its own files to work on:
//! `sandbox { root: "work" }`. The code then starts in that folder and may
//! read and write it, and nothing else of the program's: this needs
//! Landlock, and is refused without it.

use crate::ast::{ApiTool, Sandbox, Type};
use crate::real::Real as _;
use crate::way_out::Way;
use serde_json::Value;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Wall time for one run, unless the program's `sandbox` says another.
pub const LIMIT: Duration = Duration::from_secs(15);
/// The longest a `sandbox { timeout }` may give.
pub const MOST_TIME: Duration = Duration::from_secs(600);
/// What is read of what it prints, each stream.
const MOST: usize = 64 * 1024;

/// The tools of this module, by name.
pub const NAMES: [&str; 3] = ["run_python", "run_shell", "run_js"];

/// The engine's tools a test may say the answer of (`tool run_shell returns
/// "..."`): code that runs, the processes of the machine, and what the
/// machine is. Unsaid, code runs for real in its sandbox; a process is not
/// started, and the test fails saying so.
pub const SCRIPTED: [&str; 9] = [
    "run_python",
    "run_shell",
    "run_js",
    "start_process",
    "process_output",
    "wait_process",
    "stop_process",
    "which",
    "machine_info",
];

type Entry = (&'static str, &'static str, Vec<(&'static str, Type)>, Type);

/// Name, what the agent is told, what it takes, what it answers.
pub fn entries() -> Vec<Entry> {
    vec![
        (
            "run_python",
            "Run Python code you write and read what it prints. Use it to work out anything exact: a date from a date and a number of days, a sum, a difference, a percentage, a count. The values you can read are in the dictionary `inputs`, as they are given to you. Print the results you need with print(). The code has the standard library and no network. It runs in a folder of its own (or in the folder of files the program gives it), with a time limit. If it fails you are shown the error: mend the code and run it again.",
            vec![("code", Type::Text)],
            Type::Text,
        ),
        (
            "run_shell",
            "Run a bash script you write and read what it prints (its error output follows, if it wrote any). Use it for the programs of the machine: sort, awk, sed, jq, find, wc, date and the like. The values you can read are in the JSON file $HOME/inputs.json. The script has no network. It runs in a folder of its own (or in the folder of files the program gives it), with a time limit. If it fails you are shown how it ended and what it wrote: mend it and run it again.",
            vec![("script", Type::Text)],
            Type::Text,
        ),
        (
            "run_js",
            "Run JavaScript you write, with Node.js, and read what it prints. The values you can read are in the object `inputs`, as they are given to you. Print the results you need with console.log(). The code has Node's own modules and no network. It runs in a folder of its own (or in the folder of files the program gives it), with a time limit. If it fails you are shown the error: mend the code and run it again.",
            vec![("code", Type::Text)],
            Type::Text,
        ),
    ]
}

/// What the table cannot say of a tool of this module or of the processes:
/// whether it acts, and which of its inputs may be left out.
pub fn refine(c: &mut ApiTool) {
    crate::process::refine(c);
}

/// Before a program is checked: code that works on the program's own files
/// (`sandbox { root }`) changes them, and code that speaks to a host may
/// change what is there, so the code tools act then, and the taint rules and
/// the policy treat them as such.
pub fn settle(file: &mut crate::ast::File) -> Vec<String> {
    let on_files =
        (file.sandbox.as_ref()).is_some_and(|s| s.root.is_some() || !s.network.is_empty());
    for e in file.tools.iter_mut().filter(|e| e.builtin) {
        for c in &mut e.contracts {
            if !NAMES.contains(&c.name.as_str()) {
                continue;
            }
            if on_files {
                c.acts = true;
            }
            if let Some(s) = file.sandbox.as_ref().filter(|s| !s.network.is_empty()) {
                c.untrusted |= s.untrusted;
                c.describe = told_of_network(&c.describe, &s.network);
            }
        }
    }
    crate::process::settle(file)
}

/// What the agent is told of a code tool whose code may speak to these hosts.
fn told_of_network(said: &str, hosts: &[String]) -> String {
    let hosts = hosts.join(", ");
    let has = format!("no network but these hosts: {hosts} (curl, git, pip and npm find the way by themselves; any other host is refused)");
    said.replacen("no network", &has, 1)
}

/// Whether the program has a tool that runs code.
pub fn offered(f: &crate::ast::File) -> bool {
    let is = |c: &ApiTool| NAMES.contains(&c.name.as_str());
    f.tools
        .iter()
        .filter(|e| e.builtin)
        .any(|e| e.contracts.iter().any(is))
}

/// The answer of one of the code tools, or None for a tool that is not one.
/// `root` is the program's directory, `writes` false in a test.
pub fn call(
    name: &str,
    args: &Value,
    reads: &Value,
    root: Option<&Path>,
    writes: bool,
    sandbox: Option<&Sandbox>,
) -> Option<Result<Value, String>> {
    let lang = match name {
        "run_python" => Lang::Python,
        "run_shell" => Lang::Shell,
        "run_js" => Lang::Js,
        _ => return None,
    };
    let code = args[lang.input()].as_str().unwrap_or("");
    Some((|| {
        let mut limits = Limits::default();
        if let Some(s) = sandbox {
            if let Some(ms) = s.timeout.as_deref().and_then(crate::expr::duration_ms) {
                limits.time = Duration::from_millis(ms as u64).min(MOST_TIME);
            }
            limits.memory = s.memory.unwrap_or(limits.memory);
            limits.file = s.file.unwrap_or(limits.file);
        }
        let own = args["folder"].as_str();
        let folder = match sandbox.and_then(|s| s.root.as_deref()) {
            None if own.is_some() => {
                return Err(format!(
                    "`{name}` is given a `folder`, and the program says no folder its code may work on: `sandbox {{ root: \"work\" }}`"
                ))
            }
            None => None,
            Some(_) if !writes => {
                return Err(format!(
                    "a test runs no code on the program's files: say what `{name}` answers (`tool {name} returns \"...\"`)"
                ))
            }
            // One of the folders inside it, for this run or this agent alone.
            Some(r) => match own {
                Some(f) if !Path::new(f).starts_with(r) => {
                    return Err(format!(
                        "`folder: \"{f}\"` is not inside `{r}`, the folder the program's code works on (`sandbox {{ root }}`)"
                    ))
                }
                own => Some(folder_of(root, own.unwrap_or(r), "sandbox", true)?),
            },
        };
        let way = sandbox
            .filter(|s| !s.network.is_empty())
            .map(|s| Way::new(&s.network, s.egress.clone(), !writes));
        let start = Start {
            limits,
            given: args,
            way: way.as_ref(),
        };
        let out = run_by(lang, code, reads, folder.as_deref(), start);
        if let Some(way) = way {
            REACHED.with(|r| *r.borrow_mut() = way.reached());
        }
        out
    })())
}

thread_local! {
    static REACHED: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(vec![]) };
}

/// The hosts the last piece of code this thread ran has spoken to, once: for
/// the record of its run.
pub fn reached() -> Vec<String> {
    REACHED.with(|r| std::mem::take(&mut *r.borrow_mut()))
}

/// The folder `sandbox { root }` names, made if it is not there: inside the
/// program's directory, reached through no link, and holding none of the
/// files an agent never writes.
///
/// `what` says so, and `makes` is whether one that is not there is made.
pub(crate) fn folder_of(
    root: Option<&Path>,
    given: &str,
    what: &str,
    makes: bool,
) -> Result<PathBuf, String> {
    let base = root.ok_or(
        "the code would run on the program's files, and there is no program's directory here",
    )?;
    if crate::machine::arguments_in(&serde_json::json!({ "args": [given] }), Some(base)).is_err() {
        return Err(format!(
            "`{what}`: \"{given}\" goes through a link or out of the program's directory"
        ));
    }
    let dir = base.join(given);
    if makes {
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("`{what}`: cannot make \"{given}\": {e}"))?;
    } else if !dir.is_dir() {
        return Err(format!(
            "`{what}`: there is no folder \"{given}\" in the program's directory"
        ));
    }
    let (dir_c, base_c) = (
        dir.real().map_err(|e| e.to_string())?,
        base.real().map_err(|e| e.to_string())?,
    );
    if dir_c == base_c || !dir_c.starts_with(&base_c) {
        return Err(format!(
            "`{what}`: \"{given}\" is not a folder inside the program's directory"
        ));
    }
    if let Some(kept) = holds_kept(&dir_c) {
        return Err(format!(
            "`{what}`: \"{given}\" holds `{kept}`, which no code of a model reaches: the program, its lock, its keys, its journals and `.git` stay outside the folder the code works on"
        ));
    }
    Ok(dir_c)
}

/// The first file under `dir` an agent never writes, if any. Looked for
/// without following links, among the first entries only: a folder too
/// large to look through is refused as if it held one. Its own `.git` is let
/// be: the code reads it and cannot write it (`confine`). A file of lines of
/// JSON is one of the project's, unless it is a journal.
fn holds_kept(dir: &Path) -> Option<String> {
    let mut left = 400_000usize;
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in entries.flatten() {
            if left == 0 {
                return Some("more than 400000 entries".into());
            }
            left -= 1;
            let p = e.path();
            let rel = p.strip_prefix(dir).unwrap_or(&p);
            if rel == Path::new(".git") && e.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            let lines = p.extension().is_some_and(|x| x == "jsonl");
            if crate::files::kept(rel) && (!lines || is_journal(&p)) {
                return Some(crate::real::shown(rel));
            }
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                todo.push(p);
            }
        }
    }
    None
}

/// Whether a file is the journal of a run, by its first line.
fn is_journal(p: &Path) -> bool {
    let mut start = vec![];
    let read = std::fs::File::open(p).and_then(|f| f.take(4096).read_to_end(&mut start));
    let start = String::from_utf8_lossy(&start);
    let has = |key: &str| start.contains(&format!("\"{key}\":"));
    // One that cannot be read is taken for one.
    read.is_err() || ["ts", "plan", "addr", "kind"].iter().all(|k| has(k))
}

/// The `.git`s under `dir`, but for the one it had: a repository the code
/// made, whose hooks and settings would run commands, outside the sandbox,
/// for whoever next uses git there. Each is taken away, and named.
fn unmake_repositories(dir: &Path, had: bool) -> Vec<String> {
    let (mut gone, mut todo) = (vec![], vec![dir.to_path_buf()]);
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            let folder = e.file_type().is_ok_and(|t| t.is_dir());
            let rel = p.strip_prefix(dir).unwrap_or(&p);
            let git = crate::files::kept(Path::new("a").join(e.file_name()).as_path())
                && e.file_name()
                    .to_string_lossy()
                    .trim_end_matches(['.', ' '])
                    .eq_ignore_ascii_case(".git");
            if !git {
                if folder {
                    todo.push(p);
                }
            } else if !(had && rel == Path::new(".git")) {
                let _ = match folder {
                    true => crate::durable::remove_dir_all(&p),
                    false => std::fs::remove_file(&p),
                };
                gone.push(crate::real::shown(rel));
            }
        }
    }
    gone
}

/// What a piece of code may take.
#[derive(Clone, Copy)]
pub struct Limits {
    pub time: Duration,
    /// Of memory, in bytes.
    pub memory: u64,
    /// Of one file it writes, in bytes.
    pub file: u64,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            time: LIMIT,
            memory: 2 << 30,
            file: 16 << 20,
        }
    }
}

/// The languages the sandbox runs.
#[derive(Clone, Copy, PartialEq)]
pub enum Lang {
    Python,
    Shell,
    Js,
}

impl Lang {
    fn input(self) -> &'static str {
        match self {
            Lang::Shell => "script",
            _ => "code",
        }
    }
    fn program(self) -> &'static str {
        match self {
            Lang::Python => "python3",
            Lang::Shell => "bash",
            Lang::Js => "node",
        }
    }
    fn what(self) -> &'static str {
        match self {
            Lang::Shell => "the script",
            _ => "the code",
        }
    }
}

/// What is put before the model's Python: `inputs` is what the task can
/// read, and the code is compiled under its own name, so a traceback points
/// at the model's own lines.
const PRELUDE_PY: &str = r#"import json, os, sys
_here = os.path.dirname(os.path.abspath(__file__))
with open(os.path.join(_here, "inputs.json"), encoding="utf-8") as f:
    inputs = json.load(f)
src = open(os.path.join(_here, "code.py"), encoding="utf-8").read()
import glob
sys.path.extend(os.path.abspath(p) for p in glob.glob(".venv/lib/python3*/site-packages"))
del glob
g = {"__name__": "__main__", "inputs": inputs}
del _here
exec(compile(src, "code.py", "exec"), g)
"#;

/// The same for JavaScript: `inputs` is a global, and the code is a module
/// of its own, so an error points at its own lines.
const PRELUDE_JS: &str = r#"const path = require("path");
globalThis.inputs = JSON.parse(require("fs").readFileSync(path.join(__dirname, "inputs.json"), "utf8"));
require(path.join(__dirname, "code.js"));
"#;

/// Runs `code` with `inputs`, and answers what it printed. A run that ends
/// badly is an error that holds the end of what it wrote on its error
/// output (a traceback), for the model to read and mend.
pub fn run_python(code: &str, inputs: &Value) -> Result<String, String> {
    run(Lang::Python, code, inputs, None, Limits::default())
}

/// Runs a bash script in the sandbox.
pub fn run_shell(script: &str, inputs: &Value) -> Result<String, String> {
    run(Lang::Shell, script, inputs, None, Limits::default())
}

/// Runs JavaScript with Node.js in the sandbox.
pub fn run_js(code: &str, inputs: &Value) -> Result<String, String> {
    run(Lang::Js, code, inputs, None, Limits::default())
}

/// Runs a piece of code in the sandbox: in a folder of its own, or in
/// `folder` (a folder of the program's, already checked) when one is given.
pub fn run(
    lang: Lang,
    code: &str,
    inputs: &Value,
    folder: Option<&Path>,
    limits: Limits,
) -> Result<String, String> {
    let start = Start {
        limits,
        given: &Value::Null,
        way: None,
    };
    let said = run_by(lang, code, inputs, folder, start)?;
    Ok(said.as_str().unwrap_or("").to_string())
}

/// How a piece of code is started: what it may take, what the program gives
/// it (`args`, `stdin`, `env`), and a way out to the hosts it names.
#[derive(Clone, Copy)]
struct Start<'a> {
    limits: Limits,
    given: &'a Value,
    way: Option<&'a Way>,
}

/// Runs it as `start` says, and answers what it printed, or all that came
/// back where the call is read as a `ProcessReply`.
fn run_by(
    lang: Lang,
    code: &str,
    inputs: &Value,
    folder: Option<&Path>,
    start: Start,
) -> Result<Value, String> {
    if code.trim().is_empty() {
        return Err(format!(
            "nothing was given: write {} to run in `{}`",
            lang.what(),
            lang.input()
        ));
    }
    // Refused before anything is written, the same on every machine that
    // cannot hold the code.
    available()?;
    clear_away();
    let own = std::env::temp_dir().join(format!("{OWN}{}-{}", std::process::id(), stamp()));
    std::fs::create_dir_all(&own).map_err(|e| format!("cannot make a folder to run in: {e}"))?;
    let had = folder.is_some_and(|f| f.join(".git").is_dir());
    let out = run_in(lang, &own, folder, code, inputs, start);
    let out = out.map_err(|why| why + &start.way.map(Way::note).unwrap_or_default());
    let _ = crate::durable::remove_dir_all(&own);
    let gone = folder.map_or(vec![], |f| unmake_repositories(f, had));
    if gone.is_empty() {
        return out;
    }
    let note = format!(
        "\n(taken away: {}. No git repository is made here: the program keeps its own.)",
        gone.iter()
            .map(|g| format!("`{g}`"))
            .collect::<Vec<_>>()
            .join(", ")
    );
    match out {
        Ok(Value::String(said)) => Ok(Value::String(said + &note)),
        Ok(mut all) => {
            let errors = all["errors"].as_str().unwrap_or("").to_string();
            all["errors"] = Value::String(errors + &note);
            Ok(all)
        }
        Err(why) => Err(why + &note),
    }
}

/// How the folder of a piece of code is called.
const OWN: &str = "leash-code-";

/// How the mark of a piece of code begins; the engine that runs it follows.
const MARK: &str = "code-";

/// This engine, as the mark of its code names it: its number, and when it
/// began, for a number is given again.
fn engine() -> String {
    let me = std::process::id();
    format!("{me}.{}", began(me).unwrap_or(0))
}

/// When a process began, as the kernel counts it: none when there is no such
/// process.
fn began(pid: u32) -> Option<u64> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // The name of the program stands in brackets, and may hold anything.
    let (_, rest) = stat.rsplit_once(')')?;
    rest.split_whitespace().nth(19)?.parse().ok()
}

/// The code of an engine that is gone, stopped: the run it was for is taken
/// up by another, which runs it again. Once in a process, before it runs
/// anything.
#[cfg(target_os = "linux")]
pub fn stop_left_running() {
    let Ok(all) = std::fs::read_dir("/proc") else {
        return;
    };
    // Numbers mean something among those that share them.
    let ours = std::fs::read_link("/proc/self/ns/pid").ok();
    for e in all.flatten() {
        let Some(pid) = (e.file_name().to_str()).and_then(|n| n.parse::<i32>().ok()) else {
            continue;
        };
        let Ok(env) = std::fs::read(e.path().join("environ")) else {
            continue;
        };
        let mark = format!("LEASH_CALL={MARK}");
        let mut vars = env.split(|b| *b == 0);
        let of = vars.find_map(|v| v.strip_prefix(mark.as_bytes()));
        let of = of.and_then(|v| std::str::from_utf8(v).ok()?.split('-').next());
        let Some((engine, start)) = of.and_then(|v| v.split_once('.')) else {
            continue;
        };
        let (Ok(engine), Ok(start)) = (engine.parse(), start.parse()) else {
            continue;
        };
        let here = std::fs::read_link(e.path().join("ns/pid")).ok();
        if here == ours && began(engine) != Some(start) {
            unsafe {
                libc::kill(pid, libc::SIGKILL);
            }
        }
    }
}
#[cfg(not(target_os = "linux"))]
pub fn stop_left_running() {}

/// The folders an engine left that was killed while its code ran: once in a
/// process, those no code can still be in.
fn clear_away() {
    static DONE: std::sync::Once = std::sync::Once::new();
    DONE.call_once(|| {
        stop_left_running();
        let Ok(all) = std::fs::read_dir(std::env::temp_dir()) else {
            return;
        };
        for e in all.flatten() {
            let ours = e.file_name().to_string_lossy().starts_with(OWN);
            // `metadata` of an entry follows no link.
            let old = |m: std::fs::Metadata| {
                m.is_dir()
                    && m.modified()
                        .is_ok_and(|t| t.elapsed().is_ok_and(|d| d > 6 * MOST_TIME))
            };
            if ours && e.metadata().is_ok_and(old) {
                let _ = crate::durable::remove_dir_all(&e.path());
            }
        }
    });
}

fn stamp() -> u128 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed) as u128;
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    t ^ (n << 64)
}

/// Whether code can run here at all, and if not, why: what a refusal says.
pub fn available() -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        if namespaces_work() {
            Ok(())
        } else {
            Err(NO_NAMESPACES.into())
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        Err(NOT_LINUX.into())
    }
}

#[cfg(target_os = "linux")]
const NO_NAMESPACES: &str = "this machine does not let the engine cut the code off from the network (no user and network namespaces): the code was not run";
#[cfg(not(target_os = "linux"))]
const NOT_LINUX: &str = "code runs only on Linux, where the engine can cut it off from the network: the code was not run";

fn run_in(
    lang: Lang,
    own: &Path,
    folder: Option<&Path>,
    code: &str,
    inputs: &Value,
    start: Start,
) -> Result<Value, String> {
    let Start { limits, given, way } = start;
    let all = crate::reply::wanted();
    let limit = limits.time;
    let inputs = if inputs.is_object() {
        inputs.clone()
    } else {
        serde_json::json!({})
    };
    let write = |name: &str, text: &str| {
        std::fs::write(own.join(name), text)
            .map_err(|e| format!("cannot write the code to run: {e}"))
    };
    write("inputs.json", &inputs.to_string())?;
    let program = which(lang.program()).ok_or_else(|| {
        format!(
            "{} is not on this machine: {} cannot run",
            lang.program(),
            lang.what()
        )
    })?;
    let mut cmd = Command::new(&program);
    match lang {
        Lang::Python => {
            write("code.py", code)?;
            write("run.py", PRELUDE_PY)?;
            cmd.arg("-I").arg(own.join("run.py"));
        }
        Lang::Shell => {
            write("script.sh", code)?;
            cmd.args(["--noprofile", "--norc"])
                .arg(own.join("script.sh"));
        }
        Lang::Js => {
            write("code.js", code)?;
            write("run.js", PRELUDE_JS)?;
            cmd.arg(own.join("run.js"));
        }
    }
    let with = given[crate::reply::ARGS].as_array().into_iter().flatten();
    for a in with.filter_map(Value::as_str) {
        if a.contains('\0') {
            return Err("`args`: one of them holds a zero byte".into());
        }
        cmd.arg(a);
    }
    let mark = format!("{MARK}{}-{}", engine(), stamp());
    cmd.current_dir(folder.unwrap_or(own))
        .env_clear()
        .env("PATH", "/usr/local/bin:/usr/bin:/bin")
        .env("HOME", own)
        .env("TMPDIR", own)
        .env("LANG", "C.UTF-8")
        .env("PYTHONIOENCODING", "utf-8")
        .env("PYTHONDONTWRITEBYTECODE", "1")
        // What git reads of the repository it reads without writing to it.
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_PAGER", "cat")
        .envs(crate::reply::variables(given)?)
        .env("LEASH_CALL", &mark)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    crate::reply::opens(&mut cmd, given);
    // Packages installed in the folder it starts in are found, as Python's
    // are (`PRELUDE_PY`).
    if let Some(folder) = folder {
        cmd.env("NODE_PATH", folder.join("node_modules"));
    }
    // Node may live outside the usual folders: its own folder is on the
    // path, so that `npx` and the like find it.
    if let Some(dir) = program
        .parent()
        .filter(|d| !d.starts_with("/usr") && !d.starts_with("/bin"))
    {
        cmd.env(
            "PATH",
            format!("{}:/usr/local/bin:/usr/bin:/bin", dir.display()),
        );
    }
    let mut writable = vec![own.to_path_buf()];
    writable.extend(folder.map(Path::to_path_buf));
    if let Some(way) = way {
        cmd.envs(way.variables());
    }
    let held = confine(&mut cmd, &writable, &program, folder, limits, way)?;
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("{} could not be started: {e}", lang.what()))?;
    crate::reply::feed(&mut child, given);
    // The way out is open while the code runs, and shut when this ends.
    let _open = match way {
        Some(way) => Some(held.open(way).inspect_err(|_| kill_group(&mut child))?),
        None => None,
    };
    let space = namespace_of(child.id());
    let mut so = child.stdout.take().unwrap();
    let mut se = child.stderr.take().unwrap();
    let whole = crate::amount::whole();
    let ro = std::thread::spawn(move || read_most(&mut so, whole));
    let re = std::thread::spawn(move || read_most(&mut se, all && whole));
    let began = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) if began.elapsed() >= limit => break None,
            // What only reads is waited for no more once its race is over.
            Ok(None) if crate::quiet::ended().is_some() => {
                let why = crate::quiet::ended().unwrap_or_default();
                stop_all(&mut child, &mark, space.as_deref());
                return Err(why);
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => {
                stop_all(&mut child, &mark, space.as_deref());
                return Err(format!("{} could not be followed: {e}", lang.what()));
            }
        }
    };
    // What it left running goes with it, so that nothing it began outlives
    // the call and its output pipes close.
    stop_all(&mut child, &mark, space.as_deref());
    let (out, more) = ro.join().unwrap_or_default();
    let (err, more_err) = re.join().unwrap_or_default();
    let Some(status) = status else {
        return Err(format!(
            "{} ran past its {} seconds and was stopped",
            lang.what(),
            limit.as_secs()
        ));
    };
    let too_much = whole && (more || all && more_err);
    if all && !too_much {
        return Ok(crate::reply::made(crate::reply::code(&status), &out, &err));
    }
    if !all && !status.success() {
        let why = match status.code() {
            Some(c) => format!("{} ended with {c}", lang.what()),
            None => format!(
                "{} was stopped by a limit (time, memory or file size)",
                lang.what()
            ),
        };
        let mut said = why;
        let tail = tail_of(&err, 2000);
        if !tail.trim().is_empty() {
            said.push_str(&format!(":\n{tail}"));
        }
        // A script's own output says how far it got.
        if lang == Lang::Shell && !out.trim().is_empty() {
            said.push_str(&format!("\n(what it printed)\n{}", tail_of(&out, 2000)));
        }
        return Err(said);
    }
    if too_much {
        return Err(crate::amount::too_much(
            &format!("{} printed", lang.what()),
            "print less, or write a file",
        ));
    }
    let mut answer = out;
    if lang == Lang::Shell && !err.trim().is_empty() {
        answer.push_str(&format!("\n(its error output)\n{}", tail_of(&err, 4000)));
    }
    if answer.trim().is_empty() {
        return Ok("(it printed nothing: print what you want to see)".into());
    }
    Ok(Value::String(answer))
}

/// Everything the code began, stopped: its group, whatever still carries
/// its mark, and whatever is still in its user namespace.
fn stop_all(child: &mut std::process::Child, mark: &str, space: Option<&str>) {
    kill_group(child);
    let _ = child.wait();
    crate::machine::stop_marked(mark);
    #[cfg(target_os = "linux")]
    if let Some(space) = space {
        stop_namespace(space);
    }
    #[cfg(not(target_os = "linux"))]
    let _ = space;
}

/// The user namespace a process is in, as the kernel names it.
fn namespace_of(pid: u32) -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        let mine = std::fs::read_link("/proc/self/ns/user").ok()?;
        let its = std::fs::read_link(format!("/proc/{pid}/ns/user")).ok()?;
        // Only one of its own: never the engine's.
        (its != mine).then(|| its.to_string_lossy().into_owned())
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = pid;
        None
    }
}

#[cfg(target_os = "linux")]
fn stop_namespace(space: &str) {
    for _ in 0..5 {
        let mut found = 0;
        let Ok(entries) = std::fs::read_dir("/proc") else {
            return;
        };
        for e in entries.flatten() {
            let Some(pid) = e.file_name().to_str().and_then(|n| n.parse::<i32>().ok()) else {
                continue;
            };
            if std::fs::read_link(e.path().join("ns/user"))
                .is_ok_and(|l| l.to_string_lossy() == space)
            {
                found += 1;
                unsafe {
                    libc::kill(pid, libc::SIGKILL);
                }
            }
        }
        if found == 0 {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// What it printed, and whether there was more than is read.
fn read_most(r: &mut impl Read, whole: bool) -> (String, bool) {
    let most = if whole { crate::amount::STEP } else { MOST };
    let (mut buf, mut more) = (Vec::new(), false);
    let mut chunk = [0u8; 8192];
    loop {
        match r.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let room = most - buf.len();
                buf.extend_from_slice(&chunk[..n.min(room)]);
                more |= n > room;
            }
        }
    }
    let mut s = String::from_utf8_lossy(&buf).into_owned();
    if more && !whole {
        s.push_str("\n(cut: it printed more than 64 KB)");
    }
    (s, more)
}

fn tail_of(s: &str, most: usize) -> String {
    if s.len() <= most {
        return s.to_string();
    }
    let mut i = s.len() - most;
    while !s.is_char_boundary(i) {
        i += 1;
    }
    format!("…{}", &s[i..])
}

/// Where a program is, looked for in the system's folders first, then on
/// the engine's own path.
pub fn which(name: &str) -> Option<PathBuf> {
    ["/usr/local/bin", "/usr/bin", "/bin", "/opt/homebrew/bin"]
        .iter()
        .map(|d| Path::new(d).join(name))
        .find(|p| p.is_file())
        .or_else(|| crate::started::on_path(name))
}

/// What must stay open until the code has started.
#[cfg(target_os = "linux")]
struct Held {
    _rules: Option<std::os::fd::OwnedFd>,
    /// The two ends its door is handed through: the engine's, and its own.
    ends: Option<(std::os::fd::OwnedFd, std::os::fd::OwnedFd)>,
}

/// The way out, open until it is dropped.
struct Open(std::sync::Arc<std::sync::atomic::AtomicBool>);

impl Drop for Open {
    fn drop(&mut self) {
        self.0.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

#[cfg(target_os = "linux")]
impl Held {
    fn open(self, way: &Way) -> Result<Open, String> {
        let no = |e| format!("the code's way to the network could not be opened: {e}");
        let (ours, _its) = self.ends.ok_or_else(|| no("it was not asked for".into()))?;
        let door = crate::way_out::door(ours).map_err(no)?;
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        way.serve(door, stop.clone());
        Ok(Open(stop))
    }
}

/// Puts the code in its sandbox: its own group, its own user and network
/// namespaces, limits, and, where the kernel has it, Landlock.
#[cfg(target_os = "linux")]
fn confine(
    cmd: &mut Command,
    writable: &[PathBuf],
    program: &Path,
    folder: Option<&Path>,
    limits: Limits,
    way: Option<&Way>,
) -> Result<Held, String> {
    use std::os::fd::AsRawFd;
    use std::os::unix::process::CommandExt;
    // Checked here, before anything is started: a machine that forbids
    // namespaces is told so once, in words, not with a failed child.
    if !namespaces_work() {
        return Err(NO_NAMESPACES.into());
    }
    let reads = way.map(Way::reads).unwrap_or_default();
    let rules = landlock::rules(writable, &reads, program)?;
    let ends = way.map(|_| crate::way_out::pair()).transpose()?;
    let to = ends.as_ref().map_or(-1, |(_, its)| its.as_raw_fd());
    if folder.is_some() && rules.is_none() {
        return Err("this machine's kernel cannot keep the code to the folder it is given (no Landlock, Linux 5.13 or later): the code was not run on the program's files".into());
    }
    let fd = rules.as_ref().map(|r| r.as_raw_fd()).unwrap_or(-1);
    // The project's history is there to be read. Landlock lets a folder be
    // written whole or not at all, so the kernel shows this one read-only.
    let still = match folder.map(|f| f.join(".git")).filter(|g| g.is_dir()) {
        Some(git) if !Still::works() => {
            return Err(format!(
            "this machine does not let the engine show the code {} read-only: the code was not run",
            git.display()
        ))
        }
        Some(git) => Some(Still::of(&git)?),
        None => None,
    };
    let cpu = limits.time.as_secs().clamp(10, MOST_TIME.as_secs());
    // Processes are counted for the user across the machine: as many again
    // as it has now, and a few hundred more, stops a fork bomb and nothing else.
    let procs = processes_of_user() + 256;
    unsafe {
        cmd.pre_exec(move || {
            // A group of its own, so that the time limit stops all it began.
            if libc::setpgid(0, 0) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            let mounts = still.as_ref().map_or(0, |_| libc::CLONE_NEWNS);
            if libc::unshare(libc::CLONE_NEWUSER | libc::CLONE_NEWNET | mounts) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            // It goes with the engine that runs it, were that one killed.
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0);
            if let Some(still) = &still {
                still.hold()?;
            }
            // Its loopback is its own: a server it starts is reached by it alone.
            crate::way_out::loopback_up();
            if to >= 0 {
                crate::way_out::hand_over(to)?;
            }
            let limit = |what, n: u64| {
                let r = libc::rlimit {
                    rlim_cur: n as libc::rlim_t,
                    rlim_max: n as libc::rlim_t,
                };
                libc::setrlimit(what, &r);
            };
            limit(libc::RLIMIT_CPU, cpu);
            limit(libc::RLIMIT_AS, limits.memory);
            limit(libc::RLIMIT_FSIZE, limits.file);
            limit(libc::RLIMIT_NOFILE, 256);
            limit(libc::RLIMIT_CORE, 0);
            limit(libc::RLIMIT_NPROC, procs);
            if fd >= 0 {
                if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                if libc::syscall(libc::SYS_landlock_restrict_self, fd, 0) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
            }
            Ok(())
        });
    }
    Ok(Held {
        _rules: rules,
        ends,
    })
}

/// A folder the code is shown read-only: mounted on itself, in a mount
/// namespace of the code's own. Made ready before the fork, so that the child
/// only asks the kernel.
#[cfg(target_os = "linux")]
struct Still {
    path: std::ffi::CString,
    /// What the file system it is on holds already: a mount made from it may
    /// not hold less.
    flags: libc::c_ulong,
}

/// `libc` has this one for glibc and not for musl, which the released archives
/// are built with. It is the kernel's own number, the same on both.
#[cfg(target_os = "linux")]
const ST_RELATIME: libc::c_ulong = 0x1000;

#[cfg(target_os = "linux")]
impl Still {
    fn of(dir: &Path) -> Result<Still, String> {
        let path = std::ffi::CString::new(dir.as_os_str().as_encoded_bytes())
            .map_err(|e| e.to_string())?;
        let mut fs: libc::statvfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::statvfs(path.as_ptr(), &mut fs) } != 0 {
            return Err(format!(
                "{}: {}",
                dir.display(),
                std::io::Error::last_os_error()
            ));
        }
        let mut flags = libc::MS_BIND | libc::MS_REMOUNT | libc::MS_RDONLY;
        for (has, keeps) in [
            (libc::ST_NOSUID, libc::MS_NOSUID),
            (libc::ST_NODEV, libc::MS_NODEV),
            (libc::ST_NOEXEC, libc::MS_NOEXEC),
            (libc::ST_NOATIME, libc::MS_NOATIME),
            (libc::ST_NODIRATIME, libc::MS_NODIRATIME),
            (ST_RELATIME, libc::MS_RELATIME),
        ] {
            if fs.f_flag & has != 0 {
                flags |= keeps;
            }
        }
        Ok(Still { path, flags })
    }

    /// In the child, after it has namespaces of its own.
    fn hold(&self) -> std::io::Result<()> {
        let at = self.path.as_ptr();
        let none = std::ptr::null();
        unsafe {
            if libc::mount(at, at, none, libc::MS_BIND, none.cast()) != 0
                || libc::mount(none, at, none, self.flags, none.cast()) != 0
            {
                return Err(std::io::Error::last_os_error());
            }
        }
        Ok(())
    }

    /// Whether this machine lets it, asked once of a folder made for it: one
    /// with a mount somewhere inside cannot be shown so (`/tmp`, where a
    /// container's files are kept there).
    fn works() -> bool {
        use std::os::unix::process::CommandExt;
        use std::sync::OnceLock;
        static OK: OnceLock<bool> = OnceLock::new();
        *OK.get_or_init(|| {
            let own = std::env::temp_dir().join(format!("leash-still-{}", std::process::id()));
            let _ = std::fs::create_dir(&own);
            let Ok(still) = Still::of(&own) else {
                return false;
            };
            let mut c = Command::new("/bin/true");
            c.stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            unsafe {
                c.pre_exec(move || {
                    let own = libc::CLONE_NEWUSER | libc::CLONE_NEWNET | libc::CLONE_NEWNS;
                    if libc::unshare(own) != 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    still.hold()
                });
            }
            let works = matches!(c.status(), Ok(s) if s.success());
            let _ = std::fs::remove_dir(&own);
            works
        })
    }
}

/// How many processes this user runs now.
#[cfg(target_os = "linux")]
fn processes_of_user() -> u64 {
    let me = unsafe { libc::getuid() };
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return 4096;
    };
    let mut n = 0;
    for e in entries.flatten() {
        if e.file_name()
            .to_str()
            .is_some_and(|s| s.parse::<u32>().is_ok())
        {
            use std::os::unix::fs::MetadataExt;
            if std::fs::metadata(e.path()).is_ok_and(|m| m.uid() == me) {
                n += 1;
            }
        }
    }
    n
}

#[cfg(target_os = "linux")]
fn namespaces_work() -> bool {
    use std::sync::OnceLock;
    static OK: OnceLock<bool> = OnceLock::new();
    *OK.get_or_init(|| {
        use std::os::unix::process::CommandExt;
        let mut c = Command::new("/bin/true");
        c.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        unsafe {
            c.pre_exec(|| {
                if libc::unshare(libc::CLONE_NEWUSER | libc::CLONE_NEWNET) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        matches!(c.status(), Ok(s) if s.success())
    })
}

#[cfg(not(target_os = "linux"))]
fn confine(
    _cmd: &mut Command,
    _writable: &[PathBuf],
    _program: &Path,
    _folder: Option<&Path>,
    _limits: Limits,
    _way: Option<&Way>,
) -> Result<Held, String> {
    Err(NOT_LINUX.into())
}

#[cfg(not(target_os = "linux"))]
struct Held;

#[cfg(not(target_os = "linux"))]
impl Held {
    fn open(self, _way: &Way) -> Result<Open, String> {
        Err(NOT_LINUX.into())
    }
}

#[cfg(unix)]
fn kill_group(child: &mut std::process::Child) {
    unsafe {
        libc::kill(-(child.id() as i32), libc::SIGKILL);
    }
    let _ = child.kill();
}

#[cfg(not(unix))]
fn kill_group(child: &mut std::process::Child) {
    let _ = child.kill();
}

/// Landlock, by its system calls: what the code may read, run and write.
/// The rules are made before the code is started; the child only applies
/// them, so nothing is allocated between fork and exec.
#[cfg(target_os = "linux")]
mod landlock {
    use crate::real::Real as _;
    use std::os::fd::{FromRawFd, OwnedFd};
    use std::path::{Path, PathBuf};

    const EXECUTE: u64 = 1 << 0;
    const WRITE_FILE: u64 = 1 << 1;
    const READ_FILE: u64 = 1 << 2;
    const READ_DIR: u64 = 1 << 3;
    const REFER: u64 = 1 << 13;
    const TRUNCATE: u64 = 1 << 14;
    const IOCTL_DEV: u64 = 1 << 15;
    /// The rights that apply to a file, not only to a folder.
    const ON_FILES: u64 = EXECUTE | WRITE_FILE | READ_FILE | TRUNCATE | IOCTL_DEV;
    const SCOPE_ABSTRACT_UNIX: u64 = 1 << 0;
    const SCOPE_SIGNAL: u64 = 1 << 1;

    #[repr(C)]
    struct RulesetAttr {
        fs: u64,
        net: u64,
        scoped: u64,
    }

    #[repr(C, packed)]
    struct PathBeneath {
        allowed: u64,
        parent_fd: i32,
    }

    /// The version of Landlock the kernel speaks; 0 without it.
    pub fn abi() -> i64 {
        let v = unsafe {
            libc::syscall(
                libc::SYS_landlock_create_ruleset,
                std::ptr::null::<RulesetAttr>(),
                0usize,
                1u32,
            )
        };
        v.max(0)
    }

    /// The folders of the system the code reads and runs from.
    const SYSTEM: [&str; 11] = [
        "/usr",
        "/bin",
        "/sbin",
        "/lib",
        "/lib32",
        "/lib64",
        "/libx32",
        "/opt",
        "/nix/store",
        "/proc",
        "/sys/devices/system/cpu",
    ];
    /// What of `/etc` a program reads to start and to tell the time.
    const ETC: [&str; 17] = [
        "/etc/ld.so.cache",
        "/etc/ld.so.conf",
        "/etc/ld.so.conf.d",
        "/etc/localtime",
        "/etc/timezone",
        "/etc/zoneinfo",
        "/etc/passwd",
        "/etc/group",
        "/etc/nsswitch.conf",
        "/etc/locale.alias",
        "/etc/mime.types",
        "/etc/os-release",
        "/etc/debian_version",
        "/etc/lsb-release",
        "/etc/redhat-release",
        "/etc/alternatives",
        "/etc/ssl/openssl.cnf",
    ];
    const DEVICES: [&str; 5] = [
        "/dev/null",
        "/dev/zero",
        "/dev/full",
        "/dev/random",
        "/dev/urandom",
    ];

    /// The rules, made: None where the kernel has no Landlock.
    pub fn rules(
        writable: &[PathBuf],
        reads: &[PathBuf],
        program: &Path,
    ) -> Result<Option<OwnedFd>, String> {
        let abi = abi();
        if abi < 1 {
            return Ok(None);
        }
        let mut handled = (1u64 << 13) - 1;
        if abi >= 2 {
            handled |= REFER;
        }
        if abi >= 3 {
            handled |= TRUNCATE;
        }
        if abi >= 5 {
            handled |= IOCTL_DEV;
        }
        let attr = RulesetAttr {
            fs: handled,
            net: 0,
            scoped: if abi >= 6 {
                SCOPE_SIGNAL | SCOPE_ABSTRACT_UNIX
            } else {
                0
            },
        };
        let size = match abi {
            1..=3 => 8,
            4 | 5 => 16,
            _ => 24,
        };
        let fd = unsafe {
            libc::syscall(
                libc::SYS_landlock_create_ruleset,
                &attr as *const RulesetAttr,
                size as usize,
                0u32,
            )
        };
        if fd < 0 {
            return Err(format!(
                "the engine could not make the rules that keep the code to its folder: {}",
                std::io::Error::last_os_error()
            ));
        }
        let set = unsafe { OwnedFd::from_raw_fd(fd as i32) };
        let read = EXECUTE | READ_FILE | READ_DIR;
        let add = |path: &Path, allowed: u64, needed: bool| -> Result<(), String> {
            let Ok(c) = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()) else {
                return Ok(());
            };
            let pfd = unsafe { libc::open(c.as_ptr(), libc::O_PATH | libc::O_CLOEXEC) };
            if pfd < 0 {
                return if needed {
                    Err(format!(
                        "cannot open {}: {}",
                        path.display(),
                        std::io::Error::last_os_error()
                    ))
                } else {
                    Ok(())
                };
            }
            let pfd = unsafe { OwnedFd::from_raw_fd(pfd) };
            let dir = std::fs::metadata(path).is_ok_and(|m| m.is_dir());
            let mut allowed = allowed & handled;
            if !dir {
                allowed &= ON_FILES;
            }
            let rule = PathBeneath {
                allowed,
                parent_fd: std::os::fd::AsRawFd::as_raw_fd(&pfd),
            };
            let r = unsafe {
                libc::syscall(
                    libc::SYS_landlock_add_rule,
                    std::os::fd::AsRawFd::as_raw_fd(&set),
                    1i32,
                    &rule as *const PathBeneath,
                    0u32,
                )
            };
            if r != 0 && needed {
                return Err(format!(
                    "cannot let the code reach {}: {}",
                    path.display(),
                    std::io::Error::last_os_error()
                ));
            }
            Ok(())
        };
        for p in SYSTEM.iter().chain(&ETC) {
            add(Path::new(p), read, false)?;
        }
        for p in reads {
            add(p, read, false)?;
        }
        for p in DEVICES {
            add(
                Path::new(p),
                READ_FILE | WRITE_FILE | TRUNCATE | IOCTL_DEV,
                false,
            )?;
        }
        // The program that runs the code, where it lives: node is often
        // in a folder of its own (`~/.nvm/versions/node/v22/bin/node`).
        if let Some(home) = program
            .real()
            .ok()
            .and_then(|p| p.parent().and_then(Path::parent).map(Path::to_path_buf))
        {
            if home != Path::new("/") {
                add(&home, read, false)?;
            }
        }
        for w in writable {
            add(w, handled, true)?;
        }
        Ok(Some(set))
    }
}

/// Whether the kernel can keep code to a folder (Landlock): what
/// `machine_info` says.
pub fn landlock_abi() -> i64 {
    #[cfg(target_os = "linux")]
    {
        landlock::abi()
    }
    #[cfg(not(target_os = "linux"))]
    {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn here() -> bool {
        available().is_ok()
    }

    #[test]
    fn it_prints_what_the_code_works_out_from_the_inputs() {
        if !here() {
            assert!(run_python("print(1)", &json!({})).is_err());
            return;
        }
        let out = run_python(
            "from datetime import date, timedelta\nd = date.fromisoformat(inputs['order'])\nprint(d + timedelta(days=inputs['days']))",
            &json!({"order": "2027-01-10", "days": 30}),
        )
        .unwrap();
        assert_eq!(out.trim(), "2027-02-09");
    }

    #[test]
    fn a_mistake_comes_back_with_its_traceback() {
        if !here() {
            return;
        }
        let err = run_python("x = 1\nprint(y)", &json!({})).unwrap_err();
        assert!(err.contains("ended with 1"), "{err}");
        assert!(
            err.contains("code.py\", line 2") && err.contains("NameError"),
            "{err}"
        );
    }

    #[test]
    fn it_has_no_network_and_no_environment() {
        if !here() {
            return;
        }
        let out = run_python(
            "import os, socket\nprint(sorted(k for k in os.environ if k not in ('PATH','HOME','TMPDIR','LANG','PYTHONIOENCODING','PYTHONDONTWRITEBYTECODE','LEASH_CALL','LC_CTYPE') and not k.startswith('GIT_')))\ntry:\n    socket.create_connection(('1.1.1.1', 80), timeout=2)\n    print('reached')\nexcept OSError as e:\n    print('no network')",
            &json!({}),
        )
        .unwrap();
        assert!(out.contains("[]"), "{out}");
        assert!(out.contains("no network"), "{out}");
    }

    #[test]
    fn it_is_stopped_at_its_limit_and_says_so_when_silent() {
        if !here() {
            return;
        }
        assert!(run_python("print()", &json!({}))
            .unwrap()
            .contains("printed nothing"));
        let err = run_python("while True: pass", &json!({})).unwrap_err();
        assert!(err.contains("stopped"), "{err}");
    }
}
