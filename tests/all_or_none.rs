//! `together { ... }`: what its steps keep and say is all kept and said, or
//! nothing is.

use leash::Program;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Every test of the program passes.
fn passes(src: &str) {
    let p = Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")));
    assert!(!p.file.tests.is_empty());
    for t in &p.file.tests {
        let got = leash::testing::run_test(&p.file, &p.plan, t);
        assert!(got.failures.is_empty(), "{}: {:?}", t.name, got.failures);
    }
}

const SHOP: &str = r#"
use roles { owner, clerk }

type Order { id: Text, sku: Text, count: Int }
type Pick { id: Text, sku: Text }
queue orders: Order by id
queue picks: Pick by id
notes shop { left: Int = 10, sold: List<Text> = [] }
signal packed: Order

workflow pack() -> Int {
  done = for o in orders.ready {
    let rest = shop.left - o.count
    together {
      close orders o done
      note shop.left = rest
      note shop.sold += o.id
      let tag = uuid()
      if o.count > 1 {
        for i in [1, 2] { add picks Pick { id: "{o.id}-{i}"  sku: o.sku } priority high }
      } else {
        add picks Pick { id: o.id  sku: o.sku }
      }
      emit packed(Order { ...o })
    }
    yield tag
  }
  return done.len
}

workflow bad() -> Text {
  for o in orders.ready {
    together {
      note shop.left -= 1
      note shop.left -= 1
      emit packed(Order { ...o })
      close orders o done
      close picks Pick { id: "none"  sku: "x" } done
    }
  }
  return "x"
}

workflow hears(o: Order) -> Text {
  on signal packed as clerk
  return o.id
}

test "all of it" {
  given queue orders has [{ id: "a", sku: "lamp", count: 2 }, { id: "b", sku: "bulb", count: 1 }]
  run pack() as owner
  expect result == 2
  expect shop.left == 7
  expect shop.sold == ["a", "b"]
  expect picks.map(p => p.id) == ["a-1", "a-2", "b"]
  expect orders.filter(o => o.state == "done").len == 2
  expect emitted packed 2 times
  expect begun hears 2 times
}

test "none of it" {
  given queue orders has [{ id: "a", sku: "lamp", count: 2 }]
  run bad() as owner
  expect failed "nothing of it was kept or said"
  expect shop.left == 10
  expect emitted packed 0 times
  expect orders.first.state == "deferred"
}
"#;

/// A queue, notes, ids, a loop, an `if` and a signal; and a block whose last
/// step is refused.
#[test]
fn all_of_it_or_none() {
    passes(SHOP);
}

/// In a `try`, under a lock, by several branches at once, with nothing to
/// keep, and with work put off and set aside.
#[test]
fn inside_other_steps() {
    passes(
        r#"
use roles { owner }
type Job { id: Text, n: Int }
queue jobs: Job by id
queue bills: Job by id
queue odd: Job by id
notes shop { left: Int = 10, last: Text = "" }
signal billed: Job
lock till

// refused by a `when` of the queue inside the block, taken as a value
workflow tried(j: Job) -> Text {
  got = try {
    together {
      add bills j
      note shop.left -= j.n
      close jobs Job { id: "nobody"  n: 1 } done
    }
    yield "kept"
  } on fail { skip }
  return got ?? "not kept"
}

workflow under(j: Job) -> Int {
  hold till {
    let left = shop.left - j.n
    together {
      note shop.left = left
      note shop.last = j.id
      emit billed(j)
    }
  }
  return shop.left
}

workflow beside() -> Int {
  for i in [1, 2, 3, 4] parallel 4 {
    together {
      add bills Job { id: "b{i}"  n: i }
      note shop.left -= 1
      emit billed(Job { id: "b{i}"  n: i })
    }
  }
  return shop.left
}

workflow none_of_it(j: Job) -> Int {
  together { if j.n > 100 { add bills j  emit billed(j) } }
  let f = bills.figures()
  return f.open
}

workflow defers(j: Job) -> Text {
  together {
    defer jobs j until started.add_hours(1)  "later"
    add odd j
    if j.n > 1 { close odd j blocked "too many" }
  }
  let s = jobs.status(j.id)
  return s.state
}

workflow heard(j: Job) -> Text {
  on signal billed as owner
  return j.id
}

test "as a value" {
  run tried(j: Job { id: "a"  n: 2 }) as owner
  expect result == "not kept"
  expect shop.left == 10
  expect bills.len == 0
}
test "under a lock" {
  run under(j: Job { id: "a"  n: 2 }) as owner
  expect result == 8
  expect shop.last == "a"
  expect begun heard
}
test "side by side" {
  run beside() as owner
  expect result == 6
  expect bills.len == 4
  expect begun heard 4 times
}
test "nothing to keep" {
  run none_of_it(j: Job { id: "a"  n: 2 }) as owner
  expect result == 0
  expect emitted billed 0 times
}
test "put off and closed" {
  run defers(j: Job { id: "a"  n: 2 }) as owner
  expect result == "deferred"
  expect odd.first.state == "blocked"
}
"#,
    );
}

