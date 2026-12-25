//! Event-driven work: a run that waits for a signal, signals gathered into
//! one run, watchers that cost no model, and following something until a
//! condition holds. Each test has a folder of its own, where the journals and
//! the inbox (`signals/`) of the runs it plays are kept.

use leash::host::{open_spec, Call, Host, ToolSpec, Turn, TurnRequest};
use leash::inbox::{FileInbox, Inbox, Signal};
use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!("leash-events-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn accepted(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")))
}

fn refused(src: &str, why: &str) {
    match Program::parse(src) {
        Ok(_) => panic!("accepted, but should be refused for: {why}"),
        Err(errs) => assert!(
            errs.iter().any(|e| e.contains(why)),
            "refused, but not for `{why}`:\n{}",
            errs.join("\n")
        ),
    }
}

fn kinds(journal: &Path) -> Vec<String> {
    std::fs::read_to_string(journal)
        .unwrap()
        .lines()
        .map(|l| {
            serde_json::from_str::<Value>(l).unwrap()["kind"]
                .as_str()
                .unwrap()
                .to_string()
        })
        .collect()
}

fn count(journal: &Path, kind: &str) -> usize {
    kinds(journal).iter().filter(|k| *k == kind).count()
}

/// What happens on the side while the run waits.
type During = Arc<Mutex<Option<Box<dyn FnMut() + Send>>>>;

/// A host with no model, whose tools answer from what the test holds.
#[derive(Clone, Default)]
struct Shop {
    /// What `list_reviews` answers now.
    reviews: Arc<Mutex<Value>>,
    /// What `get_pr` answers, one answer for each look; the last is repeated.
    prs: Arc<Mutex<Vec<Value>>>,
    calls: Arc<AtomicUsize>,
    /// Something that happens while a tool is being called.
    during: During,
}

impl Host for Shop {
    fn turn(&mut self, _: &TurnRequest) -> Result<Turn, String> {
        Err("no model here".into())
    }
    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        open_spec(full)
    }
    fn tool(&mut self, full: &str, _: &Value) -> Result<Value, String> {
        if let Some(f) = self.during.lock().unwrap().as_mut() {
            f();
        }
        if full == "shop.note" {
            return Ok(json!("noted"));
        }
        let looks = self.calls.fetch_add(1, Ordering::SeqCst);
        match full {
            "shop.list_reviews" => Ok(Value::String(self.reviews.lock().unwrap().to_string())),
            "shop.get_pr" => {
                let prs = self.prs.lock().unwrap();
                Ok(Value::String(prs[looks.min(prs.len() - 1)].to_string()))
            }
            other => Err(format!("no tool {other}")),
        }
    }
    fn judge(&mut self, _: &leash::ast::AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        None
    }
    fn handler(&mut self, _: &Call) -> Result<(), String> {
        Ok(())
    }
}

/// A host that must not be asked for anything.
struct Nothing;
impl Host for Nothing {
    fn turn(&mut self, _: &TurnRequest) -> Result<Turn, String> {
        panic!("a model was asked")
    }
    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        open_spec(full)
    }
    fn tool(&mut self, full: &str, _: &Value) -> Result<Value, String> {
        panic!("tool {full} was called")
    }
    fn judge(&mut self, _: &leash::ast::AgentDecl, _: &str, _: &str, _: &Value) -> Option<bool> {
        panic!("a judge was asked")
    }
    fn handler(&mut self, _: &Call) -> Result<(), String> {
        Ok(())
    }
}

const HEAD: &str = r#"
use roles { owner }
type Reply { thread: Text, text: Text }
type Review { id: Text, stars: Int, text: Text }
type Pr { id: Text, checks: Text }
signal customer_replied: Reply
signal review_received: Review
signal pr_updated: Pr
api shop {
  url: SHOP_URL
  tool list_reviews() -> List<Review> get "/reviews" "The reviews."
  tool get_pr(id: Text) -> Pr get "/pr/{id}" "A pull request."
  tool note(text: Text) -> Text post "/note" "Leaves a note."
}
"#;

fn play(p: &Program, j: &Path, host: &mut dyn Host, wf: &str) -> Outcome {
    play_at(p, j, host, wf, 0)
}

struct Boxed<'h>(&'h mut dyn Host);
impl Host for Boxed<'_> {
    fn turn(&mut self, r: &TurnRequest) -> Result<Turn, String> {
        self.0.turn(r)
    }
    fn tool_spec(&mut self, f: &str) -> ToolSpec {
        self.0.tool_spec(f)
    }
    fn tool(&mut self, f: &str, a: &Value) -> Result<Value, String> {
        self.0.tool(f, a)
    }
    fn judge(&mut self, a: &leash::ast::AgentDecl, t: &str, p: &str, o: &Value) -> Option<bool> {
        self.0.judge(a, t, p, o)
    }
    fn handler(&mut self, c: &Call) -> Result<(), String> {
        self.0.handler(c)
    }
}

fn play_at(p: &Program, j: &Path, host: &mut dyn Host, wf: &str, ahead_ms: u64) -> Outcome {
    let b = Boxed(host);
    Engine::new(p, b)
        .journal(j.to_str().unwrap())
        .clock_ahead(ahead_ms)
        .run(Some(wf), &json!({}), &json!({}), "owner")
        .unwrap()
        .outcome
}

fn send(p: &Program, runs: &Path, signal: &str, value: Value, id: &str) -> leash::Received {
    leash::receive_signal(p, runs, signal, &value, "owner", Some(id)).unwrap()
}

// ------------------------------------------------------ wait for a signal

