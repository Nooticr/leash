//! A signal that was heard by work that is given up, and that nothing was done
//! with, is the run's again: whoever waits for one next has it. One that
//! something was done with is used, and does not come back.

use leash::Program;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Every test of the program holds: played plainly, ended at each of its
/// lines, and with what is side by side in other orders.
fn holds(src: &str) {
    let p = Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")));
    let reports = p.test();
    assert!(!reports.is_empty());
    for r in reports {
        assert!(
            r.failures.is_empty(),
            "{}:\n{}",
            r.name,
            r.failures.join("\n")
        );
    }
    p.crashed(&|_| true, &mut |c| {
        let c = c.unwrap_or_else(|r| panic!("{}: {:?}", r.name, r.failures));
        assert!(c.broken.is_empty(), "{}: {:#?}", c.name, c.broken);
    });
    p.ordered(&|_| true, &mut |o| {
        let o = o.unwrap_or_else(|r| panic!("{}: {:?}", r.name, r.failures));
        assert!(o.broken.is_empty(), "{}: {:#?}", o.name, o.broken);
    });
}

/// Where a signal is waited for, and an answer about it: `N` is a number of
/// its own.
const HEARS: [(&str, &str); 9] = [
    ("the way itself", "WAIT ASK"),
    ("a loop", "for x in [1, 2] { WAIT ASK }"),
    ("a lock", "hold desk { WAIT ASK }"),
    ("a block", "parallel { WAIT ASK } and { say \"b\" }"),
    (
        "a block that has ended",
        "parallel { WAIT } and { say \"b\" } ASK",
    ),
    (
        "a try",
        "uN = try { WAIT ASK yield \"a\" } on fail { skip }",
    ),
    ("a race", "race { WAIT ASK } or { wait 20d }"),
    (
        "a loop that takes in more",
        "wN = for c in [\"a\"] and each signal claim parallel 5 { ASK yield okN }",
    ),
    ("a workflow", "run nested() -> iN"),
];

/// How it is given up after an hour.
const GIVEN_UP: [(&str, &str); 4] = [
    ("another way wins", "race { HEARS } or { wait 1h }"),
    (
        "it is stopped",
        "parallel brN { HEARS } and { wait 1h  stop brN }",
    ),
    (
        "its time is over",
        "zN = try within 1h { HEARS yield \"x\" } on fail { skip }",
    ),
    (
        "one beside it fails",
        "zN = try { parallel { HEARS } and { wait 1h  fail \"no\" } yield \"x\" } on fail { skip }",
    ),
];

#[test]
fn what_was_only_heard_comes_back() {
    let mut src = String::from(
        "use roles { owner, clerk }\nsignal claim: Text\nlock desk\nworkflow nested() -> Text { WAIT ASK return okN }\nmain(how: Text) {\n",
    );
    let mut tests = String::new();
    for (i, (hears, steps)) in HEARS.iter().enumerate() {
        for (k, (over, form)) in GIVEN_UP.iter().enumerate() {
            let n = format!("{}", 10 * (i + 1) + k);
            let how = format!("{hears}: {over}");
            let form = form.replace("HEARS", steps).replace('N', &n);
            let form = form.replace("WAIT", &format!("wait for signal claim timeout 9d -> s{n}"));
            let form = form.replace(
                "ASK",
                &format!("ask clerk -> ok{n}: Text {{ label: \"ok\" show: \"x\" }}"),
            );
            src += &format!("  if how == \"{how}\" {{ {form} }}\n");
            tests += &format!("test \"{how}\" {{ run main(how: \"{how}\") as owner  signal claim(\"C\")  later 61m  later 2d  expect result == \"C\" }}\n");
        }
    }
    src += "  wait for signal claim timeout 1d -> last\n  return last ?? \"lost\"\n}\n";
    let src = src
        .replace("WAIT ASK return okN", "wait for signal claim timeout 9d -> s  ask clerk -> ok: Text { label: \"ok\" show: s ?? \"\" }  return ok");
    holds(&(src + &tests));
}

