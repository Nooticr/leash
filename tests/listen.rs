//! `listen timeout 7d { on order -> o { ... }  until signal closed -> c }`:
//! signals of several kinds, one after the other in the order they came,
//! until one that ends it, a condition or the time.

use leash::inbox::{FileInbox, Inbox, Signal};
use leash::{Program, Value};
use serde_json::json;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

const HEAD: &str = r#"
use roles { owner }

type Order { id: Text, cents: Int }
type Refund { id: Text, cents: Int, why: Text? }
signal order: Order
signal refund: Refund
signal closed: Text
"#;

const DAY: &str = r#"
workflow day(shop: Text) -> Text {
  told = listen timeout 12h quiet 2h {
    on order where o.id != "" -> o {
      let stamp = uuid()
      yield "{round}. {o.id} +{o.cents} {stamp.len}"
    }
    on refund -> r {
      if r.cents > 5000 { return "{told.len}, then a refund of {r.cents}" }
      if r.cents == 0 { continue }
      yield "{round}. {r.id} -{r.cents} {r.why ?? "for nothing"}"
    }
    until signal closed where c == shop -> c { yield "closed by {received(c).by}" }
    until told.len >= 4
  }
  return told.join("; ")
}
"#;

fn with(src: &str) -> String {
    format!("{HEAD}{src}")
}

