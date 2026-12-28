//! Work taken from a queue by steps that are given up on, while the run goes
//! on: it goes back there and then, and another try finds it. What failed
//! waits, as after a run that failed; what was only given up is ready at once.
//! Wherever the run is killed.

use leash::keep::Op;
use leash::Program;
use serde_json::{json, Value};

const PROGRAM: &str = r##"
use roles { owner, clerk }
type Job { id: Text }
queue jobs: Job by id
notes log { n: Int = 0 }
tools t { url: "http://127.0.0.1:1" tool work(id: Text) -> Text once "Works" }
agent clerk_bot { provider: anthropic  model: "claude-haiku-4-5" }
main(how: Text) -> Text {
  add jobs Job { id: "j1" }
  add jobs Job { id: "j2" }
  if how == "try" {
    done = try {
      note log.n += 1
      ids = for f in jobs.ready {
        if log.n == 1 { fail "busy" as transient }
        close jobs f done
        yield f.id
      }
      yield ids.join(",")
    } on fail transient { retry 2 backoff 1s }
    return done
  }
  if how == "half" {
    done = try {
      note log.n += 1
      ids = for f in jobs.ready {
        if log.n == 1 && f.id == "j2" { fail "busy" as transient }
        call work(id: f.id)
        close jobs f done
        yield f.id
      }
      yield ids.join(",")
    } on fail transient { retry 2 backoff 1s }
    return done
  }
  if how == "isolated" {
    for w in ["a"] isolated as gone { for f in jobs.ready { fail "no {w}" } }
    let g = jobs.figures()
    return "{g.ready} ready {g.taken} taken {gone.len} gone"
  }
  if how == "race" {
    race { for f in jobs.ready { ask clerk -> w: Text { label: "w" show: f.id }  close jobs f done } } or { wait 1m }
    let g = jobs.figures()
    return "{g.ready} ready {g.taken} taken"
  }
  if how == "within" {
    _t = try within 1m { for f in jobs.ready { ask clerk -> w2: Text { label: "w" show: f.id }  close jobs f done }  yield 1 } on fail { skip }
    let g = jobs.figures()
    return "{g.ready} ready {g.taken} taken"
  }
  if how == "first" {
    _got = for w in ["a", "b"] parallel 2 first 1 {
      if w == "a" { for f in jobs.ready { ask clerk -> w3: Text { label: "w" show: f.id } } }
      wait 1m
      yield w
    }
    let g = jobs.figures()
    return "{g.ready} ready {g.taken} taken"
  }
  if how == "stop" {
    parallel e { for f in jobs.ready { ask clerk -> w4: Text { label: "w" show: f.id }  close jobs f done } } and { wait 1m  stop e }
    let g = jobs.figures()
    return "{g.ready} ready {g.taken} taken"
  }
  if how == "tool" {
    task plan -> answer: Text { by: clerk_bot  goal: "Work through the jobs."  tools: [inner]  ensure answer.exists }
    let g = jobs.figures()
    return "{g.ready} ready {g.taken} taken"
  }
  if how == "poison" {
    for d in [1, 2, 3] {
      try { for f in jobs.ready { if f.id == "j1" { fail "no {f.id}" }  close jobs f done } } on fail { skip }
      wait 1d
    }
    let g = jobs.figures()
    return "{g.ready} ready {g.taken} taken {g.aside} aside {g.done} done"
  }
  if how == "isolated ways" {
    _who = race isolated as _lost { for f in jobs.ready { fail "no" }  yield "a" } or { wait 1m  yield "b" }
    let g = jobs.figures()
    return "{g.ready} ready {g.taken} taken"
  }
  if how == "outer" {
    try {
      for w in ["a", "b"] { for f in jobs.ready { if f.id == "j2" { fail "no {w}" }  mark jobs f priority high } }
    } on fail { retry 1  skip }
    let g = jobs.figures()
    return "{g.ready} ready {g.taken} taken"
  }
  if how == "none begun" {
    try { for f in jobs.ready limit 1 { say f.id }  fail "later" } on fail { skip }
    let g = jobs.figures()
    return "{g.ready} ready {g.taken} taken"
  }
  if how == "run" {
    run inner() -> _i { on fail { skip } }
    let g = jobs.figures()
    return "{g.ready} ready {g.taken} taken"
  }
  return "?"
}
/// Works through the jobs.
workflow inner() -> Int { for f in jobs.ready { fail "no {f.id}" }  return 1 }
test "try" { run main(how: "try") as owner expect result == "j1,j2" }
test "half" { tool work returns "ok" run main(how: "half") as owner expect result == "j2" expect called work 2 times }
test "isolated" { run main(how: "isolated") as owner expect result == "1 ready 0 taken 1 gone" }
test "race" { run main(how: "race") as owner later 2m expect result == "2 ready 0 taken" }
test "within" { run main(how: "within") as owner later 2m expect result == "1 ready 0 taken" }
test "first" { run main(how: "first") as owner later 2m expect result == "2 ready 0 taken" }
test "stop" { run main(how: "stop") as owner later 2m expect result == "2 ready 0 taken" }
test "run" { run main(how: "run") as owner expect result == "1 ready 0 taken" }
test "tool" { run main(how: "tool") as owner task plan calls inner() then returns "ok" expect result == "1 ready 0 taken" }
test "poison" { run main(how: "poison") as owner later 5d expect result == "0 ready 0 taken 1 aside 1 done" expect notified owner "is set aside" 1 time }
test "isolated ways" { run main(how: "isolated ways") as owner later 2m expect result == "1 ready 0 taken" }
test "outer" { run main(how: "outer") as owner expect result == "0 ready 0 taken" }
test "none begun" { run main(how: "none begun") as owner expect result == "1 ready 0 taken" }
"##;

