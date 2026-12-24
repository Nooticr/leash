//! A pass: who has it looks at one run for a few minutes, and does nothing
//! else. The holder of the endpoint's key asks for it, or the program makes it.

mod support_port;

use leash::Program;
use serde_json::{json, Value};
use std::time::Duration;

const PROGRAM: &str = r#"
use roles { visitor, app }
use tools { pass }

workflow desk(q: Text) -> Text {
  expose "/desk" as app { key: PASS_DOOR  limit: 600 per minute }
  expose "/staff" as app { key: PASS_DOOR  limit: 600 per minute }
  access { run: [app, visitor]  decide: [app] }
  if q == "ask" { ask app -> ok: Approval { label: "Go?" } }
  return "about {q}"
}

workflow other(q: Text) -> Text {
  access { run: [app, visitor] }
  return q
}

type Begun { eventId: Text, pass: Text }

workflow begin(q: Text, wrong: Bool = false) -> Begun {
  route post "/begin" as visitor { open: yes  limit: 600 per minute }
  access { run: [app, visitor] }
  if wrong {
    spawn other(q: q) -> o
    call pass(run: o, at: "/desk") -> p: Text
    return Begun { eventId: o, pass: p }
  }
  spawn desk(q: q) -> d
  call pass(run: d, at: "/desk", minutes: 5) -> p: Text
  return Begun { eventId: d, pass: p }
}

test "the page is given a pass" {
  run begin(q: "tides") as visitor
  expect result.pass == "leash-pass.test"
}
"#;

/// One server for the tests: a process signs its passes for one folder of runs.
fn served() -> String {
    static AT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    AT.get_or_init(serve).clone()
}

fn serve() -> String {
    std::env::set_var("PASS_DOOR", "sk-door-0123456789");
    let program = Program::parse(PROGRAM).unwrap_or_else(|e| panic!("{e:?}"));
    let port = support_port::free_port();
    let dir = std::env::temp_dir().join(format!("leash-passes-{port}"));
    let _ = std::fs::remove_dir_all(&dir);
    let runs = dir.to_string_lossy().to_string();
    std::thread::spawn(move || leash::serve::serve(program, &runs, &format!("127.0.0.1:{port}")));
    let at = format!("http://127.0.0.1:{port}");
    for _ in 0..100 {
        if ureq::get(&format!("{at}/healthz")).call().is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    at
}

fn told(r: Result<ureq::Response, ureq::Error>) -> (u16, String) {
    match r {
        Ok(r) | Err(ureq::Error::Status(_, r)) => (r.status(), r.into_string().unwrap()),
        Err(e) => panic!("{e}"),
    }
}

fn json_of(r: Result<ureq::Response, ureq::Error>) -> (u16, Value) {
    let (code, said) = told(r);
    (code, serde_json::from_str(&said).unwrap())
}

#[test]
fn the_holder_of_the_key_lets_somebody_look_at_one_run() {
    let at = served();
    let key = "Bearer sk-door-0123456789";
    let begin = |q: &str| {
        let r = ureq::post(&format!("{at}/desk"))
            .set("authorization", key)
            .send_json(json!({"inputs": {"q": q}}));
        json_of(r).1["id"].as_str().unwrap().to_string()
    };
    let (one, two) = (begin("ask"), begin("tides"));
    let run = format!("{at}/desk/runs/{one}");
    assert_eq!(told(ureq::get(&run).call()).0, 401);
    // Who has no key gets no pass, and none is good for ever.
    assert_eq!(told(ureq::post(&format!("{run}/pass")).call()).0, 401);
    let ask = |body: Value| {
        let r = ureq::post(&format!("{run}/pass")).set("authorization", key);
        json_of(r.send_json(body))
    };
    assert_eq!(ask(json!({"minutes": 100_000})).0, 400);
    let (code, given) = ask(json!({}));
    assert_eq!(code, 201, "{given}");
    let pass = given["pass"].as_str().unwrap();
    assert_eq!(
        given["events"],
        format!("/desk/runs/{one}/events?pass={pass}")
    );
    // It opens that run, in the address or as a token.
    let (code, view) = json_of(ureq::get(&format!("{run}?pass={pass}&wait=5")).call());
    assert_eq!((code, &view["state"]), (200, &json!("waiting")), "{view:#}");
    let by_token = ureq::get(&run).set("authorization", &format!("Bearer {pass}"));
    assert_eq!(told(by_token.call()).0, 200);
    // Not another run, not at another address, and not with another end.
    for wrong in [
        format!("{at}/desk/runs/{two}?pass={pass}"),
        format!("{at}/staff/runs/{one}?pass={pass}"),
        format!("{run}?pass={}", pass.replacen("pass.1", "pass.2", 1)),
        format!("{run}?pass=leash-pass.test"),
        format!("{at}/desk?pass={pass}"),
    ] {
        assert_eq!(told(ureq::get(&wrong).call()).0, 401, "{wrong}");
    }
    // To look, and nothing else.
    for does in ["answers", "cancel", "pass"] {
        let r = ureq::post(&format!("{run}/{does}?pass={pass}")).send_json(json!({}));
        assert_eq!(told(r).0, 401, "{does}");
    }
}

#[test]
fn a_program_begins_the_work_and_hands_out_the_pass() {
    let at = served();
    let begin = |body: Value| json_of(ureq::post(&format!("{at}/begin")).send_json(body)).1;
    let begun = begin(json!({"q": "tides"}));
    let (id, pass) = (&begun["eventId"], &begun["pass"]);
    let (id, pass) = (id.as_str().unwrap(), pass.as_str().unwrap());
    let feed = format!("{at}/desk/runs/{id}/events?pass={pass}");
    let (code, said) = told(ureq::get(&feed).call());
    assert_eq!(code, 200, "{said}");
    assert!(
        said.contains(r#"{"type":"done","result":"about tides"}"#),
        "{said}"
    );
    // Without it the run is none of the endpoint's, whoever asks.
    let r = ureq::get(&format!("{at}/desk/runs/{id}"));
    let r = r.set("authorization", "Bearer sk-door-0123456789");
    assert_eq!(told(r.call()).0, 404);
    // A run of a workflow that is not at that address stays out of sight.
    let begun = begin(json!({"q": "x", "wrong": true}));
    let (id, pass) = (&begun["eventId"], &begun["pass"]);
    let (id, pass) = (id.as_str().unwrap(), pass.as_str().unwrap());
    let there = ureq::get(&format!("{at}/desk/runs/{id}?pass={pass}"));
    assert_eq!(told(there.call()).0, 404);
}

#[test]
fn a_test_is_given_one_that_opens_nothing() {
    let program = Program::parse(PROGRAM).unwrap_or_else(|e| panic!("{e:?}"));
    for t in &program.file.tests {
        let r = leash::testing::run_test(&program.file, &program.plan, t);
        assert!(r.failures.is_empty(), "{:?}", r.failures);
    }
}
