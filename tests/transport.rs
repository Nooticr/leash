//! Members of a workspace in processes of their own, talking over a transport.
//!
//! No NATS server is needed here: the log is `MemoryTransport`, which has
//! JetStream's semantics (publishing deduplicated by message id within a
//! window, durable consumers, a message not acknowledged offered again). Two
//! `serve_member` calls in one test are two processes as far as the signals
//! go: each has a folder of its own and only the log between them. The same
//! scenarios run against a real server in `tests/nats.rs` (`#[ignore]`).

use leash::host::{open_spec, Call, Host, ToolSpec, Turn, TurnRequest};
use leash::transport::{self, MemoryTransport, Transport};
use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};

use std::sync::Arc;

#[path = "support_transport/mod.rs"]
mod support;
use std::time::Duration;
use support::*;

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

fn said_messages(log: &MemoryTransport) -> Vec<(String, String, Vec<u8>)> {
    log.messages("leash.pair.signal.said")
}

// ---------------------------------------------------------------------------
// The outbox

#[test]
fn what_a_run_says_is_published_from_its_journal_once_whatever_crashes() {
    let d = pair("outbox", B);
    let a = Program::load(&s(&d.join("a"))).unwrap();
    let runs = dir("outbox-runs");
    let journal = s(&runs.join("r1.jsonl"));
    let play = || {
        Engine::new(&a, Nothing)
            .journal(&journal)
            .on_spawn(|_| Ok(()))
            .run(
                Some("relay"),
                &json!({"n": {"text": "hi"}}),
                &json!({}),
                "owner",
            )
            .unwrap()
    };
    assert!(matches!(play().outcome, Outcome::Done(_)));
    let log = MemoryTransport::new();
    let wanted = |sig: &str| sig == "said";

    // The log has it, and the answer is lost: the mark is not written.
    log.lose_publish_answers(1);
    let records = transport::Records::open(&runs);
    assert!(records
        .publish_all(log.as_ref(), "pair", "a", &runs, &wanted)
        .is_err());
    assert_eq!(said_messages(&log).len(), 1);
    assert_eq!(records.published(), 0);

    // The next look publishes it again, under the same id: the log takes it
    // for the one it has.
    assert_eq!(
        records
            .publish_all(log.as_ref(), "pair", "a", &runs, &wanted)
            .unwrap(),
        1
    );
    assert_eq!(said_messages(&log).len(), 1);
    assert_eq!(log.deduplicated(), 1);
    assert_eq!(records.published(), 1);

    // A process that starts again reads what was published from disk.
    let again = transport::Records::open(&runs);
    assert_eq!(again.published(), 1);
    assert_eq!(
        again
            .publish_all(log.as_ref(), "pair", "a", &runs, &wanted)
            .unwrap(),
        0
    );

    // The run played again from its journal calls nothing and publishes nothing.
    assert!(matches!(play().outcome, Outcome::Done(_)));
    assert_eq!(
        again
            .publish_all(log.as_ref(), "pair", "a", &runs, &wanted)
            .unwrap(),
        0
    );
    assert_eq!(said_messages(&log).len(), 1);

    // Even with the record gone, and the log's window over, the id is the
    // same: the message is there twice and the receiver, below, takes it once.
    let id = said_messages(&log)[0].1.clone();
    assert!(id.starts_with("a:"), "{id}");
    std::fs::remove_dir_all(runs.join("transport")).unwrap();
    log.set_dedup_window(Duration::from_millis(0));
    let lost = transport::Records::open(&runs);
    assert_eq!(
        lost.publish_all(log.as_ref(), "pair", "a", &runs, &wanted)
            .unwrap(),
        1
    );
    let all = said_messages(&log);
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].1, all[1].1);
    assert_eq!(all[0].2, all[1].2);

    // A signal nobody else may hear is not published.
    let none = transport::Records::open(&dir("outbox-none"));
    assert_eq!(
        none.publish_all(log.as_ref(), "pair", "a", &runs, &|_| false)
            .unwrap(),
        0
    );
}

