//! `leash serve` as production runs it: the real binary, stopped by signals,
//! killed, restarted, crowded, fed what is not HTTP, watched by `/metrics`.
//! On Windows, Ctrl-Break stands for the signals, and Python for the shell.

mod support_port;

use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const PROGRAM: &str = r#"
use roles { owner, visitor }
use tools { run_shell }

workflow asks() -> Text {
  access { run: [owner]  decide: [owner] }
  ask owner -> sure: Approval { label: "Are you sure?" }
  ensure sure.exists
  return "sure"
}

workflow slow(secs: Text = "3") -> Text {
  access { run: [owner]  decide: [owner] }
  call run_shell(script: "sleep {secs}; echo slept") -> out: Text
  ask owner -> sure: Approval { label: "Now?" }
  return out
}

workflow long() -> Int {
  access { run: [owner]  decide: [owner] }
  all = for i in range(1, 12) {
    call run_shell(script: "sleep 0.5; echo {i}") -> out: Text
    yield out
  }
  return all.len
}

workflow twice() -> Text {
  access { run: [owner]  decide: [owner] }
  xs = for i in ["a", "b"] {
    ask owner -> ok: Approval { label: "ok?" }
    yield i
  }
  return "both"
}

type Said = "sent" | "not_yet"

workflow words() -> Text {
  access { run: [owner]  decide: [owner] }
  ask owner -> said: Said { label: "Sent?" }
  ask owner -> at: Text { label: "When?" }
  return "{said} {at}"
}

workflow nap() -> Text {
  access { run: [owner]  decide: [owner] }
  wait 2s
  return "rested"
}

workflow doze() -> Text {
  access { run: [owner]  decide: [owner] }
  wait 7s
  return "rested"
}

signal go: Text

workflow hears() -> Text {
  access { run: [owner]  decide: [owner] }
  wait for signal go timeout 2s -> heard
  return heard ?? "nothing"
}

workflow beside() -> Text {
  access { run: [owner]  decide: [owner] }
  parallel {
    call run_shell(script: "sleep 4; echo slept") -> out: Text
    ask owner -> sure: Approval { label: "Now?" }
  }
  return out
}

workflow esc() -> Text {
  access { run: [owner]  decide: [owner] }
  x = race {
    call run_shell(script: "sleep 6; echo slept") -> out: Text
    yield out
  } or {
    wait for signal go -> heard
    yield "stopped: {heard}"
  } or {
    ask owner -> said: Text { label: "Stop?" }
    yield "told: {said}"
  }
  return x
}

workflow listens() -> Text {
  access { run: [owner]  decide: [owner] }
  parallel {
    call run_shell(script: "sleep 6; echo slept") -> out: Text
    wait for signal go timeout 1h -> heard
  }
  return "{out.trim} {heard ?? "nothing"}"
}

workflow deadline() -> Text {
  access { run: [owner]  decide: [owner] }
  ask owner -> go: Approval { label: "Go?"  timeout 2s then abort }
  ensure go.exists
  return "went"
}

workflow echo(word: Text = "x") -> Text {
  expose "/echo" as visitor { open: yes }
  access { run: [owner, visitor]  decide: [owner] }
  let out = "echo {word}"
  ensure out.exists
  return out
}
"#;

fn project(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("leash-prod-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.leash"), program()).unwrap();
    dir
}

/// The program, whose scripts are Python's where there is no shell.
fn program() -> String {
    if cfg!(unix) {
        return PROGRAM.to_string();
    }
    let tools = ("use tools { run_shell }", "tools box { allow: [python3] }");
    let script =
        regex::Regex::new(r#"run_shell\(script: "sleep ([^;]+); echo ([^"]+)"\)"#).unwrap();
    let python = "python3(args: [\"-c\", \"import time; time.sleep(${1}); print('${2}')\"])";
    let all = script.replace_all(PROGRAM, python);
    assert!(!all.contains("call run_shell"));
    all.replace(tools.0, tools.1)
}

/// What the program printed: Python ends its lines as the system does.
fn slept(output: &Value) -> String {
    output.as_str().unwrap_or("").replace("\r\n", "\n")
}

const TERM: i32 = 15;
const INT: i32 = 2;
const KILL: i32 = 9;

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn AllocConsole() -> i32;
    fn GenerateConsoleCtrlEvent(event: u32, group: u32) -> i32;
    fn TerminateProcess(process: *mut std::ffi::c_void, code: u32) -> i32;
}

fn free_port() -> u16 {
    support_port::free_port()
}

struct Served {
    child: Child,
    port: u16,
    log: PathBuf,
}

