//! Practices that production agent workflows ask of a language, taken from
//! what other frameworks do well (compare/PRACTICES.md): a loop whose items
//! fail alone, and a run read as a trace. Each is a `test` block played on the
//! real runtime, or a journal read back.

use leash::Program;

const HEAD: &str = r#"
agent a { provider: http url: "http://agent.invalid" }
use roles { owner, member }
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

fn plays(src: &str) {
    let p = accepted(src);
    let reports = p.test();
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

// ------------------------------------------------- items that fail alone

/// A mailbox: each thread handled on its own; one that cannot be is set
/// aside, and the others are not stopped.
fn mailbox(how: &str) -> String {
    format!(
        r#"{HEAD}
workflow main() -> Text {{
  agent: a
  access {{ run: [owner] decide: [owner] }}
  let threads = ["t1", "t2", "t3", "t4"]
  let handled = for t in threads {how} isolated as skipped {{
    task reply -> text: Text {{
      goal: "Answer {{t}}"
      tools: []
      ensure text != "boom"
      on fail {{ retry 1 notify owner "thread lost" abort }}
    }}
    yield "{{t}}: {{text}}"
  }}
  ensure handled.len + skipped.len == 4
  return handled.join("; ") + " | " + skipped.map((i, why) => "{{threads.at(i)}}").join(",")
}}
"#
    )
}

#[test]
fn an_item_that_fails_is_set_aside_and_the_others_go_on() {
    for how in ["", "parallel 2"] {
        plays(
            &(mailbox(how)
                + r#"
test "the second thread cannot be answered" {
  run main() as owner
  task reply when t == "t2" returns "boom"
  task reply returns "ok"
  expect done
  expect result == "t1: ok; t3: ok; t4: ok | t2"
  expect event item.failed in main
  expect event notify.sent in reply
}
test "none fails" {
  run main() as owner
  task reply returns "fine"
  expect done
  expect result == "t1: fine; t2: fine; t3: fine; t4: fine | "
}
test "all fail: the loop gives nothing and the run still says so" {
  run main() as owner
  task reply returns "boom"
  expect done
  expect result == " | t1,t2,t3,t4"
}
"#),
        );
    }
}

#[test]
fn without_isolated_one_failure_still_ends_the_run() {
    plays(&format!(
        r#"{HEAD}
workflow main() -> Text {{
  agent: a
  access {{ run: [owner] decide: [owner] }}
  let handled = for t in ["t1", "t2"] {{
    task reply -> text: Text {{
      goal: "Answer {{t}}"
      tools: []
      ensure text != "boom"
      on fail {{ notify owner "lost" abort }}
    }}
    yield text
  }}
  return handled.join(",")
}}
test "the loop fails" {{
  run main() as owner
  task reply when t == "t1" returns "boom"
  expect failed
}}
"#
    ));
}

#[test]
fn a_rejected_approval_fails_its_item_only() {
    plays(&format!(
        r#"{HEAD}
workflow main() -> Int {{
  agent: a
  access {{ run: [owner] decide: [owner] }}
  let sent = for t in ["t1", "t2", "t3"] isolated as turned_down {{
    task refund -> note: Text {{
      goal: "Prepare the refund for {{t}}"
      tools: []
      autonomy: ask
      ensure note.len > 0
    }}
    yield note
  }}
  return sent.len * 10 + turned_down.len
}}
test "the owner refuses the second" {{
  run main() as owner
  task refund returns "ready"
  answer refund with approve
  answer refund with reject
  answer refund with approve
  expect done
  expect result == 21
}}
"#
    ));
}

#[test]
fn isolation_is_said_with_its_name_and_not_for_a_limit() {
    refused(
        &format!(
            r#"{HEAD}
workflow main() -> Text {{
  agent: a
  access {{ run: [owner] }}
  let r = for t in ["x"] isolated {{
    yield t
  }}
  return "x"
}}
"#
        ),
        "says where the failed items go",
    );
    // The skipped list is a list of (position, reason): used as another type it is refused.
    refused(
        &format!(
            r#"{HEAD}
workflow main() -> Text {{
  agent: a
  access {{ run: [owner] }}
  let r = for t in ["x"] isolated as s {{
    yield t
  }}
  let n: Text = s
  return "x"
}}
"#
        ),
        "",
    );
}

#[test]
fn a_run_limit_is_not_an_items_failure() {
    // The policy's turn limit is the run's: an isolated loop does not
    // swallow it item after item; the run fails.
    plays(&format!(
        r#"{HEAD}
policy {{ limit turns 2 }}
workflow main() -> Int {{
  agent: a
  access {{ run: [owner] decide: [owner] }}
  let done = for t in ["t1", "t2", "t3", "t4"] isolated as skipped {{
    task reply -> text: Text {{
      goal: "Answer {{t}}"
      tools: []
      ensure text.len > 0
      on fail {{ notify owner "lost" abort }}
    }}
    yield text
  }}
  return done.len
}}
test "the third turn is over the limit" {{
  run main() as owner
  task reply returns "ok"
  expect failed
}}
"#
    ));
}

// ------------------------------------------- the journal of an isolated loop

use leash::host::{open_spec, Call, Host, ToolCall, ToolSpec, Turn, TurnRequest};
use leash::{Engine, Outcome};
use serde_json::{json, Value};

/// Hands in "boom" for the thread named `bad`, "ok" for the others.
struct Picky {
    bad: &'static str,
    turns: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

impl Host for Picky {
    fn turn(&mut self, req: &TurnRequest) -> Result<Turn, String> {
        self.turns.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let value = if req.goal.contains(self.bad) {
            "boom"
        } else {
            "ok"
        };
        let out = req
            .tools
            .iter()
            .find(|t| t.name == "submit")
            .unwrap()
            .schema["required"][0]
            .as_str()
            .unwrap()
            .to_string();
        Ok(Turn {
            calls: vec![ToolCall {
                id: "s".into(),
                name: "submit".into(),
                args: json!({out: value}),
            }],
            ..Default::default()
        })
    }
    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        open_spec(full)
    }
    fn tool(&mut self, _: &str, _: &Value) -> Result<Value, String> {
        Ok(json!("page"))
    }
    fn judge(&mut self, _: &leash::ast::AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        Some(true)
    }
    fn handler(&mut self, _: &Call) -> Result<(), String> {
        Ok(())
    }
}

fn scratch(name: &str) -> String {
    let dir = std::env::temp_dir().join(format!("leash-practices-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name).to_string_lossy().to_string();
    let _ = std::fs::remove_file(&p);
    p
}

fn play(p: &Program, journal: &str, bad: &'static str) -> (Outcome, usize) {
    let turns = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let host = Picky {
        bad,
        turns: turns.clone(),
    };
    let r = Engine::new(p, host)
        .journal(journal)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap();
    (r.outcome, turns.load(std::sync::atomic::Ordering::SeqCst))
}

#[test]
fn a_run_with_an_item_set_aside_is_whole_and_resumes_without_paying_twice() {
    let p = accepted(&mailbox("parallel 2"));
    let j = scratch("aside.jsonl");
    let (out, turns) = play(&p, &j, "t2");
    match out {
        Outcome::Done(v) => assert_eq!(v, "t1: ok; t3: ok; t4: ok | t2"),
        other => panic!("{other:?}"),
    }
    // Three items once, the failed one twice (`retry 1`).
    assert_eq!(turns, 5);
    let text = std::fs::read_to_string(&j).unwrap();
    assert_eq!(text.matches("\"kind\":\"item.failed\"").count(), 1);
    assert_eq!(text.matches("a thread was set aside").count(), 0);
    let a = p.audit(&j).unwrap();
    assert!(
        a.problems.is_empty() && a.remaining.is_empty(),
        "{:?} {:?}",
        a.problems,
        a.remaining
    );

    // Played again: nothing is asked of the model, nothing is written twice.
    let before = text.lines().count();
    let (again, turns) = play(&p, &j, "t2");
    assert!(matches!(again, Outcome::Done(_)));
    assert_eq!(turns, 0);
    assert_eq!(std::fs::read_to_string(&j).unwrap().lines().count(), before);
}

#[test]
fn a_run_killed_after_a_failed_item_goes_on_and_pays_only_for_what_is_left() {
    let p = accepted(&mailbox(""));
    let j = scratch("killed.jsonl");
    play(&p, &j, "t2");
    // Cut the journal where the third thread began: t1 done, t2 failed.
    let text = std::fs::read_to_string(&j).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    let cut = lines
        .iter()
        .position(|l| l.contains("\"kind\":\"task.started\"") && l.contains("reply[2]"))
        .expect("the third item began");
    std::fs::write(&j, lines[..cut].join("\n") + "\n").unwrap();
    let (out, turns) = play(&p, &j, "t2");
    match out {
        Outcome::Done(v) => assert_eq!(v, "t1: ok; t3: ok; t4: ok | t2"),
        other => panic!("{other:?}"),
    }
    assert_eq!(turns, 2, "the third and the fourth thread, one turn each");
    let a = p.audit(&j).unwrap();
    assert!(
        a.problems.is_empty() && a.remaining.is_empty(),
        "{:?} {:?}",
        a.problems,
        a.remaining
    );
}

// -------------------------------------------------------- a run as a trace

fn spans_of(trace: &Value) -> Vec<Value> {
    trace["resourceSpans"][0]["scopeSpans"][0]["spans"]
        .as_array()
        .unwrap()
        .clone()
}

fn attr<'a>(span: &'a Value, key: &str) -> Option<&'a Value> {
    span["attributes"]
        .as_array()?
        .iter()
        .find(|a| a["key"] == key)
        .map(|a| &a["value"])
}

#[test]
fn a_journal_is_one_trace_of_nested_spans() {
    let p = accepted(&mailbox(""));
    let j = scratch("trace.jsonl");
    play(&p, &j, "t2");
    let events = leash::trace::read(&j).unwrap();
    let trace = leash::trace::otlp(&events, "support-desk").unwrap();
    let spans = spans_of(&trace);

    // One trace; every parent is a span of it; one root.
    let ids: Vec<&str> = spans
        .iter()
        .map(|s| s["spanId"].as_str().unwrap())
        .collect();
    let mut unique = ids.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), ids.len(), "span ids are unique");
    let trace_id = spans[0]["traceId"].as_str().unwrap();
    assert_eq!(trace_id.len(), 32);
    assert!(spans.iter().all(|s| s["traceId"] == trace_id));
    let roots: Vec<&Value> = spans
        .iter()
        .filter(|s| s["parentSpanId"].is_null())
        .collect();
    assert_eq!(roots.len(), 1);
    assert_eq!(roots[0]["name"], "run main");
    for s in &spans {
        if let Some(p) = s["parentSpanId"].as_str() {
            assert!(ids.contains(&p), "{} has no parent span", s["name"]);
        }
        let (a, b) = (
            s["startTimeUnixNano"]
                .as_str()
                .unwrap()
                .parse::<u128>()
                .unwrap(),
            s["endTimeUnixNano"]
                .as_str()
                .unwrap()
                .parse::<u128>()
                .unwrap(),
        );
        assert!(a <= b, "{} ends before it begins", s["name"]);
    }

    // What the run was: four tasks, five attempts (the failed one tried twice), five model turns.
    let named = |n: &str| spans.iter().filter(|s| s["name"] == n).count();
    assert_eq!(named("invoke_agent reply"), 4);
    assert_eq!(named("chat"), 5);
    assert_eq!(
        spans
            .iter()
            .filter(|s| s["name"].as_str().unwrap().starts_with("attempt "))
            .count(),
        5
    );
    assert_eq!(roots[0]["status"]["code"], 1);
    assert_eq!(
        attr(roots[0], "leash.run.status").unwrap()["stringValue"],
        "done"
    );

    // The task that failed says so, and why where the words are asked for;
    // the others are fine.
    let reasons = |spans: &[Value]| -> Vec<String> {
        let failed = |s: &&Value| s["name"] == "invoke_agent reply" && s["status"]["code"] == 2;
        let why = |s: &Value| s["status"]["message"].as_str().unwrap().to_string();
        spans.iter().filter(failed).map(why).collect()
    };
    assert_eq!(reasons(&spans), ["output"]);
    let told = leash::trace::otlp_with(&events, "support-desk", true).unwrap();
    let told = reasons(&spans_of(&told));
    assert!(told.len() == 1 && told[0].contains("boom"), "{told:?}");

    // The loop's own span carries the item that was set aside, and who was told.
    let wf = spans.iter().find(|s| s["name"] == "workflow main").unwrap();
    let events_of = |s: &Value| -> Vec<String> {
        s["events"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["name"].as_str().unwrap().to_string())
            .collect()
    };
    assert!(
        events_of(wf).contains(&"leash.item.failed".to_string()),
        "{:?}",
        events_of(wf)
    );
    let all: Vec<String> = spans.iter().flat_map(events_of).collect();
    assert!(all.contains(&"leash.notify".to_string()));

    // The resource names the service and the version of the program that ran.
    let res = &trace["resourceSpans"][0]["resource"];
    assert_eq!(
        attr(res, "service.name").unwrap()["stringValue"],
        "support-desk"
    );
    assert_eq!(
        attr(res, "service.version").unwrap()["stringValue"]
            .as_str()
            .unwrap()
            .len(),
        12
    );

    // The same journal is the same trace: ids come from the run, not from the clock.
    assert_eq!(trace, leash::trace::otlp(&events, "support-desk").unwrap());
}

