//! `undo { ... }`: what puts a thing right that was done, played when the
//! workflow fails or is stopped, the last thing done first, each once: also
//! by a run that was killed in the middle of it.

use leash::Program;

fn accepted(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")))
}

fn refused(src: &str, why: &str) {
    match Program::parse(src) {
        Ok(_) => panic!("accepted, but should be refused for: {why}\n{src}"),
        Err(errs) => assert!(
            errs.iter().any(|e| e.contains(why)),
            "refused, but not for `{why}`:\n{}",
            errs.join("\n")
        ),
    }
}

fn plays(src: &str) {
    let reports = accepted(src).test();
    assert!(!reports.is_empty(), "no test block in:\n{src}");
    for r in reports {
        assert!(
            r.failures.is_empty(),
            "test \"{}\":\n{}",
            r.name,
            r.failures.join("\n")
        );
    }
}

/// What the one test of a program says is wrong with it.
#[allow(dead_code)]
fn told(src: &str) -> String {
    let reports = accepted(src).test();
    assert_eq!(reports.len(), 1, "one test:\n{src}");
    reports[0].failures.join("\n")
}

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const TRIP: &str = r#"use roles { owner }

type Booking { id: Text }

api hotels {
  url: "http://127.0.0.1:8961"
  tool book_hotel(city: Text) -> Booking post "/hotel" "Books a hotel."
  tool cancel_hotel(id: Text) -> Text post "/hotel/{id}/cancel" "Cancels it."
  tool book_flight(city: Text) -> Booking post "/flight" "Books a flight."
  tool cancel_flight(id: Text) -> Text post "/flight/{id}/cancel" "Cancels it."
  tool charge(city: Text) -> Text post "/charge" "Takes the money."
}

workflow trip(city: Text) -> Text {
  access { decide: [owner] }
  call book_hotel(city: city) -> hotel: Booking
  undo { call cancel_hotel(id: hotel.id) -> gone: Text  say "hotel {hotel.id} let go of" }
  call book_flight(city: city) -> flight: Booking
  undo {
    call cancel_flight(id: flight.id) -> back: Text { on fail transient { retry 3 backoff 1s } }
  }
  call charge(city: city) -> paid: Text
  return "booked {hotel.id} and {flight.id}: {paid}"
}

workflow trips(cities: List<Text>) -> List<Text> {
  done = for city in cities isolated as lost {
    run trip(city) -> said
    yield said
  }
  return done + lost.map(l => l.1)
}

workflow rows(cities: List<Text>, stop: Bool) -> Text {
  access { decide: [owner] }
  ids = for city in cities isolated as _lost {
    call book_hotel(city: city) -> hotel: Booking
    undo { call cancel_hotel(id: hotel.id) -> gone: Text }
    if city == "Rome" { fail "no trains to {city}" }
    yield hotel.id
  }
  if stop { fail "stopped after {ids.join(", ")}" }
  return ids.join(", ")
}

test "goes through" {
  run trip(city: "Oslo") as owner
  tool book_hotel returns Booking { id: "h1" }
  tool book_flight returns Booking { id: "f1" }
  tool charge returns "paid"
  expect result == "booked h1 and f1: paid"
  expect !called cancel_hotel
}

test "the charge fails" {
  run trip(city: "Oslo") as owner
  tool book_hotel returns Booking { id: "h1" }
  tool book_flight returns Booking { id: "f1" }
  tool charge fails "card declined"
  tool cancel_flight fails "503 busy" then returns "ok"
  tool cancel_hotel returns "ok"
  expect failed
  expect called cancel_flight(id: "f1") then cancel_hotel(id: "h1")
}

test "one cannot be undone" {
  run trip(city: "Oslo") as owner
  tool book_hotel returns Booking { id: "h1" }
  tool book_flight returns Booking { id: "f1" }
  tool charge fails "card declined"
  tool cancel_flight fails "no such flight"
  tool cancel_hotel returns "ok"
  expect failed
  expect called cancel_hotel(id: "h1")
  expect event undo.failed
  expect event notify.sent
}

test "items alone" {
  run rows(cities: ["Oslo", "Rome", "Bern"], stop: false) as owner
  tool book_hotel when city == "Oslo" returns Booking { id: "h1" }
  tool book_hotel when city == "Rome" returns Booking { id: "h2" }
  tool book_hotel when city == "Bern" returns Booking { id: "h3" }
  tool cancel_hotel returns "ok"
  expect result == "h1, h3"
  expect called cancel_hotel(id: "h2")
}

test "then all" {
  run rows(cities: ["Oslo", "Rome", "Bern"], stop: true) as owner
  tool book_hotel when city == "Oslo" returns Booking { id: "h1" }
  tool book_hotel when city == "Rome" returns Booking { id: "h2" }
  tool book_hotel when city == "Bern" returns Booking { id: "h3" }
  tool cancel_hotel returns "ok"
  expect failed
  expect called cancel_hotel 3 times
  expect called cancel_hotel(id: "h2") 1 time
}"#;

