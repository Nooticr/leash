//! `leash test --crash`: every test played with its process killed at each line
//! of its record, just before it is written and just after, and taken up again.
//! What the test expects holds all the same.

use leash::Program;
use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

/// Each test of the program holds wherever its run is killed. How often it was,
/// and which tools were asked twice.
fn survives(src: &str) -> (usize, Vec<String>) {
    let p = Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")));
    let (mut played, mut again) = (0, vec![]);
    p.crashed(&|_| true, &mut |c| {
        let c = c.unwrap_or_else(|r| panic!("{}: {}", r.name, r.failures.join("\n")));
        let first = c.broken.first().map(|b| {
            let when = if b.before { "before" } else { "after" };
            format!(
                "killed {when} line {}, {}:\n{}",
                b.at,
                b.line,
                b.failures.join("\n")
            )
        });
        assert!(
            first.is_none(),
            "{}: {} of {} crashes; {}",
            c.name,
            c.broken.len(),
            c.played,
            first.unwrap_or_default()
        );
        // Twice at each line, before and after it.
        assert_eq!((c.ended, c.played), (c.lines, 2 * c.lines), "{}", c.name);
        played += c.played;
        again.extend(c.again);
    });
    assert!(played > 0, "no test in\n{src}");
    (played, again)
}

/// A run killed after its last line has still to let go of the item it had in
/// hand and of the lock it held: whoever takes it up does.
#[test]
fn a_run_that_ended_holds_nothing() {
    survives(
        r#"
use roles { owner }
type Job { id: Text }
queue jobs: Job by id
lock desk
workflow serve() -> Int {
  access { run: [owner] }
  served = for j in jobs.ready limit 1 {
    close jobs j done
    yield j.id
  }
  return served.len
}
workflow book(who: Text) -> Text {
  access { run: [owner] }
  said = hold desk {
    say "at the desk"
    yield "booked for {who}"
  }
  return said
}
test "what a run took is let go of" {
  given queue jobs has [Job { id: "a" }, Job { id: "b" }]
  run serve() as owner
  expect result == 1
  run serve() as owner
  expect result == 1
  run serve() as owner
  expect result == 0
}
test "a lock is free for the next one" {
  run book(who: "Ana") as owner
  expect result == "booked for Ana"
  run book(who: "Ben") as owner
  expect result == "booked for Ben"
}
"#,
    );
}

/// `work(t).calls` lists what the attempt read back once, and so does the test.
#[test]
fn a_call_is_told_once() {
    survives(
        r#"
use roles { owner }
agent clerk { provider: anthropic  model: "claude-haiku-5-5" }
api shop { url: "https://shop.example"  tool stock(id: Text) -> Int reads get "/stock/{id}" "How many are left." }
workflow look(id: Text) -> Int {
  agent: clerk
  access { run: [owner] }
  left: Int = task ask { goal: "How many {id} are left?"  tools: [stock]  ensure left >= 0 }
  return work(ask).calls.len
}
test "a call is one call" {
  tool stock returns 3
  task ask calls stock(id: "mug") returns 3
  run look(id: "mug") as owner
  expect result == 1
  expect called stock 1 times
}
"#,
    );
}

/// A run that stopped another, and is killed, knows that it did.
#[test]
fn who_was_stopped_is_known() {
    survives(
        r#"
use roles { owner }
workflow report(topic: Text) -> Text {
  access { run: [owner] }
  wait 1d
  return topic
}
workflow desk(topic: Text) -> Text {
  access { run: [owner] }
  spawn report(topic: topic) -> id
  wait 10m
  cancel report(id) "not needed" -> stopped
  return if stopped { "stopped" } else { "was over" }
}
test "it is known who stopped it" {
  given report("r1") running
  run desk(topic: "tides") as owner
  expect cancelled report("r1") "not needed"
  expect result == "stopped"
}
"#,
    );
}

/// A call whose answer is on record is not made again, and what the program
/// does at an answer is done once for each.
#[test]
fn an_answer_on_record_is_not_asked_for_again() {
    survives(
        r#"
use roles { owner }
handlers app { url: "https://my-app.example/hooks"  use: [audit] }
api shop { url: "https://shop.example"  tool charge(id: Text) -> Text acts post "/charge" "Charges it." }
workflow pay(ids: List<Text>) -> Int {
  access { run: [owner] }
  on event tool.returned { call audit }
  for id in ids {
    call charge(id: id) -> r: Text
    say "charged {r}"
  }
  return ids.len
}
test "each charge is audited, and made once" {
  tool charge returns "ok"
  run pay(ids: ["a", "b"]) as owner
  expect called charge 2 times
  expect called audit 2 times
}
"#,
    );
}

