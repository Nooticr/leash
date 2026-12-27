//! What somebody waits for goes first. A tenant's runs begun by events and
//! schedules used up its hour, and "Run now" was refused until the next; a
//! run asked for stood behind every one that waited for a place; and a
//! scheduled moment the quota refused was gone, with a line in a log. A start
//! asked for over HTTP, a run that was answered and one of an `ahead`
//! listener are counted, not refused by a window shorter than a day, and go
//! before the tenant's other runs, never before another tenant's turn. In a
//! binary of its own: it sets the process's variables.

use leash::Program;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!("leash-asked-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn now() -> u64 {
    leash::inbox::now_ms()
}

fn serve(src: &str, runs: &Path) -> String {
    std::env::set_var("LEASH_READY_SECS", "1");
    let program = Program::parse(src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let runs = runs.to_string_lossy().to_string();
    std::thread::spawn(move || {
        leash::serve::serve(program, &runs, &format!("127.0.0.1:{port}")).unwrap();
    });
    for _ in 0..300 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    format!("http://127.0.0.1:{port}")
}

fn call(method: &str, url: &str, body: Option<Value>) -> (u16, Value) {
    let req = ureq::request(method, url).timeout(Duration::from_secs(20));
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
    (status, serde_json::from_str(&text).unwrap_or(Value::Null))
}

fn start(base: &str, workflow: &str) -> (u16, Value) {
    call(
        "POST",
        &format!("{base}/runs"),
        Some(json!({"workflow": workflow, "inputs": {}, "as": "owner"})),
    )
}

fn signal(base: &str, value: &str) -> (u16, Value) {
    call(
        "POST",
        &format!("{base}/signals"),
        Some(json!({"signal": "nudge", "value": value, "as": "owner"})),
    )
}

fn until(what: &str, secs: u64, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(secs);
    while !f() {
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// `n` starts of the tenant's, just now.
fn used_up(runs: &Path, n: usize) {
    std::fs::write(runs.join("quota.starts"), format!("{}\n", now()).repeat(n)).unwrap();
}

/// Not at the very end of a window of `ms`: what the test counts stays in it.
fn early_in(ms: u64, left: u64) {
    let rest = ms - now() % ms;
    if rest < left {
        std::thread::sleep(Duration::from_millis(rest + 50));
    }
}

const SHOP: &str = r#"
use roles { owner }
QUOTA
signal nudge: Text
type Job { key: Text }
queue jobs: Job by key
queue chores: Job by key
workflow main() -> Text {
  access { run: [owner]  watch: [owner] }
  return "done"
}
workflow put() -> Text {
  access { run: [owner]  watch: [owner] }
  add chores Job { key: "c" }
  add jobs Job { key: "a" }
  return "put"
}
workflow on_nudge(n: Text) -> Text {
  on signal nudge as owner
  return n
}
workflow answer_owner() -> Text {
  on ready jobs as owner ahead
  for j in jobs.ready { close jobs j done "seen" }
  return "answered"
}
workflow chore() -> Text {
  on ready chores as owner
  for j in chores.ready { close chores j done "seen" }
  return "did it"
}
"#;

fn begun(runs: &Path, prefix: &str) -> bool {
    std::fs::read_dir(runs).unwrap().flatten().any(|e| {
        let n = e.file_name().to_string_lossy().to_string();
        n.starts_with(prefix) && n.ends_with(".jsonl") && e.metadata().is_ok_and(|m| m.len() > 0)
    })
}

#[test]
fn a_run_asked_for_begins_in_a_full_hour_and_not_in_a_full_day() {
    early_in(3_600_000, 40_000);
    let runs = dir("full-hour");
    used_up(&runs, 3);
    let base = serve(
        &SHOP.replace("QUOTA", "quota { runs 3 per hour  runs 6 per day }"),
        &runs,
    );
    let (code, v) = signal(&base, "x");
    assert_eq!(code, 429, "an event's run is refused in a full hour: {v}");
    let (code, v) = start(&base, "main");
    assert_eq!(code, 201, "one asked for begins: {v}");
    // So does what waits in a queue the owner waits for; a chore does not.
    let (code, v) = start(&base, "put");
    assert_eq!(code, 201, "{v}");
    until("the owner's queue is worked", 20, || {
        begun(&runs, "ready-answer_owner-")
    });
    std::thread::sleep(Duration::from_secs(3));
    assert!(!begun(&runs, "ready-chore-"), "a chore waits for the hour");
    // Each was counted: the day is full now, and holds for everybody.
    let starts = std::fs::read_to_string(runs.join("quota.starts")).unwrap();
    assert_eq!(starts.lines().count(), 6, "{starts}");
    let (code, v) = start(&base, "main");
    assert_eq!(code, 429, "a full day is full for everybody: {v}");
    assert!(v["error"].as_str().unwrap().contains("this day"), "{v}");
}

/// A service that takes a second to answer, and what it was asked, in order.
fn slow() -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(vec![]));
    let sink = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut line = String::new();
            let _ = BufReader::new(&stream).read_line(&mut line);
            let what = line.split_whitespace().nth(1).unwrap_or("").to_string();
            sink.lock().unwrap().push(what);
            std::thread::sleep(Duration::from_secs(1));
            let mut out = &stream;
            let _ = write!(
                out,
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 4\r\nconnection: close\r\n\r\n\"ok\""
            );
        }
    });
    (url, seen)
}

