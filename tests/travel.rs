//! Going back in a run, on the command line and over HTTP: to before a step,
//! with a step's result or an input changed; what came before is kept, what
//! comes after is played again. The programs are those of LangGraph's page on
//! time travel.

mod support_port;

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

const JOKES: &str = r#"
use roles { owner, clerk, guest }

api pub {
  url: PUB_URL
  tool topic() -> Text          get "/topic"        "Something small."
  tool joke(about: Text) -> Text get "/joke"         "A joke."
}

workflow jokes() -> Text {
  access { run: [clerk, owner]  decide: [owner]  watch: [owner, clerk] }
  on fail { notify owner "no joke"  abort }
  call topic() -> topic: Text
  call joke(about: topic) -> joke: Text
  return joke
}

workflow profile(start: Text = "original") -> List<Text> {
  access { run: [owner]  decide: [owner] }
  ask owner -> name: Text { label: "What is your name?" }
  ask owner -> age: Int { label: "How old are you?" }
  return [start, "name:{name}", "age:{age}", "Done"]
}

workflow desk(user: Text) -> Text {
  one per user
  access { run: [owner]  decide: [owner] }
  ask owner -> said: Text { label: "What of them?"  show: user }
  return said
}
"#;

struct Served {
    child: Child,
    port: u16,
}

