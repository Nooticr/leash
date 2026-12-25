//! Signals that belong together: a wait inside a run for one of each
//! (`wait for signal order and payment where ...`), and a batch that begins
//! its run once there is enough (`gather 1d until orders.len >= 3`).

use leash::inbox::{FileInbox, Inbox, Signal};
use leash::Program;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex};

const HEAD: &str = r#"
use roles { owner }

type Order { id: Text  item: Text }
type Payment { order: Text  cents: Int }
signal order: Order
signal payment: Payment
signal packed: Text
"#;

const SHIP: &str = r#"
workflow ship(item: Text = "hat") -> Text {
  wait for signal order and payment
    where payment.order == order.id && order.item == item
    timeout 3d -> order, payment
  if order == none || payment == none { return "nothing" }
  return "{order.id} {payment.cents} by {received(payment).by}"
}
"#;

fn with(src: &str) -> String {
    format!("{HEAD}{src}")
}

fn plays(src: &str) {
    let src = with(src);
    let program = Program::parse(&src).unwrap_or_else(|e| panic!("{}\n{src}", e.join("\n")));
    for r in program.test() {
        let why = r.failures.join("\n");
        assert!(r.failures.is_empty(), "test \"{}\":\n{why}\n{src}", r.name);
    }
}

fn refused(src: &str, why: &str) {
    let src = with(src);
    match Program::parse(&src) {
        Ok(_) => panic!("accepted, but should be refused for: {why}\n{src}"),
        Err(errs) => assert!(
            errs.iter().any(|e| e.contains(why)),
            "refused, but not for `{why}`:\n{}\n{src}",
            errs.join("\n")
        ),
    }
}

#[test]
fn it_takes_one_of_each_that_belong_together() {
    plays(&format!(
        r#"{SHIP}
test "whichever comes first, and not the others" {{
  signal payment(Payment {{ order: "9", cents: 1 }})
  signal payment(Payment {{ order: "7", cents: 12 }})
  signal order(Order {{ id: "8", item: "hat" }})
  signal order(Order {{ id: "9", item: "shoe" }})
  signal order(Order {{ id: "7", item: "hat" }})
  run ship() as owner
  expect result == "7 12 by owner"
}}
test "one of them alone is not enough" {{
  signal order(Order {{ id: "7", item: "hat" }})
  run ship() as owner
  later 1d
  expect waiting
}}
test "none is given when the time is over" {{
  signal order(Order {{ id: "7", item: "hat" }})
  signal payment(Payment {{ order: "8", cents: 12 }})
  run ship() as owner
  later 4d
  expect result == "nothing"
}}
"#
    ));
}

/// The set that is whole first is taken first; what did not fit is still
/// there for the next wait, and what was taken is not taken again.
#[test]
fn the_next_wait_takes_the_next_of_them() {
    plays(
        r#"
workflow all() -> List<Text> {
  sent = for n in [1, 2] {
    wait for signal order and payment where p.order == o.id timeout 1d -> o, p
    if o == none || p == none { yield "{n}: nothing" }
    else { yield "{n}: {o.id} {p.cents}" }
  }
  return sent
}
test "two sets" {
  signal order(Order { id: "a", item: "hat" })
  signal order(Order { id: "b", item: "hat" })
  signal payment(Payment { order: "b", cents: 2 })
  signal payment(Payment { order: "a", cents: 1 })
  run all() as owner
  expect result == ["1: b 2", "2: a 1"]
}
test "one set" {
  signal payment(Payment { order: "b", cents: 2 })
  signal order(Order { id: "a", item: "hat" })
  signal order(Order { id: "b", item: "hat" })
  run all() as owner
  later 2d
  expect result == ["1: b 2", "2: nothing"]
}
"#,
    );
}

/// Three of them, with no condition; as a way of a race, with no end of its
/// own; and what a losing way had taken is given back.
#[test]
fn it_may_be_one_way_of_a_race() {
    plays(
        r#"
workflow both() -> Text {
  first = race {
    wait for signal order and payment where p.order == o.id -> o, p
    yield "{o.id} for {p.cents}"
  } or {
    wait 2h
    yield "too late"
  }
  wait for signal packed timeout 1h -> how
  wait for signal order timeout 1h -> left
  return "{first}, {how ?? "not packed"}, {left?.id ?? "none"} left"
}
workflow three() -> Text {
  wait for signal order and payment and packed timeout 1h -> a, b, c
  if a == none || b == none || c == none { return "-" }
  return "{a.id} {b.cents} {c}"
}
test "in time" {
  signal order(Order { id: "7", item: "hat" })
  signal payment(Payment { order: "7", cents: 5 })
  signal packed("box")
  run both() as owner
  later 2h
  expect result == "7 for 5, box, none left"
}
test "half of it" {
  signal order(Order { id: "7", item: "hat" })
  run both() as owner
  later 5h
  expect result == "too late, not packed, 7 left"
}
test "any three" {
  signal packed("box")
  signal order(Order { id: "7", item: "hat" })
  signal payment(Payment { order: "8", cents: 5 })
  run three() as owner
  expect result == "7 5 box"
}
"#,
    );
}

