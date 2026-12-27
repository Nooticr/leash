//! The transport against a real NATS server with JetStream.
//!
//!   nats-server -js &
//!   LEASH_NATS_URL=nats://127.0.0.1:4222 cargo test --release --test nats -- --ignored
//!
//! The scenarios are those of `tests/transport.rs`, which runs them against
//! the in-memory log with no server. Each test names a workspace of its own,
//! so that they do not meet in the stream.

use leash::nats::Nats;
use leash::transport::{self, Transport};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

#[path = "support_transport/mod.rs"]
mod support;
use support::*;

fn url() -> String {
    std::env::var("LEASH_NATS_URL").expect("LEASH_NATS_URL names the server: nats://127.0.0.1:4222")
}

fn fresh(tag: &str) -> String {
    format!(
        "t{tag}{}x{}",
        std::process::id(),
        leash::inbox::now_ms() % 1_000_000
    )
}

fn nats(ack_wait_ms: u64) -> Arc<dyn Transport> {
    Arc::new(
        Nats::new(&url())
            .unwrap()
            .with_ack_wait(Duration::from_millis(ack_wait_ms)),
    )
}

fn take(c: &mut dyn transport::Consumer) -> Option<transport::Message> {
    c.next(Duration::from_secs(3)).unwrap()
}

#[test]
#[ignore = "needs a NATS server: LEASH_NATS_URL"]
fn the_log_deduplicates_by_id_and_offers_what_is_not_acknowledged_again() {
    let ws = fresh("log");
    let t = nats(1000);
    t.prepare(&ws).unwrap();
    // The same call from every member, any number of times.
    t.prepare(&ws).unwrap();
    let subject = transport::subject_of(&ws, "said");
    let mut c = t.consumer(&ws, "b-said", &subject).unwrap();
    t.publish(&subject, "a:r1-1", b"one").unwrap();
    // The publisher crashed and published it again: the log has it once.
    t.publish(&subject, "a:r1-1", b"one").unwrap();
    t.publish(&subject, "a:r1-2", b"two").unwrap();

    let m = take(c.as_mut()).expect("the first");
    assert_eq!(
        (m.id.as_str(), m.payload.as_slice(), m.attempt),
        ("a:r1-1", &b"one"[..], 1)
    );
    c.ack(&m).unwrap();
    // Not acknowledged: offered again, as the second delivery.
    let m = take(c.as_mut()).expect("the second");
    assert_eq!(m.id, "a:r1-2");
    let again = take(c.as_mut()).expect("offered again after the wait");
    assert_eq!((again.id.as_str(), again.attempt), ("a:r1-2", 2));
    // Told to try later.
    c.nak(&again, Duration::from_millis(100)).unwrap();
    let third = take(c.as_mut()).expect("after a nak");
    assert_eq!(third.attempt, 3);
    c.ack(&third).unwrap();
    assert!(
        c.next(Duration::from_millis(1500)).unwrap().is_none(),
        "nothing is left, and the duplicate never came"
    );

    // The durable consumer keeps its place: one that is taken up again is not
    // offered what it acknowledged.
    drop(c);
    let mut c2 = t.consumer(&ws, "b-said", &subject).unwrap();
    assert!(c2.next(Duration::from_millis(1500)).unwrap().is_none());
    // A consumer made later is given what the log holds.
    let mut late = t.consumer(&ws, "c-said", &subject).unwrap();
    let ids: Vec<String> = (0..2)
        .filter_map(|_| take(late.as_mut()))
        .map(|m| m.id)
        .collect();
    assert_eq!(ids, ["a:r1-1", "a:r1-2"]);
}

#[test]
#[ignore = "needs a NATS server: LEASH_NATS_URL"]
fn who_is_up_is_kept_in_the_bucket_and_goes_when_the_beat_stops() {
    let ws = fresh("up");
    let t = nats(30_000);
    t.prepare(&ws).unwrap();
    t.beat(&ws, "a", &transport::presence_info("a", &"0".repeat(64), 1))
        .unwrap();
    let names = vec!["a".to_string(), "b".to_string()];
    let up = t.presence(&ws, &names).unwrap();
    assert_eq!(up.len(), 1);
    assert_eq!(up[0].info["member"], "a");
    assert_eq!(up[0].info["version"], transport::VERSION);
    std::thread::sleep(transport::PRESENCE_TTL + Duration::from_secs(3));
    assert!(t.presence(&ws, &names).unwrap().is_empty());
}

