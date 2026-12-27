//! `race { ... } or { ... }` and `for ... first N`: the first to come in
//! counts, and the others are stopped as a run is. And `parallel { ... } and
//! { ... }`: all of them count, each with steps of its own.

use leash::{Program, Value};
use serde_json::json;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

const RACES: &str = r#"
use roles { owner }

agent fast { provider: anthropic  model: "claude-haiku-5-5" }
agent slow { provider: anthropic  model: "claude-opus-5-6" }

lock desk

workflow main(topic: Text) -> Text {
  let answer = race {
    task draft -> a: Text { by: fast  goal: "Write one line about {topic}"  ensure a != "" }
    yield a
  } or {
    task essay -> b: Text { by: slow  goal: "Write one line about {topic}, with care"  ensure b != "" }
    yield b
  }
  return answer
}

// Whichever comes first: a person, or the time.
workflow approve(what: Text) -> Text {
  let said = race {
    ask owner -> ok: Approval { label: "Go on with it?" show: what }
    yield "approved"
  } or {
    wait 2d
    say "nobody answered about {what}"
    yield "late"
  }
  return said
}

workflow side(topic: Text) -> Text {
  on cancel { notify owner "side stopped" }
  hold desk {
    ask owner -> ok: Approval { label: "In the desk?" }
  }
  return "side"
}

workflow both(topic: Text) -> Text {
  let x = race {
    run side(topic: topic) -> s
    yield s
  } or {
    task draft -> a: Text { by: fast  goal: "Write one line about {topic}"  ensure a != "" }
    yield a
  }
  hold desk within 1s { say "mine now" }
  return x
}

workflow firsts(topics: List<Text>) -> Text {
  let good = for t in topics parallel 3 first 2 {
    task draft -> a: Text { by: fast  goal: "Write one line about {t}"  ensure a != "" }
    if a != "no" { yield a }
  }
  return good.join(", ")
}
workflow firsts_in_order(topics: List<Text>) -> Text {
  let good = for t in topics first 2 {
    task draft -> a: Text { by: fast  goal: "Write one line about {t}"  ensure a != "" }
    if a != "no" { yield a }
  }
  return good.join(", ")
}
workflow spare(topic: Text) -> Text {
  let answer = race isolated as lost with kind {
    task draft -> a: Text { by: fast  goal: "Write one line about {topic}"  ensure a != "" }
    yield a
  } or {
    task essay -> b: Text { by: slow  goal: "Write one line about {topic}, with care"  ensure b != "" }
    yield b
  }
  for (n, why, kind) in lost { say "way {n} was lost ({kind}): {why}" }
  return "{answer} {lost.len}"
}

test "the first way comes in" {
  run main(topic: "tea") as owner
  task draft returns "short"
  task essay returns "long"
  expect done
  expect result == "short"
}
test "the first way fails, so the race does" {
  run main(topic: "tea") as owner
  task draft returns 7
  task essay returns "long"
  expect failed
}
test "one fails, and the other is taken" {
  run spare(topic: "tea") as owner
  task draft returns 7
  task essay returns "long"
  expect done
  expect result == "long 1"
}
test "both fail" {
  run spare(topic: "tea") as owner
  task draft returns 7
  task essay returns 7
  expect failed
}
test "a yes in time" {
  run approve(what: "the plan") as owner
  answer ok with approve
  expect done
  expect result == "approved"
}
test "nobody answers" {
  run approve(what: "the plan") as owner
  later 3d
  expect done
  expect result == "late"
}
test "both open" {
  run approve(what: "the plan") as owner
  expect waiting
}
test "the loser lets go of the desk" {
  run both(topic: "tea") as owner
  task draft returns "short"
  expect done
  expect result == "short"
  expect event workflow.cancelled in side
  expect event lock.released
  expect event notify.sent
}
test "two good ones are enough" {
  run firsts(topics: ["a", "b", "c", "d"]) as owner
  task draft when t == "a" returns "no"
  task draft when t == "b" returns "B"
  task draft when t == "c" returns "C"
  expect done
  expect result == "B, C"
}
test "in order" {
  run firsts_in_order(topics: ["a", "b", "c", "d"]) as owner
  task draft when t == "a" returns "no"
  task draft when t == "b" returns "B"
  task draft when t == "c" returns "C"
  expect done
  expect result == "B, C"
}
test "too few" {
  run firsts(topics: ["a", "b"]) as owner
  task draft when t == "a" returns "no"
  task draft when t == "b" returns "B"
  expect done
  expect result == "B"
}

