//! `begin again(...)`: a run ends and another goes on in its place, with what
//! it was given, the signals nobody took, and who began the first.

use leash::inbox::{FileInbox, Inbox, Signal};
use leash::runtime::{Outcome, Spawn};
use leash::{Engine, Program};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const ACCOUNT: &str = r#"
use roles { owner }
type Command { user: Text, n: Int }
type State { seen: List<Int>, sum: Int }
signal command: Command
signal closed: State
policy { limit rounds unlimited }

workflow account(user: Text, state: State = State { seen: [], sum: 0 }, per: Int = 2) -> Int {
  lived = repeat until last || round == per {
    let before = previous(now_at) ?? state
    wait for signal command where c.user == user timeout 90d -> c
    let n = c?.n ?? 0
    let now_at = if n > 0 { State { seen: before.seen + [n], sum: before.sum + n } } else { before }
    let last = n < 0
    yield (now_at, last)
  }
  let (now_at, last) = lived
  if last {
    emit closed(now_at)
    return now_at.sum
  }
  begin again(state: now_at)
}
"#;

fn accepted(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")))
}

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

/// A folder of runs, each played by hand: what a server does, in order.
struct Runs {
    p: Program,
    dir: PathBuf,
    /// Runs asked for, the first one beginning the rest.
    asked: Arc<Mutex<Vec<Spawn>>>,
}