/// What begins on a change, on ready work and on a signal begins on what a
/// block kept; and a step taken back takes back all of it.
#[test]
fn what_listens_hears_it() {
    passes(
        r#"
use roles { owner, robot }
type Job { id: Text, n: Int }
queue jobs: Job by id
queue bills: Job by id
queue receipts: Job by id
notes shop { left: Int = 10 }
signal billed: Job

workflow bill(id: Text, n: Int) -> Text {
  access { run: [owner, robot] }
  let left = shop.left - n
  together {
    add bills Job { id: id  n: n }
    note shop.left = left
    emit billed(Job { id: id  n: n })
  }
  return "ok"
}
workflow undone(id: Text) -> Text {
  let left = shop.left
  undo { together { note shop.left = left  close bills Job { id: id  n: 1 } blocked "undone" } }
  together { add bills Job { id: id  n: 1 }  note shop.left = left - 1 }
  fail "no"
}
workflow pays() -> Int {
  on ready bills as robot
  let paid = for b in bills.ready { together { close bills b done  add receipts b } yield b.id }
  return paid.len
}
workflow low(left: Int) -> Int {
  on change shop.left as robot
  return left
}
workflow hears(j: Job) -> Text {
  on signal billed as robot
  return j.id
}
test "undone" {
  run undone(id: "u") as owner
  expect failed "no"
  expect shop.left == 10
  expect bills.first.state == "blocked"
}

test "begins others" {
  run bill(id: "a", n: 2) as owner
  expect begun low
  expect begun hears
  expect shop.left == 8
}
"#,
    );
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("leash-all-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("runs")).unwrap();
    std::fs::write(dir.join("main.leash"), SHOP).unwrap();
    dir
}

fn leash(dir: &Path, args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stdout).to_string();
    said + &String::from_utf8_lossy(&out.stderr)
}

fn begun(dir: &Path) -> usize {
    let all = std::fs::read_dir(dir.join("runs")).unwrap().flatten();
    all.filter(|f| f.file_name().to_string_lossy().ends_with("hears.jsonl"))
        .count()
}