#[test]
fn what_was_done_is_undone_the_last_first() {
    plays(TRIP);
}

/// One that is told to stop, one that is begun by another and fails while
/// the other goes on, one that loses a race: each undoes what it did, and
/// one that came to its end is left as it is.
#[test]
fn each_workflow_undoes_its_own() {
    plays(
        &format!(
            "{TRIP}{}",
            r#"
workflow both(cities: List<Text>, then_fail: Bool) -> List<Text> {
  access { decide: [owner] }
  done = trips(cities)
  if then_fail { fail "no" }
  return done
}

test "the others go on" {
  run trips(cities: ["Oslo", "Rome"]) as owner
  tool book_hotel when city == "Oslo" returns Booking { id: "h1" }
  tool book_hotel when city == "Rome" returns Booking { id: "h2" }
  tool book_flight returns Booking { id: "f" }
  tool charge when city == "Oslo" returns "paid"
  tool charge when city == "Rome" fails "card declined"
  tool cancel_flight returns "ok"
  tool cancel_hotel returns "ok"
  expect done
  expect called cancel_flight 1 time
  expect called cancel_hotel(id: "h2")
  expect !called cancel_hotel(id: "h1")
}
"#
        )
        .replace("  done = trips(cities)\n", "  run trips(cities) -> done\n"),
    );
}

#[test]
fn what_an_undo_cannot_do() {
    const HEAD: &str = "use roles { owner }\nsignal ok: Text\nlock desk\n";
    for (steps, why) in [
        ("undo { return 1 }", "`return` inside an `undo`"),
        ("undo { }", "`undo` says what puts right what was done"),
        ("undo { undo { say \"x\" } }", "an `undo` inside an `undo`"),
        (
            "undo { ask owner -> a: Text { label: \"x\" } }",
            "`ask` waits for a person",
        ),
        (
            "undo { if n > 1 { wait for signal ok timeout 3d -> a } }",
            "`wait for signal` waits for somebody",
        ),
        (
            "a = race { undo { say \"x\" } yield 1 } or { wait 5s yield 3 }",
            "`undo` inside a way of a `race`",
        ),
        (
            "a = for i in [1, 2] parallel 2 first 1 { undo { say \"x\" } yield i }",
            "`undo` inside a `for ... parallel ... first`",
        ),
        ("undo { say \"{z}\" }\n  let z = 3", "`z` is read before"),
        ("undo { let z = 1 }\n  say \"{z}\"", "`z` is read before"),
        (
            "for i in [1, 2] { undo { break } }",
            "`break` inside an `undo`",
        ),
    ] {
        refused(
            &format!("{HEAD}workflow w(n: Int) -> Int {{\n  {steps}\n  return n\n}}\n"),
            why,
        );
    }
    for steps in [
        "hold desk { undo { hold desk { say \"x\" } } }",
        "undo { for i in [1, 2] { if i > 1 { break } say \"{i}\" } }",
        // A word like any other where no block follows it.
        "let undo = n + 1\n  say \"{undo}\"",
    ] {
        accepted(&format!(
            "{HEAD}workflow w(n: Int) -> Int {{\n  {steps}\n  return n\n}}\n"
        ));
    }
}

/// A hotel and an airline that note every call, and take their time over a
/// cancelled flight.
fn desk() -> (u16, Arc<Mutex<Vec<String>>>) {
    let at = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = at.local_addr().unwrap().port();
    let calls = Arc::new(Mutex::new(vec![]));
    let kept = calls.clone();
    std::thread::spawn(move || {
        for s in at.incoming().flatten() {
            let kept = kept.clone();
            std::thread::spawn(move || answer(s, &kept));
        }
    });
    (port, calls)
}

fn answer(mut s: TcpStream, calls: &Mutex<Vec<String>>) {
    let mut got = vec![];
    let mut part = [0u8; 2048];
    let (path, body) = loop {
        let n = s.read(&mut part).unwrap_or(0);
        if n == 0 {
            return;
        }
        got.extend_from_slice(&part[..n]);
        let text = String::from_utf8_lossy(&got).to_string();
        let Some((head, body)) = text.split_once("\r\n\r\n") else {
            continue;
        };
        let length = head
            .lines()
            .find_map(|l| {
                l.to_lowercase()
                    .strip_prefix("content-length:")
                    .map(|v| v.trim().parse::<usize>().unwrap())
            })
            .unwrap_or(0);
        if body.len() >= length {
            let path = head.split(' ').nth(1).unwrap_or("").to_string();
            break (path, body.to_string());
        }
    };
    calls.lock().unwrap().push(path.clone());
    let slow = body.contains("Slow");
    let (code, out) = match path.as_str() {
        "/hotel" => ("200 OK", r#"{"id":"h1"}"#),
        "/flight" => {
            if slow {
                std::thread::sleep(Duration::from_secs(2));
            }
            ("200 OK", r#"{"id":"f1"}"#)
        }
        "/charge" => ("400 Bad Request", "\"card declined\""),
        "/flight/f1/cancel" => {
            std::thread::sleep(Duration::from_millis(900));
            ("200 OK", "\"ok\"")
        }
        _ => ("200 OK", "\"ok\""),
    };
    let _ = write!(
        s,
        "HTTP/1.1 {code}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{out}",
        out.len()
    );
}

fn folder(name: &str, port: u16) -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!("leash-undo-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(
        d.join("main.leash"),
        TRIP.replace("127.0.0.1:8961", &format!("127.0.0.1:{port}")),
    )
    .unwrap();
    d
}

fn run(dir: &Path, city: &str) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_leash"));
    c.args([
        "run",
        ".",
        "trip",
        "--as",
        "owner",
        "--journal",
        "r.jsonl",
        "--input",
    ])
    .arg(format!("{{\"city\":\"{city}\"}}"))
    .current_dir(dir)
    .stdin(Stdio::null())
    .stderr(Stdio::null())
    .stdout(Stdio::null());
    c
}

