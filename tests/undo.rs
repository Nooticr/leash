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

/// What the engine itself keeps, it puts back itself: an `undo` alone under
/// what wrote it.
const KEPT: &str = r#"use roles { owner }
type Job { id: Text, what: Text }
type Guest { id: Text, visits: Int, name: Text }
notes stock {
  taken: Int = 0
  spent: Money = 0 EUR
  days: Duration = 0s
  share: Number = 0.5
  last: Text = "nobody"
}
notes case per run { stage: Text = "new", lines: List<Text> = [], tries: Int = 0 }
queue jobs: Job by id
memory guests: Guest by id

main(who: Text = "ana", fails: Int = 2) -> Text {
  access { run: [owner] }
  said = try {
    note stock.taken += 2
    undo
    note stock.spent += 3.50 EUR
    undo
    note stock.days += 2h
    undo
    note stock.share += 0.25
    undo
    note stock.last = who
    undo
    note case.stage = "reserved"
    undo
    note case.lines += "a"
    undo
    note case.lines += ["b", "a"]
    undo
    remember guests(who) { visits: guests.visits + 1  name: "Ana" }
    undo
    together {
      note stock.taken += 10
      add jobs Job { id: who, what: "x" }
    }
    undo
    note case.tries += 1
    if case.tries <= fails { fail "not yet" }
    yield "done"
  } on fail { retry 2  skip }
  recall guests(who) -> g
  let f = jobs.figures()
  say "name {g?.name ?? "?"}"
  return "{said ?? "gave up"}: {stock.taken} {stock.spent} {stock.days} {stock.share} {stock.last} {case.stage} [{case.lines.join("")}] {case.tries} visits {g?.visits ?? 0} jobs {f.ready}"
}
"#;

#[test]
fn what_the_engine_keeps_it_puts_back() {
    plays(&format!(
        r#"{KEPT}
test "the third try writes over what was there before the first" {{
  run main() as owner
  expect result == "done: 12 3.50 EUR 2h 0.75 ana reserved [aba] 3 visits 1 jobs 1"
}}

test "given up on, nothing of it is left" {{
  run main(fails: 9) as owner
  expect result == "gave up: 0 0.00 EUR 0s 0.5 nobody new [] 3 visits 0 jobs 0"
}}

test "nor of what was there already" {{
  given stock.taken = 5
  given stock.last = "bob"
  given guests("ana") = {{ visits: 7, name: "Anna" }}
  run main(fails: 9) as owner
  expect result == "gave up: 5 0.00 EUR 0s 0.5 bob new [] 3 visits 7 jobs 0"
  expect said "name Anna"
}}
"#
    ));
}

#[test]
fn it_is_of_what_the_engine_keeps() {
    const HEAD: &str = "use roles { owner }\nsignal gone: Text\ntype Job { id: Text }\ntype P { id: Text, n: Int }\nqueue jobs: Job by id\nmemory people: P by id\nnotes stock { n: Int = 0 }\nlock desk\nworkflow other() -> Text { return \"x\" }\n";
    let whole =
        |steps: &str| format!("{HEAD}workflow w(a: Int) -> Int {{\n  {steps}\n  return a\n}}\n");
    for (steps, why) in [
        ("undo", "there is none above it"),
        ("say \"x\"\n  undo", "there is nothing to put back"),
        (
            "emit gone(\"x\")\n  undo",
            "a signal that was said has been heard",
        ),
        (
            "run other()\n  undo",
            "only you know what puts `run other` right",
        ),
        ("note stock.n += 1\n  undo\n  undo", "one `undo` is enough"),
        ("forget people(\"a\")\n  undo", "gone for good"),
        (
            "remember people(\"a\") { n: 1 }\n  say \"x\"\n  undo",
            "nothing to put back",
        ),
        (
            "add jobs Job { id: \"a\" }\n  close jobs(\"a\") done\n  undo",
            "where the item stood is not kept",
        ),
        (
            "together { note stock.n += 1  emit gone(\"x\") }\n  undo",
            "in this `together`",
        ),
        (
            "hold desk { note stock.n += 1 }\n  undo",
            "nothing to put back",
        ),
        (
            "b = race { note stock.n += 1  undo  yield 1 } or { wait 5s yield 3 }",
            "`undo` inside a way of a `race`",
        ),
        (
            "undo { note stock.n += 1  undo }",
            "an `undo` inside an `undo`",
        ),
    ] {
        refused(&whole(steps), why);
    }
    for steps in [
        "note stock.n += 1  undo  say \"x\"",
        "if a > 1 { note stock.n = a  undo } else { add jobs Job { id: \"a\" }  undo }",
        "for i in [1, 2] { remember people(\"{i}\") { n: i } undo }",
        "hold desk { note stock.n += 1  undo }",
        // A name like any other, and a block of its own steps under a note.
        "let undo = 1\n  say \"{undo}\"",
        "note stock.n += 1\n  undo { note stock.n += -1 }",
    ] {
        accepted(&whole(steps));
    }
}

