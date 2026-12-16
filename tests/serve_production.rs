//! `leash serve` as production runs it: the real binary, stopped by signals,
//! killed, restarted, crowded, fed what is not HTTP, watched by `/metrics`.
#![cfg(unix)]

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
    std::fs::write(dir.join("main.leash"), PROGRAM).unwrap();
    dir
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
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
        unsafe { libc::kill(self.child.id() as i32, sig) };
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
        assert!(began.elapsed() < Duration::from_secs(20), "never up: {}", s.log());
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn try_call(
    method: &str,
    url: &str,
    headers: &[(&str, &str)],
    body: Option<Value>,
) -> Result<(u16, Value, Vec<(String, String)>), String> {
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
        .map(|h| (h.to_ascii_lowercase(), resp.header(h).unwrap_or("").to_string()))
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
    heads.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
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
        assert!(began.elapsed() < Duration::from_secs(30), "never {state}: {v}\n{}", s.log());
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

/// Raw bytes in, the whole answer out.
fn raw(port: u16, bytes: &[u8]) -> String {
    let mut c = TcpStream::connect(("127.0.0.1", port)).unwrap();
    c.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let _ = c.write_all(bytes);
    let mut out = vec![];
    let _ = c.read_to_end(&mut out);
    String::from_utf8_lossy(&out).to_string()
}

#[test]
fn sigterm_lets_the_walk_end_refuses_new_work_and_the_run_goes_on_after_a_restart() {
    let dir = project("term");
    let runs = dir.join("runs");
    let mut a = serve(&dir, &runs, &[], &[]);
    let id = start(&a, "slow", json!({"secs": "2"}));
    std::thread::sleep(Duration::from_millis(400));
    a.signal(libc::SIGTERM);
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
    let st = a.ended_within(15).unwrap_or_else(|| panic!("never stopped: {}", a.log()));
    assert!(st.success(), "{st}: {}", a.log());
    assert!(a.log().contains("stopping"), "{}", a.log());
    let journal = runs.join(format!("{id}.jsonl"));
    let k = kinds(&journal);
    assert_eq!(k.iter().filter(|k| *k == "tool.returned").count(), 1, "{k:?}");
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
    assert_eq!(v["output"], "slept\n");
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
    a.signal(libc::SIGKILL);
    a.ended_within(5).unwrap();
    let journal = runs.join(format!("{id}.jsonl"));
    assert!(kinds(&journal).contains(&"tool.called".to_string()));
    assert!(!kinds(&journal).contains(&"tool.returned".to_string()));
    let b = serve(&dir, &runs, &[], &[]);
    until_state(&b, &id, "waiting");
    assert!(b.log().contains(&format!("resuming run {id}")), "{}", b.log());
    let k = kinds(&journal);
    assert_eq!(k.iter().filter(|k| *k == "tool.returned").count(), 1, "{k:?}");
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
    a.signal(libc::SIGTERM);
    assert!(a.ended_within(15).is_some(), "{}", a.log());
    // The first walked to its question; the second never began, and is kept.
    assert_eq!(kinds(&runs.join(format!("{first}.jsonl"))).last().map(String::as_str), Some("ask.waiting"));
    assert_eq!(std::fs::metadata(&journal).unwrap().len(), 0);
    let b = serve(&dir, &runs, &[], &[]);
    until_state(&b, &second, "waiting");
    assert!(!runs.join(format!("{second}.jsonl.launch")).exists());
    assert!(b.log().contains(&format!("beginning run {second}")), "{}", b.log());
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
    assert_eq!(k.iter().filter(|k| *k == "tool.returned").count(), 1, "{k:?}");
    assert!(b.log().contains("another process"), "{}", b.log());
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
    let (code, v, _) = call("POST", &a.url("/runs"), &[("Idempotency-Key", "order-17")], Some(body.clone()));
    assert_eq!((code, v["new"].clone()), (201, json!(true)), "{v}");
    let id = v["id"].as_str().unwrap().to_string();
    let (code, v, _) = call("POST", &a.url("/runs"), &[("Idempotency-Key", "order-17")], Some(body.clone()));
    assert_eq!((code, v["id"].as_str(), v["new"].clone()), (200, Some(id.as_str()), json!(false)));
    // The same key for another workflow is a conflict.
    let (code, _, _) = call(
        "POST",
        &a.url("/runs"),
        &[("Idempotency-Key", "order-17")],
        Some(json!({"workflow": "slow", "as": "owner"})),
    );
    assert_eq!(code, 409);
    // An endpoint's key too: the server's secret is kept in the folder.
    let (code, e1, _) = call("POST", &a.url("/echo"), &[("Idempotency-Key", "k1")], Some(json!({"inputs": {}})));
    assert_eq!(code, 201, "{e1}");
    a.signal(libc::SIGTERM);
    a.ended_within(10).unwrap();
    let b = serve(&dir, &runs, &[], &[]);
    let (code, v, _) = call("POST", &b.url("/runs"), &[("Idempotency-Key", "order-17")], Some(body));
    assert_eq!((code, v["id"].as_str()), (200, Some(id.as_str())), "{v}");
    let (code, e2, _) = call("POST", &b.url("/echo"), &[("Idempotency-Key", "k1")], Some(json!({"inputs": {}})));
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
    // Two callers that hold a line and say nothing.
    let idle: Vec<TcpStream> = (0..2)
        .map(|_| TcpStream::connect(("127.0.0.1", s.port)).unwrap())
        .collect();
    std::thread::sleep(Duration::from_millis(300));
    let answer = raw(s.port, b"GET /health HTTP/1.1\r\nhost: localhost\r\n\r\n");
    assert!(answer.starts_with("HTTP/1.1 503"), "{answer}");
    assert!(answer.to_ascii_lowercase().contains("retry-after: 1"), "{answer}");
    drop(idle);
    std::thread::sleep(Duration::from_millis(300));
    let (code, _, _) = call("GET", &s.url("/health"), &[], None);
    assert_eq!(code, 200);
    let (_, m, _) = call("GET", &s.url("/metrics"), &[], None);
    assert!(
        m.as_str().unwrap().contains("leash_http_refused_total{reason=\"connections\"} 1"),
        "{m}"
    );
}

#[test]
fn a_caller_that_trickles_its_head_is_cut_off() {
    let dir = project("slowloris");
    let runs = dir.join("runs");
    let s = serve(&dir, &runs, &[], &[]);
    let mut c = TcpStream::connect(("127.0.0.1", s.port)).unwrap();
    c.set_read_timeout(Some(Duration::from_millis(500))).unwrap();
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
    let a = raw(p, b"POST /runs HTTP/1.1\r\ncontent-length: 99999999999\r\n\r\n");
    assert!(a.starts_with("HTTP/1.1 400") || a.starts_with("HTTP/1.1 413"), "{a}");
    let a = raw(p, b"POST /runs HTTP/1.1\r\ncontent-length: 17000000\r\n\r\n");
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
    for path in ["/runs", "/runs/x/answers", "/runs/../../etc/passwd/answers", "/signals/x", "/echo", "/rules/x", "/runs/x/cancel"] {
        for b in &bodies {
            let mut req = format!("POST {path} HTTP/1.1\r\nhost: localhost\r\ncontent-length: {}\r\n\r\n", b.len()).into_bytes();
            req.extend_from_slice(b);
            let a = raw(p, &req);
            let code: u16 = a.get(9..12).and_then(|c| c.parse().ok()).unwrap_or(0);
            // Refused, or (an endpoint that takes no input) begun: never a 5xx.
            assert!((200..500).contains(&code), "{path} {:?}: {a}", String::from_utf8_lossy(&b[..b.len().min(40)]));
        }
    }
    for path in ["/runs/%00", "/runs/..%2f..%2fetc", "/runs/a/b/c/d/e", "/%ff%fe", "/runs?state=%zz&as=%", "/tenants/../runs"] {
        let a = raw(p, format!("GET {path} HTTP/1.1\r\nhost: localhost\r\n\r\n").as_bytes());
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
    let mut rest = String::new();
    let _ = c.read_to_string(&mut rest);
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
    let (_, _, heads) = call("GET", &s.url("/workflows"), &[("x-request-id", "abc-123")], None);
    assert_eq!(header(&heads, "x-request-id"), Some("abc-123"));
    let (_, _, heads) = call("GET", &s.url("/nothing"), &[("x-request-id", "has spaces in it")], None);
    let made = header(&heads, "x-request-id").unwrap();
    assert!(made.len() == 16 && made.bytes().all(|b| b.is_ascii_hexdigit()), "{made}");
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
        c.set_read_timeout(Some(Duration::from_millis(800))).unwrap();
        let extra = last.map(|l| format!("last-event-id: {l}\r\n")).unwrap_or_default();
        write!(c, "GET /runs/{id}/events HTTP/1.1\r\nhost: localhost\r\n{extra}\r\n").unwrap();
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

#[test]
fn metrics_and_tokens_old_and_new() {
    let dir = project("metrics");
    let runs = dir.join("runs");
    let s = serve(&dir, &runs, &[], &[("LEASH_TOKEN", "new-token"), ("LEASH_TOKEN_PREVIOUS", "old-token")]);
    for (t, want) in [("new-token", 200), ("old-token", 200), ("other", 401), ("new-token-", 401), ("", 401)] {
        let auth = format!("Bearer {t}");
        let (code, _, _) = call("GET", &s.url("/workflows"), &[("authorization", &auth)], None);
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
    let (code, m, heads) = call("GET", &s.url("/metrics"), &[("authorization", "Bearer old-token")], None);
    assert_eq!(code, 200);
    assert!(header(&heads, "content-type").unwrap().starts_with("text/plain"));
    let m = m.as_str().unwrap().to_string();
    for want in [
        "leash_http_requests_total{method=\"GET\",code=\"401\"}",
        "leash_runs_started_total 1",
        "leash_tool_calls_total{tool=\"leash.run_shell\"} 1",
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
    call("GET", &s.url("/workflows"), &[("x-request-id", "req-42")], None);
    start(&s, "asks", json!({}));
    s.signal(libc::SIGTERM);
    assert!(s.ended_within(10).unwrap().success());
    let log = s.log();
    let lines: Vec<Value> = log
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap_or_else(|_| panic!("not JSON: {l}")))
        .collect();
    assert!(lines.iter().all(|l| l["ts"].is_string() && l["level"].is_string() && l["msg"].is_string()), "{log}");
    assert!(
        lines.iter().any(|l| l["msg"] == "request" && l["request_id"] == "req-42" && l["status"] == 200 && l["path"] == "/workflows"),
        "{log}"
    );
    assert!(lines.iter().any(|l| l["msg"].as_str().unwrap().starts_with("serving")), "{log}");
    assert!(lines.iter().any(|l| l["msg"].as_str().unwrap().starts_with("stopped")), "{log}");
}

#[test]
fn a_second_signal_stops_at_once() {
    let dir = project("twice");
    let runs = dir.join("runs");
    let mut s = serve(&dir, &runs, &["--drain-timeout", "60"], &[]);
    start(&s, "slow", json!({"secs": "20"}));
    std::thread::sleep(Duration::from_millis(400));
    s.signal(libc::SIGTERM);
    std::thread::sleep(Duration::from_millis(300));
    assert!(s.child.try_wait().unwrap().is_none());
    s.signal(libc::SIGINT);
    let st = s.ended_within(5).expect("a second signal stops it");
    assert_eq!(st.code(), Some(130));
}

#[test]
fn the_drain_time_is_a_limit() {
    let dir = project("deadline");
    let runs = dir.join("runs");
    let mut s = serve(&dir, &runs, &["--drain-timeout", "1"], &[]);
    let id = start(&s, "slow", json!({"secs": "20"}));
    std::thread::sleep(Duration::from_millis(400));
    let began = Instant::now();
    s.signal(libc::SIGTERM);
    let st = s.ended_within(10).expect("stopped at the end of the drain time");
    assert!(st.success());
    assert!(began.elapsed() < Duration::from_secs(5));
    assert!(s.log().contains("left in their journals"), "{}", s.log());
    assert!(!kinds(&runs.join(format!("{id}.jsonl"))).contains(&"tool.returned".to_string()));
}
