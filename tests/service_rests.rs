//! `rest: 10m after 2 failures` of an `api`, or of a set of `tools`: once its
//! service failed that often in a row, over all the runs, it is left alone.

use leash::Program;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU16, AtomicUsize, Ordering::SeqCst};
use std::sync::Arc;
use std::time::Duration;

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

/// Every test of the program passes.
fn passes(src: &str) {
    let p = Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")));
    assert!(!p.file.tests.is_empty());
    for t in &p.file.tests {
        let failed = leash::testing::run_test(&p.file, &p.plan, t).failures;
        assert!(failed.is_empty(), "{}: {}", t.name, failed.join("\n"));
    }
}

const SHOP: &str = r#"
use roles { owner }
api shop {
  url: "https://shop.example"
  rest: 10m after 2 failures
  tool price(sku: Text) -> Int reads get "/price/{sku}" "The price."
  tool order(sku: Text) -> Text acts post "/order/{sku}" "Orders it."
}
agent clerk { provider: anthropic  model: "claude-haiku-5-5" }
workflow quote(sku: Text) -> Text {
  access { run: [owner] }
  call price(sku: sku) -> p: Int? { on fail { retry 2  skip } }
  return if p == none { "no price" } else { "{p}" }
}
"#;

/// The tries of one run are failures in a row, and so are those of several.
/// Nothing is asked of any tool of the service then, until the time is over.
#[test]
fn a_service_that_fails_is_left_alone_by_every_run() {
    passes(&format!(
        r#"{SHOP}
workflow buy(sku: Text) -> Text {{
  access {{ run: [owner] }}
  call order(sku: sku) -> r: Text
  return r
}}
test "left alone, then tried again" {{
  tool price fails "503 busy" then fails "503 busy" then returns 5
  tool order returns "ordered"
  run quote(sku: "a") as owner
  expect result == "no price"
  expect event service.rests
  run buy(sku: "a") as owner
  expect failed "`shop` is left alone until"
  expect failed "and was not asked: HTTP 503 busy"
  expect !called order
  later 11m
  run quote(sku: "a") as owner
  expect result == "5"
  run buy(sku: "a") as owner
  expect result == "ordered"
}}
test "the one that tries it fails" {{
  tool price fails "503 busy" then fails "503 busy" then fails "503 busy" then returns 5
  run quote(sku: "a") as owner
  later 11m
  run quote(sku: "a") as owner
  expect result == "no price"
  expect event service.rests
  later 9m
  run quote(sku: "a") as owner
  expect !called price
  later 2m
  run quote(sku: "a") as owner
  expect result == "5"
}}
"#
    ));
}

/// A refusal is an answer: of what was asked, and not of the service.
#[test]
fn what_it_answers_is_no_failure_of_it() {
    let one = |fails: &str, rests: &str| {
        passes(&format!(
            r#"{SHOP}
test "three in a row" {{
  tool price fails "{fails}"
  run quote(sku: "a") as owner
  expect {rests}event service.rests
}}
"#
        ))
    };
    for of_the_thing in [
        "404 no such thing",
        "422 not a sku",
        "403 not yours",
        "402 to be paid",
    ] {
        one(of_the_thing, "!");
    }
    for of_the_service in ["503 busy", "timed out", "429 slow down", "401 bad key"] {
        one(of_the_service, "");
    }
    // Two in a row: an answer between them begins the count anew.
    passes(&format!(
        r#"{SHOP}
test "not in a row" {{
  tool price fails "503 busy" then returns 4 then fails "503 busy" then returns 5
  run quote(sku: "a") as owner
  expect result == "4"
  run quote(sku: "a") as owner
  expect result == "5"
  expect !event service.rests
}}
"#
    ));
}

/// A section for the kind waits as it says, and finds the service back.
#[test]
fn a_section_that_waits_long_enough_outlasts_it() {
    let src = SHOP.replace(
        "on fail { retry 2  skip }",
        "on fail unavailable { retry 3 wait 6m }  on fail { retry 5  skip }",
    );
    passes(&format!(
        r#"{src}
test "waited for" {{
  tool price fails "503 busy" then fails "503 busy" then returns 5
  run quote(sku: "a") as owner
  expect result == "5"
}}
"#
    ));
}

/// An agent is told why its call was not made, and can do without; a check
/// that asks the service is not answered, and does not ask.
#[test]
fn an_agent_and_a_check_do_not_ask_it_either() {
    passes(&format!(
        r#"{SHOP}
workflow look(sku: Text) -> Text {{
  access {{ run: [owner] }}
  task tell -> line: Text {{
    by: clerk
    goal: "Tell of {{sku}}."
    tools: [price]
    ensure line.words <= 20 else "at most twenty words"
    on fail {{ notify owner "no line"  abort }}
  }}
  return line
}}
test "the agent goes on without" {{
  tool price fails "503 busy" then fails "503 busy" then returns 5
  task tell calls price(sku: "a") then returns "I cannot say."
  run quote(sku: "a") as owner
  run look(sku: "a") as owner
  expect result == "I cannot say."
  expect !called price
  expect event tool.denied
}}
"#
    ));
}