#[test]
fn a_run_asked_for_and_one_answered_go_before_the_eight_that_wait() {
    let (url, seen) = slow();
    let runs = dir("ahead");
    let src = format!(
        r#"
use roles {{ owner }}
quota {{ concurrent 1 }}
signal nudge: Text
api svc {{
  url: "{url}"
  tool labour(who: Text) -> Text  get "/{{who}}"  "Works a second."
}}
workflow main() -> Text {{
  access {{ run: [owner]  watch: [owner] }}
  call labour(who: "asked") -> r: Text
  return r
}}
workflow decide() -> Text {{
  access {{ run: [owner]  watch: [owner]  decide: [owner] }}
  ask owner -> said: Approval {{ label: "Go on?" }}
  call labour(who: "answered") -> r: Text
  return r
}}
workflow on_nudge(n: Text) -> Text {{
  on signal nudge as owner
  call labour(who: n) -> r: Text
  return r
}}
"#
    );
    let base = serve(&src, &runs);
    // One that waits on the owner.
    let (code, v) = start(&base, "decide");
    assert_eq!(code, 201, "{v}");
    let asking = v["id"].as_str().unwrap().to_string();
    let mut ask = Value::Null;
    until("it asks", 10, || {
        let (_, v) = call("GET", &format!("{base}/runs/{asking}?as=owner"), None);
        ask = v["pending"][0]["id"].clone();
        ask.is_string()
    });
    // One plays and eight wait.
    for i in 0..9 {
        let (code, v) = signal(&base, &format!("n{i}"));
        assert_eq!(code, 201, "{v}");
    }
    until("the first plays", 10, || !seen.lock().unwrap().is_empty());
    let (code, v) = start(&base, "main");
    assert_eq!(code, 201, "{v}");
    let (code, v) = call(
        "POST",
        &format!("{base}/runs/{asking}/answers"),
        Some(json!({"ask": ask, "answer": "approve", "as": "owner"})),
    );
    assert_eq!(code, 200, "{v}");
    until("all have worked", 120, || seen.lock().unwrap().len() == 11);
    let order = seen.lock().unwrap().clone();
    let at = |w: &str| order.iter().position(|x| x == w).unwrap();
    // First come, first served among themselves; the one that played when
    // they came (and at most the one it gave way to) is before them.
    assert!(at("/asked") <= 2, "{order:?}");
    assert_eq!(at("/answered"), at("/asked") + 1, "{order:?}");
}

#[test]
fn a_run_answered_while_it_stands_in_line_goes_ahead() {
    let gate = Arc::new(leash::tenant::Gate::new(Some(1)));
    let order = Arc::new(Mutex::new(vec![]));
    let held = gate.take("acme", 1);
    let mut all = vec![];
    for run in ["a", "b", "c"] {
        let (g, o) = (gate.clone(), order.clone());
        all.push(std::thread::spawn(move || {
            let _p = g.take_for("acme", 1, None, run, || false);
            o.lock().unwrap().push(run);
        }));
        std::thread::sleep(Duration::from_millis(50));
    }
    gate.hurry("acme", "c");
    drop(held);
    all.into_iter().for_each(|t| t.join().unwrap());
    assert_eq!(*order.lock().unwrap(), ["c", "a", "b"]);
}

#[test]
fn one_tenants_asked_runs_never_go_before_anothers_turn() {
    // heavy has had one place and asks for three runs more; light has one
    // that began by itself. light is next all the same.
    let gate = Arc::new(leash::tenant::Gate::new(Some(1)));
    let order = Arc::new(Mutex::new(vec![]));
    let held = gate.take("heavy", 1);
    let mut all = vec![];
    for (tenant, run, ahead) in [
        ("heavy", "h-event", false),
        ("heavy", "h1", true),
        ("heavy", "h2", true),
        ("light", "l-event", false),
    ] {
        let (g, o) = (gate.clone(), order.clone());
        all.push(std::thread::spawn(move || {
            let _p = g.take_for(tenant, 1, None, run, || ahead);
            o.lock().unwrap().push(run);
        }));
        std::thread::sleep(Duration::from_millis(50));
    }
    drop(held);
    all.into_iter().for_each(|t| t.join().unwrap());
    assert_eq!(*order.lock().unwrap(), ["l-event", "h1", "h2", "h-event"]);
}

static ONCE: AtomicUsize = AtomicUsize::new(0);

#[test]
fn a_scheduled_moment_refused_by_the_quota_begins_once_the_window_turns() {
    // The moment was a minute ago, while no server ran; the window (a minute)
    // is full as this one starts, and turns within the minute.
    assert_eq!(ONCE.fetch_add(1, Ordering::SeqCst), 0);
    early_in(60_000, 20_000);
    let runs = dir("schedule");
    let was = chrono::DateTime::from_timestamp_millis(now() as i64 - 60_000).unwrap();
    std::fs::write(runs.join(".clock"), (now() - 180_000).to_string()).unwrap();
    used_up(&runs, 1);
    let turns = now() - now() % 60_000 + 60_000;
    let _base = serve(
        &format!(
            r#"
use roles {{ owner }}
quota {{ runs 1 per 1m }}
workflow daily() -> Text {{
  schedule cron "{} * * *" as owner
  return "made"
}}
"#,
            was.format("%M %H")
        ),
        &runs,
    );
    // Looked at and refused while the window is full.
    std::thread::sleep(Duration::from_secs(7));
    if now() < turns {
        assert!(!begun(&runs, "sched"), "refused while the window is full");
    }
    until("the day's run", 75, || begun(&runs, "sched"));
    assert!(now() >= turns);
    let starts = std::fs::read_to_string(runs.join("quota.starts")).unwrap();
    assert_eq!(starts.lines().count(), 2, "{starts}");
}
