//! A workflow that begins when work is ready in a queue (`on ready`), whose
//! runs keep failing before they take the work, is held back: once a run
//! failed, the next waits a while, longer after each failure in a row (an
//! hour at most). It was begun again at every look, every ten seconds, for as
//! long as the work stayed there: a role paused on its server failed a run
//! every ten seconds, all night. The hold is read from the journals, so a
//! server started again holds back as the one before did; work added or
//! changed after the last failed run lets it go at once; `GET /listeners`
//! says where each listener stands. In a binary of its own: it runs
//! `leash serve`.

mod support_port;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[test]
fn the_wait_doubles_with_each_failure_to_an_hour() {
    use leash::serve::{ready_wait_ms, READY_HOLD_MOST_MS};
    assert_eq!(ready_wait_ms(0, 60_000), 0);
    assert_eq!(ready_wait_ms(1, 60_000), 60_000);
    assert_eq!(ready_wait_ms(2, 60_000), 120_000);
    assert_eq!(ready_wait_ms(4, 60_000), 480_000);
    assert_eq!(ready_wait_ms(7, 60_000), READY_HOLD_MOST_MS);
    assert_eq!(ready_wait_ms(40, 60_000), READY_HOLD_MOST_MS);
}

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!("leash-ready-hold-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn free_port() -> u16 {
    support_port::free_port()
}

/// `work` begins for each job ready, and fails at once: the service it calls
/// is a port nobody listens on.
fn program(dead: u16) -> String {
    format!(
        r#"
use roles {{ owner }}

type Job {{ key: Text }}
queue jobs: Job by key

api svc {{
  url: "http://127.0.0.1:{dead}"
  tool ping() -> Text  get "/ping"  "Answers nothing: nobody listens."
}}

workflow put(key: Text = "a") -> Text {{
  access {{ run: [owner]  watch: [owner] }}
  add jobs Job {{ key: key }}
  return "added {{key}}"
}}

workflow work() -> Text {{
  access {{ run: [owner]  watch: [owner] }}
  on ready jobs as owner
  call ping() -> p: Text
  return p
}}

"#
    )
}

struct Served {
    child: Child,
    said: Arc<Mutex<String>>,
}

impl Served {
    fn start(program: &Path, runs: &Path, port: u16) -> Served {
        let mut child = Command::new(env!("CARGO_BIN_EXE_leash"))
            .args([
                "serve",
                program.to_str().unwrap(),
                "--port",
                &port.to_string(),
                "--runs",
                runs.to_str().unwrap(),
            ])
            .env("LEASH_READY_SECS", "1")
            .env("LEASH_READY_HOLD_SECS", "120")
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let said = Arc::new(Mutex::new(String::new()));
        let into = said.clone();
        let err = child.stderr.take().unwrap();
        std::thread::spawn(move || {
            for line in BufReader::new(err).lines().map_while(Result::ok) {
                let mut s = into.lock().unwrap();
                s.push_str(&line);
                s.push('\n');
            }
        });
        let until = Instant::now() + Duration::from_secs(30);
        while TcpStream::connect(("127.0.0.1", port)).is_err() {
            assert!(Instant::now() < until, "leash serve did not listen");
            std::thread::sleep(Duration::from_millis(100));
        }
        Served { child, said }
    }

    fn said(&self) -> String {
        self.said.lock().unwrap().clone()
    }

    fn stop(mut self) -> String {
        let _ = self.child.kill();
        let _ = self.child.wait();
        std::thread::sleep(Duration::from_millis(200));
        self.said()
    }
}