#[test]
fn a_run_waiting_on_a_person_is_a_trace_with_an_open_question() {
    let p = accepted(&format!(
        r#"{HEAD}
workflow main() -> Text {{
  agent: a
  access {{ run: [owner] decide: [owner] }}
  task draft -> note: Text {{ goal: "g" tools: [] ensure note.len > 0 }}
  ask owner -> ok: Approval {{ label: "Send it?" }}
  return note
}}
"#
    ));
    let j = scratch("waiting.jsonl");
    let (out, _) = play(&p, &j, "none");
    assert!(matches!(out, Outcome::Waiting));
    let trace = leash::trace::otlp(&leash::trace::read(&j).unwrap(), "leash").unwrap();
    let spans = spans_of(&trace);
    let ask = spans
        .iter()
        .find(|s| s["name"] == "ask owner")
        .expect("the question is a span");
    assert_eq!(attr(ask, "leash.open").unwrap()["boolValue"], true);
    assert_eq!(
        attr(ask, "leash.ask.message").unwrap()["stringValue"],
        "Send it?"
    );
    let root = spans.iter().find(|s| s["parentSpanId"].is_null()).unwrap();
    assert_eq!(
        attr(root, "leash.run.status").unwrap()["stringValue"],
        "waiting"
    );
}

#[test]
fn a_trace_is_sent_to_a_collector_as_otlp_http() {
    use std::io::{Read, Write};
    let p = accepted(&mailbox(""));
    let j = scratch("sent.jsonl");
    play(&p, &j, "t2");
    let trace = leash::trace::otlp(&leash::trace::read(&j).unwrap(), "leash").unwrap();

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let collector = std::thread::spawn(move || {
        let (mut conn, _) = listener.accept().unwrap();
        let mut got = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            let n = conn.read(&mut buf).unwrap();
            got.extend_from_slice(&buf[..n]);
            let text = String::from_utf8_lossy(&got).to_string();
            if let Some((head, body)) = text.split_once("\r\n\r\n") {
                let want: usize = head
                    .lines()
                    .find_map(|l| {
                        l.to_lowercase()
                            .strip_prefix("content-length:")
                            .map(|v| v.trim().parse().unwrap())
                    })
                    .unwrap_or(0);
                if body.len() >= want {
                    break;
                }
            }
        }
        conn.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\n{}")
            .unwrap();
        String::from_utf8_lossy(&got).to_string()
    });
    leash::trace::send(&trace, &format!("http://127.0.0.1:{port}"), 0).unwrap();
    let request = collector.join().unwrap();
    assert!(request.starts_with("POST /v1/traces HTTP/1.1"), "{request}");
    assert!(request
        .to_lowercase()
        .contains("content-type: application/json"));
    let body: Value = serde_json::from_str(request.split_once("\r\n\r\n").unwrap().1).unwrap();
    assert_eq!(body, trace);
}

