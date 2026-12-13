//! Code the model writes, run by the engine: `use tools { run_python }`.
//!
//! A model that works a date out in its head, or a sum, or the gap between
//! two prices, gets it wrong often enough to matter, and a check that
//! refuses numbers no source gives refuses it whether it is right or not.
//! With this tool it writes the few lines of Python that work it out, the
//! engine runs them, and what they print is the answer the model reads. The
//! task's values are there to read, under `inputs`, as they are.
//!
//! The code runs in a folder of its own that is removed afterwards, with no
//! network (a network namespace of its own), none of the engine's
//! environment, a time limit, and limits on memory, processor time, file
//! size and open files. Where a namespace cannot be made (not Linux, or a
//! machine that forbids them) the call is refused and says why: it does not
//! run with less.

use serde_json::Value;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Wall time for one run.
pub const LIMIT: Duration = Duration::from_secs(15);
/// What is read of what it prints, each stream.
const MOST: usize = 64 * 1024;

/// What is put before the model's code: `inputs` is what the task can read,
/// and the code is compiled under its own name, so a traceback points at
/// the model's own lines.
const PRELUDE: &str = r#"import json, sys
with open("inputs.json", encoding="utf-8") as f:
    inputs = json.load(f)
src = open("code.py", encoding="utf-8").read()
g = {"__name__": "__main__", "inputs": inputs}
exec(compile(src, "code.py", "exec"), g)
"#;

/// Runs `code` with `inputs`, and answers what it printed. A run that ends
/// badly is an error that holds the end of what it wrote on its error
/// output (a traceback), for the model to read and mend.
pub fn run_python(code: &str, inputs: &Value) -> Result<String, String> {
    if code.trim().is_empty() {
        return Err("no code was given: write the Python to run in `code`".into());
    }
    let dir = std::env::temp_dir().join(format!(
        "spina-code-{}-{}",
        std::process::id(),
        crate::code::stamp()
    ));
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot make a folder to run in: {e}"))?;
    let out = run_in(&dir, code, inputs);
    let _ = std::fs::remove_dir_all(&dir);
    out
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

fn run_in(dir: &Path, code: &str, inputs: &Value) -> Result<String, String> {
    let inputs = if inputs.is_object() {
        inputs.clone()
    } else {
        serde_json::json!({})
    };
    std::fs::write(dir.join("inputs.json"), inputs.to_string())
        .and_then(|_| std::fs::write(dir.join("code.py"), code))
        .and_then(|_| std::fs::write(dir.join("run.py"), PRELUDE))
        .map_err(|e| format!("cannot write the code to run: {e}"))?;
    let python = which("python3").ok_or("python3 is not on this machine: the code cannot run")?;
    let mut cmd = Command::new(&python);
    cmd.arg("-I")
        .arg("run.py")
        .current_dir(dir)
        .env_clear()
        .env("PATH", "/usr/local/bin:/usr/bin:/bin")
        .env("HOME", dir)
        .env("TMPDIR", dir)
        .env("LANG", "C.UTF-8")
        .env("PYTHONIOENCODING", "utf-8")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    confine(&mut cmd)?;
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("the code could not be started: {e}"))?;
    let mut so = child.stdout.take().unwrap();
    let mut se = child.stderr.take().unwrap();
    let ro = std::thread::spawn(move || read_most(&mut so));
    let re = std::thread::spawn(move || read_most(&mut se));
    let began = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) if began.elapsed() >= LIMIT => {
                kill_group(&mut child);
                let _ = child.wait();
                break None;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => return Err(format!("the code could not be followed: {e}")),
        }
    };
    let out = ro.join().unwrap_or_default();
    let err = re.join().unwrap_or_default();
    let Some(status) = status else {
        return Err(format!(
            "the code ran past its {} seconds and was stopped",
            LIMIT.as_secs()
        ));
    };
    if !status.success() {
        let tail = tail_of(&err, 2000);
        let why = match status.code() {
            Some(c) => format!("the code ended with {c}"),
            None => "the code was stopped by a limit (time, memory or file size)".to_string(),
        };
        return Err(if tail.trim().is_empty() {
            why
        } else {
            format!("{why}:\n{tail}")
        });
    }
    if out.trim().is_empty() {
        return Ok("(it printed nothing: print what you want to see)".into());
    }
    Ok(out)
}