impl Served {
    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }
    fn signal(&self, sig: i32) {
        #[cfg(unix)]
        unsafe {
            libc::kill(self.child.id() as i32, sig)
        };
        #[cfg(windows)]
        unsafe {
            use std::os::windows::io::AsRawHandle;
            let done = match sig {
                KILL => TerminateProcess(self.child.as_raw_handle(), 1),
                _ => GenerateConsoleCtrlEvent(1, self.child.id()),
            };
            assert!(done != 0, "{}", std::io::Error::last_os_error());
        }
    }
    /// Waits for the process to end, and says how.
    fn ended_within(&mut self, secs: u64) -> Option<std::process::ExitStatus> {
        let began = Instant::now();
        while began.elapsed() < Duration::from_secs(secs) {
            if let Ok(Some(s)) = self.child.try_wait() {
                return Some(s);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        None
    }
    fn log(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }
}

impl Drop for Served {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn serve(dir: &Path, runs: &Path, extra: &[&str], env: &[(&str, &str)]) -> Served {
    let port = free_port();
    let log = dir.join(format!("serve-{port}.log"));
    let out = std::fs::File::create(&log).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_leash"));
    cmd.arg("serve")
        .arg(dir)
        .args(["--port", &port.to_string(), "--runs"])
        .arg(runs)
        .args(extra)
        .env_remove("LEASH_TOKEN")
        .env_remove("LEASH_TOKEN_PREVIOUS")
        .stdin(Stdio::null())
        .stdout(out.try_clone().unwrap())
        .stderr(out);
    for (k, v) in env {
        cmd.env(k, v);
    }
    // Ctrl-Break is sent to a group of processes, through the console that the
    // sender shares with it.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        unsafe { AllocConsole() };
        cmd.creation_flags(0x200);
    }
    let child = cmd.spawn().unwrap();
    let mut s = Served { child, port, log };
    let began = Instant::now();
    loop {
        if let Ok(Some(st)) = s.child.try_wait() {
            panic!("the server ended at once ({st}): {}", s.log());
        }
        if let Ok((200, _, _)) = try_call("GET", &s.url("/health"), &[], None) {
            return s;
        }
        assert!(
            began.elapsed() < Duration::from_secs(20),
            "never up: {}",
            s.log()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A response: status, body and headers, or why there was none.
type Answer = Result<(u16, Value, Vec<(String, String)>), String>;

fn try_call(method: &str, url: &str, headers: &[(&str, &str)], body: Option<Value>) -> Answer {
    let mut req = ureq::request(method, url).timeout(Duration::from_secs(20));
    for (k, v) in headers {
        req = req.set(k, v);
    }
    let resp = match body {
        Some(b) => req.send_string(&b.to_string()),
        None => req.call(),
    };
    let resp = match resp {
        Ok(r) => r,
        Err(ureq::Error::Status(_, r)) => r,
        Err(e) => return Err(e.to_string()),
    };
    let status = resp.status();
    let heads = resp
        .headers_names()
        .iter()
        .map(|h| {
            (
                h.to_ascii_lowercase(),
                resp.header(h).unwrap_or("").to_string(),
            )
        })
        .collect();
    let text = resp.into_string().unwrap_or_default();
    Ok((
        status,
        serde_json::from_str(&text).unwrap_or(Value::String(text)),
        heads,
    ))
}

fn call(
    method: &str,
    url: &str,
    headers: &[(&str, &str)],
    body: Option<Value>,
) -> (u16, Value, Vec<(String, String)>) {
    try_call(method, url, headers, body).unwrap_or_else(|e| panic!("{url}: {e}"))
}

fn header<'h>(heads: &'h [(String, String)], name: &str) -> Option<&'h str> {
    heads
        .iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.as_str())
}

fn kinds(journal: &Path) -> Vec<String> {
    std::fs::read_to_string(journal)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .map(|e| e["kind"].as_str().unwrap_or("").to_string())
        .collect()
}

fn until_state(s: &Served, id: &str, state: &str) -> Value {
    let began = Instant::now();
    loop {
        let (_, v, _) = call("GET", &s.url(&format!("/runs/{id}")), &[], None);
        if v["state"] == state {
            return v;
        }
        assert!(
            began.elapsed() < Duration::from_secs(30),
            "never {state}: {v}\n{}",
            s.log()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn start(s: &Served, workflow: &str, inputs: Value) -> String {
    let (code, v, _) = call(
        "POST",
        &s.url("/runs"),
        &[],
        Some(json!({"workflow": workflow, "as": "owner", "inputs": inputs})),
    );
    assert_eq!(code, 201, "{v}");
    v["id"].as_str().unwrap().to_string()
}

/// Raw bytes in, the whole answer out (the connection may be kept open for
/// another request: the answer ends where its `content-length` says).
fn raw(port: u16, bytes: &[u8]) -> String {
    let mut c = TcpStream::connect(("127.0.0.1", port)).unwrap();
    c.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let _ = c.write_all(bytes);
    String::from_utf8_lossy(&one_answer(&mut c)).to_string()
}

/// Reads one answer of a connection: its head, then as many bytes as its
/// `content-length` says, or to the end if it says none.
fn one_answer(c: &mut TcpStream) -> Vec<u8> {
    let mut out = vec![];
    // Never past the answer: the next one of the connection may be in the same packet.
    let mut buf = [0u8; 1];
    loop {
        if let Some(end) = out.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&out[..end]).to_ascii_lowercase();
            if head.starts_with("http/1.1 100 ") {
                out.drain(..end + 4);
                continue;
            }
            if let Some(n) = head
                .lines()
                .find_map(|l| l.strip_prefix("content-length:"))
                .and_then(|n| n.trim().parse::<usize>().ok())
            {
                if out.len() >= end + 4 + n {
                    out.truncate(end + 4 + n);
                    return out;
                }
            }
        }
        match c.read(&mut buf) {
            Ok(0) | Err(_) => return out,
            Ok(n) => out.extend_from_slice(&buf[..n]),
        }
    }
}

#[test]
fn sigterm_lets_the_walk_end_refuses_new_work_and_the_run_goes_on_after_a_restart() {
    let dir = project("term");
    let runs = dir.join("runs");
    let mut a = serve(&dir, &runs, &[], &[]);
    let id = start(&a, "slow", json!({"secs": "2"}));
    std::thread::sleep(Duration::from_millis(400));
    a.signal(TERM);
    std::thread::sleep(Duration::from_millis(300));
    // Draining: alive, not ready, reads answered, writes refused.
    let (code, v, _) = call("GET", &a.url("/ready"), &[], None);
    assert_eq!((code, v["status"].as_str()), (503, Some("draining")));
    let (code, _, _) = call("GET", &a.url("/health"), &[], None);
    assert_eq!(code, 200);
    let (code, _, _) = call("GET", &a.url(&format!("/runs/{id}")), &[], None);
    assert_eq!(code, 200);
    let (code, v, heads) = call(
        "POST",
        &a.url("/runs"),
        &[],
        Some(json!({"workflow": "asks", "as": "owner"})),
    );
    assert_eq!(code, 503, "{v}");
    assert_eq!(header(&heads, "retry-after"), Some("5"));
    // The walk under way ends, then the process does, by itself.
    let st = a
        .ended_within(15)
        .unwrap_or_else(|| panic!("never stopped: {}", a.log()));
    assert!(st.success(), "{st}: {}", a.log());
    assert!(a.log().contains("stopping"), "{}", a.log());
    let journal = runs.join(format!("{id}.jsonl"));
    let k = kinds(&journal);
    assert_eq!(
        k.iter().filter(|k| *k == "tool.returned").count(),
        1,
        "{k:?}"
    );
    assert_eq!(k.last().map(String::as_str), Some("ask.waiting"), "{k:?}");
    // Started again: the question is answered, and the run ends.
    let b = serve(&dir, &runs, &[], &[]);
    let (code, v, _) = call(
        "POST",
        &b.url(&format!("/runs/{id}/answers")),
        &[],
        Some(json!({"ask": "1.2", "answer": "approve", "as": "owner"})),
    );
    assert_eq!(code, 200, "{v}");
    let v = until_state(&b, &id, "done");
    assert_eq!(slept(&v["output"]), "slept\n");
    // The same answer again, as a client retrying would send it: recorded
    // already. Another answer to the same question is a conflict.
    let (code, v, _) = call(
        "POST",
        &b.url(&format!("/runs/{id}/answers")),
        &[],
        Some(json!({"ask": "1.2", "answer": "approve", "as": "owner"})),
    );
    assert_eq!((code, v["again"].clone()), (200, json!(true)), "{v}");
    let (code, v, _) = call(
        "POST",
        &b.url(&format!("/runs/{id}/answers")),
        &[],
        Some(json!({"ask": "1.2", "answer": "reject", "as": "owner"})),
    );
    assert_eq!(code, 409, "{v}");
}

#[test]
fn killed_mid_call_the_run_is_resumed_at_the_next_start() {
    let dir = project("kill9");
    let runs = dir.join("runs");
    let mut a = serve(&dir, &runs, &[], &[]);
    let id = start(&a, "slow", json!({"secs": "2"}));
    std::thread::sleep(Duration::from_millis(400));
    a.signal(KILL);
    a.ended_within(5).unwrap();
    let journal = runs.join(format!("{id}.jsonl"));
    assert!(kinds(&journal).contains(&"tool.called".to_string()));
    assert!(!kinds(&journal).contains(&"tool.returned".to_string()));
    let b = serve(&dir, &runs, &[], &[]);
    until_state(&b, &id, "waiting");
    assert!(
        b.log().contains(&format!("resuming run {id}")),
        "{}",
        b.log()
    );
    let k = kinds(&journal);
    assert_eq!(
        k.iter().filter(|k| *k == "tool.returned").count(),
        1,
        "{k:?}"
    );
}

#[test]
fn a_run_still_queued_when_the_server_stops_is_begun_by_the_next_one() {
    let dir = project("queued");
    let runs = dir.join("runs");
    let mut a = serve(&dir, &runs, &["--max-runs", "1"], &[]);
    let first = start(&a, "slow", json!({"secs": "2"}));
    std::thread::sleep(Duration::from_millis(200));
    let second = start(&a, "asks", json!({}));
    std::thread::sleep(Duration::from_millis(200));
    let journal = runs.join(format!("{second}.jsonl"));
    assert_eq!(std::fs::metadata(&journal).unwrap().len(), 0);
    assert!(runs.join(format!("{second}.jsonl.launch")).exists());
    a.signal(TERM);
    assert!(a.ended_within(15).is_some(), "{}", a.log());
    // The first walked to its question; the second never began, and is kept.
    assert_eq!(
        kinds(&runs.join(format!("{first}.jsonl")))
            .last()
            .map(String::as_str),
        Some("ask.waiting")
    );
    assert_eq!(std::fs::metadata(&journal).unwrap().len(), 0);
    let b = serve(&dir, &runs, &[], &[]);
    until_state(&b, &second, "waiting");
    assert!(!runs.join(format!("{second}.jsonl.launch")).exists());
    assert!(
        b.log().contains(&format!("beginning run {second}")),
        "{}",
        b.log()
    );
}

#[test]
fn two_servers_over_one_folder_never_walk_one_run_at_once() {
    let dir = project("two");
    let runs = dir.join("runs");
    let a = serve(&dir, &runs, &[], &[]);
    let id = start(&a, "slow", json!({"secs": "3"}));
    std::thread::sleep(Duration::from_millis(300));
    // A second replica starts while the first walks the run: it finds the
    // run under way and leaves it to the one playing it.
    let b = serve(&dir, &runs, &[], &[]);
    until_state(&a, &id, "waiting");
    let k = kinds(&runs.join(format!("{id}.jsonl")));
    assert_eq!(
        k.iter().filter(|k| *k == "tool.returned").count(),
        1,
        "{k:?}"
    );
    let left = format!("run {id} is left to process {}", a.child.id());
    assert!(b.log().contains(&left), "{}", b.log());
    // Either replica answers; the run ends once.
    let (code, _, _) = call(
        "POST",
        &b.url(&format!("/runs/{id}/answers")),
        &[],
        Some(json!({"ask": "1.2", "answer": "approve", "as": "owner"})),
    );
    assert_eq!(code, 200);
    until_state(&a, &id, "done");
    let k = kinds(&runs.join(format!("{id}.jsonl")));
    assert_eq!(k.iter().filter(|k| *k == "run.done").count(), 1, "{k:?}");
    // Ids begun on both never meet.
    let mut ids = std::collections::HashSet::new();
    for i in 0..20 {
        let s = if i % 2 == 0 { &a } else { &b };
        assert!(ids.insert(start(s, "asks", json!({}))));
    }
}

#[test]
fn a_start_sent_twice_under_one_key_begins_one_run_even_after_a_restart() {
    let dir = project("idem");
    let runs = dir.join("runs");
    let mut a = serve(&dir, &runs, &[], &[]);
    let body = json!({"workflow": "asks", "as": "owner"});
    let (code, v, _) = call(
        "POST",
        &a.url("/runs"),
        &[("Idempotency-Key", "order-17")],
        Some(body.clone()),
    );
    assert_eq!((code, v["new"].clone()), (201, json!(true)), "{v}");
    let id = v["id"].as_str().unwrap().to_string();
    let (code, v, _) = call(
        "POST",
        &a.url("/runs"),
        &[("Idempotency-Key", "order-17")],
        Some(body.clone()),
    );
    assert_eq!(
        (code, v["id"].as_str(), v["new"].clone()),
        (200, Some(id.as_str()), json!(false))
    );
    // The same key for another workflow is a conflict.
    let (code, _, _) = call(
        "POST",
        &a.url("/runs"),
        &[("Idempotency-Key", "order-17")],
        Some(json!({"workflow": "slow", "as": "owner"})),
    );
    assert_eq!(code, 409);
    // An endpoint's key too: the server's secret is kept in the folder.
    let (code, e1, _) = call(
        "POST",
        &a.url("/echo"),
        &[("Idempotency-Key", "k1")],
        Some(json!({"inputs": {}})),
    );
    assert_eq!(code, 201, "{e1}");
    a.signal(TERM);
    a.ended_within(10).unwrap();
    let b = serve(&dir, &runs, &[], &[]);
    let (code, v, _) = call(
        "POST",
        &b.url("/runs"),
        &[("Idempotency-Key", "order-17")],
        Some(body),
    );
    assert_eq!((code, v["id"].as_str()), (200, Some(id.as_str())), "{v}");
    let (code, e2, _) = call(
        "POST",
        &b.url("/echo"),
        &[("Idempotency-Key", "k1")],
        Some(json!({"inputs": {}})),
    );
    assert_eq!(code, 200, "{e2}");
    assert_eq!(e1["id"], e2["id"]);
    let n = std::fs::read_dir(&runs)
        .unwrap()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "jsonl"))
        .count();
    assert_eq!(n, 2);
}

