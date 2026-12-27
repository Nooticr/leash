//! What the fourteenth outside check found: five readers who had never seen
//! Leash rated it by the published criteria of the workflow patterns. Most of
//! what they called partly met is the work of people: whose it is after a
//! while, half an answer, the order of a list, who sees what, and who the
//! people are.

mod support_port;

use leash::Program;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_leash");

fn refused(src: &str, why: &str) {
    let said = match Program::parse(src) {
        Ok(_) => panic!("accepted:\n{src}"),
        Err(e) => e.join("\n"),
    };
    assert!(said.contains(why), "{said}\n--- does not say\n{why}");
}

/// Every test of a program holds, and again when it is played again.
fn all_pass(src: &str) {
    let p = Program::parse(src).unwrap_or_else(|e| panic!("{}\n{src}", e.join("\n")));
    for _ in 0..2 {
        let all = p.test();
        assert!(!all.is_empty());
        for r in all {
            assert!(
                r.failures.is_empty(),
                "\"{}\":\n{}",
                r.name,
                r.failures.join("\n")
            );
        }
    }
}

fn folder(name: &str, src: &str) -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!("leash-fourteenth-{}", std::process::id()))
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

impl Served {
    fn ask(&self, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
        let req = ureq::request(method, &format!("{}{path}", self.1));
        let got = match body {
            Some(b) => req
                .set("content-type", "application/json")
                .send_string(&b.to_string()),
            None => req.call(),
        };
        match got {
            Ok(r) | Err(ureq::Error::Status(_, r)) => {
                let code = r.status();
                let text = r.into_string().unwrap_or_default();
                (code, serde_json::from_str(&text).unwrap_or(json!(text)))
            }
            Err(e) => panic!("{path}: {e}"),
        }
    }

    fn post(&self, path: &str, body: Value) -> (u16, Value) {
        self.ask("POST", path, Some(body))
    }

    fn begin(&self, workflow: &str, inputs: Value, role: &str, who: &str) -> String {
        let (code, r) = self.post(
            "/runs",
            json!({"workflow": workflow, "inputs": inputs, "as": role, "who": who}),
        );
        assert_eq!(code, 201, "{r}");
        r["id"].as_str().unwrap().to_string()
    }

