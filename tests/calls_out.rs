//! How a tool's request goes out: how often it is sent, to an address that
//! came with the call, and in a race it lost. And what a test counts.

use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type Asked = Arc<Mutex<Vec<(String, String)>>>;

/// A service that answers with the status its path names (`/503`), `/slow`
/// after three seconds, `/said` with the headers it was sent, and keeps each
/// request line and body.
fn service() -> (u16, Asked) {
    let at = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = at.local_addr().unwrap().port();
    let asked: Asked = Default::default();
    let kept = asked.clone();
    std::thread::spawn(move || {
        for s in at.incoming().flatten() {
            let kept = kept.clone();
            std::thread::spawn(move || {
                let mut r = BufReader::new(&s);
                let (mut first, mut said, mut length) = (String::new(), String::new(), 0);
                r.read_line(&mut first).unwrap();
                loop {
                    let mut line = String::new();
                    r.read_line(&mut line).unwrap();
                    let low = line.to_ascii_lowercase();
                    if let Some(v) = low.strip_prefix("content-length:") {
                        length = v.trim().parse().unwrap();
                    }
                    if line.trim().is_empty() {
                        break;
                    }
                    said += &line;
                }
                let mut body = vec![0u8; length];
                r.read_exact(&mut body).unwrap();
                let first = first.trim().trim_end_matches(" HTTP/1.1").to_string();
                let path = first.split(' ').nth(1).unwrap().to_string();
                let body = String::from_utf8(body).unwrap();
                kept.lock().unwrap().push((first, body));
                if path.starts_with("/slow") {
                    std::thread::sleep(Duration::from_secs(3));
                }
                let named = path[1..].split('?').next().unwrap_or("");
                let last = named.rsplit('/').next().unwrap_or("");
                let code = last.parse().ok().filter(|c| *c > 99).unwrap_or(200u16);
                // `/302?to=/elsewhere`
                let on = path.split_once("?to=").map(|(_, to)| to);
                let on = on.map_or(String::new(), |to| format!("location: {to}\r\n"));
                let answer = json!(if named == "said" { &said } else { "ok" }).to_string();
                let mut out = &s;
                let _ = write!(
                    out,
                    "HTTP/1.1 {code} X\r\n{on}content-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}",
                    answer.len()
                );
            });
        }
    });
    (port, asked)
}

fn lines(asked: &Asked) -> Vec<String> {
    let all = asked.lock().unwrap();
    all.iter().map(|(l, _)| l.clone()).collect()
}