fn read_most(r: &mut impl Read) -> String {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        match r.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if buf.len() < MOST {
                    let room = MOST - buf.len();
                    buf.extend_from_slice(&chunk[..n.min(room)]);
                }
            }
        }
    }
    let mut s = String::from_utf8_lossy(&buf).into_owned();
    if buf.len() >= MOST {
        s.push_str("\n(cut: it printed more than 64 KB)");
    }
    s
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

fn which(name: &str) -> Option<std::path::PathBuf> {
    for d in ["/usr/local/bin", "/usr/bin", "/bin", "/opt/homebrew/bin"] {
        let p = Path::new(d).join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join(name))
        .find(|p| p.is_file())
}

#[cfg(target_os = "linux")]
fn confine(cmd: &mut Command) -> Result<(), String> {
    use std::os::unix::process::CommandExt;
    // Checked here, before anything is started: a machine that forbids
    // namespaces is told so once, in words, not with a failed child.
    if !namespaces_work() {
        return Err(
            "this machine does not let the engine cut the code off from the network (no user and network namespaces): the code was not run"
                .into(),
        );
    }
    unsafe {
        cmd.pre_exec(|| {
            // A group of its own, so that the time limit stops all it began.
            if libc::setpgid(0, 0) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            if libc::unshare(libc::CLONE_NEWUSER | libc::CLONE_NEWNET) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            let limit = |what, n: u64| {
                let r = libc::rlimit {
                    rlim_cur: n as libc::rlim_t,
                    rlim_max: n as libc::rlim_t,
                };
                libc::setrlimit(what, &r);
            };
            limit(libc::RLIMIT_CPU, 10);
            limit(libc::RLIMIT_AS, 2 << 30);
            limit(libc::RLIMIT_FSIZE, 16 << 20);
            limit(libc::RLIMIT_NOFILE, 256);
            limit(libc::RLIMIT_CORE, 0);
            Ok(())
        });
    }
    Ok(())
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
fn confine(_cmd: &mut Command) -> Result<(), String> {
    Err("the code tool runs only on Linux, where the engine can cut the code off from the network: the code was not run".into())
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn it_prints_what_the_code_works_out_from_the_inputs() {
        let out = run_python(
            "from datetime import date, timedelta\nd = date.fromisoformat(inputs['order'])\nprint(d + timedelta(days=inputs['days']))",
            &json!({"order": "2027-01-10", "days": 30}),
        )
        .unwrap();
        assert_eq!(out.trim(), "2027-02-09");
    }

    #[test]
    fn a_mistake_comes_back_with_its_traceback() {
        let err = run_python("x = 1\nprint(y)", &json!({})).unwrap_err();
        assert!(err.contains("ended with 1"), "{err}");
        assert!(
            err.contains("code.py\", line 2") && err.contains("NameError"),
            "{err}"
        );
    }

    #[test]
    fn it_has_no_network_and_no_environment() {
        let out = run_python(
            "import os, socket\nprint(sorted(k for k in os.environ if k not in ('PATH','HOME','TMPDIR','LANG','PYTHONIOENCODING','LC_CTYPE')))\ntry:\n    socket.create_connection(('1.1.1.1', 80), timeout=2)\n    print('reached')\nexcept OSError as e:\n    print('no network')",
            &json!({}),
        )
        .unwrap();
        assert!(out.contains("[]"), "{out}");
        assert!(out.contains("no network"), "{out}");
    }

    #[test]
    fn it_is_stopped_at_its_limit_and_says_so_when_silent() {
        assert!(run_python("print()", &json!({}))
            .unwrap()
            .contains("printed nothing"));
        let err = run_python("while True: pass", &json!({})).unwrap_err();
        assert!(err.contains("stopped"), "{err}");
    }
}
