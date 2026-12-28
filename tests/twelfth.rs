//! What the twelfth outside check found (compare/published): what a loop, a
//! test, a form or a message did that a reader did not expect. Each is played
//! as it was met.

mod support_port;

use leash::Program;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const BIN: &str = env!("CARGO_BIN_EXE_leash");

fn refused(src: &str, why: &str) {
    let said = match Program::parse(src) {
        Ok(_) => panic!("accepted:\n{src}"),
        Err(e) => e.join("\n"),
    };
    assert!(said.contains(why), "{said}\n--- does not say\n{why}");
}

/// What `leash test` says went wrong with each test of a program.
fn failing(src: &str) -> Vec<String> {
    let p = Program::parse(src).unwrap_or_else(|e| panic!("{}\n{src}", e.join("\n")));
    let all = p.test();
    assert!(!all.is_empty());
    all.iter().map(|r| r.failures.join("\n")).collect()
}

fn folder(name: &str, src: &str) -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!("leash-twelfth-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("main.leash"), src).unwrap();
    d
}

fn leash(dir: &Path, args: &[&str]) -> Output {
    let mut c = Command::new(BIN);
    c.args(args).current_dir(dir).env("K", "k");
    c.env_remove("LEASH_TRACE").stdin(Stdio::null());
    c.output().unwrap()
}

fn said(o: &Output) -> String {
    let both = [&o.stdout[..], &o.stderr[..]].concat();
    String::from_utf8_lossy(&both).to_string()
}

/// The journal of the one run in a folder of runs.
fn journal(dir: &Path) -> PathBuf {
    let all = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path());
    let mut all: Vec<PathBuf> = all
        .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
        .collect();
    all.sort();
    all.pop().expect("a journal")
}

fn events(at: &Path, kind: &str) -> Vec<Value> {
    let text = std::fs::read_to_string(at).unwrap();
    let all = text.lines().map(|l| serde_json::from_str(l).unwrap());
    all.filter(|e: &Value| e["kind"] == kind).collect()
}

#[derive(Clone, Debug)]
struct Asked {
    path: String,
    head: String,
    body: String,
}

struct Service {
    url: String,
    got: Arc<Mutex<Vec<Asked>>>,
}

impl Service {
    fn asked(&self) -> Vec<Asked> {
        self.got.lock().unwrap().clone()
    }
}

/// A service that answers each connection on a thread of its own, so that a
/// slow answer holds up no other. `says` is given how many came before.
fn service(says: impl Fn(usize, &Asked) -> (u16, String) + Send + Sync + 'static) -> Service {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let got = Arc::new(Mutex::new(vec![]));
    let (seen, says) = (got.clone(), Arc::new(says));
    std::thread::spawn(move || {
        for conn in listener.incoming() {
            let mut conn = conn.unwrap();
            let (seen, says) = (seen.clone(), says.clone());
            std::thread::spawn(move || {
                let mut r = BufReader::new(conn.try_clone().unwrap());
                let mut head = String::new();
                while r.read_line(&mut head).unwrap_or(0) > 2 {}
                let len = head.lines().find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    (k.eq_ignore_ascii_case("content-length")).then(|| v.trim().parse().ok())?
                });
                let mut body = vec![0; len.unwrap_or(0)];
                let _ = r.read_exact(&mut body);
                let asked = Asked {
                    path: head.split(' ').nth(1).unwrap_or("").to_string(),
                    head: head.to_lowercase(),
                    body: String::from_utf8_lossy(&body).to_string(),
                };
                let before = {
                    let mut all = seen.lock().unwrap();
                    all.push(asked.clone());
                    all.len() - 1
                };
                let (code, text) = says(before, &asked);
                let _ = write!(
                    conn,
                    "HTTP/1.1 {code} X\r\ncontent-type: application/json\r\nconnection: close\r\n\r\n{text}"
                );
            });
        }
    });
    Service { url, got }
}

fn turn(text: &str) -> String {
    json!({"content": [{"type": "text", "text": text}], "stop_reason": "end_turn",
        "usage": {"input_tokens": 1, "output_tokens": 1}})
    .to_string()
}

// ---- the engine ----

