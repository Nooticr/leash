//! Several steps that are one piece of work (`try { ... } on fail { ... }`, a
//! `run` with an `on fail` of its own), and failures a program can read.

use leash::Program;
use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

fn refused(src: &str, why: &str) {
    let said = match Program::parse(src) {
        Ok(_) => panic!("accepted:\n{src}"),
        Err(e) => e.join("\n"),
    };
    assert!(said.contains(why), "{said}\n--- does not say\n{why}");
}

fn program(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("{}\n{src}", e.join("\n")))
}

fn all_pass(src: &str) {
    let p = program(src);
    for _ in 0..2 {
        let all = p.test();
        assert!(!all.is_empty());
        for r in all {
            let said = r.failures.join("\n");
            assert!(r.failures.is_empty(), "\"{}\":\n{said}", r.name);
        }
    }
}

const SHOP: &str = r#"
use roles { owner, clerk }
tools shop {
  tool reserve(sku: Text) -> Text acts "Reserve one."
  tool free(sku: Text) -> Text acts "Free it."
  tool pay(sku: Text) -> Text acts "Pay."
}
"#;

fn shop(rest: &str) -> String {
    format!("{SHOP}{rest}")
}

#[test]
fn several_steps_are_tried_again_as_one_and_what_a_try_did_is_put_right() {
    all_pass(&shop(
        r#"
main(sku: Text) -> Text {
  bought = try {
    call reserve(sku: sku) -> r: Text
    undo { call free(sku: r) }
    call pay(sku: sku) -> p: Text
    yield "{r}/{p}"
  } on fail transient { retry 2 backoff 5s }
    on fail when failure_code == "card_declined" {
      notify clerk "the card, {failure_status}: {failure_reason}"
      skip
    }
  if bought == none {
    let f = work(bought).failure
    match f {
      none => { return "nothing failed" }
      f => { return "{work(bought).attempts}: {f.kind} {f.code ?? "-"} {f.status ?? 0} {f.tool ?? "-"} {f.step ?? "-"}" }
    }
  }
  return bought
}
test "the third try" {
  tool reserve returns "R1" then returns "R2" then returns "R3"
  tool free returns "ok"
  tool pay fails "503 busy" then fails "503 busy" then returns "P"
  run main(sku: "a") as owner
  expect result == "R3/P"
  expect called reserve 3 times
  expect called free 2 times
  expect called free(sku: "R1") 1 times
  expect called free(sku: "R2") 1 times
  expect event wait.started 2 times
  expect !event tries.spent
}
test "gone on without, and it says which failure it was" {
  tool reserve returns "R"
  tool free returns "ok"
  tool pay fails "402 \{\"error\": \{\"code\": \"card_declined\"\}\}"
  run main(sku: "a") as owner
  expect result == "1: validation card_declined 402 shop.pay p"
  expect notified clerk "the card, 402"
  expect event notify.sent 1 times
  expect event tries.spent 1 times
}
test "a failure nobody deals with ends the run, with what was done put right" {
  tool reserve returns "R"
  tool free returns "ok"
  tool pay fails "404 no such thing"
  run main(sku: "a") as owner
  expect failed "no such thing"
  expect called reserve 1 times
  expect called free 1 times
}
test "tried as often as it may be" {
  tool reserve returns "R"
  tool free returns "ok"
  tool pay fails "503 busy"
  run main(sku: "a") as owner
  expect failed "busy"
  // The same payment, asked for three times.
  expect called pay 1 times
  expect event call.failed 3 times
}
"#,
    ));
}

#[test]
fn a_whole_workflow_is_tried_again_and_its_failure_is_a_value() {
    all_pass(&shop(
        r#"
workflow order(sku: Text) -> Text {
  call pay(sku: sku) -> p: Text
  if p == "none left" { fail "no stock of {sku}" as validation code "out_of_stock" }
  return "paid {p}"
}
main(sku: Text) -> Text {
  run order(sku: sku) -> r {
    on fail validation { notify clerk "{failure_code}: {failure_reason}"  skip }
    on fail { retry 1  wait 3s  abort }
  }
  if r == none {
    fail work(r).failure ?? Failure { kind: "other", reason: "nobody knows" }
  }
  return r
}
workflow around(sku: Text) -> Text {
  run main(sku: sku) -> all { on fail { skip } }
  let f = work(all).failure
  return "{f?.kind ?? "other"} {f?.code ?? "-"} {f?.reason ?? "-"}"
}
test "handed on as it was" {
  tool pay returns "none left"
  run main(sku: "a") as owner
  expect failed "no stock of a"
  expect notified clerk "out_of_stock: no stock of a"
  expect called pay 1 times
}
test "read two workflows further up" {
  tool pay returns "none left"
  run around(sku: "a") as owner
  expect result == "validation out_of_stock no stock of a"
}
test "tried again" {
  tool pay fails "503" then returns "ok"
  run main(sku: "a") as owner
  expect result == "paid ok"
}
"#,
    ));
}