/// Plays `main` of this program with these inputs over the same folder of
/// runs; what it said, and its record.
fn played(dir: &Path, args: &[&str]) -> (String, String) {
    let before: Vec<PathBuf> = records(dir);
    let out = Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(["run", ".", "--as", "owner"])
        .args(match args.contains(&"--runs") {
            true => &[][..],
            false => &["--runs", "runs"],
        })
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let said =
        String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    let new = records(dir).into_iter().filter(|p| !before.contains(p));
    let new = new.map(|p| std::fs::read_to_string(p).unwrap());
    (said, new.collect())
}

fn records(dir: &Path) -> Vec<PathBuf> {
    let all = std::fs::read_dir(dir.join("runs"))
        .into_iter()
        .flatten()
        .flatten();
    let mut all: Vec<PathBuf> = all.map(|e| e.path()).collect();
    all.retain(|p| p.extension().is_some_and(|x| x == "jsonl"));
    all.sort();
    all
}

fn place(name: &str, src: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("leash-undo-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("main.leash"), src).unwrap();
    d
}

/// What another run has changed since is not this one's to put back: it stays,
/// it is said, and the rest is put back all the same.
#[test]
fn what_others_changed_since_stays() {
    let src = r#"use roles { owner }
type Job { id: Text, what: Text }
type Guest { id: Text, visits: Int, name: Text }
notes stock { taken: Int = 0, last: Text = "nobody", seen: List<Text> = [] }
queue jobs: Job by id
memory guests: Guest by id

workflow others() -> Text {
  note stock.taken += 5
  note stock.last = "bob"
  note stock.seen += "bob"
  remember guests("ana") { visits: 40 }
  for job in jobs.ready where job.id == "a" { close jobs(job) done }
  return "ok"
}

main(again: Bool = false) -> Text {
  access { run: [owner] }
  note stock.taken += 2
  undo
  note stock.last = "ana"
  undo
  note stock.seen += ["ana", "bob"]
  undo
  remember guests("ana") { visits: guests.visits + 1  name: "Ana" }
  undo
  add jobs Job { id: "a", what: "x" }
  undo
  add jobs Job { id: "b", what: "x" }
  undo
  spawn others() -> r
  wait 1s
  fail "the card was refused"
}

workflow now() -> Text {
  access { run: [owner] }
  recall guests("ana") -> g
  let one = jobs.status("a")
  let two = jobs.status("b")
  return "{stock.taken} {stock.last} {stock.seen.join("+")} {g?.visits ?? 0} [{g?.name ?? "?"}] a: {one.state} b: {two.state}"
}
"#;
    let d = place("others", src);
    let (said, kept) = played(&d, &["--workflow", "main", "--view", "lines"]);
    for part in [
        "the card was refused",
        "stock.taken put back -> now 5",
        "wrote `last` since",
        "`visits` was written since, and stays as it is",
        "`a` stays in `jobs`",
    ] {
        assert!(said.contains(part), "{part}:\n{said}");
    }
    assert_eq!(kept.matches("\"undo.failed\"").count(), 3, "{said}");
    assert_eq!(kept.matches("\"undo.done\"").count(), 3, "{said}");
    let (said, _) = played(&d, &["--workflow", "now"]);
    assert!(said.contains("5 bob bob 40 [] a: done b: "), "{said}");
}

/// Killed in the middle of its undoing, stopped by somebody, and gone back in:
/// each thing is put back once.
#[test]
fn each_is_put_back_once() {
    let (port, _) = desk();
    let src = TRIP
        .replace("127.0.0.1:8961", &format!("127.0.0.1:{port}"))
        .replace(
            "workflow trip(city: Text) -> Text {",
            r#"notes stock { taken: Int = 0, last: Text = "nobody" }
type Guest { id: Text, name: Text }
memory guests: Guest by id

workflow now() -> Text {
  access { run: [owner] }
  recall guests("new") -> g
  let known = match g { none => "nobody", it => it.name }
  return "{stock.taken} {stock.last} {known}"
}

workflow trip(city: Text) -> Text {"#,
        )
        .replace(
            "  call book_hotel(",
            "  note stock.taken += 1\n  undo\n  remember guests(\"new\") { name: \"new\" }\n  undo\n  call book_hotel(",
        )
        .replace(
            "  call charge(",
            "  note stock.taken += 10\n  undo\n  note stock.last = city\n  undo\n  call charge(",
        );
    // What a run on a journal of its own keeps stands beside it.
    let now = |d: &Path| played(d, &["--runs", ".", "--workflow", "now", "--quiet", "yes"]).0;
    let d = place("once", &src);
    let mut child = run(&d, "Oslo").spawn().unwrap();
    until(&d, "cancel_flight");
    child.kill().unwrap();
    child.wait().unwrap();
    // Those after the flight are put back, and those before it are not.
    assert!(now(&d).contains("1 nobody new"), "{}", now(&d));
    assert!(!run(&d, "Oslo").status().unwrap().success());
    assert!(now(&d).contains("0 nobody nobody"), "{}", now(&d));
    let kept = std::fs::read_to_string(d.join("r.jsonl")).unwrap();
    assert_eq!(kept.matches("\"back\":true").count(), 4, "{kept}");

    let d = place("stopped", &src);
    let mut child = run(&d, "Slow").spawn().unwrap();
    until(&d, "book_flight");
    assert!(now(&d).contains("1 nobody new"), "{}", now(&d));
    let told = Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(["cancel", ".", "r.jsonl", "--as", "owner"])
        .current_dir(&d)
        .output()
        .unwrap();
    assert!(told.status.success(), "{told:?}");
    child.wait().unwrap();
    assert!(now(&d).contains("0 nobody nobody"), "{}", now(&d));
}

/// A run that takes the place of another has what that one did after the
/// point put back, and puts back itself what was done before it.
#[test]
fn a_run_in_the_place_of_another() {
    let src = r#"use roles { owner }
type Job { id: Text }
type Guest { id: Text, visits: Int }
notes stock { taken: Int = 0, asked: Int = 0 }
queue jobs: Job by id
memory guests: Guest by id

main(go: Bool = true) -> Text {
  access { run: [owner]  decide: [owner] }
  note stock.taken += 1
  undo
  add jobs Job { id: "first" }
  undo
  ask owner -> where: Text { label: "Where to?" }
  note stock.taken += 10
  undo
  add jobs Job { id: "second" }
  undo
  remember guests("ana") { visits: 3 }
  undo
  note stock.asked += 1
  ask owner -> fine: Bool { label: "Fine?" }
  if !fine { fail "not fine" }
  return where
}

workflow now() -> Text {
  access { run: [owner] }
  recall guests("ana") -> g
  let f = jobs.figures()
  return "{stock.taken} {stock.asked} {f.ready} {g?.visits ?? 0}"
}
"#;
    let d = place("instead", src);
    let leash = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_leash"))
            .args(args)
            .args(["--as", "owner"])
            .current_dir(&d)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr)
    };
    let now = || played(&d, &["--workflow", "now", "--quiet", "yes"]).0;
    let a = ["run", ".", "--runs", "runs", "--journal", "runs/a.jsonl"];
    let b = ["run", ".", "--runs", "runs", "--journal", "runs/b.jsonl"];
    let answer = |of: &str, ask: &str, value: &str| {
        leash(&[
            "answer",
            of,
            ask,
            "provide",
            "--value",
            value,
            "--program",
            ".",
        ])
    };
    leash(&a);
    answer("runs/a.jsonl", "1.5", "\"Oslo\"");
    leash(&a);
    assert!(now().contains("11 1 2 3"), "{}", now());
    let said = leash(&[
        "fork",
        ".",
        "runs/a.jsonl",
        "--to",
        "runs/b.jsonl",
        "--before",
        "where",
        "--instead",
        "yes",
    ]);
    // What has no `undo` is named, and nothing else.
    assert!(said.contains("wrote `stock.asked`"), "{said}");
    assert!(!said.contains("wrote `stock.taken`"), "{said}");
    assert!(!said.contains("jobs"), "{said}");
    assert!(!said.contains("guests"), "{said}");
    assert!(now().contains("1 1 1 0"), "{}\n{said}", now());
    leash(&b);
    answer("runs/b.jsonl", "1.5", "\"Lyon\"");
    leash(&b);
    assert!(now().contains("11 2 2 3"), "{}", now());
    answer("runs/b.jsonl", "1.13", "false");
    let said = leash(&b);
    assert!(said.contains("not fine"), "{said}");
    // The first job was added by the run it stands in the place of.
    assert!(now().contains("0 2 0 0"), "{}\n{said}", now());
}