/// A failure that ends a loop ends the items under way: what they would have
/// done next is not done.
#[test]
fn an_item_that_fails_stops_the_others_before_their_next_step() {
    let s = service(|_, a| match a.path.as_str() {
        "/look/1" => (422, "{\"error\":\"no such order\"}".into()),
        "/look/2" => {
            std::thread::sleep(Duration::from_millis(700));
            (200, "\"found\"".into())
        }
        _ => (200, "\"paid\"".into()),
    });
    let src = r#"
use roles { owner }
api shop {
  url: "@"
  tool look(id: Int) -> Text reads get "/look/{id}" "Looks."
  tool pay(id: Int) -> Text once post "/pay" "Pays."
}
workflow main() -> List<Text> {
  paid = for id in [1, 2] parallel 2 {
    call look(id: id) -> there: Text
    call pay(id: id) -> done: Text
    yield done
  }
  return paid
}
"#;
    let dir = folder("loop", &src.replace('@', &s.url));
    let out = leash(&dir, &["run", ".", "--runs", "r"]);
    assert!(!out.status.success(), "{}", said(&out));
    // It failed, for the item's own reason: nobody cancelled it.
    let failed = events(&journal(&dir.join("r")), "run.failed");
    assert_eq!(failed.len(), 1, "{}", said(&out));
    assert!(
        failed[0].to_string().contains("no such order"),
        "{failed:?}"
    );
    std::thread::sleep(Duration::from_millis(300));
    let paid = s.asked().iter().filter(|a| a.path == "/pay").count();
    assert_eq!(paid, 0, "{:?}", s.asked());
}

/// Whose model answered, and how often it was asked again, stands in the
/// journal.
#[test]
fn a_turn_that_was_asked_again_says_so_and_whose_model_it_was() {
    let s = service(|before, _| match before {
        0 => (529, "{}".into()),
        _ => (200, turn("Once upon a time.")),
    });
    let src = r#"
use roles { owner }
agent a { provider: anthropic model: "m" key: K url: "@" }
workflow main() -> Text {
  agent: a
  task tell -> story: Text { prompt: "Tell a story" ensure story.words < 20 on fail { notify owner "no" abort } }
  return story
}
"#;
    let dir = folder("again", &src.replace('@', &s.url));
    let out = leash(&dir, &["run", ".", "--runs", "r"]);
    assert!(out.status.success(), "{}", said(&out));
    let at = journal(&dir.join("r"));
    let turns = events(&at, "agent.turn");
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0]["data"]["resent"]["times"], 2, "{turns:?}");
    assert!(turns[0]["data"]["resent"]["why"]
        .to_string()
        .contains("529"));
    let begun = &events(&at, "task.started")[0]["data"];
    assert_eq!(begun["provider"], "anthropic", "{begun}");
    assert!(said(&out).contains("asked 2 times"), "{}", said(&out));
}

/// An agent behind plain HTTP says what it used beside its text, or in a
/// `usage` of its own.
#[test]
fn an_agent_over_http_says_what_it_used_either_way() {
    for answer in [
        json!({"text": "fine", "input_tokens": 7, "output_tokens": 3}),
        json!({"text": "fine", "usage": {"input_tokens": 7, "output_tokens": 3}}),
    ] {
        let s = service(move |_, _| (200, answer.to_string()));
        let src = r#"
use roles { owner }
agent a { provider: http url: "@" }
workflow main() -> Text {
  agent: a
  task tell -> story: Text { prompt: "Tell" ensure story.words < 20 on fail { notify owner "no" abort } }
  return story
}
"#;
        let dir = folder("http", &src.replace('@', &s.url));
        let out = leash(&dir, &["run", ".", "--runs", "r"]);
        assert!(out.status.success(), "{}", said(&out));
        let turn = &events(&journal(&dir.join("r")), "agent.turn")[0]["data"];
        assert_eq!(turn["input_tokens"], 7, "{turn}");
        assert_eq!(turn["output_tokens"], 3, "{turn}");
    }
}

// ---- forms and files ----

