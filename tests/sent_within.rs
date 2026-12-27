//! `emit placed(o) sent within 10s`: a step that is done once the broker has
//! the signal, and fails when it could not have it in time. The other side is
//! a small web service of the test's own, that answers as it is told.

mod support_port;

use leash::Program;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_leash");

const DESK: &str = r#"use roles { owner }

type Order { id: Text  cents: Int }
signal placed: Order

events shop {
  url: SHOP_EVENTS
  source: "desk"
  send placed as "com.example.placed"
}

main(id: Text = "a1") -> Text {
  access { run: [owner] }
  out = try {
    emit placed(Order { id: id, cents: 5 }) sent within LONG
    yield "sent"
  } on fail { skip }
  let f = work(out).failure
  return "{out ?? "not sent"}|{f?.kind}|{f?.step ?? "-"}|{f?.reason ?? "-"}"
}
"#;

fn desk(long: &str) -> String {
    DESK.replace("LONG", long)
}

fn folder(name: &str, main: &str) -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!("leash-sent-within-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("main.leash"), main).unwrap();
    d
}

/// What came in, by the id each event said, in turn.
type Came = Arc<Mutex<Vec<String>>>;

/// A web service that answers each request with the next of these, and the
/// last from then on.
fn service(says: &'static [u16]) -> (String, Came) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = format!("http://{}", l.local_addr().unwrap());
    let came = Came::default();
    let kept = came.clone();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            answer(s, says, &kept);
        }
    });
    (at, came)
}

fn answer(mut s: TcpStream, says: &[u16], came: &Came) {
    let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
    let mut all = vec![];
    let mut piece = [0u8; 4096];
    let (head, long) = loop {
        match s.read(&mut piece) {
            Ok(0) | Err(_) => return,
            Ok(n) => all.extend(&piece[..n]),
        }
        let text = String::from_utf8_lossy(&all).to_lowercase();
        if let Some(end) = text.find("\r\n\r\n") {
            let long = text[..end]
                .lines()
                .find_map(|l| l.strip_prefix("content-length:")?.trim().parse().ok());
            break (end + 4, long.unwrap_or(0usize));
        }
    };
    while all.len() < head + long {
        match s.read(&mut piece) {
            Ok(0) | Err(_) => return,
            Ok(n) => all.extend(&piece[..n]),
        }
    }
    let text = String::from_utf8_lossy(&all).to_string();
    let id = text
        .lines()
        .find_map(|l| {
            l.to_lowercase()
                .strip_prefix("ce-id:")
                .map(|v| v.trim().to_string())
        })
        .or_else(|| {
            let v: Value = serde_json::from_str(&text[head..]).ok()?;
            Some(v["id"].as_str()?.to_string())
        });
    let mut came = came.lock().unwrap();
    let code = says[came.len().min(says.len() - 1)];
    came.push(id.unwrap_or_default());
    let _ = write!(
        s,
        "HTTP/1.1 {code} X\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
    );
}