/// What was remembered before is on the record for the `undo`: where it is to
/// be erased, it is erased there too.
#[test]
fn what_was_before_is_erased_with_the_rest() {
    let src = r#"use roles { owner }
type Guest { id: Text, name: Text }
memory guests: Guest by id { erase on request }

main(name: Text) -> Text {
  access { run: [owner] }
  remember guests("ana") { name: name }
  undo
  return "kept"
}

workflow gone() -> Text {
  access { run: [owner] }
  forget guests("ana")
  return "gone"
}
"#;
    let d = place("erased", src);
    let one = played(
        &d,
        &["--workflow", "main", "--input", r#"{"name": "Rosalind"}"#],
    );
    assert!(one.0.contains("kept"), "{}", one.0);
    let (said, two) = played(
        &d,
        &["--workflow", "main", "--input", r#"{"name": "Franklin"}"#],
    );
    assert!(
        two.contains(r#""was":{"id":"ana","name":"Rosalind"}"#),
        "{said}\n{two}"
    );
    played(&d, &["--workflow", "gone"]);
    for p in records(&d) {
        let kept = std::fs::read_to_string(&p).unwrap();
        for line in kept.lines().filter(|l| l.contains("memory.")) {
            assert!(
                !line.contains("Rosalind") && !line.contains("Franklin"),
                "{line}"
            );
        }
    }
}
