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

/// A server, started and stopped: what it wrote.
fn served(dir: &std::path::Path, more: &[&str]) -> String {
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
    for _ in 0..200 {
        std::thread::sleep(Duration::from_millis(50));
        said = std::fs::read_to_string(&log).unwrap();
        let began = said.matches("scheduled at start").count() == 2;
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
    let first = served(&dir, &["--says", "yes"]);
    assert!(first.contains("says: hello you"), "{first}");
    let runs = || {
        let all = std::fs::read_dir(dir.join("runs")).unwrap().flatten();
        let mut of: Vec<String> = all
            .map(|f| f.file_name().to_string_lossy().to_string())
            .filter(|n| n.ends_with(".jsonl"))
            .collect();
        of.sort();
        of
    };
    assert_eq!(runs().len(), 2, "{:?}", runs());
    std::thread::sleep(Duration::from_millis(1100));
    let second = served(&dir, &[]);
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
