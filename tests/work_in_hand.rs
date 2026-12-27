//! What people do with the work in their hands, beyond taking it: a list in
//! the order of the work's own fields and by a condition over them, the next
//! piece as one is done (`then`), work that is begun as it is taken (`begin
//! at once`) or as it is put, passed on without the draft (`fresh`), laid
//! aside, whom each answers to (`above`, `under`), and a workflow that says
//! at its head what it holds.

use leash::Program;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

mod support_port;

const BIN: &str = env!("CARGO_BIN_EXE_leash");

const DESK: &str = r#"
use roles { owner, clerk, manager }

type Fix { store: Text, problem: Text, cents: Int }
queue fixes: Fix by store for clerk at most 1 taken begin at once

workflow report(store: Text, cents: Int) -> Text {
  add fixes Fix { store: store, problem: "broken", cents: cents } "found"
  return "carried"
}

workflow claim(id: Text, cents: Int, handler: Text = "ana") -> Text {
  person: clerk(handler)
  ask clerk -> seen: Text { label: "What is broken?"  show: { "id": id, "cents": cents }  begin at once }
  ask clerk -> paid: Approval { label: "Pay it?"  show: { "id": id, "cents": cents }  begin at once }
  return "{seen}, {work(paid).who}"
}

workflow letter(id: Text, cents: Int) -> Text {
  ask clerk -> word: Text { label: "What does it say?"  show: { "id": id, "cents": cents } }
  return "{word}, {work(word).who}"
}
"#;

fn refused(src: &str, why: &str) {
    let said = match Program::parse(src) {
        Ok(_) => panic!("accepted:\n{src}"),
        Err(e) => e.join("\n"),
    };
    assert!(said.contains(why), "{said}\n--- does not say\n{why}");
}

fn all_pass(src: &str) {
    let p = Program::parse(src).unwrap_or_else(|e| panic!("{}\n{src}", e.join("\n")));
    let all = p.test();
    assert!(!all.is_empty());
    for r in all {
        assert!(r.failures.is_empty(), "\"{}\": {:?}", r.name, r.failures);
    }
}

fn folder(name: &str, src: &str) -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!("leash-in-hand-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("runs")).unwrap();
    std::fs::write(d.join("main.leash"), src).unwrap();
    d
}

fn leash(dir: &Path, args: &[&str]) -> Output {
    Command::new(BIN)
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .env_remove("LEASH_TOKEN")
        .output()
        .unwrap()
}

fn said(o: &Output) -> String {
    let err = String::from_utf8_lossy(&o.stderr);
    format!("{}{err}", String::from_utf8_lossy(&o.stdout))
}

struct Server(std::process::Child, String);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn serve(dir: &Path) -> Server {
    let port = support_port::free_port().to_string();
    let child = Command::new(BIN)
        .args(["serve", ".", "--port", &port, "--runs", "runs"])
        .current_dir(dir)
        .env_remove("LEASH_TOKEN")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let s = Server(child, format!("http://127.0.0.1:{port}"));
    let began = Instant::now();
    while ureq::get(&format!("{}/worklist?as=clerk", s.1))
        .call()
        .is_err()
    {
        assert!(began.elapsed().as_secs() < 30, "the server never listened");
        std::thread::sleep(Duration::from_millis(20));
    }
    s
}

impl Server {
    fn get(&self, path: &str) -> (u16, Value) {
        read(ureq::get(&format!("{}{path}", self.1)).call())
    }

    fn post(&self, path: &str, body: Value) -> (u16, Value) {
        read(ureq::post(&format!("{}{path}", self.1)).send_string(&body.to_string()))
    }

    fn begin(&self, workflow: &str, inputs: Value) -> String {
        let body = json!({"workflow": workflow, "inputs": inputs, "as": "owner"});
        let (code, v) = self.post("/runs", body);
        assert!(code < 300, "{v}");
        v["id"].as_str().unwrap().to_string()
    }