#[test]
fn the_message_is_what_the_journal_says() {
    let d = pair("envelope", B);
    let a = Program::load(&s(&d.join("a"))).unwrap();
    let runs = dir("envelope-runs");
    let journal = s(&runs.join("r1.jsonl"));
    Engine::new(&a, Nothing)
        .journal(&journal)
        .on_spawn(|_| Ok(()))
        .run(
            Some("relay"),
            &json!({"n": {"text": "hi"}}),
            &json!({}),
            "owner",
        )
        .unwrap();
    let text = std::fs::read_to_string(&journal).unwrap();
    let all = transport::emitted("a", &text);
    assert_eq!(all.len(), 1);
    let e = &all[0];
    assert_eq!((e.signal.as_str(), e.member.as_str()), ("said", "a"));
    assert_eq!(e.value, json!({"text": "hi"}));
    assert_eq!(transport::Envelope::from_bytes(&e.to_bytes()).unwrap(), *e);
    // Half a line at the end, as a crash leaves it, is not read.
    let torn = format!("{text}{{\"ts\":1,\"kind\":\"signal.emi");
    assert_eq!(transport::emitted("a", &torn), all);
    assert_eq!(
        transport::subject_of("pair", "said"),
        "leash.pair.signal.said"
    );
}

// ---------------------------------------------------------------------------
// Two members, two processes

#[test]
fn a_signal_crosses_from_one_member_to_the_other_through_the_log() {
    let d = pair("cross", B);
    let (ra, rb) = (dir("cross-a"), dir("cross-b"));
    let log = MemoryTransport::new();
    let (a, b) = (
        member(&d, "a", &ra, &dynlog(&log), "pair"),
        member(&d, "b", &rb, &dynlog(&log), "pair"),
    );

    ping(&a, "hello", "hook-1");
    // The same webhook again is the same signal.
    ping(&a, "hello", "hook-1");

    let run = until("a run of b", || journals(&rb).first().cloned());
    let st = until("b done", || {
        let st = leash::status(&s(&run)).ok()?;
        (st["state"] == "done").then_some(st)
    });
    assert_eq!(st["workflow"], "hear");
    assert_eq!(st["origin"]["member"], "a");
    assert_eq!(st["origin"]["signal"], "said");
    // Said once, on the log, under an id made from the member, run and step.
    until("published", || {
        (said_messages(&log).len() == 1).then_some(())
    });
    assert_eq!(said_messages(&log).len(), 1);
    // And once in b: one run, one signal kept.
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(journals(&rb).len(), 1);
    assert_eq!(std::fs::read_dir(rb.join("signals")).unwrap().count(), 1);
    // The emitting journal says what it said, and nothing about who took it.
    let ja = std::fs::read_to_string(journals(&ra)[0].clone()).unwrap();
    assert!(ja.contains("\"signal.emitted\""));
    // Each member is audited against its own program, in its own folder.
    let (pa, pb) = (
        Program::load(&s(&d.join("a"))).unwrap(),
        Program::load(&s(&d.join("b"))).unwrap(),
    );
    let (au, bu) = (
        pa.audit(&s(&journals(&ra)[0])).unwrap(),
        pb.audit(&s(&run)).unwrap(),
    );
    assert!(
        au.problems.is_empty() && au.remaining.is_empty(),
        "{:?}",
        au.problems
    );
    assert!(
        bu.problems.is_empty() && bu.remaining.is_empty(),
        "{:?}",
        bu.problems
    );
    // The member says where it stands.
    let (code, t) = call("GET", &format!("{b}/transport"), None);
    assert_eq!(code, 200);
    assert_eq!(t["member"], "b");
    assert_eq!(t["workspace"], "pair");
    assert_eq!(t["dead_letters"], 0);
    until("taken", || {
        (call("GET", &format!("{b}/transport"), None).1["taken"].as_u64()? >= 1).then_some(())
    });
    let (_, ta) = call("GET", &format!("{a}/transport"), None);
    assert_eq!(ta["published"], 1);
}

#[test]
fn a_delivery_whose_acknowledgement_is_lost_is_offered_again_and_taken_once() {
    let d = pair("redeliver", B);
    let (ra, rb) = (dir("redeliver-a"), dir("redeliver-b"));
    let log = MemoryTransport::new();
    log.set_ack_wait(Duration::from_millis(300));
    // b records the signal, begins its run, and the acknowledgement is lost.
    log.lose_acks(2);
    let (a, _b) = (
        member(&d, "a", &ra, &dynlog(&log), "pair"),
        member(&d, "b", &rb, &dynlog(&log), "pair"),
    );
    ping(&a, "twice", "hook-2");
    let run = until("the run of b", || journals(&rb).first().cloned());
    until("b done", || {
        (leash::status(&s(&run)).ok()?["state"] == "done").then_some(())
    });
    // It was offered again (the acknowledgement was lost twice) until one got
    // through, and nothing was done twice.
    until("acknowledged at last", || {
        (log.unfinished("b-said") == 0).then_some(())
    });
    assert_eq!(said_messages(&log).len(), 1);
    assert_eq!(journals(&rb).len(), 1);
    assert_eq!(std::fs::read_dir(rb.join("signals")).unwrap().count(), 1);
    let text = std::fs::read_to_string(&run).unwrap();
    assert_eq!(text.matches("\"run.started\"").count(), 1);
    assert!(dead_letters(&rb).is_empty());
}