fn leash(dir: &Path, args: &[&str], at: &str) -> Output {
    Command::new(BIN)
        .args(args)
        .current_dir(dir)
        .env("SHOP_EVENTS", at)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

/// What a run gives back: `sent|kind|step|reason`.
fn play(dir: &Path, args: &[&str], at: &str) -> Vec<String> {
    let mut all = vec!["run", ".", "--as", "owner", "--quiet", "yes"];
    all.extend(args);
    let out = leash(dir, &all, at);
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let err = String::from_utf8_lossy(&out.stderr).to_string();
    let last = text
        .lines()
        .last()
        .unwrap_or("")
        .trim_matches('"')
        .to_string();
    assert!(last.contains('|'), "{text}\n{err}");
    last.splitn(4, '|').map(String::from).collect()
}

/// What the runs of the folder wrote, of these kinds.
fn told(dir: &Path, kinds: &[&str]) -> Vec<Value> {
    let mut all = vec![];
    for f in std::fs::read_dir(dir.join("runs")).unwrap().flatten() {
        if f.path().extension().is_some_and(|x| x == "jsonl") {
            let text = std::fs::read_to_string(f.path()).unwrap();
            let lines = text.lines().filter_map(|l| serde_json::from_str(l).ok());
            all.extend(lines.filter(|e: &Value| kinds.iter().any(|k| e["kind"] == **k)));
        }
    }
    all
}

const KEPT: &[&str] = &["--runs", "runs"];

#[test]
fn a_step_is_done_once_the_other_side_has_the_signal() {
    let (at, came) = service(&[503, 200]);
    let dir = folder("goes", &desk("20s"));
    assert_eq!(play(&dir, KEPT, &at)[0], "sent");
    let came = came.lock().unwrap().clone();
    assert_eq!(came.len(), 2, "{came:?}");
    assert_eq!(came[0], came[1], "the same event, tried again");
    let all = told(&dir, &["signal.sent", "signal.unsent"]);
    assert_eq!(all.len(), 1);
    assert_eq!(all[0]["data"]["to"], json!(["shop"]));
}

#[test]
fn what_could_not_go_in_time_does_not_go_later() {
    let (at, came) = service(&[503]);
    let dir = folder("late", &desk("1s"));
    let begun = Instant::now();
    let said = play(&dir, KEPT, &at);
    assert!(begun.elapsed() < Duration::from_secs(20));
    assert_eq!((&*said[0], &*said[2]), ("not sent", "placed"), "{said:?}");
    assert!(
        said[3].contains("could not hand it over within 1s"),
        "{said:?}"
    );
    assert!(said[3].contains("503"), "{said:?}");
    let tried = came.lock().unwrap().len();
    assert!(tried >= 2, "{tried}");
    // The next run sends what is left in the folder: its own, and no other.
    let (at, came) = service(&[200]);
    assert_eq!(play(&dir, KEPT, &at)[0], "sent");
    assert_eq!(came.lock().unwrap().len(), 1);
}

#[test]
fn one_that_is_refused_is_not_waited_for() {
    let (at, came) = service(&[400]);
    let dir = folder("refused", &desk("60s"));
    let begun = Instant::now();
    let said = play(&dir, KEPT, &at);
    assert!(begun.elapsed() < Duration::from_secs(30));
    assert_eq!(
        (&*said[0], &*said[1]),
        ("not sent", "validation"),
        "{said:?}"
    );
    assert!(said[3].contains("refused"), "{said:?}");
    assert_eq!(came.lock().unwrap().len(), 1);
}

#[test]
fn a_run_kept_nowhere_waits_too_and_sends_it_once() {
    let (at, came) = service(&[503, 200]);
    let dir = folder("nowhere", &desk("20s"));
    assert_eq!(play(&dir, &[], &at)[0], "sent");
    assert_eq!(came.lock().unwrap().len(), 2);
    // Nor does the end of the run send what was given up.
    let (at, came) = service(&[503]);
    let dir = folder("nowhere-late", &desk("1s"));
    let begun = Instant::now();
    assert_eq!(play(&dir, &[], &at)[0], "not sent");
    let n = came.lock().unwrap().len();
    assert!((2..=4).contains(&n), "{n} in {:?}", begun.elapsed());
}

#[test]
fn a_run_that_was_cut_off_goes_on_where_it_waited() {
    let main = desk("60s");
    let dir = folder("cut", &main);
    let (down, _) = service(&[503]);
    let mut run = Command::new(BIN)
        .args(["run", ".", "--as", "owner", "--journal", "runs/one.jsonl"])
        .current_dir(&dir)
        .env("SHOP_EVENTS", &down)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let end = Instant::now() + Duration::from_secs(30);
    while !dir.join("runs").exists() || told(&dir, &["signal.emitted"]).is_empty() {
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(20));
    }
    run.kill().unwrap();
    run.wait().unwrap();
    let (at, came) = service(&[200]);
    let args = ["--journal", "runs/one.jsonl"];
    assert_eq!(play(&dir, &args, &at)[0], "sent");
    assert_eq!(came.lock().unwrap().len(), 1);
    assert_eq!(told(&dir, &["signal.emitted"]).len(), 1);
    // Played again, it waits for nothing.
    assert_eq!(play(&dir, &args, "http://127.0.0.1:1")[0], "sent");
}

#[test]
fn the_time_of_the_steps_around_it_is_its_time_too() {
    let main = desk("60s").replace("try {", "try within 1s {");
    let dir = folder("around", &main);
    let (at, _) = service(&[503]);
    let begun = Instant::now();
    assert_eq!(play(&dir, KEPT, &at)[0], "not sent");
    assert!(begun.elapsed() < Duration::from_secs(30));
    // And what was given up does not go later.
    let (at, came) = service(&[200]);
    assert_eq!(play(&dir, KEPT, &at)[0], "sent");
    assert_eq!(came.lock().unwrap().len(), 1);
}

#[test]
fn a_signal_said_twice_under_one_id_goes_once_and_both_hear_of_it() {
    let main = desk("20s").replace("cents: 5 })", "cents: 5 }) { id: \"order-{id}\" }");
    let dir = folder("twice", &main);
    let (at, came) = service(&[200]);
    assert_eq!(play(&dir, KEPT, &at)[0], "sent");
    assert_eq!(play(&dir, KEPT, &at)[0], "sent");
    assert_eq!(came.lock().unwrap().len(), 1);
    assert_eq!(told(&dir, &["signal.sent"]).len(), 2);
}