#[test]
fn what_leaves_what_nests_and_what_is_set_aside() {
    all_pass(&shop(
        r#"
workflow left(sku: Text) -> Text {
  try {
    call pay(sku: sku) -> a: Text
    if a == "stop" { return "left" }
    call reserve(sku: sku) -> b: Text
  } on fail { retry 1  skip }
  return "after"
}
workflow nested(sku: Text) -> Text {
  x = try {
    y = try {
      call pay(sku: sku) -> a: Text
      yield a
    } on fail transient { retry 1  abort }
    yield "in {y}"
  } on fail { retry 1  skip }
  return "{x ?? "nothing"} {work(x).attempts}"
}
workflow many(skus: List<Text>) -> Text {
  oks = for s in skus parallel 2 isolated as lost with failure {
    call pay(sku: s) -> a: Text
    yield a
  }
  return lost.map((i, f) => "{i} {f.kind} {f.status ?? 0} {f.tool ?? "-"}").join("; ")
}
test "a return leaves the workflow" {
  tool pay returns "stop"
  run left(sku: "a") as owner
  expect result == "left"
}
test "gone on without" {
  tool pay fails "404"
  run left(sku: "a") as owner
  expect result == "after"
  expect event call.failed 2 times
}
test "one in another" {
  tool pay fails "503 a"
  run nested(sku: "a") as owner
  expect result == "nothing 2"
  expect event call.failed 4 times
}
test "what was lost" {
  tool pay fails "503 a"
  run many(skus: ["a", "b"]) as owner
  expect result == "1 transient 503 shop.pay; 2 transient 503 shop.pay"
}
"#,
    ));
    all_pass(&shop(
        r#"
main(skus: List<Text>) -> List<Text> {
  got = for s in skus {
    try {
      call pay(sku: s) -> a: Text
      yield a
    } on fail { skip }
  }
  return got
}
test "an unnamed one hands its yields to the loop around it" {
  tool pay when sku == "a" returns "1"
  tool pay when sku == "b" fails "404"
  tool pay when sku == "c" returns "3"
  run main(skus: ["a", "b", "c"]) as owner
  expect result == ["1", "3"]
}
"#,
    ));
}

#[test]
fn what_is_once_is_not_done_anew_by_the_next_try() {
    all_pass(
        r#"
use roles { owner }
tools bank {
  tool charge(cents: Int) -> Text once "Charge."
  tool hold_it(cents: Int) -> Text once "Hold."
  tool free(id: Text) -> Text acts "Free."
  tool ship(id: Text) -> Text acts "Ship it."
}
main() -> Text {
  r = try {
    call charge(cents: 5) -> c: Text
    call hold_it(cents: 6) -> h: Text
    undo { call free(id: h) }
    call ship(id: c) -> p: Text
    yield "{c} {h} {p}"
  } on fail { retry 2  abort }
  return r
}
test "charged once, and held again since it was let go" {
  tool charge returns "c1" then returns "c2"
  tool hold_it returns "h1" then returns "h2"
  tool free returns "ok"
  tool ship fails "503" then returns "sent"
  run main() as owner
  expect result == "c1 h2 sent"
  expect called charge 1 times
  expect called hold_it 2 times
  expect event once.found 1 times
}
"#,
    );
}

#[test]
fn what_is_done_anew_by_each_try_is_warned_of_or_refused() {
    let of = |undo: &str, policy: &str| {
        shop(&format!(
            r#"
{policy}
main(sku: Text) {{
  try {{
    call reserve(sku: sku) -> r: Text
    {undo}
    call pay(sku: sku) -> p: Text
  }} on fail {{ retry 2  skip }}
}}
"#
        ))
    };
    let said = |src: &str| -> Vec<String> {
        let p = program(src);
        p.retry_warnings()
    };
    let warned = said(&of("", ""));
    assert_eq!(warned.len(), 1, "{warned:?}");
    assert!(warned[0].contains("`call reserve` does it anew"));
    assert!(said(&of("undo { call free(sku: r) }", "")).is_empty());
    refused(
        &of("", "policy { retries idempotent only }"),
        "`call reserve` does it anew",
    );
}

