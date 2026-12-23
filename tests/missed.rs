//! A scheduled moment the tenant's quota refused outlives the server, and one
//! that will never begin is on the tenant's list as missed. It was kept in the
//! memory of the clock alone: a server that stopped while the hour was full
//! lost the day's run without a word, and one the day's quota refused was a
//! line in a log nobody of the tenant reads.

use serde_json::{json, Value};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!("leash-missed-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn now() -> u64 {
    leash::inbox::now_ms()
}

/// `leash serve` in a process of its own, killed when it is dropped.
struct Served {
    child: std::process::Child,
    base: String,
}

impl Drop for Served {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn serve(program: &Path, runs: &Path, grace: u32) -> Served {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let child = std::process::Command::new(env!("CARGO_BIN_EXE_leash"))
        .arg("serve")
        .arg(program)
        .args(["--port", &port.to_string(), "--runs"])
        .arg(runs)
        .env("LEASH_SCHEDULE_GRACE_SECS", grace.to_string())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    for _ in 0..300 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Served {
        child,
        base: format!("http://127.0.0.1:{port}"),
    }
}

/// A program with one run a `window` and a schedule of a minute ago, its runs
/// folder, and the folder of the tenant `acme`, whose window is full.
fn full(name: &str, window: &str, more: &str) -> (PathBuf, PathBuf, PathBuf) {
    let program = dir(&format!("{name}-program"));
    let runs = dir(&format!("{name}-runs"));
    let acme = runs.join("tenants/acme");
    std::fs::create_dir_all(&acme).unwrap();
    let was = chrono::DateTime::from_timestamp_millis(now() as i64 - 60_000).unwrap();
    std::fs::write(
        program.join("main.leash"),
        format!(
            r#"
use roles {{ owner }}
quota {{ runs 1 per {window} }}
workflow daily() -> Text {{
  access {{ run: [owner]  watch: [owner] }}
  schedule cron "{} * * *" as owner
  return "made"
}}
{more}"#,
            was.format("%M %H")
        ),
    )
    .unwrap();
    std::fs::write(runs.join(".clock"), (now() - 180_000).to_string()).unwrap();
    std::fs::write(acme.join("quota.starts"), format!("{}\n", now())).unwrap();
    (program, runs, acme)
}

/// The runs the tenant's list shows of a workflow.
fn listed(s: &Served, workflow: &str) -> Vec<Value> {
    let url = format!("{}/tenants/acme/runs?as=owner", s.base);
    let text = ureq::get(&url).call().unwrap().into_string().unwrap();
    let v: Value = serde_json::from_str(&text).unwrap();
    let list = v["runs"].as_array().or(v.as_array()).unwrap().clone();
    list.into_iter()
        .filter(|r| r["workflow"] == workflow)
        .collect()
}

fn detail(s: &Served, run: &Value) -> Value {
    let id = run["id"].as_str().unwrap();
    let url = format!("{}/tenants/acme/runs/{id}?as=owner", s.base);
    serde_json::from_str(&ureq::get(&url).call().unwrap().into_string().unwrap()).unwrap()
}

fn until(what: &str, secs: u64, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(secs);
    while !f() {
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn starts(acme: &Path) -> usize {
    std::fs::read_to_string(acme.join("quota.starts"))
        .unwrap()
        .lines()
        .count()
}

#[test]
fn a_moment_a_full_window_refused_begins_once_after_a_restart() {
    let rest = 60_000 - now() % 60_000;
    if rest < 30_000 {
        std::thread::sleep(Duration::from_millis(rest + 50));
    }
    let (program, runs, acme) = full("restart", "1m", "");
    let turns = now() - now() % 60_000 + 60_000;
    let s = serve(&program, &runs, 900);
    std::thread::sleep(Duration::from_secs(8));
    assert!(listed(&s, "daily").is_empty(), "the window is full");
    drop(s);
    // The next server comes when the moment itself is past its grace.
    let s = serve(&program, &runs, 1);
    until("the day's run", 80, || {
        listed(&s, "daily").iter().any(|r| r["state"] == "done")
    });
    assert!(now() >= turns);
    assert_eq!(starts(&acme), 2, "counted once");
    // And a third does not begin it again.
    drop(s);
    let s = serve(&program, &runs, 900);
    std::thread::sleep(Duration::from_secs(8));
    assert_eq!(listed(&s, "daily").len(), 1);
    assert_eq!(starts(&acme), 2);
}

#[test]
fn a_moment_that_waited_too_long_is_listed_as_missed() {
    let rest = 60_000 - now() % 60_000;
    if rest < 20_000 {
        std::thread::sleep(Duration::from_millis(rest + 50));
    }
    let (program, runs, acme) = full("late", "1m", "");
    let s = serve(&program, &runs, 900);
    std::thread::sleep(Duration::from_secs(8));
    drop(s);
    // No server for two hours.
    let kept = acme.join(".schedules.json");
    let mut v: Value = serde_json::from_str(&std::fs::read_to_string(&kept).unwrap()).unwrap();
    let at = v["held"][0]["at"].as_i64().unwrap();
    v["held"][0]["at"] = json!(at - 7_200_000);
    std::fs::write(&kept, v.to_string()).unwrap();
    let s = serve(&program, &runs, 900);
    until("it is told", 20, || {
        listed(&s, "daily").iter().any(|r| r["state"] == "failed")
    });
    let r = detail(&s, &listed(&s, "daily")[0]);
    assert!(r["reason"].as_str().unwrap().starts_with("missed: "), "{r}");
    assert_eq!(starts(&acme), 1, "a run that never began is not counted");
}

#[test]
fn a_moment_a_full_day_refused_is_listed_as_missed_and_said_once() {
    // A window that does not turn while the test looks, whatever the hour.
    let (program, runs, acme) = full(
        "day",
        "365d",
        r#"workflow often() -> Text {
  access { run: [owner]  watch: [owner] }
  schedule cron "* * * * *" as owner
  return "made"
}
"#,
    );
    let s = serve(&program, &runs, 900);
    until("both are told", 30, || {
        listed(&s, "daily").iter().any(|r| r["state"] == "failed")
            && listed(&s, "often").iter().any(|r| r["state"] == "failed")
    });
    let r = detail(&s, &listed(&s, "daily")[0]);
    let why = r["reason"].as_str().unwrap();
    assert!(
        why.starts_with("missed: ") && why.contains("the quota is 1"),
        "{r}"
    );
    assert_eq!(r["origin"]["missed"], json!(true), "{r}");
    // Every minute's moment is refused till the window turns: said once, not
    // a failed run a minute, by the next server too.
    std::thread::sleep(Duration::from_secs(66));
    assert_eq!(listed(&s, "often").len(), 1);
    drop(s);
    let s = serve(&program, &runs, 900);
    std::thread::sleep(Duration::from_secs(8));
    assert_eq!(listed(&s, "often").len(), 1);
    assert_eq!(listed(&s, "daily").len(), 1);
    assert_eq!(starts(&acme), 1, "none of them is counted");
}