const WAIT: &str = r#"
workflow main(tid: Text = "t1") -> Text {
  access { run: [owner] }
  on cancel { notify owner "stopped while waiting" }
  wait for signal customer_replied where reply.thread == tid timeout 3d -> reply
  return reply?.text ?? "nobody answered"
}
workflow log_reply(r: Reply) -> Text {
  on signal customer_replied as owner
  access { run: [owner] }
  return r.thread
}
"#;

fn waiting_program() -> Program {
    accepted(&format!("{HEAD}{WAIT}"))
}

#[test]
fn a_signal_that_fits_wakes_the_run_and_one_that_does_not_leaves_it_waiting() {
    let p = waiting_program();
    let d = dir("fits");
    let j = d.join("a.jsonl");
    assert!(matches!(
        play(&p, &j, &mut Nothing, "main"),
        Outcome::Waiting
    ));
    // The run says what it waits for, and until when.
    let s = leash::status(j.to_str().unwrap()).unwrap();
    assert_eq!(s["state"], "waiting");
    let w = &s["waits_for"][0];
    assert_eq!(w["signal"], "customer_replied");
    assert_eq!(w["match"], json!({"thread": "t1"}));
    assert!(w["until"].as_u64().unwrap() > s["wakes_at"].as_u64().unwrap() - 1);
    assert!(s["wakes_at"].as_u64().is_some());

    // Another thread's reply: kept, and it wakes nobody.
    let other = send(
        &p,
        &d,
        "customer_replied",
        json!({"thread": "t9", "text": "not yours"}),
        "e1",
    );
    assert!(other.waiting.is_empty());
    assert!(matches!(
        play(&p, &j, &mut Nothing, "main"),
        Outcome::Waiting
    ));
    assert_eq!(count(&j, "signal.received"), 0);

    // This thread's: the run is to be played, and takes it.
    let mine = send(
        &p,
        &d,
        "customer_replied",
        json!({"thread": "t1", "text": "mine"}),
        "e2",
    );
    assert_eq!(mine.waiting, vec![j.clone()]);
    match play(&p, &j, &mut Nothing, "main") {
        Outcome::Done(v) => assert_eq!(v, json!("mine")),
        o => panic!("{o:?}"),
    }
    // The wait had a `where` the engine cannot read in advance (a thread of
    // another run, a text that only looks equal): it still decides.
    assert_eq!(count(&j, "signal.received"), 1);
}

#[test]
fn the_where_decides_what_the_engine_cannot_match_in_advance() {
    let src = format!(
        "{HEAD}{}",
        r#"
workflow main(tid: Text = "t1") -> Text {
  access { run: [owner] }
  wait for signal customer_replied where reply.thread == tid && reply.text.len > 5 timeout 3d -> reply
  return reply?.text ?? "none"
}
"#
    );
    let p = accepted(&src);
    let d = dir("where");
    let j = d.join("a.jsonl");
    play(&p, &j, &mut Nothing, "main");
    // Fits the hint (the thread), not the rest: the run is played, and waits on.
    let short = send(
        &p,
        &d,
        "customer_replied",
        json!({"thread": "t1", "text": "ok"}),
        "e1",
    );
    assert_eq!(short.waiting.len(), 1);
    assert!(matches!(
        play(&p, &j, &mut Nothing, "main"),
        Outcome::Waiting
    ));
    assert_eq!(count(&j, "signal.received"), 0);
    send(
        &p,
        &d,
        "customer_replied",
        json!({"thread": "t1", "text": "long enough"}),
        "e2",
    );
    match play(&p, &j, &mut Nothing, "main") {
        Outcome::Done(v) => assert_eq!(v, json!("long enough")),
        o => panic!("{o:?}"),
    }
}

#[test]
fn the_time_runs_out_and_the_value_is_none() {
    let p = waiting_program();
    let d = dir("timeout");
    let j = d.join("a.jsonl");
    play(&p, &j, &mut Nothing, "main");
    // Two days later it still waits; three days later it goes on without.
    let two = 2 * 86_400_000;
    assert!(matches!(
        play_at(&p, &j, &mut Nothing, "main", two),
        Outcome::Waiting
    ));
    match play_at(&p, &j, &mut Nothing, "main", 3 * 86_400_000 + 1000) {
        Outcome::Done(v) => assert_eq!(v, json!("nobody answered")),
        o => panic!("{o:?}"),
    }
    assert_eq!(count(&j, "signal.timeout"), 1);
    // A reply that comes after is nobody's: the run is over and says the same.
    send(
        &p,
        &d,
        "customer_replied",
        json!({"thread": "t1", "text": "late"}),
        "e1",
    );
    match play_at(&p, &j, &mut Nothing, "main", 0) {
        Outcome::Done(v) => assert_eq!(v, json!("nobody answered")),
        o => panic!("{o:?}"),
    }
}

#[test]
fn played_again_the_run_calls_no_model_and_no_tool_and_writes_nothing() {
    let p = waiting_program();
    let d = dir("replay");
    let j = d.join("a.jsonl");
    play(&p, &j, &mut Nothing, "main");
    send(
        &p,
        &d,
        "customer_replied",
        json!({"thread": "t1", "text": "mine"}),
        "e1",
    );
    assert!(matches!(
        play(&p, &j, &mut Nothing, "main"),
        Outcome::Done(_)
    ));
    let before = std::fs::read_to_string(&j).unwrap();
    // Even if the inbox is emptied or holds something else now.
    std::fs::remove_dir_all(d.join("signals")).unwrap();
    send(
        &p,
        &d,
        "customer_replied",
        json!({"thread": "t1", "text": "again"}),
        "e2",
    );
    match play(&p, &j, &mut Nothing, "main") {
        Outcome::Done(v) => assert_eq!(v, json!("mine")),
        o => panic!("{o:?}"),
    }
    assert_eq!(std::fs::read_to_string(&j).unwrap(), before);
}