#[test]
fn what_it_cannot_say_is_said_when_it_is_written() {
    let one = |step: &str| format!("workflow w() -> Int {{\n  {step}\n  return 1\n}}\n");
    refused(
        &one(
            "wait for signal order and payment where payment.order == order.id timeout 1d -> order",
        ),
        "each signal it waits for has a name",
    );
    refused(
        &one("wait for signal order and paymnt timeout 1d -> o, p"),
        "`wait for signal paymnt`: no signal of that name (did you mean `payment`?)",
    );
    refused(
        &one("wait for signal order and order timeout 1d -> o, p"),
        "`order` is there twice, and it waits for one of each",
    );
    refused(
        &one("wait for signal order and payment where o.item == \"hat\" timeout 1d -> o, p"),
        "does not read `p`: which `payment` belongs to the others is not said",
    );
    refused(
        &one("wait for signal order and payment where p.order == o.name timeout 1d -> o, p"),
        "Order has no field `name`",
    );
    refused(
        &one("wait for signal order and payment where payment.order == o.id timeout 1d -> o, p"),
        "`payment` is read before anything produces it: the signal is `p` here",
    );
    refused(
        &one("wait for signal order or payment timeout 1d -> o"),
        "the first of several signals is a `race`",
    );
    refused(
        &one("wait for signal order and payment -> o, p"),
        "a wait for a signal has an end",
    );
    refused(
        "workflow w() -> Text {\n  wait for signal order and payment timeout 1d -> o, p\n  return o.id\n}\n",
        "may be none",
    );
    refused(
        "workflow w(all: List<Order>) -> Int {\n  on signal order as owner gather 1d until 3 > 2\n  return 1\n}\n",
        "does not read `all`",
    );
    refused(
        "workflow w(all: List<Order>) -> Int {\n  on signal order as owner gather 1d until all.len\n  return 1\n}\n",
        "`gather ... until all.len`",
    );
    refused(
        "workflow w(all: List<Order>) -> Int {\n  on signal order as owner gather until all.len > 2\n  return 1\n}\n",
        "`gather` takes a duration, and may say what is enough before it is over",
    );
}

/// What CloudEvents calls the parts of an event is told by its name here.
#[test]
fn what_an_event_says_of_itself_is_pointed_at() {
    let on = |read: &str| {
        format!("workflow w(o: Order) -> Text {{\n  on signal order as owner skip o when received(o).{read} == \"x\"\n  return o.id\n}}\n")
    };
    let schema = "what else an event says of itself is in `.attributes.get(\"dataschema\")`";
    refused(&on("data_schema"), schema);
    let kind = "is in `.attributes.get(\"datacontenttype\")`, a `Text?`";
    refused(&on("datacontenttype"), kind);
    refused(
        &on("raw"),
        "one declared as a `Text` is given it as it came",
    );
    plays(
        r#"
workflow w(o: Order) -> Text {
  on signal order as owner skip o when (received(o).attributes.get("dataschema") ?? "v1") == "v0"
  return received(o)?.attributes?.get("datacontenttype") ?? "json"
}
test "json" {
  run w from signal order(Order { id: "1", item: "hat" })
  expect result == "json"
}
test "a schema of its own" {
  run w from signal order(Order { id: "1", item: "hat" }) { attributes: Map { "datacontenttype": "text/csv" } }
  expect result == "text/csv"
}
test "an old one" {
  run w from signal order(Order { id: "1", item: "hat" }) { attributes: Map { "dataschema": "v0" } }
  expect refused
}
"#,
    );
}

/// A folder with one program, and the runs played of it by processes.
struct Desk(PathBuf);