#[test]
fn too_many_connections_are_told_to_come_back() {
    let dir = project("conns");
    let runs = dir.join("runs");
    let s = serve(&dir, &runs, &["--max-connections", "2"], &[]);
    // Two callers that hold a line and say nothing. The readiness probe's
    // connection is still counted for a moment after its answer, so the
    // second of them can be the one refused: a line the server answered (its
    // 503) is not held, and is opened again until both are.
    let held = |c: &TcpStream| {
        c.set_nonblocking(true).unwrap();
        let quiet =
            matches!(c.peek(&mut [0u8; 1]), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock);
        c.set_nonblocking(false).unwrap();
        quiet
    };
    let mut idle: Vec<TcpStream> = vec![];
    let mut refused_early = 0;
    let began = Instant::now();
    loop {
        let before = idle.len();
        idle.retain(|c| held(c));
        refused_early += before - idle.len();
        if idle.len() == 2 {
            break;
        }
        assert!(
            began.elapsed() < Duration::from_secs(10),
            "two lines never held"
        );
        while idle.len() < 2 {
            idle.push(TcpStream::connect(("127.0.0.1", s.port)).unwrap());
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    let answer = raw(s.port, b"GET /health HTTP/1.1\r\nhost: localhost\r\n\r\n");
    assert!(answer.starts_with("HTTP/1.1 503"), "{answer}");
    assert!(
        answer.to_ascii_lowercase().contains("retry-after: 1"),
        "{answer}"
    );
    drop(idle);
    std::thread::sleep(Duration::from_millis(300));
    let (code, _, _) = call("GET", &s.url("/health"), &[], None);
    assert_eq!(code, 200);
    let (_, m, _) = call("GET", &s.url("/metrics"), &[], None);
    assert!(
        m.as_str().unwrap().contains(&format!(
            "leash_http_refused_total{{reason=\"connections\"}} {}",
            1 + refused_early
        )),
        "{m}"
    );
}

#[test]
fn a_caller_that_trickles_its_head_is_cut_off() {
    let dir = project("slowloris");
    let runs = dir.join("runs");
    let s = serve(&dir, &runs, &[], &[]);
    let mut c = TcpStream::connect(("127.0.0.1", s.port)).unwrap();
    c.set_read_timeout(Some(Duration::from_millis(500)))
        .unwrap();
    let began = Instant::now();
    c.write_all(b"GET /health HTTP/1.1\r\n").unwrap();
    let mut got = vec![];
    // A byte a second: each read is in time, the whole head is not.
    while began.elapsed() < Duration::from_secs(20) {
        if c.write_all(b"x").is_err() {
            break;
        }
        let mut buf = [0u8; 512];
        match c.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => got.extend_from_slice(&buf[..n]),
            Err(_) => {}
        }
        if !got.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    let text = String::from_utf8_lossy(&got);
    assert!(text.starts_with("HTTP/1.1 408"), "{text}");
    assert!(began.elapsed() < Duration::from_secs(15));
}

#[test]
fn what_is_not_a_good_request_is_refused_and_breaks_nothing() {
    let dir = project("fuzz");
    let runs = dir.join("runs");
    let s = serve(&dir, &runs, &[], &[]);
    let p = s.port;
    // A body too large is refused before it is read.
    let a = raw(
        p,
        b"POST /runs HTTP/1.1\r\ncontent-length: 99999999999\r\n\r\n",
    );
    assert!(
        a.starts_with("HTTP/1.1 400") || a.starts_with("HTTP/1.1 413"),
        "{a}"
    );
    let a = raw(
        p,
        b"POST /runs HTTP/1.1\r\ncontent-length: 17000000\r\n\r\n",
    );
    assert!(a.starts_with("HTTP/1.1 413"), "{a}");
    let a = raw(p, b"POST /runs HTTP/1.1\r\ncontent-length: -4\r\n\r\n");
    assert!(a.starts_with("HTTP/1.1 400"), "{a}");
    // A line longer than 16 KiB.
    let mut long = b"GET /".to_vec();
    long.extend(std::iter::repeat_n(b'a', 20_000));
    long.extend_from_slice(b" HTTP/1.1\r\n\r\n");
    assert!(raw(p, &long).starts_with("HTTP/1.1 431"));
    // Not HTTP at all, or nothing.
    assert!(raw(p, b"\x00\x01\x02\r\n\r\n").starts_with("HTTP/1.1 4"));
    let _ = raw(p, b"");
    // Bodies that are not what they should be.
    let deep = format!("{}{}", "[".repeat(100_000), "]".repeat(100_000));
    let bodies: Vec<Vec<u8>> = vec![
        b"{".to_vec(),
        b"not json".to_vec(),
        b"[1,2,3]".to_vec(),
        b"null".to_vec(),
        b"{\"workflow\": 7, \"as\": [], \"inputs\": \"x\"}".to_vec(),
        b"{\"workflow\": \"asks\", \"as\": \"owner\", \"inputs\": {\"x\": 1e999999}}".to_vec(),
        b"{\"workflow\": \"nope\"}".to_vec(),
        b"\xff\xfe\xfd".to_vec(),
        deep.into_bytes(),
    ];
    for path in [
        "/runs",
        "/runs/x/answers",
        "/runs/../../etc/passwd/answers",
        "/signals/x",
        "/echo",
        "/rules/x",
        "/runs/x/cancel",
    ] {
        for b in &bodies {
            let mut req = format!(
                "POST {path} HTTP/1.1\r\nhost: localhost\r\ncontent-length: {}\r\n\r\n",
                b.len()
            )
            .into_bytes();
            req.extend_from_slice(b);
            let a = raw(p, &req);
            let code: u16 = a.get(9..12).and_then(|c| c.parse().ok()).unwrap_or(0);
            // Refused, or (an endpoint that takes no input) begun: never a 5xx.
            assert!(
                (200..500).contains(&code),
                "{path} {:?}: {a}",
                String::from_utf8_lossy(&b[..b.len().min(40)])
            );
        }
    }
    for path in [
        "/runs/%00",
        "/runs/..%2f..%2fetc",
        "/runs/a/b/c/d/e",
        "/%ff%fe",
        "/runs?state=%zz&as=%",
        "/tenants/../runs",
    ] {
        let a = raw(
            p,
            format!("GET {path} HTTP/1.1\r\nhost: localhost\r\n\r\n").as_bytes(),
        );
        let code: u16 = a.get(9..12).and_then(|c| c.parse().ok()).unwrap_or(0);
        assert!(code > 0 && code < 500, "{path}: {a}");
    }
    // A body in chunks, and one that waits for `100 Continue`, are read.
    let body = json!({"workflow": "asks", "as": "owner"}).to_string();
    let chunked = format!(
        "POST /runs HTTP/1.1\r\nhost: localhost\r\ntransfer-encoding: chunked\r\n\r\n{:x}\r\n{}\r\n0\r\n\r\n",
        body.len(),
        body
    );
    assert!(raw(p, chunked.as_bytes()).starts_with("HTTP/1.1 201"));
    let mut c = TcpStream::connect(("127.0.0.1", p)).unwrap();
    c.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    write!(c, "POST /runs HTTP/1.1\r\nhost: localhost\r\nexpect: 100-continue\r\ncontent-length: {}\r\n\r\n", body.len()).unwrap();
    let mut buf = [0u8; 25];
    c.read_exact(&mut buf).unwrap();
    assert!(String::from_utf8_lossy(&buf).starts_with("HTTP/1.1 100 Continue"));
    c.write_all(body.as_bytes()).unwrap();
    let rest = String::from_utf8_lossy(&one_answer(&mut c)).to_string();
    assert!(rest.contains("HTTP/1.1 201"), "{rest}");
    // Still standing.
    let (code, _, _) = call("GET", &s.url("/health"), &[], None);
    assert_eq!(code, 200);
}

#[test]
fn every_answer_carries_a_request_id() {
    let dir = project("reqid");
    let runs = dir.join("runs");
    let s = serve(&dir, &runs, &[], &[]);
    let (_, _, heads) = call(
        "GET",
        &s.url("/workflows"),
        &[("x-request-id", "abc-123")],
        None,
    );
    assert_eq!(header(&heads, "x-request-id"), Some("abc-123"));
    let (_, _, heads) = call(
        "GET",
        &s.url("/nothing"),
        &[("x-request-id", "has spaces in it")],
        None,
    );
    let made = header(&heads, "x-request-id").unwrap();
    assert!(
        made.len() == 16 && made.bytes().all(|b| b.is_ascii_hexdigit()),
        "{made}"
    );
    let (_, _, heads) = call("GET", &s.url("/health"), &[], None);
    assert!(header(&heads, "x-request-id").is_some());
}

#[test]
fn the_owner_feed_goes_on_from_the_last_event_it_sent() {
    let dir = project("feed");
    let runs = dir.join("runs");
    let s = serve(&dir, &runs, &[], &[]);
    let id = start(&s, "asks", json!({}));
    until_state(&s, &id, "waiting");
    let read_feed = |last: Option<&str>| -> String {
        let mut c = TcpStream::connect(("127.0.0.1", s.port)).unwrap();
        c.set_read_timeout(Some(Duration::from_millis(800)))
            .unwrap();
        let extra = last
            .map(|l| format!("last-event-id: {l}\r\n"))
            .unwrap_or_default();
        write!(
            c,
            "GET /runs/{id}/events HTTP/1.1\r\nhost: localhost\r\n{extra}\r\n"
        )
        .unwrap();
        let mut got = vec![];
        let mut buf = [0u8; 4096];
        while let Ok(n) = c.read(&mut buf) {
            if n == 0 {
                break;
            }
            got.extend_from_slice(&buf[..n]);
        }
        String::from_utf8_lossy(&got).to_string()
    };
    let all = read_feed(None);
    assert!(all.contains(": open"), "{all}");
    let ids: Vec<usize> = all
        .lines()
        .filter_map(|l| l.strip_prefix("id: "))
        .map(|n| n.parse().unwrap())
        .collect();
    assert!(ids.len() >= 3, "{all}");
    assert_eq!(ids, (1..=ids.len()).collect::<Vec<_>>());
    let rest = read_feed(Some("2"));
    let later: Vec<usize> = rest
        .lines()
        .filter_map(|l| l.strip_prefix("id: "))
        .map(|n| n.parse().unwrap())
        .collect();
    assert_eq!(later, (3..=ids.len()).collect::<Vec<_>>(), "{rest}");
}

/// What a program counts is on the page beside what the engine does, and so
/// are its team's figures; what is no counter is refused.
#[test]
fn a_programs_own_counters_and_figures_are_on_the_page() {
    let dir = project("counters");
    std::fs::write(
        dir.join("main.leash"),
        r#"
use roles { app }
use tools { count }

team {
  metric paid: Int = 3
  metric open: Bool = true
  metric word: Text = "x"
}

workflow pay(why: Text) -> Int {
  access { run: [app] }
  call count(name: "refusals_total", labels: Map { "reason": why }) -> n: Int
  call count(name: "tries_total", by: 4, describe: "Payments tried, \\ refused ones too.") -> tries: Int
  post paid += 2
  return n + tries
}

workflow wrong(name: Text, by: Int) -> Int {
  access { run: [app] }
  call count(name: name, by: by) -> n: Int
  return n
}
"#,
    )
    .unwrap();
    let s = serve(&dir, &dir.join("runs"), &["--metrics", "open"], &[]);
    let begin = |body: Value| call("POST", &s.url("/runs"), &[], Some(body)).0;
    for why in ["la\"te", "slow", "slow"] {
        let body = json!({"workflow": "pay", "as": "app", "inputs": {"why": why}});
        assert_eq!(begin(body), 201);
    }
    for (name, by) in [("leash_x", 1), ("a-b", 1), ("ok", -1)] {
        let inputs = json!({"name": name, "by": by});
        let body = json!({"workflow": "wrong", "as": "app", "inputs": inputs});
        assert_eq!(begin(body), 201);
    }
    let page = || {
        let (_, m, _) = call("GET", &s.url("/metrics"), &[], None);
        m.as_str().unwrap_or("").to_string()
    };
    let ended = "leash_runs_ended_total{outcome=\"failed\"} 3";
    let until = Instant::now() + Duration::from_secs(20);
    while Instant::now() < until && !(page().contains(ended) && page().contains("\"paid\"} 9")) {
        std::thread::sleep(Duration::from_millis(50));
    }
    let m = page();
    for want in [
        "# TYPE refusals_total counter\nrefusals_total{reason=\"la\\\"te\"} 1\nrefusals_total{reason=\"slow\"} 2\n",
        "# HELP refusals_total Counted by the program.\n",
        "# HELP tries_total Payments tried, \\\\ refused ones too.\n# TYPE tries_total counter\ntries_total 12\n",
        "\nleash_figure{name=\"paid\"} 9\nleash_figure{name=\"open\"} 1\n",
        ended,
    ] {
        assert!(m.contains(want), "{want}\n{m}");
    }
    assert!(
        !m.contains("word") && !m.contains("a-b") && !m.contains("\nok"),
        "{m}"
    );
}

#[test]
fn metrics_and_tokens_old_and_new() {
    let dir = project("metrics");
    let runs = dir.join("runs");
    let s = serve(
        &dir,
        &runs,
        &[],
        &[
            ("LEASH_TOKEN", "new-token"),
            ("LEASH_TOKEN_PREVIOUS", "old-token"),
        ],
    );
    for (t, want) in [
        ("new-token", 200),
        ("old-token", 200),
        ("other", 401),
        ("new-token-", 401),
        ("", 401),
    ] {
        let auth = format!("Bearer {t}");
        let (code, _, _) = call(
            "GET",
            &s.url("/workflows"),
            &[("authorization", &auth)],
            None,
        );
        assert_eq!(code, want, "{t}");
    }
    let (code, _, _) = call("GET", &s.url("/metrics"), &[], None);
    assert_eq!(code, 401);
    let (code, _, _) = call(
        "POST",
        &s.url("/runs"),
        &[("authorization", "Bearer new-token")],
        Some(json!({"workflow": "slow", "as": "owner", "inputs": {"secs": "0"}})),
    );
    assert_eq!(code, 201);
    std::thread::sleep(Duration::from_millis(800));
    let (code, m, heads) = call(
        "GET",
        &s.url("/metrics"),
        &[("authorization", "Bearer old-token")],
        None,
    );
    assert_eq!(code, 200);
    assert!(header(&heads, "content-type")
        .unwrap()
        .starts_with("text/plain"));
    let m = m.as_str().unwrap().to_string();
    for want in [
        "leash_http_requests_total{method=\"GET\",code=\"401\"}",
        "leash_runs_started_total 1",
        match cfg!(unix) {
            true => "leash_tool_calls_total{tool=\"leash.run_shell\"} 1",
            false => "leash_tool_calls_total{tool=\"box.python3\"} 1",
        },
        "leash_runs{state=\"waiting\"} 1",
        "leash_run_walks_total{outcome=\"waiting\"} 1",
        "# TYPE leash_run_duration_seconds histogram",
        "leash_draining 0",
    ] {
        assert!(m.contains(want), "{want}\n{m}");
    }
    drop(s);
    // Open to anyone, or not served at all, when it is said.
    let s = serve(&dir, &runs, &["--metrics", "open"], &[("LEASH_TOKEN", "t")]);
    assert_eq!(call("GET", &s.url("/metrics"), &[], None).0, 200);
    drop(s);
    let s = serve(&dir, &runs, &["--metrics", "off"], &[]);
    assert_eq!(call("GET", &s.url("/metrics"), &[], None).0, 404);
    drop(s);
    // A token being replaced with nothing to replace it is refused.
    let out = Command::new(env!("CARGO_BIN_EXE_leash"))
        .arg("serve")
        .arg(&dir)
        .args(["--port", &free_port().to_string(), "--runs"])
        .arg(&runs)
        .env_remove("LEASH_TOKEN")
        .env("LEASH_TOKEN_PREVIOUS", "old")
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("LEASH_TOKEN_PREVIOUS"));
}

#[test]
fn json_logs_are_one_object_a_line_with_the_request_ids() {
    let dir = project("logs");
    let runs = dir.join("runs");
    let mut s = serve(&dir, &runs, &["--log", "json"], &[]);
    call(
        "GET",
        &s.url("/workflows"),
        &[("x-request-id", "req-42")],
        None,
    );
    start(&s, "asks", json!({}));
    s.signal(TERM);
    assert!(s.ended_within(10).unwrap().success());
    let log = s.log();
    let lines: Vec<Value> = log
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap_or_else(|_| panic!("not JSON: {l}")))
        .collect();
    assert!(
        lines
            .iter()
            .all(|l| l["ts"].is_string() && l["level"].is_string() && l["msg"].is_string()),
        "{log}"
    );
    assert!(
        lines.iter().any(|l| l["msg"] == "request"
            && l["request_id"] == "req-42"
            && l["status"] == 200
            && l["path"] == "/workflows"),
        "{log}"
    );
    assert!(
        lines
            .iter()
            .any(|l| l["msg"].as_str().unwrap().starts_with("serving")),
        "{log}"
    );
    assert!(
        lines
            .iter()
            .any(|l| l["msg"].as_str().unwrap().starts_with("stopped")),
        "{log}"
    );
}

