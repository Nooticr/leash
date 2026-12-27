//! The programs of the machine Leash runs on, as tools: `tools cli { allow:
//! [grep, ls, git] }`.
//!
//! Each program listed is a tool that takes a list of arguments and answers
//! what it printed. It is started directly, never through a shell, so that
//! an argument is an argument: `"; rm -rf ~"` is a file name `grep` will not
//! find, not a second command. Only the programs listed can be run, in the
//! directory the set names, and an argument that reaches outside it (an
//! absolute path, a `..`, even attached to an option as in `-C..` or
//! `--out=/x`) is refused before anything starts. That is a guard against
//! mistakes, not a sandbox: a program listed can do whatever its own
//! options let it do, so list only those you would let an agent use, and put
//! a person's yes on the ones that change things (`owner approves cli.git`).

use crate::ast::Endpoint;
use crate::quiet::Pulse;
use serde_json::{json, Value};
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// What a program may print before the rest is cut: an agent reads it all.
const MOST: usize = 100_000;

/// The arguments a call carries, refused if one reaches outside the set's
/// directory.
pub fn arguments(args: &Value) -> Result<Vec<String>, String> {
    arguments_in(args, None)
}

/// Whether a path written from `dir` goes through a link on the way: what
/// is checked as text must be what the program opens.
fn through_link(dir: &Path, given: &str) -> bool {
    let mut at = dir.to_path_buf();
    for part in Path::new(given).components() {
        if let std::path::Component::Normal(name) = part {
            at.push(name);
            match std::fs::symlink_metadata(&at) {
                Ok(m) if m.file_type().is_symlink() => return true,
                Ok(_) => {}
                Err(_) => return false,
            }
        }
    }
    false
}

/// Whether a `..` in it may name the folder above. Between two names it is a
/// range (`main..HEAD`, `v1...v2`) and names none.
fn climbs(a: &str) -> bool {
    a.match_indices("..").any(|(i, _)| {
        let after = a[i..].trim_start_matches('.').chars().next();
        let before = a[..i].trim_end_matches('.').chars().next_back();
        let name = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric());
        // `-C..`, `-C../x`: an option and its value, written together.
        !(name(after) && before.is_some_and(|c| c.is_alphanumeric() || "^~}".contains(c)))
    })
}

/// A whole path to something inside `dir`, as the path from it.
pub(crate) fn inside(dir: &Path, a: &str) -> Option<String> {
    let path = Path::new(a);
    if !path.is_absolute() || a.contains("..") {
        return None;
    }
    let whole = std::fs::canonicalize(dir).ok()?;
    let rest = path
        .strip_prefix(dir)
        .or_else(|_| path.strip_prefix(&whole));
    let rest = rest.ok()?.to_str()?;
    (!rest.is_empty()).then(|| format!("./{rest}"))
}

/// The arguments as they are, whatever they say (`paths: any`).
pub(crate) fn texts(args: &Value) -> Result<Vec<String>, String> {
    let list = args["args"]
        .as_array()
        .ok_or("`args` is a list of texts: [\"-n\", \"TODO\", \"src\"]")?;
    let text = |a: &Value| match a.as_str() {
        Some(a) if a.contains('\0') => Err("an argument holds no zero byte".to_string()),
        Some(a) => Ok(a.to_string()),
        None => Err(format!("{a} is not a text: every argument is one")),
    };
    list.iter().map(text).collect()
}