fn plays(src: &str) {
    let src = with(src);
    let p = Program::parse(&src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")));
    let reports = p.test();
    assert!(!reports.is_empty());
    for r in reports {
        let why = r.failures.join("\n");
        assert!(r.failures.is_empty(), "test \"{}\":\n{why}\n{src}", r.name);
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
fn it_takes_each_as_it_came_until_one_of_its_ends() {
    let tests = r#"
test "until a signal" {
  run day(shop: "north") as owner
  signal order(Order { id: "A", cents: 100 })
  signal refund(Refund { id: "A", cents: 40 })
  signal closed("south")
  signal refund(Refund { id: "B", cents: 0 })
  expect waiting
  signal closed("north")
  expect result == "1. A +100 36; 2. A -40 for nothing; closed by owner"
}
test "until enough" {
  run day(shop: "north") as owner
  signal order(Order { id: "A", cents: 1 })
  signal order(Order { id: "", cents: 1 })
  signal order(Order { id: "B", cents: 2 })
  signal refund(Refund { id: "C", cents: 3, why: "late" })
  expect waiting
  signal order(Order { id: "D", cents: 4 })
  expect result == "1. A +1 36; 2. B +2 36; 3. C -3 late; 4. D +4 36"
}
test "until it is quiet" {
  run day(shop: "north") as owner
  later 1h59m
  signal order(Order { id: "A", cents: 1 })
  later 1h59m
  expect waiting
  later 1m
  expect result == "1. A +1 36"
}
test "until the time is over, however busy" {
  run day(shop: "north") as owner
  signal order(Order { id: "A", cents: 1 })
  later 100m
  signal refund(Refund { id: "A", cents: 0 })
  later 100m
  signal refund(Refund { id: "A", cents: 0 })
  later 100m
  signal refund(Refund { id: "A", cents: 0 })
  later 100m
  signal refund(Refund { id: "A", cents: 0 })
  later 100m
  signal refund(Refund { id: "A", cents: 0 })
  later 100m
  signal refund(Refund { id: "A", cents: 0 })
  later 100m
  signal refund(Refund { id: "A", cents: 0 })
  expect waiting
  later 20m
  expect result == "1. A +1 36"
}
test "nothing came" {
  run day(shop: "north") as owner
  later 2h
  expect result == ""
}
test "it returns out of the workflow" {
  run day(shop: "north") as owner
  signal order(Order { id: "A", cents: 1 })
  signal refund(Refund { id: "C", cents: 9000 })
  expect result == "1, then a refund of 9000"
}
"#;
    plays(&format!("{DAY}{tests}"));
}

/// A step that takes its time: what comes meanwhile is there for the next
/// round, and one that would end it waits its turn.
#[test]
fn what_comes_while_one_is_dealt_with_is_taken_after_it() {
    plays(
        r#"
api books {
  url: "http://127.0.0.1:1"
  key: K
  tool enter(id: Text) -> Text once  post "/enter"  "Enters it."
}
workflow day() -> Text {
  let least = 2
  got = listen timeout 1h * least {
    on order -> o { call enter(id: o.id) -> at: Text  yield "{o.id} at {at}" }
    until signal closed
  }
  let after = got.len
  wait for signal order timeout 1m -> late
  return "{got.join(", ")}; {after}; late: {late?.id ?? "none"}"
}
test "in turn" {
  tool enter when id == "A" takes 10m returns "10"
  tool enter when id == "B" takes 10m returns "20"
  run day() as owner
  signal order(Order { id: "A", cents: 1 })
  later 1m
  signal order(Order { id: "B", cents: 1 })
  signal closed("x")
  signal order(Order { id: "C", cents: 1 })
  later 9m
  expect waiting
  later 10m
  expect result == "A at 10, B at 20; 2; late: C"
}
"#,
    );
}

/// What came before it began is heard, unless it listens `from now`.
#[test]
fn it_may_leave_out_what_came_before() {
    plays(
        r#"
workflow all() -> Text {
  wait 1h
  got = listen timeout 1h { on order -> o { yield o.id } }
  return got.join(",")
}
workflow new() -> Text {
  wait 1h
  got = listen from now timeout 1h { on order -> o { yield o.id } }
  return got.join(",")
}
test "all" {
  run all() as owner
  signal order(Order { id: "A", cents: 1 })
  later 1h
  signal order(Order { id: "B", cents: 1 })
  later 1h
  expect result == "A,B"
}
test "the new ones" {
  run new() as owner
  signal order(Order { id: "A", cents: 1 })
  later 1h
  signal order(Order { id: "B", cents: 1 })
  signal order(Order { id: "C", cents: 1 })
  later 1h
  expect result == "B,C"
}
"#,
    );
}

/// The other way of a `race`, and a branch that is stopped, end one that says
/// no end of its own.
/// What it hears may depend on what it has heard: the list and the number of
/// the signal, as they stand when it waits.
#[test]
fn its_condition_reads_what_was_heard_so_far() {
    plays(
        r#"
signal bpm: Int
main() -> List<Int> {
  chart = listen timeout 1d {
    on bpm where b > (chart.last ?? 0) && round < 4 -> b { yield b }
    until chart.len >= 3
  }
  return chart
}
test "only what is higher than the last" {
  run main() as owner
  signal bpm(70)
  signal bpm(60)
  signal bpm(80)
  signal bpm(79)
  signal bpm(81)
  expect result == [70, 80, 81]
}
"#,
    );
}

/// A line may ask for one of each of several: they come when the last of
/// them does, and none of them is taken before.
#[test]
fn several_that_belong_together_are_one_that_came() {
    plays(
        r#"
main(shop: Text = "north") -> Text {
  told = listen timeout 12h {
    on order -> o { yield o.id }
    until signal refund and closed where c == shop && r.cents > 0 -> r, c { yield "{r.id} and {c}, by {received(c).by}" }
  }
  return told.join("; ")
}
test "it goes on until both are there" {
  run main() as owner
  signal order(Order { id: "A", cents: 1 })
  signal closed("north")
  signal order(Order { id: "B", cents: 1 })
  signal refund(Refund { id: "Q", cents: 0 })
  signal closed("south")
  signal order(Order { id: "C", cents: 1 })
  expect waiting
  signal refund(Refund { id: "R", cents: 5 })
  expect result == "A; B; C; R and north, by owner"
}
test "one of them is not enough" {
  run main() as owner
  signal closed("north")
  signal order(Order { id: "A", cents: 1 })
  later 12h
  expect result == "A"
}
"#,
    );
    // With no names; and what was there is left to who waits next.
    plays(
        r#"
main() -> Text {
  ids = listen quiet 1h {
    on order -> o { yield o.id }
    until signal refund and closed
    until ids.len == 2
  }
  wait for signal closed timeout 1s -> after
  return "{ids.join("")} {after ?? "nothing left"}"
}
test "both" {
  run main() as owner
  signal closed("a")
  signal order(Order { id: "A", cents: 1 })
  signal refund(Refund { id: "R", cents: 5 })
  later 1s
  expect result == "A nothing left"
}
test "the condition was first" {
  run main() as owner
  signal closed("a")
  signal order(Order { id: "A", cents: 1 })
  signal order(Order { id: "B", cents: 1 })
  expect result == "AB a"
}
"#,
    );
    // Pairs, one after the other, in the order in which each was whole.
    plays(
        r#"
main() -> Text {
  pairs = listen timeout 1h {
    on order and refund where o.id == r.id -> o, r { yield "{round}. {o.id}: {o.cents - r.cents}" }
    until signal closed
  }
  return pairs.join("; ")
}
test "each with its own" {
  run main() as owner
  signal order(Order { id: "A", cents: 10 })
  signal order(Order { id: "B", cents: 20 })
  signal refund(Refund { id: "B", cents: 1 })
  signal refund(Refund { id: "C", cents: 1 })
  signal refund(Refund { id: "A", cents: 2 })
  signal closed("x")
  expect result == "1. B: 19; 2. A: 8"
}
"#,
    );
}

/// The `where` of a line reads what was heard so far: whom the first was
/// about says whom the others are to be about.
#[test]
fn the_first_heard_says_what_belongs_to_it() {
    plays(
        r#"
main() -> List<Text> {
  told = listen timeout 1h {
    on order where (told.first ?? o.id) == o.id -> o { yield o.id }
    on refund where (told.first ?? "") == r.id -> r { yield "back {r.cents}" }
    until signal refund and closed where r.id == (told.first ?? "") && c == r.id && r.cents < 0 -> r, c
  }
  return told
}
test "what is about another is left" {
  run main() as owner
  signal refund(Refund { id: "B", cents: 1 })
  signal order(Order { id: "A", cents: 1 })
  signal order(Order { id: "B", cents: 1 })
  signal refund(Refund { id: "A", cents: 3 })
  signal closed("B")
  later 1h
  expect result == ["A", "back 3"]
}
"#,
    );
}

/// The steps that stand around each wait, and each step, leave the waiting
/// of its own lines alone.
#[test]
fn steps_around_a_wait_are_not_around_its_lines() {
    for kind in ["wait", "listen", "step"] {
        plays(&format!(
            r#"
signal go: Text
around {kind} {{ say "before {{step.kind}}"  proceed  say "after {{step.kind}}" }}
workflow w() -> Text {{
  wait 1s
  heard = listen timeout 2h {{ on go -> g {{ say "got {{g}}"  yield g }} until heard.len >= 2 }}
  return heard.join("+")
}}
test "it hears" {{
  run w() as owner
  signal go("x")
  signal go("y")
  expect result == "x+y"
  expect said "got y"
}}
"#
        ));
    }
}

#[test]
fn it_may_be_ended_from_outside() {
    plays(
        r#"
workflow first() -> Text {
  got = race {
    all = listen { on order -> o { yield o.cents }  until all.sum > 100 }
    yield "{all.sum}"
  } or {
    wait 1h
    yield "an hour"
  }
  return got
}
workflow beside() -> Text {
  parallel work { wait 3h  let done = "done" }
  and ears while work { listen { on order -> o { say "{o.id}" } } }
  return done
}
test "it is enough" {
  run first() as owner
  signal order(Order { id: "A", cents: 60 })
  signal order(Order { id: "B", cents: 60 })
  expect result == "120"
}
test "the hour is over" {
  run first() as owner
  signal order(Order { id: "A", cents: 60 })
  later 1h
  expect result == "an hour"
}
test "for as long as the other works" {
  run beside() as owner
  signal order(Order { id: "A", cents: 60 })
  later 1h
  signal order(Order { id: "B", cents: 60 })
  later 2h
  expect said "B"
  expect result == "done"
}
"#,
    );
}

#[test]
fn what_it_cannot_say_is_said_when_it_is_written() {
    let day = |body: &str| format!("workflow day(n: Int) -> Int {{\n{body}\n  return n\n}}\n");
    for (body, why) in [
        (
            "listen { on order -> o { say o.id } until signal closed }",
            "a `listen` has an end, so that the run is never left waiting for ever",
        ),
        (
            "listen timeout 1h { until signal closed }",
            "a `listen` hears something",
        ),
        (
            "listen timeout 1h { on order -> o { say o.id } until closed }",
            "`closed` is a signal: `until signal closed` ends the `listen` with it",
        ),
        (
            "listen timeout 1h { on order -> o { say o.id } until o.cents > 3 }",
            "`o` is one kind of signal, and `until` is asked after each, whatever it was",
        ),
        (
            "listen timeout 1h { on order -> o { yield o.id } }",
            "give it a name (`heard = listen ...`)",
        ),
        (
            "ids = listen timeout 1h { on order -> o { say o.id } }",
            "`ids = listen ...` never yields",
        ),
        (
            "ids = listen timeout 1h { on order -> o { yield o.id } on refund -> r { yield r.cents } }",
            "one signal of this `listen` yields a Text, another an Int",
        ),
        (
            "ids = listen timeout 1h { on order -> o { yield o.id } until ids.len }",
            "`until ids.len` is an Int",
        ),
        (
            "listen timeout 1h { on order -> o { say o.nope } }",
            "nope",
        ),
        (
            "listen timeout 1h { on ordr -> o { say \"x\" } }",
            "no signal of that name",
        ),
        (
            "listen timeout 1h { on order as o { say o.id } }",
            "the name of what came stands after `->`",
        ),
        (
            "listen timeout 1h { on order -> o }",
            "what is done with each `order` stands between braces",
        ),
        (
            "listen timeout 1h timeout 2h { on order -> o { say o.id } }",
            "`timeout` is said twice",
        ),
        (
            "listen timeout 5 { on order -> o { say o.id } }",
            "lacks a unit",
        ),
        (
            "listen timeout 1h { on order -> o { say o.id } until signal refund and closed -> r }",
            "each signal has a name, in the order they are named, or none has: `until signal refund and closed ... -> a, b`",
        ),
        (
            "listen timeout 1h { on order -> o { say o.id } until signal refund or closed }",
            "each has a line of its own: `until signal refund` and `until signal closed`",
        ),
        (
            "listen timeout 1h { on order or refund -> o { say \"x\" } }",
            "each has a line of its own: `on order { ... }` and `on refund { ... }`",
        ),
        (
            "listen timeout 1h { on order -> o { say o.id } until signal refund and closed where r.cents > 1 -> r, c }",
            "`until signal refund and closed`: `where r.cents > 1` does not read `c`",
        ),
        (
            "listen timeout 1h { on order -> o { say o.id } until signal refund and clozed }",
            "`until signal clozed`: no signal of that name",
        ),
        (
            "listen timeout 1h { on order -> o { say o.id } until signal order and closed }",
            "`on order` takes each `order` as it comes, so none is left for `until signal order and closed`",
        ),
        (
            "ids = listen timeout 1h { on order -> o { yield o.id } on order where o.cents > 3 -> o { yield \"dear\" } }",
            "`on order` takes each `order` as it comes, so none is left for `on order`",
        ),
    ] {
        refused(&day(body), why);
    }
}

/// A folder with one program, and the runs played of it by processes.
struct Desk(PathBuf);

impl Desk {
    fn new(name: &str, src: &str) -> Desk {
        let dir = std::env::temp_dir().join(format!("leash-listen-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("main.leash"), with(src)).unwrap();
        Desk(dir)
    }
    fn leash(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_leash"))
            .current_dir(&self.0)
            .args(args)
            .stdin(Stdio::null())
            .env("LEASH_HOME", self.0.join("home"))
            .output()
            .unwrap()
    }
    fn run(&self) -> Output {
        let args = [
            "run",
            "main.leash",
            "day",
            "shop=north",
            "--journal",
            "r.jsonl",
            "--as",
            "owner",
        ];
        self.leash(&args)
    }
    fn put(&self, n: usize, signal: &str, value: Value) {
        let journal = self.0.join("r.jsonl").to_string_lossy().to_string();
        let s = json!({"signal": signal, "id": format!("s-{n}"), "value": value,
            "at": leash::inbox::now_ms(), "n": n, "by": "owner"});
        let inbox = FileInbox::beside(&journal);
        assert!(inbox.put(&Signal::from_json(&s).unwrap()).unwrap());
    }
    fn events(&self) -> Vec<Value> {
        let text = std::fs::read_to_string(self.0.join("r.jsonl")).unwrap_or_default();
        text.lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect()
    }
    fn count(&self, kind: &str) -> usize {
        self.events().iter().filter(|e| e["kind"] == kind).count()
    }
    fn result(&self) -> String {
        let all = self.events();
        let done = all.iter().rfind(|e| e["kind"] == "run.done");
        let out = done.and_then(|e| e["data"]["output"].as_str());
        out.unwrap_or_default().to_string()
    }
    fn owed(&self) -> (Vec<String>, Vec<String>) {
        let src = std::fs::read_to_string(self.0.join("main.leash")).unwrap();
        let p = Program::parse(&src).unwrap();
        let a = p.audit(self.0.join("r.jsonl").to_str().unwrap()).unwrap();
        (a.problems, a.remaining)
    }
    /// Its run is over: cut after any line of it, it comes to the same again.
    fn cut_anywhere(&self, want: &str, received: usize, rounds: usize) {
        let file = self.0.join("r.jsonl");
        let whole = std::fs::read_to_string(&file).unwrap();
        let lines: Vec<&str> = whole.lines().collect();
        for cut in 1..=lines.len() {
            for beside in std::fs::read_dir(&self.0).unwrap().flatten() {
                let name = beside.file_name().to_string_lossy().to_string();
                if name.starts_with("r.jsonl") || name.starts_with(".board") {
                    let _ = std::fs::remove_file(beside.path());
                }
            }
            std::fs::write(&file, format!("{}\n", lines[..cut].join("\n"))).unwrap();
            let out = self.run();
            let when = format!("cut after line {cut}: {}", lines[cut - 1]);
            assert!(out.status.success(), "{when}: {}", told(&out));
            assert_eq!(self.result(), want, "{when}");
            assert_eq!(self.count("signal.received"), received, "{when}");
            assert_eq!(self.count("listen.round"), rounds, "{when}");
            assert_eq!(self.count("listen.over"), 1, "{when}");
            assert_eq!(self.owed(), (vec![], vec![]), "{when}");
        }
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn told(o: &Output) -> String {
    let of = |b: &[u8]| String::from_utf8_lossy(b).to_string();
    format!("{}{}", of(&o.stdout), of(&o.stderr))
}

/// Parked between two signals, and killed after any line of its journal, a
/// run takes each signal once and in the order they came.
#[test]
fn a_run_picked_up_goes_on_listening_where_it_was() {
    let d = Desk::new("cut", DAY);
    let out = d.run();
    assert!(told(&out).contains("order"), "{}", told(&out));
    let (problems, remaining) = d.owed();
    assert!(problems.is_empty(), "{problems:?}");
    let on = "listen for order, refund (it goes on)";
    assert!(remaining.iter().any(|r| r.contains(on)), "{remaining:?}");
    // Sent while nobody plays it: two kinds, one after the other.
    d.put(1, "refund", json!({"id": "R", "cents": 7, "why": null}));
    d.put(2, "order", json!({"id": "A", "cents": 1}));
    d.put(3, "refund", json!({"id": "Q", "cents": 0, "why": null}));
    d.run();
    assert_eq!(d.result(), "", "{:#?}", d.events());
    assert_eq!(d.count("listen.round"), 3);
    d.put(4, "closed", json!("south"));
    d.put(5, "order", json!({"id": "B", "cents": 2}));
    d.put(6, "closed", json!("north"));
    d.put(7, "order", json!({"id": "late", "cents": 3}));
    let out = d.run();
    assert!(out.status.success(), "{}", told(&out));
    let want = "1. R -7 for nothing; 2. A +1 36; 4. B +2 36; closed by owner";
    assert_eq!(d.result(), want, "{:#?}", d.events());

    d.cut_anywhere(want, 5, 5);
}

/// The same with two that end it together: whichever line it stopped after,
/// the set it took is the one it goes on with.
#[test]
fn a_run_picked_up_takes_a_set_whole() {
    let d = Desk::new(
        "set",
        r#"
workflow day(shop: Text) -> Text {
  access { run: [owner] }
  told = listen timeout 12h {
    on order -> o { yield o.id }
    until signal refund and closed where c == shop && r.id == c -> r, c { yield "{r.cents} {c}" }
  }
  return told.join("; ")
}
"#,
    );
    d.run();
    d.put(1, "refund", json!({"id": "north", "cents": 7, "why": null}));
    d.put(2, "order", json!({"id": "A", "cents": 1}));
    d.put(3, "closed", json!("south"));
    d.run();
    assert_eq!(d.result(), "", "{:#?}", d.events());
    assert_eq!(d.count("signal.received"), 1);
    d.put(4, "order", json!({"id": "B", "cents": 1}));
    d.put(5, "closed", json!("north"));
    d.put(6, "order", json!({"id": "late", "cents": 1}));
    d.run();
    let want = "A; B; 7 north";
    assert_eq!(d.result(), want, "{:#?}", d.events());
    d.cut_anywhere(want, 4, 3);
}