#[test]
fn a_signal_reaches_a_run_once_even_when_the_run_dies_after_taking_it() {
    let src = format!(
        "{HEAD}{}",
        r#"
workflow main(tid: Text = "t1") -> Text {
  access { run: [owner] }
  wait for signal customer_replied where first.thread == tid timeout 3d -> first
  wait for signal customer_replied where second.thread == tid timeout 3d -> second
  return "{first?.text} / {second?.text ?? "none"}"
}
"#
    );
    let p = accepted(&src);
    let d = dir("once");
    let j = d.join("a.jsonl");
    play(&p, &j, &mut Nothing, "main");
    send(
        &p,
        &d,
        "customer_replied",
        json!({"thread": "t1", "text": "one"}),
        "e1",
    );
    // The first wait takes it; the second is not given the same one.
    assert!(matches!(
        play(&p, &j, &mut Nothing, "main"),
        Outcome::Waiting
    ));
    assert_eq!(count(&j, "signal.received"), 1);
    // The process dies here and is started again, any number of times.
    for _ in 0..3 {
        assert!(matches!(
            play(&p, &j, &mut Nothing, "main"),
            Outcome::Waiting
        ));
        assert_eq!(count(&j, "signal.received"), 1);
    }
    // Dying before the line that says it was taken: it is taken when played
    // again, once.
    let text = std::fs::read_to_string(&j).unwrap();
    let cut: Vec<&str> = text
        .lines()
        .filter(|l| !l.contains("\"signal.received\""))
        .collect();
    let cut: Vec<&str> = cut
        .into_iter()
        .filter(|l| !l.contains("\"signal.waiting\"") || l.contains("\"1.1\""))
        .collect();
    std::fs::write(&j, cut.join("\n") + "\n").unwrap();
    assert!(matches!(
        play(&p, &j, &mut Nothing, "main"),
        Outcome::Waiting
    ));
    assert_eq!(count(&j, "signal.received"), 1);
    // The second comes, and is the second's.
    send(
        &p,
        &d,
        "customer_replied",
        json!({"thread": "t1", "text": "two"}),
        "e2",
    );
    match play(&p, &j, &mut Nothing, "main") {
        Outcome::Done(v) => assert_eq!(v, json!("one / two")),
        o => panic!("{o:?}"),
    }
    // The same delivery again (a webhook that retries) is one signal.
    let again = send(
        &p,
        &d,
        "customer_replied",
        json!({"thread": "t1", "text": "two"}),
        "e2",
    );
    assert!(again.duplicate);
}

#[test]
fn a_signal_that_came_just_before_the_wait_is_kept_for_it() {
    let p = Arc::new(accepted(&format!(
        "{HEAD}{}",
        r#"
workflow main(tid: Text = "t1") -> Text {
  access { run: [owner] }
  call note(text: "asking") -> said: Text
  wait for signal customer_replied where reply.thread == tid timeout 3d -> reply
  return reply?.text ?? "none"
}
"#
    )));
    let d = dir("early");
    let j = d.join("a.jsonl");
    let mut shop = Shop::default();
    // The reply arrives while the run is still on its way to the wait.
    let (pp, dd) = (p.clone(), d.clone());
    *shop.during.lock().unwrap() = Some(Box::new(move || {
        send(
            &pp,
            &dd,
            "customer_replied",
            json!({"thread": "t1", "text": "fast"}),
            "early",
        );
    }));
    match play(&p, &j, &mut shop, "main") {
        Outcome::Done(v) => assert_eq!(v, json!("fast")),
        o => panic!("{o:?}"),
    }
}

#[test]
fn a_signal_still_begins_the_runs_that_listen() {
    let p = waiting_program();
    let d = dir("listen");
    let got = send(
        &p,
        &d,
        "customer_replied",
        json!({"thread": "t1", "text": "x"}),
        "e1",
    );
    assert_eq!(got.begun.len(), 1);
    assert_eq!(got.begun[0].workflow, "log_reply");
    assert_eq!(
        got.begun[0].inputs,
        json!({"r": {"thread": "t1", "text": "x"}})
    );
}

#[test]
fn a_run_stopped_while_it_waits_is_wound_up() {
    let p = waiting_program();
    let d = dir("stop");
    let j = d.join("a.jsonl");
    play(&p, &j, &mut Nothing, "main");
    leash::cancel(&p, j.to_str().unwrap(), "owner", "no longer needed").unwrap();
    let s = leash::wind_up(&p, j.to_str().unwrap()).unwrap();
    assert_eq!(s["state"], "cancelled");
    assert_eq!(s["waits_for"], json!([]));
    assert_eq!(count(&j, "run.cancelled"), 1);
    assert_eq!(count(&j, "notify.sent"), 1, "its `on cancel` was played");
}

#[test]
fn a_wait_for_a_signal_must_have_an_end_and_a_signal_that_exists() {
    refused(
        &format!("{HEAD}workflow main() -> Text {{ wait for signal customer_replied -> r\n return \"x\" }}"),
        "has an end",
    );
    refused(
        &format!("{HEAD}workflow main() -> Text {{ wait for signal nope timeout 1h -> r\n return \"x\" }}"),
        "no signal of that name",
    );
    refused(
        &format!("{HEAD}workflow main() -> Text {{ wait for signal customer_replied where reply.nope == \"a\" timeout 1h -> reply\n return \"x\" }}"),
        "nope",
    );
    refused(
        &format!("{HEAD}workflow main() -> Text {{ wait for signal customer_replied where reply.thread timeout 1h -> reply\n return \"x\" }}"),
        "true or false",
    );
}