/// `as form` with a file among the inputs: the parts of a form, and each
/// value under the name it would have in the form without one.
#[test]
fn a_form_with_a_file_keeps_the_names_of_its_fields() {
    let s = service(|_, _| (200, "\"kept\"".into()));
    let src = r#"
use roles { owner }
type Who { name: Text, tags: List<Text> }
api shelf {
  url: "@"
  tool keep(file: File, who: Who) -> Text once post "/keep" as form[] "Keeps a file."
}
workflow main() -> Text {
  call keep(file: "note.txt", who: Who { name: "Ana", tags: ["a", "b"] }) -> done: Text
  return done
}
"#;
    let dir = folder("form", &src.replace('@', &s.url));
    std::fs::write(dir.join("note.txt"), "what it says").unwrap();
    let out = leash(&dir, &["run", "."]);
    assert!(out.status.success(), "{}", said(&out));
    let sent = &s.asked()[0];
    assert!(sent.head.contains("multipart/form-data"), "{}", sent.head);
    for part in [
        "name=\"who[name]\"",
        "name=\"who[tags][]\"",
        "filename=\"note.txt\"",
        "what it says",
    ] {
        assert!(sent.body.contains(part), "{part} is not in\n{}", sent.body);
    }
}

#[test]
fn a_file_beside_a_body_of_its_own_has_nowhere_to_go() {
    refused(
        r#"
use roles { owner }
type Note { text: Text }
api shelf {
  url: "https://shelf.example"
  tool keep(file: File, note: Note) -> Text once post "/keep" body note "Keeps a file."
}
workflow main() -> Text { call keep(file: "a.txt", note: Note { text: "x" }) -> d: Text  return d }
"#,
        "the body of the request is `note` alone",
    );
}

// ---- what a program of the machine is told, and tells ----

#[cfg(unix)]
#[test]
fn a_program_is_given_the_paths_of_its_folder_and_heard_when_it_fails() {
    let src = r#"
use roles { owner }
tools cli { allow: [echo, ls] root: "." timeout: 10s }
workflow main(at: Text) -> Text { call echo(args: ["-F", "video=@{at}"]) -> d: Text  return d }
workflow no() -> Text { call ls(args: ["a.mp4", "gone.mp4"]) -> d: Text  return d }
"#;
    let dir = folder("machine", src);
    std::fs::write(dir.join("a.mp4"), "x").unwrap();
    let whole = leash::real::path(&dir).unwrap().join("a.mp4");
    let out = leash(
        &dir,
        &["run", ".", "main", &format!("at={}", whole.display())],
    );
    let result = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(result.contains("-F video=@./a.mp4"), "{}", said(&out));
    // What it printed where answers go is told beside its error.
    let out = said(&leash(&dir, &["run", ".", "no"]));
    assert!(out.contains("it printed: a.mp4"), "{out}");
}

// ---- what a program may say ----

/// One way of an `if` is one of the choices, the other a text written out.
#[test]
fn the_ways_of_an_if_may_be_a_choice_and_a_text() {
    let src = r#"
type State = "queued" | "running" | "done"
type Entry { id: Text, state: State? }
memory entries: Entry by id { keep 7d }
fn next(s: State) -> State = if s == "queued" { "running" } else { s }
fn after(s: State) -> State = match s { "queued" => "running"  "running" => "done"  _ => s }
workflow begin(id: Text) -> Text {
  let a: State = "queued"
  let b: State = if a == "queued" { "running" } else { a }
  remember entries(id) { state: if (entries.state ?? "done") == "queued" { "running" } else { entries.state } }
  return "{b} {next(b)} {after(b)}"
}
test "t" { run begin(id: "x")  expect result == "running running done" }
"#;
    assert_eq!(failing(src), [""]);
    refused(
        &src.replace(
            "fn next(s: State) -> State = if s == \"queued\" { \"running\" }",
            "fn next(s: State) -> State = if s == \"queued\" { \"runnin\" }",
        ),
        "\"runnin\" is not a State",
    );
}

#[test]
fn what_nobody_reads_is_named_alike_however_often() {
    let src = r#"
workflow job(n: Int) -> Int { return n }
workflow main() -> Int {
  run job(n: 1) -> _
  run job(n: 2) -> _
  return 3
}
test "t" { run main()  expect result == 3 }
"#;
    assert_eq!(failing(src), [""]);
}