#[test]
fn what_given_up_steps_had_taken_goes_back() {
    let p = Program::parse(PROGRAM).unwrap_or_else(|e| panic!("refused:\n{}", e.join("\n")));
    let reports = p.test();
    assert_eq!(reports.len(), 13);
    for r in reports {
        assert!(r.failures.is_empty(), "{}: {:?}", r.name, r.failures);
    }
    p.crashed(&|_| true, &mut |c| {
        let c = c.unwrap_or_else(|r| panic!("{}: {}", r.name, r.failures.join("\n")));
        if let Some(b) = c.broken.first() {
            let why = b.failures.join("\n");
            panic!("{}: killed at line {}, {}:\n{why}", c.name, b.at, b.line);
        }
    });
}

/// A store in a folder of its own, with one item in a queue.
struct Store(leash::board::FileBoard);

impl Store {
    fn new(name: &str) -> Store {
        let d = std::env::temp_dir().join(format!("leash-back-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let s = Store(leash::board::FileBoard(d.join("board.json")));
        s.ask(Op::Load {
            queue: "jobs".into(),
            item: json!({"id": "j1", "value": {"id": "j1"}, "state": "ready", "attempts": 0,
                "let_go": 0, "failed": 0, "created": 0, "updated": 0, "history": [], "seq": 1}),
        });
        s
    }

    fn ask(&self, op: Op) -> Value {
        leash::board::kept(&self.0, "", &op, 1).unwrap()
    }

    fn take(&self, run: &str) {
        let taken = self.ask(Op::Take {
            queue: "jobs".into(),
            ids: vec![("j1".into(), Value::Null)],
            limit: None,
            wip: None,
            run: run.into(),
            by: "main".into(),
            owner: String::new(),
            own: vec![],
        });
        assert_eq!(taken.as_array().unwrap().len(), 1, "{taken}");
    }

    fn back(&self, run: &str) -> Value {
        self.ask(Op::HandBack {
            run: run.into(),
            items: vec![("jobs".into(), "j1".into()), ("jobs".into(), "gone".into())],
            why: "given up".into(),
            idle: true,
        })
    }

    fn item(&self) -> Value {
        self.ask(Op::Items {
            queue: "jobs".into(),
        })[0]
            .clone()
    }
}

/// An item three runs took and left open begins no more by itself. A run
/// that gives it back time and again is one of them.
#[test]
fn a_run_that_gives_an_item_back_twice_is_counted_once() {
    let s = Store::new("once");
    for _ in 0..2 {
        s.take("one");
        assert_eq!(s.back("one"), json!([{"queue": "jobs", "id": "j1"}]));
        assert_eq!(s.item()["state"], "ready");
    }
    assert_eq!(s.item()["let_go"], 1);
    s.take("one");
    s.ask(Op::Release {
        run: "one".into(),
        why: "over".into(),
        idle: true,
        to: None,
    });
    assert_eq!(s.item()["let_go"], 1);
    s.take("two");
    // Another run has it now: the first has nothing to give back.
    assert_eq!(s.back("one"), json!([]));
    assert_eq!(s.item()["taken_by"], "two");
    s.back("two");
    assert_eq!(s.item()["let_go"], 2);
}

/// Another run that goes on from an earlier point has what the first still
/// had there, and not what had gone back.
#[test]
fn a_run_that_goes_on_in_its_place_has_what_was_still_in_hand() {
    let line = |addr: &str, kind: &str, data: Value| json!({"addr": addr, "path": "main", "kind": kind, "data": data});
    let taken = |addr: &str, id: &str| {
        line(
            addr,
            "queue.taken",
            json!({"queue": "jobs", "items": [{"id": id, "value": {"id": id}}]}),
        )
    };
    let back =
        json!({"items": [{"queue": "jobs", "id": "a"}], "failed": [{"queue": "jobs", "id": "b"}]});
    let mut kept = vec![
        line("1", "run.started", json!({"id": "x"})),
        taken("1.1[0]", "a"),
        taken("1.2[0]", "b"),
        taken("1.3", "c"),
        line("1[0]", "queue.released", back),
    ];
    let held = |kept: &[Value]| {
        let next = leash::travel::next("new", kept, kept.len());
        let ids = next.items.into_iter().map(|(_, id)| id);
        ids.collect::<Vec<_>>()
    };
    assert_eq!(held(&kept), ["c"]);
    kept.push(taken("1.1[1]", "a"));
    assert_eq!(held(&kept), ["c", "a"]);
}