/// Several judges asked one after the other, each with its answer; and a run
/// whose turn it is to be judged, which is judged also when it died before the
/// judge had answered.
#[test]
fn a_judge_is_asked_again() {
    survives(
        r#"
use roles { owner }
agent writer { provider: anthropic  model: "claude-haiku-5-5" }
agent strict { provider: anthropic  model: "claude-haiku-5-5" }
agent kind { provider: anthropic  model: "claude-haiku-5-5" }
main() -> Text {
  task line -> words: Text {
    by: writer
    goal: "One line."
    ensure words.len <= 60
    ensure judge by [strict, kind] quorum 2 "claims nothing it cannot show"
    on fail { retry 2  notify owner "it is not written" }
  }
  return words
}
test "the first is refused by one of them" {
  run main() as owner
  task line returns "The best." then returns "Made by hand."
  judge line by strict returns true
  judge line by kind returns false "it says the best"
  judge line by strict returns true
  judge line by kind returns true
  expect result == "Made by hand."
}
"#,
    );
    survives(
        r#"
use roles { owner }
agent writer { provider: anthropic  model: "claude-haiku-5-5" }
agent strict { provider: anthropic  model: "claude-haiku-5-5" }
main() -> Text {
  task line -> words: Text {
    by: writer
    goal: "One line."
    ensure words.len <= 60
    ensure judge by strict "claims nothing it cannot show" sample every 4
    on fail { retry 2  notify owner "it is not written" }
  }
  return words
}
test "it is its turn" {
  run main() as owner
  trusted line since 3
  task line returns "The best." then returns "Made by hand."
  judge line by strict returns false "it says the best"
  judge line by strict returns true
  expect result == "Made by hand."
}
"#,
    );
}

/// What the workflow an agent called wrote to a shared note is what the run
/// reads there, once it is taken up.
#[test]
fn what_a_tool_wrote_is_read_after_it() {
    survives(
        r#"
use roles { owner }
agent clerk { provider: anthropic  model: "claude-haiku-5-5" }
notes shop { mugs: Int = 5 }
/// Takes mugs from the shelf.
workflow take(n: Int) -> Text {
  note shop.mugs -= n
  return "taken"
}
workflow serve() -> Int {
  agent: clerk
  access { run: [owner] }
  said: Text = task help { goal: "Take two mugs."  tools: [take]  ensure said.exists }
  return shop.mugs
}
test "what an agent's workflow wrote is read after it" {
  task help calls take(n: 2) returns "Two mugs are yours."
  run serve() as owner
  expect result == 3
}
"#,
    );
}

/// A memory written just before the end is this run's own writing: nobody else
/// came between.
#[test]
fn what_a_run_wrote_itself_is_no_others() {
    survives(
        r#"
use roles { owner }
type Person { id: Text  visits: Int }
memory people: Person by id
workflow visit(id: Text) -> Int {
  access { run: [owner] }
  recall people(id) -> p
  remember people(id) { visits: (p?.visits ?? 0) + 1 }
  recall people(id) -> now
  remember people(id) { visits: (now?.visits ?? 0) + 1 }
  recall people(id) -> last
  return last?.visits ?? 0
}
test "what it wrote itself is no other's" {
  run visit(id: "ana") as owner
  expect result == 2
}
"#,
    );
}

/// A call in doubt that is refused outright is a refusal, of its kind and of
/// its tool.
#[test]
fn a_refusal_keeps_its_kind() {
    survives(
        r#"
use roles { owner }
api bank { url: "https://bank.example"  tool pay(id: Text) -> Text acts once by id post "/pay" "Pays it." }
workflow settle(id: Text) -> Text {
  access { run: [owner] }
  call pay(id: id) -> r: Text? { on fail auth { notify owner "The key was refused: {failed_tool}"  skip } }
  return r ?? "not paid"
}
test "a call refused outright says so" {
  tool pay fails "403 forbidden"
  run settle(id: "i1") as owner
  expect result == "not paid"
  expect notified owner "bank.pay"
}
"#,
    );
}