/// Until the run has written this, up to 20 s.
fn until(dir: &Path, what: &str) {
    let began = Instant::now();
    while !std::fs::read_to_string(dir.join("r.jsonl")).is_ok_and(|t| t.contains(what)) {
        assert!(began.elapsed() < Duration::from_secs(20), "never `{what}`");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Killed while the flight is being cancelled: taken up again, it goes on
/// undoing where it was, and does not begin the trip again.
#[test]
fn a_run_killed_while_it_undoes() {
    let (port, calls) = desk();
    let d = folder("killed", port);
    let mut child = run(&d, "Oslo").spawn().unwrap();
    until(&d, "undo.begun");
    until(&d, "cancel_flight");
    // Written down before it is sent: the desk has it a moment later.
    let began = Instant::now();
    while calls.lock().unwrap().len() < 4 {
        assert!(began.elapsed() < Duration::from_secs(20), "never sent");
        std::thread::sleep(Duration::from_millis(5));
    }
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(!std::fs::read_to_string(d.join("r.jsonl"))
        .unwrap()
        .contains("undo.done"));
    assert!(!run(&d, "Oslo").status().unwrap().success());
    let once = calls.lock().unwrap().clone();
    // The call that was cut off is made again: nobody can say whether the
    // first came through.
    assert_eq!(
        once,
        [
            "/hotel",
            "/flight",
            "/charge",
            "/flight/f1/cancel",
            "/flight/f1/cancel",
            "/hotel/h1/cancel"
        ]
    );
    // Taken up once more, there is nothing left to do.
    assert!(!run(&d, "Oslo").status().unwrap().success());
    assert_eq!(calls.lock().unwrap().len(), once.len());
}

/// Told to stop while the flight is booked: the booking under way comes to
/// its end, nothing after it is begun, and both are undone.
#[test]
fn a_run_told_to_stop() {
    let (port, calls) = desk();
    let d = folder("stopped", port);
    let mut child = run(&d, "Slow").spawn().unwrap();
    until(&d, "book_flight");
    let told = Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(["cancel", ".", "r.jsonl", "--as", "owner"])
        .current_dir(&d)
        .output()
        .unwrap();
    assert!(told.status.success(), "{told:?}");
    child.wait().unwrap();
    assert_eq!(
        *calls.lock().unwrap(),
        ["/hotel", "/flight", "/flight/f1/cancel", "/hotel/h1/cancel"]
    );
    let kept = std::fs::read_to_string(d.join("r.jsonl")).unwrap();
    assert!(kept.contains("run.cancelled"), "{kept}");
}

/// Whether the workflow failed or was stopped, and why, is there to read; a
/// name of the program's own is the program's.
#[test]
fn an_undo_reads_why_it_is_played() {
    plays(
        r#"use roles { owner }

main(price: Int) {
  undo { if stopped { say "Called off: {failure_reason}" } else { say "Went wrong: {failure_reason}" } }
  if price > 400 { fail "the card was refused" }
  ask owner -> sure: Approval { label: "Go on?" }
  return "done"
}

test "it fails" {
  run main(price: 500) as owner
  expect failed "the card was refused"
  expect said "Went wrong: the card was refused"
}

test "it is stopped" {
  run main(price: 1) as owner
  cancel as owner "no longer wanted"
  expect cancelled
  expect said "Called off: no longer wanted"
}
"#,
    );
    plays(
        r#"use roles { owner }

main(stopped: Text = "ours") {
  undo { say "{stopped}" }
  fail "x"
}

test "ours" {
  run main() as owner
  expect failed "x"
  expect said "ours"
}
"#,
    );
    // A step in it may give its answer one of these names.
    plays(
        "main() {\n  undo { let stopped = \"mine\"  say \"{stopped}\" }\n  fail \"x\"\n}\n\ntest \"mine\" {\n  run main()\n  expect failed \"x\"\n  expect said \"mine\"\n}\n",
    );
    refused(
        "main() {\n  undo { say \"x\" }\n  say \"{stopped}\"\n}\n",
        "`stopped`",
    );
}
