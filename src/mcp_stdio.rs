//! MCP servers that run as a program of this machine (`command: "uvx"`),
//! spoken to over their standard input and output: one JSON-RPC message a
//! line, as the protocol's stdio transport says.
//!
//! The program is started directly, never through a shell, in the folder
//! the set names, with an environment of its own: the few variables any
//! program needs (`PATH`, `HOME`, `LANG`, `TERM`, `TMPDIR`), the machine's
//! proxy and certificates, and the ones the set names in `env: [...]`.
//! Nothing else of the machine's environment (its keys above all) reaches it. It is started once, at the first call, and
//! kept for every later one; it is stopped when the run is over.

use serde_json::{json, Value};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The variables of the machine every program is given.
const BASIC: [&str; 5] = ["PATH", "HOME", "LANG", "TERM", "TMPDIR"];

/// How this machine reaches the network: its proxy and the certificates it
/// trusts. A package runner (`npx`, `uvx`) fetches the server through them,
/// so they are given too; they say where to go, not who goes. A proxy
/// address that carries a password is passed as it is: the machine's to set.
const NETWORK: [&str; 16] = [
    "HTTPS_PROXY",
    "https_proxy",
    "HTTP_PROXY",
    "http_proxy",
    "NO_PROXY",
    "no_proxy",
    "ALL_PROXY",
    "all_proxy",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "NODE_EXTRA_CA_CERTS",
    "REQUESTS_CA_BUNDLE",
    "CURL_CA_BUNDLE",
    "PIP_CERT",
    "UV_NATIVE_TLS",
    "npm_config_https_proxy",
];

/// The longest line read from a server: an answer past it is cut off.
const LONGEST: usize = 8 << 20;

/// One server, started and greeted.
pub struct Server {
    child: Child,
    stdin: ChildStdin,
    lines: Receiver<String>,
    /// The last lines it wrote to its standard error: what it says when it
    /// fails.
    said: Arc<Mutex<VecDeque<String>>>,
    /// Told when its standard error has ended, so a failure after it
    /// stopped quotes all it said.
    drained: Receiver<()>,
    next_id: u64,
    what: String,
}

/// Whether a name is that of a program found on the way (`PATH`), and not
/// a path: a set names the program, the machine says where it is.
pub fn bare(command: &str) -> bool {
    !command.is_empty()
        && !command.contains(['/', '\\'])
        && !command.starts_with('.')
        && !command.contains(char::is_whitespace)
}