#[test]
fn a_second_signal_stops_at_once() {
    let dir = project("twice");
    let runs = dir.join("runs");
    let mut s = serve(&dir, &runs, &["--drain-timeout", "60"], &[]);
    start(&s, "slow", json!({"secs": "20"}));
    std::thread::sleep(Duration::from_millis(400));
    s.signal(TERM);
    std::thread::sleep(Duration::from_millis(300));
    assert!(s.child.try_wait().unwrap().is_none());
    s.signal(INT);
    let st = s.ended_within(5).expect("a second signal stops it");
    assert_eq!(st.code(), Some(130));
}

/// In the last third of the time it is given, a server that stops begins no
/// new step: what is under way ends, and nothing is cut.
#[test]
fn no_step_is_begun_that_the_drain_would_cut() {
    let dir = project("last-step");
    let runs = dir.join("runs");
    let mut s = serve(&dir, &runs, &["--drain-timeout", "3"], &[]);
    let id = start(&s, "long", json!({}));
    let journal = runs.join(format!("{id}.jsonl"));
    std::thread::sleep(Duration::from_millis(400));
    s.signal(TERM);
    assert!(s.ended_within(10).expect("stopped").success());
    assert!(!s.log().contains("left in their journals"), "{}", s.log());
    let of = |kind: &str| kinds(&journal).iter().filter(|k| *k == kind).count();
    let (sent, back) = (of("tool.called"), of("tool.returned"));
    assert_eq!(sent, back);
    assert!((2..12).contains(&sent), "{sent}");
    // The next one goes on from there, and sends nothing again.
    let _next = serve(&dir, &runs, &[], &[]);
    let until = Instant::now() + Duration::from_secs(20);
    while of("run.done") == 0 {
        assert!(Instant::now() < until, "{:?}", kinds(&journal));
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(of("tool.called"), 12);
}

#[test]
fn the_drain_time_is_a_limit() {
    let dir = project("deadline");
    let runs = dir.join("runs");
    let mut s = serve(&dir, &runs, &["--drain-timeout", "1"], &[]);
    let id = start(&s, "slow", json!({"secs": "20"}));
    std::thread::sleep(Duration::from_millis(400));
    let began = Instant::now();
    s.signal(TERM);
    let st = s
        .ended_within(10)
        .expect("stopped at the end of the drain time");
    assert!(st.success());
    assert!(began.elapsed() < Duration::from_secs(5));
    assert!(s.log().contains("left in their journals"), "{}", s.log());
    assert!(!kinds(&runs.join(format!("{id}.jsonl"))).contains(&"tool.returned".to_string()));
}

/// Writes requests on one connection and reads each answer.
struct Line(TcpStream);

impl Line {
    fn open(port: u16) -> Line {
        let c = TcpStream::connect(("127.0.0.1", port)).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        Line(c)
    }
    fn ask(&mut self, req: &str) -> String {
        self.0.write_all(req.as_bytes()).unwrap();
        String::from_utf8_lossy(&one_answer(&mut self.0)).to_string()
    }
    /// Whether the server has closed the connection (within the timeout).
    fn closed(&mut self) -> bool {
        let mut b = [0u8; 1];
        matches!(self.0.read(&mut b), Ok(0) | Err(_))
    }
}

fn get(path: &str, extra: &str) -> String {
    format!("GET {path} HTTP/1.1\r\nhost: localhost\r\n{extra}\r\n")
}

#[test]
fn one_connection_answers_request_after_request() {
    let dir = project("keep");
    let runs = dir.join("runs");
    let s = serve(
        &dir,
        &runs,
        &["--keep-alive", "2", "--keep-alive-requests", "4"],
        &[],
    );
    let mut l = Line::open(s.port);
    for _ in 0..3 {
        let a = l.ask(&get("/workflows", ""));
        assert!(a.starts_with("HTTP/1.1 200"), "{a}");
        assert!(
            a.contains("connection: keep-alive") && a.contains("keep-alive: timeout=2"),
            "{a}"
        );
        assert!(a.contains("\"echo\""), "{a}");
    }
    // The fourth is the last this connection answers (--keep-alive-requests).
    let a = l.ask(&get("/health", ""));
    assert!(a.contains("connection: close"), "{a}");
    assert!(l.closed());

    // `Connection: close` from the caller is honoured; so is HTTP/1.0.
    let mut l = Line::open(s.port);
    let a = l.ask(&get("/health", "connection: close\r\n"));
    assert!(
        a.starts_with("HTTP/1.1 200") && a.contains("connection: close"),
        "{a}"
    );
    assert!(l.closed());
    let mut l = Line::open(s.port);
    let a = l.ask("GET /health HTTP/1.0\r\n\r\n");
    assert!(a.contains("connection: close"), "{a}");
    assert!(l.closed());

    // Two requests sent at once are both answered, in order.
    let mut l = Line::open(s.port);
    l.0.write_all(format!("{}{}", get("/health", ""), get("/workflows", "")).as_bytes())
        .unwrap();
    let first = String::from_utf8_lossy(&one_answer(&mut l.0)).to_string();
    let second = String::from_utf8_lossy(&one_answer(&mut l.0)).to_string();
    assert!(first.contains("\"ok\""), "{first}");
    assert!(second.contains("\"echo\""), "{second}");

    // An idle connection is closed after --keep-alive.
    let began = Instant::now();
    assert!(l.closed());
    let idle = began.elapsed();
    assert!(
        idle >= Duration::from_millis(1500) && idle < Duration::from_secs(6),
        "{idle:?}"
    );

    // A feed keeps its connection to itself, and closes it when it ends.
    let id = start(&s, "nap", json!({}));
    let mut l = Line::open(s.port);
    let a = l.ask(&get("/health", ""));
    assert!(a.contains("connection: keep-alive"), "{a}");
    l.0.write_all(get(&format!("/runs/{id}/events"), "").as_bytes())
        .unwrap();
    let mut feed = vec![];
    let mut buf = [0u8; 4096];
    while let Ok(n) = l.0.read(&mut buf) {
        if n == 0 {
            break;
        }
        feed.extend_from_slice(&buf[..n]);
    }
    let feed = String::from_utf8_lossy(&feed);
    assert!(
        feed.starts_with("HTTP/1.1 200") && feed.contains("text/event-stream"),
        "{feed}"
    );
    assert!(feed.contains("connection: close"), "{feed}");
    assert!(
        feed.contains("run.completed") || feed.contains("rested"),
        "{feed}"
    );

    // A request that cannot be read closes its connection.
    let mut l = Line::open(s.port);
    let a = l.ask("POST /runs HTTP/1.1\r\ncontent-length: x\r\n\r\n");
    assert!(
        a.starts_with("HTTP/1.1 400") && a.contains("connection: close"),
        "{a}"
    );
    assert!(l.closed());

    let (_, m, _) = call("GET", &s.url("/metrics"), &[], None);
    let m = m.as_str().unwrap().to_string();
    let reused: u64 = m
        .lines()
        .find_map(|l| l.strip_prefix("leash_http_connection_reuses_total "))
        .and_then(|n| n.parse().ok())
        .unwrap();
    assert!(reused >= 5, "{m}");
}

#[test]
fn kept_connections_leave_room_and_are_closed_when_the_server_stops() {
    let dir = project("keepfull");
    let runs = dir.join("runs");
    let mut s = serve(
        &dir,
        &runs,
        &["--max-connections", "4", "--keep-alive", "30"],
        &[],
    );
    // Three of four places taken: an answer then closes its connection,
    // so that idle ones do not keep new callers out.
    // What asked whether the server had begun may still hold a place.
    let began = Instant::now();
    let mut a = loop {
        let mut a = Line::open(s.port);
        let first = a.ask(&get("/health", ""));
        if first.contains("connection: keep-alive") {
            break a;
        }
        assert!(began.elapsed() < Duration::from_secs(10), "{first}");
        std::thread::sleep(Duration::from_millis(50));
    };
    let mut b = Line::open(s.port);
    let crowded = b.ask(&get("/health", ""));
    assert!(crowded.contains("connection: keep-alive"), "{crowded}");
    let mut c = Line::open(s.port);
    let third = c.ask(&get("/health", ""));
    assert!(third.contains("connection: close"), "{third}");
    assert!(c.closed());
    drop(b);
    // Told to stop, the server closes its idle connections at once and ends.
    s.signal(TERM);
    let began = Instant::now();
    assert!(a.closed());
    assert!(began.elapsed() < Duration::from_secs(5));
    assert_eq!(
        s.ended_within(10).and_then(|st| st.code()),
        Some(0),
        "{}",
        s.log()
    );
}

#[test]
fn a_caller_over_the_rate_is_told_when_to_come_back() {
    let dir = project("rate");
    let runs = dir.join("runs");
    let s = serve(
        &dir,
        &runs,
        &["--rate-limit", "5/s", "--rate-burst", "5"],
        &[("LEASH_TOKEN", "tok")],
    );
    let auth = [("authorization", "Bearer tok")];
    let mut codes = vec![];
    for _ in 0..8 {
        codes.push(call("GET", &s.url("/runs?as=owner"), &auth, None));
    }
    assert!(
        codes[..5].iter().all(|(c, _, _)| *c == 200),
        "{:?}",
        codes.iter().map(|c| c.0).collect::<Vec<_>>()
    );
    let (code, v, heads) = codes.last().unwrap();
    assert_eq!(*code, 429, "{v}");
    assert_eq!(header(heads, "retry-after"), Some("1"));
    assert!(
        v["error"].as_str().unwrap().contains("too many calls"),
        "{v}"
    );
    // Another role of the same token has a bucket of its own.
    let (code, _, _) = call("GET", &s.url("/runs?as=visitor"), &auth, None);
    assert_eq!(code, 200);
    // Probes, metrics and the endpoints are not the owner's routes: never held back.
    for _ in 0..10 {
        assert_eq!(call("GET", &s.url("/health"), &[], None).0, 200);
        assert_eq!(call("GET", &s.url("/echo"), &[], None).0, 200);
    }
    // A second later, calls are let in again.
    std::thread::sleep(Duration::from_millis(1100));
    let (code, _, _) = call("GET", &s.url("/runs?as=owner"), &auth, None);
    assert_eq!(code, 200);
    let (_, m, _) = call("GET", &s.url("/metrics"), &auth, None);
    let m = m.as_str().unwrap();
    assert!(
        m.contains("leash_http_refused_total{reason=\"rate\"} 3"),
        "{m}"
    );
    assert!(
        m.contains("leash_http_requests_total{method=\"GET\",code=\"429\"} 3"),
        "{m}"
    );
}

#[test]
fn one_key_sent_at_once_from_many_callers_begins_one_run_and_says_so_once() {
    let dir = project("idemrace");
    let runs = dir.join("runs");
    let s = serve(&dir, &runs, &[], &[]);
    let url = s.url("/runs");
    for round in 0..5 {
        let key = format!("race-{round}");
        let gate = std::sync::Arc::new(std::sync::Barrier::new(8));
        let callers: Vec<_> = (0..8)
            .map(|_| {
                let (url, key, gate) = (url.clone(), key.clone(), gate.clone());
                std::thread::spawn(move || {
                    gate.wait();
                    call(
                        "POST",
                        &url,
                        &[("Idempotency-Key", &key)],
                        Some(json!({"workflow": "asks", "as": "owner"})),
                    )
                })
            })
            .collect();
        let answers: Vec<(u16, Value)> = callers
            .into_iter()
            .map(|c| {
                let (code, v, _) = c.join().unwrap();
                (code, v)
            })
            .collect();
        let created: Vec<_> = answers.iter().filter(|(c, _)| *c == 201).collect();
        assert_eq!(created.len(), 1, "{answers:?}");
        let id = &created[0].1["id"];
        for (code, v) in &answers {
            assert!(
                *code == 201 || (*code == 200 && v["new"] == json!(false)),
                "{answers:?}"
            );
            assert_eq!(&v["id"], id);
        }
    }
}

#[test]
fn the_sweeper_watches_the_runs_not_over_and_still_finds_the_others() {
    let dir = project("sweep");
    let runs = dir.join("runs");
    let env = [("LEASH_SWEEP_SECS", "1"), ("LEASH_RESCAN_SECS", "4")];
    let s = serve(&dir, &runs, &[], &env);
    let ended = |s: &Served, id: &str| -> Value {
        let began = Instant::now();
        loop {
            let (_, v, _) = call("GET", &s.url(&format!("/runs/{id}")), &[], None);
            if v["state"] != "waiting" && v["state"] != "running" {
                return v;
            }
            assert!(
                began.elapsed() < Duration::from_secs(30),
                "never ended: {v}\n{}",
                s.log()
            );
            std::thread::sleep(Duration::from_millis(100));
        }
    };
    // A question nobody answers ends at its `timeout`, with nobody calling:
    // the sweeper wakes the run when its moment has come.
    let id = start(&s, "deadline", json!({}));
    until_state(&s, &id, "waiting");
    let began = Instant::now();
    let v = ended(&s, &id);
    assert_eq!(v["state"], json!("failed"), "{v}");
    assert!(began.elapsed() < Duration::from_secs(10));
    // Runs that ended are not looked at again.
    for _ in 0..3 {
        let id = start(&s, "echo", json!({}));
        until_state(&s, &id, "done");
    }
    let watched = |s: &Served| -> u64 {
        let (_, m, _) = call("GET", &s.url("/metrics"), &[], None);
        m.as_str()
            .unwrap()
            .lines()
            .find_map(|l| l.strip_prefix("leash_sweep_watched_runs "))
            .and_then(|n| n.parse().ok())
            .unwrap()
    };
    let began = Instant::now();
    while watched(&s) != 0 {
        assert!(began.elapsed() < Duration::from_secs(10), "{}", s.log());
        std::thread::sleep(Duration::from_millis(200));
    }
    // A waiting run this process never saw (another replica's, put in the
    // folder) is found at the next full look, and its deadline still holds.
    let other = dir.join("other-runs");
    let t = serve(&dir, &other, &[], &[]);
    let far = start(&t, "deadline", json!({}));
    until_state(&t, &far, "waiting");
    drop(t);
    std::fs::rename(
        other.join(format!("{far}.jsonl")),
        runs.join(format!("{far}.jsonl")),
    )
    .unwrap();
    let v = ended(&s, &far);
    assert_eq!(v["state"], json!("failed"), "{v}");
    let (_, m, _) = call("GET", &s.url("/metrics"), &[], None);
    let full: u64 = m
        .as_str()
        .unwrap()
        .lines()
        .find_map(|l| l.strip_prefix("leash_sweep_full_scans_total "))
        .and_then(|n| n.parse().ok())
        .unwrap();
    assert!(full >= 2, "{m}");
}

/// Two servers over one folder, and one of them dies in the middle of its
/// runs: the other takes each up where its journal ends, and does nothing
/// twice.
#[test]
fn the_runs_of_a_server_that_dies_are_taken_up_by_another() {
    let dir = project("dies");
    let runs = dir.join("runs");
    // At its next look, and not once it reads the whole folder again.
    let env = [("LEASH_SWEEP_SECS", "1"), ("LEASH_RESCAN_SECS", "600")];
    let mut a = serve(&dir, &runs, &[], &env);
    let b = serve(&dir, &runs, &[], &env);
    let naps: Vec<String> = (0..5).map(|_| start(&a, "nap", json!({}))).collect();
    let asked = start(&a, "asks", json!({}));
    until_state(&a, &asked, "waiting");
    a.child.kill().unwrap();
    a.child.wait().unwrap();
    for id in &naps {
        let v = until_state(&b, id, "done");
        assert_eq!(v["output"], json!("rested"), "{v}");
        let k = kinds(&runs.join(format!("{id}.jsonl")));
        for once in ["run.started", "wait.started", "wait.done", "run.done"] {
            assert_eq!(k.iter().filter(|k| *k == once).count(), 1, "{k:?}");
        }
        // (Or as one not begun yet, if it began while the other looked.)
        let said = [
            format!("run {id} was left under way"),
            format!("run {id} was accepted by a server that is gone"),
        ];
        let log = b.log();
        let times: usize = said.iter().map(|s| log.matches(s).count()).sum();
        assert_eq!(times, 1, "{log}");
    }
    // One that waits for a person is nobody's to take up.
    assert!(
        !b.log().contains(&format!("run {asked} was left")),
        "{}",
        b.log()
    );
}

/// A server that dies has accepted more than it had begun. The other begins
/// those too, with what they were accepted with, and none that the living one
/// still has in hand.
#[test]
fn what_a_server_that_dies_had_accepted_is_begun_by_another() {
    let dir = project("accepted");
    let runs = dir.join("runs");
    let env = [("LEASH_SWEEP_SECS", "1"), ("LEASH_RESCAN_SECS", "600")];
    let mut a = serve(&dir, &runs, &["--max-runs", "1"], &env);
    let b = serve(&dir, &runs, &["--max-runs", "2"], &env);
    let first = start(&a, "slow", json!({"secs": "60"}));
    until_state(&a, &first, "running");
    let left: Vec<String> = (0..4)
        .map(|i| start(&a, "echo", json!({"word": format!("w{i}")})))
        .collect();
    // While the first lives, they are its own: it has no place for them yet.
    std::thread::sleep(Duration::from_millis(2500));
    for id in &left {
        let len = std::fs::metadata(runs.join(format!("{id}.jsonl"))).unwrap();
        assert_eq!(len.len(), 0);
    }
    a.child.kill().unwrap();
    a.child.wait().unwrap();
    for (i, id) in left.iter().enumerate() {
        let v = until_state(&b, id, "done");
        assert_eq!(v["output"], json!(format!("echo w{i}")), "{v}");
        let k = kinds(&runs.join(format!("{id}.jsonl")));
        assert_eq!(k.iter().filter(|k| *k == "run.started").count(), 1);
        assert!(!runs.join(format!("{id}.jsonl.launch")).exists());
        let said = format!("run {id} was accepted by a server that is gone");
        assert_eq!(b.log().matches(&said).count(), 1, "{}", b.log());
    }
}

/// What is said to a run while a step of it is at work is heard at once by
/// the way, or the branch, that waits for it: not at its next look, which is
/// two seconds away by then.
#[test]
fn what_is_said_beside_work_is_heard_at_once() {
    let dir = project("at-once");
    let runs = dir.join("runs");
    let s = serve(&dir, &runs, &[], &[]);
    let now = || {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        t.unwrap().as_millis() as u64
    };
    let when = |id: &str, kind: &str| -> Option<u64> {
        let text = std::fs::read_to_string(runs.join(format!("{id}.jsonl"))).ok()?;
        text.lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .find(|e| e["kind"] == kind)?["ts"]
            .as_u64()
    };
    let raced = start(&s, "esc", json!({}));
    let told = start(&s, "esc", json!({}));
    let beside = start(&s, "listens", json!({}));
    // Long enough for the looks to be far apart.
    std::thread::sleep(Duration::from_millis(2600));
    let ask = until_state(&s, &told, "waiting")["pending"][0]["id"].clone();
    let answered = now();
    let url = s.url(&format!("/runs/{told}/answers"));
    let (code, body, _) = call(
        "POST",
        &url,
        &[],
        Some(json!({"ask": ask, "answer": "provide", "value": "enough", "as": "owner"})),
    );
    assert_eq!(code, 200, "{body}");
    let at = now();
    let (code, body, _) = call(
        "POST",
        &s.url("/signals"),
        &[],
        Some(json!({"signal": "go", "value": "esc", "as": "owner"})),
    );
    assert_eq!(code, 201, "{body}");
    // What was at work is let end, and only then does each run.
    let v = until_state(&s, &told, "done");
    assert_eq!(v["output"], json!("told: enough"));
    assert!(when(&told, "race.won").unwrap() - answered < 900, "{v}");
    let v = until_state(&s, &raced, "done");
    assert_eq!(v["output"], json!("stopped: esc"));
    for id in [&raced, &beside] {
        let heard = when(id, "signal.received").unwrap_or_else(|| {
            std::thread::sleep(Duration::from_millis(300));
            when(id, "signal.received").expect("heard")
        });
        assert!(heard - at < 900, "{} ms", heard - at);
    }
    assert_eq!(
        until_state(&s, &beside, "done")["output"],
        json!("slept esc")
    );
}

/// A run that waits for a moment is played when its moment comes, and not at
/// the next look of the sweeper: a wait, a wait for a signal, a question with
/// a limit.
#[test]
fn a_parked_run_goes_on_at_its_moment() {
    let dir = project("moment");
    let runs = dir.join("runs");
    let env = [("LEASH_SWEEP_SECS", "600")];
    let s = serve(&dir, &runs, &[], &env);
    let took = |id: &str| -> u64 {
        let text = std::fs::read_to_string(runs.join(format!("{id}.jsonl"))).unwrap();
        let at = |l: &str| serde_json::from_str::<Value>(l).unwrap()["ts"].as_u64();
        at(text.lines().last().unwrap()).unwrap() - at(text.lines().next().unwrap()).unwrap()
    };
    let (hears, deadline, doze) = (
        start(&s, "hears", json!({})),
        start(&s, "deadline", json!({})),
        start(&s, "doze", json!({})),
    );
    assert_eq!(until_state(&s, &hears, "done")["output"], json!("nothing"));
    until_state(&s, &deadline, "failed");
    assert_eq!(until_state(&s, &doze, "done")["output"], json!("rested"));
    for (id, ms) in [(&hears, 2000), (&deadline, 2000), (&doze, 7000)] {
        let t = took(id);
        assert!((ms..ms + 2500).contains(&t), "{id} took {t} ms, not {ms}");
    }
    // One whose moment came while no server was there goes on at once.
    let id = start(&s, "hears", json!({}));
    until_state(&s, &id, "waiting");
    drop(s);
    std::thread::sleep(Duration::from_millis(2200));
    let s = serve(&dir, &runs, &[], &env);
    assert_eq!(until_state(&s, &id, "done")["output"], json!("nothing"));
}

/// A run that waits holds no place: with one place, and a run asleep in it,
/// the next is played at once.
#[test]
fn a_run_that_waits_leaves_its_place_to_one_that_works() {
    let dir = project("place");
    let runs = dir.join("runs");
    let s = serve(&dir, &runs, &["--max-runs", "1"], &[]);
    let naps: Vec<String> = (0..3).map(|_| start(&s, "doze", json!({}))).collect();
    let began = Instant::now();
    let id = start(&s, "echo", json!({"word": "me"}));
    assert_eq!(until_state(&s, &id, "done")["output"], json!("echo me"));
    assert!(began.elapsed() < Duration::from_secs(4), "{}", s.log());
    for id in &naps {
        until_state(&s, id, "done");
    }
    // And they slept side by side, not one after the other.
    assert!(began.elapsed() < Duration::from_secs(13), "{}", s.log());
}

/// A run that waits for a person while an agent, or a tool, is at work beside
/// the question is one under way: cut off there, it is gone on with.
#[test]
fn a_run_cut_off_beside_an_open_question_goes_on() {
    let dir = project("beside");
    let runs = dir.join("runs");
    let env = [("LEASH_SWEEP_SECS", "1"), ("LEASH_RESCAN_SECS", "2")];
    let out = |id: &str| {
        let k = kinds(&runs.join(format!("{id}.jsonl")));
        k.iter().filter(|k| *k == "call.done").count()
    };
    let until_called = |s: &Served, id: &str| {
        let began = Instant::now();
        while out(id) == 0 {
            assert!(began.elapsed() < Duration::from_secs(25), "{}", s.log());
            std::thread::sleep(Duration::from_millis(100));
        }
    };
    // By the next start, and by another server of the folder.
    let mut a = serve(&dir, &runs, &[], &env);
    let id = start(&a, "beside", json!({}));
    until_state(&a, &id, "waiting");
    a.child.kill().unwrap();
    a.child.wait().unwrap();
    assert_eq!(out(&id), 0);
    let mut b = serve(&dir, &runs, &[], &env);
    until_called(&b, &id);
    let c = serve(&dir, &runs, &[], &env);
    let other = start(&b, "beside", json!({}));
    until_state(&b, &other, "waiting");
    b.child.kill().unwrap();
    b.child.wait().unwrap();
    until_called(&c, &other);
    // Parked for good, neither is played again and again.
    std::thread::sleep(Duration::from_millis(1500));
    let said = |id: &str| {
        c.log()
            .matches(&format!("run {id} was left under way"))
            .count()
    };
    assert_eq!((said(&id), said(&other)), (0, 1), "{}", c.log());
}

/// A run that stands on a question time does nothing to is left alone until
/// something changes: with thousands of them, to play each again every half
/// minute is most of what the server would do.
#[test]
fn a_run_that_only_waits_for_a_person_is_not_played_again_and_again() {
    let dir = project("still");
    let runs = dir.join("runs");
    let env = [("LEASH_SWEEP_SECS", "1"), ("LEASH_RESCAN_SECS", "600")];
    let s = serve(&dir, &runs, &[], &env);
    let walks = || -> u64 {
        let (_, m, _) = call("GET", &s.url("/metrics"), &[], None);
        let line = m.as_str().unwrap().lines();
        let of = |l: &str| l.starts_with("leash_run_walks_total");
        line.filter(|l| of(l))
            .filter_map(|l| l.rsplit(' ').next()?.parse::<u64>().ok())
            .sum()
    };
    let id = start(&s, "words", json!({}));
    until_state(&s, &id, "waiting");
    // Seen once more by the sweep at most, then no more.
    std::thread::sleep(Duration::from_millis(2500));
    let before = walks();
    std::thread::sleep(Duration::from_secs(4));
    assert_eq!(walks(), before, "{}", s.log());
    // Beside it, one with a limit still ends when that has passed.
    let late = start(&s, "deadline", json!({}));
    until_state(&s, &late, "failed");
    // Answered by another process, on its journal alone, it goes on: to its
    // next question, and to its end.
    let journal = runs.join(format!("{id}.jsonl"));
    let journal = journal.to_string_lossy().to_string();
    let answer = |word: &str, with: Value| {
        let began = Instant::now();
        let open = loop {
            let open = leash::pending(&journal).unwrap();
            if !open.is_empty() {
                break open[0]["data"]["id"].as_str().unwrap().to_string();
            }
            assert!(began.elapsed() < Duration::from_secs(20), "{}", s.log());
            std::thread::sleep(Duration::from_millis(50));
        };
        leash::answer(&journal, &open, word, Some(with), "owner").unwrap();
        open
    };
    let first = answer("provide", json!("sent"));
    let began = Instant::now();
    while leash::pending(&journal).unwrap().is_empty() {
        assert!(began.elapsed() < Duration::from_secs(20), "{}", s.log());
        std::thread::sleep(Duration::from_millis(50));
    }
    let second = answer("provide", json!("today"));
    assert_ne!(first, second);
    let v = until_state(&s, &id, "done");
    assert_eq!(v["output"], json!("sent today"), "{v}");
}

#[test]
fn a_run_says_when_it_began_and_when_it_ended() {
    let dir = project("times");
    let runs = dir.join("runs");
    let s = serve(&dir, &runs, &[], &[]);
    let id = start(&s, "asks", json!({}));
    let waiting = until_state(&s, &id, "waiting");
    let began = waiting["started_at"]
        .as_u64()
        .expect("started_at while it waits");
    assert!(waiting["ended_at"].is_null(), "{waiting}");
    let (code, _, _) = call(
        "POST",
        &s.url(&format!("/runs/{id}/answers")),
        &[],
        Some(json!({"ask": "1.1", "answer": "approve", "as": "owner"})),
    );
    assert_eq!(code, 200);
    let done = until_state(&s, &id, "done");
    assert_eq!(done["started_at"].as_u64(), Some(began));
    let ended = done["ended_at"].as_u64().expect("ended_at once done");
    assert!(ended >= began, "{done}");
    // The list says the same, so a host need not read each run.
    let (_, list, _) = call("GET", &s.url("/runs?as=owner"), &[], None);
    let row = list["runs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == id.as_str())
        .unwrap_or_else(|| panic!("{list}"))
        .clone();
    assert_eq!(row["started_at"].as_u64(), Some(began), "{row}");
    assert_eq!(row["ended_at"].as_u64(), Some(ended), "{row}");
}

#[test]
fn an_answer_for_one_asking_never_answers_another() {
    let dir = project("asking");
    let runs = dir.join("runs");
    let s = serve(&dir, &runs, &[], &[]);
    let id = start(&s, "twice", json!({}));
    let first = until_state(&s, &id, "waiting");
    let ask = first["pending"][0].clone();
    assert_eq!(ask["n"].as_u64(), Some(0), "{first}");
    let q = ask["id"].as_str().unwrap().to_string();
    let answer = |q: &str, n: u64, a: &str| {
        call(
            "POST",
            &s.url(&format!("/runs/{id}/answers")),
            &[],
            Some(json!({"ask": q, "n": n, "answer": a, "as": "owner"})),
        )
    };
    // An asking that is not the one waiting is refused, and nothing is recorded.
    let (code, body, _) = answer(&q, 1, "approve");
    assert_eq!(code, 409, "{body}");
    let (_, still, _) = call("GET", &s.url(&format!("/runs/{id}?as=owner")), &[], None);
    assert_eq!(
        still["pending"][0]["id"].as_str(),
        Some(q.as_str()),
        "{still}"
    );
    let (code, body, _) = answer(&q, 0, "approve");
    assert_eq!(code, 200, "{body}");
    // Each turn of a loop asks under an id of its own.
    let deadline = Instant::now() + Duration::from_secs(20);
    let second = loop {
        let (_, v, _) = call("GET", &s.url(&format!("/runs/{id}?as=owner")), &[], None);
        if v["pending"][0]["id"].as_str().is_some_and(|p| p != q) {
            break v;
        }
        assert!(Instant::now() < deadline, "never asked again: {v}");
        std::thread::sleep(Duration::from_millis(100));
    };
    let q2 = second["pending"][0]["id"].as_str().unwrap().to_string();
    // The first answer, sent again late, is told it is recorded; another answer to it is a
    // conflict; neither answers the question now waiting.
    let (code, body, _) = answer(&q, 0, "approve");
    assert_eq!((code, body["again"].clone()), (200, json!(true)), "{body}");
    let (code, _, _) = answer(&q, 0, "reject");
    assert_eq!(code, 409);
    let (_, still, _) = call("GET", &s.url(&format!("/runs/{id}?as=owner")), &[], None);
    assert_eq!(
        still["pending"][0]["id"].as_str(),
        Some(q2.as_str()),
        "{still}"
    );
    let (code, body, _) = answer(&q2, 0, "approve");
    assert_eq!(code, 200, "{body}");
    let done = until_state(&s, &id, "done");
    assert_eq!(done["output"], "both", "{done}");
}

/// A question answered in words says what the words may be (`context.options`, or `text`), so
/// a host can draw it; an answer outside the options is refused to whoever gives it.
#[test]
fn a_question_in_words_says_what_it_takes() {
    let dir = project("words");
    let runs = dir.join("runs");
    let s = serve(&dir, &runs, &[], &[]);
    let id = start(&s, "words", json!({}));
    let first = until_state(&s, &id, "waiting");
    let ask = first["pending"][0].clone();
    assert_eq!(ask["choices"], json!(["provide"]), "{first}");
    assert_eq!(ask["context"]["wants"], "Said", "{first}");
    assert_eq!(
        ask["context"]["options"],
        json!(["sent", "not_yet"]),
        "{first}"
    );
    let q = ask["id"].as_str().unwrap().to_string();
    let answer = |q: &str, n: u64, v: &str| {
        call(
            "POST",
            &s.url(&format!("/runs/{id}/answers")),
            &[],
            Some(json!({"ask": q, "n": n, "answer": "provide", "value": v, "as": "owner"})),
        )
    };
    let next = |past: &dyn Fn(&Value) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let (_, v, _) = call("GET", &s.url(&format!("/runs/{id}?as=owner")), &[], None);
            if v["pending"][0].is_object() && !past(&v["pending"][0]) {
                break v;
            }
            assert!(Instant::now() < deadline, "never asked again: {v}");
            std::thread::sleep(Duration::from_millis(100));
        }
    };
    // Refused to whoever gives it: the question stays as it was.
    let (code, body, _) = answer(&q, 0, "maybe");
    assert_eq!(code, 400, "{body}");
    let why = body["error"].as_str().unwrap_or("");
    assert!(why.contains("sent") && why.contains("not_yet"), "{body}");
    let still = next(&|_| false);
    assert_eq!(
        (
            still["pending"][0]["id"].as_str(),
            still["pending"][0]["n"].as_u64()
        ),
        (Some(q.as_str()), Some(0)),
        "{still}"
    );
    let (code, body, _) = answer(&q, 0, "sent");
    assert_eq!(code, 200, "{body}");
    let words = next(&|p| p["id"] == q.as_str());
    let w = words["pending"][0].clone();
    assert_eq!(w["context"]["text"], json!(true), "{words}");
    assert_eq!(w["context"]["wants"], "Text", "{words}");
    assert!(w["context"]["options"].is_null(), "{words}");
    let (code, body, _) = answer(w["id"].as_str().unwrap(), 0, "2026-05-14 15:00");
    assert_eq!(code, 200, "{body}");
    let done = until_state(&s, &id, "done");
    assert_eq!(done["output"], "sent 2026-05-14 15:00", "{done}");

    // A person may decline a question in words (`reject`, said by `context.declines`): only a
    // role that may answer it, and the step ends as a refused approval does.
    let id = start(&s, "words", json!({}));
    let first = until_state(&s, &id, "waiting");
    let ask = first["pending"][0].clone();
    assert_eq!(ask["context"]["declines"], json!(true), "{first}");
    let q = ask["id"].as_str().unwrap().to_string();
    let decline = |role: &str| {
        call(
            "POST",
            &s.url(&format!("/runs/{id}/answers")),
            &[],
            Some(json!({"ask": q, "n": 0, "answer": "reject", "as": role})),
        )
    };
    let (code, body, _) = decline("finance");
    assert_ne!(code, 200, "{body}");
    let (code, body, _) = decline("owner");
    assert_eq!(code, 200, "{body}");
    let failed = until_state(&s, &id, "failed");
    assert!(failed.to_string().contains("declined by owner"), "{failed}");
}