#[test]
fn a_character_is_written_by_its_number() {
    let src = r#"
main() -> Text { return "caf\u{E9} \u{1F600} \u{7B}x\u{7D}" }
test "t" { run main()  expect result == "café 😀 \{x\}"  expect result.len == 10 }
"#;
    assert_eq!(failing(src), [""]);
    for (bad, why) in [
        ("\\u{}", "between braces"),
        ("\\u00e9", "between braces"),
        ("\\u{110000}", "no character has this number"),
        ("\\u{D800}", "no character has this number"),
        ("\\u{xyz}", "no character has this number"),
    ] {
        refused(&format!("main() -> Text {{ return \"{bad}\" }}"), why);
    }
}

#[test]
fn a_habit_is_met_with_the_form_that_is_written_here() {
    refused(
        "main(n: Int) -> Int { require n > 0 and n < 9 else \"no\"  return n }",
        "joined by `&&`, not `and`",
    );
    let tool = "use roles { owner }\napi a { url: \"https://a.example\"  @ tool t() -> Text once post \"/\" \"T.\" }\n";
    let call = |c: &str| {
        let head = tool.replace('@', "");
        format!("{head}main() -> Int {{ {c}  return 1 }}")
    };
    refused(&call("call t() -> _"), "write `call t(...)` alone");
    refused(&call("call t() -> x"), "`call t(...)` alone");
    let headed = tool.replace('@', "headers { \"Authorization\": \"Token x\" }");
    refused(
        &format!("{headed}main() -> Int {{ call t()  return 1 }}"),
        "header: \"Authorization\"",
    );
}

/// A signal's `where` reads it by the name after `->`, further on.
#[test]
fn a_signal_read_by_another_name_is_told_its_own() {
    refused(
        r#"
use roles { owner }
type Paid { id: Text }
signal paid: Paid
workflow main(id: Text) -> Text {
  wait for signal paid where paid.id == id timeout 1h -> it
  return it?.id ?? "late"
}
"#,
        "`it` here, the name after `->`",
    );
}

/// Every way of a workflow may end in a `fail`: there is nothing to return.
#[test]
fn a_workflow_that_always_fails_returns_nothing() {
    let src = r#"
workflow main(n: Int) -> Int { if n > 1 { fail "too many" } else { fail "too few" } }
test "t" { run main(n: 1)  expect failed "too few" }
"#;
    assert_eq!(failing(src), [""]);
}

#[test]
fn a_program_with_no_main_does_not_guess_which_is_meant() {
    let src = "workflow a() -> Int { return 1 }\nworkflow b() -> Int { return 2 }";
    let dir = folder("which", src);
    let out = leash(&dir, &["run", "."]);
    assert!(!out.status.success());
    let text = said(&out);
    assert!(text.contains("`a`, `b`"), "{text}");
    assert!(said(&leash(&dir, &["run", ".", "b"])).contains('2'));
    let alone = folder("alone", "workflow a() -> Int { return 1 }");
    assert!(leash(&alone, &["run", "."]).status.success());
}

// ---- what a test says ----

#[test]
fn a_test_says_which_agent_was_asked() {
    let src = |last: &str| {
        format!(
            r#"
use roles {{ owner }}
agent quick {{ provider: anthropic  model: "claude-haiku-5-5"  key: K }}
agent slow {{ provider: anthropic  model: "claude-opus-5-6"  key: K }}
workflow main(hard: Bool) -> Text {{
  if hard {{
    task deep -> a: Text {{ by: slow  goal: "Answer"  ensure a.words < 9  on fail {{ notify owner "no"  abort }} }}
    return a
  }}
  task light -> b: Text {{ by: quick  goal: "Answer"  ensure b.words < 9  on fail {{ retry 1  notify owner "no"  abort }} }}
  return b
}}
test "t" {{
  run main(hard: false) as owner
  task light returns "a b c d e f g h i j" then returns "yes"
  expect result == "yes"
  {last}
}}
"#
        )
    };
    for holds in [
        "expect asked quick",
        "expect asked quick 2 times",
        "expect asked quick in light 2 times",
        "expect !asked slow",
        "expect !asked quick in deep",
    ] {
        assert_eq!(failing(&src(holds)), [""], "{holds}");
    }
    let why = failing(&src("expect asked slow")).remove(0);
    assert!(
        why.contains("agent `slow` was never asked") && why.contains("`quick` was"),
        "{why}"
    );
    let why = failing(&src("expect asked quick 1 time")).remove(0);
    assert!(
        why.contains("asked twice") || why.contains("2 times"),
        "{why}"
    );
    refused(&src("expect asked quik"), "no agent `quik`");
    refused(&src("expect asked quick in lite"), "no task `lite`");
}

