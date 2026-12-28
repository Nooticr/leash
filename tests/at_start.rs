//! `schedule at start`: a run each time a server starts with the program; and
//! `leash serve --says yes`, which writes what the runs say in the log.

use leash::Program;
use std::process::{Command, Stdio};
use std::time::Duration;

mod support_port;

const UP: &str = r#"
use roles { owner }

workflow hello(who: Text) -> Text {
  schedule at start as owner with (who: "you")
  say "hello {who}"
  return who
}

workflow long() -> Text {
  schedule at start as owner
  wait 1h
  return "x"
}
"#;

fn refused(src: &str, why: &str) {
    let errs = Program::parse(src).err().unwrap_or_default().join("\n");
    assert!(
        errs.contains(why),
        "not refused for `{why}`:\n{errs}\n{src}"
    );
}

/// The runs on record, by the names of their files.
fn runs(dir: &std::path::Path) -> Vec<String> {
    let all = std::fs::read_dir(dir.join("runs")).into_iter().flatten();
    let mut of: Vec<String> = all
        .flatten()
        .map(|f| f.file_name().to_string_lossy().to_string())
        .filter(|n| n.ends_with(".jsonl"))
        .collect();
    of.sort();
    of
}

/// A server, started, and stopped once so many runs are on record: what it
/// wrote.
fn served(dir: &std::path::Path, more: &[&str], on_record: usize) -> String {
    let port = support_port::free_port().to_string();
    let log = dir.join("log");
    let out = std::fs::File::create(&log).unwrap();
    let mut server = Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(["serve", "main.leash", "--port", &port, "--runs", "runs"])
        .args(more)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stderr(out.try_clone().unwrap())
        .stdout(out)
        .spawn()
        .unwrap();
    let mut said = String::new();
    for _ in 0..1200 {
        std::thread::sleep(Duration::from_millis(50));
        said = std::fs::read_to_string(&log).unwrap();
        // A run is announced before it is on record.
        let began = said.matches("scheduled at start").count() == 2 && runs(dir).len() >= on_record;
        if began && (more.is_empty() || said.contains("hello you")) {
            break;
        }
    }
    let _ = server.kill();
    let _ = server.wait();
    said
}

#[test]
fn a_run_begins_each_time_a_server_starts() {
    let dir = std::env::temp_dir().join(format!("leash-at-start-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.leash"), UP).unwrap();
    let first = served(&dir, &["--says", "yes"], 2);
    assert!(first.contains("says: hello you"), "{first}");
    let runs = || runs(&dir);
    assert_eq!(runs().len(), 2, "{:?}", runs());
    std::thread::sleep(Duration::from_millis(1100));
    let second = served(&dir, &[], 3);
    // What it says is on its record, and in no log unless asked for.
    assert!(!second.contains("hello you"), "{second}");
    assert!(
        second.contains("its last run has not ended, and goes on"),
        "{second}"
    );
    let of = |w: &str| runs().iter().filter(|n| n.contains(w)).count();
    assert_eq!((of("hello"), of("long")), (2, 1), "{:?}", runs());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_start_is_no_moment_of_a_clock() {
    let w = |s: &str| {
        format!("use roles {{ owner }}\nworkflow main() -> Text {{\n  {s}\n  return \"x\"\n}}")
    };
    refused(&w("schedule at start as owner late 2h"), "takes no `late`");
    refused(
        &w("schedule at start as owner when 1 > 0"),
        "takes no `when`",
    );
    let tenants = "tenant Shop { name: Text }\n".to_string() + &w("schedule at start as owner");
    refused(&tenants, "this program serves tenants");
}

const AFTER: &str = r#"
use roles { owner }
notes n { count: Int = 0 }

main() -> Int {
  access { run: [owner] }
  schedule after 2s as owner when n.count < 3
  wait 1s
  note n.count += 1
  return n.count
}

workflow tick() -> Text {
  access { run: [owner] }
  schedule every 2s as owner
  wait 1h
  return "x"
}

workflow daily() -> Text {
  access { run: [owner] }
  schedule after 1d as owner
  ensure n.count > 99 else "not yet"
  return "x"
}
"#;

/// When each run of a workflow began and ended, in milliseconds, in order.
fn spans(dir: &std::path::Path, workflow: &str) -> Vec<(i64, Option<i64>)> {
    let mut of = vec![];
    for f in std::fs::read_dir(dir.join("runs")).unwrap().flatten() {
        let name = f.file_name().to_string_lossy().to_string();
        if !name.starts_with(&format!("sched-{workflow}-0-")) || !name.ends_with(".jsonl") {
            continue;
        }
        let text = std::fs::read_to_string(f.path()).unwrap();
        let events: Vec<serde_json::Value> = text
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect();
        let at = |kinds: &[&str]| {
            events
                .iter()
                .find(|e| kinds.contains(&e["kind"].as_str().unwrap_or("")))
                .and_then(|e| e["ts"].as_i64())
        };
        if let Some(began) = at(&["run.started"]) {
            of.push((began, at(&["run.done", "run.failed"])));
        }
    }
    of.sort();
    of
}

#[test]
fn a_run_begins_so_long_after_the_last_has_ended() {
    let dir = std::env::temp_dir().join(format!("leash-after-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.leash"), AFTER).unwrap();
    let up = || {
        let port = support_port::free_port().to_string();
        Command::new(env!("CARGO_BIN_EXE_leash"))
            .args(["serve", "main.leash", "--port", &port, "--runs", "runs"])
            .current_dir(&dir)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .unwrap()
    };
    let over = |n: usize| {
        for _ in 0..300 {
            let all = match dir.join("runs").exists() {
                true => spans(&dir, "main"),
                false => vec![],
            };
            if all.iter().filter(|(_, end)| end.is_some()).count() >= n {
                return all;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("no {n} runs: {:?}", spans(&dir, "main"));
    };
    let mut server = up();
    over(1);
    let _ = server.kill();
    let _ = server.wait();
    // Another server goes on from the end of that run, not from its start.
    let mut server = up();
    let all = over(3);
    std::thread::sleep(Duration::from_millis(4500));
    let _ = server.kill();
    let _ = server.wait();
    for two in all.windows(2) {
        assert!(two[1].0 - two[0].1.unwrap() >= 2000, "{all:?}");
    }
    // Its `when` holds no more; one that has not ended is not begun beside;
    // and one that failed is not begun again before its time.
    assert_eq!(spans(&dir, "main").len(), 3);
    let tick = spans(&dir, "tick");
    assert!(tick.len() == 1 && tick[0].1.is_none(), "{tick:?}");
    assert_eq!(spans(&dir, "daily").len(), 1);
    let _ = std::fs::remove_dir_all(&dir);

    let w = |s: &str| {
        format!("use roles {{ owner }}\nworkflow main() -> Text {{\n  {s}\n  return \"x\"\n}}")
    };
    refused(&w("schedule after 100ms as owner"), "a second at least");
    refused(&w("schedule every 100ms as owner"), "a second at least");
    refused(&w("schedule after 1h as owner late 2h"), "takes no `late`");
    refused(
        &w("schedule after 1h as owner overlap allow"),
        "takes no `overlap allow`",
    );
    refused(
        &w("schedule after 1h zone \"Europe/Paris\" as owner"),
        "takes no `zone`",
    );
    refused(
        &w("schedule after lunch as owner"),
        "takes a duration, how long after its last run",
    );
}
