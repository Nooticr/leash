//! Models that run on this machine: `agent small { provider: local model:
//! huggingface("Qwen/Qwen2.5-0.5B-Instruct-GGUF", "q4_k_m") }`.
//!
//! The engine fetches the model (once), starts a llama.cpp server for it on a
//! free port of this machine, waits until it answers, and speaks to it as it
//! speaks to any such server, one JSON object a turn, the reply held to its
//! shape. The server is stopped when the run is over. Inference is the
//! server's: the engine does not carry a model runtime of its own.

use crate::ast::AgentDecl;
use std::collections::HashMap;
use std::path::Path;
use std::process::{Child, Command, Stdio};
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
            for (_, (_, child)) in all.iter_mut() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }
}

/// The model file an agent runs: fetched from the hub, or a file of the
/// program's directory.
pub fn model_path(a: &AgentDecl, root: Option<&Path>) -> Result<String, String> {
    if let Some((repo, file)) = &a.source {
        return crate::hub::download(repo, file);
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

impl Servers {
    /// The address of the agent's model server, started if it is not yet.
    pub fn start(&self, a: &AgentDecl, root: Option<&Path>) -> Result<String, String> {
        let model = model_path(a, root)?;
        let mut running = self.running.lock().map_err(|e| e.to_string())?;
        if let Some((url, child)) = running.get_mut(&model) {
            if child.try_wait().ok().flatten().is_none() {
                return Ok(url.clone());
            }
        }
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .and_then(|l| l.local_addr())
            .map(|a| a.port())
            .map_err(|e| format!("no free port on this machine: {e}"))?;
        let template = a.serve.as_deref().unwrap_or(DEFAULT);
        // Words, not a shell: a model's path with a space in it stays one.
        let words: Vec<String> = template
            .split_whitespace()
            .map(|w| {
                w.replace("{model}", &model)
                    .replace("{port}", &port.to_string())
            })
            .collect();
        let Some((program, args)) = words.split_first() else {
            return Err(format!("agent `{}`: `serve` is empty", a.name));
        };
        if !program.contains('/') && !crate::machine::found(program) {
            return Err(format!(
                "agent `{}`: `{program}` is not on this machine. Install llama.cpp (its `llama-server`), or say how to serve a model with `serve: \"... {{model}} ... {{port}}\"`",
                a.name
            ));
        }
        let log = std::env::temp_dir().join(format!("spina-model-{port}.log"));
        let out = std::fs::File::create(&log).map_err(|e| e.to_string())?;
        let err = out.try_clone().map_err(|e| e.to_string())?;
        let mut child = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::from(out))
            .stderr(Stdio::from(err))
            .spawn()
            .map_err(|e| format!("agent `{}`: `{program}` could not be started: {e}", a.name))?;
        let url = format!("http://127.0.0.1:{port}/v1");
        let probe = ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(5))
            .build();
        let began = Instant::now();
        loop {
            if probe.get(&format!("{url}/models")).call().is_ok() {
                break;
            }
            if let Some(status) = child.try_wait().ok().flatten() {
                let said = std::fs::read_to_string(&log).unwrap_or_default();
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
                let _ = child.kill();
                return Err(format!(
                    "agent `{}`: the model server did not answer within ten minutes (its log: {})",
                    a.name,
                    log.display()
                ));
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        running.insert(model, (url.clone(), child));
        Ok(url)
    }
}
