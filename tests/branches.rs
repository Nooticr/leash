//! `parallel news { ... } and report after news if long { ... }`: branches
//! that begin when others have ended. `after 2 of a, b, c`, `once 2 as early`
//! after a loop, `and each signal claim` in its head, and a `return` out of
//! any of them.

use leash::{Program, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const HEAD: &str = r#"
use roles { owner, clerk }
api shop {
  url: "http://127.0.0.1:1"
  key: K
  tool quote(from: Text) -> Text reads  get "/quote/{from}"  "A quote."
  tool order(from: Text) -> Text once  post "/order"  "Order."
}
type Claim { case: Text, what: Text }
signal claim: Claim
signal halt: Text
"#;

fn with(src: &str) -> String {
    format!("{HEAD}{src}")
}

/// Every test of a program passes.
fn plays(src: &str) {
    let src = with(src);
    let p = Program::parse(&src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")));
    let reports = p.test();
    assert!(!reports.is_empty());
    for r in reports {
        assert!(
            r.failures.is_empty(),
            "test \"{}\":\n{}\n{src}",
            r.name,
            r.failures.join("\n")
        );
    }
}

fn refused(src: &str, why: &str) {
    let src = with(src);
    match Program::parse(&src) {
        Ok(_) => panic!("accepted, but should be refused for: {why}\n{src}"),
        Err(errs) => assert!(
            errs.iter().any(|e| e.contains(why)),
            "refused, but not for `{why}`:\n{}\n{src}",
            errs.join("\n")
        ),
    }
}

#[test]
fn a_branch_begins_when_those_it_comes_after_have_ended() {
    plays(
        r#"
workflow report(topic: Text, long: Bool) -> Text {
  parallel news { call quote(from: "news of {topic}") -> n: Text }
  and prices { call quote(from: "prices of {topic}") -> p: Text }
  and write after news, prices { let w = "{n} and {p}" }
  and longer after write if long { let l = "{w}, at length" }
  and brief after write if !long { let b = "{w}, in short" }
  and sent after longer, brief { call order(from: l ?? b ?? "neither") -> o: Text }
  return "{o}: {l ?? "-"}"
}
test "the long way" {
  tool quote when from == "news of tea" takes 2m returns "N"
  tool quote when from == "prices of tea" takes 1m returns "P"
  tool order when from == "N and P, at length" returns "sent"
  run report(topic: "tea", long: true) as owner
  later 1m
  expect waiting
  later 1m
  expect result == "sent: N and P, at length"
}
test "the short way" {
  tool quote when from == "news of tea" returns "N"
  tool quote when from == "prices of tea" returns "P"
  tool order when from == "N and P, in short" returns "sent"
  run report(topic: "tea", long: false) as owner
  expect result == "sent: -"
}
"#,
    );
}

/// Two of three: the third is played to its end, and the block waits for it.
#[test]
fn a_branch_goes_on_with_the_first_that_ended() {
    plays(
        r#"
workflow two(x: Text, n: Int) -> Text {
  parallel a { call quote(from: "a") -> qa: Text }
  and b { call quote(from: "b") -> qb: Text }
  and c if x != "no c" { call quote(from: "c") -> qc: Text }
  and best after n of a, b, c {
    let had = [qa ?? "-", qb ?? "-", qc ?? "-"].join("")
    call order(from: had) -> o: Text
  }
  return "{o ?? "nobody"} {had ?? "had none"} {qa}{qb}{qc ?? "."}"
}
test "two of three" {
  tool quote when from == "a" takes 5m returns "A"
  tool quote when from == "b" takes 1m returns "B"
  tool quote when from == "c" takes 3m returns "C"
  tool order returns "ok"
  run two(x: "x", n: 2) as owner
  later 1m
  later 2m
  expect called order
  expect waiting
  later 2m
  expect result == "ok -BC ABC"
}
// One that was left out is not one that ended.
test "too few" {
  tool quote when from == "a" returns "A"
  tool quote when from == "b" returns "B"
  run two(x: "no c", n: 3) as owner
  expect called order 0 times
  expect result == "nobody had none AB."
}
test "a count there are not" {
  tool quote returns "A"
  run two(x: "x", n: 4) as owner
  expect failed "1 to 3, not 4"
}
"#,
    );
}

#[test]
fn a_loop_goes_on_after_its_first_items_came_in() {
    plays(
        r#"
workflow partial(xs: List<Text>, n: Int) -> Text {
  all = for x in xs parallel 3 {
    call quote(from: x) -> q: Text
    if q != "no" { yield q }
  } once n as early {
    call order(from: early.join("+")) -> o: Text
  }
  return "{o ?? "none"} {all.join(",")}"
}
test "in the order they came" {
  tool quote when from == "a" takes 5m returns "A"
  tool quote when from == "b" takes 3m returns "B"
  tool quote when from == "c" takes 1m returns "C"
  tool order when from == "C+B" returns "ok"
  run partial(xs: ["a", "b", "c"], n: 2) as owner
  later 1m
  later 2m
  expect called order
  expect waiting
  later 2m
  expect result == "ok A,B,C"
}
test "an item that yields nothing is not one" {
  tool quote when from == "a" returns "no"
  tool quote when from == "b" returns "B"
  tool quote when from == "c" returns "no"
  run partial(xs: ["a", "b", "c"], n: 2) as owner
  expect called order 0 times
  expect result == "none B"
}
// Nobody reads what they gave: that they ended is enough.
workflow counted(xs: List<Text>) -> Text {
  for x in xs parallel 3 { call quote(from: x) -> q: Text }
  once 2 { call order(from: "two") -> o: Text }
  return o ?? "too few"
}
test "counted" {
  tool quote when from == "a" takes 5m returns "A"
  tool quote returns "B"
  tool order returns "ok"
  run counted(xs: ["a", "b", "c"]) as owner
  expect called order
  expect waiting
  later 5m
  expect result == "ok"
}
"#,
    );
}

#[test]
fn a_loop_goes_on_once_what_came_in_is_enough() {
    plays(
        r#"
workflow vote(names: List<Text>) -> Text {
  votes = for n in names parallel 10 {
    ask owner -> ok: Bool { label: "Yes?"  show: n }
    yield ok
  } once so_far.count(v => v) * 2 > names.len as so_far {
    say "settled after {so_far.len}: {so_far.join(" ")}"
  }
  return "{votes.len}"
}
test "not yet" {
  run vote(names: ["ana", "bo", "cy", "di", "ed"]) as owner
  answer ok when n == "cy" with provide true
  answer ok when n == "ana" with provide false
  answer ok when n == "ed" with provide true
  expect said "settled" 0 times
  expect waiting
}
test "as soon as it holds, and in the order they answered" {
  run vote(names: ["ana", "bo", "cy", "di", "ed"]) as owner
  answer ok when n == "cy" with provide true
  answer ok when n == "ana" with provide false
  answer ok when n == "ed" with provide true
  answer ok when n == "bo" with provide true
  answer ok when n == "di" with provide false
  expect said "settled after 4: true false true true"
  expect result == "5"
}
test "it never does" {
  run vote(names: ["ana", "bo"]) as owner
  answer ok when n == "ana" with provide false
  answer ok when n == "bo" with provide true
  expect said "settled" 0 times
  expect result == "2"
}
"#,
    );
    refused(
        "main() { all = for n in [1, 2] parallel 2 { yield n } once early.sum as early { say \"x\" } }",
        "`once early.sum` is an Int: it must be true or false",
    );
    refused(
        "main() { all = for n in [1, 2] parallel 2 { yield n } once 1 > 2 as early { say \"{early.len}\" } }",
        "how many items `once` waits for is a Bool",
    );
}

/// Several people answered while the run was away: it finds all the answers
/// at once, and goes by who was first.
#[test]
fn answers_count_in_the_order_they_were_given() {
    let src = r#"
workflow main() -> Text {
  parallel {
    two = for who in ["ana", "bo", "cy"] parallel 5 first 2 {
      ask owner -> note: Text { label: "What do you say?"  show: who }
      yield who
    }
  } and {
    let one = race {
      ask owner -> east: Text { label: "East?" }
      yield "east"
    } or {
      ask owner -> west: Text { label: "West?" }
      yield "west"
    }
  }
  return "{two.join(" ")} {one}"
}
"#;
    plays(&format!(
        r#"{src}
test "a test" {{
  run main() as owner
  answer note when who == "cy" with provide "x"
  answer note when who == "bo" with provide "x"
  answer note when who == "ana" with provide "x"
  answer west with provide "x"
  expect result == "bo cy west"
}}
"#
    ));
    let d = Desk::new("answers", "http://127.0.0.1:1", src);
    let out = d.run();
    let asked = d.of("ask.waiting");
    assert_eq!(asked.len(), 5, "{}", told(&out));
    let id = |show: &str| {
        let of = |e: &&Value| e["data"].to_string().contains(show);
        let e = asked.iter().find(of).unwrap();
        e["data"]["id"].as_str().unwrap().to_string()
    };
    for show in ["cy", "West?", "bo", "ana", "East?"] {
        let out = d
            .leash(&["answer", "r.jsonl", &id(show), "provide", "--value"])
            .args(["\"x\"", "--as", "owner", "--program", "main.leash"])
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", told(&out));
    }
    let out = d.run();
    assert!(out.status.success(), "{}", told(&out));
    assert_eq!(d.result(), "bo cy west");
    d.sound("answered");
}

#[test]
fn main_may_end_in_a_block_that_returns() {
    plays(
        r#"
main(n: Int = 1) {
  if n == 1 { return "one" } else if n == 2 { return "two" } else {
    race { wait 1d  return "late" } or { return "many" }
  }
}
test "one" { run main() as owner  expect result == "one" }
test "two" { run main(n: 2) as owner  expect result == "two" }
test "many" { run main(n: 3) as owner  expect result == "many" }
"#,
    );
    refused(
        "main() { race { wait 1d  return \"a\" } or { return \"b\" }  say \"x\" }",
        "each way of the `race` ahead of it returns, or fails",
    );
}

#[test]
fn a_loop_is_given_more_items_while_it_goes_on() {
    plays(
        r#"
workflow growing(id: Text, claims: List<Claim>) -> Text {
  done = for c in claims and each signal claim where c.case == id parallel 5 {
    call quote(from: c.what) -> q: Text
    yield q
  }
  wait for signal claim where late.case == id timeout 1h -> late
  return "{done.join(",")} then {late?.what ?? "nothing"}"
}
test "two more" {
  tool quote when from == "a" takes 5m returns "A"
  tool quote when from == "b" takes 3m returns "B"
  tool quote when from == "c" takes 6m returns "C"
  run growing(id: "7", claims: [{ case: "7", what: "a" }]) as owner
  later 1m
  signal claim({ case: "7", what: "b" })
  signal claim({ case: "8", what: "z" })
  later 2m
  signal claim({ case: "7", what: "c" })
  later 2m
  expect waiting
  later 4m
  // Over: this one is for the step after it.
  signal claim({ case: "7", what: "d" })
  expect result == "A,B,C then d"
}
test "none to begin with" {
  run growing(id: "7", claims: []) as owner
  later 1h
  expect result == " then nothing"
}
"#,
    );
}

#[test]
fn a_return_ends_the_workflow_wherever_it_stands() {
    plays(
        r#"
workflow early(x: Text) -> Text {
  parallel {
    ask owner -> s: Bool { label: "Stop?" }
    if s == true { return "stopped" }
  } and {
    wait for signal halt timeout 2d -> z
    if z != none { return "halted: {z}" }
  } and {
    wait 1h
    call order(from: "late") -> o: Text
  }
  return "went on {o}"
}
test "a person" {
  run early(x: "x") as owner
  answer s with provide true as owner
  expect result == "stopped"
  expect called order 0 times
}
test "a signal" {
  run early(x: "x") as owner
  signal halt("now")
  expect result == "halted: now"
}
test "neither" {
  tool order returns "ok"
  run early(x: "x") as owner
  later 1h
  answer s with provide false as owner
  later 2d
  expect result == "went on ok"
}
workflow found(xs: List<Text>) -> Text {
  for x in xs parallel 3 {
    call quote(from: x) -> q: Text
    if q == "yes" { return "found {x}" }
  }
  return "none"
}
test "the first item to find it" {
  tool quote when from == "a" takes 5m returns "yes"
  tool quote when from == "b" takes 3m returns "yes"
  tool quote returns "no"
  run found(xs: ["a", "b", "c"]) as owner
  later 3m
  expect result == "found b"
}
workflow in_turn(xs: List<Text>) -> Text {
  for x in xs {
    call quote(from: x) -> q: Text
    if q == "yes" { return "found {x}" }
  }
  return "none"
}
test "no later item is begun" {
  tool quote when from == "b" returns "yes"
  tool quote returns "no"
  run in_turn(xs: ["a", "b", "c"]) as owner
  expect result == "found b"
  expect called quote 2 times
}
workflow rounds() -> Text {
  repeat up to 4 until q == "stop" {
    call quote(from: "r{round}") -> q: Text
    if q == "yes" { return "at {round}" }
  }
  return "stopped"
}
test "no later round" {
  tool quote when from == "r2" returns "yes"
  tool quote returns "no"
  run rounds() as owner
  expect result == "at 2"
}
workflow raced(x: Text) -> Text {
  let y = race {
    call quote(from: x) -> q: Text
    if q == "yes" { return "out" }
    yield q
  } or {
    wait 1h
    return "too late"
  }
  return "in with {y}"
}
test "a way of a race" {
  tool quote returns "yes"
  run raced(x: "a") as owner
  expect result == "out"
}
test "the other way" {
  tool quote takes 2h returns "yes"
  run raced(x: "a") as owner
  later 1h
  expect result == "too late"
}
test "neither way" {
  tool quote returns "no"
  run raced(x: "a") as owner
  expect result == "in with no"
}
// It leaves the workflow it stands in, not the one that ran it.
workflow outer() -> Text {
  run found(xs: ["b"]) -> f
  return "outer: {f}"
}
test "of a workflow run by another" {
  tool quote returns "yes"
  run outer() as owner
  expect result == "outer: found b"
}
"#,
    );
}

#[test]
fn what_a_branch_cannot_be_is_said_when_it_is_written() {
    refused(
        "main() { parallel a { let x = 1 } or b { let y = 2 } }",
        "the first to end is `race { ... } or { ... }`",
    );
    refused(
        "main() { parallel a { let x = 1 } and b { let y = 2 } and c after 1 a, b { let z = 1 } }",
        "after how many, and of which: `after 1 of a, b, c`",
    );
    let wf = |body: &str| {
        format!("workflow w(xs: List<Text>, n: Int) -> Text {{\n{body}\n  return \"x\"\n}}")
    };
    for (body, why) in [
        (
            "  parallel a { let x = 1 } and b after c { let y = 2 }",
            "c",
        ),
        (
            "  parallel a after b { let x = 1 } and b { let y = 2 }",
            "above",
        ),
        (
            "  parallel a { let x = 1 } and a { let y = 2 }",
            "a",
        ),
        (
            "  parallel a { let x = 1 } and b { let y = x }",
            "begins after",
        ),
        (
            "  parallel a if n { let x = 1 } and b { let y = 2 }",
            "true or false",
        ),
        (
            "  parallel a if n > 1 { let x = \"t\" } and b { let y = 2 }\n  let z = x.upper",
            "none",
        ),
        (
            "  for x in xs { call quote(from: x) -> q: Text } once 2 { say \"two\" }",
            "parallel",
        ),
        (
            "  for x in xs parallel 2 { call quote(from: x) -> q: Text } once 2 { let y = 1 }\n  let z = x",
            "x",
        ),
        (
            "  all = for x in xs parallel 2 { yield x } once 2 as early { say \"two\" }\n  let z = early.len",
            "for the `once` block alone",
        ),
        (
            "  for x in xs and each signal halt parallel 2 first 1 { say x }",
            "ends when none is under way",
        ),
        (
            "  for x in xs parallel 2 { call quote(from: x) -> q: Text } once 2 as early { say \"two\" }",
            "yield",
        ),
        (
            "  for x in xs and each signal claim { call quote(from: \"a\") -> q: Text }",
            "parallel",
        ),
        (
            "  for x in xs and each signal claim parallel 2 { call quote(from: \"a\") -> q: Text }",
            "Claim",
        ),
    ] {
        refused(&wf(body), why);
    }
}

// ---- for real, side by side ----

/// A shop whose answers take their time: `/quote/a-300` is `a`, 300 ms later.
/// What was ordered is kept.
fn shop() -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let ordered = Arc::new(Mutex::new(vec![]));
    let kept = ordered.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let kept = kept.clone();
            std::thread::spawn(move || {
                let mut reader = BufReader::new(&stream);
                let (mut length, mut head) = (0, String::new());
                reader.read_line(&mut head).unwrap();
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                        break;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = v.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0u8; length];
                reader.read_exact(&mut body).unwrap();
                let path = head.split(' ').nth(1).unwrap_or("").to_string();
                let said = match path.strip_prefix("/quote/") {
                    Some(of) => {
                        let (name, ms) = of.split_once('-').unwrap_or((of, "0"));
                        std::thread::sleep(Duration::from_millis(ms.parse().unwrap_or(0)));
                        name.to_string()
                    }
                    None => {
                        let body = String::from_utf8_lossy(&body).to_string();
                        kept.lock().unwrap().push(body);
                        "ok".to_string()
                    }
                };
                let reply = serde_json::json!(said).to_string();
                let mut out = &stream;
                let _ = write!(
                    out,
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}",
                    reply.len()
                );
            });
        }
    });
    (format!("http://127.0.0.1:{port}"), ordered)
}