#[test]
fn what_is_written_wrong_is_told_what_to_write() {
    let main = |body: &str| shop(&format!("main(sku: Text) -> Text {{\n{body}\n}}"));
    refused(
        &main("  x = try { say \"a\" } on fail { skip }\n  return \"b\""),
        "never yields",
    );
    refused(
        &main("  for i in [1] {\n    try { break } on fail { skip }\n  }\n  return \"b\""),
        "leave the loop after it",
    );
    refused(
        &main("  x = try { yield 1 }\n  return \"b\""),
        "is followed by what is done when one of its steps fails",
    );
    refused(
        &main("  x = try { yield \"a\" } on fail { skip }\n  return x"),
        "may be none",
    );
    refused(
        &main("  let why = \"a\"\n  fail why"),
        "a text stands between quotes",
    );
    refused(
        &main("  fail \"a\" as broken"),
        "`broken` is not a kind of failure",
    );
    refused(
        &format!(
            "{}\nworkflow two() -> Text {{ return \"2\" }}",
            main("  run two() -> r\n  return work(r).failed ?? r")
        ),
        "on fail { skip }",
    );
    refused(
        &main(
            "  x = try { yield \"a\" } on fail { ask owner \"well?\" { retry abort } }\n  return x",
        ),
        "`ask` is of a task's `on fail`",
    );
    refused(
        &format!("{}\ntest \"t\" {{\n  tool pay(sku: \"a\") returns \"b\"\n  run main(sku: \"a\") as owner\n}}", main("  return \"b\"")),
        "`tool pay when sku",
    );
    // A program with a type of that name keeps it.
    program(&shop(
        "type Failure { why: Text }\nmain() -> Failure { return Failure { why: \"x\" } }",
    ));
}

/// A shop that answers each path in turn with what `script` lists for it, and
/// keeps what it was asked with the key it came under.
fn service(script: Vec<(&'static str, Vec<(u16, &'static str)>)>) -> (u16, Asked) {
    let at = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = at.local_addr().unwrap().port();
    let asked: Asked = Default::default();
    let kept = asked.clone();
    std::thread::spawn(move || {
        for s in at.incoming().flatten() {
            let mut r = BufReader::new(&s);
            let (mut first, mut key, mut length) = (String::new(), String::new(), 0);
            r.read_line(&mut first).unwrap();
            loop {
                let mut line = String::new();
                r.read_line(&mut line).unwrap();
                let low = line.to_ascii_lowercase();
                if let Some(v) = low.strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap();
                }
                if let Some(v) = low.strip_prefix("idempotency-key:") {
                    key = v.trim().to_string();
                }
                if line.trim().is_empty() {
                    break;
                }
            }
            let mut body = vec![0u8; length];
            r.read_exact(&mut body).unwrap();
            let path = first.split(' ').nth(1).unwrap().to_string();
            let mut all = kept.lock().unwrap();
            let nth = all.iter().filter(|(p, _)| *p == path).count();
            let says = &script.iter().find(|(p, _)| *p == path).unwrap().1;
            let (code, answer) = says[nth.min(says.len() - 1)];
            all.push((path, key));
            let mut out = &s;
            let _ = write!(
                out,
                "HTTP/1.1 {code} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}",
                answer.len()
            );
        }
    });
    (port, asked)
}
type Asked = Arc<Mutex<Vec<(String, String)>>>;

fn folder(name: &str, src: &str) -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!("leash-pieces-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("main.leash"), src).unwrap();
    d
}

/// The run's last event, played with this journal.
fn play(dir: &Path, journal: &Path) -> Value {
    let mut c = Command::new(env!("CARGO_BIN_EXE_leash"));
    c.args(["run", ".", "main", "sku=a", "--as", "owner", "--journal"]);
    c.arg(journal).current_dir(dir).stdin(Stdio::null());
    c.env_remove("LEASH_TRACE").env("NO_PROXY", "127.0.0.1");
    let out = c.output().unwrap();
    let kept = std::fs::read_to_string(journal).unwrap_or_default();
    let last = kept.lines().last().unwrap_or_else(|| {
        panic!("{}", String::from_utf8_lossy(&out.stderr));
    });
    serde_json::from_str(last).unwrap()
}