/// The same order, tried again: what the shop's `id` says is one event.
#[test]
fn said_again_after_it_was_given_up_it_is_sent_again() {
    let main = desk("1s")
        .replace("cents: 5 })", "cents: 5 }) { id: \"order-{id}\" }")
        .replace("on fail { skip }", "on fail { retry 5 then skip }");
    for args in [KEPT, &[]] {
        let dir = folder("again", &main);
        let (at, came) = service(&[503, 503, 503, 503, 503, 200]);
        assert_eq!(play(&dir, args, &at)[0], "sent");
        let came = came.lock().unwrap().clone();
        assert_eq!(came.len(), 6, "{came:?}");
        assert!(came.iter().all(|id| *id == came[0]), "{came:?}");
    }
    // Nor is one that is refused asked about for ever.
    let dir = folder("again-refused", &main);
    let (at, came) = service(&[400]);
    assert_eq!(play(&dir, KEPT, &at)[0], "not sent");
    assert_eq!(came.lock().unwrap().len(), 6);
}

#[test]
fn one_run_says_twice_under_one_id_what_goes_once() {
    let twice = desk("9s").replace(
        "    emit placed(Order { id: id, cents: 5 }) sent within 9s\n",
        "    emit placed(Order { id: id, cents: 5 }) { id: id }\n    emit placed(Order { id: id, cents: 5 }) { id: id }\n",
    );
    for args in [KEPT, &[]] {
        let dir = folder("one-run", &twice);
        let (at, came) = service(&[200]);
        assert_eq!(play(&dir, args, &at)[0], "sent");
        assert_eq!(came.lock().unwrap().len(), 1);
    }
}

#[test]
fn branches_wait_side_by_side() {
    let main = r#"use roles { owner }
type Order { id: Text }
signal placed: Order
events shop { url: SHOP_EVENTS  source: "desk"  send placed as "com.example.placed" }
main() -> Text {
  access { run: [owner] }
  let all = for n in range(1, 6) parallel 6 {
    emit placed(Order { id: "o-{n}" }) sent within 30s
    yield n
  }
  return "{all.len}|||"
}
"#;
    let dir = folder("beside", main);
    let (at, came) = service(&[503, 503, 200]);
    assert_eq!(play(&dir, KEPT, &at)[0], "6");
    let mut came = came.lock().unwrap().clone();
    came.sort();
    came.dedup();
    assert_eq!(came.len(), 6, "{came:?}");
}

#[test]
fn a_test_says_what_becomes_of_it() {
    let tests = r#"
test "it goes" {
  run main() as owner
  expect result.starts_with("sent|")
}
test "it does not" {
  events shop fails "503 Service Unavailable"
  run main() as owner
  expect result.starts_with("not sent|transient|placed|")
}
"#;
    let twice = r#"
test "the second try" {
  events shop fails "503" then sends
  run main() as owner
  expect result.starts_with("sent|")
}
"#;
    let all = |src: &str| {
        Program::parse(src)
            .unwrap_or_else(|e| panic!("{e:?}"))
            .test()
    };
    for r in all(&(desk("10s") + tests)) {
        assert!(r.failures.is_empty(), "{}: {:?}", r.name, r.failures);
    }
    let again = desk("10s").replace("skip }", "retry 2 then skip }") + twice;
    for r in all(&again) {
        assert!(r.failures.is_empty(), "{}: {:?}", r.name, r.failures);
    }
}

