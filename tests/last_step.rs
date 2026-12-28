//! A workflow that is stopped while its last step is out: by a `stop`, by the
//! `race` it lost, by the loop that had enough. What it did is put right, by
//! itself, or by the `undo` after its `run`. Played side by side for real,
//! against a service that takes its time.

use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// `/hold/2/400`: answers in so many milliseconds. What it was asked, without
/// the time.
fn service() -> (u16, Arc<Mutex<Vec<String>>>) {
    let at = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = at.local_addr().unwrap().port();
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let all = asked.clone();
    std::thread::spawn(move || {
        for s in at.incoming().flatten() {
            let all = all.clone();
            std::thread::spawn(move || {
                let mut r = BufReader::new(&s);
                let (mut first, mut length) = (String::new(), 0);
                r.read_line(&mut first).unwrap();
                loop {
                    let mut line = String::new();
                    r.read_line(&mut line).unwrap();
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = v.trim().parse().unwrap();
                    }
                    if line.trim().is_empty() {
                        break;
                    }
                }
                r.read_exact(&mut vec![0u8; length]).unwrap();
                let path = first.split(' ').nth(1).unwrap_or("").to_string();
                let (what, ms) = path.trim_matches('/').rsplit_once('/').unwrap();
                all.lock().unwrap().push(what.replace('/', " "));
                std::thread::sleep(Duration::from_millis(ms.parse().unwrap()));
                let said = json!(what).to_string();
                let mut out = &s;
                let _ = write!(
                    out,
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{said}",
                    said.len()
                );
            });
        }
    });
    (port, asked)
}

/// Plays `main` of a program: what it gave, and what the service was asked,
/// in the order of the letters.
fn play(src: &str) -> (Value, Vec<String>) {
    let (v, asked, _) = recorded(src);
    (v, asked)
}

/// The same, and the run's record.
fn recorded(src: &str) -> (Value, Vec<String>, String) {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let name = format!("leash-last-step-{}/{n}", std::process::id());
    let dir: PathBuf = std::env::temp_dir().join(name);
    std::fs::create_dir_all(&dir).unwrap();
    let (port, asked) = service();
    let src = format!(
        r#"use roles {{ owner, clerk }}
signal off: Text
api shop {{
  url: "http://127.0.0.1:{port}"
  tool ask(n: Int, ms: Int) -> Text get "/ask/{{n}}/{{ms}}" "What there is."
  tool hold(n: Int, ms: Int) -> Text acts post "/hold/{{n}}/{{ms}}" "Reserves it."
  tool free(n: Int) -> Text acts post "/free/{{n}}/0" "Gives it back."
}}
// Its own `undo`; the last step takes `ms`.
workflow place(n: Int, ms: Int) -> Text {{
  call hold(n: n, ms: 0) -> kept: Text
  undo {{ call free(n: n) }}
  call ask(n: n, ms: ms)
  return kept
}}
// Nothing puts right what it does; its last step is the reservation.
workflow stands(n: Int, ms: Int) -> Text {{
  call hold(n: n, ms: ms) -> kept: Text
  return kept
}}
{src}"#
    );
    std::fs::write(dir.join("main.leash"), &src).unwrap();
    let p = Program::load(&dir.to_string_lossy())
        .unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")));
    let journal = dir.join("run.jsonl").to_string_lossy().to_string();
    let out = Engine::live(&p)
        .journal(&journal)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap()
        .outcome;
    let Outcome::Done(v) = out else {
        panic!("{out:?}");
    };
    let mut asked = asked.lock().unwrap().clone();
    asked.retain(|a| !a.starts_with("ask"));
    asked.sort();
    let record = std::fs::read_to_string(&journal).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    (v, asked, record)
}

fn list(asked: &[&str]) -> Vec<String> {
    asked.iter().map(|a| a.to_string()).collect()
}