/// An id that a test gives and no step makes speaks of another way through
/// the program.
#[test]
fn an_id_that_no_step_made_is_a_mistake_of_the_test() {
    let src = |early: bool, ids: &str| {
        format!(
            r#"
workflow main(early: Bool) -> Text {{
  if early {{ return "early" }}
  let id = uuid()
  return id
}}
test "t" {{ run main(early: {early})  given id = {ids}  expect done }}
"#
        )
    };
    assert_eq!(failing(&src(false, "\"x\"")), [""]);
    let why = failing(&src(true, "\"x\"")).remove(0);
    assert!(why.contains("`given id` was never used"), "{why}");
    let why = failing(&src(false, "[\"x\", \"y\"]")).remove(0);
    assert!(why.contains("says 2 of them, and this run made 1"), "{why}");
}

/// A call that has gone out is one that was made, answered or not.
#[test]
fn a_call_whose_answer_is_still_to_come_has_been_made() {
    let src = r#"
use roles { owner }
api worker { url: "https://worker.example"  tool process(item: Text) -> Text once post "/process" "Processes." }
workflow main(items: List<Text>) -> List<Text> {
  results = for item in items parallel 9 {
    call process(item: item) -> out: Text
    yield out
  }
  return results
}
test "two are out" {
  run main(items: ["a", "b"]) as owner
  tool process when item == "a" takes 9s returns "A"
  tool process when item == "b" takes 5s returns "B"
  expect waiting
  expect called process 2 times
  expect called process(item: "a")
  expect event tool.called 2 times
}
test "and are counted once" {
  run main(items: ["a", "b"]) as owner
  tool process when item == "a" takes 9s returns "A"
  tool process when item == "b" takes 5s returns "B"
  later 9s
  expect result == ["A", "B"]
  expect called process 2 times
}
"#;
    assert_eq!(failing(src), ["", ""]);
}

/// What was remembered last is recalled first, in a test as anywhere.
#[test]
fn what_a_test_kept_last_is_recalled_first() {
    let src = r#"
type Note { id: Text, n: Int? }
memory notes: Note by id { keep 7d }
workflow main() -> List<Int> {
  recall notes top 9 -> all
  return all.map(n => n.n ?? 0)
}
test "t" {
  given notes("a") = { id: "a", n: 1 }
  given notes("b") = { id: "b", n: 2 }
  given notes("c") = { id: "c", n: 3 }
  run main()
  expect result == [3, 2, 1]
}
"#;
    assert_eq!(failing(src), [""]);
}

/// A signal that nobody takes is kept for seven days, in a test as on a
/// server.
#[test]
fn a_signal_nobody_took_is_gone_after_a_week() {
    let src = |days: u32| {
        format!(
            r#"
use roles {{ owner }}
type Paid {{ id: Text }}
signal paid: Paid
workflow main() -> Text {{
  wait {days}d
  wait for signal paid timeout 1h -> it
  return it?.id ?? "late"
}}
test "t" {{
  run main() as owner
  signal paid(Paid {{ id: "x" }})
  later {days}d
  expect result == "x"
}}
"#
        )
    };
    assert_eq!(failing(&src(6)), [""]);
    let why = failing(&src(8)).remove(0);
    assert!(why.contains("a signal `paid` was let go of"), "{why}");
}

/// What a test says is that word, whatever this machine holds under a key's
/// name.
#[test]
fn a_key_of_this_machine_is_no_word_of_a_test() {
    let src = r#"
use roles { owner }
workflow main(said: Text) -> Text { return said.upper }
test "t" { run main(said: "sesame-open-9000") as owner  expect result == "SESAME-OPEN-9000" }
test "f" { run main(said: "sesame-open-9000") as owner  expect result == "sesame-open-9000" }
"#;
    let dir = folder("keys", src);
    let mut c = Command::new(BIN);
    c.args(["test", "."]).current_dir(&dir);
    let out = said(&c.env("SOME_API_KEY", "sesame-open-9000").output().unwrap());
    assert!(out.contains("ok    t"), "{out}");
    assert!(out.contains("FAIL  f"), "{out}");
    // And the key itself is not printed.
    assert!(!out.contains("sesame-open-9000\""), "{out}");
}