/// (A signal of which something was made is not used twice; and what is done
/// beside the one that heard it is no use of it.)
#[test]
fn what_something_was_done_with_does_not() {
    holds(
        r##"
use roles { owner, clerk }
tools t {
  url: "http://127.0.0.1:1"
  tool pay(id: Text) -> Text once "Pays."
}
signal claim: Text
notes book { seen: Text = "", n: Int = 0 }
workflow pays() -> Text { wait for signal claim timeout 9d -> s  call pay(id: s ?? "-") -> _p: Text  ask clerk -> ok: Text { label: "ok" show: "x" }  return ok }
workflow hears() -> Text { wait for signal claim timeout 9d -> s  ask clerk -> ok: Text { label: "ok" show: s ?? "" }  return ok }
workflow tells() -> Text {
  wait for signal claim timeout 9d -> _s
  ask clerk -> ok: Text { label: "ok" show: "x" }
  return ok
  on cancel { notify owner "given up" }
}
main(how: Text) -> List<Text> {
  if how == "paid inside" { race { run pays() -> _a } or { wait 1h } }
  if how == "told of a cancel" { race { run tells() -> _a1 } or { wait 1h } }
  if how == "noted" { race { wait for signal claim timeout 9d -> s1  note book.seen = s1 ?? ""  ask clerk -> _b: Text { label: "ok" show: "x" } } or { wait 1h } }
  if how == "beside" {
    race {
      parallel { wait for signal claim timeout 9d -> _s2  ask clerk -> _c: Text { label: "ok" show: "x" } }
      and { wait 30m  call pay(id: "beside") -> _d: Text  wait 3d }
    } or { wait 1h }
  }
  if how == "after the block" {
    race {
      parallel { wait for signal claim timeout 9d -> _s3 } and { say "b" }
      call pay(id: "after") -> _e: Text
      wait 3d
    } or { wait 1h }
  }
  if how == "one item paid" {
    race {
      _w = for c in ["a"] and each signal claim parallel 5 {
        if c == "C1" { call pay(id: c) -> _f: Text }
        ask clerk -> ok5: Text { label: "ok" show: c }
        yield ok5
      }
    } or { wait 1h }
  }
  if how == "one item paid, in a branch" {
    parallel taken_in {
      _w2 = for c in ["a"] and each signal claim parallel 5 {
        if c == "C1" { call pay(id: c) -> _f2: Text }
        ask clerk -> ok6: Text { label: "ok" show: c }
        yield ok6
      }
    } and { wait 1h  stop taken_in }
  }
  if how == "a branch had ended" {
    _x = try { parallel { wait for signal claim timeout 9d -> _s6 } and { wait 1h  fail "no" }  yield "x" } on fail { skip }
  }
  if how == "it failed itself" {
    _y = try { parallel { wait for signal claim timeout 9d -> _s7  fail "no" } and { wait 9d }  yield "x" } on fail { skip }
  }
  if how == "an item beside" {
    _z = for i in [1, 2] parallel 2 isolated as _lost {
      parallel { if i == 1 { wait for signal claim timeout 9d -> _s8 } } and { wait 1h  if i == 1 { fail "no" } }
      yield i
    }
  }
  if how == "a run that is skipped" {
    run falls() -> _q { on fail { skip } }
  }
  if how == "somebody else has it" {
    parallel {
      race { run hears() -> _a9 } or { wait 1h }
      wait 5h
      fail "late"
    } and {
      wait 2h
      wait for signal claim timeout 1d -> s9
      note book.n += 1
      note book.seen = s9 ?? "none"
      wait 9h
    }
  }
  all = for _k in [1, 2] {
    wait for signal claim timeout 1d -> last
    if last == none { break }
    yield last
  }
  return all
}
workflow falls() -> Text {
  parallel { wait for signal claim timeout 9d -> _s } and { wait 1h  fail "no" }
  return "x"
}
test "paid inside" { run main(how: "paid inside") as owner  tool pay returns "P"  signal claim("C")  later 61m  later 2d  expect result == []  expect called pay 1 times }
test "what an on cancel does is no use of it" { run main(how: "told of a cancel") as owner  signal claim("C")  later 61m  later 2d  expect result == ["C"]  expect notified owner "given up" }
test "noted" { run main(how: "noted") as owner  signal claim("C")  later 61m  later 2d  expect result == [] }
test "beside" { run main(how: "beside") as owner  tool pay returns "P"  signal claim("C")  later 61m  later 2d  expect result == ["C"]  expect called pay 1 times }
test "after the block" { run main(how: "after the block") as owner  tool pay returns "P"  signal claim("C")  later 61m  later 2d  expect result == []  expect called pay 1 times }
test "one item paid" { run main(how: "one item paid") as owner  tool pay returns "P"  signal claim("C1")  signal claim("C2")  later 61m  later 2d  expect result == ["C2"]  expect called pay 1 times }
test "one item paid, in a branch" { run main(how: "one item paid, in a branch") as owner  tool pay returns "P"  signal claim("C1")  signal claim("C2")  later 61m  later 2d  expect result == ["C2"]  expect called pay 1 times }
test "a branch had ended" { run main(how: "a branch had ended") as owner  signal claim("C")  later 61m  later 2d  expect result == ["C"] }
test "it failed itself" { run main(how: "it failed itself") as owner  signal claim("C")  later 61m  later 2d  expect result == [] }
test "an item beside" { run main(how: "an item beside") as owner  signal claim("C")  later 61m  later 2d  expect result == ["C"] }
test "a run that is skipped" { run main(how: "a run that is skipped") as owner  signal claim("C")  later 61m  later 2d  expect result == ["C"] }
test "somebody else has it" { run main(how: "somebody else has it") as owner  signal claim("C")  later 61m  later 2d  expect failed "late"  expect book.n == 1  expect book.seen == "C" }
"##,
    );
}

fn leash(dir: &Path, args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(args)
        .current_dir(dir)
        .env("HOME", dir)
        .stdin(std::process::Stdio::null())
        .output()
        .expect("it runs");
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

/// A loop that takes in more says once that it waits, however long it looks;
/// and once the loop was given up, nobody waits there.
#[test]
fn a_loop_that_takes_in_more_says_so_once() {
    let dir: PathBuf = std::env::temp_dir().join(format!("leash-each-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src = r#"
use roles { owner, clerk }
signal claim: Text
signal bye: Text
main() {
  race {
    _w = for c in ["a"] and each signal claim parallel 5 { ask clerk -> ok: Text { label: "ok" show: c } yield ok }
  } or { wait 3s }
  wait for signal bye timeout 1d -> last
  return last ?? "none"
}
"#;
    std::fs::write(dir.join("main.leash"), src).unwrap();
    leash(&dir, &["run", ".", "--as", "owner", "--journal", "j.jsonl"]);
    let journal = std::fs::read_to_string(dir.join("j.jsonl")).unwrap();
    let waits = |of: &str| {
        let of = format!("\"signal\":\"{of}\"");
        let its = |l: &&str| l.contains("\"kind\":\"signal.waiting\"") && l.contains(&of);
        journal.lines().filter(its).count()
    };
    assert_eq!((waits("claim"), waits("bye")), (1, 1), "{journal}");
    let said = leash(&dir, &["status", "j.jsonl"]);
    assert!(said.contains("waiting for signal bye"), "{said}");
    assert!(!said.contains("signal claim"), "{said}");
    let _ = std::fs::remove_dir_all(&dir);
}
