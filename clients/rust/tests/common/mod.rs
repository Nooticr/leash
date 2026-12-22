//! What the tests stand on: the `leash` binary, a `leash serve` of a small
//! program on a free port, and a stand-in model that answers every task.
//! Nothing here reaches beyond this machine.

#![allow(dead_code)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// The `leash` binary: `LEASH_BIN`, or the repository's
/// `target/release/leash`, built if it is not there.
pub fn leash_bin() -> PathBuf {
    static BIN: OnceLock<PathBuf> = OnceLock::new();
    BIN.get_or_init(|| {
        if let Some(b) = std::env::var_os("LEASH_BIN").filter(|b| !b.is_empty()) {
            return PathBuf::from(b);
        }
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .canonicalize()
            .expect("the repository root");
        let bin = root
            .join("target/release")
            .join(format!("leash{}", std::env::consts::EXE_SUFFIX));
        if !bin.exists() {
            let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
            let status = Command::new(cargo)
                .args(["build", "--release", "--bin", "leash"])
                .current_dir(&root)
                .status()
                .expect("cargo build --release");
            assert!(status.success(), "cargo build --release of leash failed");
        }
        bin
    })
    .clone()
}

pub fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn scratch(name: &str) -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let d = std::env::temp_dir().join(format!(
        "leash-client-{name}-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// The mails the stand-in service was given, whoever asked: a test finds its
/// own by whom it wrote to.
pub static MAILED: std::sync::Mutex<Vec<serde_json::Value>> = std::sync::Mutex::new(Vec::new());

/// A stand-in for a model behind an `http` agent: every turn is answered by
/// handing in `draft`, a greeting for the run's `name`; one that is to write
/// to somebody calls `send` first. `/send` is the mail service it calls.
pub fn fake_model() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!(
        "http://127.0.0.1:{}/turn",
        listener.local_addr().unwrap().port()
    );
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let _ = answer_turn(stream);
            });
        }
    });
    url
}

fn answer_turn(stream: TcpStream) -> std::io::Result<()> {
    let mut reader = BufReader::new(&stream);
    let mut length = 0usize;
    let mut mail = false;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            return Ok(());
        }
        mail |= line.starts_with("POST /send ");
        if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            length = v.trim().parse().unwrap_or(0);
        }
        if line.trim().is_empty() {
            break;
        }
    }
    let mut body = vec![0u8; length];
    reader.read_exact(&mut body)?;
    let turn: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
    let name = turn["inputs"]["name"].as_str().unwrap_or("you");
    let first = turn["messages"].as_array().map_or(true, |m| m.len() < 2);
    let reply = match turn["inputs"]["to"].as_str() {
        _ if mail => {
            MAILED.lock().unwrap().push(turn);
            serde_json::json!("sent")
        }
        Some(to) if first => serde_json::json!({
            "text": "",
            "calls": [{"name": "send", "args": {"to": to, "body": "Soon"}}],
        }),
        _ => serde_json::json!({
            "text": "",
            "calls": [{"name": "submit", "args": {"draft": format!("Hello {name}")}}],
        }),
    }
    .to_string();
    let mut out = &stream;
    write!(
        out,
        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}",
        reply.len()
    )
}

/// The program the tests serve: a task, an approval, a signal that begins a
/// run, a run that waits for one.
pub fn program(model_url: &str) -> String {
    let service = model_url.trim_end_matches("/turn");
    format!(
        r#"use roles {{ owner, viewer }}

signal ping: Text

agent writer {{ provider: http  url: "{model_url}" }}

api mail {{
  url: "{service}"
  tool send(to: Text, body: Text) -> Text post "/send" "Send an email."
}}

policy {{ approve tool_call mail.send by owner queued }}

workflow mails(to: Text) -> Text {{
  access {{ run: [owner]  watch: [owner]  decide: [owner] }}
  agent: writer
  task ask -> draft: Text {{
    goal:  "Write to {{to}}, then say so."
    tools: [send]
    ensure draft.len > 0
  }}
  return draft
}}

workflow reply(name: Text) -> Text {{
  access {{ run: [owner]  watch: [owner]  decide: [owner] }}
  agent: writer
  task write -> draft: Text {{
    goal: "Write a greeting for {{name}}"
    ensure draft.len > 0
  }}
  ask owner -> ok: Approval {{ label: "Send it?" }}
  ensure ok.exists
  say "sending"
  return draft
}}

workflow heard(what: Text) -> Text {{
  on signal ping as owner
  return "heard {{what}}"
}}

workflow waits() -> Text {{
  access {{ run: [owner]  decide: [owner] }}
  wait for signal ping timeout 1d -> v
  return v ?? "nothing"
}}
"#
    )
}

/// A `leash serve` of the program, stopped when dropped.
pub struct Served {
    child: Child,
    pub base: String,
    pub dir: PathBuf,
}

impl Served {
    pub fn start(token: Option<&str>) -> Served {
        let dir = scratch("serve");
        std::fs::write(dir.join("main.leash"), program(&fake_model())).unwrap();
        let port = free_port();
        let log = std::fs::File::create(dir.join("serve.log")).unwrap();
        let mut cmd = Command::new(leash_bin());
        cmd.arg("serve")
            .arg(&dir)
            .args(["--port", &port.to_string(), "--runs"])
            .arg(dir.join("runs"))
            .current_dir(&dir)
            .stdin(Stdio::null())
            .stdout(log.try_clone().unwrap())
            .stderr(log)
            .env_remove("LEASH_TOKEN");
        if let Some(t) = token {
            cmd.env("LEASH_TOKEN", t);
        }
        let child = cmd.spawn().expect("leash serve");
        let mut served = Served {
            child,
            base: format!("http://127.0.0.1:{port}"),
            dir,
        };
        let began = Instant::now();
        while TcpStream::connect(("127.0.0.1", port)).is_err() {
            if let Ok(Some(status)) = served.child.try_wait() {
                panic!("leash serve ended ({status}):\n{}", served.log());
            }
            assert!(
                began.elapsed() < Duration::from_secs(30),
                "leash serve never listened:\n{}",
                served.log()
            );
            std::thread::sleep(Duration::from_millis(25));
        }
        served
    }

    pub fn log(&self) -> String {
        std::fs::read_to_string(self.dir.join("serve.log")).unwrap_or_default()
    }

    /// A client of it, with no proxy between.
    pub fn client(&self) -> leash_client::Client {
        leash_client::Client::builder(&self.base)
            .no_proxy()
            .build()
            .unwrap()
    }
}

impl Drop for Served {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