/// What a `when` compares an input with, the call may have left out.
#[test]
fn an_input_that_was_left_out_is_none_to_a_when() {
    let src = r#"
use roles { owner }
api web { url: "https://web.example"  tool find(q: Text, topic: Text?) -> Text reads get "/find" "Finds." }
workflow main() -> Text {
  call find(q: "a", topic: none) -> x: Text
  call find(q: "a", topic: "news") -> y: Text
  return x + y
}
test "t" {
  run main() as owner
  tool find when topic == "news" returns "N"
  tool find when topic != "news" returns "-"
  expect result == "-N"
}
"#;
    assert_eq!(failing(src), [""]);
}

// ---- a recorded run, written as a test ----

/// Runs a program, and writes the run it left as a test of it.
fn written(name: &str, src: &str, args: &[&str]) -> String {
    let dir = folder(name, src);
    leash(&dir, &[&["run", ".", "--runs", "r"], args].concat());
    let at = journal(&dir.join("r"));
    let out = leash(&dir, &["test", ".", "--from", at.to_str().unwrap()]);
    let text = said(&out);
    assert!(out.status.success(), "{text}");
    assert!(text.contains("it passes"), "{text}");
    text
}

#[test]
fn a_run_that_recalled_and_began_another_is_written_as_a_test() {
    let src = r#"
use roles { owner }
type Note { id: Text, n: Int? }
memory notes: Note by id { keep 7d }
workflow job(who: Text) -> Text { one per who  wait 20s  return "over" }
workflow main() -> Int {
  remember notes("a") { n: 1 }
  remember notes("b") { n: 2 }
  recall notes top 9 -> all
  spawn job(who: "ana") -> id
  let s = job.status("ana")
  return if s.alive { all.len } else { 0 }
}
"#;
    let text = written("recalled", src, &[]);
    // It began that run itself: it was not there before.
    assert!(!text.contains("given job"), "{text}");
    assert!(text.contains("expect begun job"), "{text}");
    // Seen to end, how it ended is said.
    let src = r#"
use roles { owner }
workflow job(who: Text) -> Text { one per who  wait 1s  return "over" }
workflow main() -> Text {
  spawn job(who: "ana") -> id
  repeat up to 90 until !s.alive untold {
    let s = job.status("ana")
    if s.alive { wait 1s }
  }
  let e = job.status("ana")
  return e.result ?? ""
}
"#;
    let text = written("seen", src, &["main"]);
    assert!(text.contains("given job(\"ana\") done"), "{text}");
}