impl Drop for Served {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn folder(name: &str, src: &str) -> PathBuf {
    let dir = std::env::temp_dir()
        .join(format!("leash-travel-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("app")).unwrap();
    std::fs::write(dir.join("app/main.leash"), src).unwrap();
    dir.join("app")
}

fn serve_with(name: &str, src: &str, env: &[(&str, &str)]) -> Served {
    let dir = folder(name, src);
    let port = support_port::free_port();
    let child = Command::new(env!("CARGO_BIN_EXE_leash"))
        .arg("serve")
        .arg(&dir)
        .args(["--port", &port.to_string(), "--runs"])
        .arg(dir.join("runs"))
        .env_remove("LEASH_TOKEN")
        .env_remove("LEASH_PUBLIC_URL")
        .env("MODEL_KEY", "k")
        .envs(env.iter().copied())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let s = Served { child, port };
    for _ in 0..400 {
        if ureq::get(&s.at("/health")).call().is_ok() {
            return s;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("the server never listened");
}

impl Served {
    fn at(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }
    fn post(&self, path: &str, body: Value) -> (u16, Value) {
        self.post_with(path, body, &[])
    }
    fn post_with(&self, path: &str, body: Value, headers: &[(&str, &str)]) -> (u16, Value) {
        let mut r = ureq::post(&self.at(path)).set("content-type", "application/json");
        for (k, v) in headers {
            r = r.set(k, v);
        }
        match r.send_string(&body.to_string()) {
            Ok(r) => (r.status(), read(r)),
            Err(ureq::Error::Status(code, r)) => (code, read(r)),
            Err(e) => panic!("{path}: {e}"),
        }
    }
    fn get(&self, path: &str) -> (u16, String, Vec<u8>) {
        let r = match ureq::get(&self.at(path)).call() {
            Ok(r) | Err(ureq::Error::Status(_, r)) => r,
            Err(e) => panic!("{path}: {e}"),
        };
        let (code, kind) = (r.status(), r.content_type().to_string());
        let mut bytes = vec![];
        r.into_reader().read_to_end(&mut bytes).unwrap();
        (code, kind, bytes)
    }
    /// The run once it rests: waiting for a person, or ended.
    fn rest(&self, id: &str) -> Value {
        for _ in 0..400 {
            let (_, _, body) = self.get(&format!("/runs/{id}?as=owner"));
            let v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            if ["done", "failed", "waiting"]
                .iter()
                .any(|s| v["state"] == *s)
            {
                return v;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        panic!("run {id} never came to rest");
    }
    fn begin(&self, workflow: &str, inputs: Value) -> String {
        let body = json!({"workflow": workflow, "inputs": inputs, "as": "owner"});
        let (code, v) = self.post("/runs", body);
        assert_eq!(code, 201, "{v}");
        v["id"].as_str().unwrap().to_string()
    }
    fn answer(&self, id: &str, asks: &str, value: Value) {
        let asked = self.rest(id);
        let ask = &asked["pending"][0];
        assert_eq!(ask["message"], json!(asks), "{asked}");
        let body = json!({"ask": ask["id"], "answer": "provide", "value": value, "as": "owner"});
        let (code, v) = self.post(&format!("/runs/{id}/answers"), body);
        assert_eq!(code, 200, "{v}");
    }
    fn fork(&self, id: &str, body: Value) -> (u16, Value) {
        self.post(&format!("/runs/{id}/fork"), body)
    }
    fn forked(&self, id: &str, body: Value) -> String {
        let (code, v) = self.fork(id, body);
        assert_eq!(code, 201, "{v}");
        v["id"].as_str().unwrap().to_string()
    }
}

fn read(r: ureq::Response) -> Value {
    serde_json::from_str(&r.into_string().unwrap()).unwrap_or(Value::Null)
}

/// A pub: a topic, and jokes that are numbered as they are told.
fn house() -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let mut told = 0;
        for mut stream in listener.incoming().flatten() {
            let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
            let first = lines.next().unwrap().unwrap();
            for line in lines.map_while(Result::ok) {
                if line.is_empty() {
                    break;
                }
            }
            let path = first.split(' ').nth(1).unwrap_or("");
            let said = match path.split_once("about=") {
                None => "socks".to_string(),
                Some((_, about)) => {
                    told += 1;
                    format!("joke {told} about {about}")
                }
            };
            let body = json!(said).to_string();
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    url
}

#[test]
fn a_run_goes_back_over_http() {
    let url = house();
    let s = serve_with("http", JOKES, &[("PUB_URL", &url)]);
    let first = s.begin("jokes", json!({}));
    assert_eq!(s.rest(&first)["output"], "joke 1 about socks");
    // Its history names the steps one can go back to.
    let (code, _, body) = s.get(&format!("/runs/{first}/history?as=owner"));
    let points: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(code, 200, "{points}");
    let steps: Vec<&str> = points["points"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["kind"] == "call.done")
        .map(|p| p["step"].as_str().unwrap())
        .collect();
    assert_eq!(steps, ["topic", "joke"]);
    assert_eq!(s.get(&format!("/runs/{first}/history?as=guest")).0, 403);

    // Replayed from before the joke: the topic is kept, the joke told again.
    let again = s.forked(&first, json!({"before": "joke", "as": "clerk"}));
    let run = s.rest(&again);
    assert_eq!(run["output"], "joke 2 about socks", "{run}");
    assert_eq!(run["id"], json!(again));
    // Forked with another topic.
    let other = s.forked(&first, json!({"set": {"topic": "chickens"}, "as": "owner"}));
    assert_eq!(s.rest(&other)["output"], "joke 3 about chickens");
    // Given what a step had not given there, the run goes on past it: no
    // topic is asked for.
    let past = s.forked(
        &first,
        json!({"before": "topic", "set": {"topic": "ducks"}, "as": "owner"}),
    );
    assert_eq!(s.rest(&past)["output"], "joke 4 about ducks");
    // The run it came from is as it was.
    assert_eq!(s.rest(&first)["output"], "joke 1 about socks");

    // Who may: whoever runs it, and with a change, whoever decides in it.
    for (body, code, why) in [
        (
            json!({"before": "joke", "as": "guest"}),
            403,
            "may not go back",
        ),
        (
            json!({"set": {"topic": "x"}, "as": "clerk"}),
            403,
            "with something changed",
        ),
        (json!({"as": "owner"}), 400, "where to go back to"),
        (
            json!({"before": "nope", "as": "owner"}),
            400,
            "no step nope",
        ),
        (
            json!({"before": "joke", "at": 2, "as": "owner"}),
            400,
            "not both",
        ),
        (
            json!({"at": "two", "as": "owner"}),
            400,
            "the number of an event",
        ),
        (
            json!({"set": {"topic": 3}, "as": "owner"}),
            400,
            "hands in a Text",
        ),
        (
            json!({"set": {"nope": 3}, "as": "owner"}),
            400,
            "has no such input",
        ),
        (
            json!({"before": "topic", "set": {"topic": 7}, "as": "owner"}),
            400,
            "hands in a Text",
        ),
    ] {
        let (got, v) = s.fork(&first, body.clone());
        assert_eq!(got, code, "{body}: {v}");
        assert!(v["error"].as_str().unwrap().contains(why), "{body}: {v}");
    }
    assert_eq!(
        s.fork("nope", json!({"before": "joke", "as": "owner"})).0,
        404
    );
}

#[test]
fn questions_are_asked_again_from_where_it_goes_back() {
    let s = serve_with("asks", JOKES, &[("PUB_URL", "http://127.0.0.1:9")]);
    let first = s.begin("profile", json!({}));
    s.answer(&first, "What is your name?", json!("Alice"));
    s.answer(&first, "How old are you?", json!(30));
    assert_eq!(
        s.rest(&first)["output"],
        json!(["original", "name:Alice", "age:30", "Done"])
    );
    // From between the two: the name is kept, the age asked again; and the
    // input is another from here on.
    let body = json!({"before": "age", "set": {"start": "modified"}, "as": "owner"});
    let between = s.forked(&first, body);
    s.answer(&between, "How old are you?", json!(31));
    assert_eq!(
        s.rest(&between)["output"],
        json!(["modified", "name:Alice", "age:31", "Done"])
    );
    // With only an input changed, all is played anew.
    let anew = s.forked(&first, json!({"set": {"start": "forked"}, "as": "owner"}));
    s.answer(&anew, "What is your name?", json!("Bob"));
    s.answer(&anew, "How old are you?", json!(5));
    assert_eq!(
        s.rest(&anew)["output"],
        json!(["forked", "name:Bob", "age:5", "Done"])
    );
    // What a person said is not rewritten.
    let (code, v) = s.fork(&first, json!({"set": {"name": "Eve"}, "as": "owner"}));
    assert_eq!(code, 400);
    assert!(
        v["error"].as_str().unwrap().contains("--before name"),
        "{v}"
    );
}

#[test]
fn what_is_one_per_something_stays_one() {
    let s = serve_with("one", JOKES, &[("PUB_URL", "http://127.0.0.1:9")]);
    let ana = s.begin("desk", json!({"user": "ana"}));
    s.rest(&ana);
    let (code, v) = s.fork(&ana, json!({"before": "said", "as": "owner"}));
    assert_eq!(code, 409, "{v}");
    s.answer(&ana, "What of them?", json!("fine"));
    assert_eq!(s.rest(&ana)["output"], "fine");
    let again = s.forked(&ana, json!({"before": "said", "as": "owner"}));
    s.answer(&again, "What of them?", json!("better"));
    assert_eq!(s.rest(&again)["output"], "better");
}

#[test]
fn the_command_line_goes_back_too() {
    let dir = folder("cli", JOKES);
    let leash = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_leash"))
            .args(args)
            .current_dir(&dir)
            .env("PUB_URL", house())
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr)
    };
    leash(&["run", ".", "jokes", "--as", "owner", "--journal", "a.jsonl"]);
    let said = leash(&[
        "fork",
        ".",
        "a.jsonl",
        "--to",
        "b.jsonl",
        "--set",
        "topic=ducks",
    ]);
    assert!(said.contains("was socks"), "{said}");
    let said = leash(&["run", ".", "jokes", "--as", "owner", "--journal", "b.jsonl"]);
    assert!(said.contains("about ducks"), "{said}");
    let said = leash(&[
        "fork", ".", "a.jsonl", "--to", "c.jsonl", "--before", "joke",
    ]);
    assert!(said.contains("c.jsonl: a new run"), "{said}");
}

const FORM: &str = r#"
use roles { owner }

workflow form(value: List<Text> = []) -> List<Text> {
  ask owner -> name: Text { label: "What is your name?" }
  let named = value + ["name:{name}"]
  ask owner -> age: Text { label: "How old are you?" }
  let aged = named + ["age:{age}"]
  all = for n in [1, 2] {
    let twice = n * 2
    ask owner -> sure: Text { label: "Sure?" }
    yield "{twice}:{sure}"
  }
  return aged + all
}

workflow outer(value: List<Text> = []) -> List<Text> {
  run form(value) -> inner
  return inner + ["outer"]
}
"#;

/// What a workflow gathers in a `let` is changed as a step's result is: the
/// run goes on from the point that is named, with the new value.
#[test]
fn a_let_is_given_another_value() {
    let s = serve_with("lets", FORM, &[]);
    let id = s.begin("outer", json!({"value": ["first"]}));
    s.answer(&id, "What is your name?", json!("Ada"));
    s.answer(&id, "How old are you?", json!("36"));
    s.answer(&id, "Sure?", json!("yes"));
    s.answer(&id, "Sure?", json!("no"));
    assert_eq!(
        s.rest(&id)["output"],
        json!(["first", "name:Ada", "age:36", "2:yes", "4:no", "outer"])
    );
    let fork = |b: Value| s.fork(&id, b).1;

    // Before the second question, with one more line gathered.
    let named = json!(["first", "name:Ada", "city:Paris"]);
    let new = fork(json!({"before": "age", "set": {"named": named}, "as": "owner"}));
    let changed = json!([{"step": "named", "was": null}]);
    assert_eq!(new["changed"], changed, "{new}");
    let on = new["id"].as_str().unwrap().to_string();
    s.answer(&on, "How old are you?", json!("37"));
    s.answer(&on, "Sure?", json!("yes"));
    // One of a loop's, by its number: a fork of the fork, which keeps what
    // the first one set.
    let b = json!({"before": "sure[1]", "set": {"twice[1]": 40}, "as": "owner"});
    s.answer(&on, "Sure?", json!("no"));
    s.rest(&on);
    let third = s.forked(&on, b);
    s.answer(&third, "Sure?", json!("maybe"));
    assert_eq!(
        s.rest(&third)["output"],
        json!([
            "first",
            "name:Ada",
            "city:Paris",
            "age:37",
            "2:yes",
            "40:maybe",
            "outer"
        ])
    );
    // The run they came from is as it was.
    assert_eq!(s.rest(&id)["output"][2], "age:36");

    for (b, why) in [
        (
            json!({"set": {"named": ["x"]}}),
            "say where the run goes on from too",
        ),
        (
            json!({"before": "age", "set": {"named": "x"}}),
            "`named` is a List<Text>",
        ),
        (
            json!({"before": "age", "set": {"twice": 3}}),
            "worked out in a loop",
        ),
        (
            json!({"before": "age", "set": {"named[1]": ["x"]}}),
            "not in a loop",
        ),
        (
            json!({"before": "age", "set": {"outer/named": ["x"]}}),
            "no step outer/named",
        ),
        (
            json!({"before": "age", "set": {"nam": ["x"]}}),
            "no step nam",
        ),
    ] {
        let mut b = b;
        b["as"] = json!("owner");
        let said = fork(b);
        let said = said["error"].as_str().unwrap_or("").to_string();
        assert!(said.contains(why), "{said}\n(wanted: {why})");
    }
}

/// A step is named by what its result is called too, and what a `run` handed
/// in is changed like the result of a task: its own steps stay as played.
#[test]
fn a_fork_names_a_step_by_its_result() {
    let src = r#"
workflow told(about: Text) -> Text {
  say "telling of {about}"
  return "a joke about {about}"
}
main() -> Text {
  run told("a") -> one
  run told("b") -> two
  return "{one}, {two}"
}
test "before the first" {
  run main()
  expect result == "a joke about a, a joke about b"
  fork before one
  expect said "telling of a"
  expect said "telling of b"
}
test "before the second" {
  run main()
  expect result == "a joke about a, a joke about b"
  fork before two
  expect said "telling of b"
}
test "another result for either" {
  run main()
  expect result == "a joke about a, a joke about b"
  fork with one = "1"
  expect result == "1, a joke about b"
  fork before two
  expect result == "1, a joke about b"
  fork with two = "2"
  expect result == "1, 2"
}"#;
    let program = leash::Program::parse(src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    for r in program.test() {
        assert!(r.failures.is_empty(), "{}: {:?}", r.name, r.failures);
    }
}

/// What was done beside the step stands, also where all of it is inside a
/// branch with a name, whose steps have its number in their addresses.
#[test]
fn a_fork_keeps_what_was_done_beside_the_step_in_a_branch() {
    let src = r#"
use roles { owner }
tools t {
  url: "https://t.example"
  tool pay(id: Text) -> Text acts "Pays."
}
workflow plain() -> Text {
  all = for id in ["a", "b", "c"] parallel 3 { call pay(id: id) -> paid: Text  yield paid }
  return all.join(",")
}
workflow named() -> Text {
  parallel work {
    all = for id in ["a", "b", "c"] parallel 3 { call pay(id: id) -> paid: Text  yield paid }
  } and other { wait 1s }
  return all.join(",")
}
workflow rounds() -> Text {
  parallel work {
    all = for n in [1, 2] {
      two = for id in ["a", "b"] parallel 2 { call pay(id: "{id}{n}") -> paid: Text  yield paid }
      yield two.join("")
    }
  } and other { wait 1s }
  return all.join(",")
}
workflow inner() -> Text {
  parallel work {
    parallel one { call pay(id: "a") -> a: Text } and two { call pay(id: "b") -> b: Text }
  } and other { wait 1s }
  return "{a},{b}"
}
test "plain" { run plain() as owner tool pay returns "P" fork before "paid[1]" tool pay returns "Q" expect result == "P,Q,P" }
test "named" { run named() as owner tool pay returns "P" fork before "paid[0][1]" tool pay returns "Q" expect result == "P,Q,P" }
test "first round" { run rounds() as owner tool pay returns "P" fork before "paid[0][0][1]" tool pay returns "Q" expect result == "PQ,QQ" }
test "second round" { run rounds() as owner tool pay returns "P" fork before "paid[0][1][0]" tool pay returns "Q" expect result == "PP,QP" }
test "inner" { run inner() as owner tool pay returns "P" fork before "a" tool pay returns "Q" expect result == "Q,P" }
"#;
    let program = leash::Program::parse(src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    for r in program.test() {
        assert!(r.failures.is_empty(), "{}: {:?}", r.name, r.failures);
    }
}

/// What a `run` is given in a fork is held to what it hands in.
#[test]
fn a_run_is_given_a_result_of_its_type_only() {
    let src = r#"
workflow count() -> Int { return 1 }
main() -> Int { run count() -> n  return n + 1 }
test "a text" {
  run main()
  expect result == 2
  fork with n = "x"
  expect result == 2
}"#;
    let said = match leash::Program::parse(src) {
        Err(e) => e.join("\n"),
        Ok(p) => format!("{:?}", p.test()[0].failures),
    };
    assert!(said.contains("Int"), "{said}");
}

/// A step that had not ended is given its result, and the new run goes on
/// past it: a task, a `run`, one in a loop, one the run never came to.
#[test]
fn a_fork_goes_past_a_step_that_did_not_end() {
    let src = r#"
use roles { owner }
agent writer { provider: http  url: "http://127.0.0.1:9" }
workflow research(about: Text) -> Text {
  on fail { notify owner "no"  abort }
  task look -> found: Text { by: writer  goal: "Look up {about}"  ensure found.len > 3 }
  return "{found}!"
}
workflow main(about: Text) -> Text {
  on fail { notify owner "no"  abort }
  let named = "about {about}"
  run research(named) -> facts
  let parts = for n in [1, 2] {
    task part -> one: Text { by: writer  goal: "Part {n} of {facts}"  ensure one != "" }
    yield one
  }
  ask owner -> ok: Bool { label: "Send it?"  show: parts.join(" ") }
  task last -> end: Text { by: writer  goal: "End {facts}"  ensure end != "" }
  return "{facts} {parts.join(" ")} {end}"
}
"#;
    let dir = folder("past", src);
    let leash = |args: &[&str]| {
        let o = Command::new(env!("CARGO_BIN_EXE_leash"))
            .args(args)
            .current_dir(&dir)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        (
            o.status.code(),
            String::from_utf8_lossy(&o.stdout).to_string() + &String::from_utf8_lossy(&o.stderr),
        )
    };
    let (code, said) = leash(&["run", ".", "about=ducks", "--journal", "a.jsonl"]);
    assert_eq!(code, Some(1), "nobody answers there: {said}");
    // Where the run that failed stopped, and on past it; the one after it
    // was never come to, and says where from.
    let (code, said) = leash(&[
        "fork",
        ".",
        "a.jsonl",
        "--to",
        "no.jsonl",
        "--set",
        "last=\"x\"",
    ]);
    assert_eq!(code, Some(1), "{said}");
    assert!(
        said.contains("step last was not reached in a.jsonl"),
        "{said}"
    );
    for (to, sets, why) in [
        ("n1", vec!["part=\"x\""], "is a step of a loop"),
        ("n2", vec!["facts[1]=\"x\""], "is played once"),
        ("n3", vec!["facts=3"], "hands in a Text"),
        (
            "n4",
            vec!["ok=true"],
            "no step of a.jsonl has ended, `ok` neither",
        ),
    ] {
        let to = format!("{to}.jsonl");
        let mut args = vec!["fork", ".", "a.jsonl", "--to", &to, "--before", "facts"];
        for s in &sets {
            args.extend(["--set", s]);
        }
        let (code, said) = leash(&args);
        assert_eq!(code, Some(1), "{said}");
        assert!(said.contains(why), "{why}: {said}");
    }
    let (code, said) = leash(&[
        "fork",
        ".",
        "a.jsonl",
        "--to",
        "b.jsonl",
        "--before",
        "facts",
        "--set",
        "facts=\"known\"",
        "--set",
        "part[1]=\"left\"",
        "--set",
        "part[0]=\"right\"",
        "--set",
        "last=\"fin\"",
    ]);
    assert_eq!(code, Some(0), "{said}");
    let (code, said) = leash(&["run", ".", "--journal", "b.jsonl"]);
    assert_eq!(code, Some(2), "it waits for the owner: {said}");
    assert!(said.contains("Send it?"), "{said}");
    let (code, said) = leash(&[
        "answer", "b.jsonl", "1.3", "provide", "--value", "true", "--as", "owner",
    ]);
    assert_eq!(code, Some(0), "{said}");
    let (code, said) = leash(&["run", ".", "--journal", "b.jsonl"]);
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains("known right left fin"), "{said}");
    let (code, said) = leash(&["audit", ".", "b.jsonl"]);
    assert_eq!(code, Some(0), "{said}");
    // Held to the task's own checks, as one that is replaced.
    let (code, said) = leash(&[
        "fork",
        ".",
        "a.jsonl",
        "--to",
        "c.jsonl",
        "--set",
        "look=\"abc\"",
    ]);
    assert_eq!(code, Some(0), "{said}");
    let (code, said) = leash(&["run", ".", "--journal", "c.jsonl"]);
    assert_eq!(code, Some(1), "{said}");
    assert!(
        said.contains("is refused as the task's own would be"),
        "{said}"
    );
}

/// A run says in its journal that it has ended some moments before whoever
/// played it lets it go: a fork asked for in between waits for that, and one
/// of a run that goes on is refused at once.
#[test]
#[cfg(target_os = "linux")]
fn a_run_that_has_just_ended_can_be_forked() {
    let app = folder("let-go", JOKES);
    let journal = app.join("run.jsonl");
    let leash = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_leash"))
            .args(args)
            .current_dir(&app)
            .env("PUB_URL", "http://127.0.0.1:9")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).to_string(),
        )
    };
    let begin = ["run", ".", "--workflow", "profile", "--as", "owner"];
    let (code, said) = leash(&[&begin[..], &["--journal", "run.jsonl"]].concat());
    assert_eq!(code, Some(2), "{said}");
    // Somebody else has it in hand: a process that is there.
    let mut other = Command::new("sleep").arg("60").spawn().unwrap();
    let host = leash::alive::machine();
    let mark = app.join("run.jsonl.playing");
    let held = || std::fs::write(&mark, format!("{}\n{host}\n", other.id())).unwrap();
    held();
    let let_go = {
        let mark = mark.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(400));
            std::fs::remove_file(mark).unwrap();
        })
    };
    let fork = |to: &str| leash(&["fork", ".", "run.jsonl", "--to", to, "--before", "name"]);
    let (code, said) = fork("two.jsonl");
    assert_eq!(code, Some(0), "{said}");
    let_go.join().unwrap();
    // One that is at work has no such moment.
    let text = std::fs::read_to_string(&journal).unwrap();
    let begun: String = text.lines().take(1).map(|l| format!("{l}\n")).collect();
    std::fs::write(&journal, begun).unwrap();
    held();
    let began = std::time::Instant::now();
    let (code, said) = fork("three.jsonl");
    let _ = other.kill();
    let _ = other.wait();
    assert_ne!(code, Some(0));
    assert!(said.contains("is being played right now"), "{said}");
    assert!(began.elapsed() < Duration::from_millis(1500));
}