    /// What it gave, once it has ended.
    fn output(&self, run: &str) -> Value {
        let from = Instant::now();
        loop {
            let (_, s) = self.ask("GET", &format!("/runs/{run}?as=owner"), None);
            if ["done", "failed", "cancelled"]
                .iter()
                .any(|k| s["state"] == *k)
            {
                return s["output"].clone();
            }
            assert!(from.elapsed() < Duration::from_secs(40), "{s}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// The list of a person, once there is so much on it.
    fn list(&self, of: &str, many: usize) -> Value {
        let from = Instant::now();
        loop {
            let (code, l) = self.ask("GET", &format!("/worklist?{of}"), None);
            if n(&l, "questions") + n(&l, "items") >= many || code != 200 {
                return l;
            }
            assert!(from.elapsed() < Duration::from_secs(40), "{l}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

fn n(v: &Value, k: &str) -> usize {
    v[k].as_array().map_or(0, Vec::len)
}

/// `leash test` on a folder of files.
fn folder_passes(dir: &Path) {
    let o = leash(dir, &["test", "."]);
    assert!(o.status.success(), "{}", said(&o));
}

/// A question of one workflow, with these lines in it.
fn asked(lines: &str) -> String {
    format!("use roles {{ owner, clerk, manager }}\nworkflow w(n: Int) -> Text {{\n  ask owner -> a: Int {{ label: \"A?\" }}\n  ask clerk -> b: Text {{ label: \"B?\"  {lines} }}\n  return \"{{a}} {{b}}\"\n}}\n")
}

/// A question left lying goes on by itself: given back, passed on to others,
/// held still by whoever has it, and helped with.
#[test]
fn time_takes_a_question_from_one_and_gives_it_to_another() {
    all_pass(
        r#"
use roles { owner, clerk, manager }
workflow a() -> Text {
  ask clerk -> word: Text {
    label: "What do they say?"
    priority high  due in 2d
    release after 2h
    pass to manager("mia") after 1d
    pass to owner after 2d
    suspend up to 5d
    timeout 4d then abort
  }
  return "{word} by {work(word).who}"
}
test "given back by time" {
  run a() as owner
  answer word with claim as clerk who ana
  answer word with provide "x" as clerk who bo refused "in hand"
  later 2h
  answer word with provide "y" as clerk who bo
  expect result == "y by bo"
}
test "passed by time" {
  run a() as owner
  later 23h
  answer word with claim as clerk who ana
  later 1h
  answer word with provide "y" as clerk who ana refused "manager"
  answer word with provide "y" as manager who bo refused "mia"
  answer word with provide "z" as manager who mia
  expect result == "z by mia"
}
test "passed twice, then its end" {
  run a() as owner
  later 2d
  answer word with provide "z" as manager who mia refused "owner"
  later 2d
  expect failed
}
test "stands still" {
  run a() as owner
  later 20h
  answer word with suspend as clerk who ana
  later 3d
  answer word with resume as clerk who ana
  answer word with provide "in time" as clerk who ana
  expect result == "in time by ana"
}
test "stands still no longer than it may" {
  run a() as owner
  answer word with suspend as clerk who ana
  later 10d
  expect failed
}
test "a draft, and help" {
  run a() as owner
  answer word with begin as clerk who ana
  answer word with share "cy" as clerk who ana
  answer word with draft "they sa" as clerk who cy
  answer word with note "nearly" as clerk who cy
  answer word with provide "they say yes" as clerk who bo refused "in hand"
  answer word with provide "they say yes" as clerk who cy
  expect result == "they say yes by cy"
}
"#,
    );
}

#[test]
fn an_item_is_helped_with_as_a_question_is() {
    all_pass(
        r#"
use roles { owner, clerk, manager }
type Fix { id: Text  what: Text }
queue fixes: Fix by id for clerk, manager at most 2 taken
workflow a() -> Text {
  add fixes Fix { id: "n1", what: "hinge" } "found" priority low
  add fixes Fix { id: "n2", what: "lock" } "found" priority urgent due in 1d
  add fixes Fix { id: "n3", what: "paint" } "found"
  ask clerk -> word: Text { label: "What do they say?"  priority high  suspend up to 2d }
  return word
}
test "helped" {
  run a() as owner
  begin fixes "n1" as clerk who ana
  share fixes "n1" with "bo" as clerk who ana
  draft fixes "n1" "half" as clerk who bo
  draft fixes "n1" "half" as clerk who cy refused "held by ana"
  close fixes "n1" done "shut" as clerk who bo
  answer word with provide "x" as clerk who ana
  expect result == "x"
}
"#,
    );
}

/// `and each signal ... until once`, and until a condition of the program's own.
#[test]
fn a_loop_takes_no_more_once_it_has_what_it_needs() {
    all_pass(
        r#"
use roles { owner, clerk }
type Load { rig: Text, what: Text }
signal more: Load
notes yard { closed: Bool = false }

workflow rig(id: Text, loads: List<Text>, enough: Int) -> Text {
  let first = loads.map(l => Load { rig: id, what: l })
  moved = for s in first and each signal more where s.rig == id until once parallel 50 {
    ask clerk -> there: Text { label: "Ship it" show: s.what }
    yield s.what
  } once early.len >= enough as early {
    notify owner "invoice {early.join("+")}"
  }
  return moved.join("+")
}
test "no more once it holds" {
  run rig(id: "R", loads: ["legs", "deck"], enough: 2) as owner
  signal more(Load { rig: "R", what: "crane" })
  answer there when s.what == "legs" with provide "x"
  answer there when s.what == "crane" with provide "x"
  signal more(Load { rig: "R", what: "late" })
  answer there when s.what == "deck" with provide "x"
  expect result == "legs+deck+crane"
}
workflow count(id: Text, loads: List<Text>) -> Text {
  let first = loads.map(l => Load { rig: id, what: l })
  moved = for s in first and each signal more where s.rig == id until once parallel 50 {
    ask clerk -> there: Text { label: "Ship it" show: s.what }
    yield s.what
  } once 1 as early {
    notify owner "invoice {early.join("+")}"
  }
  return moved.join("+")
}
test "counted" {
  run count(id: "R", loads: ["legs", "deck"]) as owner
  answer there when s.what == "legs" with provide "x"
  signal more(Load { rig: "R", what: "late" })
  answer there when s.what == "deck" with provide "x"
  expect result == "legs+deck"
}
workflow noted(id: Text) -> Text {
  got = for s in [Load { rig: id, what: "a" }] and each signal more where s.rig == id until yard.closed parallel 5 {
    ask clerk -> last: Bool { label: "Shipped. Is it the last?" show: s.what }
    if last { note yard.closed = true }
    yield s.what
  }
  return got.join("+")
}
test "a note written in the loop closes it" {
  run noted(id: "R") as owner
  signal more(Load { rig: "R", what: "b" })
  answer last when s.what == "a" with provide true
  signal more(Load { rig: "R", what: "c" })
  answer last when s.what == "b" with provide false
  expect result == "a+b"
}
"#,
    );
    refused(
        r#"
use roles { owner, clerk }
signal more: Text
workflow a() -> Int {
  got = for s in ["a"] and each signal more until once parallel 5 { yield s }
  return got.len
}
"#,
        "and there is none: `} once 2 as early",
    );
}

/// `least_busy(team)` and `worked(team)`: how much each has open, and has done,
/// across every run of the program.
#[test]
fn work_goes_to_whoever_has_the_least_of_it() {
    all_pass(
        r#"
use roles { owner, clerk, manager }
type Fix { store: Text }
queue fixes: Fix by store for clerk

type Staff { name: Text, role: Text, can: List<Text> }
fn staff() -> List<Staff> = [
  Staff { name: "ana", role: "clerk", can: ["French"] },
  Staff { name: "bo", role: "clerk", can: ["French", "boats"] },
  Staff { name: "cy", role: "clerk", can: [] },
]
people: staff()

workflow claim(case: Text) -> Text {
  let who = least_busy(staff().filter(p => p.can.contains("French")))
  ask clerk(who.name) -> paid: Bool { label: "Pay?"  show: case }
  return "{who.name} {paid}"
}
workflow figures() -> Text {
  let all = worked(staff())
  let most = all.sort_by(p => 0 - (p.steps.get("claim.paid") ?? 0)).map(p => p.who)
  return "{all.map(p => "{p.who} {p.open} {p.done} {p.minutes}").join(", ")} {most.first() ?? "-"}"
}
workflow raced() -> Text {
  let who = "cy"
  how = race { ask clerk(who) -> x: Text { label: "One?" }  yield x } or { wait 10m  yield "late" }
  let w = worked(["cy"])
  return "{how} {w.map(p => p.open)}"
}
test "the least busy" {
  run claim(case: "k1") as owner
  answer paid with claim as clerk who ana
  later 30m
  answer paid with provide true as clerk who ana
  expect result == "ana true"
  run figures() as owner
  expect result == "ana 0 1 30, bo 0 0 0, cy 0 0 0 ana"
}
test "each of those with nothing in turn" {
  run claim(case: "k1") as owner
  expect waiting
  run claim(case: "k2") as owner
  expect waiting
  run claim(case: "k3") as owner
  answer paid with pass "cy" as clerk who ana
  run figures() as owner
  expect result == "ana 1 0 0, bo 1 0 0, cy 1 0 0 ana"
}
test "withdrawn" {
  run raced() as owner
  later 20m
  expect result == "late [0]"
}
test "said" {
  given who = Staff { name: "bo", role: "clerk", can: ["French", "boats"] }
  run claim(case: "k1") as owner
  answer paid with provide false as clerk who bo
  expect result == "bo false"
}
test "items count" {
  given queue fixes has [Fix { store: "n1" }]
  take fixes "n1" as clerk who ana
  run claim(case: "k1") as owner
  answer paid with provide true as clerk who bo
  expect result == "bo true"
  close fixes "n1" done as clerk who ana
  run figures() as owner
  expect result == "ana 0 1 0, bo 0 1 0, cy 0 0 0 bo"
}
test "told" {
  given all = [PersonWork { who: "ana", open: 3, done: 4, failed: 0, minutes: 5, steps: Map { "claim.paid": 4 } }]
  run figures() as owner
  expect result == "ana 3 4 5 ana"
}
"#,
    );
}

/// `early: yes`.
#[test]
fn a_question_is_answered_before_its_turn() {
    all_pass(
        r#"
use roles { owner, clerk }

type Trip { to: Text, days: Int }

workflow travel(trip: Trip) -> Text {
  ask owner -> budget: Bool { label: "Is there money for it?"  show: trip.days }
  if !budget { return "no money" }
  ask clerk -> visa: Text { label: "What does a visa need?"  show: trip.to  early: yes }
  return "go: {visa}"
}
workflow both() -> Text {
  run travel(trip: Trip { to: "Peru", days: 3 }) -> a
  ask owner -> seen: Text { label: "Seen?" }
  return "{a} {seen}"
}
test "before its turn" {
  run travel(trip: Trip { to: "Peru", days: 3 }) as owner
  answer visa with provide "a photo" as clerk who ana
  expect waiting
  answer budget with provide true
  expect result == "go: a photo"
}
test "at its turn" {
  run travel(trip: Trip { to: "Peru", days: 3 }) as owner
  answer budget with provide true
  expect waiting
  answer visa with provide "a photo" as clerk who ana
  expect result == "go: a photo"
}
test "never came to it" {
  run travel(trip: Trip { to: "Peru", days: 3 }) as owner
  answer budget with provide false
  expect result == "no money"
}
test "nor in one it runs" {
  run both() as owner
  answer budget with provide false
  expect waiting
  answer seen with provide "ok"
  expect result == "no money ok"
}
"#,
    );
    refused(
        &asked("show: a  early: yes"),
        "it reads `a`, which is not known yet then",
    );
    refused(
        &asked("early: yes  timeout 2d then abort"),
        "so no time runs out on it",
    );
    refused(
        "use roles { clerk }\nworkflow w(n: Int) -> Text {\n  if n > 2 { ask clerk -> d: Text { label: \"D?\"  early: yes } }\n  return \"x\"\n}\n",
        "it stands among the steps of the workflow itself",
    );
}

/// What lost a race with a call on its way keeps its lock until the call is
/// answered, in a test as in a run, and is wound up then.
#[test]
fn a_call_still_out_when_its_way_is_lost_is_waited_for() {
    all_pass(
        r#"
use roles { owner, clerk }
api shop {
  url: "http://127.0.0.1:1"
  key: K
  tool order(from: Text) -> Text once  post "/order"  "Order."
}
lock till
workflow pay_one(who: Text) -> Text {
  on cancel { notify clerk "{who} was not paid" }
  hold till { call order(from: who) -> o: Text }
  ask owner -> seen: Bool { label: "Seen?" }
  return o
}
workflow main() -> Text {
  race { run pay_one(who: "a") -> p } or { wait 2m }
  notify owner "on we go"
  hold till { let free = "yes" }
  return "{free}"
}
test "raced" {
  tool order takes 5m returns "ok"
  run main() as owner
  later 3m
  expect waiting
  later 20m
  expect result == "yes"
  expect called order 1 time
  expect notified clerk "a was not paid"
}
"#,
    );
}

const CREW: &str = r#"
use roles { owner, clerk, manager }

type Staff { name: Text, role: Text, can: List<Text>, years: Int, under: Text? }
import "staff.json" as staff: List<Staff>
people: staff

workflow letter(text: Text, language: Text) -> Text {
  access { run: [owner]  pass: [manager]  offered: [manager]  pause: [manager] }
  let able = staff.filter(p => p.can.contains(language) && p.years > 10)
  if able.is_empty { return "nobody reads {language}" }
  ask clerk(able.map(p => p.name)) -> read: Text { label: "What does it say?"  show: text }
  let boss = staff.find(p => p.name == work(read).who)?.under ?? "mo"
  ask manager(boss) -> fine: Bool { label: "Fine?"  show: read }
  return "{read}: {fine}"
}
workflow case_of(handler: Text) -> Text {
  person: clerk(handler)
  ask clerk -> one: Text { label: "One?" }
  ask clerk -> two: Text { label: "Two?" }
  ask clerk("clerk") -> three: Text { label: "Three?" }
  return "{one}{two}{three}"
}
test "who can, and whom they work for" {
  run letter(text: "Bonjour", language: "French") as owner
  answer read with pass "bo" as clerk who ana refused "manager"
  answer read with provide "Hello" as clerk who bo refused "ana"
  answer read with provide "Hello" as clerk who frde refused "nobody called `frde`"
  answer read with provide "Hello" as clerk who ana
  answer fine with provide true as manager who mo
  expect result == "Hello: true"
}
test "one case, one person" {
  run case_of(handler: "bo") as owner
  answer one with provide "1" as clerk who ana refused "bo"
  answer one with provide "1" as clerk who bo
  answer two with provide "2" as clerk who bo
  answer three with provide "3" as clerk who ana
  expect result == "123"
}
test "nobody of that name" {
  run case_of(handler: "frde") as owner
  expect failed
}
"#;
const STAFF: &str = r#"[
  { "name": "ana", "role": "clerk", "can": ["French"], "years": 12, "under": "mo" },
  { "name": "bo", "role": "clerk", "can": ["French", "boats"], "years": 3, "under": "mo" },
  { "name": "mo", "role": "manager", "can": [], "years": 20, "under": null }
]"#;

/// `import "staff.json" as staff: List<Staff>` and `people: staff`: who the
/// people are, and what each can, is read from the company's own list.
#[test]
fn the_people_of_a_program_are_its_own_list() {
    let dir = folder("crew", CREW);
    std::fs::write(dir.join("staff.json"), STAFF).unwrap();
    folder_passes(&dir);

    // What the file holds is held to the type, and a name to the list.
    let years = STAFF.replacen("\"years\": ", "\"years\": \"many\", \"was\": ", 1);
    std::fs::write(dir.join("staff.json"), years).unwrap();
    let o = leash(&dir, &["check", "."]);
    assert!(!o.status.success());
    let m = said(&o);
    assert!(m.contains("staff.json") && m.contains("Staff.years"), "{m}");
    std::fs::write(dir.join("staff.json"), STAFF).unwrap();
    let wrong = CREW.replace("ask clerk(\"clerk\")", "ask clerk(\"frde\")");
    std::fs::write(dir.join("main.leash"), wrong).unwrap();
    let m = said(&leash(&dir, &["check", "."]));
    assert!(m.contains("nobody called `frde` is a `clerk`"), "{m}");
}

const ACCESS: &str = r#"
use roles { owner, clerk, manager, guest }

type Fix { store: Text, what: Text }
queue fixes: Fix by store for clerk seen by manager

workflow claim(case: Text) -> Text {
  access { run: [owner, clerk]  watch: [owner]  cancel: [manager]  pause: [manager]  pass: [manager]  offered: [manager]  taken: [manager] }
  add fixes Fix { store: case, what: "roof" } "seen" priority high
  ask clerk -> paid: Bool { label: "Pay?"  show: case  priority urgent }
  return "{case} {paid}"
}
test "only a manager passes on" {
  run claim(case: "k1") as owner
  answer paid with claim as clerk who ana
  answer paid with pass "bo" as clerk who ana refused "manager"
  answer paid with pass "bo" as manager who mo
  answer paid with provide true as clerk who bo
  expect result == "k1 true"
}
"#;

/// Who may stop a run, pass its questions on, and see what waits for whom, is
/// said apart; a list is in the order of what presses, and gives the next.
#[test]
fn a_worklist_shows_each_what_they_may_see() {
    all_pass(ACCESS);
    let srv = serve(&folder("access", ACCESS));
    let run = srv.begin("claim", json!({"case": "k1"}), "owner", "");
    let ana = srv.list("as=clerk&who=ana", 2);
    assert_eq!((n(&ana, "questions"), n(&ana, "items")), (1, 1), "{ana}");
    let mo = srv.list("as=manager&who=mo", 2);
    assert_eq!(mo["questions"][0]["yours"], false, "{mo}");
    let (_, guest) = srv.ask("GET", "/worklist?as=guest&who=gi", None);
    assert_eq!(
        (n(&guest, "questions"), n(&guest, "items")),
        (0, 0),
        "{guest}"
    );
    let (code, m) = srv.ask("GET", "/worklist?as=clerk&colour=red", None);
    assert!(code == 400 && m.to_string().contains("colour"), "{m}");

    for word in ["cancel", "pause"] {
        let (code, m) = srv.post(&format!("/runs/{run}/{word}"), json!({"as": "owner"}));
        assert!(
            code == 403 && m.to_string().contains("manager"),
            "{word}: {code} {m}"
        );
    }
    // The most urgent first, and each to one person.
    let next = |who: &str| {
        srv.post("/worklist/next", json!({"as": "clerk", "who": who}))
            .1
    };
    let (first, second) = (next("ana"), next("bo"));
    assert!(first.to_string().contains("Pay?"), "{first}");
    assert!(second.to_string().contains("roof"), "{second}");

    let on = |what: &str, b: Value| srv.post(&format!("/carried/fixes/k1/{what}"), b);
    let (code, m) = on("note", json!({"as": "clerk", "who": "bo", "evidence": "x"}));
    assert!(code == 400 && m.to_string().contains("evidence"), "{m}");
    let (code, m) = srv.ask("GET", "/carried/fixes", None);
    assert!(code >= 400, "{m}");
    for who in ["clerk", "manager"] {
        let (code, m) = srv.ask("GET", &format!("/carried/fixes?as={who}"), None);
        assert_eq!(code, 200, "{m}");
    }
    let word = |b: Value| srv.post(&format!("/runs/{run}/answers"), b).0;
    let q = first["question"]["ask"]
        .as_str()
        .or(first["ask"].as_str())
        .unwrap_or("1.2");
    let half = json!({"ask": q, "answer": "draft", "value": true, "as": "clerk", "who": "ana"});
    assert_eq!(word(half), 200);
    let mine = srv.list("as=clerk&who=ana", 1);
    assert_eq!(mine["questions"][0]["draft"]["value"], true, "{mine}");
    assert_eq!(
        word(json!({"ask": q, "answer": "provide", "value": true, "as": "clerk", "who": "ana"})),
        200
    );
    assert_eq!(srv.output(&run), "k1 true");
}

/// How much each has is counted across the runs of a folder, and a question
/// that is passed on goes with it.
#[test]
fn what_each_has_is_counted_across_runs() {
    let dir = folder("load", LOAD);
    let run = |of: &[&str]| {
        let mut args = vec!["run", ".", "--as", "owner", "--runs", "runs"];
        args.extend(of);
        said(&leash(&dir, &args))
    };
    let worked = || run(&["figures"]).lines().last().unwrap_or("").to_string();
    for case in ["case=1", "case=2", "case=3"] {
        run(&["claim", case]);
    }
    assert_eq!(worked(), "\"ana 2, bo 1\"");
    let mut all: Vec<_> = std::fs::read_dir(dir.join("runs"))
        .unwrap()
        .flatten()
        .map(|f| f.path())
        .collect();
    all.retain(|p| {
        p.extension().is_some_and(|x| x == "jsonl") && p.display().to_string().contains("claim")
    });
    all.sort();
    let of_ana = |p: &&PathBuf| {
        std::fs::read_to_string(p)
            .unwrap()
            .contains("\"only\":[\"ana\"]")
    };
    let hers: Vec<_> = all
        .iter()
        .filter(of_ana)
        .map(|p| p.to_str().unwrap())
        .collect();
    assert_eq!(hers.len(), 2);
    let o = leash(
        &dir,
        &[
            "answer", hers[0], "1.2", "claim", "--as", "clerk", "--who", "ana",
        ],
    );
    assert!(o.status.success(), "{}", said(&o));
    let o = leash(
        &dir,
        &[
            "answer", hers[0], "1.2", "pass", "bo", "--as", "clerk", "--who", "ana",
        ],
    );
    assert!(o.status.success(), "{}", said(&o));
    assert_eq!(worked(), "\"ana 1, bo 2\"");
    let o = leash(&dir, &["cancel", ".", hers[1], "--as", "owner"]);
    assert!(o.status.success(), "{}", said(&o));
    run(&["claim", "--resume", hers[1]]);
    assert_eq!(worked(), "\"ana 0, bo 2\"");
}

const LOAD: &str = r#"
use roles { owner, clerk }
workflow claim(case: Text) -> Text {
  let who = least_busy(["ana", "bo"])
  ask clerk(who) -> paid: Bool { label: "Pay?"  show: case }
  return "{who} {paid}"
}
workflow figures() -> Text {
  let all = worked(["ana", "bo"])
  return all.map(p => "{p.who} {p.open}").join(", ")
}
"#;

#[test]
fn a_mistake_is_told_the_way() {
    refused(
        r#"
type Fix { store: Text }
queue fixes: Fix by store
workflow w(a: Fix) -> Text {
  add a to fixes "why"
  return "x"
}
"#,
        "the queue comes first, then the item: `add fixes a`",
    );
    refused(
        r#"
use roles { owner, clerk }
workflow a() -> Bool {
  ask clerk -> fine: Bool { label: "Fine?" timeout 1d then release }
  return fine
}
"#,
        "`release after 1d`, a line of its own",
    );
    refused(&asked("suspend 5d"), "`suspend up to 5d`");
    refused(
        &asked("pass to manager after 2d  pass to owner after 1d"),
        "each `pass to` is later than the one before it",
    );
    refused(
        "workflow w() -> Text {\n  let a = least_busy([1, 2])\n  return \"{a}\"\n}\n",
        "takes a list of people",
    );
}
