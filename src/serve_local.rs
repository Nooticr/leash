//! Models that run on this machine: `agent small { provider: local model:
//! huggingface("Qwen/Qwen2.5-0.5B-Instruct-GGUF", "q4_k_m") }`.
//!
//! The engine fetches the model (once), starts a llama.cpp server for it on a
//! free port of this machine, waits until it answers, and speaks to it as it
//! speaks to any such server, one JSON object a turn, the reply held to its
//! shape. The server is stopped when the run is over. Inference is the
//! server's: the engine does not carry a model runtime of its own.
//!
//! A model that hears, speaks or draws is served the same way, by the
//! server of its kind (`catalogue.rs`): whisper.cpp's, llama.cpp's,
//! stable-diffusion.cpp's, or the command the agent's `serve` gives.

use crate::ast::AgentDecl;
use std::collections::HashMap;
use std::path::Path;
use std::process::{Child, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How a model is served when the agent does not say: llama.cpp's own server.
pub const DEFAULT: &str = "llama-server -m {model} --port {port} --ctx-size 8192";

#[derive(Default)]
pub struct Servers {
    running: Mutex<HashMap<String, (String, Child)>>,
}

impl Drop for Servers {
    fn drop(&mut self) {
        if let Ok(mut all) = self.running.lock() {
            for (_, child) in all.values_mut() {
                stop(child);
            }
        }
    }
}

/// The model file an agent runs: fetched from the hub, or a file of the
/// program's directory.
pub fn model_path(a: &AgentDecl, root: Option<&Path>) -> Result<String, String> {
    if let Some((repo, file)) = &a.source {
        return crate::hub::download_in(repo, file, root);
    }
    let p = Path::new(&a.model);
    let p = if p.is_absolute() {
        p.to_path_buf()
    } else {
        root.unwrap_or(Path::new(".")).join(p)
    };
    if !p.is_file() {
        return Err(format!(
            "agent `{}`: no model file at {}",
            a.name,
            p.display()
        ));
    }
    Ok(p.to_string_lossy().to_string())
}

/// The second file of an agent's model, when it has one: fetched from the
/// same repository.
fn with_path(a: &AgentDecl, root: Option<&Path>) -> Result<Option<String>, String> {
    match (&a.source, &a.with) {
        (Some((repo, _)), Some(pattern)) => crate::hub::download_in(repo, pattern, root).map(Some),
        _ => Ok(None),
    }
}

/// Everything an agent's model needs on this machine, put in place without
/// starting it: its server (built if the machine has none) and its files.
/// Answers what was made ready, in words.
pub fn ready(a: &AgentDecl, root: Option<&Path>) -> Result<String, String> {
    let template = command(a);
    let asked = template.split_whitespace().next().unwrap_or_default();
    let built = crate::server_build::resolve(asked)?;
    let model = model_path(a, root)?;
    let with = with_path(a, root)?;
    Ok(format!(
        "`{asked}`{}; {model}{}",
        match &built {
            Some(p) => format!(" ({})", p.display()),
            None => String::new(),
        },
        with.map(|w| format!(", {w}")).unwrap_or_default()
    ))
}

/// How an agent's model is served: what the agent says, else what the
/// catalogue says of the model, else the way of its kind.
pub fn command(a: &AgentDecl) -> String {
    let way = command_as_written(a);
    // The context the agent declares is the one its server is started
    // with, unless the agent wrote the whole command itself.
    match (a.serve.is_none(), a.context) {
        (true, Some(n)) => set_context(&way, n),
        _ => way,
    }
}

/// The number after `--ctx-size` (or `-c`) in a serve command.
pub fn context_of(template: &str) -> Option<i64> {
    let words: Vec<&str> = template.split_whitespace().collect();
    words
        .windows(2)
        .find(|w| matches!(w[0], "--ctx-size" | "-c"))
        .and_then(|w| w[1].parse().ok())
}

/// The command with its `--ctx-size` made `n`.
fn set_context(template: &str, n: i64) -> String {
    let words: Vec<&str> = template.split_whitespace().collect();
    let mut out: Vec<String> = Vec::with_capacity(words.len());
    let mut i = 0;
    while i < words.len() {
        out.push(words[i].to_string());
        if matches!(words[i], "--ctx-size" | "-c")
            && words.get(i + 1).is_some_and(|w| w.parse::<i64>().is_ok())
        {
            out.push(n.to_string());
            i += 1;
        }
        i += 1;
    }
    out.join(" ")
}

fn command_as_written(a: &AgentDecl) -> String {
    let kind = a.does.unwrap_or(crate::catalogue::Kind::Text);
    a.serve
        .clone()
        .or_else(|| a.served.clone())
        .unwrap_or_else(|| {
            let mut way = kind.serve(a.with.is_some()).to_string();
            // whisper.cpp reads a WAV file itself; for any other recording
            // it asks ffmpeg, when the machine has it.
            if kind == crate::catalogue::Kind::SpeechToText && crate::machine::found("ffmpeg") {
                way.push_str(" --convert");
            }
            way
        })
}

/// The groups of the servers running now, for a signal to stop them: a
/// server leads a group of its own, so Ctrl-C reaches the engine only.
#[cfg(unix)]
static GROUPS: [std::sync::atomic::AtomicI32; 32] =
    [const { std::sync::atomic::AtomicI32::new(0) }; 32];

#[cfg(unix)]
extern "C" fn on_signal(sig: libc::c_int) {
    use std::sync::atomic::Ordering;
    for g in &GROUPS {
        let pgid = g.load(Ordering::SeqCst);
        if pgid > 0 {
            unsafe {
                libc::kill(-pgid, libc::SIGKILL);
            }
        }
    }
    // Then the engine ends as the signal meant it to. As the first process
    // of a container, a signal with no handler is never delivered: there the
    // engine ends itself.
    unsafe {
        if libc::getpid() == 1 {
            libc::_exit(128 + sig);
        }
        libc::signal(sig, libc::SIG_DFL);
        libc::raise(sig);
    }
}

#[cfg(unix)]
fn watch(pgid: i32) {
    use std::sync::atomic::Ordering;
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| unsafe {
        for sig in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
            libc::signal(sig, on_signal as *const () as libc::sighandler_t);
        }
    });
    for g in &GROUPS {
        if g.compare_exchange(0, pgid, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
        {
            return;
        }
    }
}