/// A yes for the whole run answers the call it was given for and those after
/// it, whenever the process ended.
#[test]
fn a_yes_from_now_on_holds() {
    survives(
        r#"
use roles { owner, clerk }
api shop { url: "https://shop.example"  tool refund(order: Text, cents: Int) -> Text acts once by order post "/refund" "Refunds an order." }
policy {
  rule refunds for shop.refund {
    auto       when cents <= 2000
    ask owner  otherwise
    owner may change it up to auto in one run when cents <= 50000
  }
}
workflow settle(orders: List<Text>) -> Int {
  access { run: [owner, clerk]  decide: [owner] }
  done = for o in orders {
    call refund(order: o, cents: 4500) -> receipt: Text
    yield receipt
  }
  return done.len
}
test "one yes for all of them" {
  tool refund returns "refunded"
  run settle(orders: ["A-1", "A-2", "A-3"]) as clerk
  answer receipt with approve always this run
  expect result == 3
  expect called refund 3 times
}
"#,
    );
}

/// A service that failed twice is left alone, and is asked again when its time
/// is over.
#[test]
fn a_service_that_is_down_is_counted_once() {
    survives(
        r#"
use roles { owner }
api shop {
  url:  "https://shop.example"
  rest: 10m after 2 failures
  tool price(sku: Text) -> Int reads get "/price/{sku}" "What it costs, in cents."
}
workflow quote(sku: Text) -> Text {
  access { run: [owner] }
  call price(sku: sku) -> cents: Int? { on fail { retry 2  skip } }
  return if cents == none { "ask us for a price" } else { "{cents} cents" }
}
test "it is left alone for ten minutes" {
  tool price fails "503 busy" then fails "503 busy" then returns 1250
  run quote(sku: "teapot") as owner
  expect result == "ask us for a price"
  expect event service.rests 1 times
  later 11m
  run quote(sku: "teapot") as owner
  expect result == "1250 cents"
}
"#,
    );
}

/// What hooks and handlers do at the last line of a branch, or of an item.
#[test]
fn what_follows_a_result_is_done() {
    survives(
        r#"
use roles { owner }
agent clerk { provider: local  model: hub::text::qwen_0_5b }
handlers app { url: "https://my-app.example/hooks"  use: [heard, told] }
workflow both() -> Text {
  agent: clerk
  autonomy: notify
  access { run: [owner]  decide: [owner] }
  after task { call told }
  on event task.done { call heard  notify owner "one more is written" }
  parallel {
    a: Text = task one { goal: "One line."  ensure a.exists }
    b: Text = task two { goal: "Another."  ensure b.exists }
  }
  c: Text = task three { goal: "The last, after {a} and {b}."  ensure c.exists }
  return "{a} {b} {c}"
}
workflow many() -> List<Text> {
  agent: clerk
  access { run: [owner] }
  on event task.done { call heard }
  all = for n in [1, 2, 3] parallel 3 {
    x: Text = task line { goal: "Line {n}."  ensure x.exists }
    yield x
  }
  return all
}
test "each branch is heard of" {
  run both() as owner
  task one returns "un"
  task two returns "deux"
  task three returns "trois"
  expect result == "un deux trois"
  expect called heard 3 times
  expect called told 3 times
  expect notified owner "one more is written" 3 times
}
test "and each item" {
  run many() as owner
  task line returns "vers"
  expect called heard 3 times
}
"#,
    );
}

/// A note an `undo` put back is read as it was put back.
#[test]
fn what_was_undone_stays_undone() {
    survives(
        r#"
use roles { owner }
api stores { url: "https://stores.example/api"  tool label(id: Text) -> Text acts post "/labels" "Prints it." }
notes stock { lamps: Int = 40 }
workflow send(order: Text) -> Text {
  access { run: [owner] }
  sent = try {
    note stock.lamps += -1
    undo
    call label(id: order) -> printed: Text
    yield printed
  } on fail { skip }
  wait 2h
  return "{sent ?? "not sent"}: {stock.lamps} left"
}
test "what was put back is read after the wait" {
  run send(order: "A-7") as owner
  tool label fails "503 busy"
  later 3h
  expect result == "not sent: 40 left"
}
"#,
    );
}

