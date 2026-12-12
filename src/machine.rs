//! The programs of the machine Spina runs on, as tools: `tools cli { allow:
//! [grep, ls, git] }`.
//!
//! Each program listed is a tool that takes a list of arguments and answers
//! what it printed. It is started directly, never through a shell, so that
//! an argument is an argument: `"; rm -rf ~"` is a file name `grep` will not
//! find, not a second command. Only the programs listed can be run, in the
//! directory the set names, and an argument that reaches outside it (an
//! absolute path, a `..`) is refused before anything starts. That is a guard
//! against mistakes, not a sandbox: a program listed can do whatever its own
//! options let it do, so list only those you would let an agent use, and put
//! a person's yes on the ones that change things (`owner approves cli.git`).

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
    let list = args["args"]
        .as_array()
        .ok_or("`args` is a list of texts: [\"-n\", \"TODO\", \"src\"]")?;
    let mut out = vec![];
    for a in list {
        let Some(a) = a.as_str() else {
            return Err(format!("{a} is not a text: every argument is one"));
        };
        let outside = a.starts_with('/')
            || a.starts_with('~')
            || a.starts_with('\\')
            || a.contains("=/")
            || a.contains("=~")
            || a.contains('\0')
            || a.split(['/', '\\', '=']).any(|part| part == "..");
        if outside {
            return Err(format!(
                "`{a}` reaches outside the directory these programs run in: use paths inside it, without `..`"
            ));
        }
        out.push(a.to_string());
    }
    Ok(out)
}

/// Runs one program, waits for it at most `limit`, and answers what it
/// printed. A program that ends with an error and says so on its error
/// output has failed; one that ends with an error and says nothing (`grep`
/// that finds nothing) has answered.
pub fn run(
    dir: &Path,
    program: &str,
    args: &Value,
    limit: Duration,
    key: &str,
) -> Result<Value, String> {
    let argv = arguments(args)?;
    let mut cmd = Command::new(program);
    cmd.args(&argv)
        .current_dir(dir)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // What a program needs to find others and speak; nothing else of the
    // engine's own environment, its keys least of all.
    for name in ["PATH", "HOME", "LANG", "TERM", "TMPDIR"] {
        if let Ok(v) = std::env::var(name) {
            cmd.env(name, v);
        }
    }
    cmd.env("SPINA_CALL_KEY", key);
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("`{program}` could not be started: {e}"))?;
    let mut out = child.stdout.take().unwrap();
    let mut err = child.stderr.take().unwrap();
    let read_out = std::thread::spawn(move || {
        let mut b = vec![];
        let _ = out.read_to_end(&mut b);
        b
    });
    let read_err = std::thread::spawn(move || {
        let mut b = vec![];
        let _ = err.read_to_end(&mut b);
        b
    });
    let began = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait().map_err(|e| e.to_string())? {
            break s;
        }
        if began.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!(
                "`{program}` did not finish within {}s and was stopped",
                limit.as_secs()
            ));
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let text = |b: Vec<u8>| {
        let t = String::from_utf8_lossy(&b).to_string();
        if t.chars().count() > MOST {
            let kept: String = t.chars().take(MOST).collect();
            format!("{kept}\n… (cut: more than {MOST} characters)")
        } else {
            t
        }
    };
    let (stdout, stderr) = (
        text(read_out.join().unwrap_or_default()),
        text(read_err.join().unwrap_or_default()),
    );
    if status.success() || stderr.trim().is_empty() {
        return Ok(json!(stdout));
    }
    let tail: String = {
        let all: Vec<char> = stderr.trim().chars().collect();
        all[all.len().saturating_sub(2000)..].iter().collect()
    };
    Err(format!(
        "`{program}` ended with {}: {tail}",
        match status.code() {
            Some(c) => format!("code {c}"),
            None => "a signal".to_string(),
        }
    ))
}

/// Whether a program can be found on this machine.
pub fn found(program: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|paths| std::env::split_paths(&paths).any(|d| d.join(program).is_file()))
}