impl Server {
    /// Starts the program in `dir` and greets it.
    pub fn start(
        set: &str,
        command: &str,
        args: &[String],
        env: &[String],
        dir: &Path,
        limit: Duration,
    ) -> Result<Server, String> {
        let what = format!("tools `{set}` (`{command}`)");
        if !bare(command) {
            return Err(format!(
                "{what}: `command` names a program found on the PATH, not a path"
            ));
        }
        if !crate::machine::found(command) {
            return Err(format!(
                "{what}: there is no program `{command}` on this machine's PATH"
            ));
        }
        let mut cmd = Command::new(command);
        cmd.args(args)
            .current_dir(dir)
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for name in BASIC
            .iter()
            .chain(NETWORK.iter())
            .map(|s| s.to_string())
            .chain(env.iter().cloned())
        {
            if let Ok(v) = std::env::var(&name) {
                cmd.env(&name, v);
            }
        }
        // Its own process group: stopping it stops what it started.
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("{what}: could not start it: {e}"))?;
        let stdin = child.stdin.take().ok_or("no standard input")?;
        let stdout = child.stdout.take().ok_or("no standard output")?;
        let stderr = child.stderr.take().ok_or("no standard error")?;
        let (tx, lines) = channel();
        std::thread::spawn(move || {
            let mut r = BufReader::new(stdout);
            loop {
                let mut line = String::new();
                match std::io::Read::take(&mut r, LONGEST as u64).read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        if tx.send(line).is_err() {
                            break;
                        }
                    }
                }
            }
        });
        let said: Arc<Mutex<VecDeque<String>>> = Default::default();
        let keep = said.clone();
        let (drained_tx, drained) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                let mut k = keep.lock().unwrap();
                if k.len() == 20 {
                    k.pop_front();
                }
                k.push_back(line.chars().take(400).collect());
            }
            let _ = drained_tx.send(());
        });
        let mut s = Server {
            child,
            stdin,
            lines,
            said,
            drained,
            next_id: 0,
            what,
        };
        s.request(
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {},
                   "clientInfo": {"name": "leash", "version": env!("CARGO_PKG_VERSION")}}),
            limit,
        )?;
        s.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))?;
        Ok(s)
    }

    fn send(&mut self, v: &Value) -> Result<(), String> {
        let mut line = v.to_string();
        line.push('\n');
        self.stdin
            .write_all(line.as_bytes())
            .and_then(|_| self.stdin.flush())
            .map_err(|e| self.failed(&format!("could not write to it ({e})")))
    }

    /// What went wrong, with the last words of its standard error.
    fn failed(&mut self, how: &str) -> String {
        let ended = match self.child.try_wait() {
            Ok(Some(st)) => {
                // It has stopped, so its last words are on their way to the
                // reader: on a busy machine they had not arrived yet, and the
                // reason it gave was missing from the failure. Bounded, since
                // a child it started can hold its standard error open.
                let _ = self.drained.recv_timeout(Duration::from_millis(500));
                format!(" It stopped ({st}).")
            }
            _ => String::new(),
        };
        let said = self
            .said
            .lock()
            .map(|s| s.iter().cloned().collect::<Vec<_>>().join("\n    "))
            .unwrap_or_default();
        let said = if said.is_empty() {
            String::new()
        } else {
            format!("\n  it said:\n    {said}")
        };
        format!("{}: {how}.{ended}{said}", self.what)
    }

    /// Whether the program is still running.
    pub fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// One request, and its answer: the `result`, or the error it gave.
    pub fn request(
        &mut self,
        method: &str,
        params: Value,
        limit: Duration,
    ) -> Result<Value, String> {
        self.next_id += 1;
        let id = self.next_id;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
        let until = Instant::now() + limit;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let line = match self.lines.recv_timeout(left) {
                Ok(l) => l,
                Err(RecvTimeoutError::Timeout) => {
                    return Err(self.failed(&format!(
                        "no answer to `{method}` within {}s",
                        limit.as_secs()
                    )))
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(
                        self.failed(&format!("it closed its output before answering `{method}`"))
                    )
                }
            };
            let Ok(v) = serde_json::from_str::<Value>(line.trim()) else {
                // A line that is not a message (a server printing its banner
                // to the wrong stream) is passed over.
                continue;
            };
            // A request of the server's own (it asks for the roots, or
            // samples): answered that this client does not do it.
            if v.get("method").is_some() {
                if let Some(rid) = v.get("id") {
                    let _ = self.send(&json!({"jsonrpc": "2.0", "id": rid,
                        "error": {"code": -32601, "message": "not supported by this client"}}));
                }
                continue;
            }
            if v.get("id").and_then(Value::as_u64) != Some(id) {
                continue;
            }
            if let Some(e) = v.get("error") {
                return Err(format!(
                    "{}: {}",
                    self.what,
                    e["message"].as_str().unwrap_or("error")
                ));
            }
            return Ok(v["result"].clone());
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            let pid = self.child.id() as i32;
            // SAFETY: a signal sent to the group this server leads.
            unsafe {
                libc::kill(-pid, libc::SIGTERM);
            }
            let until = Instant::now() + Duration::from_millis(500);
            while Instant::now() < until {
                if matches!(self.child.try_wait(), Ok(Some(_))) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            unsafe {
                libc::kill(-pid, libc::SIGKILL);
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The servers a run started, by set: shared by its forks, stopped with the
/// last of them.
pub type Servers = Arc<Mutex<std::collections::HashMap<String, Arc<Mutex<Server>>>>>;