/// The same, and no argument names a path through a link of `dir`.
pub fn arguments_in(args: &Value, dir: Option<&Path>) -> Result<Vec<String>, String> {
    let list = args["args"]
        .as_array()
        .ok_or("`args` is a list of texts: [\"-n\", \"TODO\", \"src\"]")?;
    let mut out = vec![];
    for a in list {
        let Some(a) = a.as_str() else {
            return Err(format!("{a} is not a text: every argument is one"));
        };
        // A file the run was sent is known by its whole path: one inside the
        // directory is the same as the path from it.
        // So is one that stands after `=`, `:`, `@` or `,` (`video=@/…/a.mp4`).
        let after = |d: &Path| {
            a.match_indices(['=', ':', '@', ',']).find_map(|(i, _)| {
                let from = inside(d, &a[i + 1..])?;
                Some(format!("{}{from}", &a[..=i]))
            })
        };
        let from_here = dir.and_then(|d| inside(d, a).or_else(|| after(d)));
        let a = from_here.as_deref().unwrap_or(a);
        // Every place a path can start in an argument: the argument itself,
        // after `=`, `:`, `@` or `,`, and anywhere in a cluster of
        // one-letter options (`-C..`, `-o/x`, `-uo/x`).
        let mut starts: Vec<&str> = vec![a];
        // A web address (`curl http://host/path`) names no file: the `//`
        // after its scheme is not a path from the root. Only http and https:
        // `file:///etc` is a path all the same.
        let web = ["http://", "https://"]
            .iter()
            .find(|w| a.len() > w.len() && a[..w.len()].eq_ignore_ascii_case(w))
            .map(|w| w.len() - 3);
        for sep in ['=', ':', '@', ','] {
            starts.extend(
                a.match_indices(sep)
                    .filter(|(i, _)| Some(*i) != web)
                    .map(|(i, _)| &a[i + 1..]),
            );
        }
        if a.starts_with('-') && !a.starts_with("--") {
            starts.extend(a.char_indices().skip(1).map(|(i, _)| &a[i..]));
        }
        // `/* a remark */ SELECT 1` is a query, and no path.
        // `x=\$HOME`, `id=\d+`: a path begins so on Windows alone.
        let back = |s: &str| {
            let after = s.strip_prefix('\\');
            after.is_some_and(|r| cfg!(windows) || r.starts_with(['/', '\\', '~', '.']))
        };
        let rooted = |s: &&str| {
            s.starts_with('~') || back(s) || (s.starts_with('/') && !s.starts_with("/* "))
        };
        let outside = climbs(a) || a.contains('\0') || starts.iter().any(rooted);
        if outside {
            return Err(format!(
                "`{a}` reaches outside the directory these programs run in: use paths inside it, without `..` (`paths: any` in the `tools` set says that what its programs are given is no path)"
            ));
        }
        if let Some(dir) = dir {
            if starts.iter().any(|s| through_link(dir, s)) {
                return Err(format!(
                    "`{a}` goes through a link: these programs are given paths without one"
                ));
            }
        }
        out.push(a.to_string());
    }
    Ok(out)
}

/// Reads at most so many bytes, and lets the rest go by.
fn capped(mut from: impl Read, pulse: &Pulse, most: usize) -> (Vec<u8>, bool) {
    let (mut kept, mut more) = (vec![], false);
    let mut piece = [0u8; 16 * 1024];
    loop {
        match from.read(&mut piece) {
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Ok(0) | Err(_) => return (kept, more),
            Ok(n) => {
                pulse.beat();
                let room = most.saturating_sub(kept.len()).min(n);
                kept.extend_from_slice(&piece[..room]);
                more |= room < n;
            }
        }
    }
}

