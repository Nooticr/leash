//! What came to light in the eighteenth outside round: what its readers found
//! wrong, and what several of them missed (compare/published/README.md).

use leash::Program;

fn accepted(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")))
}

#[allow(dead_code)]
fn refused(src: &str, why: &str) {
    match Program::parse(src) {
        Ok(_) => panic!("accepted, but should be refused for: {why}\n{src}"),
        Err(errs) => assert!(
            errs.iter().any(|e| e.contains(why)),
            "refused, but not for `{why}`:\n{}",
            errs.join("\n")
        ),
    }
}

fn folder(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("leash-19-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn plays(src: &str) {
    for r in accepted(src).test() {
        assert_eq!(r.failures.join("\n"), "", "test \"{}\"", r.name);
    }
}

/// A hook holds for the workflows called inside, and reads the names of the
/// one that says it: it showed `{?}`, and a signal of it was lost.
#[test]
fn a_hook_reads_the_names_of_the_workflow_that_says_it() {
    plays(
        r#"use roles { owner }
agent a { provider: http url: "http://a.invalid" }
api s { url: "http://s.invalid"  tool charge(cents: Int) -> Text once post "/c" "Charges." }
signal seen: Text
workflow outer(n: Int, limit: Int) -> Text {
  before task { notify owner "before task {n}" }
  before workflow { emit seen("begins with {n}") }
  after workflow { notify owner "over {n}" }
  on event task.done { notify owner "event {n}" }
  on fail { notify owner "on fail {n}: {failure_reason}" ask owner "Go on with {n}?" { retry | abort } }
  gate tool_call s.charge { require limit > 100 }
  run inner(limit: 7) -> y
  return y
}
workflow inner(limit: Int) -> Text {
  task t -> x: Int { by: a goal: "g" ensure x > 0 }
  let lanes = for i in [1, 2] parallel 2 { call charge(cents: i) -> r: Text  yield r }
  return "{x} {lanes.len} {limit}"
}
/// One deeper still.
workflow far(n: Int) -> Text {
  before task { notify owner "far {n}" }
  run outer(n: n + 1, limit: 500) -> y
  return y
}
workflow strict(limit: Int) -> Text {
  gate tool_call s.charge { require limit > 100 }
  run inner(limit: 900) -> y
  return y
}
main() -> Text { run outer(n: 7, limit: 500) -> y  return y }
test "each of them" {
  run main() as owner
  task t returns 1
  tool charge returns "ok"
  expect notified owner "before task 7"
  expect notified owner "event 7"
  expect notified owner "over 7"
  expect emitted seen("begins with 7") 2 times
  expect result == "1 2 7"
}
test "two of them, each its own" {
  run far(n: 1) as owner
  task t returns 1
  tool charge returns "ok"
  expect notified owner "far 1"
  expect notified owner "before task 2"
  expect result == "1 2 7"
}
test "a failure in the inner one" {
  run main() as owner
  task t returns 0
  expect notified owner "on fail 7: ensure failed: x > 0 (x is 0)"
  expect waiting
}
test "a gate is not passed by a value of the same name inside" {
  run strict(limit: 5) as owner
  task t returns 1
  expect !called charge
  expect failed "blocked by gate"
}
"#,
    );
}

/// `expires in 2h` of a queue is said of every item that says no time of its
/// own: one from outside had none, and stayed for ever.
#[test]
fn an_item_from_outside_expires_as_its_queue_says() {
    use leash::board::MemoryBoard;
    use serde_json::json;
    let p = accepted(
        r#"use roles { owner }
type Ride { id: Text, from: Text }
queue rides: Ride by id expires in 2h to missed
queue missed: Ride by id
workflow order(ride: Ride) -> Text { add rides ride  return ride.id }
main() -> Text { return "x" }
"#,
    );
    let b = MemoryBoard::default();
    let ride = |id: &str| json!({"id": id, "from": "Oslo"});
    let post = |body: serde_json::Value| {
        leash::keep_admin::route(&p.file, &b, None, "POST", &["carried", "rides"], "", &body)
    };
    let before = leash::inbox::now_ms();
    leash::keep_admin::add(&p.file, &b, "rides", &ride("a"), None, "", false).unwrap();
    assert_eq!(post(json!({"item": ride("b")})).0, 200);
    let own = json!({"item": ride("c"), "expires": "2099-01-01", "due": "2098-01-01", "priority": "high"});
    assert_eq!(post(own).0, 200);
    let (code, said) = post(json!({"item": ride("d"), "expire": "2099-01-01"}));
    assert_eq!(code, 400, "{said}");
    assert!(
        said.to_string().contains("`expire` is not said of an item"),
        "{said}"
    );
    let (code, said) = post(json!({"item": ride("d"), "priority": "highest"}));
    assert_eq!(code, 400, "{said}");
    let get = |id: &str| {
        let (_, all) = leash::keep_admin::route(
            &p.file,
            &b,
            None,
            "GET",
            &["carried", "rides"],
            "",
            &json!({}),
        );
        let all = all["items"].as_array().unwrap().clone();
        all.into_iter()
            .find(|i| i["id"] == id)
            .unwrap_or_else(|| panic!("no {id}"))
    };
    for id in ["a", "b"] {
        let at = get(id)["expires"].as_str().unwrap().to_string();
        let at = chrono::DateTime::parse_from_rfc3339(&at)
            .unwrap()
            .timestamp_millis() as u64;
        assert!(
            (before + 7_199_000..before + 7_260_000).contains(&at),
            "{id}: {at}"
        );
    }
    assert!(get("c")["expires"]
        .as_str()
        .unwrap()
        .starts_with("2099-01-01"));
    assert_eq!(get("c")["priority"], "high");
}

/// A list of a run's own that is added to a thousand times was written whole
/// a thousand times on its record.
#[test]
fn a_long_list_of_a_run_is_written_as_what_was_added() {
    let src = r#"use roles { owner }
signal go_on: Int
notes book per run { seen: List<Int> = []  last: Text = "" }
workflow main() -> Text {
  for i in range(1, 500) { note book.seen += i }
  let half = book.seen.sum
  for i in range(1, 3) parallel 3 { note book.seen += [i, i]  yield i }
  wait for signal go_on timeout 1d -> more
  note book.seen += more ?? 0
  return "{half} {book.seen.len} {book.seen.sum} {book.seen.last}"
}
test "x" {
  run main() as owner
  signal go_on(7)
  expect result == "125250 507 125269 7"
  expect book.seen.len == 507
}
"#;
    plays(src);
    // From a record, played again from where it waits.
    use leash::inbox::{FileInbox, Inbox, Signal};
    use serde_json::json;
    let dir = std::env::temp_dir().join(format!("leash-long-list-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("r1.jsonl").to_str().unwrap().to_string();
    let p = accepted(src);
    let play = || {
        let none = json!({});
        let on = leash::Engine::live(&p).journal(&path);
        let on = on.inbox(FileInbox::beside(&path));
        on.run(None, &none, &none, "owner").unwrap().outcome
    };
    assert!(matches!(play(), leash::Outcome::Waiting));
    let kept = &leash::status(&path).unwrap()["notes"]["book"];
    let kept = kept.pointer("/seen/value").unwrap_or(&kept["seen"]);
    assert_eq!(kept.as_array().unwrap().len(), 506);
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.len() < 400_000, "{} bytes", text.len());
    let s = json!({"signal": "go_on", "id": "g", "value": 7, "at": leash::inbox::now_ms(), "by": "owner"});
    assert!(FileInbox::beside(&path)
        .put(&Signal::from_json(&s).unwrap())
        .unwrap());
    let leash::Outcome::Done(out) = play() else {
        panic!("it waits still")
    };
    assert_eq!(out, "125250 507 125269 7");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A failure has a title, and the step it came from, in the program and in
/// the status of its run; so has its kind, which had been left out there.
#[test]
fn a_failure_says_its_title_and_its_step() {
    let src = r#"use roles { owner }
api s { url: "http://s.invalid"  tool price(sku: Text) -> Int reads get "/p/{sku}" "Its price." }
workflow stock(sku: Text) -> Int { fail "no {sku} left in the shed" as validation code "out_of_stock" title "Out of stock" }
workflow quote() -> Text {
  x = try { call price(sku: "a") -> cents: Int  yield cents } on fail when failure_step == "cents" { notify owner "{failure_title}, {failure_step}" skip }
  return work(x).failure?.step ?? "none"
}
main() -> Text {
  x = try { run stock(sku: "a") -> n  yield n } on fail when failure_title == "Out of stock" { notify owner "{failure_title}: {failure_code}" skip }
  let f = work(x).failure
  fail "{f?.title ?? "none"}: {f?.reason ?? ""}" as declined title "Nothing to sell"
}
test "read by the one who called it" {
  run main() as owner
  expect notified owner "Out of stock: out_of_stock"
  expect failed "Out of stock: no a left in the shed"
}
test "a service says its own title" {
  run quote() as owner
  tool price fails "HTTP 409: {\"title\": \"Sold out\", \"detail\": \"none left\"}"
  expect notified owner "Sold out, cents"
  expect result == "cents"
}
"#;
    plays(src);
    let p = accepted(src);
    let at = folder("title").join("r.jsonl");
    let none = serde_json::json!({});
    let outcome = leash::Engine::live(&p)
        .journal(&at.to_string_lossy())
        .run(None, &none, &none, "owner")
        .unwrap()
        .outcome;
    assert!(matches!(outcome, leash::Outcome::Failed(..)), "{outcome:?}");
    let s = leash::status(&at.to_string_lossy()).unwrap();
    assert_eq!(s["failure"]["kind"], "declined", "{s}");
    assert_eq!(s["failure"]["title"], "Nothing to sell");
    let run = s["steps"].as_array().unwrap().iter();
    let run = run
        .map(|s| &s["failure"])
        .find(|f| f["code"] == "out_of_stock");
    assert_eq!(run.expect("a step that failed")["kind"], "validation");

    refused(
        r#"type Failure { sku: Text }
main() -> Text { try { fail Failure { sku: "a" } } on fail { skip }  return "x" }"#,
        "reason",
    );
}

/// The time of a budget is that of the calls too, in a run and in a test.
#[test]
fn the_time_of_a_budget_is_spent_by_calls_too() {
    let src = r#"use roles { owner }
agent a { provider: http url: "http://a.invalid" }
api slow { url: "http://s.invalid"  tool answer(after: Int) -> Text reads get "/after" "Answers after a while." }
main() -> Text {
  budget { time: 5s }
  all = for i in range(1, 5) { call answer(after: i) -> a: Text  yield a }
  return "{all.len} answers"
}
workflow asks() -> Text {
  budget { time: 5s }
  all = for i in range(1, 5) { task t -> x: Text { by: a goal: "Say {i}" ensure x.len > 0 } yield x }
  return "{all.len} answers"
}
test "calls" {
  run main() as owner
  tool answer takes 2s returns "here"
  later 2s later 2s later 2s
  expect failed "the workflow's time is spent"
  expect called answer 3 times
}
test "turns" {
  run asks() as owner
  task t takes 2s returns "here"
  later 2s later 2s later 2s
  expect failed "budget exceeded"
}
"#;
    plays(src);
    plays(
        &src.replace("time: 5s", "time: 11s")
            .replace(
                "expect failed \"the workflow's time is spent\"\n  expect called answer 3 times",
                "later 2s later 2s  expect result == \"5 answers\"",
            )
            .replace(
                "expect failed \"budget exceeded\"",
                "later 2s later 2s  expect result == \"5 answers\"",
            ),
    );
}

/// Passed on, a question and an item are in the hands of the one named, as
/// their own role; not as that of whoever passed them on.
#[test]
fn what_is_passed_on_says_the_role_of_who_has_it_now() {
    let src = r#"use roles { owner, partner, manager }
STAFF
type Audit { society: Text }
queue visits: Audit by society for ROLES
main() -> Text {
  access { run: [owner] }
  add visits Audit { society: "BS" }
  ask ROLES -> plan: Text { label: "The plan?" }
  return plan
}
"#;
    let staff = "type Staff { name: Text, roles: List<Text> }\nimport \"staff.json\" as staff: List<Staff>\npeople: staff";
    for (name, staff, roles, now) in [
        ("one", "", "partner", serde_json::json!("partner")),
        ("two", "", "partner, manager", serde_json::json!(null)),
        (
            "staff",
            staff,
            "partner, manager",
            serde_json::json!("manager"),
        ),
    ] {
        let dir = folder(&format!("passed-{name}"));
        let src = src.replace("STAFF", staff).replace("ROLES", roles);
        std::fs::write(dir.join("main.leash"), src).unwrap();
        let people = r#"[{"name":"sam","roles":["partner"]},{"name":"jo","roles":["manager"]}]"#;
        std::fs::write(dir.join("staff.json"), people).unwrap();
        let leash = |args: &[&str]| {
            let out = std::process::Command::new(env!("CARGO_BIN_EXE_leash"))
                .args(args)
                .current_dir(&dir)
                .output()
                .unwrap();
            let said = String::from_utf8_lossy(&out.stdout).to_string();
            let err = String::from_utf8_lossy(&out.stderr).to_string();
            (said, err)
        };
        leash(&["run", ".", "--as", "owner", "--journal", "runs/a.jsonl"]);
        let sam = ["--as", "partner", "--who", "sam"];
        let hand = |args: &[&str]| leash(&[args, &sam].concat());
        let one = hand(&["answer", "runs/a.jsonl", "1.2", "pass", "jo"]);
        let two = hand(&[
            "carried", ".", "visits", "pass", "BS", "jo", "--runs", "runs",
        ]);
        let role = now.as_str().unwrap_or("partner");
        let list = [
            "worklist", ".", "--as", role, "--who", "jo", "--runs", "runs",
        ];
        let (all, _) = leash(&[&list[..], &["--json", "yes"]].concat());
        let v: serde_json::Value = serde_json::from_str(&all).unwrap_or_default();
        for held in [&v["questions"][0]["claimed"], &v["items"][0]["in_hand"]] {
            assert_eq!(held["who"], "jo", "{one:?} {two:?}\n{all}");
            assert_eq!(held["by"], now, "{name}: {held}");
            assert_eq!(held["from"], "sam");
        }
    }
}