/// What a server says when the port it was given is already taken: Python's
/// and Rust's words, Go's and Node's, llama.cpp's own, and Windows' numbers
/// (its words are in the machine's language).
fn port_taken(said: &str) -> bool {
    let said = said.to_lowercase();
    [
        "address already in use",
        "eaddrinuse",
        "address in use",
        "couldn't bind",
        "could not bind",
        "winerror 10048",
        "winerror 10013",
        "os error 10048",
        "os error 10013",
        "only one usage of each socket address",
    ]
    .iter()
    .any(|w| said.contains(w))
}

/// Whether another program listens on a port.
fn held(port: u16) -> bool {
    use std::io::ErrorKind::{AddrInUse, PermissionDenied};
    match std::net::TcpListener::bind(("127.0.0.1", port)) {
        Ok(_) => false,
        Err(e) => e.kind() == AddrInUse || (cfg!(windows) && e.kind() == PermissionDenied),
    }
}

fn taken(agent: &str, port: u16) -> String {
    format!("agent `{agent}`: port {port}, its `port:`, is taken by another program on this machine; free it, or leave `port` unsaid and the engine picks a free one")
}

/// A server and whatever it started: its whole group goes, then it is
/// waited for, so nothing outlives the run and no zombie is left.
fn stop(child: &mut Child) {
    crate::started::stop(child);
    #[cfg(unix)]
    {
        use std::sync::atomic::Ordering;
        let pgid = child.id() as i32;
        for g in &GROUPS {
            let _ = g.compare_exchange(pgid, 0, Ordering::SeqCst, Ordering::SeqCst);
        }
    }
    let _ = child.wait();
}

impl Servers {
    /// Every server started here is stopped, and its memory given back.
    pub fn stop_all(&self) {
        if let Ok(mut all) = self.running.lock() {
            for (_, child) in all.values_mut() {
                stop(child);
            }
            all.clear();
        }
    }