/// A run that was told to stop while its model wrote.
#[test]
fn a_run_stopped_in_the_middle_of_an_answer_is_written_as_a_test() {
    let s = service(|_, _| {
        std::thread::sleep(Duration::from_secs(20));
        (200, turn("Once upon a time."))
    });
    let src = r#"
use roles { owner }
agent a { provider: anthropic model: "m" key: K url: "@" }
workflow main() -> Text {
  agent: a
  task tell -> story: Text { prompt: "Tell a story" ensure story.words < 20 on fail { notify owner "no" abort } }
  return story
}
"#;
    let dir = folder("midway", &src.replace('@', &s.url));
    let mut run = Command::new(BIN);
    run.args(["run", ".", "--runs", "r"]).current_dir(&dir);
    run.env("K", "k").stdin(Stdio::null());
    let mut run = run
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    for _ in 0..400 {
        if !s.asked().is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let at = journal(&dir.join("r"));
    let at = at.to_str().unwrap();
    let out = leash(
        &dir,
        &["cancel", ".", at, "--as", "owner", "--reason", "enough"],
    );
    assert!(out.status.success(), "{}", said(&out));
    run.wait().unwrap();
    let out = leash(&dir, &["test", ".", "--from", at]);
    let text = said(&out);
    assert!(out.status.success(), "{text}");
    assert!(text.contains("cancel as owner \"enough\""), "{text}");
}

// ---- served ----

struct Served(Child, String);

impl Drop for Served {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn serve(dir: &Path) -> Served {
    let port = support_port::free_port();
    let child = Command::new(BIN)
        .args(["serve", ".", "--port", &port.to_string(), "--runs", "runs"])
        .current_dir(dir)
        .env("K", "k")
        .env("DOOR_KEY", "the-key-of-the-door")
        .env("LEASH_TOKENS", "an-owners-token=owner")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    for _ in 0..400 {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    Served(child, format!("http://127.0.0.1:{port}"))
}

fn send(method: &str, url: &str, heads: &[(&str, &str)], body: &str) -> (u16, String) {
    let mut req = ureq::request(method, url);
    for (k, v) in heads {
        req = req.set(k, v);
    }
    match req.send_string(body) {
        Ok(r) | Err(ureq::Error::Status(_, r)) => (r.status(), r.into_string().unwrap_or_default()),
        Err(e) => panic!("{url}: {e}"),
    }
}

const DOORS: &str = r#"
use roles { visitor, owner }
type Order { id: Text, count: Int }
workflow order(body: Order) -> Text {
  route post "/orders" as visitor { open: yes  body: body }
  return body.id
}
workflow greet(who: Text) -> Text {
  expose "/greet" as visitor { key: DOOR_KEY }
  return "Hi {who}"
}
"#;

#[test]
fn a_door_says_what_was_wrong_with_what_it_was_sent() {
    let dir = folder("doors", DOORS);
    let s = serve(&dir);
    // What `curl -d` sends when nothing says what it is: JSON is read as
    // JSON all the same, and what is nearly that is told what it was read as.
    let form = [("content-type", "application/x-www-form-urlencoded")];
    let (code, text) = send(
        "POST",
        &format!("{}/orders", s.1),
        &form,
        "{'id': 'a', 'count': 1}",
    );
    assert_eq!(code, 400, "{text}");
    assert!(
        text.contains("read as a form") && text.contains("application/json"),
        "{text}"
    );
    let (_, text) = send("POST", &format!("{}/greet", s.1), &[], "{\"who\":\"Bo\"}");
    assert!(text.contains("takes a bearer token"), "{text}");
    let wrong = [("authorization", "Bearer another")];
    let (code, text) = send(
        "POST",
        &format!("{}/greet", s.1),
        &wrong,
        "{\"who\":\"Bo\"}",
    );
    assert_eq!(code, 401);
    assert!(text.contains("another bearer token than the one"), "{text}");
}

// ---- what a run, and its trace, say of themselves ----

fn attributes(span: &Value) -> Vec<(String, String)> {
    let all = span["attributes"].as_array().unwrap();
    all.iter()
        .map(|a| {
            let v = &a["value"];
            let v = (v.as_object().unwrap().values().next()).unwrap();
            (
                a["key"].as_str().unwrap().to_string(),
                v.as_str().map_or(v.to_string(), String::from),
            )
        })
        .collect()
}

/// A trace names the provider and says that a turn was asked again; a task
/// with `trace: no` is not in it, nor is what it did, and is in the journal.
#[test]
fn a_task_may_be_left_out_of_the_trace() {
    let s = service(|before, _| match before {
        0 => (529, "{}".into()),
        _ => (200, turn("Once upon a time.")),
    });
    let src = r#"
use roles { owner }
agent a { provider: anthropic model: "m" key: K url: "@" }
workflow main() -> Text {
  agent: a
  task tell -> story: Text { prompt: "Tell a story" ensure story.words < 20 on fail { notify owner "no" abort } }
  task hush -> secret: Text { trace: no prompt: "Tell nobody" ensure secret.words < 20 on fail { notify owner "no" abort } }
  return "{story} {secret}"
}
"#;
    let dir = folder("untraced", &src.replace('@', &s.url));
    let out = leash(&dir, &["run", ".", "--runs", "r"]);
    assert!(out.status.success(), "{}", said(&out));
    let at = journal(&dir.join("r"));
    assert_eq!(events(&at, "task.started").len(), 2);
    let trace = leash::trace::otlp_with(
        &leash::trace::read(at.to_str().unwrap()).unwrap(),
        "t",
        true,
    )
    .unwrap();
    let spans = trace["resourceSpans"][0]["scopeSpans"][0]["spans"]
        .as_array()
        .unwrap();
    let named = |what: &str| {
        spans
            .iter()
            .filter(|s| s["name"].as_str().unwrap().starts_with(what))
            .collect::<Vec<_>>()
    };
    assert_eq!(named("invoke_agent").len(), 1, "{trace}");
    assert_eq!(named("attempt").len(), 1, "{trace}");
    let chats = named("chat");
    assert_eq!(chats.len(), 1, "{trace}");
    assert!(!trace.to_string().contains("Tell nobody"), "{trace}");
    assert!(!trace.to_string().contains("hush"), "{trace}");
    let of = attributes(chats[0]);
    let has = |k: &str| of.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    assert_eq!(has("gen_ai.provider.name"), Some("anthropic"), "{of:?}");
    assert_eq!(has("leash.tries"), Some("2"), "{of:?}");
    assert!(has("leash.tried_again_for").unwrap().contains("529"));
    refused(
        &src.replace("trace: no", "trace: yes")
            .replace('@', "http://127.0.0.1:9"),
        "`trace: no` leaves a task out",
    );
}

/// `run_version()` is the plan the run is of: the one on its journal.
#[test]
fn a_run_reads_which_version_of_its_program_it_is_of() {
    let src = r#"
use roles { owner }
workflow main() -> Text {
  let v = run_version()
  return v
}
test "said" { run main() as owner given v = "v7" expect result == "v7" }
test "its own" { run main() as owner expect result.len > 20 }
"#;
    assert_eq!(failing(src), ["", ""]);
    let dir = folder("version", src);
    let out = leash(&dir, &["run", ".", "--runs", "r", "--quiet", "yes"]);
    let at = journal(&dir.join("r"));
    let first = &events(&at, "run.started")[0];
    assert_eq!(said(&out).trim(), first["plan"].as_str().unwrap());
}

/// A record of a memory holds a long message and its answer.
#[test]
fn a_memory_holds_a_long_message() {
    let src = r#"
use roles { owner }
type Said { id: Text words: Text untrusted }
memory said: Said by id { keep 30d }
workflow main(words: Text untrusted) -> Int {
  remember said("k") { words: words }
  recall said("k") -> s
  return s?.words?.len ?? 0
}
"#;
    let dir = folder("long", src);
    std::fs::write(dir.join("long.txt"), "x".repeat(400_000)).unwrap();
    std::fs::write(dir.join("longer.txt"), "x".repeat(600_000)).unwrap();
    let run = |file: &str| {
        let words = format!("words=@{file}");
        leash(&dir, &["run", ".", &words, "--quiet", "yes"])
    };
    let long = run("long.txt");
    assert_eq!(said(&long).trim(), "400000");
    let longer = run("longer.txt");
    assert!(!longer.status.success());
    assert!(
        said(&longer).contains("more than 512 KB"),
        "{}",
        said(&longer)
    );
}

/// Of a workflow that is `one per` something, a list of runs says which one
/// each is.
#[test]
fn a_list_of_runs_says_which_one_each_is() {
    let src = r#"
use roles { owner, clerk }
workflow account(user: Text) -> Text {
  one per user
  shows Int
  access { run: [owner] }
  show 7
  wait 2h
  return user
}
"#;
    let dir = folder("listed", src);
    let s = serve(&dir);
    let owner = [("authorization", "Bearer an-owners-token")];
    let begin = r#"{"workflow": "account", "inputs": {"user": "ana"}, "as": "owner"}"#;
    let (code, text) = send("POST", &format!("{}/runs", s.1), &owner, begin);
    assert_eq!(code, 201, "{text}");
    let mut seen = Value::Null;
    for _ in 0..200 {
        let got = ureq::get(&format!("{}/runs", s.1))
            .set("authorization", "Bearer an-owners-token")
            .call()
            .unwrap();
        let all: Value = serde_json::from_str(&got.into_string().unwrap()).unwrap();
        seen = all["runs"][0].clone();
        if seen["shown"] == 7 {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(seen["shown"], 7, "{seen}");
    assert_eq!(seen["of"], "ana", "{seen}");
    let list = said(&leash(&dir, &["runs", "runs"]));
    assert!(list.contains("account(\"ana\")"), "{list}");
}