/// The runs a change begins, of a step or of a `together`.
#[test]
fn what_a_change_begins_is_begun() {
    survives(
        r#"
use roles { owner, ops }
notes shop { mugs: Int = 5 }
type Job { id: Text }
queue jobs: Job by id
workflow sell(mugs: Int) -> Int {
  access { run: [owner] }
  note shop.mugs -= mugs
  add jobs Job { id: "j{mugs}" }
  return shop.mugs
}
workflow both(mugs: Int) -> Int {
  access { run: [owner] }
  together {
    note shop.mugs -= mugs
    add jobs Job { id: "t{mugs}" }
  }
  return shop.mugs
}
workflow shelf(mugs: Int) -> Text {
  on change shop.mugs as ops
  access { run: [ops] }
  return "{mugs} on the shelf"
}
workflow busy() -> Text {
  when jobs.figures().ready > 0 as ops
  access { run: [ops] }
  return "at work"
}
test "a run begins at each change" {
  run sell(mugs: 1) as owner
  expect begun shelf(mugs: 4)
  expect begun busy 1 times
}
test "and at what is written together" {
  run both(mugs: 2) as owner
  expect begun shelf(mugs: 3)
  expect begun busy 1 times
}
"#,
    );
}

/// A payment, and a test that holds only as long as no process ends between the
/// answer and the line that tells of it: the next one finds the payment done.
const PAID: &str = r#"
use roles { owner }
api bank { url: "https://bank.example"  tool pay(id: Text) -> Text acts once by id post "/pay" "Pays it." }
workflow settle(id: Text) -> Text {
  access { run: [owner] }
  call pay(id: id) -> r: Text
  return r
}
test "paid, and never found paid" {
  tool pay returns "paid"
  run settle(id: "i1") as owner
  expect result == "paid"
  expect !event once.found
}
"#;

fn at(name: &str, src: &str) -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!("leash-crashes-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("main.leash"), src).unwrap();
    d
}

fn leash(dir: &Path, args: &[&str]) -> (Option<i32>, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_leash"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    let said = [out.stdout, out.stderr].concat();
    (
        out.status.code(),
        String::from_utf8_lossy(&said).to_string(),
    )
}

/// A request whose answer was lost goes again: the tools that act are named,
/// and those that only read are not.
#[test]
fn a_tool_asked_twice_is_named() {
    let src = r#"
use roles { owner }
api shop {
  url: "https://shop.example"
  tool stock(id: Text) -> Int reads get "/stock/{id}" "How many are left."
  tool charge(id: Text) -> Text acts post "/charge" "Charges it."
}
workflow buy(id: Text) -> Text {
  access { run: [owner] }
  call stock(id: id) -> left: Int
  if left == 0 { return "none left" }
  call charge(id: id) -> r: Text
  return r
}
test "bought" {
  tool stock returns 3
  tool charge returns "charged"
  run buy(id: "mug") as owner
  expect result == "charged"
  expect called charge 1 times
}
"#;
    let (played, again) = survives(src);
    assert!(played >= 10, "{played}");
    assert_eq!(again, ["shop.charge"]);

    let d = at("again", src);
    let (code, said) = leash(&d, &["test", "--crash"]);
    assert_eq!(code, Some(0), "{said}");
    let line = format!("ok    bought  ({played} crashes)\n");
    assert!(said.contains(&line), "{said}");
    assert!(
        said.contains(
            "sent again, under the same key, after a crash before the answer: shop.charge\n"
        ),
        "{said}"
    );
    assert!(said.contains("1 test(s), 0 failed"), "{said}");
}

/// A test that a crash breaks: where the process ended, and what no longer
/// holds, with the line of the test.
#[test]
fn a_test_that_a_crash_breaks_fails() {
    let d = at("paid", PAID);
    let (code, said) = leash(&d, &["test"]);
    assert_eq!(code, Some(0), "{said}");
    let (code, said) = leash(&d, &["test", "--crash"]);
    assert_eq!(code, Some(1), "{said}");
    for part in [
        "FAIL  paid, and never found paid  (3 of 16 crashes)",
        "killed before line 5, tool.returned in settle/r:",
        "killed after line 5, tool.returned in settle/r:",
        "main.leash:13: `once.found` happened once",
        "1 test(s), 1 failed",
    ] {
        assert!(said.contains(part), "no `{part}` in\n{said}");
    }
}