/// A service and an agent in one, on a port of its own: `/agent` asks for one mail and then
/// hands in, `/send` keeps what it is given.
fn mail_and_agent() -> (u16, std::sync::Arc<std::sync::Mutex<Vec<Value>>>) {
    let sent: std::sync::Arc<std::sync::Mutex<Vec<Value>>> = Default::default();
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let kept = sent.clone();
    std::thread::spawn(move || {
        let mut turns = 0;
        for c in l.incoming() {
            let Ok(mut c) = c else { continue };
            let mut got = vec![];
            let mut buf = [0u8; 4096];
            let (path, body) = loop {
                let n = c.read(&mut buf).unwrap_or(0);
                got.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&got).to_string();
                if let Some((head, body)) = text.split_once("\r\n\r\n") {
                    let len = head
                        .lines()
                        .filter_map(|l| l.split_once(':'))
                        .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
                        .and_then(|(_, v)| v.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    if body.len() >= len {
                        let path = head.split(' ').nth(1).unwrap_or("").to_string();
                        break (path, body.to_string());
                    }
                }
                if n == 0 {
                    break (String::new(), String::new());
                }
            };
            let answer = if path == "/agent" {
                turns += 1;
                match turns {
                    1 => json!({"text": "", "calls": [{"name": "send",
                        "args": {"to": "ann@example.com", "body": "Soon"}}]}),
                    _ => {
                        json!({"text": "", "calls": [{"name": "submit", "args": {"said": "done"}}]})
                    }
                }
            } else {
                kept.lock()
                    .unwrap()
                    .push(serde_json::from_str(&body).unwrap_or(Value::Null));
                json!("sent")
            }
            .to_string();
            let _ = write!(
                c,
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}",
                answer.len()
            );
        }
    });
    (port, sent)
}