/// Wherever the machine stopped, the run that goes on keeps it once, and says
/// what had not been said, also where it is cancelled before it goes on.
#[test]
fn a_run_cut_short_keeps_it_once() {
    let dir = folder("cut");
    let order = r#"{"id":"a","sku":"lamp","count":2}"#;
    let keep = |dir: &Path| {
        let add = [
            "carried",
            "main.leash",
            "orders",
            "add",
            order,
            "--runs",
            "runs",
        ];
        leash(dir, &add);
    };
    let run = [
        "run",
        "main.leash",
        "pack",
        "--as",
        "owner",
        "--journal",
        "runs/j.jsonl",
    ];
    keep(&dir);
    let said = leash(&dir, &run);
    assert!(
        said.contains("5 changes kept as one, 1 signal to say"),
        "{said}"
    );
    let whole = std::fs::read_to_string(dir.join("runs/j.jsonl")).unwrap();
    let kinds: Vec<String> = whole
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap()["kind"].to_string())
        .collect();
    let at = kinds.iter().position(|k| k == "\"together.kept\"").unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    for cut in [at, at + 1, at + 2, at + 5] {
        for cancelled in [false, true] {
            let dir = folder(&format!("cut-{cut}-{cancelled}"));
            keep(&dir);
            leash(&dir, &run);
            let j = dir.join("runs/j.jsonl");
            let lines = std::fs::read_to_string(&j).unwrap();
            let kept: Vec<&str> = lines.lines().take(cut).collect();
            // The signal had not gone out: what heard it had not begun.
            for f in std::fs::read_dir(dir.join("runs")).unwrap().flatten() {
                let name = f.file_name().to_string_lossy().to_string();
                if name.contains("hears") {
                    std::fs::remove_file(f.path()).unwrap();
                }
            }
            let _ = std::fs::remove_dir_all(dir.join("runs/signals"));
            std::fs::write(&j, kept.join("\n") + "\n").unwrap();
            if cancelled {
                leash(
                    &dir,
                    &["cancel", "main.leash", "runs/j.jsonl", "--as", "owner"],
                );
            }
            let said = leash(&dir, &run);
            let done = if cancelled {
                "cancelled by owner"
            } else {
                "-- done"
            };
            assert!(said.contains(done), "{cut} {cancelled}: {said}");
            let notes = leash(&dir, &["notes", "main.leash", "--runs", "runs"]);
            assert!(notes.contains("= 8   (version 1"), "{cut}: {notes}");
            let work = leash(&dir, &["carried", "main.leash", "--runs", "runs"]);
            assert!(
                work.contains("1 done") && work.contains("2 ready"),
                "{cut}: {work}"
            );
            assert_eq!(begun(&dir), 1, "{cut} {cancelled}");
            let audit = leash(&dir, &["audit", "main.leash", "runs/j.jsonl"]);
            assert!(audit.contains("chain: intact"), "{audit}");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

/// What may not stand in it, each said at its place.
#[test]
fn what_is_not_kept_with_the_rest_is_refused() {
    let with = |body: &str| {
        format!(
            r#"use roles {{ owner }}
type Job {{ id: Text, n: Int }}
queue jobs: Job by id
queue bills: Job by id
notes shop {{ left: Int = 10 }}
notes case per run {{ seen: Int = 0 }}
signal billed: Job
api a {{ url: "https://a.example" tool pay(id: Text) -> Text acts post "/pay" "Pay." }}
main(j: Job = Job {{ id: "a"  n: 1 }}) -> Text {{
  {body}
  return "x"
}}
"#
        )
    };
    for (body, why) in [
        (
            r#"together { call pay(id: "a") }"#,
            "`call pay`: write it before the block, or after",
        ),
        (
            "together { wait 3s }",
            "`wait 3s`: write it before the block",
        ),
        (
            "together { note shop.left -= 1  let b = shop.left  emit billed(j) }",
            "`let b` reads `shop.left`, which this `together` writes",
        ),
        (
            "together { note shop.left -= 1  if shop.left > 1 { emit billed(j) } }",
            "reads `shop.left`, which this `together` writes",
        ),
        (
            "together { for x in jobs.ready { close jobs x done } }",
            "`jobs.ready`: take the items first",
        ),
        (
            r#"together { let s = jobs.status("a") }"#,
            "`jobs.status(...)`: read it before the block",
        ),
        (
            "together { note case.seen = 1 }",
            "the notes of the case are seen by this run alone",
        ),
        ("together { }", "`together { }` has no step"),
        (
            "together { together { emit billed(j) } }",
            "one `together` is enough",
        ),
        (
            "for i in [1] { together { break } }",
            "`break`: write it before the block",
        ),
        (
            "together { for i in [1, 2] parallel 2 { emit billed(j) } }",
            "one item after the other",
        ),
        ("together { emit bild(j) }", "did you mean `billed`?"),
        (
            "transaction { emit billed(j) }",
            "there is no `transaction`: `together {",
        ),
        (
            "together emit billed(j)",
            "`together` is followed by its steps",
        ),
        (
            "together { emit billed(j) } on fail { retry 2 }",
            "is said of a `try` around it",
        ),
    ] {
        match Program::parse(&with(body)) {
            Ok(_) => panic!("accepted: {body}"),
            Err(errs) => assert!(
                errs.iter().any(|e| e.contains(why)),
                "{body}: not for `{why}`:\n{}",
                errs.join("\n")
            ),
        }
    }
    let ok = with("try { together { emit billed(j) } } on fail { retry 2 }");
    Program::parse(&ok).unwrap_or_else(|e| panic!("{}", e.join("\n")));
}