impl Runs {
    fn new(name: &str, src: &str) -> Runs {
        let dir = std::env::temp_dir().join(format!("leash-again-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("signals")).unwrap();
        Runs {
            p: accepted(src),
            dir,
            asked: Arc::default(),
        }
    }

    fn at(&self, id: &str) -> String {
        let f = self.dir.join(format!("{id}.jsonl"));
        f.to_str().unwrap().to_string()
    }

    fn inbox(&self) -> FileInbox {
        FileInbox(self.dir.join("signals"))
    }

    fn say(&self, id: &str, name: &str, value: Value) {
        let at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64;
        let s = json!({"id": id, "signal": name, "value": value, "at": at, "by": "owner"});
        let s = Signal::from_json(&s).unwrap();
        assert!(self.inbox().put(&s).unwrap());
    }

    fn play(&self, id: &str, wf: &str, inputs: &Value, origin: Option<Value>) -> Outcome {
        let asked = self.asked.clone();
        let mut e = Engine::live(&self.p)
            .without_sleeping()
            .journal(&self.at(id))
            .inbox(Arc::new(self.inbox()))
            .on_spawn(move |r| {
                let mut asked = asked.lock().unwrap();
                if asked.iter().all(|a| a.id != r.id) {
                    asked.push(r.clone());
                }
                Ok(())
            });
        if let Some(o) = origin {
            e = e.origin(o);
        }
        e.run(Some(wf), inputs, &json!({}), "owner")
            .unwrap()
            .outcome
    }

    fn next(&self) -> Spawn {
        self.asked.lock().unwrap().last().cloned().unwrap()
    }
}

impl Drop for Runs {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn events(path: &str) -> Vec<Value> {
    let text = std::fs::read_to_string(Path::new(path)).unwrap();
    text.lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

#[test]
fn a_run_goes_on_in_the_place_of_another() {
    let r = Runs::new("goes", ACCOUNT);
    for n in 1..=5 {
        r.say(&format!("c{n}"), "command", json!({"user": "ana", "n": n}));
    }
    // Said before the run was begun: they are not its own.
    let inputs = json!({"user": "ana"});
    // The moment a file was made is told by a clock that ticks slowly.
    std::thread::sleep(std::time::Duration::from_millis(60));
    std::fs::write(r.at("first"), "").unwrap();
    assert!(matches!(
        r.play("first", "account", &inputs, None),
        Outcome::Waiting
    ));
    for n in 11..=15 {
        r.say(&format!("d{n}"), "command", json!({"user": "ana", "n": n}));
    }
    let done = r.play("first", "account", &inputs, None);
    assert!(matches!(&done, Outcome::Done(_)), "{done:?}");
    let two = r.next();
    assert_eq!(two.workflow, "account");
    assert_eq!(
        two.inputs,
        json!({"user": "ana", "per": 2, "state": {"seen": [11, 12], "sum": 23}})
    );
    // Who reads the first is told where it goes on, and so is who stops it.
    let s = leash::status(&r.at("first")).unwrap();
    assert_eq!(
        (&s["state"], &s["goes_on"]),
        (&json!("done"), &json!(two.id))
    );
    let e = leash::cancel(&r.p, &r.at("first"), "owner", "enough").unwrap_err();
    assert!(e.contains(&format!("run `{}` goes on", two.id)), "{e}");
    let (list, _) = leash::runs::list(&r.dir, &leash::runs::Wanted::default());
    assert_eq!(list.len(), 1, "{list:?}");
    assert_eq!(
        (&list[0]["goes_on"], &list[0]["why"]),
        (&json!(two.id), &json!(format!("goes on as {}", two.id)))
    );

    // The second takes the signals nobody took, and those alone.
    let done = r.play(&two.id, "account", &two.inputs, Some(two.origin.clone()));
    assert!(matches!(&done, Outcome::Done(_)), "{done:?}");
    let three = r.next();
    assert_eq!(
        three.inputs["state"],
        json!({"seen": [11, 12, 13, 14], "sum": 50})
    );
    assert_ne!(three.id, two.id);
    r.say("end", "command", json!({"user": "ana", "n": -1}));
    let last = r.play(
        &three.id,
        "account",
        &three.inputs,
        Some(three.origin.clone()),
    );
    assert!(
        matches!(&last, Outcome::Done(v) if *v == json!(65)),
        "{last:?}"
    );
    assert_eq!(r.asked.lock().unwrap().len(), 2, "and nobody goes on");
    assert!(leash::status(&r.at(&three.id)).unwrap()["goes_on"].is_null());
}

#[test]
fn played_again_after_a_crash_it_begins_the_same_run() {
    let r = Runs::new("crash", ACCOUNT);
    let inputs = json!({"user": "ana"});
    r.play("first", "account", &inputs, None);
    r.say("a", "command", json!({"user": "ana", "n": 1}));
    r.say("b", "command", json!({"user": "ana", "n": 2}));
    r.play("first", "account", &inputs, None);
    let (two, whole) = (r.next(), std::fs::read_to_string(r.at("first")).unwrap());
    let lines: Vec<&str> = whole.lines().collect();
    // Killed before the run it asked for was on record, and after.
    for cut in ["run.spawned", "run.done"] {
        let at = lines
            .iter()
            .position(|l| l.contains(&format!("\"{cut}\"")))
            .unwrap();
        std::fs::write(r.at("first"), lines[..at].join("\n") + "\n").unwrap();
        let _ = std::fs::remove_file(r.dir.join("first.head"));
        let done = r.play("first", "account", &inputs, None);
        assert!(matches!(&done, Outcome::Done(_)), "{cut}: {done:?}");
        assert_eq!(r.asked.lock().unwrap().len(), 1, "{cut}: one run, not two");
        let s = leash::status(&r.at("first")).unwrap();
        assert_eq!(s["goes_on"], json!(two.id), "{cut}");
    }
}

#[test]
fn a_run_has_what_was_said_from_the_moment_it_was_asked_for() {
    let r = Runs::new("asked", ACCOUNT);
    // Its journal is made when it is asked for, and it begins a while later.
    std::fs::write(r.at("first"), "").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    r.say("a", "command", json!({"user": "ana", "n": 7}));
    std::thread::sleep(std::time::Duration::from_millis(20));
    r.play("first", "account", &json!({"user": "ana"}), None);
    let heard: Vec<Value> = events(&r.at("first"))
        .into_iter()
        .filter(|e| e["kind"] == "signal.received")
        .map(|e| e["data"]["value"]["n"].clone())
        .collect();
    assert_eq!(heard, [json!(7)]);
}

#[test]
fn a_run_that_waits_for_nothing_does_not_begin_for_ever() {
    let src = |policy: &str| {
        format!("{policy}\nworkflow w(n: Int = 0) -> Int {{\n  if n == 5 {{ return n }}\n  begin again(n: n + 1)\n}}\n")
    };
    let all = |name: &str, policy: &str| {
        let r = Runs::new(name, &src(policy));
        let mut out = r.play("first", "w", &json!({}), None);
        let mut played = 0;
        while r.asked.lock().unwrap().len() > played {
            let next = r.next();
            played += 1;
            out = r.play(&next.id, "w", &next.inputs, Some(next.origin.clone()));
        }
        (out, played)
    };
    let (out, played) = all("few", "policy { limit rounds 3 }");
    let Outcome::Failed(why) = &out else {
        panic!("{out:?}")
    };
    assert!(why.contains("3 runs in a row began the next one"), "{why}");
    assert_eq!(played, 3);
    let (out, played) = all("more", "");
    assert!(
        matches!(&out, Outcome::Done(v) if *v == json!(5)),
        "{out:?}"
    );
    assert_eq!(played, 5);
}

#[test]
fn a_test_says_what_the_next_run_was_given() {
    let test = |line: &str| {
        let src = format!(
            "{ACCOUNT}\ntest \"t\" {{\n  run account(user: \"ana\") as owner\n  signal command(Command {{ user: \"ana\", n: 5 }})\n  signal command(Command {{ user: \"ana\", n: 6 }})\n  {line}\n}}\n"
        );
        accepted(&src).test().remove(0).failures.join("\n")
    };
    assert_eq!(test("expect begun account"), "");
    assert_eq!(
        test("expect begun account(state: State { seen: [5, 6], sum: 11 }, user: \"ana\")"),
        ""
    );
    let why = test("expect begun account(user: \"bo\")");
    assert!(
        why.contains("was not begun with user: \"bo\" (begun with:"),
        "{why}"
    );
    refused(
        &format!("{ACCOUNT}\ntest \"t\" {{\n  run account(user: \"ana\") as owner\n  expect begun account(usr: \"x\")\n}}\n"),
        "`account` has no input `usr` (did you mean `user`?)",
    );
}

#[test]
fn where_it_cannot_stand() {
    refused(
        "workflow w(n: Int) -> Int {\n  for x in [1, 2] {\n    begin again(n: x)\n  }\n  return n\n}\n",
        "`begin again` ",
    );
    refused(
        "workflow w(n: Int) -> Int {\n  begin again(n: n + 1)\n  say \"never\"\n}\n",
        "begin again",
    );
    refused(
        "workflow w(n: Int) -> Int {\n  begin again(m: 1)\n}\n",
        "`w` has no input `m`",
    );
    refused(
        "workflow w(n: Int) -> Int {\n  begin again(n: \"x\")\n}\n",
        "Int",
    );
    // Whoever plays it as a step would have its end, and it has none.
    refused(
        "workflow w(n: Int) -> Int {\n  begin again(n: n + 1)\n}\nworkflow v() -> Int {\n  run w(n: 1) -> x\n  return x\n}\n",
        "`spawn w(...) -> id`",
    );
    refused(
        "workflow w(n: Int) -> Int {\n  run w(n: n + 1) -> x\n  return x\n}\n",
        "begin again",
    );
}

/// `use context`: what the first run was given, those it begins have too,
/// one in its place as one of its own.
#[test]
fn what_the_program_is_given_goes_on() {
    let src = r#"
use roles { owner }
use context { quota }
workflow beat(n: Int = 0) -> Text {
  say "beat {n} of {quota}"
  if n >= 2 { return "{n} of {quota}" }
  begin again(n: n + 1)
}
workflow mother() -> Text {
  spawn beat(n: 2) -> id
  return id
}
"#;
    let p = accepted(src);
    let dir = std::env::temp_dir().join(format!("leash-again-context-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (wf, runs, last) in [("beat", 3, "2 of 5"), ("mother", 2, "2 of 5")] {
        let asked: Arc<Mutex<Vec<Spawn>>> = Arc::default();
        let mut next = Spawn {
            id: wf.to_string(),
            workflow: wf.to_string(),
            inputs: json!({}),
            context: json!({"quota": 5}),
            role: "owner".into(),
            origin: Value::Null,
        };
        let mut said = vec![];
        loop {
            let more = asked.clone();
            let journal = dir.join(format!("{}.jsonl", next.id));
            let r = Engine::live(&p)
                .print_events(false)
                .journal(journal.to_str().unwrap())
                .on_spawn(move |s| {
                    more.lock().unwrap().push(s.clone());
                    Ok(())
                })
                .run(Some(wf_of(&next)), &next.inputs, &next.context, "owner")
                .unwrap();
            match r.outcome {
                Outcome::Done(v) => said.push(v),
                o => panic!("{wf}: {o:?}"),
            }
            match asked.lock().unwrap().pop() {
                Some(s) => next = s,
                None => break,
            }
        }
        assert_eq!(said.len(), runs, "{wf}: {said:?}");
        assert_eq!(said.last().unwrap(), last, "{wf}");
    }
}

fn wf_of(s: &Spawn) -> &str {
    &s.workflow
}

/// `leash cancel` takes the program, then the run: the other way round, it
/// says so, and does not read the journal as a program.
#[test]
fn a_journal_given_for_the_program_is_said_so() {
    let r = Runs::new("order", ACCOUNT);
    r.play("first", "account", &json!({"user": "ana"}), None);
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(["cancel", &r.at("first"), ".", "--as", "owner"])
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    let wanted = format!("`leash cancel . {}`", r.at("first"));
    assert!(
        said.contains("is the journal of a run") && said.contains(&wanted),
        "{said}"
    );
}

/// `events()` is read once and written down: a run woken again and again
/// takes the turns it took, and begins again once there is much to read.
#[test]
fn a_run_knows_how_much_it_has_on_its_record() {
    let src = r#"
type Command { user: Text, n: Int }
signal command: Command
workflow w(user: Text) -> Int {
  lived = repeat until full || round == 100 {
    wait for signal command where c.user == user timeout 1d -> c
    let read = events()
    say "read {read}"
    let full = read > 12
    yield read
  }
  begin again(user: user)
}
"#;
    let r = Runs::new("long", src);
    r.play("first", "w", &json!({"user": "ana"}), None);
    let mut rounds = 0;
    while r.asked.lock().unwrap().is_empty() {
        assert!(rounds < 20, "it never began again");
        r.say(
            &format!("s{rounds}"),
            "command",
            json!({"user": "ana", "n": 1}),
        );
        r.play("first", "w", &json!({"user": "ana"}), None);
        rounds += 1;
    }
    assert!(rounds > 1);
    let all = events(&r.at("first"));
    let of =
        |kind: &str| -> Vec<Value> { all.iter().filter(|e| e["kind"] == kind).cloned().collect() };
    let read = of("events.counted");
    assert_eq!(read.len(), rounds);
    for e in &read {
        // As many as stood before it.
        let at = all.iter().position(|x| x == e).unwrap();
        assert_eq!(e["data"]["value"], json!(at));
    }
    // Each was said as it was read, once, however often the run was woken.
    let said: Vec<String> = of("said")
        .iter()
        .map(|e| e["data"]["text"].as_str().unwrap().to_string())
        .collect();
    let want: Vec<String> = read
        .iter()
        .map(|e| format!("read {}", e["data"]["value"]))
        .collect();
    assert_eq!(said, want);
}