fn http(port: u16, method: &str, path: &str, body: &str) -> String {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    write!(
        s,
        "{method} {path} HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    out.split_once("\r\n\r\n")
        .map(|x| x.1.to_string())
        .unwrap_or(out)
}

fn put(port: u16, workflow: &str, key: &str) {
    let out = http(
        port,
        "POST",
        "/runs",
        &format!(r#"{{"workflow": "{workflow}", "inputs": {{"key": "{key}"}}, "as": "owner"}}"#),
    );
    assert!(out.contains("\"id\""), "{workflow} began: {out}");
}

/// The runs `work` began for ready work, and how many of them are over.
fn work_runs(runs: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(runs)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.starts_with("ready-work-") && n.ends_with(".jsonl"))
        .collect();
    v.sort();
    v
}

fn failed(runs: &Path, name: &str) -> bool {
    leash::status(&runs.join(name).to_string_lossy()).is_ok_and(|s| s["state"] == "failed")
}

fn wait_for(what: &str, secs: u64, mut ok: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(secs);
    while !ok() {
        assert!(Instant::now() < until, "{what}: not within {secs} s");
        std::thread::sleep(Duration::from_millis(250));
    }
}

#[test]
fn a_listener_whose_runs_fail_is_held_back_across_a_restart_and_let_go_by_new_work() {
    let d = dir("program");
    std::fs::write(d.join("main.leash"), program(free_port())).unwrap();
    let runs = dir("runs");
    let port = free_port();
    let served = Served::start(&d, &runs, port);

    // A job: `work` begins for it within a look or two, and fails.
    put(port, "put", "a");
    wait_for("the first run of work, failed", 40, || {
        work_runs(&runs).first().is_some_and(|n| failed(&runs, n))
    });
    // Held: the looks after it begin nothing, and it is said once, with why.
    wait_for("the hold said", 25, || {
        served.said().contains("begun for it failed")
    });
    std::thread::sleep(Duration::from_secs(12));
    assert_eq!(work_runs(&runs).len(), 1, "held back:\n{}", served.said());
    let line = served
        .said()
        .lines()
        .filter(|l| l.contains("begun for it failed"))
        .map(str::to_string)
        .collect::<Vec<_>>();
    assert_eq!(line.len(), 1, "said once: {line:?}");
    assert!(
        line[0].contains("the last 1 run(s) of `work`") && line[0].contains("UTC"),
        "{}",
        line[0]
    );
    // Where it stands, as `serve` lists its listeners.
    let listeners = http(port, "GET", "/listeners", "");
    let v: serde_json::Value = serde_json::from_str(&listeners).unwrap();
    let work = v["listeners"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["workflow"] == "work")
        .cloned()
        .unwrap();
    assert_eq!(work["queue"], "jobs");
    assert_eq!(work["ready"], true, "{work}");
    assert_eq!(work["failed_in_a_row"], 1, "{work}");
    assert!(work["held_until"].is_string(), "{work}");
    served.stop();

    // A server started again reads the hold from the journals.
    let served = Served::start(&d, &runs, port);
    std::thread::sleep(Duration::from_secs(14));
    assert_eq!(work_runs(&runs).len(), 1, "still held:\n{}", served.said());
    assert!(
        served.said().contains("begun for it failed"),
        "{}",
        served.said()
    );

    // New work lets it go at once: a second run begins, and fails as well.
    put(port, "put", "b");
    wait_for("a run for the new job", 40, || work_runs(&runs).len() == 2);
    wait_for("the second run failed", 40, || {
        failed(&runs, &work_runs(&runs)[1])
    });
    // Held again, now after two in a row.
    let until = Instant::now() + Duration::from_secs(25);
    while !served.said().contains("the last 2 run(s) of `work`") {
        assert!(
            Instant::now() < until,
            "the second hold is not said:\n{}\n{:?}\n{}",
            served.said(),
            work_runs(&runs),
            http(port, "GET", "/listeners", "")
        );
        std::thread::sleep(Duration::from_millis(250));
    }
    std::thread::sleep(Duration::from_secs(12));
    assert_eq!(work_runs(&runs).len(), 2, "held again:\n{}", served.said());

    served.stop();
}

/// An item put off begins its run at its moment, and not at some look after
/// it; and of two servers on one folder, one begins it.
#[test]
fn work_put_off_begins_at_its_moment_and_once() {
    let d = dir("due");
    std::fs::write(
        d.join("main.leash"),
        r#"
use roles { owner }
type Item { key: Text, due: Text }
queue later_on: Item by key

workflow put(key: Text) -> Text {
  access { run: [owner]  watch: [owner] }
  let t = now()
  let due = t.add_seconds(6)
  defer later_on Item { key: key, due: due } until due "later"
  return due
}

workflow work() -> Text {
  access { run: [owner]  watch: [owner] }
  on ready later_on as owner
  let t = now()
  late = for i in later_on.ready limit 10 {
    close later_on i done
    yield "{i.due.seconds_until(t)}"
  }
  return late.join(",")
}
"#,
    )
    .unwrap();
    let runs = dir("due-runs");
    let (one, two) = (free_port(), free_port());
    let servers = [Served::start(&d, &runs, one), Served::start(&d, &runs, two)];
    put(one, "put", "a");
    wait_for("the run for it", 30, || {
        work_runs(&runs).iter().any(|n| {
            leash::status(&runs.join(n).to_string_lossy()).is_ok_and(|s| s["state"] == "done")
        })
    });
    // Time for another to be begun, were there one.
    std::thread::sleep(Duration::from_secs(3));
    let all = work_runs(&runs);
    let said: Vec<String> = servers.into_iter().map(Served::stop).collect();
    assert_eq!(all.len(), 1, "{all:?}\n{}", said.join("\n"));
    let s = leash::status(&runs.join(&all[0]).to_string_lossy()).unwrap();
    let late: i64 = s["output"].as_str().unwrap().parse().unwrap();
    assert!((0..=5).contains(&late), "{late} s late");
}