#[test]
fn a_member_that_was_down_takes_what_was_said_while_it_was() {
    let d = pair("down", B);
    let (ra, rb) = (dir("down-a"), dir("down-b"));
    let log = MemoryTransport::new();
    let a = member(&d, "a", &ra, &dynlog(&log), "pair");
    ping(&a, "while you were out", "hook-3");
    until("published", || {
        (said_messages(&log).len() == 1).then_some(())
    });
    // b starts only now: its durable consumer is created, and the log gives
    // it what it has not seen.
    assert!(journals(&rb).is_empty());
    let _b = member(&d, "b", &rb, &dynlog(&log), "pair");
    let run = until("the run of b", || journals(&rb).first().cloned());
    let st = until("b done", || {
        let st = leash::status(&s(&run)).ok()?;
        (st["state"] == "done").then_some(st)
    });
    assert_eq!(st["origin"]["member"], "a");
}

#[test]
fn an_early_arrival_is_kept_for_the_wait_that_comes_later() {
    let d = pair("early", B_WAITS);
    let (ra, rb) = (dir("early-a"), dir("early-b"));
    let log = MemoryTransport::new();
    let (a, b) = (
        member(&d, "a", &ra, &dynlog(&log), "pair"),
        member(&d, "b", &rb, &dynlog(&log), "pair"),
    );
    let (code, started) = call(
        "POST",
        &format!("{b}/runs"),
        Some(json!({"workflow": "waiter", "inputs": {}, "as": "owner"})),
    );
    assert_eq!(code, 201, "{started}");
    let id = started["id"].as_str().unwrap().to_string();
    until("it waits for go", || {
        let (_, st) = call("GET", &format!("{b}/runs/{id}"), None);
        (st["state"] == "waiting" && st["waits_for"][0]["signal"] == "go").then_some(())
    });
    // `said` comes while the run still waits for `go`.
    ping(&a, "early", "hook-4");
    until("b has it", || {
        std::fs::read_dir(rb.join("signals"))
            .ok()
            .map(|d| d.count() >= 1)
            .and_then(|b| b.then_some(()))
    });
    std::thread::sleep(Duration::from_millis(300));
    let (_, st) = call("GET", &format!("{b}/runs/{id}"), None);
    assert_eq!(st["state"], "waiting", "{st}");
    // Now `go`: the second wait finds `said` in the inbox.
    let (code, body) = call(
        "POST",
        &format!("{b}/signals"),
        Some(json!({"signal": "go", "value": {"text": "now"}, "as": "owner"})),
    );
    assert_eq!(code, 201, "{body}");
    let done = until("the run ends", || {
        let (_, st) = call("GET", &format!("{b}/runs/{id}"), None);
        (st["state"] == "done").then_some(st)
    });
    assert_eq!(done["output"], "got early", "{done}");
}

#[test]
fn a_run_parked_in_one_member_is_woken_by_a_signal_said_in_another() {
    let d = pair(
        "wake",
        r#"
use roles { owner }
use a { said }

workflow waiter() -> Text {
  wait for signal said timeout 1h -> n
  return "got {n?.text ?? "nothing"}"
}
"#,
    );
    let (ra, rb) = (dir("wake-a"), dir("wake-b"));
    let log = MemoryTransport::new();
    let (a, b) = (
        member(&d, "a", &ra, &dynlog(&log), "pair"),
        member(&d, "b", &rb, &dynlog(&log), "pair"),
    );
    let (_, started) = call(
        "POST",
        &format!("{b}/runs"),
        Some(json!({"workflow": "waiter", "inputs": {}, "as": "owner"})),
    );
    let id = started["id"].as_str().unwrap().to_string();
    until("it waits", || {
        let (_, st) = call("GET", &format!("{b}/runs/{id}"), None);
        (st["state"] == "waiting").then_some(())
    });
    ping(&a, "wake up", "hook-5");
    let done = until("the run ends", || {
        let (_, st) = call("GET", &format!("{b}/runs/{id}"), None);
        (st["state"] == "done").then_some(st)
    });
    assert_eq!(done["output"], "got wake up", "{done}");
}