/// A test that does not hold with no crash is said to, and is not played again.
#[test]
fn a_test_that_fails_by_itself_is_told_apart() {
    let d = at("fails", &PAID.replace("== \"paid\"", "== \"free\""));
    let (code, said) = leash(&d, &["test", "--crash"]);
    assert_eq!(code, Some(1), "{said}");
    assert!(
        said.contains("FAIL  paid, and never found paid  (with no crash)"),
        "{said}"
    );
    assert!(!said.contains("killed"), "{said}");
}

/// `--filter` chooses among the tests, and what counts something else of them
/// is refused beside it.
#[test]
fn the_command_line_of_it() {
    let two = format!(
        "{PAID}\ntest \"another\" {{\n  tool pay returns \"ok\"\n  run settle(id: \"i2\") as owner\n  expect result == \"ok\"\n}}\n"
    );
    let d = at("two", &two);
    let (code, said) = leash(&d, &["test", "--crash", "--filter", "another"]);
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains("ok    another  (16 crashes)"), "{said}");
    assert!(!said.contains("never found"), "{said}");
    for other in [
        &["--coverage"][..],
        &["--holes", "off"],
        &["--snapshots", "accept"],
    ] {
        let (code, said) = leash(&d, &[&["test", "--crash"], other].concat());
        assert_ne!(code, Some(0), "{other:?}: {said}");
        assert!(said.contains("run it by itself"), "{other:?}: {said}");
    }
}

/// Every member of a workspace, each under its name.
#[test]
fn a_workspace_is_played_member_by_member() {
    let d = at("shop", "");
    std::fs::remove_file(d.join("main.leash")).unwrap();
    for m in ["till", "desk"] {
        std::fs::create_dir_all(d.join(m)).unwrap();
        let src = PAID.replace("  expect !event once.found\n", "");
        std::fs::write(d.join(m).join("main.leash"), src).unwrap();
    }
    std::fs::write(
        d.join("workspace.leash"),
        "workspace shop {\n  goal: \"two that pay\"\n  members: [\"till\", \"desk\"]\n}\n",
    )
    .unwrap();
    let (code, said) = leash(&d, &["test", "--crash"]);
    assert_eq!(code, Some(0), "{said}");
    for part in [
        "till:",
        "desk:",
        "(16 crashes)",
        "2 test(s) in 2 member(s), 0 failed",
    ] {
        assert!(said.contains(part), "no `{part}` in\n{said}");
    }
}

/// What a service is asked, one request at a time: the path, and the key it
/// goes under. The first of `/{hangs}` gets no answer.
fn service(hangs: &'static str) -> (u16, mpsc::Receiver<(String, String)>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let (tell, told) = mpsc::channel();
    std::thread::spawn(move || {
        let mut kept = vec![];
        for s in l.incoming() {
            let mut r = BufReader::new(s.unwrap());
            let (mut path, mut key, mut len) = (String::new(), String::new(), 0);
            loop {
                let mut line = String::new();
                if r.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                    break;
                }
                let line = line.trim();
                match line.split_once(": ") {
                    None => path = line.split(' ').nth(1).unwrap_or("").to_string(),
                    Some((n, v)) if n.eq_ignore_ascii_case("idempotency-key") => key = v.into(),
                    Some((n, v)) if n.eq_ignore_ascii_case("content-length") => {
                        len = v.parse().unwrap()
                    }
                    Some(_) => {}
                }
            }
            let mut body = vec![0; len];
            let _ = r.read_exact(&mut body);
            let first = kept.is_empty() && path.ends_with(hangs);
            if tell.send((path, key)).is_err() {
                return;
            }
            let mut s = r.into_inner();
            if first {
                kept.push(s);
                continue;
            }
            let _ = s.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 4\r\nConnection: close\r\n\r\n\"ok\"",
            );
        }
    });
    (port, told)
}

/// The lines of a journal, by kind.
fn lines(journal: &Path, kind: &str) -> usize {
    let text = std::fs::read_to_string(journal).unwrap();
    let of = |l: &str| serde_json::from_str::<Value>(l).is_ok_and(|e| e["kind"] == kind);
    text.lines().filter(|l| of(l)).count()
}

