//! Shared by the transport tests: a pair of members, each served alone.
#![allow(dead_code)]
use leash::serve::Remote;
use leash::transport::Transport;
use leash::Program;
use serde_json::{json, Value};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

pub fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!("leash-transport-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

pub fn tree(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let d = dir(name);
    for (rel, text) in files {
        let p = d.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    d
}

pub fn s(p: &Path) -> String {
    p.to_string_lossy().to_string()
}

pub const WS: &str = r#"
workspace pair {
  goal:    "a says, b hears"
  members: ["a", "b"]
  outside: [ping, go]
}
"#;

pub const A: &str = r#"
use roles { owner }

public type Note { text: Text }
public signal said: Note
signal ping: Note

workflow relay(n: Note) -> Text {
  on signal ping as owner
  emit said(n)
  return n.text
}
"#;

pub const B: &str = r#"
use roles { owner }
use a { said }

workflow hear(n: Note) -> Text {
  on signal said as owner
  say "heard {n.text}"
  return "heard {n.text}"
}
"#;

/// b waits for `go` and then for `said`: a `said` that comes in between is an
/// early arrival, kept for the second wait.
pub const B_WAITS: &str = r#"
use roles { owner }
use a { said }

signal go: Note

workflow waiter() -> Text {
  wait for signal go timeout 1h -> g
  wait for signal said timeout 1h -> n
  return "got {n?.text ?? "nothing"}"
}
"#;

pub fn pair(name: &str, b: &str) -> PathBuf {
    tree(
        name,
        &[
            ("workspace.leash", WS),
            ("a/main.leash", A),
            ("b/main.leash", b),
        ],
    )
}

pub fn call(method: &str, url: &str, body: Option<Value>) -> (u16, Value) {
    let mut req = ureq::request(method, url).timeout(Duration::from_secs(20));
    req = req.set("content-type", "application/json");
    let resp = match body {
        Some(b) => req.send_string(&b.to_string()),
        None => req.call(),
    };
    let resp = match resp {
        Ok(r) => r,
        Err(ureq::Error::Status(_, r)) => r,
        Err(e) => panic!("{url}: {e}"),
    };
    let status = resp.status();
    let text = resp.into_string().unwrap_or_default();
    (
        status,
        serde_json::from_str(&text).unwrap_or(Value::String(text)),
    )
}

pub fn until<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let began = std::time::Instant::now();
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(began.elapsed().as_secs() < 25, "never: {what}");
        std::thread::sleep(Duration::from_millis(30));
    }
}

pub fn journals(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|d| d.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    v.retain(|p| p.extension().is_some_and(|x| x == "jsonl"));
    v.sort();
    v
}

/// One member, served alone over the log; the address it answers on.
pub fn member(
    d: &Path,
    name: &str,
    runs: &Path,
    log: &Arc<dyn Transport>,
    workspace: &str,
) -> String {
    std::env::remove_var("LEASH_TOKEN");
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let program = Program::load(&s(&d.join(name))).unwrap();
    let runs = s(runs);
    let name = name.to_string();
    let remote = Remote {
        transport: log.clone(),
        workspace: workspace.to_string(),
    };
    std::thread::spawn(move || {
        leash::serve::serve_member(
            program,
            &runs,
            &format!("127.0.0.1:{port}"),
            false,
            &name,
            remote,
        )
        .unwrap();
    });
    for _ in 0..200 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    format!("http://127.0.0.1:{port}")
}

pub fn ping(url: &str, text: &str, id: &str) {
    let (code, body) = call(
        "POST",
        &format!("{url}/signals"),
        Some(json!({"signal": "ping", "value": {"text": text}, "as": "owner", "id": id})),
    );
    assert!(code == 200 || code == 201, "{body}");
}

pub fn dead_letters(runs: &Path) -> Vec<Value> {
    std::fs::read_to_string(runs.join("transport/dead-letters.jsonl"))
        .unwrap_or_default()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}