// ------------------------------------------------ a timer of days, parked

const FOLLOW_UP: &str = r#"
workflow main() -> Text {
  agent: a
  access { run: [owner] decide: [owner] }
  on finalize { notify owner "ended" }
  task first -> note: Text { goal: "Write to the customer" tools: [] ensure note.len > 0 }
  wait 3d
  task second -> reminder: Text { goal: "Follow up on {note}" tools: [] ensure reminder.len > 0 }
  return note + " / " + reminder
}
"#;

#[test]
fn a_wait_of_days_parks_the_run_until_its_moment() {
    plays(&format!(
        r#"{HEAD}{FOLLOW_UP}
test "the run is parked" {{
  run main() as owner
  task first returns "hello"
  expect waiting
  expect event wait.started
}}
test "two days later it still waits" {{
  run main() as owner
  task first returns "hello"
  later 2d
  expect waiting
}}
test "three days later it goes on, and the first task is not asked again" {{
  run main() as owner
  task first returns "hello"
  task second returns "still there?"
  later 3d
  expect done
  expect result == "hello / still there?"
  expect event wait.done
}}
"#
    ));
}

#[test]
fn a_parked_run_says_when_it_wakes_and_goes_on_from_its_journal() {
    let p = accepted(&format!("{HEAD}{FOLLOW_UP}"));
    let j = scratch("parked.jsonl");
    let (out, turns) = play(&p, &j, "none");
    assert!(matches!(out, Outcome::Waiting), "{out:?}");
    assert_eq!(turns, 1);

    // Parked is not ended: `on finalize` has not told anyone.
    assert!(!std::fs::read_to_string(&j).unwrap().contains("notify.sent"));
    let s = leash::status(&j).unwrap();
    assert_eq!(s["state"], "waiting");
    assert!(
        s["pending"].as_array().unwrap().is_empty(),
        "no person is asked"
    );
    let wakes = s["wakes_at"].as_u64().expect("the moment it goes on");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    assert!(
        wakes > now + 2 * 86_400_000 && wakes < now + 4 * 86_400_000,
        "{wakes} {now}"
    );

    // Played again before its moment: parked again, nothing asked, nothing written twice.
    let before = std::fs::read_to_string(&j).unwrap().lines().count();
    let (again, turns) = play(&p, &j, "none");
    assert!(matches!(again, Outcome::Waiting));
    assert_eq!(turns, 0);
    assert_eq!(std::fs::read_to_string(&j).unwrap().lines().count(), before);

    // Three days pass: the moment on record is in the past.
    let text = std::fs::read_to_string(&j).unwrap();
    let aged = text.replace(&format!("\"until\":{wakes}"), "\"until\":1000");
    assert_ne!(aged, text);
    std::fs::write(&j, aged).unwrap();
    let (done, turns) = play(&p, &j, "none");
    assert!(
        matches!(done, Outcome::Done(ref v) if v == "ok / ok"),
        "{done:?}"
    );
    assert_eq!(turns, 1, "only the task after the wait is asked");
    assert_eq!(leash::status(&j).unwrap()["state"], "done");
    assert!(
        std::fs::read_to_string(&j).unwrap().contains("notify.sent"),
        "`on finalize` plays at the end"
    );
    let a = p.audit(&j).unwrap();
    assert!(a.problems.is_empty() && a.remaining.is_empty());
}