#[test]
fn a_payload_that_is_not_the_declared_type_is_dead_lettered_and_not_taken() {
    let d = pair("dead", B);
    let (ra, rb) = (dir("dead-a"), dir("dead-b"));
    let log = MemoryTransport::new();
    let _a = member(&d, "a", &ra, &dynlog(&log), "pair");
    let _b = member(&d, "b", &rb, &dynlog(&log), "pair");
    // Somebody not bound by the compiler says `said` with a number for the text.
    let bad = transport::Envelope {
        about: Default::default(),
        id: "x:r1-1".into(),
        signal: "said".into(),
        value: json!({"text": 5}),
        at: leash::inbox::now_ms(),
        member: "x".into(),
        run: "r1".into(),
        step: "1".into(),
    };
    log.publish("leash.pair.signal.said", &bad.id, &bad.to_bytes())
        .unwrap();
    // And something that is not a message at all.
    log.publish("leash.pair.signal.said", "junk-1", b"{not json")
        .unwrap();
    until("both refused", || {
        (dead_letters(&rb).len() == 2).then_some(())
    });
    let dead = dead_letters(&rb);
    assert!(
        dead.iter().any(|d| d["id"] == "x:r1-1"
            && d["signal"] == "said"
            && d["reason"].as_str().unwrap().contains("signal `said`")),
        "{dead:?}"
    );
    assert!(
        dead.iter()
            .any(|d| d["reason"].as_str().unwrap().contains("unreadable")),
        "{dead:?}"
    );
    // Acknowledged, so not offered again; nothing begun; nothing in the inbox.
    until("settled", || (log.unfinished("b-said") == 0).then_some(()));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(dead_letters(&rb).len(), 2);
    assert!(journals(&rb).is_empty());
    assert!(
        !rb.join("signals").exists() || std::fs::read_dir(rb.join("signals")).unwrap().count() == 0
    );
    // Told to whoever watches the dead letters.
    assert_eq!(log.messages("leash.pair.dead.>").len(), 2);
}

#[test]
fn who_is_up_is_said_with_the_version_and_forgotten_when_it_stops() {
    let d = pair("presence", B);
    let (ra, rb) = (dir("presence-a"), dir("presence-b"));
    let log = MemoryTransport::new();
    let _a = member(&d, "a", &ra, &dynlog(&log), "pair");
    let names = vec!["a".to_string(), "b".to_string()];
    until("a is up", || {
        let up = log.presence("pair", &names).unwrap();
        (up.len() == 1).then_some(up)
    });
    let _b = member(&d, "b", &rb, &dynlog(&log), "pair");
    let up = until("both are up", || {
        let up = log.presence("pair", &names).unwrap();
        (up.len() == 2).then_some(up)
    });
    assert_eq!(up[0].info["version"], transport::VERSION);
    assert_eq!(up[0].info["member"], "a");
    assert_eq!(up[1].info["plan"].as_str().unwrap().len(), 64);
}

#[test]
fn a_ring_of_signals_across_members_is_still_refused_before_anything_is_served() {
    let d = tree(
        "ring",
        &[
            ("workspace.leash", "workspace ring {\n  members: [\"a\", \"b\"]\n  outside: [ping]\n}\n"),
            (
                "a/main.leash",
                "use roles { owner }\nuse b { back }\npublic type N { t: Text }\npublic signal fwd: N\nsignal ping: N\nworkflow w1(n: N) -> Text {\n  on signal back as owner\n  emit fwd(n)\n  return n.t\n}\nworkflow w0(n: N) -> Text {\n  on signal ping as owner\n  emit fwd(n)\n  return n.t\n}\n",
            ),
            (
                "b/main.leash",
                "use roles { owner }\nuse a { fwd }\npublic signal back: N\nworkflow w2(n: N) -> Text {\n  on signal fwd as owner\n  emit back(n)\n  return n.t\n}\n",
            ),
        ],
    );
    let err = leash::workspace::load(&s(&d))
        .err()
        .expect("a ring is refused")
        .join("\n");
    assert!(
        err.contains("ring") || err.contains("loop") || err.contains("cycle"),
        "{err}"
    );
}

#[test]
fn a_member_knows_its_workspace_from_the_folder_it_is_in() {
    let d = pair("membership", B);
    assert_eq!(
        leash::workspace::membership(&s(&d.join("b"))).unwrap(),
        Some(("pair".to_string(), "b".to_string()))
    );
    assert_eq!(leash::workspace::membership(&s(&d)).unwrap(), None);
    assert!(leash::transport::open("http://x").is_err());
    assert!(leash::transport::open("nats://127.0.0.1:1").is_ok());
}

fn dynlog(log: &Arc<MemoryTransport>) -> Arc<dyn Transport> {
    log.clone()
}