impl Desk {
    fn new(name: &str, src: &str) -> Desk {
        let dir = std::env::temp_dir().join(format!("leash-several-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("main.leash"), with(src)).unwrap();
        Desk(dir)
    }
    fn leash(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_leash"))
            .current_dir(&self.0)
            .args(args)
            .stdin(Stdio::null())
            .env("LEASH_HOME", self.0.join("home"))
            .output()
            .unwrap()
    }
    fn run(&self) -> Output {
        self.leash(&["run", "main.leash", "--journal", "r.jsonl", "--as", "owner"])
    }
    fn put(&self, n: u64, signal: &str, value: Value) {
        let journal = self.0.join("r.jsonl").to_string_lossy().to_string();
        let s = json!({"signal": signal, "id": format!("s-{n}"), "value": value,
            "at": leash::inbox::now_ms(), "n": n, "by": "owner"});
        let inbox = FileInbox::beside(&journal);
        assert!(inbox.put(&Signal::from_json(&s).unwrap()).unwrap());
    }
    fn events(&self) -> Vec<Value> {
        let text = std::fs::read_to_string(self.0.join("r.jsonl")).unwrap_or_default();
        text.lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect()
    }
    fn taken(&self) -> Vec<String> {
        let all = self.events();
        let of = all.iter().filter(|e| e["kind"] == "signal.received");
        of.filter_map(|e| e["data"]["id"].as_str().map(String::from))
            .collect()
    }
    fn result(&self) -> String {
        let all = self.events();
        let done = all.iter().rfind(|e| e["kind"] == "run.done");
        let out = done.and_then(|e| e["data"]["output"].as_str());
        out.unwrap_or_default().to_string()
    }
    fn owed(&self) -> (Vec<String>, Vec<String>) {
        let src = std::fs::read_to_string(self.0.join("main.leash")).unwrap();
        let p = Program::parse(&src).unwrap();
        let a = p.audit(self.0.join("r.jsonl").to_str().unwrap()).unwrap();
        (a.problems, a.remaining)
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn told(o: &Output) -> String {
    let of = |b: &[u8]| String::from_utf8_lossy(b).to_string();
    format!("{}{}", of(&o.stdout), of(&o.stderr))
}

/// Parked until the last of them is there, and killed after any line of its
/// journal, a run has the set whole or not at all.
#[test]
fn a_run_picked_up_has_all_of_them_or_none() {
    let d = Desk::new("cut", SHIP);
    let out = told(&d.run());
    assert!(out.contains("order") && out.contains("payment"), "{out}");
    d.put(1, "payment", json!({"order": "7", "cents": 3}));
    d.put(2, "order", json!({"id": "6", "item": "hat"}));
    d.run();
    assert_eq!(d.taken(), Vec::<String>::new(), "{:#?}", d.events());
    assert_eq!(d.owed().0, Vec::<String>::new());
    // By the time it is played again, the set of 8 is there as well: its
    // order came before the one of 7, and its payment after.
    d.put(20, "order", json!({"id": "8", "item": "hat"}));
    d.put(3, "order", json!({"id": "7", "item": "hat"}));
    std::thread::sleep(std::time::Duration::from_millis(3));
    d.put(21, "payment", json!({"order": "8", "cents": 1}));
    d.put(4, "payment", json!({"order": "7", "cents": 9}));
    let out = d.run();
    assert!(out.status.success(), "{}", told(&out));
    assert_eq!(d.result(), "7 3 by owner");
    assert_eq!(d.taken(), ["s-3", "s-1"]);

    let file = d.0.join("r.jsonl");
    let whole = std::fs::read_to_string(&file).unwrap();
    let lines: Vec<&str> = whole.lines().collect();
    for cut in 1..=lines.len() {
        for beside in std::fs::read_dir(&d.0).unwrap().flatten() {
            let name = beside.file_name().to_string_lossy().to_string();
            if name.starts_with("r.jsonl") || name.starts_with(".board") {
                let _ = std::fs::remove_file(beside.path());
            }
        }
        std::fs::write(&file, format!("{}\n", lines[..cut].join("\n"))).unwrap();
        let out = d.run();
        let when = format!("cut after line {cut}: {}", lines[cut - 1]);
        assert!(out.status.success(), "{when}: {}", told(&out));
        assert_eq!(d.result(), "7 3 by owner", "{when}");
        assert_eq!(d.taken(), ["s-3", "s-1"], "{when}");
        assert_eq!(d.owed(), (vec![], vec![]), "{when}");
    }
}

// ------------------------------------------------------ gather ... until

type Log = Arc<Mutex<Vec<leash::runtime::Spawn>>>;

/// Begins nothing: remembers what it was asked, and writes the first line of
/// the journal, as a run that begins does.
fn beginner(runs: &Path, log: Log) -> impl Fn(&leash::runtime::Spawn) -> Result<(), String> {
    let runs = runs.to_path_buf();
    move |req| {
        log.lock().unwrap().push(req.clone());
        std::fs::write(runs.join(format!("{}.jsonl", req.id)), "{}\n").unwrap();
        Ok(())
    }
}

fn paid(d: &Desk, n: u64, cents: i64, at: u64) {
    let s = json!({"signal": "payment", "id": format!("p-{n}"), "at": at, "n": n, "by": "owner",
        "value": {"order": format!("{n}"), "cents": cents}});
    let inbox = FileInbox(d.0.join("signals"));
    assert!(inbox.put(&Signal::from_json(&s).unwrap()).unwrap());
}

fn given(log: &Log) -> Vec<Vec<i64>> {
    let cents = |run: &leash::runtime::Spawn| {
        let all = run.inputs["all"].as_array().unwrap().iter();
        all.map(|p| p["cents"].as_i64().unwrap()).collect()
    };
    log.lock().unwrap().iter().map(cents).collect()
}

/// A batch begins with the first of them that are enough, whoever looks and
/// however many are there by then; what is over the window goes as it is.
#[test]
fn a_batch_begins_once_there_is_enough() {
    let src = r#"
workflow bank(all: List<Payment>) -> Int {
  on signal payment as owner gather 1d until all.len >= 3 || all.map(p => p.cents).sum >= 100
  return all.len
}
"#;
    let d = Desk::new("enough", src);
    let p = Program::parse(&with(src)).unwrap();
    let t0 = leash::inbox::now_ms() - 80_000_000;
    let log = Log::default();
    let begin = beginner(&d.0, log.clone());
    let look = |at: u64| {
        leash::events::tick(&p, &d.0, t0 + at, &begin)
            .unwrap()
            .len()
    };
    paid(&d, 1, 10, t0);
    paid(&d, 2, 10, t0 + 1_000);
    assert_eq!(look(2_000), 0);
    let held = leash::events::held(&p, &d.0, t0 + 2_000);
    assert_eq!(held[0]["waiting"], 2);
    let until = "all.len >= 3 || all.map(p => p.cents).sum >= 100";
    assert_eq!(held[0]["until"], until);
    // Five are there when it is looked at next: three, one that is enough
    // alone, and one that waits.
    paid(&d, 3, 10, t0 + 3_000);
    paid(&d, 4, 500, t0 + 4_000);
    paid(&d, 5, 20, t0 + 5_000);
    assert_eq!(look(6_000), 2);
    assert_eq!(given(&log), [vec![10, 10, 10], vec![500]]);
    let origin = log.lock().unwrap()[0].origin.clone();
    assert_eq!(origin["until"], until);
    assert_eq!(origin["gathered"], 3);
    assert_eq!(look(7_000), 0);
    // The day is over for the last of them.
    assert_eq!(look(5_000 + 86_400_000), 1);
    assert_eq!(given(&log).last().unwrap(), &[20]);
    assert_eq!(log.lock().unwrap()[2].origin["until"], Value::Null);
}

/// `at most` holds back a batch that is enough, too, and what waits is taken
/// in the same order after it.
#[test]
fn enough_waits_for_room_as_the_window_does() {
    let src = r#"
workflow bank(all: List<Payment>) -> Int {
  on signal payment as owner gather 1d until all.len == 2 at most 1 per hour skip p when p.cents == 0
  return all.len
}
"#;
    let d = Desk::new("room", src);
    let p = Program::parse(&with(src)).unwrap();
    let t0 = leash::inbox::now_ms() - 80_000_000;
    let log = Log::default();
    let begin = beginner(&d.0, log.clone());
    let look = |at: u64| {
        leash::events::tick(&p, &d.0, t0 + at, &begin)
            .unwrap()
            .len()
    };
    for (n, cents) in [(1, 1), (2, 0), (3, 3), (4, 4), (5, 5), (6, 6)] {
        paid(&d, n, cents, t0 + n * 1_000);
    }
    assert_eq!(look(10_000), 1);
    assert_eq!(look(20_000), 0);
    assert_eq!(look(3_700_000), 1);
    assert_eq!(given(&log), [vec![1, 3], vec![4, 5]]);
}

/// From the command line: the one that makes it enough begins the run.
#[test]
fn the_signal_that_makes_it_enough_begins_the_run() {
    let src = r#"
workflow bank(all: List<Payment>) -> Text {
  on signal payment as owner gather 1d until all.len >= 2
  return "{all.len} payments, {all.map(p => p.cents).sum} cents"
}
"#;
    let d = Desk::new("emit", src);
    let emit = |cents: i64| {
        let value = json!({"order": "1", "cents": cents}).to_string();
        let args = ["emit", "main.leash", "payment", "--value", &value];
        let out = d.leash(&[&args[..], &["--as", "owner", "--runs", "runs"]].concat());
        assert!(out.status.success(), "{}", told(&out));
        told(&out)
    };
    let first = emit(1);
    assert!(
        first.contains("a run begins once `all.len >= 2` holds") && !first.contains("began bank"),
        "{first}"
    );
    let second = emit(2);
    assert!(second.contains("began bank as owner"), "{second}");
    let runs = || std::fs::read_dir(d.0.join("runs")).unwrap().flatten();
    let journal = runs().map(|f| f.path()).find(|p| {
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        name.starts_with("gather-bank-") && name.ends_with(".jsonl")
    });
    let journal = journal.expect("the run's journal");
    for _ in 0..200 {
        let text = std::fs::read_to_string(&journal).unwrap_or_default();
        if text.contains("2 payments, 3 cents") {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    panic!("{}", std::fs::read_to_string(&journal).unwrap_or_default());
}