#[test]
fn a_wait_is_held_to_ten_years() {
    refused(
        &format!(
            "{HEAD}\nworkflow main() -> Text {{\n  agent: a\n  access {{ run: [owner] }}\n  wait 3651d\n  return \"x\"\n}}\n"
        ),
        "up to 10 years",
    );
}

#[test]
fn the_analyzer_says_when_nothing_reads_the_items_set_aside() {
    let dir = std::env::temp_dir().join(format!("leash-practices-an-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let make = |read: &str| {
        std::fs::write(
            dir.join("main.leash"),
            format!(
                r#"{HEAD}
workflow main() -> Int {{
  agent: a
  access {{ run: [owner] decide: [owner] }}
  let handled = for t in ["a"] isolated as lost {{
    task reply -> text: Text {{ goal: "Answer {{t}}" tools: [] ensure text.len > 0 on fail {{ retry 1 notify owner "x" abort }} }}
    yield text
  }}
  return handled.len + {read}
}}
"#
            ),
        )
        .unwrap();
        leash::analyze::analyze(dir.to_str().unwrap()).text()
    };
    assert!(make("0").contains("lists the items this loop set aside"));
    assert!(!make("lost.len").contains("lists the items this loop set aside"));
}

#[test]
fn the_desk_example_passes_its_own_tests() {
    let program = Program::load("examples/desk").unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let reports = program.test();
    assert!(reports.len() >= 3, "the example lost tests");
    for r in reports {
        assert!(
            r.failures.is_empty(),
            "test \"{}\":\n{}",
            r.name,
            r.failures.join("\n")
        );
    }
}
