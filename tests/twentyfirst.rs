//! What the readers of the twenty-first outside round found wrong, or were
//! answered beside the point: keys that a service says back, sign-ins that
//! fail, talks that are summed up or shared, branches that write one note,
//! `trip over`, `uuid(4)`, keys written into an address.

use leash::Program;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

fn refused(src: &str, why: &str) {
    let said = match Program::parse(src) {
        Ok(_) => panic!("accepted:\n{src}"),
        Err(e) => e.join("\n"),
    };
    assert!(said.contains(why), "refused, but not for `{why}`:\n{said}");
}

/// Every test of this program passes.
fn passes(src: &str) {
    let p = Program::parse(src).unwrap_or_else(|e| panic!("{}\n{src}", e.join("\n")));
    let all = p.test();
    assert!(!all.is_empty(), "no test in:\n{src}");
    for r in all {
        assert_eq!(r.failures, Vec::<String>::new(), "{}", r.name);
    }
}

#[derive(Clone, Debug, Default)]
struct Asked {
    path: String,
    heads: HashMap<String, String>,
    body: Value,
}

type Seen = Arc<Mutex<Vec<Asked>>>;

/// A service of this test: what it was asked, and what it says to it.
fn place(says: impl Fn(&Asked) -> (u16, Value) + Send + 'static) -> (String, Seen) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = format!("http://{}", l.local_addr().unwrap());
    let seen: Seen = Default::default();
    let kept = seen.clone();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let mut r = BufReader::new(s);
            let mut line = String::new();
            if r.read_line(&mut line).unwrap_or(0) == 0 {
                continue;
            }
            let mut a = Asked {
                path: line.split(' ').nth(1).unwrap_or("").to_string(),
                ..Default::default()
            };
            loop {
                let mut h = String::new();
                if r.read_line(&mut h).unwrap_or(0) == 0 || h.trim().is_empty() {
                    break;
                }
                let (k, v) = h.split_once(':').unwrap();
                a.heads.insert(k.to_lowercase(), v.trim().to_string());
            }
            let long = a.heads.get("content-length").map_or("0", String::as_str);
            let mut body = vec![0; long.parse().unwrap()];
            r.read_exact(&mut body).unwrap();
            a.body = serde_json::from_slice(&body).unwrap_or(Value::Null);
            let (status, v) = says(&a);
            kept.lock().unwrap().push(a);
            let v = v.to_string();
            let _ = r.get_mut().write_all(format!("HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{v}", v.len()).as_bytes());
        }
    });
    (at, seen)
}