/// Played, then gone on with from every place its journal can be cut at: it
/// comes to the same end, and asks the shop for no more than was left to ask.
#[test]
fn a_run_cut_anywhere_among_its_tries_comes_to_the_same_end() {
    let ends = [
        (vec![(503, "busy"), (200, "\"P\"")], "run.done", "R/P"),
        (
            vec![
                (503, "busy"),
                (402, r#"{"error": {"code": "card_declined"}}"#),
            ],
            "run.done",
            "2: card_declined",
        ),
        (vec![(404, "gone")], "run.failed", "gone"),
    ];
    for (nth, (pay, end, says)) in ends.into_iter().enumerate() {
        let (port, asked) = service(vec![
            ("/reserve", vec![(200, "\"R\"")]),
            ("/free", vec![(200, "\"ok\"")]),
            ("/pay", pay),
        ]);
        let src = format!(
            r#"
use roles {{ owner }}
api shop {{
  url: "http://127.0.0.1:{port}"
  tries: 1
  tool reserve(sku: Text) -> Text post "/reserve" body sku "Reserve one."
  tool free(sku: Text) -> Text post "/free" body sku "Free it."
  tool pay(sku: Text) -> Text post "/pay" body sku "Pay."
}}
main(sku: Text) -> Text {{
  bought = try {{
    call reserve(sku: sku) -> r: Text
    undo {{ call free(sku: r) }}
    call pay(sku: sku) -> p: Text
    yield "{{r}}/{{p}}"
  }} on fail transient {{ retry 2 }}
    on fail when failure_code == "card_declined" {{ notify owner "the card"  skip }}
  return bought ?? "{{work(bought).attempts}}: {{work(bought).failure?.code ?? "-"}}"
}}"#
        );
        let dir = folder(&format!("cut-{nth}"), &src);
        let whole = dir.join("whole.jsonl");
        let last = play(&dir, &whole);
        assert_eq!(last["kind"], end, "{last}");
        assert!(last.to_string().contains(says), "{last}");
        let calls = asked.lock().unwrap().clone();
        // Sent again after it failed, a payment is the same payment.
        let keys: Vec<_> = calls.iter().filter(|(p, _)| p == "/pay").collect();
        assert!(keys.windows(2).all(|w| w[0].1 == w[1].1), "{keys:?}");
        let held: Vec<_> = calls.iter().filter(|(p, _)| p == "/reserve").collect();
        assert!(held.windows(2).all(|w| w[0].1 != w[1].1), "{held:?}");
        let kept = std::fs::read_to_string(&whole).unwrap();
        let lines: Vec<&str> = kept.lines().collect();
        for cut in 1..lines.len() {
            let events: Vec<Value> = lines[..cut]
                .iter()
                .map(|l| serde_json::from_str(l).unwrap())
                .collect();
            // One that has its answer on record is not sent again.
            let over = |e: &&Value| e["kind"] == "tool.returned";
            let done = events.iter().filter(over).count();
            *asked.lock().unwrap() = calls[..done].to_vec();
            let journal = dir.join("cut.jsonl");
            std::fs::write(&journal, lines[..cut].join("\n") + "\n").unwrap();
            let again = play(&dir, &journal);
            let after = &events[cut - 1]["kind"];
            assert_eq!(
                again["kind"], last["kind"],
                "cut at {cut}, {after}: {again}"
            );
            for k in ["result", "reason"] {
                assert_eq!(again["data"][k], last["data"][k], "cut at {cut}, {after}");
            }
            assert_eq!(*asked.lock().unwrap(), calls, "cut at {cut}, {after}");
        }
    }
}

/// `leash fork --failed` goes on from the last try of a piece of work that
/// failed: the tries before it, and the steps around it, stay as they were.
#[test]
fn a_failed_run_goes_on_from_its_last_try() {
    all_pass(&shop(
        r#"
main(sku: Text) -> Text {
  call reserve(sku: "first") -> first: Text
  try {
    call reserve(sku: sku) -> r: Text
    call pay(sku: sku) -> p: Text
  } on fail transient { retry 1 }
  return "done"
}
test "the last try is played on" {
  tool reserve returns "R"
  tool pay fails "503 busy" then fails "503 busy"
  run main(sku: "a") as owner
  expect failed "busy"
  expect event call.failed 2 times
  fork failed
  tool pay returns "P"
  expect result == "done"
  expect called reserve(sku: "first") 1 times
}
"#,
    ));
}
