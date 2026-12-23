//! `quiet: 20s`: a model or a tool that has stopped saying anything is told
//! from one that works for a long time.

use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::time::{Duration, Instant};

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

/// `/silent` begins its answer and says no more, `/slow` gives one that takes
/// three seconds and never rests for one. A model behind it streams: on its
/// first turn it stops in the middle, and on the next it answers.
fn service() -> u16 {
    let at = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = at.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for (n, s) in at.incoming().flatten().enumerate() {
            std::thread::spawn(move || {
                let (path, body) = request(&s);
                let mut out = &s;
                let mut say = |t: &str| {
                    let _ = out.write_all(t.as_bytes()).and_then(|_| out.flush());
                };
                let rest = || std::thread::sleep(Duration::from_secs(30));
                let model = path.contains("completions");
                let kind = match model {
                    true => "text/event-stream",
                    false => "application/json",
                };
                say(&format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: {kind}\r\nconnection: close\r\n\r\n"
                ));
                if model {
                    assert_eq!(body["stream"], true, "asked for in pieces");
                    let piece = |t: &str| {
                        format!(
                            "data: {}\n\n",
                            json!({"choices": [{"delta": {"content": t}}]})
                        )
                    };
                    say(&piece("{\"said\": "));
                    if n == 0 {
                        rest();
                    }
                    for _ in 0..5 {
                        std::thread::sleep(Duration::from_millis(400));
                        say(": alive\n\n");
                    }
                    say(&piece("\"here it is\"}"));
                    say("data: [DONE]\n\n");
                } else if path.starts_with("/silent") {
                    say("\"");
                    rest();
                } else {
                    say("\"");
                    for _ in 0..6 {
                        std::thread::sleep(Duration::from_millis(500));
                        say("x");
                    }
                    say("\"");
                }
            });
        }
    });
    port
}

