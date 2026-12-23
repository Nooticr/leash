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
                let code: u16 = named.parse().unwrap_or(200);
                let answer = json!(if named == "said" { &said } else { "ok" }).to_string();
                let mut out = &s;
                let _ = write!(
                    out,
                    "HTTP/1.1 {code} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}",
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
    assert!(said("", &to).contains("is plain http"));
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