/// Every process that still carries this call's mark, stopped. A program
/// that leaves its group (`setsid`, a daemon) keeps the environment it was
/// started with, and the mark in it: on Linux the engine finds it by that
/// and stops it with the call. Only a program that clears its own
/// environment on purpose escapes this.
pub(crate) fn stop_marked(mark: &str) {
    #[cfg(target_os = "linux")]
    {
        let wanted = format!("LEASH_CALL={mark}");
        let me = std::process::id();
        // A process can start another while the first is being stopped:
        // look again until none is left, a few times at most.
        for _ in 0..5 {
            let mut found = 0;
            let Ok(entries) = std::fs::read_dir("/proc") else {
                return;
            };
            for e in entries.flatten() {
                let Some(pid) = e.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else {
                    continue;
                };
                if pid == me {
                    continue;
                }
                let Ok(env) = std::fs::read(e.path().join("environ")) else {
                    continue;
                };
                if env.split(|b| *b == 0).any(|v| v == wanted.as_bytes()) {
                    found += 1;
                    unsafe {
                        libc::kill(pid as i32, libc::SIGKILL);
                    }
                }
            }
            if found == 0 {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = mark;
}

/// Everything the program started, stopped: it and whatever it left behind.
pub(crate) fn stop_group(child: &mut std::process::Child) {
    #[cfg(unix)]
    unsafe {
        // The child leads a group of its own: the whole group goes.
        libc::kill(-(child.id() as i32), libc::SIGKILL);
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// A program of the set, ready to start: its arguments checked, in the
/// set's directory, in a group of its own, with only what it needs of the
/// engine's environment and a mark of its own that whatever it starts
/// inherits. Answers the command and the mark.
pub(crate) fn command(
    dir: &Path,
    program: &str,
    args: &Value,
    key: &str,
    set: &Endpoint,
) -> Result<(Command, String), String> {
    let argv = match set.any_path {
        true => texts(args)?,
        false => arguments_in(args, Some(dir))?,
    };
    let mut cmd = Command::new(program);
    cmd.args(&argv)
        .current_dir(dir)
        .env_clear()
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    crate::reply::opens(&mut cmd, args);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    // What a program needs to find others and speak, and what the program
    // names (`env: [GITHUB_READ_TOKEN]`); nothing else of the engine's own
    // environment, its keys least of all.
    let basic = ["PATH", "HOME", "LANG", "TERM", "TMPDIR"];
    for name in basic.into_iter().chain(set.env.iter().map(String::as_str)) {
        if let Ok(v) = std::env::var(name) {
            cmd.env(name, v);
        }
    }
    for h in &set.env_set {
        let missing = || {
            let var = h.var.as_deref().unwrap_or(&h.name);
            format!(
                "`{program}`: `{var}` is not set here (`env` of `tools {}`)",
                set.name
            )
        };
        cmd.env(&h.name, h.value().ok_or_else(missing)?);
    }
    // What this call gives it, with the values.
    cmd.envs(crate::reply::variables(args)?);
    cmd.env("LEASH_CALL_KEY", key);
    // This call's own mark, unique to it, which whatever it starts inherits.
    static CALLS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let mark = format!(
        "{}-{}",
        std::process::id(),
        CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    cmd.env("LEASH_CALL", &mark);
    Ok((cmd, mark))
}

/// Why a program did not start: the machine says "not found" of the folder it
/// was to run in as of the program.
pub(crate) fn not_started(dir: &Path, program: &str, e: &std::io::Error) -> String {
    if !dir.is_dir() {
        return format!(
            "`{program}` could not be started: the folder it runs in (`root`), {}, is not there: make it first (`call make_dir(path: ...)`)",
            dir.display()
        );
    }
    format!("`{program}` could not be started: {e}")
}

/// What a program that hands its work to a service leaves behind when it is
/// stopped: the service does not hear of it.
fn goes_on(program: &str) -> &'static str {
    let name = Path::new(program).file_name().and_then(|n| n.to_str());
    match name.unwrap_or(program) {
        "docker" | "podman" | "nerdctl" => {
            ". A container it began is no program of its own, and goes on: give it a name (`--name job-7`) and stop it by that name where the call fails"
        }
        "kubectl" | "systemctl" | "systemd-run" | "ssh" | "oc" => {
            ". What it asked another machine or a service to begin goes on there"
        }
        _ => "",
    }
}

/// Runs one program, waits for it at most `limit`, and answers what it
/// printed.
pub fn run(
    dir: &Path,
    program: &str,
    args: &Value,
    limit: Duration,
    key: &str,
    set: &Endpoint,
) -> Result<Value, String> {
    let (mut cmd, mark) = command(dir, program, args, key, set)?;
    let child = cmd.spawn().map_err(|e| not_started(dir, program, &e))?;
    let what = Awaited {
        program,
        limit,
        with: "with the programs it had started",
        after: goes_on(program),
        // What it left running in the background is part of the call: it goes
        // with it, and the output pipes close, a program that left the group
        // included.
        stop: &|child, _| {
            stop_group(child);
            stop_marked(&mark);
        },
    };
    what.ends(child, args)?.answers(program, args)
}

/// A program that was started, as it is waited for.
pub(crate) struct Awaited<'a> {
    pub program: &'a str,
    pub limit: Duration,
    /// What is stopped beside it.
    pub with: &'a str,
    /// What is said of one that was stopped, at the end.
    pub after: &'a str,
    /// Stops it, and whatever it left: `true` where it has not ended.
    pub stop: &'a dyn Fn(&mut std::process::Child, bool),
}

/// How a program ended, and what it printed.
pub(crate) struct Ended {
    /// None: by a signal.
    pub code: Option<i64>,
    /// The same as a shell counts it: a signal is 128 and its number.
    pub counted: i64,
    pub stdout: String,
    pub stderr: String,
}

impl Awaited<'_> {
    pub(crate) fn ends(
        &self,
        mut child: std::process::Child,
        args: &Value,
    ) -> Result<Ended, String> {
        let (program, limit) = (self.program, self.limit);
        crate::reply::feed(&mut child, args);
        let all = crate::reply::wanted();
        let out = child.stdout.take().unwrap();
        let err = child.stderr.take().unwrap();
        // Read on threads that report back, so that output held open by
        // something the group kill could not reach does not hold the call.
        let (to_out, read_out) = std::sync::mpsc::channel();
        let (to_err, read_err) = std::sync::mpsc::channel();
        let quiet = crate::quiet::limit();
        let limit = crate::quiet::at_most(limit);
        let pulse = Pulse::new();
        let whole = crate::amount::whole();
        let most = if whole { crate::amount::STEP } else { MOST * 4 };
        for (from, to) in [
            (Box::new(out) as Box<dyn Read + Send>, to_out),
            (Box::new(err), to_err),
        ] {
            let pulse = pulse.clone();
            std::thread::spawn(move || to.send(capped(from, &pulse, most)));
        }
        let began = Instant::now();
        let (with, after) = (self.with, self.after);
        let status = loop {
            if let Some(s) = child.try_wait().map_err(|e| e.to_string())? {
                break s;
            }
            let why = if let Some(q) = quiet.filter(|q| pulse.silent() >= *q) {
                format!("`{program}` was stopped, {with}: {}", crate::quiet::said(q))
            } else if let Some(why) = crate::quiet::ended() {
                format!("`{program}` was stopped, {with}: {why}")
            } else if began.elapsed() > limit {
                format!(
                    "`{program}` did not finish within {}s and was stopped, {with}",
                    limit.as_secs()
                )
            } else {
                std::thread::sleep(Duration::from_millis(20));
                continue;
            };
            (self.stop)(&mut child, true);
            return Err(format!("{why}{after}"));
        };
        (self.stop)(&mut child, false);
        let text = |(b, more): (Vec<u8>, bool)| {
            let t = String::from_utf8_lossy(&b).to_string();
            if !whole && (more || t.chars().count() > MOST) {
                let kept: String = t.chars().take(MOST).collect();
                format!("{kept}\n… (cut: more than {MOST} characters)")
            } else {
                t
            }
        };
        // The pipes close once the group is gone; one that stays open was
        // handed to a program that left the group and cleared its environment,
        // which the engine cannot find: the call ends at its time all the same.
        let wait = limit
            .saturating_sub(began.elapsed())
            .max(Duration::from_secs(1));
        let held = format!(
            "`{program}` left a program running outside its group that holds its output: the call is ended, that program is not stopped"
        );
        let first = read_out.recv_timeout(wait).map_err(|_| held.clone())?;
        let second = read_err
            .recv_timeout(Duration::from_secs(1))
            .map_err(|_| held)?;
        if whole && (first.1 || all && second.1) {
            return Err(crate::amount::too_much(
                &format!("`{program}` printed"),
                "have it write a file, or print less",
            ));
        }
        Ok(Ended {
            code: status.code().map(i64::from),
            counted: crate::reply::code(&status),
            stdout: text(first),
            stderr: text(second),
        })
    }
}

impl Ended {
    /// What the call answers. Ending with code 1 and nothing on its error
    /// output is an answer (`grep` that finds nothing); any other error, or a
    /// death by a signal, is a failure.
    pub(crate) fn answers(self, program: &str, args: &Value) -> Result<Value, String> {
        let Ended {
            code,
            counted,
            stdout,
            stderr,
        } = self;
        if crate::reply::wanted() {
            return Ok(crate::reply::made(counted, &stdout, &stderr));
        }
        // `diff`, a linter and a test runner end with 1 to say what they found, and
        // print it; `grep` says so of having found nothing. Any other that ends with
        // 1 and prints nothing has said no (`test -f`, `false`, a script's `exit 1`).
        let found = !stdout.trim().is_empty() || finds(program, args);
        if code == Some(0) || (code == Some(1) && stderr.trim().is_empty() && found) {
            return Ok(json!(stdout));
        }
        let end = |text: &str| -> String {
            let all: Vec<char> = text.trim().chars().collect();
            all[all.len().saturating_sub(2000)..].iter().collect()
        };
        // Why it failed is not always where errors go: `curl --fail-with-body`
        // prints what the service answered.
        let (tail, printed) = (end(&stderr), end(&stdout));
        Err(format!(
            "`{program}` ended with {}{}",
            match code {
                Some(c) => format!("code {c}"),
                None => "a signal".to_string(),
            },
            match (tail.is_empty(), stdout.trim().is_empty()) {
                (true, true) => " and printed nothing".to_string(),
                (true, false) => format!(", and printed: {printed}"),
                (false, true) => format!(": {tail}"),
                (false, false) => format!(": {tail}\nit printed: {printed}"),
            }
        ))
    }
}

/// Whether a program looks for something, and ends with 1 where there is none.
fn finds(program: &str, args: &Value) -> bool {
    let name = std::path::Path::new(program).file_stem();
    let name = name.and_then(|n| n.to_str()).unwrap_or(program);
    match name {
        "git" => args["args"]
            .as_array()
            .is_some_and(|l| l.contains(&json!("grep"))),
        _ => matches!(
            name,
            "grep" | "egrep" | "fgrep" | "zgrep" | "rg" | "ag" | "ack" | "pgrep" | "pidof"
        ),
    }
}

/// Whether a program can be found on this machine.
pub fn found(program: &str) -> bool {
    // On Windows a program is a file with an ending the system runs.
    let names: Vec<String> = if cfg!(windows) && std::path::Path::new(program).extension().is_none()
    {
        ["exe", "cmd", "bat"]
            .iter()
            .map(|e| format!("{program}.{e}"))
            .collect()
    } else {
        vec![program.to_string()]
    };
    std::env::var_os("PATH").is_some_and(|paths| {
        std::env::split_paths(&paths).any(|d| names.iter().any(|n| d.join(n).is_file()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_web_address_is_not_a_path_but_a_file_address_is() {
        let ok = |a: &str| arguments(&json!({"args": [a]})).is_ok();
        assert!(ok("http://127.0.0.1:18801/companies/GB/09876543"));
        assert!(ok("HTTPS://example.org/a?b=c"));
        assert!(!ok("file:///etc/passwd"));
        assert!(!ok("http://example.org/../x"));
        assert!(!ok("--output=/etc/x"));
        assert!(!ok("/etc/passwd"));
    }

    /// A backslash begins a path on Windows, and before a `/` that it hides.
    #[test]
    #[cfg(not(windows))]
    fn a_backslash_before_a_word_is_not_a_path() {
        let ok = |a: &str| arguments(&json!({"args": [a]})).is_ok();
        for a in [r"x=\$HOME; echo ok", r"id=\d+", r"\bword\b"] {
            assert!(ok(a), "{a}");
        }
        for a in [r"x=\/etc/passwd", r"\\host\share", r"f=\~/x"] {
            assert!(!ok(a), "{a}");
        }
    }

    /// Two dots between two names are a range, of versions; dots that climb
    /// out of a folder are refused wherever they stand.
    #[test]
    fn a_range_of_versions_is_not_a_path() {
        let ok = |a: &str| arguments(&json!({"args": [a]})).is_ok();
        for a in [
            "main..HEAD",
            "v1.0...v2.0",
            "/* a remark */ SELECT 1",
            "a..b",
        ] {
            assert!(ok(a), "{a}");
        }
        for a in [
            "..",
            "../up",
            "x/..",
            "x/../y",
            "-C..",
            "-C../x",
            "--out=..",
            "a..b/../c",
            "..b",
            "a..",
        ] {
            assert!(!ok(a), "{a}");
        }
    }
}