fn play(src: &str) -> (Outcome, Duration, String) {
    let p = Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")));
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("leash-quiet-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let journal = dir.join(format!("{n}.jsonl")).to_string_lossy().to_string();
    let _ = std::fs::remove_file(&journal);
    let began = Instant::now();
    let out = Engine::live(&p)
        .without_sleeping()
        .journal(&journal)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap()
        .outcome;
    let took = began.elapsed();
    (out, took, std::fs::read_to_string(&journal).unwrap())
}

fn refused(src: &str, why: &str) {
    let said = match Program::parse(src) {
        Ok(_) => panic!("accepted:\n{src}"),
        Err(e) => e.join("\n"),
    };
    assert!(said.contains(why), "{said}\nnot: {why}");
}

#[test]
fn a_service_that_says_nothing_is_given_up_and_a_slow_one_is_not() {
    let port = service();
    let asked = |path: &str, then: &str| {
        play(&format!(
            "use roles {{ owner }}\napi rows {{ url: \"http://127.0.0.1:{port}\"  timeout: 60s  quiet: 1s  tool look() -> Text reads get \"/{path}\" \"Looks.\" }}\nmain() -> Text {{ call look() -> r: Text {then} return r }}\n"
        ))
    };
    let (out, took, _) = asked("silent", "");
    assert!(
        matches!(&out, Outcome::Failed(why) if why.contains("nothing came for 1s")),
        "{out:?}"
    );
    assert!(took < Duration::from_secs(5), "{took:?}");
    // It is a passing failure, and the program's own to try again.
    let (out, _, journal) = asked("silent", "{ on fail transient { retry 2 } }");
    assert!(matches!(&out, Outcome::Failed(_)), "{out:?}");
    assert_eq!(journal.matches("\"kind\":\"tool.called\"").count(), 3);
    let (out, took, _) = asked("slow", "");
    assert!(matches!(&out, Outcome::Done(v) if v == "xxxxxx"), "{out:?}");
    assert!(took >= Duration::from_secs(3), "{took:?}");
}

#[test]
fn a_model_that_stops_in_the_middle_is_asked_again() {
    let port = service();
    let (out, took, journal) = play(&format!(
        "use roles {{ owner }}\nagent a {{ provider: openai  url: \"http://127.0.0.1:{port}/v1\"  model: \"m\"  key: NONE  tool_calls: json  quiet: 1s }}\nmain() -> Text {{\n  agent: a\n  task speak -> said: Text {{\n    goal: \"Say it.\"\n    ensure said.words >= 1\n    on fail transient {{ retry 1 }}\n  }}\n  return said\n}}\n"
    ));
    assert!(
        matches!(&out, Outcome::Done(v) if v == "here it is"),
        "{out:?}\n{journal}"
    );
    assert!(took < Duration::from_secs(10), "{took:?}");
    assert!(journal.contains("nothing came for 1s"), "{journal}");
}

#[cfg(unix)]
#[test]
fn a_program_and_a_tool_server_too() {
    let dir = std::env::temp_dir().join(format!("leash-quiet-here-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("server.py"),
        r#"
import json, sys, time
for line in sys.stdin:
    m = json.loads(line)
    if "id" not in m:
        continue
    def say(v):
        print(json.dumps({"jsonrpc": "2.0", **v}), flush=True)
    if m["method"] == "initialize":
        say({"id": m["id"], "result": {"protocolVersion": "2025-06-18", "capabilities": {}, "serverInfo": {"name": "t", "version": "0"}}})
    elif m["method"] == "tools/call":
        token = m["params"]["_meta"]["progressToken"]
        if m["params"]["name"] == "hangs":
            time.sleep(30)
        for n in range(6):
            time.sleep(0.4)
            say({"method": "notifications/progress", "params": {"progressToken": token, "progress": n}})
        say({"id": m["id"], "result": {"content": [{"type": "text", "text": "done"}]}})
    else:
        say({"id": m["id"], "error": {"code": -32601, "message": "no"}})
"#,
    )
    .unwrap();
    let run = |step: &str| {
        let src = format!(
            "use roles {{ owner }}\ntools here {{ command: \"python3\"  args: [\"-I\", \"server.py\"]  use: [works, hangs]  timeout: 60s  quiet: 1s }}\ntools cli {{ allow: [sh]  timeout: 60s  quiet: 1s }}\nmain() -> Text {{ {step} -> r: Text  return r }}\n"
        );
        std::fs::write(dir.join("main.leash"), src).unwrap();
        let p = Program::load(dir.to_str().unwrap()).unwrap_or_else(|e| panic!("{}", e.join("\n")));
        let began = Instant::now();
        let out = Engine::live(&p)
            .without_sleeping()
            .run(None, &json!({}), &json!({}), "owner")
            .unwrap()
            .outcome;
        (out, began.elapsed())
    };
    for step in [
        "call hangs()",
        "call sh(args: [\"-c\", \"echo a; sleep 30\"])",
    ] {
        let (out, took) = run(step);
        assert!(
            matches!(&out, Outcome::Failed(why) if why.contains("nothing came for 1s")),
            "{step}: {out:?}"
        );
        assert!(took < Duration::from_secs(8), "{step}: {took:?}");
    }
    for (step, answer) in [
        ("call works()", "done"),
        (
            "call sh(args: [\"-c\", \"for i in 1 2 3 4 5; do sleep 0.4; echo $i; done\"])",
            "1\n2\n3\n4\n5\n",
        ),
    ] {
        let (out, took) = run(step);
        assert!(
            matches!(&out, Outcome::Done(v) if v == answer),
            "{step}: {out:?}"
        );
        assert!(took >= Duration::from_secs(2), "{step}: {took:?}");
    }
}

#[test]
fn it_is_said_where_it_means_something() {
    let agent = |more: &str| {
        format!("use roles {{ owner }}\nagent a {{ {more} }}\nmain() -> Text {{ agent: a  task speak -> said: Text {{ goal: \"Say it.\"  ensure said.words >= 1 }}  return said }}\n")
    };
    refused(
        &agent("provider: remote  url: \"https://x.example/a\"  key: K  quiet: 10s"),
        "a `remote` agent's run is waited for as long as its `timeout` says",
    );
    refused(
        &agent("provider: remote  url: \"https://x.example/a\"  key: K")
            .replace("goal:", "quiet: 10s  goal:"),
        "a `remote` agent's run is waited for as long as its `timeout` says",
    );
    refused(
        &agent("provider: anthropic  model: \"claude-sonnet-5-6\"  quiet: 200"),
        "`quiet` is how long nothing at all may come",
    );
    Program::parse(&agent(
        "provider: anthropic  model: \"claude-sonnet-5-6\"  quiet: 45s",
    ))
    .unwrap();
}

#[test]
fn a_step_that_takes_too_long_is_given_up_within_the_time_it_has() {
    let port = service();
    let api = format!(
        "use roles {{ owner }}\napi rows {{ url: \"http://127.0.0.1:{port}\"  timeout: 60s  tool look() -> Text reads get \"/slow\" \"Looks.\" }}\n"
    );
    // It is never silent, and three seconds is more than it has. Each item
    // says how long its own may take.
    let (out, took, _) = play(&format!(
        "{api}main() -> Text {{\n  let all = for n in [1, 9] parallel 2 {{\n    call look() -> r: Text? {{ within: n * 1s  on fail {{ notify owner \"{{failure}}: {{failure_reason}}\" skip }} }}\n    yield r ?? \"late\"\n  }}\n  return all.join(\",\")\n}}\n"
    ));
    let Outcome::Done(all) = out else {
        panic!("{out:?}")
    };
    assert_eq!(all, "late,xxxxxx");
    assert!(took < Duration::from_secs(8), "{took:?}");
    let (out, took, journal) = play(&format!(
        "{api}main() -> Text {{ call look() -> r: Text {{ within: 1s  on fail transient {{ retry 1 }} }} return r }}\n"
    ));
    let Outcome::Failed(why) = out else {
        panic!("{out:?}")
    };
    assert!(why.contains("it was not done within 1s"), "{why}");
    assert_eq!(journal.matches("\"call.failed\"").count(), 2);
    assert!(took < Duration::from_secs(5), "{took:?}");
}

/// `quiet` of a step: an item of a loop, a task, each call of a workflow. It
/// stands before what the agent and the service say.
#[test]
fn a_step_says_how_long_it_may_be_silent() {
    let port = service();
    let api = format!(
        "use roles {{ owner }}\napi rows {{ url: \"http://127.0.0.1:{port}\"  quiet: 20s  tool look(at: Text) -> Text reads get \"/{{at}}\" \"Looks.\" }}\n"
    );
    // The first says nothing and is let go of; the second speaks for three
    // seconds, and is heard to the end.
    let (out, took, _) = play(&format!(
        "{api}main() -> Text {{\n  let all = for x in [\"silent\", \"slow\"] parallel 2 {{\n    call look(at: x) -> r: Text? {{ quiet: (8 - x.len) * 1s  on fail {{ notify owner \"{{failure}}: {{failure_reason}}\" skip }} }}\n    yield r ?? \"silent\"\n  }}\n  return all.join(\",\")\n}}\n"
    ));
    let Outcome::Done(all) = out else {
        panic!("{out:?}")
    };
    assert_eq!(all, "silent,xxxxxx");
    assert!(took < Duration::from_secs(8), "{took:?}");
    let (out, _, _) = play(&format!(
        "{api}main() -> Text {{ calls {{ quiet: 1s }}  call look(at: \"silent\") -> r: Text  return r }}\n"
    ));
    let Outcome::Failed(why) = out else {
        panic!("{out:?}")
    };
    assert!(why.contains("nothing came for 1s"), "{why}");
    // A model: its first turn stops in the middle, and the second is taken.
    let port = service();
    let (out, took, journal) = play(&format!(
        "use roles {{ owner }}\nagent a {{ provider: openai url: \"http://127.0.0.1:{port}/v1\" model: \"m\" quiet: 25s tool_calls: json }}\nworkflow main() -> Text {{ agent: a\n  task speak -> said: Text {{ goal: \"Say it.\"  quiet: 1s  ensure said.words >= 1  on fail transient {{ retry 1 }} }}\n  return said }}\n"
    ));
    let Outcome::Done(said) = out else {
        panic!("{out:?}")
    };
    assert_eq!(said, "here it is");
    assert!(journal.contains("nothing came for 1s"), "{journal}");
    assert!(took < Duration::from_secs(10), "{took:?}");
}

#[test]
fn a_program_of_this_machine_and_a_model_too() {
    let port = service();
    let (out, took, _) = play(&format!(
        "use roles {{ owner }}\nagent a {{ provider: openai url: \"http://127.0.0.1:{port}/v1\" model: \"m\" quiet: 20s tool_calls: json }}\nworkflow main() -> Text {{ agent: a\n  task speak -> said: Text {{ goal: \"Say it.\"  within: 1s  ensure said.words >= 1  on fail transient {{ retry 1 }} }}\n  return said }}\n"
    ));
    // Its first turn stops in the middle; its next takes two seconds.
    let Outcome::Failed(why) = out else {
        panic!("{out:?}")
    };
    assert!(why.contains("it was not done within 1s"), "{why}");
    assert!(took < Duration::from_secs(6), "{took:?}");
}

#[test]
fn a_test_plays_it_with_no_time_at_all() {
    let src = r#"
use roles { owner }
agent a { provider: anthropic model: "claude-haiku-5-5" }
api rows { url: "http://127.0.0.1:1"  tool look(id: Int) -> Text reads get "/{id}" "Looks." }
workflow main(secs: Int) -> Text {
  agent: a
  call look(id: 1) -> r: Text? { within: secs * 1s  on fail { notify owner "No row: {failure}" skip } }
  task speak -> said: Text {
    goal: "Say {r ?? "nothing"}."
    within: 2m
    ensure said.words >= 1
    on fail transient { retry 1 }
  }
  return said
}
test "the tool has its time, and the model's second try has too" {
  run main(secs: 30) as owner
  tool look takes 20s returns "a row"
  task speak takes 20m returns "late" then takes 1m returns "in time"
  later 20s
  later 2m
  later 1m
  expect result == "in time"
  expect event task.attempt_failed
}
test "the tool has less" {
  run main(secs: 5) as owner
  tool look takes 20s returns "a row"
  task speak returns "it"
  later 5s
  expect result == "it"
  expect event call.failed
  expect notified owner "transient"
}
"#;
    let p = Program::parse(src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    for t in p.test() {
        assert!(t.failures.is_empty(), "{}: {:?}", t.name, t.failures);
    }
}

#[test]
fn a_time_written_wrongly_is_refused() {
    let with = |task: &str, call: &str| {
        format!("agent a {{ provider: anthropic model: \"claude-haiku-5-5\" }}\napi b {{ url: \"http://x\"  tool t() -> Text get \"/\" \"T.\" }}\nworkflow main() -> Text {{ agent: a\n  call t() -> r: Text {call}\n  task s -> said: Text {{ goal: \"Say {{r}}.\" {task} ensure said.words >= 1 }}\n  return said }}\n")
    };
    refused(&with("within: 20", ""), "`within: 20` lacks a unit");
    refused(&with("within: 3d", ""), "`within:` takes 1 second to 1 day");
    refused(
        &with("within: r * 1s", ""),
        "how many times 1s an attempt may take",
    );
    refused(&with("", "{ within: none.of * 1s }"), "none");
    refused(&with("within: 1m within: 2m", ""), "`within:` once");
    refused(&with("quiet: 1m quiet: 2m", ""), "`quiet:` once");
    refused(&with("", "{ quiet: 1m quiet: 2m }"), "`quiet:` once");
    refused(
        &with("quiet: 200ms", ""),
        "`quiet:` takes 1 second to 1 day",
    );
    refused(
        &with("", "{ quiet: r * 1s }"),
        "`r` is read before anything produces it",
    );
}
