//! Programs that keep running while the agent works: `use tools {
//! start_process, process_output, wait_process, stop_process }`, for the
//! programs a `tools cli { allow: [...] }` set lists. A dev server is
//! started, its log is read as it grows, and it is stopped; whatever is
//! still running when the run's play ends is stopped then, with all it began.
//!
//! And what an agent asks of the machine before it runs anything: `which`
//! (is a program here?) and `machine_info` (which system, how many
//! processors, how much memory). Nothing of a person's or of the engine's:
//! no names, no environment, no keys.

use crate::ast::{ApiTool, Endpoint, File, Policy, Type};
use crate::contained::{Boxes, Inside, Of};
use serde_json::{json, Value};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type Entry = (&'static str, &'static str, Vec<(&'static str, Type)>, Type);

/// The processes' tools, answered by a host that runs things for real.
pub const HOSTED: [&str; 4] = [
    "start_process",
    "process_output",
    "wait_process",
    "stop_process",
];

/// At most this many run at once in one run.
const MOST_RUNNING: usize = 8;
/// What is kept of a process's output: the last of it.
const KEEP: usize = 1 << 20;
/// What one `process_output` answers at most.
const MOST_READ: usize = 100_000;
/// The longest one `wait_process` waits.
const MOST_WAIT: u64 = 600;

pub fn entries() -> Vec<Entry> {
    let text = || Type::Text;
    vec![
        (
            "start_process",
            "Start a program of this machine that keeps running while you work, like a development server or a watcher: the program is one the program lists for you (in a `tools` set with `allow`), started directly with these arguments (no shell), in that set's directory. Answers its id, like \"p1\": read what it prints with process_output, wait for it with wait_process, stop it with stop_process. Every process still running is stopped when the run ends.",
            vec![("program", text()), ("args", Type::List(Box::new(Type::Text)))],
            Type::Text,
        ),
        (
            "process_output",
            "Read what a process you started has printed (its output and its error output, as they came), from `since` (a count of bytes the last answer gave you; leave it out or give 0 for all that is kept). The last line says whether it is still running and the `since` to give next time.",
            vec![("id", text()), ("since", Type::Int)],
            Type::Text,
        ),
        (
            "wait_process",
            "Wait for a process you started to end, at most `seconds` (up to 600). Answers how it ended, or that it is still running, and the end of what it printed.",
            vec![("id", text()), ("seconds", Type::Int)],
            Type::Text,
        ),
        (
            "stop_process",
            "Stop a process you started, with everything it started. Answers how it ended and the end of what it printed.",
            vec![("id", text())],
            Type::Text,
        ),
        (
            "which",
            "Whether a program is on this machine, by its name (like \"git\" or \"node\"): answers where it is, or that it is not there. Finding it does not mean you may run it.",
            vec![("program", text())],
            Type::Text,
        ),
        (
            "machine_info",
            "What this machine is: its system and architecture, how many processors and how much memory it has, and which kinds of code can run here (Python, shell, JavaScript) in the sandbox.",
            vec![],
            Type::Text,
        ),
    ]
}

/// Starting a program acts; `since` may be left out.
pub fn refine(c: &mut ApiTool) {
    match c.name.as_str() {
        "start_process" => c.acts = true,
        "process_output" => c.optional = vec!["since".into()],
        _ => {}
    }
}

/// A program a rule holds (`owner approves cli.npm`, `limit tool_call
/// cli.* to 5`) is not started with `start_process` past that rule: the
/// policy must say as much of `leash.start_process`.
pub fn settle(file: &File) -> Vec<String> {
    let asked = file
        .tools
        .iter()
        .any(|e| e.builtin && e.names.iter().any(|n| n == "start_process"));
    if !asked {
        return vec![];
    }
    let patterns: Vec<(&str, usize)> = file
        .policy
        .iter()
        .filter_map(|p| match p {
            Policy::Approve(pat, _, _, line) => Some((pat.as_str(), *line)),
            Policy::LimitCalls(pat, _, line) => Some((pat.as_str(), *line)),
            _ => None,
        })
        .collect();
    let programs: Vec<String> = file
        .tools
        .iter()
        .filter(|e| e.cli)
        .flat_map(|e| e.names.iter().map(move |n| format!("{}.{n}", e.name)))
        .collect();
    let covered = patterns
        .iter()
        .any(|(p, _)| crate::ast::tool_matches(p, "leash.start_process"));
    if covered {
        return vec![];
    }
    patterns
        .iter()
        .find_map(|(p, line)| {
            programs
                .iter()
                .find(|full| crate::ast::tool_matches(p, full))
                .map(|full| {
                    format!(
                        "line {line}: the policy holds `{full}`, and `start_process` would start it past that rule: hold `leash.start_process` too (`{}`)",
                        p.replacen(full.as_str(), "leash.start_process", 1)
                    )
                })
        })
        .into_iter()
        .collect()
}

/// `which` and `machine_info`, answered here and the same in a test.
pub fn call(name: &str, args: &Value) -> Option<Result<Value, String>> {
    Some(match name {
        "which" => {
            let p = args["program"].as_str().unwrap_or("").trim();
            if p.is_empty() || p.contains(['/', '\\']) || p.starts_with('.') {
                Err("give a program's name, like \"git\", not a path".into())
            } else {
                Ok(json!(match crate::code::which(p) {
                    Some(at) => format!("`{p}` is at {}", at.display()),
                    None => format!("`{p}` is not on this machine"),
                }))
            }
        }
        "machine_info" => Ok(json!(machine_info())),
        _ => return None,
    })
}

fn machine_info() -> String {
    let cpus = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);
    let mut lines = vec![
        format!("system: {}", std::env::consts::OS),
        format!("architecture: {}", std::env::consts::ARCH),
        format!("processors: {cpus}"),
    ];
    #[cfg(target_os = "linux")]
    {
        if let Ok(v) = std::fs::read_to_string("/proc/sys/kernel/osrelease") {
            lines.push(format!("kernel: Linux {}", v.trim()));
        }
        if let Ok(m) = std::fs::read_to_string("/proc/meminfo") {
            let kb = |key: &str| {
                m.lines()
                    .find(|l| l.starts_with(key))
                    .and_then(|l| l.split_whitespace().nth(1))
                    .and_then(|n| n.parse::<u64>().ok())
            };
            if let (Some(total), Some(free)) = (kb("MemTotal:"), kb("MemAvailable:")) {
                lines.push(format!(
                    "memory: {} MB, {} MB free",
                    total / 1024,
                    free / 1024
                ));
            }
        }
    }
    let can = crate::code::available();
    let has = |p: &str| crate::code::which(p).is_some();
    let langs: Vec<&str> = [
        ("python3", "run_python"),
        ("bash", "run_shell"),
        ("node", "run_js"),
    ]
    .iter()
    .filter(|(p, _)| has(p))
    .map(|(_, t)| *t)
    .collect();
    lines.push(match can {
        Ok(()) => format!(
            "code in the sandbox: {}{}",
            if langs.is_empty() {
                "none".to_string()
            } else {
                langs.join(", ")
            },
            if crate::code::landlock_abi() > 0 {
                ", kept to its folder"
            } else {
                ", not kept to its folder (no Landlock)"
            }
        ),
        Err(why) => format!("code in the sandbox: none ({why})"),
    });
    lines.join("\n")
}

/// The directory a `tools cli` set runs its programs in: its `root`, inside
/// the program's directory, reached through no link.
pub fn set_dir(base: Option<&Path>, ep: &Endpoint) -> Result<PathBuf, String> {
    let base = base.map(Path::to_path_buf).unwrap_or_default();
    let root = ep.root.as_deref().unwrap_or(".");
    if crate::machine::arguments_in(&json!({ "args": [root] }), Some(&base)).is_err() {
        return Err(format!(
            "`tools {}`: its `root` goes through a link; give a folder of the program's directory",
            ep.name
        ));
    }
    Ok(base.join(root))
}

/// What a process printed, the last `KEEP` bytes of it.
#[derive(Default)]
struct Log {
    bytes: Vec<u8>,
    /// How many bytes came before the first one kept.
    start: usize,
    /// How many of its outputs are still open.
    open: usize,
}

impl Log {
    fn total(&self) -> usize {
        self.start + self.bytes.len()
    }
    fn push(&mut self, b: &[u8]) {
        self.bytes.extend_from_slice(b);
        if self.bytes.len() > KEEP {
            let drop = self.bytes.len() - KEEP;
            self.bytes.drain(..drop);
            self.start += drop;
        }
    }
    fn tail(&self, most: usize) -> String {
        let from = self.bytes.len().saturating_sub(most);
        String::from_utf8_lossy(&self.bytes[from..]).into_owned()
    }
}

struct Proc {
    id: String,
    shown: String,
    child: Child,
    mark: String,
    /// Its container.
    inside: Option<Inside>,
    log: Arc<Mutex<Log>>,
    began: Instant,
    ended: Option<String>,
}

impl Proc {
    /// How it stands: None while it runs, or how it ended.
    fn poll(&mut self) -> Option<String> {
        if self.ended.is_none() {
            if let Ok(Some(s)) = self.child.try_wait() {
                self.ended = Some(match s.code() {
                    Some(c) => format!("ended with code {c}"),
                    None => "ended by a signal".to_string(),
                });
                // What it left behind goes with it.
                self.stop_rest();
                self.drain();
            }
        }
        self.ended.clone()
    }

    /// What it printed before it ended is read to the end: its outputs
    /// close once it and all it began are gone (a second at most).
    fn drain(&self) {
        let began = Instant::now();
        while self.log.lock().unwrap_or_else(|e| e.into_inner()).open > 0
            && began.elapsed() < Duration::from_secs(1)
        {
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn stop_rest(&mut self) {
        #[cfg(unix)]
        unsafe {
            libc::kill(-(self.child.id() as i32), libc::SIGKILL);
        }
        match &self.inside {
            Some(i) => i.gone(),
            None => crate::machine::stop_marked(&self.mark),
        }
    }

    /// Stopped: asked first (TERM), then made (KILL), with all it began.
    fn stop(&mut self) {
        if self.poll().is_some() {
            return;
        }
        if let Some(i) = &self.inside {
            i.stop(true);
        } else {
            #[cfg(unix)]
            unsafe {
                libc::kill(-(self.child.id() as i32), libc::SIGTERM);
            }
        }
        let asked = Instant::now();
        while asked.elapsed() < Duration::from_secs(3) {
            if let Ok(Some(_)) = self.child.try_wait() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        crate::machine::stop_group(&mut self.child);
        match &self.inside {
            Some(i) => i.gone(),
            None => crate::machine::stop_marked(&self.mark),
        }
        self.drain();
        self.ended = Some("was stopped".into());
    }

    fn state(&mut self) -> String {
        let secs = self.began.elapsed().as_secs();
        match self.poll() {
            None => format!("`{}` ({}) is running, for {secs}s", self.shown, self.id),
            Some(how) => format!("`{}` ({}) {how}", self.shown, self.id),
        }
    }
}

/// The processes one run started. Every one still running is stopped when
/// the last holder lets go: when the run's play ends.
#[derive(Default)]
pub struct Processes {
    procs: Mutex<Vec<Proc>>,
    next: std::sync::atomic::AtomicU64,
}

impl Drop for Processes {
    fn drop(&mut self) {
        if let Ok(procs) = self.procs.get_mut() {
            for p in procs.iter_mut() {
                if p.inside.is_some() {
                    p.stop();
                    continue;
                }
                if p.poll().is_none() {
                    crate::machine::stop_group(&mut p.child);
                }
                crate::machine::stop_marked(&p.mark);
            }
        }
    }
}

impl Processes {
    pub fn new() -> Arc<Processes> {
        Arc::new(Processes::default())
    }

    /// Every process still running, stopped now.
    pub fn stop_all(&self) {
        let mut procs = self.procs.lock().unwrap_or_else(|e| e.into_inner());
        for p in procs.iter_mut() {
            p.stop();
        }
    }

    /// How many are running now.
    pub fn running(&self) -> usize {
        let mut procs = self.procs.lock().unwrap_or_else(|e| e.into_inner());
        procs
            .iter_mut()
            .map(|p| p.poll())
            .filter(Option::is_none)
            .count()
    }

    /// One of the processes' tools, or None for a tool that is not one.
    pub fn call(
        &self,
        name: &str,
        args: &Value,
        file: &File,
        key: &str,
        boxes: (&Boxes, &Of),
    ) -> Option<Result<Value, String>> {
        if !HOSTED.contains(&name) {
            return None;
        }
        Some(match name {
            "start_process" => self.start(args, file, key, boxes).map(Value::String),
            _ => self.about(name, args).map(Value::String),
        })
    }

    fn start(
        &self,
        args: &Value,
        file: &File,
        key: &str,
        (boxes, of): (&Boxes, &Of),
    ) -> Result<String, String> {
        let program = args["program"].as_str().unwrap_or("").trim();
        let sets: Vec<&Endpoint> = file.tools.iter().filter(|e| e.cli).collect();
        // By its own name, or the one its tool has (`redis_cli`).
        let holds = |e: &&&Endpoint| {
            let mut names = e.names.iter();
            names.any(|n| n == program || e.remote_name(n) == program)
        };
        let Some(set) = sets.iter().find(holds) else {
            let listed: Vec<&str> = sets
                .iter()
                .flat_map(|e| e.names.iter().map(|n| e.remote_name(n)))
                .collect();
            return Err(if listed.is_empty() {
                "the program lists no programs of the machine (`tools cli { allow: [...] }`): nothing can be started".to_string()
            } else {
                format!(
                    "`{program}` is not one of the programs listed for you: {}",
                    listed.join(", ")
                )
            });
        };
        if self.running() >= MOST_RUNNING {
            return Err(format!(
                "{MOST_RUNNING} processes are running already: stop one first"
            ));
        }
        let base = file.root.as_deref();
        let (mut child, mark, inside) = match &set.image {
            Some(img) => {
                let its = set.names.iter().find(|n| *n == program);
                let its = its.map_or(Some(program), |n| set.program(n));
                let (mut cmd, inside) = boxes.command(set, img, base, its, args, key, of, true)?;
                let child =
                    (cmd.spawn()).map_err(|e| format!("no container could be begun: {e}"))?;
                (child, String::new(), Some(inside))
            }
            None => {
                let program = set.remote_name(program);
                let dir = set_dir(base, set)?;
                let (mut cmd, mark) = crate::machine::command(&dir, program, args, key, set)?;
                let child = cmd
                    .spawn()
                    .map_err(|e| crate::machine::not_started(&dir, program, &e))?;
                (child, mark, None)
            }
        };
        let program = set.remote_name(program);
        let log = Arc::new(Mutex::new(Log {
            open: 2,
            ..Default::default()
        }));
        for out in [
            child
                .stdout
                .take()
                .map(|o| Box::new(o) as Box<dyn std::io::Read + Send>),
            child
                .stderr
                .take()
                .map(|e| Box::new(e) as Box<dyn std::io::Read + Send>),
        ]
        .into_iter()
        .flatten()
        {
            let log = log.clone();
            std::thread::spawn(move || {
                let mut out = out;
                let mut chunk = [0u8; 8192];
                loop {
                    match out.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => log
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .push(&chunk[..n]),
                    }
                }
                log.lock().unwrap_or_else(|e| e.into_inner()).open -= 1;
            });
        }
        let n = self.next.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        let id = format!("p{n}");
        let shown = std::iter::once(program.to_string())
            .chain(
                args["args"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|a| a.as_str().map(str::to_string)),
            )
            .collect::<Vec<_>>()
            .join(" ");
        self.procs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(Proc {
                id: id.clone(),
                shown,
                child,
                mark,
                inside,
                log,
                began: Instant::now(),
                ended: None,
            });
        Ok(id)
    }

    fn about(&self, name: &str, args: &Value) -> Result<String, String> {
        let id = args["id"].as_str().unwrap_or("").trim().to_string();
        let find = |procs: &mut Vec<Proc>| -> Result<usize, String> {
            procs.iter().position(|p| p.id == id).ok_or_else(|| {
                let ids: Vec<&str> = procs.iter().map(|p| p.id.as_str()).collect();
                format!(
                    "no process `{id}` in this run{}",
                    if ids.is_empty() {
                        String::new()
                    } else {
                        format!(": there are {}", ids.join(", "))
                    }
                )
            })
        };
        match name {
            "process_output" => {
                let mut procs = self.procs.lock().unwrap_or_else(|e| e.into_inner());
                let i = find(&mut procs)?;
                let p = &mut procs[i];
                let since = args["since"].as_i64().unwrap_or(0).max(0) as usize;
                let state = p.state();
                let log = p.log.lock().unwrap_or_else(|e| e.into_inner());
                let total = log.total();
                let mut out = String::new();
                let from = since.max(log.start).min(total);
                if since < log.start {
                    out.push_str(&format!(
                        "(the first {} bytes are no longer kept)\n",
                        log.start
                    ));
                }
                let to = (from + MOST_READ).min(total);
                out.push_str(&String::from_utf8_lossy(
                    &log.bytes[from - log.start..to - log.start],
                ));
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
                out.push_str(&format!(
                    "[{state}; {total} bytes so far: next time give since: {to}]"
                ));
                Ok(out)
            }
            "wait_process" => {
                let secs = args["seconds"]
                    .as_i64()
                    .unwrap_or(0)
                    .clamp(0, MOST_WAIT as i64) as u64;
                let began = Instant::now();
                loop {
                    {
                        let mut procs = self.procs.lock().unwrap_or_else(|e| e.into_inner());
                        let i = find(&mut procs)?;
                        let p = &mut procs[i];
                        let ended = p.poll().is_some();
                        if ended || began.elapsed() >= Duration::from_secs(secs) {
                            let state = p.state();
                            let tail = p.log.lock().unwrap_or_else(|e| e.into_inner()).tail(4000);
                            return Ok(format!(
                                "{state}{}\n{tail}",
                                if ended {
                                    ""
                                } else {
                                    " (it was not waited for longer)"
                                }
                            ));
                        }
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
            _ => {
                let mut procs = self.procs.lock().unwrap_or_else(|e| e.into_inner());
                let i = find(&mut procs)?;
                let p = &mut procs[i];
                p.stop();
                let state = p.state();
                let tail = p.log.lock().unwrap_or_else(|e| e.into_inner()).tail(4000);
                Ok(format!("{state}\n{tail}"))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_log_keeps_its_last_bytes_and_counts_them_all() {
        let mut l = Log::default();
        l.push(&vec![b'a'; KEEP]);
        l.push(b"bc");
        assert_eq!(l.total(), KEEP + 2);
        assert_eq!(l.start, 2);
        assert!(l.tail(2) == "bc");
    }
}