/// A folder with one program, and the runs played of it by processes.
struct Desk(PathBuf);

impl Desk {
    fn new(name: &str, url: &str, src: &str) -> Desk {
        let dir =
            std::env::temp_dir().join(format!("leash-branches-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let src = with(src).replace("http://127.0.0.1:1", url);
        std::fs::write(dir.join("main.leash"), src).unwrap();
        Desk(dir)
    }
    fn leash(&self, args: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_leash"));
        c.current_dir(&self.0).args(args).stdin(Stdio::null());
        c.env("LEASH_HOME", self.0.join("home"))
            .env("K", "k-123456789");
        c
    }
    fn run(&self) -> Output {
        self.leash(&["run", "main.leash", "--journal", "r.jsonl", "--as", "owner"])
            .output()
            .unwrap()
    }
    fn events(&self) -> Vec<Value> {
        let text = std::fs::read_to_string(self.0.join("r.jsonl")).unwrap_or_default();
        text.lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect()
    }
    fn of(&self, kind: &str) -> Vec<Value> {
        self.events()
            .into_iter()
            .filter(|e| e["kind"] == kind)
            .collect()
    }
    fn result(&self) -> String {
        let done = self.of("run.done");
        let done = done.last().map(|e| e["data"]["output"].clone());
        done.and_then(|r| r.as_str().map(String::from))
            .unwrap_or_default()
    }
    /// The journal stands as the plan says it should, with nothing owed.
    fn sound(&self, when: &str) {
        let src = std::fs::read_to_string(self.0.join("main.leash")).unwrap();
        let p = Program::parse(&src).unwrap();
        let a = p.audit(self.0.join("r.jsonl").to_str().unwrap()).unwrap();
        assert!(
            a.problems.is_empty() && a.remaining.is_empty(),
            "{when}: {:?} {:?}\n{:#?}",
            a.problems,
            a.remaining,
            self.events()
        );
    }
    /// Cut after each line, the run picked up gets to the end it had got to.
    fn cut_anywhere(&self, check: &dyn Fn(&str)) {
        let file = self.0.join("r.jsonl");
        let whole = std::fs::read_to_string(&file).unwrap();
        let lines: Vec<&str> = whole.lines().collect();
        for cut in 1..lines.len() {
            for beside in std::fs::read_dir(&self.0).unwrap().flatten() {
                let name = beside.file_name().to_string_lossy().to_string();
                if name.starts_with("r.jsonl") || name.starts_with(".board") {
                    let _ = std::fs::remove_file(beside.path());
                }
            }
            std::fs::write(&file, format!("{}\n", lines[..cut].join("\n"))).unwrap();
            let out = self.run();
            let when = format!(
                "cut after line {cut} of {}: {}",
                lines.len(),
                lines[cut - 1]
            );
            assert!(out.status.success(), "{when}: {}", told(&out));
            self.sound(&when);
            check(&when);
        }
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn told(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

#[test]
fn a_run_that_died_among_named_branches_goes_on_with_each() {
    let (url, _) = shop();
    let d = Desk::new(
        "named",
        &url,
        r#"
workflow main() -> Text {
  parallel a { call quote(from: "A-900") -> qa: Text }
  and b { call quote(from: "B-0") -> qb: Text }
  and c { call quote(from: "C-300") -> qc: Text }
  and best after 2 of a, b, c {
    let had = [qa ?? "-", qb ?? "-", qc ?? "-"].join("")
    let id = uuid()
  }
  and never after best if had.len > 3 { let n = "never" }
  and last after best, a, never { let l = "{had}{qa}{n ?? "."}" }
  return l
}
"#,
    );
    let began = Instant::now();
    let out = d.run();
    assert!(out.status.success(), "{}", told(&out));
    assert!(began.elapsed() < Duration::from_millis(3500));
    assert_eq!(d.result(), "-BCA.");
    let begun = d.of("branch.begun");
    assert_eq!(begun[0]["data"]["after"], serde_json::json!([1, 2]));
    // The best of them began before the slowest had ended.
    let all = d.events();
    let at = |what: &dyn Fn(&Value) -> bool| all.iter().position(what).unwrap();
    assert!(
        at(&|e| e["kind"] == "branch.begun")
            < at(&|e| e["kind"] == "call.done" && e["addr"].as_str().unwrap().contains("[0]"))
    );
    d.sound("whole");
    let ids = d.of("uuid.made");
    d.cut_anywhere(&|when| {
        let had = d.of("branch.begun");
        assert_eq!(had.len(), 2, "{when}");
        assert_eq!(d.of("branch.skipped").len(), 1, "{when}");
        assert_eq!(d.of("uuid.made").len(), ids.len(), "{when}");
        let result = d.result();
        assert_eq!(result.len(), 5, "{when}: {result}");
        assert!(result.ends_with("A."), "{when}: {result}");
        // With what they had when it began, and no more of it.
        assert_eq!(
            had[0]["data"]["after"].as_array().unwrap().len(),
            2,
            "{when}"
        );
        assert_eq!(result[..3].matches('-').count(), 1, "{when}: {result}");
    });
}

#[test]
fn a_run_that_died_in_a_counted_loop_goes_on_with_the_same_items() {
    let (url, ordered) = shop();
    let d = Desk::new(
        "counted",
        &url,
        r#"
workflow main() -> Text {
  all = for x in ["A-800", "B-400", "C-0", "D-1000"] parallel 4 {
    call quote(from: x) -> q: Text
    yield q
  } once 2 as early {
    call order(from: early.join("+")) -> o: Text
    let e = early.join("")
  }
  return "{o}: {e} of {all.join("")}"
}
"#,
    );
    let out = d.run();
    assert!(out.status.success(), "{}", told(&out));
    assert_eq!(d.result(), "ok: CB of ABCD");
    assert_eq!(ordered.lock().unwrap().len(), 1);
    d.sound("whole");
    d.cut_anywhere(&|when| {
        assert_eq!(d.of("branch.begun").len(), 1, "{when}");
        assert_eq!(d.of("item.ended").len(), 4, "{when}");
        let r = d.result();
        assert!(
            r.starts_with("ok: ") && r.ends_with(" of ABCD"),
            "{when}: {r}"
        );
        assert_eq!(r.len(), "ok: CB of ABCD".len(), "{when}: {r}");
    });
}

/// The one that returns ends it at once: nobody waits for the others.
#[test]
fn a_return_does_not_wait_for_the_others() {
    let (url, ordered) = shop();
    let d = Desk::new(
        "return",
        &url,
        r#"
workflow main() -> Text {
  parallel slow {
    call quote(from: "S-15000") -> s: Text
    call order(from: s) -> o: Text
  }
  and quick {
    call quote(from: "Q-200") -> q: Text
  }
  and out after quick if q == "Q" {
    for x in ["a-300", "b-0"] parallel 2 {
      call quote(from: x) -> y: Text
      if y == "b" { return "out with {q}{y}" }
    }
  }
  return "whole"
}
"#,
    );
    let began = Instant::now();
    let out = d.run();
    assert!(out.status.success(), "{}", told(&out));
    assert_eq!(d.result(), "out with Qb");
    assert!(
        began.elapsed() < Duration::from_secs(8),
        "{:?}",
        began.elapsed()
    );
    d.sound("whole");
    d.cut_anywhere(&|when| assert_eq!(d.result(), "out with Qb", "{when}"));
    assert!(ordered.lock().unwrap().is_empty());
}

/// Items that come while others are under way, for real: said by another
/// process, taken as they come, and there after a restart.
#[test]
fn a_run_that_died_in_a_growing_loop_has_the_items_it_was_given() {
    use leash::inbox::{FileInbox, Inbox, Signal};
    let d = Desk::new(
        "growing",
        "http://127.0.0.1:1",
        r#"
workflow main() -> Text {
  let first: List<Claim> = [{ case: "7", what: "a" }]
  done = for c in first and each signal claim where c.case == "7" parallel 3 {
    wait 700ms
    let id = uuid()
    yield "{c.what}{id.len}"
  }
  return done.join(",")
}
"#,
    );
    let journal = d.0.join("r.jsonl").to_string_lossy().to_string();
    let put = |n: usize, what: &str, case: &str| {
        let s = serde_json::json!({"signal": "claim", "id": format!("s-{n}"),
            "value": {"case": case, "what": what},
            "at": leash::inbox::now_ms(), "n": n, "by": "owner"});
        let inbox = FileInbox::beside(&journal);
        assert!(inbox.put(&Signal::from_json(&s).unwrap()).unwrap());
    };
    let out = std::thread::scope(|s| {
        s.spawn(|| {
            let began = Instant::now();
            while d.of("wait.started").is_empty() && began.elapsed() < Duration::from_secs(10) {
                std::thread::sleep(Duration::from_millis(10));
            }
            put(1, "b", "7");
            put(2, "z", "8");
            std::thread::sleep(Duration::from_millis(400));
            put(3, "c", "7");
        });
        d.run()
    });
    assert!(out.status.success(), "{}", told(&out));
    assert_eq!(d.result(), "a36,b36,c36", "{:#?}", d.events());
    assert_eq!(d.of("loop.grew").len(), 2);
    assert_eq!(d.of("signal.timeout").len(), 1);
    d.sound("whole");
    d.cut_anywhere(&|when| {
        assert_eq!(d.result(), "a36,b36,c36", "{when}");
        assert_eq!(d.of("signal.received").len(), 2, "{when}");
        assert_eq!(d.of("loop.grew").len(), 2, "{when}");
    });
}

#[test]
fn a_run_that_died_goes_on_once_the_same_items_were_enough() {
    let (url, ordered) = shop();
    let d = Desk::new(
        "enough",
        &url,
        r#"
workflow main() -> Text {
  all = for x in ["A-600", "B-300", "C-0", "D-900"] parallel 4 {
    call quote(from: x) -> q: Text
    yield q
  } once early.join("").len >= 3 as early {
    call order(from: early.join("+")) -> o: Text
    let e = early.join("")
  }
  return "{o}: {e} of {all.join("")}"
}
"#,
    );
    let out = d.run();
    assert!(out.status.success(), "{}", told(&out));
    assert_eq!(d.result(), "ok: CBA of ABCD");
    assert_eq!(ordered.lock().unwrap().len(), 1);
    d.sound("whole");
    d.cut_anywhere(&|when| {
        assert_eq!(d.of("branch.begun").len(), 1, "{when}");
        assert_eq!(d.of("item.ended").len(), 4, "{when}");
        let r = d.result();
        assert_eq!(r.len(), "ok: CBA of ABCD".len(), "{when}: {r}");
    });
}

// ---- `stop news`: one branch ends another ----

const ORDER: &str = r#"
workflow deal(id: Text) -> Text {
  parallel news {
    call quote(from: "news {id}") -> n: Text
    ask owner -> fine: Bool { label: "Is it fine?" }
    call order(from: "news {id}") -> p: Text
    stop watch
  } and size {
    wait 2h
    call quote(from: "size {id}") -> s: Text
  } and watch {
    wait for signal halt -> h
    stop news, size
  } and both after news, size {
    let over = "{n ?? "-"} {p ?? "-"} {s ?? "-"}"
  } and one after 1 of news, size {
    let first = "{n ?? "-"} {s ?? "-"}"
  }
  return "{over}, {h ?? "went through"}, {first ?? "neither"}"
}
"#;

/// The region of WCP-25, whatever is under way in it: a question, a pause.
#[test]
fn a_branch_that_is_stopped_goes_no_further() {
    plays(&format!(
        r#"{ORDER}
test "both are stopped" {{
  tool quote returns "seen"
  run deal(id: "7") as owner
  later 1m
  signal halt("the customer left")
  expect result == "- - -, the customer left, neither"
  expect called order 0 times
  expect event branch.stopped 2 times
  expect event branch.settled 2 times
  expect event branch.skipped 1 time
}}
test "nobody stops them, and the one that watched is not waited for" {{
  tool quote returns "seen"
  tool order returns "ok"
  answer fine with provide true
  run deal(id: "7") as owner
  later 3h
  expect result == "seen ok seen, went through, seen -"
  expect called order 1 time
  expect event branch.stopped 1 time
}}
test "one had ended, and stands" {{
  tool quote returns "seen"
  run deal(id: "7") as owner
  later 3h
  signal halt("late")
  expect result == "- - seen, late, - seen"
  expect event branch.stopped 2 times
  expect event branch.settled 1 time
}}
"#
    ));
}

/// The items of a loop under way (WCP-26): what they did stands, a call that
/// does something is waited for, and what they waited for is not.
#[test]
fn a_loop_is_stopped_with_its_items() {
    plays(
        r#"
lock till
workflow pay_one(who: Text) -> Text {
  on cancel { notify clerk "{who} was not paid" }
  wait 10m
  hold till { call order(from: who) -> o: Text }
  ask owner -> seen: Bool { label: "Seen?" }
  return o
}
workflow pay_all(all: List<Text>) -> Text {
  parallel paying {
    paid = for w in all parallel 3 { run pay_one(who: w) -> one  yield one }
    stop watch
  } and watch {
    wait for signal halt -> h
    stop paying
    let at = "stopped"
  }
  return "{paid?.len ?? 0} {at ?? "whole"} {h ?? "-"}"
}
test "while they wait to begin" {
  run pay_all(all: ["a", "b", "c"]) as owner
  later 5m
  signal halt("no")
  expect result == "0 stopped no"
  expect called order 0 times
  expect notified clerk "a was not paid"
  expect event workflow.cancelled 3 times
}
test "with calls out" {
  tool order takes 5m returns "ok"
  run pay_all(all: ["a", "b"]) as owner
  later 12m
  signal halt("no")
  later 20m
  expect result == "0 stopped no"
  expect called order 1 time
  expect event workflow.cancelled 2 times
}
"#,
    );
}

/// `stop` reaches out of a loop, an `if` and a `parallel` inside, by the name
/// of the innermost, and a branch that has not begun never does.
#[test]
fn a_branch_is_stopped_from_further_in_and_before_it_began() {
    plays(
        r#"
workflow main() -> Text {
  parallel first {
    wait 1h
    call quote(from: "first") -> a: Text
  } and later_on after first {
    call quote(from: "later") -> b: Text
  } and watch {
    for x in [1, 2, 3] parallel 3 {
      wait x * 1m
      if x == 2 {
        parallel { let y = x  } and first { wait 2h } and own { stop later_on, first }
      }
    }
    let done = "all three"
  }
  return "{a} {b ?? "-"} {done}"
}
test "the outer goes on, the inner is stopped" {
  tool quote returns "seen"
  run main() as owner
  later 30m
  later 45m
  expect result == "seen - all three"
  expect called quote 1 time
  expect event branch.stopped 2 times
  expect event branch.settled 2 times
}
"#,
    );
}

/// One stopped before it began is over when its turn would have come: what is
/// after it still waits for what it waited for, and has what that made.
#[test]
fn what_comes_after_a_branch_stopped_early_waits_for_its_turn() {
    plays(
        r#"
signal closed: Text
workflow main() -> Text {
  parallel dna {
    ask owner -> w: Text { label: "w?" }
  } and charge after dna {
    ask owner -> x: Text { label: "x?" }
  } and exhibits after charge {
    ask owner -> y: Text { label: "y?" }
  } and court after exhibits {
    let had = "{w.len}{x.len}"
    ask owner -> z: Text { label: "z?"  show: x }
  } and watch while court {
    wait for signal closed -> why
    stop exhibits
  }
  return "{w} {x} {y ?? "-"} {z} {had}"
}
test "stopped before its turn" {
  run main() as owner
  signal closed("now")
  answer w with provide "0"
  answer x with provide "10"
  answer z with provide "3"
  expect result == "0 10 - 3 12"
}
test "court is not asked before its turn" {
  run main() as owner
  signal closed("now")
  answer w with provide "0"
  expect waiting
  expect event ask.waiting 2 times
}
test "stopped in its turn" {
  run main() as owner
  answer w with provide "0"
  answer x with provide "10"
  signal closed("now")
  answer z with provide "3"
  expect result == "0 10 - 3 12"
}
test "stopped after its turn" {
  run main() as owner
  answer w with provide "0"
  answer x with provide "10"
  answer y with provide "2"
  signal closed("now")
  answer z with provide "3"
  expect result == "0 10 2 3 12"
}

workflow timed() -> Text {
  parallel first {
    wait 1h
    let a = "first"
  } and second after first {
    wait 5h
  } and third after second {
    wait 10m
    let ends = now()
    let b = "{a}, then {began.minutes_until(ends)}"
  } and watch while third {
    wait 90m
    stop second
  }
  return b
}
test "what comes after it goes by the time it was stopped" {
  run timed() as owner
  expect result == "first, then 100"
}
"#
        .replace(
            "workflow timed() -> Text {",
            "workflow timed() -> Text {\n  let began = now()",
        )
        .as_str(),
    );
}

/// One left out by its `if` hands on what it would have had, and in a run
/// that is picked up again it is over in its turn as it was then.
#[test]
fn what_comes_after_a_branch_left_out_has_what_that_would_have_had() {
    plays(
        r#"
workflow main(go: Bool) -> Text {
  parallel a {
    ask owner -> x: Text { label: "x?" }
  } and b after a if go {
    let y = "de"
  } and c after b {
    let n = "{x.len}"
    ask owner -> z: Text { label: "z?"  show: x }
  } and d after c if x.len == 3 {
    let m = "{n}{x}"
  } and e after d {
    let all = "{n} {x} {z}"
  }
  return "{all} {y ?? "-"} {m ?? "-"}"
}
test "left out" {
  run main(go: false) as owner
  answer x with provide "abc"
  answer z with provide "end"
  expect result == "3 abc end - 3abc"
}
test "two of them" {
  run main(go: false) as owner
  answer x with provide "ab"
  answer z with provide "end"
  expect result == "2 ab end - -"
}
test "played" {
  run main(go: true) as owner
  answer x with provide "abc"
  answer z with provide "end"
  expect result == "3 abc end de 3abc"
}
"#,
    );
}

/// `while work`: the one that watches is not waited for once there is nothing
/// left to watch, and plays to its end once it has stopped any of it.
#[test]
fn a_branch_goes_on_for_as_long_as_others_do() {
    plays(
        r#"
workflow main(long: Bool) -> Text {
  parallel asked {
    ask owner -> fine: Text { label: "Is it fine?" }
  } and priced {
    call quote(from: "size") -> s: Text
  } and withdrawn while asked, priced {
    wait for signal halt -> h
    stop asked, priced
    call order(from: "what it cost: {h}") -> back: Text
    wait 1h
    let undone = "undone, {back}"
  } and remind while asked if long {
    let told = repeat up to 5 until round == 5 {
      wait 1d
      notify owner "it waits for you"
      yield round
    }
  } and late after priced while asked {
    wait 9d
    let l = "late"
  }
  return "{fine ?? "nobody said"} {s ?? "-"} {undone ?? "kept"} {told ?? 0} {l ?? "."}"
}
test "answered on the third day" {
  run main(long: true) as owner
  tool quote returns "42"
  later 2d
  answer fine with provide "yes"
  later 1h
  expect result == "yes 42 kept 0 ."
  expect called order 0 times
  expect event notify.sent 2 times
  expect event branch.stopped 3 times
}
test "withdrawn, and put right to the end" {
  run main(long: false) as owner
  tool quote returns "42"
  tool order returns "paid back"
  later 3h
  signal halt("no")
  expect waiting
  later 1h
  expect result == "nobody said 42 undone, paid back 0 ."
}
test "it is not there to say yes, and somebody else is late" {
  run main(long: false) as owner
  tool quote returns "42"
  later 9d
  expect waiting
  answer fine with provide "no"
  expect result == "no 42 kept 0 late"
}
"#,
    );
}

#[test]
fn what_cannot_be_stopped_is_said_when_it_is_written() {
    let wf = |body: &str| format!("workflow main() -> Int {{\n{body}\n  return 1\n}}");
    for (body, why) in [
        (
            "  parallel a { let x = 1 } and b { stop c }",
            "`stop c`: no `parallel` around this step has a branch of that name",
        ),
        ("  stop a", "no `parallel` around this step"),
        (
            "  parallel a { let x = 1  stop a } and { let y = 1 }",
            "`stop a`: this step is in that branch itself",
        ),
        (
            "  parallel a { let x = 1 } and b { stop a, a }",
            "named twice after this `stop`",
        ),
        // What a branch that may be stopped makes may be none.
        (
            "  parallel a { let x = 1 } and b { stop a }\n  let z = x + 1",
            "none",
        ),
        // A wait with no end is ended by another that comes to its own.
        (
            "  parallel a { wait for signal halt -> h } and b { let y = 1 }",
            "or another branch of this `parallel` ends it, with `stop a`",
        ),
        (
            "  parallel a { wait for signal halt -> h  stop b } and b { wait for signal claim -> c  stop a }",
            "wait themselves for what may never come",
        ),
        (
            "  parallel a { wait for signal halt -> h } and b while a { wait for signal claim -> c }",
            "with `stop a`, or the branch goes on for as long as others do, `a while ...`",
        ),
        (
            "  parallel a while b { let x = 1 } and b { let y = 1 }",
            "a branch goes on beside branches written before it",
        ),
        (
            "  parallel a { let x = 1 } and b if x > 1 while a { let y = 1 }",
            "then for how long it goes on, then whether it is played",
        ),
        (
            "  parallel a { let x = 1 } and b while a { let y = 1 }\n  let z = y + 1",
            "none",
        ),
        (
            "  parallel { wait for signal halt -> h } and b { let y = 1 }",
            "a wait for a signal has an end",
        ),
    ] {
        refused(&wf(body), why);
    }
}

/// For real, with a slow service: it is not waited for, and a run that died
/// at any point goes on as it had been decided.
#[test]
fn a_run_that_died_as_a_branch_was_stopped_goes_on_as_it_was() {
    let (url, ordered) = shop();
    let d = Desk::new(
        "stopped",
        &url,
        r#"
workflow buy(what: Text) -> Text {
  on cancel { notify clerk "{what} is left" }
  call quote(from: what) -> q: Text
  call order(from: q) -> o: Text
  return o
}
workflow main() -> Text {
  parallel slow {
    run buy(what: "S-15000") -> s
  } and quick {
    call quote(from: "Q-100") -> q: Text
    let id = uuid()
  } and never {
    ask owner -> fine: Bool { label: "Fine?" }
  } and beside while quick, never {
    wait 50m
  } and watch after quick {
    call quote(from: "W-200") -> w: Text
    stop slow, quick, never
    let done = "{q}{w}"
  } and last after slow, watch {
    let l = "{s ?? "none"} {done}"
  }
  return l
}
"#,
    );
    let began = Instant::now();
    let out = d.run();
    assert!(out.status.success(), "{}", told(&out));
    assert_eq!(d.result(), "none QW");
    assert!(
        began.elapsed() < Duration::from_secs(8),
        "{:?}",
        began.elapsed()
    );
    d.sound("whole");
    let check = |when: &str| {
        assert_eq!(d.result(), "none QW", "{when}");
        let stopped = d.of("branch.stopped");
        assert_eq!(stopped.len(), 4, "{when}");
        let over = stopped.iter().filter(|e| e["data"]["over"] == true);
        assert_eq!(over.count(), 1, "{when}");
        assert_eq!(d.of("branch.settled").len(), 3, "{when}");
        assert_eq!(d.of("workflow.cancelled").len(), 1, "{when}");
        assert_eq!(d.of("notify.sent").len(), 1, "{when}");
        assert_eq!(d.of("uuid.made").len(), 1, "{when}");
    };
    check("whole");
    d.cut_anywhere(&check);
    assert!(ordered.lock().unwrap().is_empty());
}

/// The same of steps inside the other branches: one under way is not waited
/// for, one not begun is never played, what follows each goes on without it,
/// and wherever the run died it goes on as it had been decided.
#[test]
fn a_run_that_died_as_a_step_was_stopped_goes_on_as_it_was() {
    let (url, ordered) = shop();
    let d = Desk::new(
        "stopped-inside",
        &url,
        r#"
workflow buy(what: Text) -> Text {
  on cancel { notify clerk "{what} is left" }
  call quote(from: what) -> q: Text
  call order(from: q) -> o: Text
  return o
}
workflow main() -> Text {
  parallel {
    call quote(from: "Q-100") -> q: Text
    run buy(what: "S-15000") -> s
    ask owner -> fine: Bool { label: "Fine?" }
    call quote(from: "R-100") -> r: Text
    let id = uuid()
  } and {
    all = for x in ["A-15000", "B-15000"] parallel 2 {
      call quote(from: x) -> seen: Text
      yield seen ?? "-"
    }
  } and {
    call quote(from: "W-400") -> w: Text
    stop s, fine, seen
  }
  return "{q}{s ?? "none"}{fine == none}{r}{w}{all.join("")}"
}
"#,
    );
    let began = Instant::now();
    let out = d.run();
    assert!(out.status.success(), "{}", told(&out));
    assert!(
        began.elapsed() < Duration::from_secs(8),
        "{:?}",
        began.elapsed()
    );
    d.sound("whole");
    let check = |when: &str| {
        assert_eq!(d.result(), "QnonetrueRW--", "{when}");
        assert_eq!(d.of("stop.said").len(), 1, "{when}");
        let stopped = d.of("branch.stopped");
        assert_eq!(stopped.len(), 4, "{when}");
        assert!(
            stopped.iter().all(|e| e["data"]["by"].is_string()),
            "{when}"
        );
        assert_eq!(d.of("branch.settled").len(), 4, "{when}");
        assert_eq!(d.of("workflow.cancelled").len(), 1, "{when}");
        assert_eq!(d.of("notify.sent").len(), 1, "{when}");
        assert_eq!(d.of("ask.waiting").len(), 0, "{when}");
        assert_eq!(d.of("uuid.made").len(), 1, "{when}");
    };
    check("whole");
    d.cut_anywhere(&check);
    assert!(ordered.lock().unwrap().is_empty());
}