    /// The worklist, once so many wait on it.
    fn list(&self, query: &str, many: usize) -> Value {
        let began = Instant::now();
        loop {
            let (code, v) = self.get(&format!("/worklist?as=clerk{query}"));
            assert_eq!(code, 200, "{v}");
            let n = |k: &str| v[k].as_array().map_or(0, Vec::len);
            if n("questions") + n("items") == many {
                return v;
            }
            assert!(began.elapsed().as_secs() < 30, "{many} never waited: {v}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

#[allow(clippy::result_large_err)]
fn read(got: Result<ureq::Response, ureq::Error>) -> (u16, Value) {
    let r = match got {
        Ok(r) | Err(ureq::Error::Status(_, r)) => r,
        Err(e) => panic!("{e}"),
    };
    let code = r.status();
    (
        code,
        serde_json::from_str(&r.into_string().unwrap()).unwrap(),
    )
}

fn ids(v: &Value) -> Vec<&str> {
    let all = v["questions"].as_array().unwrap().iter();
    all.map(|q| q["show"]["id"].as_str().unwrap()).collect()
}

#[test]
fn a_question_that_begins_at_once_is_in_hand_as_it_is_put() {
    all_pass(
        &format!(
            r#"{DESK}
test "one after the other, for the one handler" {{
  run claim(id: "C-1", cents: 400) as owner
  answer seen with claim as clerk who bo refused "this question is for ana"
  answer seen with provide "a tile" as clerk who ana
  answer paid with approve as clerk who ana
  expect result == "a tile, ana"
}}

test "passed on with nothing of what was drafted" {{
  run claim(id: "C-1", cents: 400) as owner
  answer seen with draft "half a tile" as clerk who ana
  answer seen with pass "bo" fresh as clerk who ana
  answer seen with provide "a tile" as clerk who bo
  answer paid with approve as clerk who ana
  expect result == "a tile, ana"
}}
"#
        )
        .replace(
            "  answer seen with draft as clerk who bo refused \"draft\"\n",
            "",
        ),
    );
}

#[test]
fn the_one_it_was_put_to_gives_it_back_to_the_role() {
    let w = r#"
use roles { owner, clerk, manager }
workflow a() -> Text {
  ask clerk("ana", not "cy") -> x: Text { label: "?" }
  return "{x}, {work(x).who}"
}
"#;
    all_pass(&format!(
        r#"{w}
test "she is away, and says so" {{
  run a() as owner
  answer x with release as clerk who bo refused "for ana"
  answer x with draft "half" as clerk who ana
  answer x with release fresh as clerk who ana
  answer x with claim as clerk who cy refused "cy"
  answer x with claim as clerk who bo
  answer x with release as clerk who bo
  answer x with release as clerk who bo refused "nothing to give back"
  answer x with provide "b" as clerk who di
  expect result == "b, di"
}}
test "she never took it" {{
  run a() as owner
  answer x with release as clerk who ana
  answer x with provide "b" as clerk who di
  expect result == "b, di"
}}
test "one she passed it on to gives it back to her" {{
  run a() as owner
  answer x with pass "bo" as clerk who ana
  answer x with release as clerk who bo
  answer x with provide "b" as clerk who di refused "for ana"
  answer x with provide "b" as clerk who ana
  expect result == "b, ana"
}}
"#
    ));
    // A manager who may take it from her opens it to the others.
    let w = w.replace(
        "  ask clerk(",
        "  access { release: [manager] }\n  ask clerk(",
    );
    all_pass(&format!(
        r#"{w}
test "a manager opens it" {{
  run a() as owner
  answer x with release as manager who mo
  answer x with provide "b" as clerk who di
  expect result == "b, di"
}}
"#
    ));
}

#[test]
fn an_item_laid_aside_leaves_room_for_another() {
    all_pass(&format!(
        r#"{DESK}
test "aside, and back when there is room" {{
  run report(store: "a", cents: 3) as owner
  run report(store: "b", cents: 9) as owner
  take fixes "a" as clerk who ana
  suspend fixes "a" as clerk who bo refused "ana"
  suspend fixes "a" as clerk who ana
  take fixes "b" as clerk who bo
  resume fixes "a" as clerk who ana refused "at most 1 taken"
  close fixes "b" done as clerk who bo
  resume fixes "a" as clerk who ana
  draft fixes "a" "half of it" as clerk who ana
  pass fixes "a" to "bo" fresh as clerk who ana
  close fixes "a" done as clerk who bo
  expect fixes.filter(f => f.state == "done").len == 2
}}
"#
    ));
}

#[test]
fn where_these_stand_is_said_by_the_compiler() {
    let p = |body: &str| format!("use roles {{ owner, clerk }}\n{body}");
    let w = "workflow a() -> Text { ask clerk -> x: Text { label: \"?\" } return x }\n";
    refused(
        &p("type F { s: Text }\nqueue q: F by s begin at once\n"),
        "is said of work that people take",
    );
    refused(
        &p("workflow a() -> Text { ask clerk -> x: Text { label: \"?\"  begin: yes } return x }"),
        "begin at once",
    );
    refused(
        &p(&format!(
            "{w}test \"t\" {{ run a() as owner  answer x with provide \"b\" fresh as clerk  expect result == \"b\" }}"
        )),
        "fresh",
    );
}

#[test]
fn the_list_goes_by_the_fields_of_the_work_and_the_next_piece_is_handed_over() {
    let d = folder("server", DESK);
    let s = serve(&d);
    for (id, cents) in [("L-1", 50), ("L-2", 700), ("L-3", 300)] {
        s.begin("letter", json!({"id": id, "cents": cents}));
    }
    let case = s.begin("claim", json!({"id": "C-1", "cents": 400}));
    for (store, cents) in [("a", 5), ("b", 9)] {
        s.begin("report", json!({"store": store, "cents": cents}));
    }

    // By a field of the work, the largest first; by a condition over it.
    let v = s.list("&who=ana&sort=-cents", 6);
    assert_eq!(ids(&v), ["L-2", "C-1", "L-3", "L-1"], "{v}");
    assert_eq!(v["items"][0]["value"]["store"], "b", "{v}");
    // Hers as it was put, and begun.
    assert_eq!(v["questions"][1]["claimed"]["who"], "ana", "{v}");
    assert!(!v["questions"][1]["claimed"]["begun"].is_null(), "{v}");
    let v = s.list(
        "&where=cents%20%3E%20100%20%26%26%20id%20!%3D%20%22L-3%22",
        2,
    );
    assert_eq!(ids(&v).len(), 2, "{v}");
    for (query, why) in [
        ("sort=price", "`price`"),
        ("where=price%20%3E%203", "`price`"),
        ("where=cents%20%3E", "where"),
        ("where=range(1%2C99999999).len%20%3E%203", "calls nothing"),
        ("begin=yes", "begin"),
    ] {
        let (code, v) = s.get(&format!("/worklist?as=clerk&{query}"));
        assert_eq!(code, 400, "{query}: {v}");
        assert!(v["error"].as_str().unwrap().contains(why), "{query}: {v}");
    }

    // One done, the next of the same run is theirs.
    let v = s.list(&format!("&who=ana&run={case}"), 1);
    let body = json!({"ask": v["questions"][0]["ask"], "answer": "provide", "value": "a tile",
        "as": "clerk", "who": "ana", "then": "case"});
    let (code, v) = s.post(&format!("/runs/{case}/answers"), body);
    assert_eq!(code, 200, "{v}");
    assert_eq!(v["next"]["step"], "claim/paid", "{v}");
    assert_eq!(v["next"]["claimed"]["who"], "ana", "{v}");
    // The run is over: there is no next.
    let body = json!({"ask": v["next"]["ask"], "answer": "approve", "as": "clerk", "who": "ana", "then": "case"});
    let (code, v) = s.post(&format!("/runs/{case}/answers"), body);
    assert_eq!((code, &v["next"]), (200, &Value::Null), "{v}");

    // The first of one step, begun; then another alike.
    let body = json!({"as": "clerk", "who": "bo", "begin": true, "step": "word", "sort": "-cents"});
    let (_, v) = s.post("/worklist/next", body);
    let first = v["next"].clone();
    assert_eq!(first["show"]["id"], "L-2", "{v}");
    assert!(!first["claimed"]["begun"].is_null(), "{v}");
    let to = format!("/runs/{}/answers", first["run"].as_str().unwrap());
    let body = |then: &str| json!({"ask": first["ask"], "answer": "provide", "value": "x", "as": "clerk", "who": "bo", "then": then});
    let (code, v) = s.post(&to, body("another"));
    assert_eq!(code, 400, "{v}");
    let (code, v) = s.post(&to, body("alike"));
    assert_eq!(
        (code, &v["next"]["step"]),
        (200, &json!("letter/word")),
        "{v}"
    );
    assert_eq!(v["next"]["claimed"]["who"], "bo", "{v}");

    // Laid aside with no limit, as it has no clock; still theirs.
    let held = &v["next"];
    let to = format!("/runs/{}/answers", held["run"].as_str().unwrap());
    let hand = |word: &str| json!({"ask": held["ask"], "answer": word, "as": "clerk", "who": "bo"});
    assert_eq!(s.post(&to, hand("suspend")).0, 200);
    let v = s.list("&who=bo&state=suspended", 1);
    assert_eq!(v["questions"][0]["show"], held["show"], "{v}");
    assert_eq!(s.post(&to, hand("resume")).0, 200);
    s.list("&who=bo&state=suspended", 0);

    // An item closed, the next of its queue taken and begun.
    let (code, v) = s.post("/carried/fixes/b/take", json!({"as": "clerk", "who": "cy"}));
    assert_eq!(code, 200, "{v}");
    let close = |then: &str| json!({"as": "clerk", "who": "cy", "then": then});
    let (code, v) = s.post("/carried/fixes/b/close", close("case"));
    assert_eq!(code, 400, "{v}");
    let (code, v) = s.post("/carried/fixes/b/close", close("alike"));
    assert_eq!(code, 200, "{v}");
    assert_eq!(v["next"]["value"]["store"], "a", "{v}");
    assert!(!v["next"]["in_hand"]["begun"].is_null(), "{v}");
}

#[test]
fn the_same_on_the_command_line() {
    let d = folder("cli", DESK);
    for (id, cents) in [("L-1", "50"), ("L-2", "700")] {
        let (id, cents) = (format!("id={id}"), format!("cents={cents}"));
        let args = [
            "run", ".", "letter", &id, &cents, "--as", "owner", "--runs", "runs", "--quiet",
        ];
        leash(&d, &args);
    }
    let me = ["--as", "clerk", "--who", "ana", "--runs", "runs"];
    let of = |word: &[&str], more: &[&str]| said(&leash(&d, &[word, &me[..], more].concat()));
    let out = of(&["worklist", "."], &["--sort", "-cents", "--json", "yes"]);
    let v: Value = serde_json::from_str(&out).unwrap_or_else(|e| panic!("{e}: {out}"));
    assert_eq!(ids(&v), ["L-2", "L-1"]);
    let out = of(
        &["worklist", "."],
        &["--where", "cents < 100", "--json", "yes"],
    );
    let v: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(ids(&v), ["L-1"]);
    let out = of(
        &["next", "."],
        &["--sort", "-cents", "--begin", "yes", "--json", "yes"],
    );
    let v: Value = serde_json::from_str(&out).unwrap_or_else(|e| panic!("{e}: {out}"));
    let first = match v["next"].is_null() {
        true => v,
        false => v["next"].clone(),
    };
    assert_eq!(first["show"]["id"], "L-2", "{first}");
    let run = first["run"].as_str().unwrap();
    let ask = first["ask"].as_str().unwrap();
    let args = [
        "answer",
        run,
        ask,
        "provide",
        "--value",
        "\"x\"",
        "--as",
        "clerk",
        "--who",
        "ana",
        "--then",
        "alike",
        "--program",
        ".",
    ];
    let out = said(&leash(&d, &args));
    assert!(out.contains("next: ") && out.contains("L-1"), "{out}");
}

const STAFF: &str = r#"
use roles { owner, clerk, manager }
type Staff { name: Text, role: Text, under: Text? }
fn staff() -> List<Staff> {
  [
    Staff { name: "ana", role: "clerk", under: "Mo" },
    Staff { name: "bo", role: "clerk", under: "mo" },
    Staff { name: "mo", role: "manager", under: "zoe" },
    Staff { name: "zoe", role: "owner", under: none },
  ]
}
people: staff()

workflow leave(starter: Text, days: Int) -> Text {
  ask manager(above(starter).first ?? "mo") -> ok: Approval {
    label: "May they go?"
    show: days
    pass to owner(above(starter).last ?? "zoe") after 2d
  }
  return "{work(ok).who}: {under("zoe").join(", ")}"
}
"#;

#[test]
fn whom_each_answers_to_is_known() {
    all_pass(&format!(
        r#"{STAFF}
test "their own boss, and then the boss of that one" {{
  run leave(starter: "ana", days: 3) as clerk who ana
  later 2d
  answer ok with approve as manager who mo refused "it is for owner"
  answer ok with approve as owner who zoe
  expect result == "zoe: mo, ana, bo"
  expect above("Ana") == ["mo", "zoe"]
  expect above("zoe") == []
}}
"#
    ));
    let with = |a: &str, b: &str| STAFF.replacen(a, b, 1);
    refused(
        &with("under: \"zoe\"", "under: \"ana\""),
        "`ana` answers to `ana` (`under`), by way of `mo`",
    );
    refused(
        &with("under: \"zoe\"", "under: \"zoey\""),
        "`mo` answers to `zoey` (`under`), who is none of the people (did you mean `zoe`?)",
    );
    let flat = STAFF
        .replace(", under: Text? }", " }")
        .replace(", under: \"Mo\"", "")
        .replace(", under: \"mo\"", "")
        .replace(", under: \"zoe\"", "")
        .replace(", under: none", "");
    refused(&flat, "a `Staff` does not say");
    refused(
        &STAFF.replace("people: staff()\n", ""),
        "`people: staff`, each with",
    );
    // Several bosses, and a program with a function of its own of that name.
    all_pass(
        r#"
use roles { owner, clerk }
type P { name: Text, role: Text, under: List<Text> }
fn staff() -> List<P> { [P { name: "a", role: "clerk", under: ["b", "c"] }, P { name: "b", role: "owner", under: ["d"] }, P { name: "c", role: "owner", under: ["d"] }, P { name: "d", role: "owner", under: [] }] }
people: staff()
workflow w() -> Text { return above("a").join(",") }
test "t" { run w() as owner who d  expect result == "b,c,d" }
"#,
    );
    all_pass(
        r#"
use roles { owner }
fn above(n: Int) -> Bool { n > 3 }
workflow w() -> Bool { return above(4) }
test "t" { run w() as owner  expect result }
"#,
    );
}

#[test]
fn a_workflow_says_at_its_head_what_it_holds() {
    let bank = r#"
use roles { owner, clerk }
type Account { id: Text, sum: Int }
memory accounts: Account by id
lock account(id: Text) guards accounts
lock till

workflow credit(id: Text, sum: Int) -> Int {
  label: "Credit an account"
  holds account(id) within 10m
  recall accounts(id) -> had
  let more = (had?.sum ?? 0) + sum
  remember accounts(id) { sum: more }
  return more
}
workflow look(id: Text) -> Int {
  holds account(id) shared
  recall accounts(id) -> had
  return had?.sum ?? 0
}
workflow slow(id: Text) -> Int {
  holds account(id), till
  ask clerk -> ok: Approval { label: "go on?" }
  run credit(id: id, sum: 1) -> now
  return now
}
"#;
    all_pass(&format!(
        r#"{bank}
test "it is had by what it plays, and given back" {{
  run slow(id: "a") as owner
  answer ok with approve as clerk
  expect result == 1
  run look(id: "a") as owner
  expect result == 1
}}
"#
    ));
    // It is a `hold` around all of its steps, and does what one does.
    let (head, block) = (
        "holds account(id) shared\n  recall accounts(id) -> had\n  return had?.sum ?? 0\n",
        "hold account(id) shared {\n  recall accounts(id) -> had\n  return had?.sum ?? 0\n}\n",
    );
    let shape = |src: &str| {
        let d = folder("plan", src);
        said(&leash(&d, &["plan", "."]))
            .lines()
            .filter(|l| l.contains("hold ") || l.contains("recall"))
            .map(str::trim)
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert!(bank.contains(head));
    assert_eq!(shape(bank), shape(&bank.replace(head, block)));
    let p = |body: &str| {
        format!("use roles {{ owner }}\nlock till\nworkflow a() -> Int {{ {body} }}\n")
    };
    for (body, why) in [
        (
            "let x = 1  holds till  return x",
            "`holds` stands above the steps",
        ),
        (
            "holds till  holds till  return 1",
            "says once what it holds",
        ),
        (
            "holds till { return 1 }",
            "for some of its steps, `hold account(id) { ... }`",
        ),
        (
            "holds till else { fail \"x\" } return 1",
            "to do something else then",
        ),
        ("holds: till  return 1", "said with no `:`"),
        ("holds tll  return 1", "did you mean `till`?"),
    ] {
        refused(&p(body), why);
    }
}