fn folder(name: &str, src: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("leash-21-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("main.leash"), src).unwrap();
    d
}

fn leash(dir: &Path, args: &[&str], vars: &[(&str, &str)]) -> String {
    let mut c = Command::new(env!("CARGO_BIN_EXE_leash"));
    c.args(args).current_dir(dir).stdin(Stdio::null());
    c.env("NO_PROXY", "127.0.0.1").env_remove("LEASH_TRACE");
    c.envs(vars.iter().copied());
    let o = c.output().unwrap();
    String::from_utf8_lossy(&[&o.stdout[..], &o.stderr[..]].concat()).to_string()
}

const RUN: [&str; 4] = ["run", ".", "--quiet", "yes"];

#[test]
fn a_key_of_several_services_is_cut_out_of_what_each_of_them_says() {
    let (at, seen) = place(|a| (200, json!({"was": a.heads.get("authorization")})));
    let src = format!(
        r#"
api one {{ url: "{at}/one"  key: SHOP_KEY  tool a() -> Json get "/x" "One." }}
api two {{ url: "{at}/two"  key: SHOP_KEY  tool b() -> Json get "/x" "Two." }}
api three {{ url: "{at}/three"  basic {{ user: "ana"  password: PAPERS_PASSWORD }}  tool c() -> Json get "/x" "Three." }}
api four {{ url: "{at}/{{region}}"  basic {{ user: "ana"  password: PAPERS_PASSWORD }}  tool d(region: Text) -> Json get "/x" "Four." }}
main() -> Text {{
  call a() -> x: Json
  call b() -> y: Json
  call c() -> z: Json
  call d(region: "eu") -> u: Json
  return [x, y, z, u].map(j => (j.at("was")?.text ?? "").to_chars.join("-")).join(" ")
}}
"#
    );
    let keys = [
        ("SHOP_KEY", "sesame-1234"),
        ("PAPERS_PASSWORD", "sesame-5678"),
    ];
    let said = leash(&folder("shared-key", &src), &RUN, &keys);
    // It was sent to each, and none of the four gives it back.
    let sent = seen.lock().unwrap().clone();
    assert_eq!(sent.len(), 4, "{said}");
    assert!(sent.iter().all(|a| a.heads.contains_key("authorization")));
    assert!(!said.contains("s-e-s-a-m-e"), "{said}");
    // `ana:sesame-5678` in base64.
    assert!(!said.contains("Y-W-5-h-O-n"), "{said}");
    assert_eq!(said.matches("s-e-c-r-e-t").count(), 4, "{said}");
}

#[test]
fn a_header_holds_a_key_when_its_variable_says_so() {
    let (at, _) = place(|a| {
        let of = |n: &str| a.heads.get(n).cloned();
        (200, json!([of("x-sensitive"), of("x-org"), of("x-lang")]))
    });
    let src = format!(
        r#"
api echo {{
  url: "{at}"
  headers {{ "X-Sensitive": GATEWAY_KEY  "X-Org": ORG_TOKEN  "X-Lang": SHOP_LANG }}
  tool back() -> List<Text> reads get "/echo" "Says it back."
}}
main() -> Text {{ call back() -> r: List<Text>  return r.map(t => t.to_chars.join("-")).join(" ") }}
"#
    );
    let vars = [
        ("GATEWAY_KEY", "value-aaaa-1"),
        ("ORG_TOKEN", "value-bbbb-2"),
        ("SHOP_LANG", "fr-FR-value"),
    ];
    let said = leash(&folder("header", &src), &RUN, &vars);
    assert!(!said.contains("a-a-a-a"), "{said}");
    assert!(!said.contains("b-b-b-b"), "{said}");
    // What is no key comes back as it is.
    assert!(said.contains("f-r---F-R"), "{said}");
}

#[test]
fn a_sign_in_that_is_turned_down_is_a_failure_of_its_kind() {
    let (at, _) = place(|a| match a.path.as_str() {
        "/client" => (400, json!({"error": "invalid_client"})),
        "/grant" => (400, json!({"error": "invalid_grant"})),
        _ => (200, json!({})),
    });
    for of in ["client", "grant"] {
        let src = format!(
            r#"
api a {{ url: "{at}/a"  oauth {{ token: "{at}/{of}"  client: ERP_ID  secret: ERP_SECRET }}  tool t() -> Json get "/x" "x" }}
main() -> Text {{
  x = try {{ call t() -> r: Json  yield "ok" }} on fail {{ skip }}
  return "it is {{work(x).failure?.kind}}"
}}
"#
        );
        let vars = [("ERP_ID", "me"), ("ERP_SECRET", "a-long-secret")];
        let said = leash(&folder(of, &src), &RUN, &vars);
        assert!(said.contains("it is auth"), "{said}");
    }
}

/// A model behind OpenAI's chat interface: `picky` turns down each request
/// for which it gives a reason.
fn model(picky: impl Fn(&Value) -> Option<&'static str> + Send + 'static) -> (String, Seen) {
    place(move |a| {
        if let Some(why) = picky(&a.body) {
            let why = json!({"message": why, "type": "invalid_request_error"});
            return (400, json!({ "error": why }));
        }
        let args = json!({"said": "Hello."});
        let message = match a.body.get("tools") {
            Some(_) => json!({"role": "assistant", "content": null, "tool_calls": [{
                "id": "t1", "type": "function",
                "function": {"name": "submit", "arguments": args.to_string()}}]}),
            None => json!({"role": "assistant",
                "content": json!({"tool": "submit", "args": args}).to_string()}),
        };
        let usage = json!({"prompt_tokens": 5, "completion_tokens": 5});
        (
            200,
            json!({"choices": [{"finish_reason": "stop", "message": message}], "usage": usage}),
        )
    })
}

fn asks(at: &str, provider: &str, more: &str) -> String {
    format!(
        r#"use roles {{ owner }}
agent it {{ provider: {provider}  url: "{at}"  model: "m"  {more} }}
main() -> Text {{
  agent: it
  task say -> said: Text {{ goal: "One word"  ensure said.words <= 5  on fail {{ retry 0  notify owner "none"  abort }} }}
  return said
}}
"#
    )
}

#[test]
fn a_server_of_ones_own_is_told_not_to_think() {
    let (at, seen) = model(|_| None);
    let src = asks(&at, "openai", "thinking: off");
    let said = leash(&folder("think", &src), &RUN, &[]);
    assert!(said.contains("Hello."), "{said}");
    let sent = seen.lock().unwrap()[0].body.clone();
    assert_eq!(
        sent["chat_template_kwargs"],
        json!({"enable_thinking": false}),
        "{sent}"
    );
    // One that does not take the word is asked without it.
    let (at, seen) = model(|b| {
        let word = b.get("chat_template_kwargs").is_some();
        word.then_some("Unrecognized request argument supplied: chat_template_kwargs")
    });
    let src = asks(&at, "openai", "thinking: off");
    let said = leash(&folder("think-not", &src), &RUN, &[]);
    assert!(said.contains("Hello."), "{said}");
    assert_eq!(seen.lock().unwrap().len(), 2, "{said}");
    // Nothing is said of it where the program says nothing.
    let (at, seen) = model(|_| None);
    leash(&folder("think-unsaid", &asks(&at, "openai", "")), &RUN, &[]);
    let sent = seen.lock().unwrap()[0].body.clone();
    assert!(sent.get("chat_template_kwargs").is_none(), "{sent}");
}

#[test]
fn a_server_that_takes_no_format_of_an_answer_is_asked_in_words() {
    let (at, seen) = model(|b| {
        let format = b.get("response_format").is_some();
        format.then_some("response_format is not supported")
    });
    let said = leash(
        &folder("words", &asks(&at, "openai", "tool_calls: json")),
        &RUN,
        &[],
    );
    assert!(said.contains("Hello."), "{said}");
    let sent = seen.lock().unwrap().clone();
    assert!(sent.last().unwrap().body.get("response_format").is_none());
    assert!(sent.len() <= 4, "asked {} times", sent.len());
}

#[test]
fn what_a_value_lacks_is_said_and_not_its_form() {
    passes(
        r#"
use roles { owner }
agent a { provider: http  url: "http://agent.invalid" }
type Booking {
  city: Text
  nights: Int
  breakfast: Bool = false
  require nights >= 1 else "at least one night"
}
main() -> Booking {
  agent: a
  on fail { retry 0  notify owner "no"  abort }
  task t -> b: Booking { goal: "Book" }
  return b
}
test "a rule that does not hold, a default left out" {
  run main() as owner
  task t returns { city: "Lyon", nights: 0 }
  expect failed "at least one night"
}
test "a field that is missing" {
  run main() as owner
  task t returns { city: "Lyon" }
  expect failed "nights"
}
"#,
    );
}

#[test]
fn a_talk_with_people_is_summed_up_too() {
    let long = "Lyon is the town. ".repeat(40);
    passes(
        &r#"
use roles { owner, guest }
agent small { provider: http  url: "http://agent.invalid" }
workflow shorter(text: Text) -> Text { agent: small  task cut -> brief: Text { goal: "In 20 words: {text}"  ensure brief.words <= 30 }  return brief }
agent by_turns { provider: http  url: "http://agent.invalid"  long_conversation: shorter over 2 turns keep 1 turn }
agent by_size { provider: http  url: "http://agent.invalid"  long_conversation: shorter over 1000 characters keep 1 turn }
workflow book(who: Agent = by_turns) -> Int {
  access { run: [guest, owner]  decide: [guest, owner] }
  on fail { retry 0  notify owner "no booking"  abort }
  task talk -> nights: Int { by: who  goal: "How many nights?"  speakers: [guest] up to 6  ensure nights > 0 }
  return nights
}
test "by turns" {
  run book() as guest
  task talk hands over to guest "Town?" then hands over to guest "Street?" then hands over to guest "Week?" then returns 2
  task cut returns "A town, a street."
  answer talk with provide "Lyon" as guest
  answer talk with provide "Any" as guest
  answer talk with provide "Nine" as guest
  expect event context.summed
  expect told talk "A town, a street."
  expect result == 2
}
test "by its size" {
  run book(who: by_size) as guest
  task talk hands over to guest "Town?" then hands over to guest "Street?" then hands over to guest "Week?" then returns 2
  task cut returns "It is Lyon."
  answer talk with provide "LONG" as guest
  answer talk with provide "LONG" as guest
  answer talk with provide "Nine" as guest
  expect event context.summed
  expect told talk "It is Lyon."
}
"#
        .replace("LONG", &long),
    );
}

#[test]
fn what_is_said_in_a_talk_is_heard_by_who_comes_after() {
    let src = |names: &str| {
        r#"
use roles { owner, guest }
agent host { provider: http  url: "http://agent.invalid" }
agent planner { provider: http  url: "http://agent.invalid" }
session talk by run { window 40 turns  keep 30d NAMES }
main() -> Text {
  conversation: talk
  access { run: [owner]  decide: [owner, guest] }
  on fail { retry 0  notify owner "no party"  abort }
  say "Welcome."
  task greet -> food: Text { by: host  speakers: [guest] up to 6  goal: "Find out what the guest eats."  ensure food.words <= 20 }
  task plan -> last: Text { by: planner  goal: "Write the plan."  ensure last.words <= 200 }
  return last
}
test "the turns of the talk, and not only what came of it" {
  run main() as owner
  task greet hands over to guest "What do you eat?" then returns "fish"
  answer greet with provide "Anything but nuts, please" as guest
  task plan returns "Tea at four."
  expect told greet "Welcome."
  expect told plan "What do you eat?"
  expect told plan "Anything but nuts, please"
  expect told plan "fish"
  expect !told plan "is not shown"
  WHO
}
"#
        .replace("NAMES", names)
        .replace(
            "WHO",
            match names {
                "" => "",
                _ => "expect told plan \"guest\"",
            },
        )
    };
    passes(&src(""));
    passes(&src("names"));
}

#[test]
fn a_server_that_says_where_to_sign_in_passes_the_way_out() {
    passes(
        r#"
use roles { member }
policy { egress allow ["mcp.notes.example.com", "login.notes.example.com"] }
tools notes {
  url: "https://mcp.notes.example.com/mcp"
  oauth { account: per person  issuer: discover  client: register }
  tool add_note(title: Text) -> Text once "Writes a note down."
}
main(user: Text) -> Text {
  access { run: [member] }
  connect notes for user "To keep your notes" timeout 2d
  call add_note(title: "x") -> id: Text
  return id
}
test "a note" { run main(user: "u-7") as member  tool add_note returns "n-1"  expect result == "n-1" }
"#,
    );
}

const TALLY: &str = r#"
use roles { owner }
notes tally { last: Text = ""  n: Int = 0 }
lock desk
workflow over(k: Text) -> Text { note tally.last = k  return k }
workflow more(k: Int) -> Int { note tally.n += k  return k }
workflow held(k: Text) -> Text { hold desk { note tally.last = k }  return k }
workflow anyway(k: Text) -> Text { note tally.last = k anyway  return k }
workflow later(k: Text) -> Text { wait 1s  note tally.last = k  return k }
"#;

#[test]
fn a_test_sees_two_branches_that_write_one_note() {
    let clash = "another branch of this run wrote `last` beside this one";
    passes(
        &(TALLY.to_string()
            + r#"
workflow side() -> Text { parallel { run over("x") -> a  run over("y") -> b }  return tally.last }
workflow each() -> Int { all = for k in ["x", "y"] parallel 2 { run over(k) -> r  yield r }  return all.len }
workflow added() -> Int { parallel { run more(1) -> a  run more(2) -> b }  return tally.n }
workflow locked() -> Text { parallel { run held("x") -> a  run held("y") -> b }  return tally.last }
workflow forced() -> Text { parallel { run anyway("x") -> a  run anyway("y") -> b }  return tally.last }
workflow in_turn() -> Text { run over("x") -> a  run over("y") -> b  return tally.last }
workflow one_later() -> Text { parallel { run over("x") -> a } and { wait 1s  run over("y") -> b }  return tally.last }
workflow blind() -> Text { parallel { run over("x") -> a  run later("y") -> b }  return tally.last }
test "side by side" { run side() as owner  expect failed "CLASH" }
test "items of a loop" { run each() as owner  expect failed "CLASH" }
test "added to" { run added() as owner  expect result == 3 }
test "under a lock" { run locked() as owner  expect done }
test "written over" { run forced() as owner  expect done }
test "one after the other" { run in_turn() as owner  expect result == "y" }
test "one that waits, and then reads" { run one_later() as owner  expect result == "y" }
test "one that reads, and then waits" { run blind() as owner  expect failed "CLASH" }
"#
            .replace("CLASH", clash)
            .as_str()),
    );
}

#[test]
fn two_steps_of_a_parallel_do_not_write_one_note() {
    let of = |body: &str| format!("{TALLY}\nmain() -> Text {{ {body}  return tally.last }}");
    let why = "two steps of this `parallel` write the note `tally.last`";
    refused(
        &of(r#"parallel { note tally.last = "x"  note tally.last = "y" }"#),
        why,
    );
    refused(
        &of(
            r#"parallel { let a = "x"  note tally.last = a } and { let b = "y"  note tally.last = b }"#,
        ),
        why,
    );
    for fine in [
        r#"parallel { note tally.n += 1  note tally.n += 2 }"#,
        r#"parallel { note tally.last = "x"  note tally.n = 2 }"#,
        r#"parallel { note tally.last = "x" anyway  note tally.last = "y" anyway }"#,
        r#"parallel { note tally.last = "x"  note tally.last = "y" } and { note tally.n = 2 }"#,
    ] {
        if let Err(e) = Program::parse(&of(fine)) {
            panic!("{fine}\n{}", e.join("\n"));
        }
    }
}

#[test]
fn a_loop_puts_up_with_so_many_and_stops_at_one_more() {
    passes(
        r#"
use roles { owner }
workflow one(n: Int, bad: Int) -> Int { if n <= bad { fail "no {n}" }  return n }
workflow share(all: Int, bad: Int) -> Text {
  done = for n in range(1, all) isolated as lost trip over 20% of all { run one(n, bad) -> x  yield x }
  return "{done.len} {lost.len}"
}
workflow no_loss(all: Int, bad: Int) -> Text {
  done = for n in range(1, all) isolated as lost trip over 0 in all { run one(n, bad) -> x  yield x }
  return "{done.len} {lost.len}"
}
workflow worked_out(all: Int, bad: Int, most: Int) -> Text {
  done = for n in range(1, all) isolated as lost trip over (most) in all or over 90% { run one(n, bad) -> x  yield x }
  return "{done.len} {lost.len}"
}
workflow in_a_row(all: Int, bad: Int) -> Text {
  done = for n in range(1, all) isolated as lost trip over 2 { run one(n, bad) -> x  yield x }
  return "{done.len} {lost.len}"
}
test "as many as it says" { run share(all: 10, bad: 2) as owner  expect result == "8 2" }
test "one more" { run share(all: 10, bad: 3) as owner  expect failed "more than the loop puts up with" }
test "a share that is no whole count" { run share(all: 9, bad: 2) as owner  expect failed "2 of all 9 items failed" }
test "none at all" { run no_loss(all: 3, bad: 0) as owner  expect result == "3 0" }
test "the first" { run no_loss(all: 3, bad: 1) as owner  expect failed "1 item failed" }
test "worked out" { run worked_out(all: 10, bad: 4, most: 4) as owner  expect result == "6 4" }
test "worked out, one more" { run worked_out(all: 10, bad: 5, most: 4) as owner  expect failed "trip over" }
test "two in a row" { run in_a_row(all: 5, bad: 2) as owner  expect result == "3 2" }
test "three in a row" { run in_a_row(all: 5, bad: 3) as owner  expect failed "in a row" }
"#,
    );
    let of = |trip: &str| {
        format!("main(p: Int = 2) -> Int {{ got = for i in range(1, 4) isolated as lost trip {trip} {{ yield i }}  return got.len + lost.len }}")
    };
    refused(&of("over 101%"), "from 0% to 100%");
    refused(&of("p + 1 in all"), "`trip (n + 1) in all`");
    refused(&of("over 3 in all or 5 in all"), "counts the same twice");
    // It is told as it is written, by the formatter as by the plan.
    let src = of("over 20% of all");
    let p = Program::parse(&src).unwrap();
    assert!(leash::format::format(&src)
        .unwrap()
        .contains("trip over 20% of all"));
    drop(p);
}

#[test]
fn an_id_of_chance_alone() {
    let d = folder(
        "ids",
        "main() -> Text { let a = uuid(4)  let b = uuid(4)  let c = uuid(7)  let d = uuid()  return \"{a} {b} {c} {d}\" }\ntest \"the same in every test\" { run main() expect result.len == 147 }\n",
    );
    let said = leash(&d, &RUN, &[]);
    let line = said.lines().find(|l| l.matches('-').count() == 16);
    let ids: Vec<&str> = line
        .unwrap_or_else(|| panic!("{said}"))
        .split(' ')
        .collect();
    let of = |id: &str| {
        (
            id.len(),
            id.as_bytes()[14],
            b"89ab".contains(&id.as_bytes()[19]),
        )
    };
    assert_eq!(of(ids[0]), (36, b'4', true), "{said}");
    assert_eq!(of(ids[2]), (36, b'7', true), "{said}");
    assert_eq!(of(ids[3]), (36, b'7', true), "{said}");
    assert_ne!(ids[0], ids[1]);
    let of = |what: &str| format!("main() -> Text {{ let a = {what}  return \"{{a}}\" }}");
    refused(&of("uuid(5)"), "`uuid(4)` one that is chance alone");
    refused(&of("uuid(\"order\")"), "It takes nothing else");
    refused(&of("uuid(4).first_chars(8)"), "is on the next line");
}

#[test]
fn a_key_is_not_written_into_an_address() {
    let of = |url: &str| {
        format!("api a {{ url: \"{url}\"  tool t() -> Text reads get \"/\" \"x\" }}\nmain() -> Text {{ call t() -> x: Text  return x }}")
    };
    for (url, why) in [
        ("https://ana:word1234@shop.example/v1", "holds a password"),
        (
            "https://shop.example/v1?api_key=word1234",
            "holds a key (`api_key`)",
        ),
        (
            "https://shop.example/v1?a=1&access_token=word1234",
            "holds a key (`access_token`)",
        ),
    ] {
        let said = Program::parse(&of(url)).err().unwrap().join("\n");
        assert!(said.contains(why), "{said}");
        assert!(!said.contains("word1234"), "{said}");
    }
    for fine in [
        "https://shop.example/v1",
        "https://ana@shop.example/v1",
        "https://shop.example/v1?keyed=yes",
    ] {
        if let Err(e) = Program::parse(&of(fine)) {
            assert!(!e.join("\n").contains("a key is never written"), "{e:?}");
        }
    }
}

#[test]
fn what_was_meant_is_said() {
    refused(
        "main() -> Text { try within 1m { yield \"a\" } on fail { skip }  return \"x\" }",
        "this `try` yields a value: give it a name (`name = try ...`)",
    );
    refused(
        "main() -> Int { got: Int = try { yield 1 } on fail { yield 2 }  return got }",
        "`got = try { ... }`",
    );
    refused(
        "main() -> Int { let n = Int.from_json(\"1\")  return n }",
        "`text.to_int`",
    );
    refused(
        "type A { dest_code: Int as \"dest-code\" }\nmain() -> Int { return 1 }",
        "`\"dest-code\": Int`, read as `x.\"dest-code\"`",
    );
    refused(
        "api desk { url: \"https://a.example\"  tool refund(id: Text) -> Text once post \"/r\" \"x\" }\nrule refund for desk.refund { ask owner when id == \"\"  auto otherwise }\nmain() -> Int { return 1 }",
        "stands in the policy",
    );
    refused(
        "workflow told() -> Int { return 1 }\naround call { if true { proceed } }\nmain() -> Int { return 1 }",
        "is said by its `when`",
    );
}

#[test]
fn a_step_of_a_workflow_hangs_under_it_in_a_trace() {
    let d = folder(
        "trace",
        r#"
use roles { owner }
workflow inner() -> Int { let n = 1  wait 1ms  return n }
main() -> Int {
  access { run: [owner] }
  run inner() -> plain
  run inner() -> caught { on fail { skip } }
  all = for i in range(1, 2) { run inner() -> r  yield r }
  return plain + (caught ?? 0) + all.sum
}
"#,
    );
    let args = ["run", ".", "--as", "owner", "--journal", "r.jsonl"];
    let said = leash(&d, &args, &[]);
    let trace: Value = serde_json::from_str(&leash(&d, &["trace", "r.jsonl"], &[]))
        .unwrap_or_else(|e| panic!("{e}\n{said}"));
    let spans = trace["resourceSpans"][0]["scopeSpans"][0]["spans"]
        .as_array()
        .unwrap();
    let name = |id: &Value| {
        let of = spans.iter().find(|s| s["spanId"] == *id);
        of.map_or("", |s| s["name"].as_str().unwrap()).to_string()
    };
    let waits: Vec<String> = (spans.iter())
        .filter(|s| s["name"].as_str().unwrap().contains("wait"))
        .map(|s| name(&s["parentSpanId"]))
        .collect();
    assert_eq!(waits.len(), 4, "{trace:#}");
    assert!(waits.iter().all(|w| w.contains("inner")), "{waits:?}");
}