/// It has an `undo` of its own, and is stopped in the middle of its last step:
/// it gives nothing, so nothing of it may stand.
#[test]
fn one_that_a_stop_ends_puts_right_what_it_did() {
    for (body, gave) in [
        // By the name of what it gives, in the middle of a branch.
        (
            r#"parallel {
    run place(n: 1, ms: 700) -> found
    run stands(n: 9, ms: 0) -> after
  } and {
    call ask(n: 7, ms: 200)
    stop found
  }
  return "{found ?? "none"} {after}""#,
            "none hold/9",
        ),
        // A branch it is the last step of.
        (
            r#"parallel a {
    run stands(n: 9, ms: 0) -> before
    run place(n: 1, ms: 700) -> found
  } and {
    call ask(n: 7, ms: 200)
    stop a
  }
  return "{found ?? "none"} hold/9""#,
            "none hold/9",
        ),
        // The same, where an `if` ends the branch.
        (
            r#"parallel a {
    run stands(n: 9, ms: 0) -> before
    if before.len > 1 { run place(n: 1, ms: 700) }
  } and {
    call ask(n: 7, ms: 200)
    stop a
  }
  return "none hold/9""#,
            "none hold/9",
        ),
        // From another way of a race, which goes on without it.
        (
            r#"got = race {
    run place(n: 1, ms: 700) -> found
    run stands(n: 9, ms: 0) -> after
    yield "{found ?? "none"} {after}"
  } or {
    call ask(n: 7, ms: 200)
    stop found
    wait 1m
    yield "late"
  }
  return got"#,
            "none hold/9",
        ),
        // From another item of a loop.
        (
            r#"all = for n in [1, 9] parallel 2 {
    if n == 9 { call ask(n: 7, ms: 200)  stop found }
    if n == 1 { run place(n: 1, ms: 700) -> found  yield found ?? "none" }
    else { run stands(n: 9, ms: 0) -> own  yield own }
  }
  return all.join(" ")"#,
            "none hold/9",
        ),
    ] {
        let (v, asked) = play(&format!("main() -> Text {{\n  {body}\n}}"));
        assert_eq!(v, gave, "{body}");
        assert_eq!(asked, list(&["free 1", "hold 1", "hold 9"]), "{body}");
    }
}

/// The race is over, or the loop has enough, while another has its last step
/// out: what that one had reserved is given back.
#[test]
fn one_that_comes_too_late_puts_right_what_it_did() {
    let (v, asked) = play(
        r#"main() -> Text {
  got = race {
    run place(n: 1, ms: 700) -> x
    yield x
  } or {
    run place(n: 2, ms: 200) -> x
    yield x
  }
  return got
}"#,
    );
    assert_eq!(v, "hold/2");
    assert_eq!(asked, list(&["free 1", "hold 1", "hold 2"]));
    let (v, asked) = play(
        r#"main() -> Text {
  all = for n in [1, 2, 3] parallel 3 first 1 {
    run place(n: n, ms: if n == 2 { 200 } else { 700 }) -> x
    yield x
  }
  return all.join(" ")
}"#,
    );
    assert_eq!(v, "hold/2");
    assert_eq!(
        asked,
        list(&["free 1", "free 3", "hold 1", "hold 2", "hold 3"])
    );
}

/// The `undo` after the `run` says how all that it did is put right: it is let
/// come to its end, and that one is played; its own is not, too.
#[test]
fn the_undo_after_the_run_is_of_one_that_ended() {
    for run in [
        "run stands(n: 1, ms: 700) -> x",
        "run place(n: 1, ms: 700) -> x",
        "run place(n: 1, ms: 700) -> x { within: 1m on fail { abort } }",
        "run place(n: 1, ms: 700) -> x { on fail { retry 1 then abort } }",
    ] {
        let (v, asked) = play(&format!(
            r#"main() -> Text {{
  got = race {{
    {run}
    undo {{ call free(n: 1) }}
    yield x
  }} or {{
    call ask(n: 7, ms: 200)
    run stands(n: 2, ms: 0) -> y
    yield y
  }}
  return got
}}"#
        ));
        assert_eq!(v, "hold/2", "{run}");
        assert_eq!(asked, list(&["free 1", "hold 1", "hold 2"]), "{run}");
    }
}

/// One with an `on cancel` has it played; one that says nothing of how it is
/// wound up came to its end, and what it did stands.
#[test]
fn one_with_an_on_cancel_and_one_with_nothing() {
    for (hook, told) in [
        (r#"on cancel { notify owner "Look after 1." }"#, 1),
        ("", 0),
    ] {
        let (v, asked, record) = recorded(&format!(
            r#"workflow hooked() -> Text {{
  {hook}
  call hold(n: 1, ms: 700) -> kept: Text
  return kept
}}
main() -> Text {{
  parallel {{ run hooked() -> x }} and {{ call ask(n: 7, ms: 200)  stop x }}
  return x ?? "none"
}}"#
        ));
        assert_eq!(v, "none", "{hook}");
        assert_eq!(asked, list(&["hold 1"]), "{hook}");
        let said = record
            .lines()
            .filter(|l| l.contains("notify.sent") && l.contains("Look after 1."));
        assert_eq!(said.count(), told, "{hook}:\n{record}");
    }
}

/// Two branches that stop each other at the same moment: the first to say it
/// goes on, and the other does nothing more.
#[test]
fn of_two_that_stop_each_other_one_goes_on() {
    for _ in 0..60 {
        let (v, asked) = play(
            r#"main() -> Text {
  parallel a { wait 60ms  stop b  call hold(n: 1, ms: 0)  let va = "a" }
  and b { wait 60ms  stop a  call hold(n: 2, ms: 0)  let vb = "b" }
  return "{va ?? "-"}{vb ?? "-"}"
}"#,
        );
        match v.as_str().unwrap() {
            "a-" => assert_eq!(asked, list(&["hold 1"])),
            "-b" => assert_eq!(asked, list(&["hold 2"])),
            both => panic!("{both}: {asked:?}"),
        }
    }
}