#[test]
fn edits_given_with_a_yes_survive_a_kill_before_the_call_and_reach_the_tool_once() {
    let dir = project("edits");
    let (port, sent) = mail_and_agent();
    let more = format!(
        r#"
agent writer {{ provider: http  url: "http://127.0.0.1:{port}/agent" }}
api mail {{
  url: "http://127.0.0.1:{port}"
  tool send(to: Text, body: Text) -> Text post "/send" "Send an email."
}}
policy {{ approve tool_call mail.send by owner queued }}
workflow writes() -> Text {{
  agent: writer
  access {{ run: [owner]  decide: [owner] }}
  task write -> said: Text {{
    goal: "Write to Ann."
    tools: [send]
    ensure said.exists
  }}
  return said
}}
"#
    );
    std::fs::write(dir.join("main.leash"), format!("{}{more}", program())).unwrap();
    let runs = dir.join("runs");
    let one = ["--max-runs", "1"];
    let mut a = serve(&dir, &runs, &one, &[]);
    let id = start(&a, "writes", json!({}));
    let parent = until_state(&a, &id, "done");
    let child = parent["queued"][0]["child"].as_str().unwrap().to_string();
    let at = until_state(&a, &child, "waiting");
    let ask = &at["pending"][0];
    assert_eq!(ask["context"]["edits"], true, "{at}");
    // The one place is taken, so the decision is recorded and the call waits behind.
    start(&a, "slow", json!({"secs": "20"}));
    std::thread::sleep(Duration::from_millis(500));
    let url = a.url(&format!("/runs/{child}/answers"));
    let say = |edits: Value| {
        try_call(
            "POST",
            &url,
            &[],
            Some(
                json!({"ask": ask["id"], "n": 0, "as": "owner", "who": "ana",
                "answer": "approve", "edits": edits}),
            ),
        )
        .unwrap()
    };
    // Edits the tool does not take are refused, and the question stays open.
    let (code, body, _) = say(json!({"cc": "x"}));
    assert_eq!(code, 400, "{body}");
    assert!(body["error"].as_str().unwrap().contains("takes no `cc`"));
    let (code, body, _) = say(json!({"body": "Tomorrow"}));
    assert_eq!((code, &body["recorded"]), (200, &json!(true)), "{body}");
    // The same again (a retry) is the same answer; other edits are another.
    let (code, body, _) = say(json!({"body": "Tomorrow"}));
    assert_eq!((code, &body["again"]), (200, &json!(true)), "{body}");
    assert_eq!(say(json!({"body": "Never"})).0, 409);
    assert!(sent.lock().unwrap().is_empty(), "not made yet");
    a.signal(KILL);
    a.ended_within(5).unwrap();
    let journal = runs.join(format!("{child}.jsonl"));
    assert!(!kinds(&journal).contains(&"tool.called".to_string()));
    let b = serve(&dir, &runs, &[], &[]);
    let done = until_state(&b, &child, "done");
    assert_eq!(done["output"]["edited"], json!(["body"]), "{done}");
    drop(b);
    let c = serve(&dir, &runs, &[], &[]);
    until_state(&c, &child, "done");
    assert_eq!(
        *sent.lock().unwrap(),
        vec![json!({"to": "ann@example.com", "body": "Tomorrow"})]
    );
    let audit = Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(["audit"])
        .arg(&dir)
        .arg(&journal)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&audit.stdout).to_string();
    assert!(
        said.contains("mail.send(to: ann@example.com, body: Tomorrow)  approved by ana (owner), who changed body (was: Soon)"),
        "{said}"
    );
    assert!(said.contains("chain: intact"), "{said}");
}