// ---------------------------------------------------------- the language

#[test]
fn tests_in_the_language_send_signals_while_a_run_waits() {
    let p = accepted(&format!(
        "{HEAD}{WAIT}{}",
        r#"
test "the reply comes" {
  run main(tid: "t1") as owner
  signal customer_replied(Reply { thread: "t2", text: "not mine" })
  signal customer_replied(Reply { thread: "t1", text: "mine" })
  expect done
  expect result == "mine"
  expect event signal.received
  expect begun log_reply
}
test "nobody answers" {
  run main(tid: "t1") as owner
  signal customer_replied(Reply { thread: "t2", text: "not mine" })
  later 3d
  expect done
  expect result == "nobody answered"
  expect event signal.timeout
}
test "two days in, it still waits" {
  run main(tid: "t1") as owner
  later 2d
  expect waiting
  expect event signal.waiting
}
test "stopped while it waits" {
  run main(tid: "t1") as owner
  cancel as owner "no longer needed"
  expect cancelled
}
"#
    ));
    for r in p.test() {
        assert!(
            r.failures.is_empty(),
            "test \"{}\":\n{}",
            r.name,
            r.failures.join("\n")
        );
    }
}

// ------------------------------------------------- gather, cap and skip

const GATHER: &str = r#"
workflow triage(batch: List<Review>) -> Int {
  on signal review_received as owner gather 2m at most 2 per hour skip r when r.stars >= 4
  access { run: [owner] }
  return batch.len
}
"#;

fn review(id: &str, stars: i64, at: u64) -> Signal {
    Signal {
        about: Default::default(),
        id: id.into(),
        name: "review_received".into(),
        value: json!({"id": id, "stars": stars, "text": "t"}),
        at,
        nth: 0,
        by: "owner".into(),
        kept: None,
    }
}

/// A `begin` that remembers what it was asked and writes the journal's first
/// line, as a begun run does.
fn beginner(
    runs: &Path,
    log: Arc<Mutex<Vec<leash::runtime::Spawn>>>,
    fail_first: bool,
) -> impl Fn(&leash::runtime::Spawn) -> Result<(), String> {
    let runs = runs.to_path_buf();
    let failed = Arc::new(AtomicUsize::new(0));
    move |req| {
        if fail_first && failed.fetch_add(1, Ordering::SeqCst) == 0 {
            return Err("the machine died".into());
        }
        log.lock().unwrap().push(req.clone());
        std::fs::write(runs.join(format!("{}.jsonl", req.id)), "{}\n").unwrap();
        Ok(())
    }
}

#[test]
fn signals_within_the_window_are_gathered_into_one_run_that_gets_the_list() {
    let p = accepted(&format!("{HEAD}{GATHER}"));
    let d = dir("gather");
    let inbox = FileInbox(d.join("signals"));
    let t0 = leash::inbox::now_ms() - 10_000_000;
    for (i, (id, stars, at)) in [("a", 1, 0), ("b", 5, 10_000), ("c", 2, 60_000)]
        .iter()
        .enumerate()
    {
        let _ = i;
        assert!(inbox.put(&review(id, *stars, t0 + at)).unwrap());
    }
    let log = Arc::new(Mutex::new(vec![]));
    let begin = beginner(&d, log.clone(), false);
    // The window is two minutes from the first: not over at 119 seconds.
    assert!(leash::events::tick(&p, &d, t0 + 119_000, &begin)
        .unwrap()
        .is_empty());
    let began = leash::events::tick(&p, &d, t0 + 120_000, &begin).unwrap();
    assert_eq!(began.len(), 1);
    let run = log.lock().unwrap()[0].clone();
    assert_eq!(run.workflow, "triage");
    // The five-star review is skipped before any run: the run has a and c.
    let ids: Vec<&str> = run.inputs["batch"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["a", "c"]);
    assert_eq!(run.origin["gathered"], 2);
    // Looked at again: nothing is begun twice, and what is in a batch is not
    // gathered again.
    assert!(leash::events::tick(&p, &d, t0 + 130_000, &begin)
        .unwrap()
        .is_empty());
    assert_eq!(log.lock().unwrap().len(), 1);
}

#[test]
fn at_most_so_many_runs_an_hour_and_the_excess_rides_on_the_next() {
    let p = accepted(&format!("{HEAD}{GATHER}"));
    let d = dir("cap");
    let inbox = FileInbox(d.join("signals"));
    let t0 = leash::inbox::now_ms() - 10_000_000;
    let log = Arc::new(Mutex::new(vec![]));
    let begin = beginner(&d, log.clone(), false);
    let batch = |n: &str, at: u64, now: u64| {
        inbox.put(&review(n, 1, t0 + at)).unwrap();
        leash::events::tick(&p, &d, t0 + now, &begin).unwrap()
    };
    assert_eq!(batch("a", 0, 120_000).len(), 1);
    assert_eq!(batch("b", 600_000, 720_000).len(), 1);
    // The third inside the hour waits, and so does the fourth.
    assert!(batch("c", 1_200_000, 1_320_000).is_empty());
    assert!(batch("d", 1_300_000, 1_500_000).is_empty());
    let held = leash::events::held(&p, &d, t0 + 1_500_000);
    assert_eq!(held[0]["waiting"], 2);
    assert_eq!(held[0]["runs_last_hour"], 2);
    // The hour after the first run: one run, with both that waited.
    assert_eq!(
        leash::events::tick(&p, &d, t0 + 3_600_000 + 130_000, &begin)
            .unwrap()
            .len(),
        1
    );
    let last = log.lock().unwrap().last().unwrap().clone();
    let ids: Vec<&str> = last.inputs["batch"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["c", "d"]);
}