fn play(src: &str, inputs: Value) -> Outcome {
    let p = Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")));
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("leash-calls-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let journal = dir.join(format!("{n}.jsonl")).to_string_lossy().to_string();
    let _ = std::fs::remove_file(&journal);
    Engine::live(&p)
        .without_sleeping()
        .journal(&journal)
        .run(None, &inputs, &json!({}), "owner")
        .unwrap()
        .outcome
}

fn refused(src: &str, why: &str) {
    let said = match Program::parse(src) {
        Ok(_) => panic!("accepted:\n{src}"),
        Err(e) => e.join("\n"),
    };
    assert!(said.contains(why), "{said}\nnot: {why}");
}

/// `tries` is how often one call is sent, and `retry` how often it is made:
/// together, no more requests than the program says.
#[test]
fn a_call_is_sent_as_often_as_the_program_says() {
    let sent = |tries: &str, retry: usize| {
        let (port, asked) = service();
        let out = play(
            &format!(
                "use roles {{ owner }}\napi rows {{ url: \"http://127.0.0.1:{port}\" {tries}  tool look(n: Int) -> Text reads get \"/503\" \"Looks.\" }}\nmain() -> Text {{ call look(n: 1) -> r: Text {{ on fail {{ retry {retry} }} }} return r }}\n"
            ),
            json!({}),
        );
        assert!(
            matches!(&out, Outcome::Failed(why) if why.contains("503")),
            "{out:?}"
        );
        let n = asked.lock().unwrap().len();
        n
    };
    assert_eq!(sent("", 0), 6);
    assert_eq!(sent("tries: 1", 0), 1);
    assert_eq!(sent("tries: 1", 2), 3);
    assert_eq!(sent("tries: 3", 1), 6);
    refused(
        "use roles { owner }\napi rows { url: \"https://a.example\" tries: 0 tool look(n: Int) -> Text reads get \"/x\" \"Looks.\" }\nmain() { call look(n: 1) -> r: Text }",
        "from 1 (sent once, and its failure is the program's) to 20",
    );
}

/// What a service wants said in every request, beside the key.
#[test]
fn a_service_is_sent_the_headers_the_program_fixes() {
    std::env::set_var("CALLS_OUT_KEY", "k-123456789");
    std::env::set_var("CALLS_OUT_ORG", "org-7");
    let (port, _) = service();
    let program = |headers: &str| {
        format!(
            "use roles {{ owner }}\napi pages {{ url: \"http://127.0.0.1:{port}\" key: CALLS_OUT_KEY {headers}  tool look(n: Int) -> Text reads get \"/said\" \"Looks.\" }}\nmain() -> Text {{ call look(n: 1) -> r: Text return r }}\n"
        )
    };
    let src = program("headers { \"Notion-Version\": \"2022-06-28\", \"X-Org\": CALLS_OUT_ORG }");
    let Outcome::Done(got) = play(&src, json!({})) else {
        panic!("it did not end")
    };
    let got = got.as_str().unwrap().to_ascii_lowercase();
    for line in ["notion-version: 2022-06-28\r\n", "x-org: org-7\r\n"] {
        assert!(got.contains(line), "{line:?} is not in {got}");
    }
    assert!(got.contains("authorization: bearer "), "{got}");
    // A machine that lacks the variable is told before anything runs.
    let p = Program::parse(&program("headers { \"X-Org\": CALLS_OUT_NONE }")).unwrap();
    let needs = p.needs();
    let need = needs.iter().find(|n| n.var == "CALLS_OUT_NONE").unwrap();
    assert!(need.required && !need.set, "{}", need.what);
    assert_eq!(need.what, "tools pages (its header X-Org)");
    for (headers, why) in [
        (
            "header: \"Notion-Version\" \"2022-06-28\"",
            "written `headers { \"Notion-Version\": \"...\" }`",
        ),
        (
            "headers { \"Authorization\": \"Bearer x\" }",
            "goes in `key: SERVICE_KEY`",
        ),
        (
            "headers { \"Host\": \"a.example\" }",
            "the engine writes the header \"Host\" itself",
        ),
        (
            "headers { \"X-Second-Key\": \"abc\" }",
            "a key is never written in a program",
        ),
        ("headers { \"A B\": \"x\" }", "is no name of a header"),
        (
            "headers { \"X-A\": \"x\" \"x-a\": \"y\" }",
            "is written twice",
        ),
        ("headers { \"X-A\": \"{n}\" }", "the same in every request"),
    ] {
        refused(&program(headers), why);
    }
}

/// A call that only reads is let go of once its race is over; one that does
/// something is waited for, because it was done.
#[test]
fn a_race_is_over_when_it_is_won() {
    let raced = |contract: &str| {
        let (port, _) = service();
        let began = Instant::now();
        let src = format!(
            "use roles {{ owner }}\napi s {{ url: \"http://127.0.0.1:{port}\"  tool slow(n: Int) -> Text {contract} \"/slow\" \"Is slow.\" }}\nmain() -> Text {{\n  got = race {{ call slow(n: 1) -> r: Text  yield r }} or {{ wait 1s  yield \"too late\" }}\n  return got\n}}\n"
        );
        let p = Program::parse(&src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
        let r = Engine::live(&p)
            .run(None, &json!({}), &json!({}), "owner")
            .unwrap();
        assert!(
            matches!(&r.outcome, Outcome::Done(v) if v == "too late"),
            "{:?}",
            r.outcome
        );
        began.elapsed()
    };
    let read = raced("reads get");
    assert!(read < Duration::from_millis(2500), "{read:?}");
    let acts = raced("once post");
    assert!(acts >= Duration::from_secs(3), "{acts:?}");
}

/// The service of a call that is given up sees its caller go, and may stop.
#[test]
fn a_call_that_is_given_up_is_closed_at_the_other_end() {
    let gone = |step: &str| -> (Duration, Outcome) {
        let far = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = far.local_addr().unwrap().port();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let (mut s, _) = far.accept().unwrap();
            let mut buf = [0; 4096];
            let _ = s.read(&mut buf);
            let began = Instant::now();
            s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
            let _ = s.read(&mut buf);
            let _ = tx.send(began.elapsed());
        });
        let src = format!(
            "use roles {{ owner }}\nuse tools {{ fetch_page }}\npolicy {{ egress allow [\"127.0.0.1\"] }}\napi s {{ url: \"http://127.0.0.1:{port}\"  tool slow(n: Int) -> Text reads get \"/slow\" \"Is slow.\" }}\nmain() -> Text {{\n  {step}\n}}\n"
        );
        let src = src.replace("PORT", &port.to_string());
        let p = Program::parse(&src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
        let r = Engine::live(&p)
            .run(None, &json!({}), &json!({}), "owner")
            .unwrap();
        (rx.recv().unwrap(), r.outcome)
    };
    let (after, out) = gone(
        "got = race { call slow(n: 1) -> r: Text  yield r } or { wait 1s  yield \"other\" }\n  return got",
    );
    assert!(matches!(&out, Outcome::Done(v) if v == "other"), "{out:?}");
    assert!(after < Duration::from_secs(4), "{after:?}");
    let (after, out) =
        gone("call slow(n: 1) -> r: Text? { within: 1s  on fail { skip } }\n  return \"{r ?? \"late\"}\"");
    assert!(matches!(&out, Outcome::Done(v) if v == "late"), "{out:?}");
    assert!(after < Duration::from_secs(4), "{after:?}");
    // The engine's own tools are held to the time of the step as any other.
    let (after, out) = gone(
        "call fetch_page(url: \"http://127.0.0.1:PORT/page\") -> r: Text { within: 1s }\n  return r",
    );
    assert!(
        matches!(&out, Outcome::Failed(why) if why.contains("not done within 1s")),
        "{out:?}"
    );
    assert!(after < Duration::from_secs(4), "{after:?}");
}

/// An address the engine will not send to is refused at once, however often
/// the step may be tried again: no other try would be let through.
/// `query: "api_key"`: a service that takes its key in the address is sent it
/// there, and nothing else has it: no header, no message, no journal.
#[test]
fn a_key_may_go_in_the_address() {
    std::env::set_var("LEASH_TEST_QUERY_KEY", "k-93 71/z");
    let (port, asked) = service();
    let src = |path: &str| {
        format!(
            r#"
use roles {{ owner }}
api search {{
  url: "http://127.0.0.1:{port}"
  key: LEASH_TEST_QUERY_KEY
  query: "api_key"
  tries: 1
  tool find(q: Text) -> Text get "{path}" "Finds."
  tool add(q: Text) -> Text once post "{path}" "Adds."
}}
main() -> Text {{
  call find(q: "a b") -> r: Text
  call add(q: "c") -> s: Text
  return "{{r}}|{{s}}"
}}
"#
        )
    };
    let end = play(&src("/said"), json!({}));
    let Outcome::Done(said) = &end else {
        panic!("{end:?}")
    };
    let all = asked.lock().unwrap().clone();
    assert_eq!(all[0].0, "GET /said?q=a%20b&api_key=k-93%2071%2Fz");
    assert_eq!(all[1].0, "POST /said?api_key=k-93%2071%2Fz");
    assert_eq!(all[1].1, r#"{"q":"c"}"#);
    let said = said.to_string().to_lowercase();
    assert!(
        !said.contains("authorization") && !said.contains("k-93"),
        "{said}"
    );
    // Refused, and out of reach: the address is said without it.
    let end = format!("{:?}", play(&src("/403"), json!({})));
    assert!(end.contains("HTTP 403") && !end.contains("k-93"), "{end}");
    let gone = src("/x").replace(&format!(":{port}"), ":9");
    let end = format!("{:?}", play(&gone, json!({})));
    assert!(
        end.contains("could not be reached") && !end.contains("k-93") && !end.contains("71%2F"),
        "{end}"
    );

    let src = src("/said");
    refused(
        &src.replace("  key: LEASH_TEST_QUERY_KEY\n", ""),
        "there is no key",
    );
    refused(
        &src.replace("  tries: 1\n", "  header: \"X-Key\"\n"),
        "not in both",
    );
    refused(
        &src.replace("\"api_key\"", "\"q\""),
        "has an input of that name",
    );
    refused(
        &src.replace("\"api_key\"", "\"api_key=\""),
        "the name alone",
    );
}

/// A `///` beside a tool's input is what an agent is told of it; a path that
/// is a query alone asks at the api's own address.
#[test]
fn a_tool_says_what_its_inputs_are_for() {
    let (port, asked) = service();
    let src = format!(
        r#"
use roles {{ owner }}
agent a {{ provider: http  model: "m"  url: "http://127.0.0.1:{port}/agent" }}
api search {{
  url: "http://127.0.0.1:{port}/said"
  tool find(
    question: Text,   /// what to look for
    /// how many
    /// results
    most: Int = 5
  ) -> Text get "?q={{question}}&n={{most}}" "Finds."
  tool all() -> Text get "" "All of it."
}}
main() -> Text {{
  agent: a
  call find(question: "tea") -> r: Text
  call all() -> s: Text
  task look -> t: Text {{ goal: "Look"  tools: [find]  ensure t.words >= 1 }}
  return t
}}
"#
    );
    let _ = play(&src, json!({}));
    let all = asked.lock().unwrap().clone();
    assert_eq!(all[0].0, "GET /said?q=tea&n=5");
    assert_eq!(all[1].0, "GET /said");
    let sent: Value = serde_json::from_str(&all[2].1).unwrap();
    let find = (sent["tools"].as_array().unwrap().iter())
        .find(|t| t["name"] == "find")
        .unwrap_or_else(|| panic!("{sent:#}"))
        .to_string();
    for said in ["what to look for", "how many results", r#""default":5"#] {
        assert!(find.contains(said), "{find}");
    }
}

#[test]
fn a_refused_address_is_not_tried_again() {
    let src = HOOKS.replace("POLICY", "").replace(
        "-> r: Text",
        "-> r: Text { on fail { retry 1000000 backoff 1s up to 100s } }",
    );
    for (to, why) in [
        ("http://hooks.example/x", "is plain http"),
        ("https://10.0.0.8/x", "only at a host an `egress allow`"),
    ] {
        let began = Instant::now();
        let p = Program::parse(&src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
        let r = Engine::live(&p)
            .run(None, &json!({ "callback": to }), &json!({}), "owner")
            .unwrap();
        let said = format!("{:?}", r.outcome);
        assert!(
            said.contains(why) && said.contains("blocked by egress"),
            "{said}"
        );
        assert!(began.elapsed() < Duration::from_secs(3));
    }
    // A test of the program finds it too.
    let test = format!(
        "{src}\ntest \"t\" {{\n  run main(callback: \"http://hooks.example/x\")\n  tool tell returns \"ok\"\n  expect failed \"is plain http\"\n}}\n"
    );
    let p = Program::parse(&test).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let r = p.test().remove(0);
    assert!(r.failures.is_empty(), "{:?}", r.failures);
}

const HOOKS: &str = r#"
use roles { owner }
api callbacks {
  tool tell(to: Url, event: Text) -> Text  once post "{to}" "Tells whoever asked that it is done."
}
POLICY
main(callback: Url) -> Text {
  call tell(to: callback, event: "done") -> r: Text
  return r
}
"#;

/// An address that came with the request is sent to, held to where the
/// policy lets calls go; this machine and its network only by name.
#[test]
fn an_address_comes_with_the_call() {
    let (port, asked) = service();
    let to = json!({"callback": format!("http://127.0.0.1:{port}/hook?id=7")});
    let said = |policy: &str, to: &Value| match play(&HOOKS.replace("POLICY", policy), to.clone()) {
        Outcome::Done(v) => v.as_str().unwrap_or("").to_string(),
        Outcome::Failed(why) => why,
        other => panic!("{other:?}"),
    };
    assert_eq!(said("policy { egress allow [\"127.0.0.1\"] }", &to), "ok");
    assert_eq!(
        *asked.lock().unwrap(),
        [(
            "POST /hook?id=7".to_string(),
            r#"{"event":"done"}"#.to_string()
        )]
    );
    // Nothing said, and it is no place of the public web.
    assert!(said("", &to).contains("over plain http"));
    let near = json!({"callback": format!("https://127.0.0.1:{port}/hook")});
    let why = said("", &near);
    assert!(
        why.contains("reaches this machine or its network only"),
        "{why}"
    );
    let why = said("policy { egress allow [\"*.partner.example\"] }", &near);
    assert!(why.contains("egress"), "{why}");
    assert_eq!(asked.lock().unwrap().len(), 1);

    let of = |api: &str| {
        format!("use roles {{ owner }}\napi hooks {{ {api} }}\nmain() {{ say \"x\" }}\n")
    };
    refused(
        &of("url: \"https://a.example\" tool tell(to: Url) -> Text once post \"{to}\" \"Tells.\""),
        "write that tool in an api of its own, with no `url`",
    );
    refused(
        &of("key: HOOK_KEY tool tell(to: Url) -> Text once post \"{to}\" \"Tells.\""),
        "whoever gives it would be sent the key",
    );
    refused(
        &of("tool tell(to: Text) -> Text once post \"{to}\" \"Tells.\""),
        "so `to` is a `Url`",
    );
    refused(
        &of("tool tell(to: Url) -> Text once post \"{to}\" \"Tells.\" tool look(n: Int) -> Text get \"/x\" \"Looks.\""),
        "has no `url`",
    );
    // What a stranger wrote is no address to send to unasked.
    refused(
        &HOOKS
            .replace("POLICY", "")
            .replace("callback: Url)", "callback: Url untrusted)"),
        "untrusted",
    );
    assert_eq!(lines(&asked).len(), 1);
}

/// An entry that names a part of a service lets nothing else of it be asked:
/// by no other way of writing the address, and by no redirect.
#[test]
fn an_address_is_held_to_a_part_of_a_service() {
    let (port, asked) = service();
    let at = format!("http://127.0.0.1:{port}");
    let program = |policy: &str, hosts: &str| {
        format!(
            r#"use roles {{ owner }}
api orders {{ {hosts}  tool look(from: Url) -> Text get "{{from}}" "Reads an order." }}
{policy}
main(from: Url) -> Text {{ call look(from: from) -> r: Text  return r }}
"#
        )
    };
    let policy = program(&format!("policy {{ egress allow [\"{at}/orders/\"] }}"), "");
    let hosts = program(
        "policy { egress allow [\"127.0.0.1\"] }",
        &format!("hosts: [\"{at}/orders/\"]"),
    );
    for src in [&policy, &hosts] {
        let said = |path: &str| match play(src, json!({"from": format!("{at}{path}")})) {
            Outcome::Done(v) => v.as_str().unwrap_or("").to_string(),
            Outcome::Failed(why) => why,
            other => panic!("{other:?}"),
        };
        asked.lock().unwrap().clear();
        assert_eq!(said("/orders/7"), "ok");
        assert_eq!(said("/orders/302?to=/orders/8"), "ok");
        assert_eq!(lines(&asked).len(), 3);
        asked.lock().unwrap().clear();
        for path in [
            "/customers/1",
            "/orders",
            "/orders/../customers/1",
            "/orders/%2e%2e/customers/1",
            "/orders/%252e%252e/customers/1",
            "/orders/..%2Fcustomers%2F1",
        ] {
            let why = said(path);
            assert!(
                why.contains(" is not in `egress") || why.contains(" is none of"),
                "{why}"
            );
        }
        assert_eq!(lines(&asked), Vec::<String>::new());
        // The first is let, and what it leads to is not.
        for to in [
            "/customers/1",
            "/orders/../customers/1",
            "//localhost/orders/1",
        ] {
            asked.lock().unwrap().clear();
            let why = said(&format!("/orders/302?to={to}"));
            assert!(why.contains("egress: "), "{why}");
            assert_eq!(lines(&asked), [format!("GET /orders/302?to={to}")]);
        }
    }

    // A tool with a path of its own is held to it before it is called, and by
    // the compiler as far as its path is written.
    let shop = |path: &str| {
        format!(
            r#"use roles {{ owner }}
api shop {{ url: "{at}/v1"  tool look(what: Text) -> Text get "{path}" "Reads." }}
policy {{ egress allow ["{at}/v1/orders/"] }}
main(what: Text) -> Text {{ call look(what: what) -> r: Text  return r }}
"#
        )
    };
    let of = |path: &str| {
        format!(
            "{}",
            match play(&shop(path), json!({"what": "orders"})) {
                Outcome::Done(v) => v,
                Outcome::Failed(why) => json!(why),
                other => panic!("{other:?}"),
            }
        )
    };
    asked.lock().unwrap().clear();
    assert_eq!(of("/orders/{what}"), "\"ok\"");
    assert_eq!(of("/{what}/7"), "\"ok\"");
    assert_eq!(lines(&asked), ["GET /v1/orders/orders", "GET /v1/orders/7"]);
    assert!(of("/{what}").contains("is not in `egress allow"));
    assert_eq!(lines(&asked).len(), 2);
    refused(&shop("/customers/{what}"), "is not in `egress allow");
    refused(&shop("/customers"), "is not in `egress allow");
    // An agent and a server of tools are asked below their address.
    let asks = |url: &str| {
        format!(
            "use roles {{ owner }}\nagent a {{ provider: openai  model: \"m\"  url: \"{url}\"  key: SOME_KEY }}\n\
             policy {{ egress allow [\"https://llm.example/v1/\"] }}\nmain() {{ say \"x\" }}\n"
        )
    };
    assert!(Program::parse(&asks("https://llm.example/v1")).is_ok());
    refused(&asks("https://llm.example/v2"), "is not in `egress allow");
    refused(&asks("https://llm.example"), "is not in `egress allow");
}

const TOLD: &str = r#"
use roles { owner }
signal paid: Text
api bank { url: "https://b.example"  tool charge(n: Int) -> Text once post "/charge" "Charges." }
workflow remind(n: Int) -> Text { return "sent" }
workflow pay(n: Int) -> Text {
  for i in range(1, n) {
    call charge(n: i) -> r: Text? { on fail { notify owner "Not charged: {i}" skip } }
    if r != none {
      emit paid(r)
      spawn remind(n: i) -> later
    }
  }
  return "ok"
}
"#;

/// Events, signals, notices and runs begun: some, so many, or none.
#[test]
fn a_test_counts_what_happened() {
    let told = |expects: &str| {
        let src = format!(
            "{TOLD}\ntest \"t\" {{\n  run pay(n: 3) as owner\n  tool charge when n == 2 fails \"400 no\"\n  tool charge returns \"a\"\n  {expects}\n}}\n"
        );
        let p = Program::parse(&src).unwrap_or_else(|e| panic!("{}\n{src}", e.join("\n")));
        p.test()[0].failures.join("\n")
    };
    assert_eq!(
        told(
            "expect emitted paid\n  expect emitted paid 2 times\n  expect begun remind 2 times\n  expect begun remind(n: 3) 1 time\n  expect !begun remind(n: 2)\n  expect event notify.sent 1 time\n  expect !event run.failed\n  expect notified owner\n  expect notified owner \"Not charged: 2\"\n  expect notified owner \"charged\" 1 time\n  expect !notified owner \"Not charged: 1\""
        ),
        ""
    );
    let wrong = [
        ("expect !emitted paid", "`paid` was emitted 2 times"),
        (
            "expect emitted paid 1 time",
            "`paid` was emitted 2 times, and not once",
        ),
        (
            "expect begun remind(n: 1) 2 times",
            "`remind(n: 1)` was begun once, and not 2 times",
        ),
        ("expect !begun remind", "`remind` was begun 2 times"),
        (
            "expect !event signal.emitted",
            "`signal.emitted` happened 2 times",
        ),
        (
            "expect event run.failed 2 times",
            "`run.failed` never happened, and not 2 times",
        ),
        (
            "expect notified owner \"too much\"",
            "`owner` was never notified \"too much\" (told: Not charged: 2)",
        ),
        ("expect !notified owner", "`owner` was notified once"),
    ];
    for (expects, why) in wrong {
        let said = told(expects);
        assert!(said.contains(why), "{expects}: {said}\nnot: {why}");
    }
    let of = |e: &str| {
        format!("{TOLD}\ntest \"t\" {{\n  run pay(n: 1) as owner\n  tool charge returns \"a\"\n  {e}\n}}\n")
    };
    refused(&of("expect !event no.such"), "no.such");
    refused(&of("expect !emitted payed"), "payed");
    refused(&of("expect notified nobody"), "nobody");
}

/// `body payload`: one input is what is sent, as it is, and the others go in
/// the query. A text goes as a text.
#[test]
fn an_input_is_the_whole_body_of_a_request() {
    let (port, asked) = service();
    let api = |tool: &str| {
        format!("use roles {{ owner }}\ntype Paid {{ id: Int, note: Text? }}\napi out {{ url: \"http://127.0.0.1:{port}\"  {tool} }}\n")
    };
    let src = api("tool tell(kind: Text, payload: Json) -> Text once post \"/hook\" body payload \"Tells.\"  tool paid(p: Paid) -> Text once put \"/paid\" body p \"Tells.\"  tool write(id: Int, words: Text) -> Text once { post \"/notes/{id}\" body words describe: \"Writes.\" }")
        .replace("tool write(id: Int, words: Text) -> Text once { post", "tool write { input { id: Int, words: Text } output: Text once post");
    let src = src
        + "main(payload: Json) -> Text {\n  call tell(kind: \"a b\", payload: payload) -> a: Text\n  call paid(p: Paid { id: 7 }) -> b: Text\n  call write(id: 3, words: r\"[plain, words]\") -> c: Text\n  return a + b + c\n}\n";
    let given = json!({"payload": [1, {"of": "theirs"}]});
    let out = play(&src, given);
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    let sent = asked.lock().unwrap().clone();
    assert_eq!(
        sent[0],
        (
            "POST /hook?kind=a%20b".into(),
            r#"[1,{"of":"theirs"}]"#.into()
        )
    );
    let paid: Value = serde_json::from_str(&sent[1].1).unwrap();
    assert_eq!((sent[1].0.as_str(), &paid["id"]), ("PUT /paid", &json!(7)));
    assert_eq!(sent[2], ("POST /notes/3".into(), "[plain, words]".into()));
    let main = "main { return \"x\" }";
    for (tool, why) in [
        (
            "tool t(a: Json) -> Text get \"/x\" body a \"T.\"",
            "a `get` has no body",
        ),
        (
            "tool t(a: Json) -> Text once post \"/x\" body b \"T.\"",
            "it has no input `b`",
        ),
        (
            "tool t(a: Text) -> Text once post \"/x/{a}\" body a \"T.\"",
            "`a` is in its path already",
        ),
        (
            "tool t(a: Json?) -> Text once post \"/x\" body a \"T.\"",
            "`a` may be none",
        ),
        (
            "tool t(a: File?) -> Text once post \"/x\" body a \"T.\"",
            "`a` may be none",
        ),
    ] {
        refused(&(api(tool) + main), why);
    }
}

/// `as "page[size]"`, `as query "..."`, `as header "..."`: an input goes where
/// the service reads it, under the name the service has for it.
#[test]
fn an_input_goes_where_the_service_reads_it() {
    let (port, asked) = service();
    let api = |tool: &str| {
        format!("use roles {{ owner }}\ntype Kind = \"a b\" | \"c\"\ntype Rec {{ a: Int }}\napi out {{ url: \"http://127.0.0.1:{port}\"  key: K  headers {{ \"X-Org\": \"o\" }}  {tool} }}\n")
    };
    let src = api(
        r#"tool list(kinds: List<Kind>, size: Int as "page[size]" = 5, tags: List<Text> as "tags[]" = [], recs: List<Rec> = [], where: Json? = none, after: Text? = none) -> Text get "/list" "Lists."
  tool said(etag: Text as header "If-Match", more: Int? as header "X-More" = none) -> Text get "/said" "Says what it was told."
  tool save(id: Int, theirs: Text as "id", dry: Bool as query "dry run", note: Text? = none, memo: Text? as "me-mo") -> Text once put "/items/{id}" "Saves."
  tool form(theirs: Text as "To", lines: List<Text> as "line") -> Text once post "/form" as form "Sends a form.""#,
    )
    .replace("key: K ", "");
    let out = play(
        &(src
            + r#"main() -> Text {
  call list(kinds: ["a b", "c"], tags: ["x y", "z"], recs: [Rec { a: 1 }], where: ["w"]) -> a: Text
  call list(kinds: [], size: 7) -> b: Text
  call said(etag: r"W/[1]", more: 3) -> heard: Text
  call save(id: 3, theirs: "t", dry: true, memo: none) -> c: Text
  call form(theirs: "+33", lines: ["a", "b"]) -> d: Text
  return heard
}
"#),
        json!({}),
    );
    let Outcome::Done(heard) = out else {
        panic!("{out:?}")
    };
    let heard = heard.to_string().to_ascii_lowercase();
    assert!(heard.contains("if-match: w/[1]"), "{heard}");
    assert!(heard.contains("x-more: 3"), "{heard}");
    let sent = asked.lock().unwrap().clone();
    // A list of plain values is said once for each, and what is none or
    // empty is not said.
    assert_eq!(
        sent[0].0,
        "GET /list?kinds=a%20b&kinds=c&tags%5B%5D=x%20y&tags%5B%5D=z&recs=%5B%7B%22a%22%3A1%7D%5D&where=%5B%22w%22%5D&page%5Bsize%5D=5"
    );
    assert_eq!(sent[1].0, "GET /list?page%5Bsize%5D=7");
    assert_eq!(sent[3].0, "PUT /items/3?dry%20run=true");
    // `= none` is not in the body when nobody says it; `none` said of an
    // input with no such default erases a field.
    let saved: Value = serde_json::from_str(&sent[3].1).unwrap();
    assert_eq!(saved, json!({"id": "t", "me-mo": null}));
    assert_eq!(sent[4].1, "To=%2B33&line=a&line=b");

    // What would write a second header is never sent.
    let src = api("tool said(etag: Text as header \"If-Match\") -> Text get \"/said\" \"Says.\"")
        .replace("key: K ", "")
        + "main(etag: Text) -> Text {\n  call said(etag: etag) -> a: Text\n  return a\n}\n";
    let out = play(&src, json!({"etag": "a\r\nX-Evil: 1"}));
    assert!(
        matches!(&out, Outcome::Failed(m) if m.contains("goes in the header \"If-Match\", which is one line")),
        "{out:?}"
    );
    assert_eq!(asked.lock().unwrap().len(), 5);

    let main = "main { return \"x\" }";
    for (tool, why) in [
        (
            r#"tool t(a: Int as header "If Match") -> Text get "/x" "T.""#,
            "is no name of a header",
        ),
        (
            r#"tool t(a: Text as header "authorization") -> Text get "/x" "T.""#,
            "is a header the engine writes",
        ),
        (
            r#"tool t(a: Text as header "x-org") -> Text get "/x" "T.""#,
            "is a header that `out` says in every request already",
        ),
        (
            r#"tool t(a: List<Text> as header "X-A") -> Text get "/x" "T.""#,
            "is one line of text",
        ),
        (
            r#"tool t(a: Text as "b") -> Text get "/x/{a}" "T.""#,
            "is in the path, or is the whole body",
        ),
        (
            r#"tool t(a: Json as "b") -> Text once post "/x" body a "T.""#,
            "is in the path, or is the whole body",
        ),
        (
            r#"tool t(a: Text as "b", b: Text) -> Text get "/x" "T.""#,
            "is another of its inputs called \"b\" there",
        ),
        (
            r#"tool t(a: Text as query "q", b: Text as query "q") -> Text once post "/x" "T.""#,
            "is another of its inputs called \"q\" there",
        ),
        (
            r#"tool t(a: File as query "q") -> Text once post "/x" "T.""#,
            "is a file, which an address does not hold",
        ),
        (
            r#"tool t(a: Text as "") -> Text get "/x" "T.""#,
            "has no name there",
        ),
        (
            r#"tool t(a: Text as trailer "q") -> Text get "/x" "T.""#,
            "after `as` comes what the service calls `a`",
        ),
    ] {
        refused(&(api(tool) + main), why);
    }
    refused(
        "use roles { owner }\ntools srv { url: \"http://127.0.0.1:9\"  use: [t]  tool t(a: Text as \"b\") -> Text reads \"T.\" }\nmain { return \"x\" }",
        "are for a tool of an `api`",
    );
}

/// `as form`: a body is the fields of a form, as Stripe, Twilio and a sign-in
/// address take it; `as form[]` writes the lists as Stripe reads them.
#[test]
fn a_body_is_the_fields_of_a_form() {
    let (port, asked) = service();
    let api = |tool: &str| {
        format!("use roles {{ owner }}\ntype Card {{ number: Text, months: List<Int>, name: Text? }}\napi out {{ url: \"http://127.0.0.1:{port}\"  {tool} }}\n")
    };
    let src = api("tool sms(To: Text, Body: Text, MediaUrl: List<Text>, Tag: Text?) -> Text once post \"/said\" as form \"Sends.\"  tool pay(id: Int, amount: Money, card: Card, expand: List<Text>, lines: List<Card>) -> Text once post \"/pay/{id}\" as form[] \"Pays.\"  tool trade(code: Json) -> Text once post \"/token\" body code as form \"Trades.\"  tool written(words: Text) -> Text once post \"/token\" body words as form \"Trades.\"")
        + r#"main() -> Text {
  let card = Card { number: "42 42", months: [1, 2], name: none }
  call sms(To: "+33 6", Body: "Près de 5 & plus = \"oui\"", MediaUrl: ["https://a.example/1?x=1", "https://a.example/2"], Tag: none) -> a: Text
  call pay(id: 3, amount: 18.50 EUR, card: card, expand: ["customer"], lines: [card]) -> b: Text
  call trade(code: { "grant_type": "authorization_code", "scope": ["a", "b"] }) -> c: Text
  call written(words: "grant_type=x&code=1") -> d: Text
  return a
}
"#;
    let out = play(&src, json!({}));
    let Outcome::Done(Value::String(said)) = out else {
        panic!("{out:?}")
    };
    let said = said.to_ascii_lowercase();
    assert!(
        said.contains("content-type: application/x-www-form-urlencoded\r\n"),
        "{said}"
    );
    let sent = asked.lock().unwrap().clone();
    let of = |n: usize| -> Vec<(String, String)> {
        url::form_urlencoded::parse(sent[n].1.as_bytes())
            .into_owned()
            .collect()
    };
    let are = |n: usize, want: &[(&str, &str)]| {
        let mut want: Vec<(String, String)> = want
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        let mut has = of(n);
        want.sort();
        has.sort();
        assert_eq!(has, want);
    };
    are(
        0,
        &[
            ("To", "+33 6"),
            ("Body", "Près de 5 & plus = \"oui\""),
            ("MediaUrl", "https://a.example/1?x=1"),
            ("MediaUrl", "https://a.example/2"),
        ],
    );
    assert_eq!(sent[1].0, "POST /pay/3");
    are(
        1,
        &[
            ("amount", "18.50 EUR"),
            ("card[number]", "42 42"),
            ("card[months][]", "1"),
            ("card[months][]", "2"),
            ("expand[]", "customer"),
            ("lines[0][number]", "42 42"),
            ("lines[0][months][]", "1"),
            ("lines[0][months][]", "2"),
        ],
    );
    are(
        2,
        &[
            ("grant_type", "authorization_code"),
            ("scope", "a"),
            ("scope", "b"),
        ],
    );
    assert_eq!(sent[3].1, "grant_type=x&code=1");
    let main = "main { return \"x\" }";
    for (tool, why) in [
        (
            "tool t(a: Json) -> Text get \"/x\" as form \"T.\"",
            "a `get` has no body",
        ),
        (
            "tool t(a: List<Text>) -> Text once post \"/x\" body a as form \"T.\"",
            "`a` has no fields with names",
        ),
        (
            "tool t(a: Text) -> Text once post \"/x\" body form \"T.\"",
            "to send its inputs as the fields of a form, `as form`",
        ),
        (
            "tool t(a: Text) -> Text once post \"/x\" as yaml \"T.\"",
            "a body is JSON unless the program says `as form`",
        ),
    ] {
        refused(&(api(tool) + main), why);
    }
}

/// `{+path}` keeps the slashes of a path, and lets it climb out of nothing.
#[test]
fn a_path_keeps_its_slashes() {
    let (port, asked) = service();
    let src = format!("use roles {{ owner }}\napi out {{ url: \"http://127.0.0.1:{port}\"  tool file(repo: Text, path: Text) -> Text get \"/repos/{{repo}}/contents/{{+path}}?ref=main\" \"A file.\" }}\nmain(path: Text) -> Text {{ call file(repo: \"a/b\", path: path) -> t: Text  return t }}\n");
    play(&src, json!({"path": "docs/a b/x?.md"}));
    assert_eq!(
        lines(&asked),
        ["GET /repos/a%2Fb/contents/docs/a%20b/x%3F.md?ref=main"]
    );
    let out = play(&src, json!({"path": "docs/../../../admin"}));
    let Outcome::Failed(why) = out else {
        panic!("{out:?}")
    };
    assert!(why.contains("climbs out of the path"), "{why}");
    assert_eq!(lines(&asked).len(), 1);
}

/// What every request to an agent's model says beside: a gateway in front of
/// it asks for the name of a team, a trace, a key of its own.
#[test]
fn a_model_is_sent_the_headers_its_agent_fixes() {
    std::env::set_var("CALLS_OUT_GATE_KEY", "gate-123456789");
    let at = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = at.local_addr().unwrap().port();
    let heard: Arc<Mutex<Vec<String>>> = Default::default();
    let kept = heard.clone();
    std::thread::spawn(move || {
        for s in at.incoming().flatten() {
            let mut r = BufReader::new(&s);
            let (mut said, mut length) = (String::new(), 0);
            loop {
                let mut line = String::new();
                r.read_line(&mut line).unwrap();
                let low = line.to_ascii_lowercase();
                if let Some(v) = low.strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap();
                }
                if line.trim().is_empty() {
                    break;
                }
                said += &low;
            }
            r.read_exact(&mut vec![0u8; length]).unwrap();
            kept.lock().unwrap().push(said);
            let call = json!({"id": "1", "type": "function", "function": {"name": "submit", "arguments": "{\"out\": \"fine\"}"}});
            let body = json!({"choices": [{"message": {"content": "{\"out\": \"fine\"}", "tool_calls": [call]}}], "usage": {}}).to_string();
            let mut out = &s;
            let _ = write!(out, "HTTP/1.1 200 X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
        }
    });
    let src = |by: &str| {
        format!(
            r#"use roles {{ owner }}
agent base {{ provider: openai  url: "http://127.0.0.1:{port}/v1"  model: "m"
  headers {{ "X-Team": "growth"  "X-Gate-Key": CALLS_OUT_GATE_KEY }} }}
agent other from base {{ headers {{ "X-Team": "sales" }} }}
main() -> Text {{ task t -> out: Text {{ by: {by} goal: "Say" ensure out != "" }} return out }}
"#
        )
    };
    for (by, team) in [("base", "growth"), ("other", "sales")] {
        let out = play(&src(by), json!({}));
        assert!(matches!(out, Outcome::Done(_)), "{out:?}");
        let said = heard.lock().unwrap().pop().unwrap();
        assert!(said.contains(&format!("x-team: {team}\r\n")), "{said}");
        assert!(said.contains("x-gate-key: gate-123456789\r\n"), "{said}");
        assert_eq!(said.matches("x-team").count(), 1, "{said}");
    }
    let unset = src("base").replace("CALLS_OUT_GATE_KEY", "CALLS_OUT_NOT_SET");
    let Outcome::Failed(why) = play(&unset, json!({})) else {
        panic!("it was sent without")
    };
    assert!(why.contains("`CALLS_OUT_NOT_SET` is not set"), "{why}");
    let needs = Program::parse(&unset).unwrap().needs();
    assert!(
        needs.iter().any(|n| n.var == "CALLS_OUT_NOT_SET"),
        "it is asked for by `leash doctor`"
    );
    let own = |h: &str| src("base").replace("\"X-Team\": \"growth\"", h);
    refused(
        &own("\"x-api-key\": THE_KEY"),
        "the agent's key is `key: NAME_OF_A_VARIABLE`",
    );
    refused(
        &own("\"Authorization\": THE_KEY"),
        "goes in `key: SERVICE_KEY`",
    );
    refused(
        &own("\"X-Own-Token\": \"abc\""),
        "a key is never written in a program",
    );
}

/// A model that says it will not do it is not asked again and again for a
/// result: the attempt ends on its first answer, with its words.
#[test]
fn a_model_that_declines_is_asked_once() {
    let at = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = at.local_addr().unwrap().port();
    let asked = Arc::new(Mutex::new(0));
    let count = asked.clone();
    std::thread::spawn(move || {
        for s in at.incoming().flatten() {
            let mut r = BufReader::new(&s);
            let mut length = 0;
            loop {
                let mut line = String::new();
                r.read_line(&mut line).unwrap();
                let low = line.to_ascii_lowercase();
                if let Some(v) = low.strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap();
                }
                if line.trim().is_empty() {
                    break;
                }
            }
            r.read_exact(&mut vec![0u8; length]).unwrap();
            let mut n = count.lock().unwrap();
            *n += 1;
            let body = match *n {
                1 => json!({"choices": [{"message": {"content": null, "refusal": "I can't help with that."}, "finish_reason": "stop"}], "usage": {}}),
                _ => json!({"choices": [{"message": {"content": ""}, "finish_reason": "content_filter"}], "usage": {}}),
            }
            .to_string();
            let mut out = &s;
            let _ = write!(out, "HTTP/1.1 200 X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
        }
    });
    let src = format!(
        r#"use roles {{ owner }}
agent base {{ provider: openai  url: "http://127.0.0.1:{port}/v1"  model: "m" }}
main() -> Text {{
  task t -> out: Text {{
    by: base  goal: "Say"  ensure out != ""
    on fail declined {{ notify owner "It would not: {{failure_reason}}"  abort }}
    on fail {{ retry 3  notify owner "It failed"  abort }}
  }}
  return out
}}
"#
    );
    for (n, why) in [
        (1, "the model declined: I can't help with that."),
        (2, "a filter of the provider kept its answer back"),
    ] {
        let Outcome::Failed(said) = play(&src, json!({})) else {
            panic!("it was taken for a result")
        };
        assert!(said.contains(why), "{said}");
        assert_eq!(*asked.lock().unwrap(), n);
    }
}

/// The ids a run makes are what the test says, so that it can name them; past
/// those it gives, they are made as they always were.
#[test]
fn a_test_gives_the_ids_a_run_makes() {
    let src = r#"use roles { owner }
workflow one(n: Int) -> Text { let mark = uuid()  return "{n}:{mark}" }
main(n: Int) -> Text {
  let id = uuid()
  let each = for i in range(0, n) { let part = uuid()  yield part }
  run one(n) -> last
  return "{id} {each.join(" ")} {last}"
}
"#;
    let told = |lines: &str| {
        let src = format!("{src}\ntest \"t\" {{\n  run main(n: 2) as owner\n  {lines}\n}}\n");
        match Program::parse(&src) {
            Ok(p) => p.test()[0].failures.join("\n"),
            Err(e) => e.join("\n"),
        }
    };
    let all = "given id = \"o-1\"\n  given part = [\"a\", \"b\", \"c\"]\n  given mark = \"m\"";
    assert_eq!(
        told(&format!("{all}\n  expect result == \"o-1 a b c 2:m\"")),
        ""
    );
    // One text is the first of them, and the second is another.
    assert_eq!(
        told("given part = \"a\"\n  expect result.contains(\" a \")\n  expect !result.contains(\"a a\")"),
        ""
    );
    let wrong = told("given id = 3\n  expect done");
    assert!(
        wrong.contains("given `id`: an id or a setting is a Text"),
        "{wrong}"
    );
    let wrong = told("given ids = \"x\"\n  expect done");
    assert!(wrong.contains("nor something the program makes"), "{wrong}");
}

/// Each answer of a model is a turn, whatever it asks for.
#[test]
fn the_turns_of_a_task_are_counted_through_its_tool_calls() {
    let src = r#"use roles { owner }
agent clerk { provider: anthropic  model: "claude-haiku-4-5" }
tools shop {
  tool order(id: Text) -> Text reads "What an order is of"
  tool stock(id: Text) -> Int reads "How many there are"
}
main() -> Text {
  task look -> out: Text { by: clerk  goal: "Say"  tools: [order, stock]  ensure out != "" }
  return "{out} after {work(look).turns}"
}
test "calls" {
  run main() as owner
  tool order returns "cup"
  tool stock returns 3
  task look calls order(id: "a") calls stock(id: "a") then calls stock(id: "b") then returns "ok"
  expect result == "ok after 3"
}
test "refused once" {
  run main() as owner
  task look returns "" then returns "ok"
  expect result == "ok after 2"
}
"#;
    let program = Program::parse(src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    for t in program.test() {
        assert!(
            t.failures.is_empty(),
            "{}: {}",
            t.name,
            t.failures.join("\n")
        );
    }
    // Named with its set, as a policy names it, it is told how it is said here.
    for (is, not) in [
        ("tools: [order, stock]", "tools: [shop.order, stock]"),
        ("tool order returns", "tool shop.order returns"),
        ("calls order(id", "calls shop.order(id"),
    ] {
        let said = Program::parse(&src.replacen(is, not, 1)).err().unwrap();
        assert!(
            said.join("\n")
                .contains("a tool is named alone here, `order`"),
            "{}",
            said.join("\n")
        );
    }
}

/// With no `-> name: Type`: made once, whatever it answers, and a failure
/// when it fails.
#[test]
fn a_call_whose_answer_nobody_reads_has_no_name() {
    let (port, asked) = service();
    let src = format!(
        r#"use roles {{ owner }}
api shop {{
  url: "http://127.0.0.1:{port}"
  tool tell(what: Text) -> Int post "/{{what}}" acts "Tells the shop."
  tool note(what: Text) -> Text post "/{{what}}" acts "Notes it."
}}
main(last: Text) {{
  call tell(what: "said")
  for w in ["200", "200"] {{ call note(what: w) }}
  call tell(what: "404") {{ on fail {{ notify owner "not told: {{failure}}" then skip }} }}
  call note(what: last)
  return "x"
}}
"#
    );
    let p = Program::parse(&src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let run = |last: &str| {
        let ran = Engine::live(&p)
            .run(None, &json!({ "last": last }), &json!({}), "owner")
            .unwrap();
        ran.outcome
    };
    assert!(matches!(run("200"), Outcome::Done(v) if v == "x"));
    let told = asked
        .lock()
        .unwrap()
        .iter()
        .map(|a| a.0.clone())
        .collect::<Vec<_>>();
    assert!(told[0].starts_with("POST /said"), "{told:?}");
    assert_eq!(
        told.iter().filter(|a| a.starts_with("POST /200")).count(),
        3
    );
    assert!(matches!(run("404"), Outcome::Failed(why) if why.contains("note")));
}

/// A redirect is not followed. A tool that gives the whole reply has it for
/// its answer, and one that says it is fine too: in a run as in a test.
#[test]
fn a_redirect_is_an_answer_where_the_program_says_so() {
    let (port, asked) = service();
    let src = format!(
        r#"use roles {{ owner }}
api store {{
  url: "http://127.0.0.1:{port}"
  tool moved() -> HttpReply get "/302" "Where it is now."
  tool fine() -> Text get "/302" "It is moved, and that is fine." fails 302 as ok
  tool lost() -> Text get "/302" "It has to be here."
}}
workflow whole() -> Text {{ call moved() -> r: HttpReply  return "{{r.status}} {{r.location ?? "?"}}" }}
workflow words() -> Text {{ call fine() -> r: Text  return r }}
workflow fails() -> Text {{ call lost() -> r: Text  return r }}
workflow told() -> Text {{
  r = try {{ call lost() -> t: Text  yield t }} on fail {{ skip }}
  return "{{r ?? "-"}} {{work(r).failure?.status ?? 0}} {{work(r).failure?.kind ?? "auth"}}"
}}
main(which: Text) -> Text {{
  match which {{
    "whole" => {{ run whole() -> r  return r }}
    "words" => {{ run words() -> r  return r }}
    "told" => {{ run told() -> r  return r }}
    _ => {{ run fails() -> r  return r }}
  }}
}}
test "whole" {{
  run whole() as owner
  tool moved returns HttpReply {{ status: 302, body: "", type: "text/plain", location: "/v2" }}
  expect result == "302 /v2"
}}
test "words" {{
  run words() as owner
  tool fine fails "302 moved"
  expect result == "moved"
}}
test "not here" {{
  run fails() as owner
  tool lost fails "302 moved"
  expect failed "302"
}}
"#
    );
    for t in Program::parse(&src).unwrap().test() {
        assert_eq!(t.failures, Vec::<String>::new(), "{}", t.name);
    }
    let done = |which: &str| match play(&src, json!({"which": which})) {
        Outcome::Done(v) => v,
        other => panic!("{other:?}"),
    };
    assert_eq!(done("whole"), json!("302 ?"));
    assert_eq!(done("words"), json!("ok"));
    assert_eq!(done("told"), json!("- 302 other"));
    let out = play(&src, json!({"which": "fails"}));
    assert!(
        matches!(&out, Outcome::Failed(why) if why.contains("a redirect is not followed")),
        "{out:?}"
    );
    assert_eq!(asked.lock().unwrap().len(), 4);
}

/// Any method, a `delete` with a body, and names that come with the call.
#[test]
fn a_request_has_any_method_and_names_from_a_map() {
    let (port, asked) = service();
    let program = |tools: &str, body: &str| {
        format!(
            "use roles {{ owner }}\napi files {{ url: \"http://127.0.0.1:{port}\" headers {{ \"X-Team\": \"a\" }}\n{tools}\n}}\nmain() -> Text {{\n{body}\n}}\n"
        )
    };
    let out = play(
        &program(
            r#"  tool look(path: Text, depth: Int as header "Depth") -> Text reads method "PROPFIND" "/files/{+path}" "Lists a folder."
  tool ask(q: Text) -> Text reads method "query" "/rows" "Asks for rows."
  tool purge(id: Text) -> Text method "PURGE" "/cache/{id}" "Forgets a page."
  tool drop(path: Text, sha: Text, dry: Bool as query "dry_run") -> Text delete "/repos/{path}" as json "Deletes a file."
  tool drops(ids: List<Int>) -> Text delete "/rows" body ids "Deletes rows."
  tool plain(id: Int, force: Bool) -> Text delete "/rows/{id}" "Deletes a row."
  tool find(page: Int, more: Map<Text, Text> as query, tags: Map<Text, List<Text>>? as query = none, extra: Map<Text, Text> as headers) -> Text get "/said" "Finds."
  tool add(name: Text, more: Json as query) -> Text post "/rows" "Adds a row.""#,
            r#"  call look(path: "a b/c", depth: 1) -> a: Text
  call ask(q: "x") -> b: Text
  call purge(id: "p1") -> c: Text
  call drop(path: "x", sha: "s1", dry: true) -> d: Text
  call drops(ids: [1, 2]) -> e: Text
  call plain(id: 3, force: true) -> f: Text
  call find(page: 2, more: Map { "sort by": "name", "lang": "fr" }, tags: Map { "tag": ["a", "b"] }, extra: Map { "X-Trace": "t 1" }) -> g: Text
  call add(name: "n", more: { dry: true }) -> h: Text
  return g"#,
        ),
        json!({}),
    );
    let Outcome::Done(said) = out else {
        panic!("{out:?}")
    };
    let said = said.as_str().unwrap().to_ascii_lowercase();
    assert!(said.contains("x-trace: t 1\r\n"), "{said}");
    let all = asked.lock().unwrap().clone();
    let all: Vec<(&str, &str)> = all.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    assert_eq!(
        all,
        [
            ("PROPFIND /files/a%20b/c", ""),
            ("QUERY /rows", r#"{"q":"x"}"#),
            ("PURGE /cache/p1", ""),
            ("DELETE /repos/x?dry_run=true", r#"{"sha":"s1"}"#),
            ("DELETE /rows", "[1,2]"),
            ("DELETE /rows/3?force=true", ""),
            ("GET /said?sort%20by=name&lang=fr&tag=a&tag=b&page=2", ""),
            ("POST /rows?dry=true", r#"{"name":"n"}"#),
        ]
    );
    // What the program or the engine says itself is not for a map to say.
    for (tool, call, why) in [
        (
            "more: Map<Text, Text> as headers",
            r#"more: Map { "Authorization": "x" }"#,
            "`more` holds \"Authorization\", which is not its to say as a header",
        ),
        (
            "more: Map<Text, Text> as headers",
            r#"more: Map { "x-team": "b" }"#,
            "\"x-team\", which is not its to say",
        ),
        (
            "more: Map<Text, Text> as headers",
            r#"more: Map { "a: b": "b" }"#,
            "\"a: b\", which is not its to say",
        ),
        (
            "more: Map<Text, Text> as headers",
            r#"more: Map { "a": "b\nc: d" }"#,
            "one line of plain letters",
        ),
        (
            "page: Int, more: Map<Text, Text> as query",
            r#"page: 1, more: Map { "page": "2" }"#,
            "`more` holds \"page\", which is not its to say in the query",
        ),
    ] {
        let tool = format!("  tool find({tool}) -> Text get \"/said\" \"Finds.\"");
        let call = format!("  call find({call}) -> g: Text\n  return g");
        let out = play(&program(&tool, &call), json!({}));
        assert!(
            matches!(&out, Outcome::Failed(w) if w.contains(why)),
            "{call}: {out:?}"
        );
    }
    for (tool, why) in [
        (
            r#"tool a(n: Text as query) -> Text get "/x" "A.""#,
            "is one value and has no name there: `as query \"page\"`",
        ),
        (
            r#"tool a(n: Map<Text, List<Text>> as headers) -> Text get "/x" "A.""#,
            "is one value and has no name there",
        ),
        (
            r#"tool a(n: Text) -> Text method "CONNECT" "/x" "A.""#,
            "a word between a client and a proxy",
        ),
        (
            r#"tool a(n: Text) -> Text purge "/x" "A.""#,
            "is named: `method \"PROPFIND\" \"/path\"`",
        ),
        (
            r#"tool a(n: Text) -> Text method "A B" "/x" "A.""#,
            "is no method of a request",
        ),
        (
            r#"tool a(n: Text) -> Text method "PURGE" "A.""#,
            "the path starts with `/`",
        ),
        (
            r#"tool a(n: Text) -> Text post "/x" as json "A.""#,
            "leave `as json` out",
        ),
        (
            r#"tool a(n: Text) -> Text get "/x" as json "A.""#,
            "`as json`: a `get` has no body",
        ),
    ] {
        refused(&program(tool, "  return \"a\""), why);
    }
    // A method nobody knows changes something, unless the program says not.
    let twice = |mark: &str| {
        program(
            &format!("  tool a(n: Text) -> Text {mark} method \"PURGE\" \"/x\" \"A.\"\n  tool w() -> Text untrusted get \"/x\" \"W.\""),
            "  call w() -> t: Text\n  call a(n: t) -> u: Text\n  return u",
        )
    };
    refused(&twice(""), "untrusted");
    Program::parse(&twice("reads")).unwrap();
}

#[test]
fn a_word_that_is_no_method_is_refused_in_both_forms() {
    for tool in [
        "tool t(id: Text) -> Text gett \"/x/{id}\" \"X.\"",
        "tool t { gett \"/x/{id}\" input { id: Text } output: Text }",
        "tool t { fetch \"/x/{id}\" input { id: Text } output: Text }",
    ] {
        let src = format!("api a {{ url: \"https://x.example\"  {tool} }}\nmain {{ say \"x\" }}\n");
        let said = leash::Program::parse(&src)
            .err()
            .unwrap_or_default()
            .join("\n");
        assert!(
            said.contains("`get`, `post`") || said.contains("`get \"/path\"`"),
            "{tool}\n{said}"
        );
    }
}