/// The same with a real process, killed (`kill -9`) while a service has a
/// request in hand, and one that goes on from its journal.
#[test]
fn a_real_process_killed_in_the_middle() {
    let program = |port: u16| {
        format!(
            r#"
use roles {{ owner }}
handlers app {{ url: "http://127.0.0.1:{port}/hooks"  use: [heard] }}
api shop {{ url: "http://127.0.0.1:{port}"  tool charge(id: Text) -> Text acts post "/charge" "Charges it." }}
lock desk
workflow pay(id: Text) -> Text {{
  access {{ run: [owner] }}
  on event tool.returned {{ call heard  notify owner "one is paid" }}
  receipt = hold desk {{
    call charge(id: id) -> r: Text
    yield r
  }}
  return receipt
}}
"#
        )
    };
    for hangs in ["charge", "hooks"] {
        let (port, told) = service(hangs);
        let d = at(&format!("killed-{hangs}"), &program(port));
        let run = |id: &str| {
            let mut c = Command::new(env!("CARGO_BIN_EXE_leash"));
            c.current_dir(&d)
                .args(["run", ".", "--as", "owner", "--quiet", "yes"])
                .args([
                    "--journal",
                    &format!("runs/{id}.jsonl"),
                    &format!("id={id}"),
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            c
        };
        let mut first = run("a").spawn().unwrap();
        let next = || told.recv_timeout(Duration::from_secs(60)).unwrap();
        let mut asked = vec![next()];
        while !asked.last().unwrap().0.ends_with(hangs) {
            asked.push(next());
        }
        first.kill().unwrap();
        first.wait().unwrap();

        let out = run("a").output().unwrap();
        let said = String::from_utf8_lossy(&[out.stdout, out.stderr].concat()).to_string();
        assert_eq!(out.status.code(), Some(0), "{hangs}: {said}");
        asked.extend(told.try_iter());
        let journal = d.join("runs/a.jsonl");
        for (kind, n) in [
            ("handler.called", 1),
            ("notify.sent", 1),
            ("lock.released", 1),
            ("run.done", 1),
        ] {
            assert_eq!(lines(&journal, kind), n, "{hangs}: {kind}: {said}");
        }
        let paths: Vec<&str> = asked.iter().map(|(p, _)| p.as_str()).collect();
        if hangs == "charge" {
            // Nobody knows whether it was made: asked again, under one key.
            assert_eq!(paths, ["/charge", "/charge", "/hooks"], "{said}");
            assert_eq!(asked[0].1, asked[1].1);
            assert!(!asked[0].1.is_empty());
        } else {
            // A handler is called once, and what stands beside it is done.
            assert_eq!(paths, ["/charge", "/hooks"], "{said}");
        }
        // The lock is free for the next.
        let out = run("b").output().unwrap();
        assert_eq!(out.status.code(), Some(0), "{hangs}");
        assert_eq!(lines(&d.join("runs/b.jsonl"), "lock.waiting"), 0, "{hangs}");
    }
}

/// A call that was out as the process ended, and whose step was over by the
/// time the run went on, is asked of nobody again: where what the test expects
/// hangs on it, it is said how the program can be sure.
#[test]
fn a_call_nobody_knows_of_is_named() {
    let src = r#"
use roles { owner }
tools t {
  url: "http://127.0.0.1:1"
  tool book(id: Text) -> Text "Books."
  tool free(id: Text) -> Text once "Frees."
}
main() {
  race {
    call book(id: "a") -> _b: Text
    undo { call free(id: "a") }
    wait 3d
  } or { wait 1h }
  return "x"
}
test "it is freed" {
  run main() as owner
  tool book takes 2h returns "B"
  tool free returns "F"
  later 5h
  expect called free 1 times
}
"#;
    let d = at("unknown", src);
    let (code, said) = leash(&d, &["test", "--crash"]);
    assert_eq!(code, Some(1), "{said}");
    for part in [
        "`t.book` was out as the process ended",
        "nobody knows whether it was done. Mark the tool `once`",
        "or write an `undo` ahead of the call",
    ] {
        assert!(said.contains(part), "no `{part}` in\n{said}");
    }
    let d = at(
        "known",
        &src.replace("-> Text \"Books.\"", "-> Text once \"Books.\""),
    );
    let (code, said) = leash(&d, &["test", "--crash"]);
    assert_eq!(code, Some(0), "{said}");
}