#[test]
fn a_batch_made_before_the_process_died_is_begun_by_the_next_look_and_only_once() {
    let p = accepted(&format!("{HEAD}{GATHER}"));
    let d = dir("gather_crash");
    let inbox = FileInbox(d.join("signals"));
    let t0 = leash::inbox::now_ms() - 10_000_000;
    inbox.put(&review("a", 1, t0)).unwrap();
    let log = Arc::new(Mutex::new(vec![]));
    let begin = beginner(&d, log.clone(), true);
    // Dies when it is begun: the batch is already written.
    assert!(leash::events::tick(&p, &d, t0 + 120_000, &begin).is_err());
    assert!(log.lock().unwrap().is_empty());
    let again = leash::events::tick(&p, &d, t0 + 125_000, &begin).unwrap();
    assert_eq!(again.len(), 1);
    assert!(leash::events::tick(&p, &d, t0 + 130_000, &begin)
        .unwrap()
        .is_empty());
    assert_eq!(log.lock().unwrap().len(), 1);
}

#[test]
fn an_emit_step_and_a_skip_decide_at_once_what_gathers_waits_for_its_window() {
    let p = accepted(&format!(
        "{HEAD}{GATHER}{}{}",
        r#"
workflow triage_one(r: Review) -> Text {
  on signal review_received as owner skip r when r.text == "spam"
  access { run: [owner] }
  return r.id
}
"#,
        r#"
workflow poster() -> Int {
  access { run: [owner] }
  emit review_received(Review { id: "x", stars: 1, text: "spam" })
  emit review_received(Review { id: "y", stars: 1, text: "real" })
  return 1
}
"#
    ));
    let d = dir("emit");
    let j = d.join("a.jsonl");
    let begun: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = begun.clone();
    let b = Boxed(&mut Nothing);
    let r = Engine::new(&p, b)
        .journal(j.to_str().unwrap())
        .on_spawn(move |req| {
            seen.lock()
                .unwrap()
                .push(format!("{}:{}", req.workflow, req.inputs));
            Ok(())
        })
        .run(Some("poster"), &json!({}), &json!({}), "owner")
        .unwrap();
    assert!(matches!(r.outcome, Outcome::Done(_)));
    // `triage` gathers: nothing begun for it. `triage_one` skips the spam.
    let begun = begun.lock().unwrap().clone();
    assert_eq!(begun.len(), 1, "{begun:?}");
    assert!(begun[0].starts_with("triage_one:") && begun[0].contains("\"y\""));
    let first: Value = serde_json::from_str(
        std::fs::read_to_string(&j)
            .unwrap()
            .lines()
            .find(|l| l.contains("signal.emitted"))
            .unwrap(),
    )
    .unwrap();
    assert_eq!(first["data"]["skipped"], json!(["triage_one"]));
    assert_eq!(first["data"]["gathered"], json!(["triage"]));
    // And the gathering listener finds both in the inbox.
    assert_eq!(
        FileInbox(d.join("signals"))
            .list("review_received", 0, u64::MAX, &Default::default())
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn what_gathers_and_what_is_capped_must_be_written_so_that_it_can_work() {
    refused(
        &format!("{HEAD}workflow t(r: Review) -> Int {{ on signal review_received as owner gather 2m\n return 1 }}"),
        "its first input must be the list of them",
    );
    refused(
        &format!("{HEAD}workflow t(r: Review) -> Int {{ on signal review_received as owner at most 3 per hour\n return 1 }}"),
        "needs `gather`",
    );
    refused(
        &format!("{HEAD}workflow t(r: Review) -> Int {{ on signal review_received as owner skip x when q.stars > 3\n return 1 }}"),
        "`q`",
    );
}

// ---------------------------------------------------------------- urgent

const URGENT: &str = r#"
workflow triage(batch: List<Review>) -> Int {
  on signal review_received as owner gather 2m at most 1 per hour skip r when r.stars >= 4 urgent r when r.stars == 1
  access { run: [owner] }
  return batch.len
}
"#;

#[test]
fn an_urgent_signal_begins_its_run_at_once_alone_and_is_not_held_back_by_the_cap() {
    let p = accepted(&format!("{HEAD}{URGENT}"));
    let d = dir("urgent");
    let inbox = FileInbox(d.join("signals"));
    let t0 = leash::inbox::now_ms() - 10_000_000;
    let log = Arc::new(Mutex::new(vec![]));
    let begin = beginner(&d, log.clone(), false);
    // Routine work fills the hour's one run.
    inbox.put(&review("a", 3, t0)).unwrap();
    assert_eq!(
        leash::events::tick(&p, &d, t0 + 120_000, &begin)
            .unwrap()
            .len(),
        1
    );
    // A two-star review waits for the next hour; a one-star one does not
    // wait at all: the first look after it begins its run, with it alone.
    inbox.put(&review("b", 2, t0 + 200_000)).unwrap();
    inbox.put(&review("c", 1, t0 + 201_000)).unwrap();
    inbox.put(&review("d", 5, t0 + 202_000)).unwrap();
    let began = leash::events::tick(&p, &d, t0 + 202_500, &begin).unwrap();
    assert_eq!(began.len(), 1, "{began:?}");
    let run = log.lock().unwrap().last().unwrap().clone();
    assert!(run.id.starts_with("urgent-"), "{}", run.id);
    let ids: Vec<&str> = run.inputs["batch"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["c"]);
    assert_eq!(run.origin["from"], "urgent");
    // On record: the batch says it was urgent, and why.
    let batch: Value = serde_json::from_str(
        &std::fs::read_to_string(
            d.join("signals")
                .join("batches")
                .join(format!("{}.json", run.id)),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(batch["urgent"], true);
    assert_eq!(batch["origin"]["urgent"], "r.stars == 1");
    // Looked at again, nothing begins twice; the urgent run is not counted by
    // `at most`, and the routine review still waits for the next hour.
    assert!(leash::events::tick(&p, &d, t0 + 400_000, &begin)
        .unwrap()
        .is_empty());
    let held = leash::events::held(&p, &d, t0 + 400_000);
    assert_eq!(held[0]["waiting"], 1);
    assert_eq!(held[0]["runs_last_hour"], 1);
    assert_eq!(held[0]["urgent_last_hour"], 1);
    assert_eq!(
        leash::events::tick(&p, &d, t0 + 3_600_000 + 130_000, &begin)
            .unwrap()
            .len(),
        1
    );
    let last = log.lock().unwrap().last().unwrap().clone();
    let ids: Vec<&str> = last.inputs["batch"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["b"]);
    assert_eq!(log.lock().unwrap().len(), 3);
}

#[test]
fn urgent_needs_gather_and_names_only_the_signal() {
    refused(
        &format!("{HEAD}workflow t(r: List<Review>) -> Int {{ on signal review_received as owner urgent r when r.stars == 1\n return 1 }}"),
        "without `gather`",
    );
    refused(
        &format!("{HEAD}workflow t(r: List<Review>) -> Int {{ on signal review_received as owner gather 2m urgent x when q.stars == 1\n return 1 }}"),
        "`q`",
    );
}

// ----------------------------------------------------------------- watch

const WATCH: &str = r#"
watch r: Review in list_reviews() every 10m as owner by r.id emit review_received(r)
workflow triage(r: Review) -> Text {
  on signal review_received as owner
  access { run: [owner] }
  return r.id
}
"#;

fn reviews(ids: &[(&str, &str)]) -> Value {
    Value::Array(
        ids.iter()
            .map(|(i, t)| json!({"id": i, "stars": 3, "text": t}))
            .collect(),
    )
}

/// One look of the watcher, as its schedule would begin it: a journal of its
/// own. Returns how many signals it sent and which runs they begin.
fn look(
    p: &Program,
    d: &Path,
    n: usize,
    host: &mut dyn Host,
    seen: &Arc<leash::events::MemorySeen>,
    inbox: &Arc<leash::inbox::MemoryInbox>,
) -> (Outcome, Vec<String>) {
    let j = d.join(format!("look{n}.jsonl"));
    let begun: Arc<Mutex<Vec<String>>> = Arc::default();
    let log = begun.clone();
    let b = Boxed(host);
    let r = Engine::new(p, b)
        .journal(j.to_str().unwrap())
        .inbox(inbox.clone())
        .seen(seen.clone())
        .on_spawn(move |req| {
            log.lock()
                .unwrap()
                .push(req.inputs["r"]["id"].as_str().unwrap().to_string());
            Ok(())
        })
        .run(
            Some("watch_review_received"),
            &json!({}),
            &json!({}),
            "owner",
        )
        .unwrap();
    let begun = begun.lock().unwrap().clone();
    (r.outcome, begun)
}

#[test]
fn a_watcher_sends_nothing_on_its_first_look_and_a_signal_for_each_new_item_after() {
    let p = accepted(&format!("{HEAD}{WATCH}"));
    let d = dir("watch");
    let (seen, inbox) = (
        Arc::new(leash::events::MemorySeen::new()),
        Arc::new(leash::inbox::MemoryInbox::new()),
    );
    let mut shop = Shop::default();
    *shop.reviews.lock().unwrap() = reviews(&[("r1", "a"), ("r2", "b")]);
    // From now: what is there is only noted.
    let (out, begun) = look(&p, &d, 1, &mut shop, &seen, &inbox);
    assert!(
        matches!(out, Outcome::Done(ref v) if *v == json!(0)),
        "{out:?}"
    );
    assert!(begun.is_empty());
    // Nothing new: nothing sent.
    assert!(look(&p, &d, 2, &mut shop, &seen, &inbox).1.is_empty());
    // One new: one signal, and the listener begins one run, for it.
    *shop.reviews.lock().unwrap() = reviews(&[("r1", "a"), ("r2", "b"), ("r3", "c")]);
    let (out, begun) = look(&p, &d, 3, &mut shop, &seen, &inbox);
    assert!(
        matches!(out, Outcome::Done(ref v) if *v == json!(1)),
        "{out:?}"
    );
    assert_eq!(begun, ["r3"]);
    // Seen now: not told again. A changed item is not told unless asked.
    *shop.reviews.lock().unwrap() = reviews(&[("r1", "a"), ("r2", "edited"), ("r3", "c")]);
    assert!(look(&p, &d, 4, &mut shop, &seen, &inbox).1.is_empty());
    // The signal is in the inbox for runs that wait for it.
    let all = inbox
        .list("review_received", 0, u64::MAX, &Default::default())
        .unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].value["id"], "r3");
    // Played again from its journal, a look calls no tool and tells nothing.
    let calls = shop.calls.load(Ordering::SeqCst);
    let again = look(&p, &d, 3, &mut Nothing, &seen, &inbox);
    assert!(matches!(again.0, Outcome::Done(_)));
    assert!(again.1.is_empty());
    assert_eq!(shop.calls.load(Ordering::SeqCst), calls);
    assert_eq!(
        inbox
            .list("review_received", 0, u64::MAX, &Default::default())
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn a_watcher_can_start_from_the_start_and_tell_what_changed() {
    let p = accepted(&format!(
        "{HEAD}{}",
        r#"
watch r: Review in list_reviews() every 1h as owner by r.id changed from start emit review_received(r)
workflow triage(r: Review) -> Text {
  on signal review_received as owner
  access { run: [owner] }
  return r.id
}
"#
    ));
    let d = dir("watch_start");
    let (seen, inbox) = (
        Arc::new(leash::events::MemorySeen::new()),
        Arc::new(leash::inbox::MemoryInbox::new()),
    );
    let mut shop = Shop::default();
    *shop.reviews.lock().unwrap() = reviews(&[("r1", "a"), ("r2", "b")]);
    assert_eq!(look(&p, &d, 1, &mut shop, &seen, &inbox).1, ["r1", "r2"]);
    assert!(look(&p, &d, 2, &mut shop, &seen, &inbox).1.is_empty());
    *shop.reviews.lock().unwrap() = reviews(&[("r1", "a"), ("r2", "edited")]);
    assert_eq!(look(&p, &d, 3, &mut shop, &seen, &inbox).1, ["r2"]);
}

#[test]
fn a_watcher_that_died_after_deciding_tells_each_item_once_and_keeps_what_it_saw() {
    let p = accepted(&format!("{HEAD}{WATCH}"));
    let d = dir("watch_crash");
    let (seen, inbox) = (
        Arc::new(leash::events::MemorySeen::new()),
        Arc::new(leash::inbox::MemoryInbox::new()),
    );
    let mut shop = Shop::default();
    *shop.reviews.lock().unwrap() = reviews(&[("r1", "a")]);
    look(&p, &d, 1, &mut shop, &seen, &inbox);
    *shop.reviews.lock().unwrap() = reviews(&[("r1", "a"), ("r2", "b")]);
    look(&p, &d, 2, &mut shop, &seen, &inbox);
    // The look is cut off after it decided what to tell and before it kept
    // what it saw: the store is as it was, the journal says r2 is to be told.
    let j = d.join("look2.jsonl");
    let text = std::fs::read_to_string(&j).unwrap();
    let upto: Vec<&str> = text
        .lines()
        .take_while(|l| !l.contains("\"signal.emitted\""))
        .collect();
    std::fs::write(&j, upto.join("\n") + "\n").unwrap();
    let fresh = Arc::new(leash::events::MemorySeen::new());
    use leash::events::Seen;
    fresh
        .put(
            "watch_review_received",
            &[("r1".to_string(), "x".to_string())].into(),
        )
        .unwrap();
    let inbox2 = Arc::new(leash::inbox::MemoryInbox::new());
    let (out, begun) = look(&p, &d, 2, &mut Nothing, &fresh, &inbox2);
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    assert_eq!(
        begun,
        ["r2"],
        "told once, from the journal, with no tool called"
    );
    assert!(fresh
        .get("watch_review_received")
        .unwrap()
        .unwrap()
        .contains_key("r2"));
}

#[test]
fn a_watch_is_a_workflow_on_a_schedule_and_the_plan_shows_it() {
    let p = accepted(&format!("{HEAD}{WATCH}"));
    let w = p.file.workflow("watch_review_received").unwrap();
    assert_eq!(w.body.schedules.len(), 1);
    assert!(p.plan_text(None).unwrap().contains("watch"));
    refused(
        &format!("{HEAD}watch r: Review in list_reviews() every 10s as owner by r.id emit review_received(r)"),
        "from 1m",
    );
    refused(
        &format!("{HEAD}watch r: Review in list_reviews() every 10m as owner by r.nope emit review_received(r)"),
        "nope",
    );
    refused(
        &format!("{HEAD}watch r: Review in list_reviews() every 10m as owner by r.id emit review_received(r.id)"),
        "review_received",
    );
}

// ---------------------------------------------------------------- follow

const FOLLOW: &str = r#"
workflow main(id: Text = "7") -> Text {
  access { run: [owner] }
  follow get_pr(id: id) -> pr: Pr every 30m for 2d until pr.checks == "green" wake on pr_updated as u where u.id == id {
    call note(text: "not yet: {pr.checks}") -> n: Text
  }
  return pr.checks
}
"#;

fn prs(list: &[&str]) -> Arc<Mutex<Vec<Value>>> {
    Arc::new(Mutex::new(
        list.iter()
            .map(|c| json!({"id": "7", "checks": c}))
            .collect(),
    ))
}

const MIN: u64 = 60_000;

#[test]
fn a_follow_looks_again_after_each_interval_until_the_condition_holds() {
    let p = accepted(&format!("{HEAD}{FOLLOW}"));
    let d = dir("follow");
    let j = d.join("a.jsonl");
    let mut shop = Shop {
        prs: prs(&["pending", "pending", "green"]),
        ..Default::default()
    };
    // The first look is at once; not green, so the run waits and says so.
    assert!(matches!(play(&p, &j, &mut shop, "main"), Outcome::Waiting));
    let s = leash::status(j.to_str().unwrap()).unwrap();
    assert_eq!(s["follows"][0]["tool"], "get_pr");
    assert_eq!(s["follows"][0]["looks"], 1);
    assert_eq!(s["follows"][0]["every"], "30m");
    assert!(s["follows"][0]["next_look"].as_u64().is_some());
    assert!(
        s["follows"][0]["deadline"].as_u64().unwrap()
            > s["follows"][0]["next_look"].as_u64().unwrap()
    );
    // Before the half hour: nothing is looked at.
    assert!(matches!(
        play_at(&p, &j, &mut shop, "main", 20 * MIN),
        Outcome::Waiting
    ));
    assert_eq!(shop.calls.load(Ordering::SeqCst), 1);
    // At the half hour: a second look, still pending.
    assert!(matches!(
        play_at(&p, &j, &mut shop, "main", 31 * MIN),
        Outcome::Waiting
    ));
    assert_eq!(count(&j, "follow.looked"), 2);
    // An hour on: green, the follow ends and the run goes on.
    match play_at(&p, &j, &mut shop, "main", 62 * MIN) {
        Outcome::Done(v) => assert_eq!(v, json!("green")),
        o => panic!("{o:?}"),
    }
    assert_eq!(shop.calls.load(Ordering::SeqCst), 3);
    // The steps of a follow ran after each look that did not end it.
    assert_eq!(count(&j, "call.done"), 3 + 2);
    let done: Value = serde_json::from_str(
        std::fs::read_to_string(&j)
            .unwrap()
            .lines()
            .find(|l| l.contains("follow.done"))
            .unwrap(),
    )
    .unwrap();
    assert_eq!(done["data"]["reason"], "until");
    // No follow is open any more, and played again nothing is called.
    assert_eq!(
        leash::status(j.to_str().unwrap()).unwrap()["follows"],
        json!([])
    );
    assert!(matches!(
        play_at(&p, &j, &mut Nothing, "main", 62 * MIN),
        Outcome::Done(_)
    ));
}

#[test]
fn a_follow_gives_up_at_its_deadline_with_the_last_look() {
    let p = accepted(&format!("{HEAD}{FOLLOW}"));
    let d = dir("follow_deadline");
    let j = d.join("a.jsonl");
    let mut shop = Shop {
        prs: prs(&["pending"]),
        ..Default::default()
    };
    assert!(matches!(play(&p, &j, &mut shop, "main"), Outcome::Waiting));
    let day = 24 * 60 * MIN;
    // Played at long intervals, as a server that sweeps would.
    let mut at = 0;
    let out = loop {
        at += 30 * MIN;
        match play_at(&p, &j, &mut shop, "main", at) {
            Outcome::Waiting if at < 3 * day => continue,
            o => break o,
        }
    };
    match out {
        Outcome::Done(v) => assert_eq!(v, json!("pending")),
        o => panic!("{o:?}"),
    }
    assert!(at >= 2 * day, "not before its two days: {at}");
    let done: Value = serde_json::from_str(
        std::fs::read_to_string(&j)
            .unwrap()
            .lines()
            .find(|l| l.contains("follow.done"))
            .unwrap(),
    )
    .unwrap();
    assert_eq!(done["data"]["reason"], "deadline");
}

#[test]
fn a_signal_that_fits_brings_the_next_look_forward() {
    let p = accepted(&format!("{HEAD}{FOLLOW}"));
    let d = dir("follow_wake");
    let j = d.join("a.jsonl");
    let mut shop = Shop {
        prs: prs(&["pending", "green"]),
        ..Default::default()
    };
    assert!(matches!(play(&p, &j, &mut shop, "main"), Outcome::Waiting));
    // Another pull request's update: nothing to do with this one.
    let other = send(
        &p,
        &d,
        "pr_updated",
        json!({"id": "8", "checks": "green"}),
        "e1",
    );
    assert!(other.waiting.is_empty());
    let mine = send(
        &p,
        &d,
        "pr_updated",
        json!({"id": "7", "checks": "green"}),
        "e2",
    );
    assert_eq!(mine.waiting, vec![j.clone()]);
    // Five minutes in, not the half hour: the signal is why it looks now.
    match play_at(&p, &j, &mut shop, "main", 5 * MIN) {
        Outcome::Done(v) => assert_eq!(v, json!("green")),
        o => panic!("{o:?}"),
    }
    assert_eq!(count(&j, "signal.received"), 1);
}

#[test]
fn a_follow_stopped_while_it_waits_is_wound_up_and_no_longer_open() {
    let p = accepted(&format!("{HEAD}{FOLLOW}"));
    let d = dir("follow_stop");
    let j = d.join("a.jsonl");
    let mut shop = Shop {
        prs: prs(&["pending"]),
        ..Default::default()
    };
    play(&p, &j, &mut shop, "main");
    assert_eq!(
        leash::status(j.to_str().unwrap()).unwrap()["follows"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    leash::cancel(&p, j.to_str().unwrap(), "owner", "merged by hand").unwrap();
    let s = leash::wind_up(&p, j.to_str().unwrap()).unwrap();
    assert_eq!(s["state"], "cancelled");
    assert_eq!(s["follows"], json!([]));
}

#[test]
fn a_follow_must_say_how_often_for_how_long_and_until_what() {
    refused(
        &format!("{HEAD}workflow main() -> Text {{ follow get_pr(id: \"1\") -> pr: Pr every 30m until pr.checks == \"green\"\n return \"x\" }}"),
        "for how long",
    );
    refused(
        &format!("{HEAD}workflow main() -> Text {{ follow get_pr(id: \"1\") -> pr: Pr every 30m for 2d until pr.checks\n return \"x\" }}"),
        "true or false",
    );
    refused(
        &format!("{HEAD}workflow main() -> Text {{ follow get_pr(id: \"1\") -> pr: Pr every 30m for 2d until pr.checks == \"g\" wake on nope as u\n return \"x\" }}"),
        "no signal of that name",
    );
}

#[test]
fn the_reviews_example_passes_its_own_tests() {
    let program = Program::load("examples/reviews").unwrap_or_else(|e| panic!("{}", e.join("\n")));
    for r in program.test() {
        assert!(
            r.failures.is_empty(),
            "test \"{}\":\n{}",
            r.name,
            r.failures.join("\n")
        );
    }
}
