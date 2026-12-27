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

use crate::mcp::Speaks;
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

/// How long a server is given to say what it is. One that does not know the
/// question may say nothing; one that is slow to start answers it later.
const TOLD: Duration = Duration::from_secs(5);

/// The servers that turned out to be of those that are greeted, by how they
/// are started: this process does not ask them again what they are.
static GREETED: Mutex<std::collections::BTreeSet<String>> =
    Mutex::new(std::collections::BTreeSet::new());

/// Why no answer came.
enum Missed {
    /// Not yet, within the time given.
    Late,
    /// Not a word for as long as the program allows.
    Quiet(Duration),
    /// Never: it closed its output.
    Gone,
}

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
    /// It keeps nothing between two requests: each says what a greeting
    /// would have (`mcp.rs`).
    alone: bool,
    speaks: Speaks,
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
    /// Starts the program in `dir`, asks it what it is and greets it if it
    /// is of those that are greeted. One that stops at a question it does
    /// not know is started again, and only greeted.
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        set: &str,
        command: &str,
        args: &[String],
        env: &[String],
        set_env: &[crate::ast::Header],
        speaks: &Speaks,
        dir: &Path,
        limit: Duration,
    ) -> Result<Server, String> {
        let launch = || {
            let mut s = Self::launch(set, command, args, env, set_env, dir)?;
            s.speaks = speaks.clone();
            Ok::<_, String>(s)
        };
        let mut s = launch()?;
        // Told in which version, it is not asked.
        match speaks.known() {
            Some(true) => {
                s.alone = true;
                return Ok(s);
            }
            Some(false) => return s.greet(None, limit),
            None => {}
        }
        let name = std::iter::once(command)
            .chain(args.iter().map(String::as_str))
            .collect::<Vec<_>>()
            .join("\0");
        let greeted = || {
            if let Ok(mut g) = GREETED.lock() {
                g.insert(name.clone());
            }
        };
        if GREETED.lock().is_ok_and(|g| g.contains(&name)) {
            if let Ok(s) = s.greet(None, limit) {
                return Ok(s);
            }
            // It is another program by now: ask it.
            s = launch()?;
        }
        let asked = s
            .ask("server/discover", speaks.alone(json!({})))
            .map(|id| s.told(&[id], Instant::now() + limit.min(TOLD), None));
        match asked {
            Ok(Ok((_, v))) => match crate::mcp::stands(&v) {
                Ok(true) => {
                    s.alone = true;
                    Ok(s)
                }
                Ok(false) => s.greet(None, limit).inspect(|_| greeted()),
                Err(m) => Err(format!("{}: {m}", s.what)),
            },
            Ok(Err(Missed::Late)) => {
                let asked = s.next_id;
                s.greet(Some(asked), limit).inspect(|s| {
                    if !s.alone {
                        greeted()
                    }
                })
            }
            Ok(Err(Missed::Gone | Missed::Quiet(_))) | Err(_) => {
                launch()?.greet(None, limit).inspect(|_| greeted())
            }
        }
    }

    /// The greeting of the versions that have one. `asked`: the question of
    /// what it is, when it is still open. A server that was only slow, and
    /// knows no greeting, answers it now.
    fn greet(mut self, asked: Option<u64>, limit: Duration) -> Result<Server, String> {
        let hello = self.ask("initialize", self.speaks.greeting())?;
        let ids: Vec<u64> = asked.into_iter().chain([hello]).collect();
        let until = Instant::now() + limit;
        let mut stands = Ok(false);
        loop {
            let (id, v) = self
                .told(&ids, until, None)
                .map_err(|m| self.missed(m, "initialize", limit))?;
            if id != hello {
                stands = crate::mcp::stands(&v);
                continue;
            }
            if self.speaks.protocol.is_some() {
                let held = self.speaks.held(&v);
                held.map_err(|m| format!("{}: {m}", self.what))?;
            }
            let Some(e) = v.get("error") else {
                self.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))?;
                return Ok(self);
            };
            if stands != Ok(true) {
                stands = crate::mcp::stands(&v);
            }
            return match stands {
                Ok(true) => {
                    self.alone = true;
                    Ok(self)
                }
                Ok(false) => Err(format!(
                    "{}: {}",
                    self.what,
                    e["message"].as_str().unwrap_or("error")
                )),
                Err(m) => Err(format!("{}: {m}", self.what)),
            };
        }
    }

    fn launch(
        set: &str,
        command: &str,
        args: &[String],
        env: &[String],
        set_env: &[crate::ast::Header],
        dir: &Path,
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
        for h in set_env {
            let missing = || {
                format!(
                    "{what}: `{}` is not set here (`env`)",
                    h.var.as_deref().unwrap_or(&h.name)
                )
            };
            cmd.env(&h.name, h.value().ok_or_else(missing)?);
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
        Ok(Server {
            child,
            stdin,
            lines,
            said,
            drained,
            next_id: 0,
            what,
            alone: false,
            speaks: Speaks::default(),
        })
    }

    fn send(&mut self, v: &Value) -> Result<(), String> {
        let mut line = v.to_string();
        line.push('\n');
        (self.stdin.write_all(line.as_bytes()))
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

    fn missed(&mut self, m: Missed, method: &str, limit: Duration) -> String {
        // What closed its output is about to stop, and says why as it does.
        let end = std::time::Instant::now() + Duration::from_secs(2);
        while matches!(m, Missed::Gone) && self.alive() && std::time::Instant::now() < end {
            std::thread::sleep(Duration::from_millis(5));
        }
        self.failed(&match m {
            Missed::Late => crate::quiet::overdue()
                .unwrap_or_else(|| format!("no answer to `{method}` within {}s", limit.as_secs())),
            Missed::Quiet(q) => crate::quiet::said(q),
            Missed::Gone => format!("it closed its output before answering `{method}`"),
        })
    }

    /// One request, and its answer: the `result`, or the error it gave.
    pub fn request(
        &mut self,
        method: &str,
        params: Value,
        limit: Duration,
    ) -> Result<Value, String> {
        let params = match self.alone {
            true => self.speaks.alone(params),
            false => params,
        };
        let id = self.ask(method, params)?;
        let (_, v) = self
            .told(
                &[id],
                Instant::now() + crate::quiet::at_most(limit),
                crate::quiet::limit(),
            )
            .map_err(|m| self.missed(m, method, limit))?;
        if let Some(e) = v.get("error") {
            return Err(format!(
                "{}: {}",
                self.what,
                e["message"].as_str().unwrap_or("error")
            ));
        }
        Ok(v["result"].clone())
    }

    /// Sends a request, and says its id.
    fn ask(&mut self, method: &str, params: Value) -> Result<u64, String> {
        self.next_id += 1;
        let id = self.next_id;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
        Ok(id)
    }

    /// The first answer to come to one of these requests. `quiet`: how long
    /// the server may say nothing at all; how far it has got is a word.
    fn told(
        &mut self,
        ids: &[u64],
        until: Instant,
        quiet: Option<Duration>,
    ) -> Result<(u64, Value), Missed> {
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let quiet = quiet.filter(|q| *q < left);
            let line = match self.lines.recv_timeout(quiet.unwrap_or(left)) {
                Ok(l) => l,
                Err(RecvTimeoutError::Timeout) => {
                    return Err(quiet.map_or(Missed::Late, Missed::Quiet))
                }
                Err(RecvTimeoutError::Disconnected) => return Err(Missed::Gone),
            };
            let Ok(v) = serde_json::from_str::<Value>(line.trim()) else {
                // A line that is not a message (a server printing its banner
                // to the wrong stream) is passed over.
                continue;
            };
            // A request of the server's own: whether we are here, or, for
            // the roots and samples it may ask for, that this client does
            // not do it.
            if let Some(method) = v.get("method") {
                if let Some(rid) = v.get("id") {
                    let mut said = json!({"jsonrpc": "2.0", "id": rid});
                    match method == "ping" {
                        true => said["result"] = json!({}),
                        false => {
                            said["error"] =
                                json!({"code": -32601, "message": "not supported by this client"})
                        }
                    }
                    let _ = self.send(&said);
                }
                continue;
            }
            match v.get("id").and_then(Value::as_u64) {
                Some(id) if ids.contains(&id) => return Ok((id, v)),
                _ => continue,
            }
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