    /// The address of the agent's model server, started if it is not yet.
    pub fn start(&self, a: &AgentDecl, root: Option<&Path>) -> Result<String, String> {
        // One server per agent, found before anything else: the hub is not
        // asked again on every turn.
        let mut running = self.running.lock().map_err(|e| e.to_string())?;
        if let Some((url, child)) = running.get_mut(&a.name) {
            if child.try_wait().ok().flatten().is_none() {
                return Ok(url.clone());
            }
            // Stopped on its own: what it left behind goes before another
            // is started.
            stop(child);
        }
        // What would stop the server from starting is said before
        // anything is fetched: a model is not downloaded for nothing.
        let template = command(a);
        if template.contains("{with}") && (a.source.is_none() || a.with.is_none()) {
            return Err(format!(
                "agent `{}`: its `serve` takes a second file (`{{with}}`), and its model has none: `hub::{}(\"owner/name\", \"file\", \"second file\")`",
                a.name,
                a.does.unwrap_or(crate::catalogue::Kind::Text).word()
            ));
        }
        let Some(asked) = template.split_whitespace().next() else {
            return Err(format!("agent `{}`: `serve` is empty", a.name));
        };
        // A server the machine does not have is built here, once, when it
        // is one the engine knows how to build.
        let built = crate::server_build::resolve(asked)
            .map_err(|why| format!("agent `{}`: {why}", a.name))?;
        let model = model_path(a, root)?;
        let with = with_path(a, root)?;
        // A free port is only free when it is asked: another program (or
        // another server started here at the same moment) can take it before
        // ours binds it. A server that stops for that reason is started again
        // on another port; any other failure is said at once.
        let mut tries = 0;
        let (url, child) = 'start: loop {
            tries += 1;
            let port = match a.port {
                // Asked before the server is started: on Windows a server may
                // well be given a port that another program listens on.
                Some(port) if held(port) => return Err(taken(&a.name, port)),
                Some(port) => port,
                None => std::net::TcpListener::bind("127.0.0.1:0")
                    .and_then(|l| l.local_addr())
                    .map(|a| a.port())
                    .map_err(|e| format!("no free port on this machine: {e}"))?,
            };
            // Words, not a shell: a model's path with a space in it stays one.
            let words: Vec<String> = template
                .split_whitespace()
                .map(|w| {
                    w.replace("{model}", &model)
                        .replace("{with}", with.as_deref().unwrap_or(""))
                        .replace("{port}", &port.to_string())
                })
                .collect();
            let Some((program, args)) = words.split_first() else {
                return Err(format!("agent `{}`: `serve` is empty", a.name));
            };
            let program: &std::ffi::OsStr = match &built {
                Some(path) => path.as_os_str(),
                None => program.as_ref(),
            };
            // A log of its own, created new: a name taken in advance by a link
            // is refused, not followed.
            let log = std::env::temp_dir().join(format!(
                "leash-model-{}-{port}-{}.log",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0)
            ));
            let out =
                crate::private::create_new(&log).map_err(|e| format!("{}: {e}", log.display()))?;
            let err = out.try_clone().map_err(|e| e.to_string())?;
            let mut cmd = crate::started::command(&program.to_string_lossy());
            // The servers the engine knows are told where to listen, whatever
            // their defaults or the environment (`LLAMA_ARG_HOST`) say: this
            // machine's own address. A model server has no key of its own.
            let name = Path::new(asked)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            if matches!(name.as_str(), "llama-server" | "whisper-server")
                && !args
                    .iter()
                    .any(|w| w == "--host" || w.starts_with("--host="))
            {
                cmd.args(["--host", "127.0.0.1"]);
            }
            // Nor does it need the keys of the machine: what a program names as
            // a key stays with the engine, not with every server it starts.
            if !std::env::var("LEASH_SERVE_ENV").is_ok_and(|v| v.trim() == "inherit") {
                for (var, _) in std::env::vars_os() {
                    let Some(var) = var.to_str().map(String::from) else {
                        continue;
                    };
                    if crate::redact::looks_like_a_key(&var) {
                        cmd.env_remove(var);
                    }
                }
            }
            cmd.args(args)
                .stdin(Stdio::null())
                .stdout(Stdio::from(out))
                .stderr(Stdio::from(err));
            let mut child = crate::started::begin(&mut cmd)
                .map_err(|e| format!("agent `{}`: `{asked}` could not be started: {e}", a.name))?;
            #[cfg(unix)]
            watch(child.id() as i32);
            let url = format!("http://127.0.0.1:{port}/v1");
            let probe = ureq::AgentBuilder::new()
                .timeout(Duration::from_secs(5))
                .build();
            let began = Instant::now();
            loop {
                // It answers: with its models, or, for a server that has no such
                // page, by saying so. One still loading says 503, and is waited
                // for.
                // What answers is ours only while ours still runs: a port taken
                // by another program answers too, and ours then stops.
                let answered = matches!(
                    probe.get(&format!("{url}/models")).call(),
                    Ok(_) | Err(ureq::Error::Status(400..=499, _))
                );
                if answered {
                    std::thread::sleep(Duration::from_millis(100));
                    if child.try_wait().ok().flatten().is_none() {
                        break 'start (url, child);
                    }
                }
                if let Some(status) = child.try_wait().ok().flatten() {
                    stop(&mut child);
                    let said = std::fs::read_to_string(&log).unwrap_or_default();
                    if port_taken(&said) {
                        if a.port.is_none() && tries < 5 {
                            let _ = std::fs::remove_file(&log);
                            continue 'start;
                        }
                        if let Some(port) = a.port {
                            return Err(taken(&a.name, port));
                        }
                    }
                    let tail: String = {
                        let all: Vec<char> = said.trim().chars().collect();
                        all[all.len().saturating_sub(1500)..].iter().collect()
                    };
                    return Err(format!(
                        "agent `{}`: the model server stopped ({status}): {tail}",
                        a.name
                    ));
                }
                if began.elapsed() > Duration::from_secs(600) {
                    stop(&mut child);
                    return Err(format!(
                    "agent `{}`: the model server did not answer within ten minutes (its log: {})",
                    a.name,
                    log.display()
                ));
                }
                std::thread::sleep(Duration::from_millis(500));
            }
        };
        running.insert(a.name.clone(), (url.clone(), child));
        Ok(url)
    }
}