#[test]
fn a_recorded_run_becomes_a_test_that_passes() {
    let (at, _) = service(&[503]);
    let dir = folder("recorded", &desk("1s"));
    let args = ["--journal", "runs/one.jsonl"];
    assert_eq!(play(&dir, &args, &at)[0], "not sent");
    let out = leash(
        &dir,
        &[
            "test",
            ".",
            "--from",
            "runs/one.jsonl",
            "--name",
            "it is down",
        ],
        &at,
    );
    let said = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(
        out.status.success(),
        "{said}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let mut main = std::fs::read_to_string(dir.join("main.leash")).unwrap();
    if !main.contains("events shop fails") {
        assert!(said.contains("events shop fails"), "{said}");
        main += &said;
    }
    for r in Program::parse(&main)
        .unwrap_or_else(|e| panic!("{e:?}\n{main}"))
        .test()
    {
        assert!(
            r.failures.is_empty(),
            "{}: {:?}\n{main}",
            r.name,
            r.failures
        );
    }
}

#[test]
fn where_nothing_sends_it_or_nothing_hears_it_fail_it_is_refused() {
    let whole = desk("10s");
    let cases = [
        (
            whole.replace("signal placed: Order", "signal placed: Order\nsignal moved: Order").replace("  send placed as \"com.example.placed\"\n", "  send moved as \"com.example.moved\"\n"),
            "`events shop` does not send it",
        ),
        (whole.replace("10s", "5ms"), "sent within"),
        (whole.replace("10s", "\"soon\""), "a signal may take to go out"),
        (
            whole.replace("    emit placed(Order { id: id, cents: 5 }) sent within 10s\n", "    together { emit placed(Order { id: id, cents: 5 }) sent within 10s }\n"),
            "stands after the block",
        ),
        (
            whole.replace("on fail { skip }", "on fail { emit placed(Order { id: id, cents: 5 }) sent within 10s  skip }"),
            "does not wait until a signal is sent",
        ),
        (
            whole.clone() + "test \"t\" { events shops fails \"503\"  run main() as owner  expect result == \"\" }\n",
            "no `events` block of that name (did you mean `shop`?)",
        ),
        (
            whole.replace(" sent within 10s", "") + "test \"t\" { events shop fails \"503\"  run main() as owner  expect result == \"\" }\n",
            "no step waits until `events shop` has sent something",
        ),
    ];
    for (src, why) in cases {
        let said = Program::parse(&src).err().unwrap_or_default().join("\n");
        assert!(said.contains(why), "{why}\n---\n{said}\n{src}");
    }
}

#[test]
fn a_step_may_begin_with_the_word_and_the_layout_stays() {
    let src = desk("10s").replace(
        "    emit placed(Order { id: id, cents: 5 }) sent within 10s\n",
        "    emit placed(Order { id: id, cents: 5 })\n    sent = try { yield 3 } on fail { skip }\n",
    );
    Program::parse(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let src = desk("10s");
    assert_eq!(leash::format::format(&src).unwrap(), src);
}

/// A server of the program, for as long as this is held.
struct Served(std::process::Child, u16);

impl Drop for Served {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn serve(dir: &Path, at: &str) -> Served {
    let port = support_port::free_port();
    let child = Command::new(BIN)
        .args(["serve", ".", "--runs", "runs", "--port", &port.to_string()])
        .current_dir(dir)
        .env("SHOP_EVENTS", at)
        .env("LEASH_TOKEN", "k")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let s = Served(child, port);
    let end = Instant::now() + Duration::from_secs(30);
    while TcpStream::connect(("127.0.0.1", port)).is_err() {
        assert!(Instant::now() < end, "the server never listened");
        std::thread::sleep(Duration::from_millis(25));
    }
    s
}

impl Served {
    fn ask(&self, how: &str, path: &str, body: Value) -> Value {
        let r = ureq::request(how, &format!("http://127.0.0.1:{}{path}", self.1))
            .set("authorization", "Bearer k")
            .set("content-type", "application/json");
        let r = match how {
            "GET" => r.call(),
            _ => r.send_string(&body.to_string()),
        };
        let r = r.unwrap_or_else(|e| panic!("{how} {path}: {e}"));
        serde_json::from_str(&r.into_string().unwrap()).unwrap_or(Value::Null)
    }

    /// The run once it has ended.
    fn ended(&self, id: &str) -> Value {
        let end = Instant::now() + Duration::from_secs(60);
        loop {
            let v = self.ask("GET", &format!("/runs/{id}"), Value::Null);
            if ["done", "failed", "cancelled"]
                .iter()
                .any(|s| v["state"] == *s || v["status"] == *s)
            {
                return v;
            }
            assert!(Instant::now() < end, "{v}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

#[test]
fn beside_a_server_that_sends_too_it_goes_once() {
    let dir = folder("served", &desk("40s"));
    let (at, came) = service(&[503, 503, 503, 200]);
    let s = serve(&dir, &at);
    let run = s.ask("POST", "/runs", json!({"workflow": "main", "as": "owner"}));
    let v = s.ended(run["id"].as_str().unwrap());
    assert!(v.to_string().contains("sent|"), "{v}");
    assert_eq!(told(&dir, &["signal.sent"]).len(), 1);
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(came.lock().unwrap().len(), 4);
}

#[test]
fn a_run_that_is_cancelled_while_it_waits_lets_go_of_it() {
    let dir = folder("cancelled", &desk("10m"));
    let (down, came) = service(&[503]);
    let s = serve(&dir, &down);
    let run = s.ask("POST", "/runs", json!({"workflow": "main", "as": "owner"}));
    let id = run["id"].as_str().unwrap().to_string();
    let end = Instant::now() + Duration::from_secs(30);
    while came.lock().unwrap().is_empty() {
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(20));
    }
    s.ask(
        "POST",
        &format!("/runs/{id}/cancel"),
        json!({"as": "owner"}),
    );
    let v = s.ended(&id);
    assert!(v.to_string().contains("cancelled"), "{v}");
    drop(s);
    let (at, came) = service(&[200]);
    let s = serve(&dir, &at);
    let run = s.ask("POST", "/runs", json!({"workflow": "main", "as": "owner"}));
    s.ended(run["id"].as_str().unwrap());
    let came = came.lock().unwrap().clone();
    assert_eq!(came.len(), 1, "{came:?}");
    assert!(!came[0].contains(&id), "{came:?}");
}
