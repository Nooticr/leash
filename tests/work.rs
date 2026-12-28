//! `work(task)`: what the agent of a task did, for the steps after it. The
//! calls it made and what they answered, and how far its answer had got when
//! the task was stopped.

use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::time::Duration;

fn request(s: &std::net::TcpStream) -> (String, Value) {
    let mut r = BufReader::new(s);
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
    let mut body = vec![0u8; length];
    r.read_exact(&mut body).unwrap();
    let path = first.split(' ').nth(1).unwrap_or("").to_string();
    (path, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

/// Models that begin an answer and stop in the middle of it: behind `/v1` as
/// OpenAI's streams do, with the result handed in as a call or as JSON alone,
/// and behind `/v1/messages` as Anthropic's do.
fn models(rest: Duration) -> u16 {
    let at = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = at.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in at.incoming().flatten() {
            std::thread::spawn(move || {
                let (path, body) = request(&s);
                let mut out = &s;
                let mut say = |v: &Value| {
                    let _ = out
                        .write_all(format!("data: {v}\n\n").as_bytes())
                        .and_then(|_| out.flush());
                };
                assert_eq!(body["stream"], true, "asked for in pieces");
                let _ = (&s).write_all(b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n");
                let cut = ["{\"reply\": \"Once ", "upon a \\\"ti", "me\\\" \\u00e"];
                if path.contains("messages") {
                    say(
                        &json!({"type": "message_start", "message": {"usage": {"input_tokens": 9}}}),
                    );
                    say(
                        &json!({"type": "content_block_start", "index": 0, "content_block": {"type": "tool_use", "id": "a", "name": "submit", "input": {}}}),
                    );
                    for t in cut {
                        say(
                            &json!({"type": "content_block_delta", "index": 0, "delta": {"type": "input_json_delta", "partial_json": t}}),
                        );
                    }
                } else if body["tools"].is_array() {
                    say(
                        &json!({"choices": [{"delta": {"tool_calls": [{"index": 0, "id": "a", "function": {"name": "submit", "arguments": ""}}]}}]}),
                    );
                    for t in cut {
                        say(
                            &json!({"choices": [{"delta": {"tool_calls": [{"index": 0, "function": {"arguments": t}}]}}]}),
                        );
                    }
                } else {
                    for t in cut {
                        say(&json!({"choices": [{"delta": {"content": t}}]}));
                    }
                }
                std::thread::sleep(rest);
            });
        }
    });
    port
}

fn journal(name: &str) -> String {
    let dir = std::env::temp_dir().join(format!("leash-work-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let at = dir
        .join(format!("{name}.jsonl"))
        .to_string_lossy()
        .to_string();
    let _ = std::fs::remove_file(&at);
    at
}

fn done(out: Outcome) -> Value {
    match out {
        Outcome::Done(v) => v,
        other => panic!("{other:?}"),
    }
}

fn program(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")))
}

fn refused(src: &str, why: &str) {
    let said = match Program::parse(src) {
        Ok(_) => panic!("accepted:\n{src}"),
        Err(e) => e.join("\n"),
    };
    assert!(said.contains(why), "{said}\n--- does not say\n{why}");
}

fn tested(src: &str) {
    let out = program(src).test();
    assert!(!out.is_empty());
    for t in out {
        assert!(t.failures.is_empty(), "{}: {:?}", t.name, t.failures);
    }
}

const CUT: &str = "Once upon a \"time\"";

fn stopped(agent: &str) -> (Value, String) {
    let src = format!(
        r#"
agent teller {{ {agent} }}
main() -> Text {{
  agent: teller
  race {{
    task answer -> reply: Text {{ goal: "Tell a story." ensure !reply.is_blank }}
  }} or {{
    wait 2s
  }}
  return "[{{work(answer).so_far}}] {{work(answer).calls.len}}"
}}
"#
    );
    let at = journal(&format!("{}", agent.len()));
    let p = program(&src);
    let out = Engine::live(&p)
        .journal(&at)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap()
        .outcome;
    let v = done(out);
    // Played again from its record, it reads the same.
    let again = Engine::live(&p)
        .journal(&at)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap()
        .outcome;
    assert_eq!(done(again), v);
    (v, std::fs::read_to_string(&at).unwrap())
}

#[test]
fn what_a_stopped_model_had_written_is_kept() {
    let port = models(Duration::from_secs(30));
    let base = format!("http://127.0.0.1:{port}");
    std::env::set_var("WORK_KEY", "k");
    for agent in [
        format!(r#"provider: openai model: "m" url: "{base}/v1" key: WORK_KEY"#),
        format!(r#"provider: openai model: "m" url: "{base}/v1" key: WORK_KEY tool_calls: json"#),
        format!(r#"provider: anthropic model: "claude-x" url: "{base}" key: WORK_KEY"#),
    ] {
        let (v, journal) = stopped(&agent);
        assert_eq!(v, json!(format!("[{CUT}] 0")), "{agent}");
        assert!(journal.contains("turn.dropped"), "{journal}");
    }
}

#[test]
fn a_model_that_fails_in_the_middle_leaves_what_it_had_written() {
    let port = models(Duration::from_secs(30));
    let p = program(&format!(
        r#"
agent teller {{ provider: openai model: "m" url: "http://127.0.0.1:{port}/v1" key: WORK_KEY quiet: 1s }}
main() -> Text {{
  agent: teller
  task answer -> reply: Text? {{
    goal: "Tell a story."
    ensure (reply ?? "x") != ""
    on fail {{ skip }}
  }}
  return work(answer).so_far
}}
"#
    ));
    std::env::set_var("WORK_KEY", "k");
    let at = journal("quiet");
    let out = Engine::live(&p)
        .without_sleeping()
        .journal(&at)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap()
        .outcome;
    assert_eq!(done(out), json!(CUT));
}

const DESKS: &str = r#"
agent billing { provider: openai model: "m" key: K }
agent refunds { provider: openai model: "m" key: K }
api books {
  url: "https://books.example.com"
  tool find_invoice(customer: Text) -> Text  get "/invoices/{customer}"  UNTRUSTED "An invoice."
  tool pay(to: Text) -> Text  once post "/pay"  "Pays."
}
main(asks: Text) -> Text {
  agent: billing
  task look -> found: Text { goal: "Answer: {asks}" tools: [find_invoice] ensure found.words < 40 }
  let did = work(look)
  task settle -> out: Text {
    by: refunds
    goal: "The other desk said {found}. What it did: {did.log}"
    ensure out.words < 40
  }
  AFTER
  return "{out}|{did.calls.map(c => c.tool)}|{did.calls.map(c => c.answer)}|{did.calls.map(c => c.ok)}|{did.so_far}"
}
"#;

fn desks(untrusted: &str, after: &str) -> String {
    let src = DESKS.replace("UNTRUSTED", untrusted);
    src.replace("AFTER", after)
}

#[test]
fn the_next_agent_is_shown_what_the_one_before_it_called() {
    tested(&format!(
        r#"{}
test "every call and its answer" {{
  run main(asks: "my money")
  tool find_invoice when customer == "ana" returns "invoice 7: 40.00"
  tool find_invoice when customer == "bo" fails "404 no such customer"
  task look calls find_invoice(customer: "bo") calls find_invoice(customer: "ana") returns "it is 40.00"
  task settle returns "refunded"
  expect done
  expect told settle "called books.find_invoice with \{{\"customer\":\"bo\"}}: failed, "
  expect told settle "called books.find_invoice with \{{\"customer\":\"ana\"}}: answered invoice 7: 40.00"
  expect result.starts_with("refunded|[\"books.find_invoice\",\"books.find_invoice\"]|")
  expect result.contains("`find_invoice` failed (HTTP 404).")
  expect result.contains("|[false,true]|it is 40.00")
}}
"#,
        desks("", "")
    ));
}

#[test]
fn a_task_done_twice_says_both_and_ends_on_the_last() {
    tested(&format!(
        r#"{}
test "the answer that was refused is not the one it ends on" {{
  run main(asks: "my money")
  tool find_invoice returns "invoice 7: 40.00"
  task look returns "{}" then calls find_invoice(customer: "ana") returns "it is 40.00"
  task settle returns "refunded"
  expect done
  expect told settle "(attempt 2)"
  expect result.ends_with("|it is 40.00")
}}
"#,
        desks("", ""),
        "word ".repeat(50)
    ));
}

#[test]
fn what_an_agent_did_is_as_untrusted_as_what_it_read() {
    let pays = "call pay(to: did.log) -> paid: Text";
    refused(
        &desks("untrusted", pays),
        "what the agent of task `look` did, which read the answer of `books.find_invoice`, marked untrusted",
    );
    program(&desks("", pays));
}

const STORY: &str = r#"
agent teller { provider: openai model: "m" key: K }
type Stop { turn: Int }
signal esc: Stop
main(asks: Text) -> Text {
  agent: teller
  race {
    task answer -> reply: Text { goal: "Tell: {asks}" ensure !reply.is_blank within: 1h }
  } or {
    wait for signal esc timeout 2h -> pressed
  }
  return work(answer).so_far
}
"#;

#[test]
fn a_test_says_what_had_been_written() {
    tested(&format!(
        r#"{STORY}
test "stopped" {{
  run main(asks: "a tale")
  task answer takes 30s so_far "On{{asks}}" returns "never seen"
  signal esc(Stop {{ turn: 1 }})
  expect done
  expect result == "Ona tale"
}}
test "not stopped" {{
  run main(asks: "a tale")
  task answer takes 30s so_far "Once" returns "Once upon a time"
  later 1m
  expect done
  expect result == "Once upon a time"
}}
test "nothing had come" {{
  run main(asks: "a tale")
  task answer takes 30s returns "never seen"
  signal esc(Stop {{ turn: 1 }})
  expect done
  expect result == ""
}}
"#
    ));
    // Failed on the way.
    let own = r#"
agent teller { provider: openai model: "m" key: K }
main() -> Text {
  agent: teller
  task answer -> reply: Text? { goal: "Tell." ensure (reply ?? "x") != "" within: 1m on fail { skip } }
  return "{reply ?? "none"}: {work(answer).so_far}"
}
"#;
    tested(&format!(
        r#"{own}
test "the model failed" {{
  run main()
  task answer so_far "Once" fails "400 no"
  expect done
  expect result == "none: Once"
}}
test "it took too long" {{
  run main()
  task answer takes 5m so_far "Once upon" returns "never seen"
  later 2m
  expect done
  expect result == "none: Once upon"
}}
"#
    ));
    refused(
        &format!("{own}\ntest \"t\" {{\n  run main()\n  task answer so_far \"Once\" returns \"x\"\n  expect done\n}}"),
        "`so_far` says what the model had written when it was stopped, or failed",
    );
}

#[test]
fn it_is_read_where_the_task_has_ended() {
    let told = |steps: &str, why: &str| {
        refused(
            &format!(
                r#"
agent a {{ provider: openai model: "m" key: K }}
main(x: Text) -> Text {{
  agent: a
  {steps}
  return "done"
}}
"#
            ),
            why,
        )
    };
    let task = r#"task look -> o: Text { goal: "{x}" ensure !o.is_blank }"#;
    let after = "it is read in the steps after that one, and not before, beside or inside it";
    told(&format!("say work(look).log\n  {task}"), after);
    told(
        &format!("parallel {{\n {task}\n if work(look).calls.len > 0 {{ say \"x\" }}\n }}"),
        after,
    );
    told(
        r#"task look -> o: Text { goal: "{work(look).log}" ensure !o.is_blank }"#,
        after,
    );
    told(
        &format!("for n in range(1, 2) {{\n {task}\n }}\n say work(look).log"),
        "it is in a loop, and has been done several times. Read it in the loop",
    );
    told(
        &format!("{task}\n say work(lok).log"),
        "`work(lok)`: this workflow has no task `lok`, nor a call or a question that gives `lok` (did you mean `look`?)",
    );
    told(
        &format!("{task}\n say work(\"look\").log"),
        "`work` takes the name of one task, of what a `call` gives, or of an answer: `work(triage)`",
    );
    told(
        &format!("{task}\n say work(look).answers"),
        "TaskWork has no field `answers` (it has: so_far, calls, called, log, failed, attempts, turns, tokens_in, tokens_out, by, conversation, failure)",
    );
    refused(
        r#"
type TaskWork { n: Int }
agent a { provider: openai model: "m" key: K }
main(x: Text) -> Text {
  agent: a
  task look -> o: Text { goal: "{x}" ensure !o.is_blank }
  return work(look).log
}
"#,
        "`TaskWork` is the type of what `work(...)` gives, and this program has a type of that name",
    );
}

#[test]
fn a_branch_a_loop_and_a_lock_have_it_too() {
    tested(
        r#"
agent a { provider: openai model: "m" key: K }
lock desk(id: Text)
fn first(w: TaskWork) -> Text = w.so_far.upper
main(x: Text, deep: Bool) -> Text {
  agent: a
  if deep {
    task look -> o: Text { goal: "{x}" ensure !o.is_blank }
  }
  parts = for n in range(1, 2) {
    hold desk(x) {
      task each -> e: Text { goal: "{n}" ensure !e.is_blank }
    }
    yield first(work(each))
  }
  parallel {
    task left -> l: Text { goal: "l" ensure !l.is_blank }
    task right -> r: Text { goal: "r" ensure !r.is_blank }
  }
  return "{work(look).so_far}-{parts.join(",")}-{work(left).so_far}{work(right).so_far}"
}
test "a branch taken" {
  run main(x: "x", deep: true)
  task look returns "deep"
  task each when n == 1 returns "a"
  task each when n == 2 returns "b"
  task left returns "one"
  task right returns "two"
  expect done
  expect result == "deep-A,B-onetwo"
}
test "a branch left: nothing was done there" {
  run main(x: "x", deep: false)
  task each returns "a"
  task left returns "one"
  task right returns "two"
  expect done
  expect result == "-A,A-onetwo"
}
"#,
    );
}

#[test]
fn a_program_keeps_a_function_of_its_own_by_that_name() {
    tested(
        r#"
fn work(n: Int) -> Int = n * 2
main(n: Int) -> Text { return "{work(n)} {work(4)}" }
test "its own" {
  run main(n: 3)
  expect done
  expect result == "6 8"
}
"#,
    );
}

#[test]
fn a_recorded_run_that_was_stopped_becomes_a_test() {
    let port = models(Duration::from_secs(30));
    std::env::set_var("WORK_KEY", "k");
    let key = format!("key: WORK_KEY url: \"http://127.0.0.1:{port}/v1\"");
    let src = STORY.replace("key: K", &key);
    let src = format!("use roles {{ owner }}\n{src}");
    let src = src.replace("wait for signal esc timeout 2h -> pressed", "wait 2s");
    let at = journal("recorded");
    let folder = at.replace(".jsonl", "");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(format!("{folder}/main.leash"), &src).unwrap();
    let out = Engine::live(&program(&src))
        .journal(&at)
        .run(None, &json!({"asks": "a tale"}), &json!({}), "owner")
        .unwrap()
        .outcome;
    assert_eq!(done(out), json!(CUT));
    let events = std::fs::read_to_string(&at).unwrap();
    let events: Vec<Value> = events
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let w = leash::recorded::written(&folder, &events, Some("again"), None).unwrap();
    assert!(w.failures.is_empty(), "{}\n{:?}", w.text, w.failures);
    assert!(
        w.text
            .contains(r#"task answer takes 1h so_far "Once upon a \"time\" " fails"#),
        "{}",
        w.text
    );
}

const LOOKS: &str = r#"
agent teller { provider: openai model: "m" url: "URL/v1" key: WORK_KEY }
api web {
  url: "URL"
  tool lookup(what: Text) -> Text  get "/lookup"  "Looks something up."
}
type Stop { turn: Int }
signal esc: Stop
main(asks: Text) -> Text {
  agent: teller
  race {
    task answer -> reply: Text { goal: "Tell: {asks}" tools: [lookup] ensure !reply.is_blank }
  } or {
    WAY
  }
  return work(answer).log
}
"#;

/// A lookup left behind when the task is stopped did not fail, and is not
/// said to have: neither in a test, nor for real.
#[test]
fn a_call_under_way_when_the_task_is_stopped_is_said_to_have_been() {
    let left = r#"called web.lookup with {"what":"rain"}: stopped before it answered"#;
    let src = LOOKS
        .replace("WAY", "wait for signal esc timeout 2h -> pressed")
        .replace("URL", "http://localhost:9");
    tested(&format!(
        r#"{src}
test "stopped while it looks" {{
  run main(asks: "the weather")
  task answer calls lookup(what: "rain") then returns "never seen"
  tool lookup takes 20s returns "wet"
  later 5s
  later 5s
  signal esc(Stop {{ turn: 1 }})
  expect result == {left}
  expect called lookup 1 times
  expect event task.attempt_interrupted 0 times
}}
test "it answers, and the agent goes on" {{
  run main(asks: "the weather")
  task answer calls lookup(what: "rain") then returns "wet"
  tool lookup takes 20s returns "it is wet"
  later 5s
  expect waiting
}}
test "in time" {{
  run main(asks: "the weather")
  task answer calls lookup(what: "rain") then returns "wet"
  tool lookup takes 20s returns "it is wet"
  later 5s
  later 15s
  expect result.contains("answered it is wet")
  expect called lookup 1 times
  expect event task.started in answer
}}
"#,
        left = json!(left)
            .to_string()
            .replace('{', "\\{")
            .replace('}', "\\}")
    ));

    // For real: a model that asks for it, and a service that takes its time.
    let at = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = at.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in at.incoming().flatten() {
            std::thread::spawn(move || {
                let (path, _) = request(&s);
                if path.starts_with("/lookup") {
                    std::thread::sleep(Duration::from_secs(30));
                    return;
                }
                let call = json!({"index": 0, "id": "a",
                    "function": {"name": "lookup", "arguments": "{\"what\": \"rain\"}"}});
                let said = json!({"choices": [{"delta": {"tool_calls": [call]}}]});
                let _ = (&s).write_all(
                    format!("HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\ndata: {said}\n\ndata: [DONE]\n\n").as_bytes(),
                );
            });
        }
    });
    std::env::set_var("WORK_KEY", "k");
    let src = LOOKS
        .replace("WAY", "wait 2s")
        .replace("URL", &format!("http://127.0.0.1:{port}"));
    let p = program(&src);
    let at = journal("looks");
    let began = std::time::Instant::now();
    let out = Engine::live(&p)
        .journal(&at)
        .run(None, &json!({"asks": "the weather"}), &json!({}), "owner")
        .unwrap()
        .outcome;
    assert_eq!(done(out), json!(left));
    assert!(began.elapsed() < Duration::from_secs(20));
}

/// `TaskCall` can be named where nothing reads `work(...)`: in the turns a
/// caller sends. A program's own type of that name stays its own.
#[test]
fn a_program_that_only_names_the_type_has_it() {
    tested(
        r#"
use roles { owner }
type Turn { user: Text, assistant: Text, calls: List<TaskCall> }
main(before: List<Turn>) -> Text { return before.map(t => t.calls.map(c => c.tool).join(",")).join(",") }
test "a turn that came with its calls" {
  run main(before: [Turn { user: "a", assistant: "b", calls: [TaskCall { tool: "shop.find", input: "{}", answer: "x", ok: true, failed: none }] }]) as owner
  expect result == "shop.find"
}
"#,
    );
    tested(
        r#"
use roles { owner }
type TaskCall { number: Text }
main(c: TaskCall) -> Text { return c.number }
test "its own" { run main(c: TaskCall { number: "7" }) as owner  expect result == "7" }
"#,
    );
}