workflow hedged(topic: Text) -> Text {
  let answer = race {
    task draft -> a: Text { by: fast  goal: "Write one line about {topic}"  ensure a.words <= 9 }
    yield a
  } or {
    wait 30s
    task essay -> b: Text { by: slow  goal: "Write one line about {topic}"  ensure b.words <= 9 }
    yield b
  }
  return answer
}
workflow bounded(topic: Text) -> Text {
  race {
    task draft -> a: Text { by: fast  goal: "Write one line about {topic}"  ensure a.words <= 9 }
    say a
  } or {
    wait 5m
    fail "no answer in five minutes"
  }
  return "done"
}
workflow plain(topic: Text) -> Text {
  task draft -> a: Text { by: fast  goal: "Write one line about {topic}"  ensure a.words <= 9 }
  return a
}
// The race around, and a race within.
workflow nested(topic: Text) -> Text {
  let answer = race {
    let inner = race {
      wait 1h
      yield "hour"
    } or {
      wait 2h
      yield "two"
    }
    yield "inner {inner}"
  } or {
    wait 90m
    yield "ninety"
  }
  return answer
}
workflow in_loop(ks: List<Int>) -> Text {
  let got = for k in ks parallel 2 {
    let x = race { wait 1d  yield "late {k}" } or { if k > 1 { wait 5h }  yield "soon {k}" }
    yield x
  }
  return got.join(", ")
}

test "fast enough" {
  run hedged(topic: "tea") as owner
  task draft takes 10s returns "short"
  task essay returns "long"
  later 20s
  expect done
  expect result == "short"
}
test "the spare is asked, and answers first" {
  run hedged(topic: "tea") as owner
  task draft takes 10m returns "short"
  task essay takes 5s returns "long"
  later 31s
  later 10s
  expect done
  expect result == "long"
}
test "too slow" {
  run bounded(topic: "tea") as owner
  task draft takes 10m returns "short"
  later 6m
  expect failed
}
test "in time" {
  run bounded(topic: "tea") as owner
  task draft takes 2m returns "short"
  later 6m
  expect done
}
test "outside a race it is waited for" {
  run plain(topic: "tea") as owner
  task draft takes 2m returns "short"
  later 6m
  expect done
}
test "not there yet" {
  run plain(topic: "tea") as owner
  task draft takes 2m returns "short"
  expect waiting
}
test "a race in a race" {
  run nested(topic: "tea") as owner
  later 1h
  expect done
  expect result == "inner hour"
}
test "a race in a loop" {
  run in_loop(ks: [1, 2, 3]) as owner
  later 6h
  expect done
  expect result == "soon 1, soon 2, soon 3"
}
"#;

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

#[test]
fn the_races_of_a_program_play_as_its_tests_say() {
    for r in accepted(RACES).test() {
        assert!(
            r.failures.is_empty(),
            "test \"{}\":\n{}",
            r.name,
            r.failures.join("\n")
        );
    }
}

#[test]
fn what_a_race_cannot_be_is_said_when_it_is_written() {
    let wf = |body: &str| {
        format!("workflow main(xs: List<Int> = [1]) -> Text {{\n{body}\n  return \"x\"\n}}")
    };
    for (body, why) in [
        (
            "let a = race { wait 1s  yield 1 } or { wait 2s }",
            "needs a `yield` in each of its ways",
        ),
        (
            "let a = race { yield 1 } or { yield \"x\" }",
            "one way of this `race` yields an Int, another a Text",
        ),
        (
            "race { yield 1 } or { yield 2 }",
            "this `race` yields a value: give it a name",
        ),
        ("race { wait 1s }", "is run by two ways or more"),
        (
            "for x in xs { race { break } or { wait 1s } }",
            "`break` inside a `race`",
        ),
        (
            "race { let a = 1 } or { wait 1s }\n  say \"{a}\"",
            "`a` is read before anything produces it",
        ),
        (
            "for x in xs first 2 { say \"{x}\" }",
            "`first` counts the items that yield something",
        ),
        ("let a = for x in xs first 0 { yield x }", "at least 1"),
        (
            "let a = for x in xs first \"two\" { yield x }",
            "how many items `first` waits for",
        ),
        (
            "if xs.len > 1 { yield 1 }",
            "this `if` yields a value: give it a name",
        ),
    ] {
        refused(&wf(body), why);
    }
}