#[test]
fn a_check_of_a_result_does_not_ask_it_either() {
    passes(&format!(
        r#"{SHOP}
workflow offer(sku: Text) -> Int {{
  access {{ run: [owner] }}
  task guess -> cents: Int {{
    by: clerk
    goal: "What does {{sku}} cost?"
    ensure check price(sku: sku) == cents else "it is the price of the shop"
    on fail {{ notify owner "{{failure_reason}}"  abort }}
  }}
  return cents
}}
test "not asked while it is left alone" {{
  tool price fails "503 busy" then fails "503 busy" then returns 5
  task guess returns 5
  run quote(sku: "a") as owner
  run offer(sku: "a") as owner
  expect failed "(not known: the tool it asks is left alone for now, as its service is down)"
  expect !called price
  later 11m
  run offer(sku: "a") as owner
  expect result == 5
}}
test "what a check finds counts too" {{
  tool price fails "503 busy" then fails "503 busy"
  task guess returns 5
  run offer(sku: "a") as owner
  expect failed "(not known: the tool it asks did not answer, HTTP 503): it is the price"
  run offer(sku: "a") as owner
  expect failed "it is the price of the shop"
  expect event service.rests
}}
"#
    ));
}

#[test]
fn how_long_and_after_how_many_is_said_as_for_an_agent() {
    let of = |rest: &str| SHOP.replace("rest: 10m after 2 failures", rest);
    refused(&of("rest: 10m"), "after how many failures");
    refused(&of("rest: 10m after 0 failures"), "from 1 to 100");
    refused(&of("rest: 2d after 3 failures"), "from 1s to 24h");
    let set = "use roles { owner }\ntools desk { url: \"http://127.0.0.1:1/mcp\"  use: [look]  rest: 1m after 3 failures }\nmain() -> Int { return 1 }\n";
    let p = Program::parse(set).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let rest = p.file.tools.iter().find_map(|t| t.rest.as_ref()).unwrap();
    assert_eq!((rest.long.as_str(), rest.after), ("1m", 3));
}

fn folder(name: &str, src: &str) -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!("leash-service-rests-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("main.leash"), src).unwrap();
    d
}

fn run(at: &Path, args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_leash"))
        .current_dir(at)
        .args(["run", "main.leash"])
        .args(args)
        .args(["--as", "owner", "--runs", "runs"])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

/// A real service that is down: processes apart, and lanes side by side of one
/// run, share what they know of it, and one call tries it when the rest is over.
#[test]
fn processes_and_lanes_share_it() {
    let (asked, status) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicU16::new(503)));
    let door = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = door.local_addr().unwrap().port();
    let (n, code) = (asked.clone(), status.clone());
    std::thread::spawn(move || {
        for s in door.incoming().flatten() {
            let (n, code) = (n.clone(), code.clone());
            std::thread::spawn(move || {
                let mut s = s;
                let mut buf = [0u8; 4096];
                let _ = s.read(&mut buf);
                n.fetch_add(1, SeqCst);
                std::thread::sleep(Duration::from_millis(150));
                let code = code.load(SeqCst);
                let body = if code == 200 { "7" } else { "\"down\"" };
                let _ = write!(
                    s,
                    "HTTP/1.1 {code} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
            });
        }
    });
    let src = format!(
        r#"
use roles {{ owner }}
api shop {{
  url: "http://127.0.0.1:{port}"
  tries: 1
  rest: 3s after 2 failures
  tool price(sku: Text) -> Int reads get "/price/{{sku}}" "The price."
}}
policy {{ egress allow ["127.0.0.1"] }}
workflow quote(sku: Text) -> Int {{
  access {{ run: [owner] }}
  call price(sku: sku) -> p: Int
  return p
}}
workflow all() -> List<Int?> {{
  access {{ run: [owner] }}
  got = for s in ["a", "b", "c", "d"] parallel 4 {{
    call price(sku: s) -> p: Int? {{ on fail {{ skip }} }}
    yield p
  }}
  return got
}}
"#
    );
    let d = folder("real", &src);
    let input = ["quote", "--input", r#"{"sku":"a"}"#];
    for _ in 0..2 {
        run(&d, &input);
    }
    assert_eq!(asked.load(SeqCst), 2);
    let said = run(&d, &input);
    assert!(said.contains("is left alone until"), "{said}");
    assert_eq!(asked.load(SeqCst), 2, "asked while it is left alone");
    // Over: one of four lanes tries it, and the others are told.
    std::thread::sleep(Duration::from_millis(3100));
    run(&d, &["all"]);
    assert_eq!(asked.load(SeqCst), 3, "one tries it, the others do not");
    // It is back.
    status.store(200, SeqCst);
    std::thread::sleep(Duration::from_millis(3100));
    run(&d, &input);
    run(&d, &["all"]);
    assert_eq!(asked.load(SeqCst), 8);
    let mut gave: Vec<Value> = vec![];
    for f in std::fs::read_dir(d.join("runs")).unwrap().flatten() {
        let text = std::fs::read_to_string(f.path()).unwrap_or_default();
        let lines = text
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok());
        gave.extend(
            lines
                .filter(|l| l["kind"] == "run.done")
                .map(|l| l["data"]["output"].clone()),
        );
    }
    assert!(gave.contains(&json!([7, 7, 7, 7])), "{gave:?}");
    let _ = std::fs::remove_dir_all(&d);
}