#[test]
#[ignore = "needs a NATS server: LEASH_NATS_URL"]
fn two_members_exchange_a_signal_over_the_server_and_refuse_what_is_not_its_type() {
    let ws = fresh("two");
    let d = tree(
        &ws,
        &[
            ("workspace.leash", WS),
            ("a/main.leash", A),
            ("b/main.leash", B),
        ],
    );
    let (ra, rb) = (dir(&format!("{ws}-a")), dir(&format!("{ws}-b")));
    let t = nats(30_000);
    let (a, b) = (
        member(&d, "a", &ra, &t, &ws),
        member(&d, "b", &rb, &nats(30_000), &ws),
    );
    ping(&a, "over the wire", "hook-n1");
    ping(&a, "over the wire", "hook-n1");
    let run = until("a run of b", || journals(&rb).first().cloned());
    let st = until("b done", || {
        let st = leash::status(&s(&run)).ok()?;
        (st["state"] == "done").then_some(st)
    });
    assert_eq!(st["origin"]["member"], "a");
    std::thread::sleep(Duration::from_millis(800));
    assert_eq!(journals(&rb).len(), 1);
    assert_eq!(std::fs::read_dir(rb.join("signals")).unwrap().count(), 1);

    // A message that is not a `Note` is dead-lettered by the receiver.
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
    t.publish(
        &transport::subject_of(&ws, "said"),
        &bad.id,
        &bad.to_bytes(),
    )
    .unwrap();
    until("refused", || (dead_letters(&rb).len() == 1).then_some(()));
    assert_eq!(journals(&rb).len(), 1);

    // Both are up, with the version.
    let names = vec!["a".to_string(), "b".to_string()];
    let up = until("both up", || {
        let up = t.presence(&ws, &names).unwrap();
        (up.len() == 2).then_some(up)
    });
    assert_eq!(up[1].info["version"], transport::VERSION);
    let (_, tb): (u16, Value) = call("GET", &format!("{b}/transport"), None);
    assert_eq!(tb["dead_letters"], 1);
}

/// A document of a bucket, changed by several connections at once: each
/// change is made on what the last one left, and one that fails leaves it.
#[test]
#[ignore = "needs a NATS server: LEASH_NATS_URL"]
fn a_document_is_changed_by_one_at_a_time() {
    let ws = fresh("doc");
    std::thread::scope(|sc| {
        for _ in 0..6 {
            // Nothing is made before: the first to come makes the bucket.
            let (t, ws) = (nats(1000), ws.clone());
            sc.spawn(move || {
                for _ in 0..40 {
                    t.change(&ws, "n", &mut |v| {
                        *v = json!(v.as_i64().unwrap_or(0) + 1);
                        Ok(v.clone())
                    })
                    .unwrap();
                }
            });
        }
    });
    let t = nats(1000);
    let read = |doc: &str| t.change(&ws, doc, &mut |v| Ok(v.clone())).unwrap();
    assert_eq!(read("n"), json!(240));
    // Another document is another, and nobody has written it.
    assert_eq!(read("other"), Value::Null);
    let failed = t.change(&ws, "n", &mut |v| {
        *v = json!(0);
        Err("no".into())
    });
    assert_eq!(failed, Err("no".to_string()));
    let large = t.change(&ws, "n", &mut |v| {
        *v = json!("x".repeat(2_000_000));
        Ok(Value::Null)
    });
    assert!(large.unwrap_err().contains("more than one message holds"));
    assert_eq!(read("n"), json!(240));
}

/// Two members on two connections hold one lock, one run at a time.
#[test]
#[ignore = "needs a NATS server: LEASH_NATS_URL"]
fn a_lock_of_the_workspace_is_held_by_one_run_of_any_member() {
    use leash::lock::{Lop, Want};
    use std::sync::atomic::{AtomicUsize, Ordering};
    let ws = fresh("lock");
    let (inside, most) = (AtomicUsize::new(0), AtomicUsize::new(0));
    std::thread::scope(|sc| {
        for me in ["a", "b", "c"] {
            let (ws, inside, most) = (&ws, &inside, &most);
            sc.spawn(move || {
                let meet = leash::meet::Meet::over(nats(1000), ws, "", me);
                for n in 0..15 {
                    let run = meet.run(&format!("r{n}"));
                    let take = Lop::Take {
                        id: format!("{run}:1"),
                        run: run.clone(),
                        by: "w".into(),
                        on: vec![Want {
                            among: vec![],
                            slot: "a::x".into(),
                            shared: false,
                            most: None,
                            workspace: true,
                        }],
                        next: Some(leash::inbox::now_ms() + 10_000),
                        fresh: true,
                    };
                    while meet.op(&take, leash::inbox::now_ms()).unwrap()["held"] != true {
                        std::thread::sleep(Duration::from_millis(3));
                    }
                    most.fetch_max(inside.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                    std::thread::sleep(Duration::from_millis(1));
                    inside.fetch_sub(1, Ordering::SeqCst);
                    meet.let_go(&format!("{run}:1"), leash::inbox::now_ms)
                        .unwrap();
                }
            });
        }
    });
    assert_eq!(most.load(Ordering::SeqCst), 1);
}