/// A model that hands in `says` after so long, to whoever asks.
fn model(says: &'static str, after: Duration) -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let mut reader = BufReader::new(&stream);
                let mut length = 0;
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
                std::thread::sleep(after);
                let said = json!({"line": says}).to_string();
                let reply =
                    json!({"choices": [{"message": {"role": "assistant", "content": said}}],
                    "usage": {"prompt_tokens": 100, "completion_tokens": 10}})
                    .to_string();
                let mut out = &stream;
                let _ = write!(out, "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}", reply.len());
            });
        }
    });
    format!("http://127.0.0.1:{port}/v1")
}

/// A folder with one program, and the runs played of it by processes.
struct Desk(PathBuf);

impl Desk {
    fn new(name: &str, src: &str) -> Desk {
        let dir = std::env::temp_dir().join(format!("leash-race-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("main.leash"), src).unwrap();
        Desk(dir)
    }
    fn leash(&self, args: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_leash"));
        c.current_dir(&self.0).args(args);
        c.env("LEASH_HOME", self.0.join("home"));
        c
    }
    fn start(&self) -> Child {
        let mut c = self.leash(&["run", "main.leash", "--journal", "r.jsonl", "--as", "owner"]);
        c.stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    }
    fn run(&self) -> Output {
        self.start().wait_with_output().unwrap()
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
    /// Waits until the run has written one of these.
    fn until(&self, kind: &str) {
        let began = Instant::now();
        while self.of(kind).is_empty() {
            assert!(
                began.elapsed() < Duration::from_secs(20),
                "no {kind} in {:#?}",
                self.events()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    /// The journal stands as the plan says it should, with nothing owed.
    fn sound(&self) {
        let p =
            Program::parse(&std::fs::read_to_string(self.0.join("main.leash")).unwrap()).unwrap();
        let a = p.audit(self.0.join("r.jsonl").to_str().unwrap()).unwrap();
        assert!(
            a.problems.is_empty() && a.remaining.is_empty(),
            "{:?} {:?}",
            a.problems,
            a.remaining
        );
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

const SLOW: Duration = Duration::from_secs(20);

/// A program or a script that only reads is stopped; one that acts has its
/// time, since what it did is done.
#[cfg(unix)]
#[test]
fn a_program_that_lost_is_stopped_if_it_only_reads() {
    let race = |sets: &str, call: &str| {
        format!(
            r#"
{sets}
workflow main() -> Text {{
  let answer = race {{
    {call} -> t: Text
    yield "slow"
  }} or {{
    wait 500ms
    yield "quick"
  }}
  return answer
}}
"#
        )
    };
    let took = |name: &str, src: String| {
        let d = Desk::new(name, &src);
        let began = Instant::now();
        let out = d.run();
        assert!(told(&out).contains("quick"), "{}", told(&out));
        began.elapsed()
    };
    let call = "call sleep(args: [\"20\"])";
    let reads = "tools box { allow: [sleep]  reads: all }";
    let time = took("program", race(reads, call));
    assert!(time < SLOW / 2, "it took {time:?}");
    let call = "call sleep(args: [\"3\"])";
    let time = took("acts", race("tools box { allow: [sleep] }", call));
    assert!(time >= Duration::from_secs(3), "it took {time:?}");
}

#[test]
fn a_model_that_lost_is_not_waited_for() {
    let (quick, slow) = (
        model("short", Duration::from_millis(300)),
        model("long", SLOW),
    );
    let d = Desk::new(
        "models",
        &format!(
            r#"
agent quick {{ provider: openai url: "{quick}" model: "q" tool_calls: json }}
agent slow {{ provider: openai url: "{slow}" model: "s" tool_calls: json }}
workflow main() -> Text {{
  let answer = race {{
    task essay -> line: Text {{ by: slow goal: "One line." ensure line.words <= 9 }}
    yield line
  }} or {{
    task draft -> line: Text {{ by: quick goal: "One line." ensure line.words <= 9 }}
    yield line
  }}
  return answer
}}
"#
        ),
    );
    let began = Instant::now();
    let out = d.run();
    assert!(out.status.success(), "{}", told(&out));
    assert!(told(&out).contains("short"), "{}", told(&out));
    assert!(began.elapsed() < SLOW / 2, "it took {:?}", began.elapsed());
    assert_eq!(d.of("race.won")[0]["data"]["won"], 1);
    assert_eq!(d.of("race.settled").len(), 1);
    // What the other would have cost is not known, and that it was asked is.
    assert_eq!(d.of("turn.dropped")[0]["data"]["agent"], "slow");
    assert_eq!(d.of("agent.turn").len(), 1);
    d.sound();
    // Over is over: played again, it only reads back what it did.
    let was = d.events().len();
    assert!(told(&d.run()).contains("short"));
    assert_eq!(d.events().len(), was);
}

#[test]
fn an_answer_given_while_the_other_way_works_is_heard() {
    let slow = model("long", SLOW);
    let d = Desk::new(
        "answer",
        &format!(
            r#"
use roles {{ owner }}
agent slow {{ provider: openai url: "{slow}" model: "s" tool_calls: json }}
workflow main() -> Text {{
  let answer = race {{
    task essay -> line: Text {{ by: slow goal: "One line." ensure line.words <= 9 }}
    yield line
  }} or {{
    ask owner -> own: Text {{ label: "Or write it yourself" }}
    yield own
  }}
  return answer
}}
"#
        ),
    );
    let began = Instant::now();
    let run = d.start();
    d.until("ask.waiting");
    d.until("task.started");
    let id = d.of("ask.waiting")[0]["data"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let a = d
        .leash(&[
            "answer", "r.jsonl", &id, "provide", "--value", "\"mine\"", "--as", "owner",
        ])
        .output()
        .unwrap();
    assert!(a.status.success(), "{}", told(&a));
    let out = run.wait_with_output().unwrap();
    assert!(
        out.status.success() && told(&out).contains("mine"),
        "{}",
        told(&out)
    );
    assert!(began.elapsed() < SLOW / 2, "it took {:?}", began.elapsed());
    assert_eq!(d.of("turn.dropped").len(), 1);
    d.sound();
}

/// A way that holds a lock and has said it will tidy up; and a short one.
const TIDY: &str = r#"
use roles { owner }
lock desk
workflow side() -> Text {
  on cancel { notify owner "side stopped" }
  hold desk { ask owner -> ok: Approval { label: "In the desk?" } }
  return "side"
}
workflow main() -> Text {
  let x = race {
    run side() -> s
    yield s
  } or {
    wait 1s
    yield "quick"
  }
  hold desk within 0s { say "the desk is free" }
  return x
}
"#;

#[test]
fn a_question_is_withdrawn_and_a_lock_let_go_of() {
    let d = Desk::new("withdrawn", TIDY);
    let out = d.run();
    assert!(out.status.success(), "{}", told(&out));
    assert_eq!(d.of("workflow.cancelled").len(), 1);
    assert_eq!(d.of("notify.sent").len(), 1);
    assert_eq!(d.of("lock.taken").len(), 2);
    assert_eq!(d.of("lock.released").len(), 2);
    let id = d.of("ask.waiting")[0]["data"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let late = d
        .leash(&["answer", "r.jsonl", &id, "approve", "--as", "owner"])
        .output()
        .unwrap();
    assert!(!late.status.success(), "{}", told(&late));
    d.sound();
}

#[test]
fn a_run_that_died_as_the_race_was_won_winds_up_the_others() {
    let d = Desk::new("died", TIDY);
    assert!(d.run().status.success());
    let file = d.0.join("r.jsonl");
    let whole = std::fs::read_to_string(&file).unwrap();
    // Cut after each line from the moment it was won: whatever had been
    // written by then, the run picked up gets to the same end.
    let lines: Vec<&str> = whole.lines().collect();
    let won = lines
        .iter()
        .position(|l| l.contains("\"race.won\""))
        .unwrap();
    for cut in 1..lines.len() {
        std::fs::remove_file(&file).unwrap();
        for beside in std::fs::read_dir(&d.0).unwrap().flatten() {
            let name = beside.file_name().to_string_lossy().to_string();
            if name.starts_with("r.jsonl") || name.starts_with(".board") {
                let _ = std::fs::remove_file(beside.path());
            }
        }
        std::fs::write(&file, format!("{}\n", lines[..cut].join("\n"))).unwrap();
        let out = d.run();
        assert!(
            out.status.success(),
            "cut after line {cut} of {}: {}",
            lines.len(),
            told(&out)
        );
        for (kind, times) in [
            ("race.won", 1),
            ("race.settled", 1),
            ("workflow.cancelled", 1),
            ("notify.sent", 1),
            ("run.done", 1),
        ] {
            assert_eq!(
                d.of(kind).len(),
                times,
                "{kind}, cut after line {cut} (won at {won}): {:#?}",
                d.events()
            );
        }
        d.sound();
    }
}

/// Signals that come while the run is busy are all there when its race
/// begins: both ways hear one at the same moment, and one way loses. The one
/// that came first wins, not the one whose way was the quicker to look.
#[test]
fn a_signal_heard_by_the_way_that_lost_is_there_for_the_next_race() {
    let src = r#"
use roles { robot }
type U { seq: Int }
signal first: U
signal second: U

/// Counts what it is given.
tools desk {
  url: "http://desk.invalid/mcp"
  tool note(seq: Int) -> Text "Writes it down."
}

workflow main() -> Text {
  access { run: [robot] }
  got = for n in range(1, 2) {
    x = race {
      wait for signal first timeout 20s -> a
      yield if a == none { "nothing" } else { "first" }
    } or {
      wait for signal second timeout 20s -> b
      yield if b == none { "nothing" } else { "second" }
    }
    yield x
  }
  return got.join(", ")
}
"#;
    let p = accepted(src);
    for round in 0..20 {
        let dir = std::env::temp_dir().join(format!("leash-heard-{}-{round}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let journal = dir.join("r.jsonl").to_string_lossy().to_string();
        let now = leash::inbox::now_ms();
        let inbox = leash::inbox::FileInbox::beside(&journal);
        // Now one before the other, now the other; now in the same millisecond.
        let names = match round % 2 {
            0 => ["second", "first"],
            _ => ["first", "second"],
        };
        for (i, name) in names.iter().enumerate() {
            use leash::inbox::Inbox;
            let apart = if round % 4 < 2 { i as u64 } else { 0 };
            let s = json!({"signal": name, "id": format!("{name}-1"), "value": {"seq": i},
                "at": now + 5_000 + apart, "n": i + 1, "by": "robot"});
            assert!(inbox
                .put(&leash::inbox::Signal::from_json(&s).unwrap())
                .unwrap());
        }
        let none = json!({});
        let r = leash::Engine::live(&p)
            .journal(&journal)
            .inbox(inbox)
            .run(None, &none, &none, "robot")
            .unwrap();
        let text = std::fs::read_to_string(&journal).unwrap();
        let leash::Outcome::Done(out) = r.outcome else {
            panic!("{:?}\n{text}", r.outcome)
        };
        let out = out.as_str().unwrap().to_string();
        assert_eq!(out, names.join(", "), "{text}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn the_first_two_of_many_are_enough() {
    let (quick, slow) = (model("ok", Duration::from_millis(200)), model("late", SLOW));
    let d = Desk::new(
        "first",
        &format!(
            r#"
agent quick {{ provider: openai url: "{quick}" model: "q" tool_calls: json }}
agent slow {{ provider: openai url: "{slow}" model: "s" tool_calls: json }}
workflow main() -> Text {{
  let got = for n in [1, 2, 3, 4, 5] parallel 5 first 2 {{
    if n % 2 == 1 {{
      task essay -> line: Text {{ by: slow goal: "One line, {{n}}." ensure line.words <= 9 }}
      yield "{{line}} {{n}}"
    }} else {{
      task draft -> line: Text {{ by: quick goal: "One line, {{n}}." ensure line.words <= 9 }}
      yield "{{line}} {{n}}"
    }}
  }}
  return got.join(", ")
}}
"#
        ),
    );
    let began = Instant::now();
    let out = d.run();
    assert!(
        out.status.success() && told(&out).contains("ok 2, ok 4"),
        "{}",
        told(&out)
    );
    assert!(began.elapsed() < SLOW / 2, "it took {:?}", began.elapsed());
    assert_eq!(d.of("loop.enough")[0]["data"]["items"], json!([1, 3]));
    assert_eq!(d.of("turn.dropped").len(), 3);
    d.sound();
}

const BRANCHES: &str = r#"
use roles { owner }
workflow double(n: Int) -> Int { wait 1s  return n * 2 }

workflow main(asked: Bool = false) -> Text {
  let from = now()
  parallel {
    run double(1) -> a
    run double(a) -> b
    let half = now()
  } and {
    let e = for i in [1, 2] { run double(i) -> d  yield d }
    let id = uuid()
  } and {
    let said = if asked {
      ask owner -> ok: Text { label: "Go on?"  show: from }
      yield ok
    } else { yield "not asked" }
  }
  let to = now()
  ensure from.minutes_until(half) >= 0 && half.minutes_until(to) >= 0
  return "{b} {e} {said} {id.len} {from} {half} {to}"
}

workflow each(names: List<Text>) -> Text {
  let yes = for name in names parallel 5 {
    race {
      ask owner -> ok: Text { label: "Did they come?"  show: name }
      if ok == "yes" { yield name }
    } or { wait 7d }
  }
  return yes.join(" ")
}

workflow rounds() -> Int {
  let n = repeat up to 5 until go == "enough" {
    ask owner -> go: Text { label: "Again?"  show: round }
    yield round
  }
  return n
}

test "each branch has steps that follow one another" {
  run main(asked: true) as owner
  clock "2027-01-01T08:00:00Z"
  later 90m
  answer ok with provide "yes"
  expect done
}

test "an answer says which question it is for" {
  run each(names: ["ana", "bo", "cy", "di"]) as owner
  answer ok when name == "cy" with provide "no"
  answer ok when name != "bo" && name != "cy" with provide "yes"
  later 8d
  expect result == "ana di"
}

test "a line with no `when` takes a question no other speaks of" {
  run each(names: ["ana", "bo"]) as owner
  answer ok with provide "no"
  answer ok when name == "ana" with provide "yes"
  expect result == "ana"
}

test "and holds for each round it speaks of" {
  run rounds() as owner
  answer go when round < 4 with provide "again"
  answer go when round == 4 with provide "enough"
  expect result == 4
}
"#;

#[test]
fn branches_and_answers_play_as_their_tests_say() {
    for r in accepted(BRANCHES).test() {
        assert!(
            r.failures.is_empty(),
            "test \"{}\":\n{}",
            r.name,
            r.failures.join("\n")
        );
    }
}

#[test]
fn what_a_branch_or_an_answer_cannot_be_is_said_when_it_is_written() {
    let wf = |body: &str| format!("workflow main() -> Text {{\n{body}\n  return \"x\"\n}}");
    for (body, why) in [
        (
            "parallel { let a = 1  say \"{a}\" }",
            "a `let` there follows nothing",
        ),
        (
            "parallel { wait 1s } or { wait 2s }",
            "`and` stands between them",
        ),
        ("race { wait 1s } and { wait 2s }", "joined by `or`"),
        ("parallel { wait 1s } and { }", "has no step"),
        (
            "parallel { let a = 1 } and { say \"{a}\" }",
            "`a` is read before anything produces it",
        ),
        (
            "parallel { let a = 1 } and { let a = 2 }",
            "two steps of this `parallel` block produce `a`",
        ),
        (
            "let b = for x in [1] { parallel { say \"a\"  yield 1 } and { say \"b\" } }",
            "a branch of a `parallel` hands nothing out",
        ),
        ("let a = now() + 1", "`let at = now()`"),
        ("let a = Date.now()", "`let at = now()`"),
        ("say \"{now}\"", "`let at = now()`"),
    ] {
        refused(&wf(body), why);
    }
    let test = |line: &str| BRANCHES.replace("answer ok with provide \"no\"", line);
    refused(
        &test("answer ok when nme == \"bo\" with provide \"no\""),
        "`nme` is not defined here (did you mean `name`?)",
    );
}

/// Whatever had been written when it died, a run picked up reads back the
/// moments and the id it had, and ends with what it would have ended with.
#[test]
fn a_run_that_died_among_its_branches_goes_on_with_each() {
    let d = Desk::new("branches", BRANCHES);
    let began = Instant::now();
    let out = d.run();
    assert!(out.status.success(), "{}", told(&out));
    // Two waits of a second in each of two branches: two seconds, not four.
    let took = began.elapsed();
    assert!(
        took < Duration::from_millis(3500),
        "one after the other: {took:?}"
    );
    let file = d.0.join("r.jsonl");
    let whole = std::fs::read_to_string(&file).unwrap();
    let lines: Vec<&str> = whole.lines().collect();
    for cut in (1..lines.len()).step_by(3) {
        for beside in std::fs::read_dir(&d.0).unwrap().flatten() {
            let name = beside.file_name().to_string_lossy().to_string();
            if name.starts_with("r.jsonl") || name.starts_with(".board") {
                let _ = std::fs::remove_file(beside.path());
            }
        }
        std::fs::write(&file, format!("{}\n", lines[..cut].join("\n"))).unwrap();
        let out = d.run();
        assert!(out.status.success(), "cut after line {cut}: {}", told(&out));
        assert_eq!(d.of("now.read").len(), 3, "cut after line {cut}");
        assert_eq!(d.of("uuid.made").len(), 1, "cut after line {cut}");
        // What had been read before is what is read after.
        for l in lines[..cut].iter().filter(|l| l.contains("\"now.read\"")) {
            let was: Value = serde_json::from_str(l).unwrap();
            assert!(
                d.of("now.read")
                    .iter()
                    .any(|e| e["k"] == was["k"] && e["data"] == was["data"]),
                "cut after line {cut}"
            );
        }
        d.sound();
    }
}

/// The first branch to fail has failed the block: the model at work in
/// another is let go of at once, and what it would have written is for
/// nobody.
#[test]
fn a_branch_that_fails_stops_the_others() {
    let (quick, slow) = (
        model("trip", Duration::from_millis(200)),
        model("long", SLOW),
    );
    let d = Desk::new(
        "tripwire",
        &format!(
            r#"
agent quick {{ provider: openai url: "{quick}" model: "q" tool_calls: json }}
agent slow {{ provider: openai url: "{slow}" model: "s" tool_calls: json }}
workflow main() -> Text {{
  parallel {{
    task answer -> long: Text {{ by: slow goal: "Answer." ensure long.words <= 9 }}
  }} and {{
    task guard -> line: Text {{ by: quick goal: "Is it allowed?" ensure line.words <= 9 }}
    if line == "trip" {{ fail "not allowed" }}
  }}
  return long
}}
"#
        ),
    );
    let began = Instant::now();
    let out = d.run();
    assert!(!out.status.success(), "{}", told(&out));
    // The run failed, for the reason of the branch that failed: it was not
    // cancelled.
    assert!(told(&out).contains("not allowed"), "{}", told(&out));
    assert_eq!(d.of("run.failed").len(), 1);
    assert!(began.elapsed() < SLOW / 2, "it took {:?}", began.elapsed());
    assert_eq!(d.of("turn.dropped")[0]["data"]["agent"], "slow");
}

/// One that nobody streams, and that is no part of a race: told to stop, the
/// run ends without its answer.
#[test]
fn a_run_told_to_stop_does_not_wait_for_its_model() {
    let slow = model("long", SLOW);
    let d = Desk::new(
        "stopped",
        &format!(
            r#"
agent slow {{ provider: openai url: "{slow}" model: "s" tool_calls: json }}
workflow main() -> Text {{
  task answer -> long: Text {{ by: slow goal: "Answer." ensure long.words <= 9 }}
  return long
}}
"#
        ),
    );
    let began = Instant::now();
    let word = std::thread::scope(|s| {
        s.spawn(|| {
            std::thread::sleep(Duration::from_millis(500));
            let mut c = d.leash(&["cancel", ".", "r.jsonl", "--as", "owner"]);
            c.output().unwrap();
        });
        d.run()
    });
    assert!(began.elapsed() < SLOW / 2, "it took {:?}", began.elapsed());
    assert_eq!(d.of("run.cancelled").len(), 1, "{}", told(&word));
    assert_eq!(d.of("turn.dropped")[0]["data"]["agent"], "slow");
}

/// A signal no way of the race takes is looked at once, and the answer that
/// was on its way arrives: the test ended never, playing the race for the
/// same signal again and again, a new attempt each time.
#[test]
fn a_signal_nobody_takes_holds_nothing_up() {
    let p = accepted(
        r#"
use roles { owner }
agent teller { provider: openai  model: "m"  url: "http://127.0.0.1:1/v1"  on fail { notify owner "x"  abort } }
signal esc: Text
main() -> Text {
  agent: teller
  race {
    task tell -> story: Text { goal: "A story"  ensure story.words <= 900 }
  } or {
    wait for signal esc where e == "right" timeout 1h -> e
  }
  return work(tell).so_far
}
test "an Esc of another turn stops nothing" {
  run main() as owner
  task tell takes 30s so_far "Once" returns "Once upon a time."
  signal esc("wrong")
  signal esc("wrong again")
  later 30s
  expect result == "Once upon a time."
}
test "one of this turn does" {
  run main() as owner
  task tell takes 30s so_far "Once" returns "Once upon a time."
  signal esc("wrong")
  signal esc("right")
  expect result == "Once"
}
"#,
    );
    for r in p.test() {
        assert!(
            r.failures.is_empty(),
            "{}: {}",
            r.name,
            r.failures.join("\n")
        );
        let again = |e: &&Value| e["kind"] == "task.attempt_interrupted";
        assert_eq!(r.journal.iter().filter(again).count(), 0, "{}", r.name);
    }
}

/// A way that waits for a signal leaves its end to the others.
#[test]
fn a_wait_for_a_signal_ends_with_the_race() {
    let src = r#"use roles { owner }
type Stop { why: Text }
signal stop: Stop
signal go: Text
workflow w(id: Text) -> Text {
  x = race {
    wait for signal stop where gone.why != id -> gone
    yield "stopped: {gone.why}"
  } or {
    wait 2h
    yield "in time"
  }
  return x
}
test "stopped" {
  run w(id: "a") as owner
  signal stop(Stop { why: "a" })
  signal stop(Stop { why: "tired" })
  expect result == "stopped: tired"
}
test "not stopped" {
  run w(id: "a") as owner
  later 2h
  expect result == "in time"
}
"#;
    let p = leash::Program::parse(src).unwrap();
    for r in p.test() {
        assert_eq!(r.failures, Vec::<String>::new(), "{}", r.name);
    }
    // What nobody else ends must end by itself.
    let both = src.replace(
        "wait 2h\n    yield \"in time\"",
        "wait for signal go -> on\n    yield on",
    );
    let said = leash::Program::parse(&both).err().unwrap().join(" ");
    assert!(
        said.contains("line 7: every way of this `race` waits for what may never come"),
        "{said}"
    );
    let alone = src.replace("x = race {", "wait for signal go -> on\n  x = race {");
    let said = leash::Program::parse(&alone).err().unwrap().join(" ");
    assert!(said.contains("a wait for a signal has an end"), "{said}");
}
