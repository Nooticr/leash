//! The client against a real `leash serve`: a run begun, followed live,
//! waiting on a person, answered, finished; signals; stopping; the token.

mod common;

use common::Served;
use futures_util::StreamExt;
use leash_client::{Answer, Client, Event, RetryPolicy, RunState, RunsFilter, Signal, StartRun};
use serde_json::json;
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(20);

#[tokio::test(flavor = "multi_thread")]
async fn a_run_waits_on_its_approval_in_the_feed_is_answered_and_finishes() {
    let s = Served::start(None);
    let leash = s.client().as_role("owner");

    let id = leash
        .start_run("reply", json!({"name": "Ann"}))
        .await
        .unwrap();
    let mut feed = leash.events(&id);
    let mut kinds = vec![];
    let mut asked = None;
    let mut output = None;
    let mut last = 0;
    let reading = async {
        while let Some(ev) = feed.next().await {
            let Event::Journal(e) = ev.unwrap() else {
                continue;
            };
            assert!(
                e.id > last,
                "ids in order, once each: {} after {last}",
                e.id
            );
            last = e.id;
            kinds.push(e.kind.clone());
            if let Some(q) = e.question() {
                assert_eq!(q.message, "Send it?");
                assert_eq!(q.choices, ["approve", "reject"]);
                assert_eq!(q.roles, ["owner"]);
                // While it waits, the run says so and holds the question.
                let st = leash.wait_until_done_or_waiting(&id, WAIT).await.unwrap();
                assert_eq!(st.state, RunState::Waiting);
                assert_eq!(st.pending.len(), 1);
                assert_eq!(st.pending[0].id, q.id);
                assert_eq!(st.questions_for("owner").count(), 1);
                leash.answer(&id, &q.id, "approve", None).await.unwrap();
                asked = Some(q);
            }
            if let Some(out) = e.output() {
                output = Some(out.clone());
            }
        }
    };
    tokio::time::timeout(WAIT, reading)
        .await
        .expect("the feed ended");
    assert!(asked.is_some(), "{kinds:?}");
    assert_eq!(output, Some(json!("Hello Ann")), "{kinds:?}");
    assert_eq!(kinds.first().map(String::as_str), Some("run.started"));
    assert_eq!(kinds.last().map(String::as_str), Some("run.done"));
    for k in ["task.done", "ask.waiting", "ask.answered", "said"] {
        assert!(kinds.iter().any(|x| x == k), "no {k} in {kinds:?}");
    }

    let st = leash.run(&id).await.unwrap();
    assert_eq!(st.state, RunState::Done);
    assert_eq!(st.output_as::<String>().as_deref(), Some("Hello Ann"));
    assert_eq!(st.workflow.as_deref(), Some("reply"));
    assert!(st.newest);
    assert_eq!(st.cost.model_turns, 1);
    assert!(st
        .steps
        .iter()
        .any(|x| x.path == "reply/write" && x.state == "done"));

    // Listed among the runs the role may watch, by state too.
    let runs = leash.runs(RunsFilter::all()).await.unwrap();
    assert!(runs.iter().any(|r| r.id == id && r.state == RunState::Done));
    let waiting = leash
        .runs(RunsFilter::all().state(RunState::Waiting))
        .await
        .unwrap();
    assert!(waiting.iter().all(|r| r.id != id));

    // A feed opened after the end gives the whole run, then ends.
    let all: Vec<_> = leash.events(&id).collect().await;
    assert_eq!(all.len(), kinds.len());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rejected_approval_fails_the_run_with_its_reason() {
    let s = Served::start(None);
    let leash = s.client().as_role("owner");
    let started = leash
        .start(
            StartRun::new("reply")
                .inputs(json!({"name": "Bo"}))
                .who("Ann Smith"),
        )
        .await
        .unwrap();
    assert_eq!(started.workflow, "reply");
    assert!(!started.plan.is_empty());
    let st = leash
        .wait_until_done_or_waiting(&started.id, WAIT)
        .await
        .unwrap();
    let q = &st.pending[0];
    leash
        .answer_with(&started.id, Answer::reject(&q.id).who("Ann Smith"))
        .await
        .unwrap();
    let st = leash.wait_until_ended(&started.id, WAIT).await.unwrap();
    assert_eq!(st.state, RunState::Failed, "{st:?}");
    assert!(st.reason_text().is_some());
    // Answering again differently is a conflict, with the server's words.
    let e = leash
        .answer(&started.id, &q.id, "approve", None)
        .await
        .unwrap_err();
    assert_eq!(e.status(), Some(409), "{e}");
    assert!(e.is_conflict());
    assert!(!e.server_message().unwrap_or("").is_empty());
    // The same answer again, from the same person (a retry), is taken as
    // already said; from somebody who gives no name it is another's.
    leash
        .answer_with(&started.id, Answer::reject(&q.id).who("Ann Smith"))
        .await
        .unwrap();
    let e = leash
        .answer(&started.id, &q.id, "reject", None)
        .await
        .unwrap_err();
    assert_eq!(e.status(), Some(409), "{e}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_signal_begins_runs_and_wakes_those_that_wait_for_it() {
    let s = Served::start(None);
    let leash = s.client().as_role("owner");

    let got = leash.signal("ping", "hi").await.unwrap();
    assert_eq!(got.signal, "ping");
    assert!(!got.duplicate);
    assert_eq!(got.begun.len(), 1);
    assert_eq!(got.begun[0].workflow, "heard");
    let st = leash
        .wait_until_ended(&got.begun[0].id, WAIT)
        .await
        .unwrap();
    assert_eq!(st.output, json!("heard hi"));

    // Said again under its id: recognised, no second run.
    let once = leash
        .signal_with(Signal::new("ping", "x").id("hook-1"))
        .await
        .unwrap();
    assert_eq!(once.begun.len(), 1);
    let again = leash
        .signal_with(Signal::new("ping", "x").id("hook-1"))
        .await
        .unwrap();
    assert!(again.duplicate);
    // The run it began is named again, the same one.
    assert!(
        again.begun.iter().all(|b| b.id == once.begun[0].id),
        "{again:?}"
    );

    // A run that waits for the signal goes on when it comes. (One said in the
    // very millisecond in which the run begins is its own too.)
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    let id = leash.start_run("waits", json!({})).await.unwrap();
    let st = leash.wait_until_done_or_waiting(&id, WAIT).await.unwrap();
    assert_eq!(st.state, RunState::Waiting, "{st:?}");
    let got = leash.signal("ping", "here").await.unwrap();
    assert!(got.woke.contains(&id.0), "{got:?}");
    let st = leash.wait_until_ended(&id, WAIT).await.unwrap();
    assert_eq!(st.output, json!("here"));

    // A role the program does not have may not say it.
    let e = s
        .client()
        .as_role("stranger")
        .signal("ping", "x")
        .await
        .unwrap_err();
    assert!(e.is_forbidden(), "{e}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_run_is_stopped_and_its_feed_ends_with_it() {
    let s = Served::start(None);
    let leash = s.client().as_role("owner");
    let id = leash.start_run("waits", json!({})).await.unwrap();
    leash.wait_until_done_or_waiting(&id, WAIT).await.unwrap();
    let mut feed = leash.events(&id);
    let st = leash.cancel(&id, "no longer needed").await.unwrap();
    assert!(st.state == RunState::Cancelled || st.cancelling, "{st:?}");
    let st = leash.wait_until_ended(&id, WAIT).await.unwrap();
    assert_eq!(st.state, RunState::Cancelled);
    let c = st.cancelled.unwrap();
    assert_eq!(c.by, json!("owner"));
    assert_eq!(c.reason, json!("no longer needed"));
    let mut last = None;
    while let Some(ev) = tokio::time::timeout(WAIT, feed.next()).await.unwrap() {
        if let Event::Journal(e) = ev.unwrap() {
            last = Some(e);
        }
    }
    let last = last.unwrap();
    assert_eq!(last.kind, "run.cancelled");
    assert_eq!(last.reason(), Some(&json!("no longer needed")));

    // A run that has ended is not stopped: 409.
    let done = leash.signal("ping", "x").await.unwrap().begun.remove(0).id;
    leash.wait_until_ended(&done, WAIT).await.unwrap();
    let e = leash.cancel(&done, "too late").await.unwrap_err();
    assert!(e.is_conflict(), "{e}");
}

/// Paused, a run keeps what it hears and does nothing with it; resumed, it
/// goes on. The same for all of them at once.
#[tokio::test(flavor = "multi_thread")]
async fn a_run_and_a_program_are_paused_and_go_on() {
    let s = Served::start(None);
    let leash = s.client().as_role("owner");
    let id = leash.start_run("waits", json!({})).await.unwrap();
    leash.wait_until_done_or_waiting(&id, WAIT).await.unwrap();
    let st = leash.pause(&id, "look first").await.unwrap();
    let held = st.paused.unwrap();
    assert_eq!((held.of.as_str(), &held.by), ("run", &json!("owner")));
    assert_eq!(held.reason, json!("look first"));
    leash.signal("ping", "here").await.unwrap();
    let st = leash
        .wait_until(&id, WAIT, |s| s.state == RunState::Paused)
        .await
        .unwrap();
    assert!(st.state.is_settled() && !st.state.is_ended());
    // Nobody is at work in it who could be told something.
    assert!(st.at_work.is_empty() && st.told.is_empty());
    let no = leash.tell(&id, "hello", None).await.unwrap_err();
    assert!(no.is_conflict(), "{no}");
    let st = leash.resume(&id).await.unwrap();
    assert!(st.paused.is_none(), "{st:?}");
    let st = leash.wait_until_ended(&id, WAIT).await.unwrap();
    assert_eq!(st.output, json!("here"));

    let on = leash.pause_all(Some("waits"), "all of them").await.unwrap();
    assert_eq!(on.len(), 1);
    assert_eq!(on[0].name.as_deref(), Some("waits"));
    let id = leash.start_run("waits", json!({})).await.unwrap();
    leash
        .wait_until(&id, WAIT, |s| s.state == RunState::Paused)
        .await
        .unwrap();
    assert!(leash.resume_all(Some("waits")).await.unwrap().is_empty());
    leash
        .wait_until(&id, WAIT, |s| s.state == RunState::Waiting)
        .await
        .unwrap();
}

/// A queued call is approved with an input changed: the call is made with it,
/// once. Edits the tool does not take are refused in the server's words, and
/// other edits to a question already answered are a conflict.
#[tokio::test(flavor = "multi_thread")]
async fn a_queued_call_is_approved_with_edits() {
    let s = Served::start(None);
    let leash = s.client().as_role("owner");
    let to = "ann@edits.example";
    let id = leash.start_run("mails", json!({"to": to})).await.unwrap();
    let st = leash.wait_until_ended(&id, WAIT).await.unwrap();
    assert_eq!(st.state, RunState::Done, "{st:?}\n{}", s.log());
    let whole = leash
        .get_json(&format!("/runs/{id}?as=owner"))
        .await
        .unwrap();
    let child = whole["queued"][0]["child"].as_str().unwrap().to_string();
    let st = leash
        .wait_until_done_or_waiting(&child, WAIT)
        .await
        .unwrap();
    let q = &st.pending[0];
    assert_eq!(q.context["edits"], json!(true));
    let yes = |edits| Answer::approve(&q.id).who("ana").edits(edits);
    let e = leash
        .answer_with(&child, yes(json!({"cc": "x"})))
        .await
        .unwrap_err();
    assert_eq!(e.status(), Some(400), "{e}");
    assert!(e.server_message().unwrap().contains("takes no `cc`"), "{e}");
    for _ in 0..2 {
        // Sent again, as after a lost response: the same answer.
        leash
            .answer_with(&child, yes(json!({"body": "Tomorrow"})))
            .await
            .unwrap();
    }
    let st = leash.wait_until_ended(&child, WAIT).await.unwrap();
    assert_eq!(st.state, RunState::Done, "{st:?}");
    let e = leash
        .answer_with(&child, yes(json!({"body": "Never"})))
        .await
        .unwrap_err();
    assert!(e.is_conflict(), "{e}");
    let sent: Vec<_> = common::MAILED
        .lock()
        .unwrap()
        .iter()
        .filter(|m| m["to"] == to)
        .cloned()
        .collect();
    assert_eq!(sent, [json!({"to": to, "body": "Tomorrow"})]);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_server_says_what_it_refuses_and_why() {
    let s = Served::start(None);
    let leash = s.client().as_role("owner");
    let e = leash.start_run("nope", json!({})).await.unwrap_err();
    assert_eq!(e.status(), Some(400));
    assert!(
        e.server_message().unwrap().contains("no workflow `nope`"),
        "{e}"
    );
    let e = leash.start_run("reply", json!({})).await.unwrap_err();
    assert!(
        e.server_message()
            .unwrap()
            .contains("input `name` is missing"),
        "{e}"
    );
    let e = s
        .client()
        .as_role("viewer")
        .start_run("reply", json!({"name": "x"}))
        .await
        .unwrap_err();
    assert!(e.is_forbidden(), "{e}");
    let e = leash.run("r0000").await.unwrap_err();
    assert!(e.is_not_found(), "{e}");
    // A run its role may not watch.
    let id = leash
        .start_run("reply", json!({"name": "x"}))
        .await
        .unwrap();
    let e = s.client().as_role("viewer").run(&id).await.unwrap_err();
    assert!(e.is_forbidden(), "{e}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_program_its_tenants_and_rules_are_read() {
    let s = Served::start(None);
    let leash = s.client().as_role("owner");
    let w = leash.workflows().await.unwrap();
    assert_eq!(w.plan.len(), 64);
    let reply = w.workflows.iter().find(|w| w.name == "reply").unwrap();
    assert_eq!(reply.output, "Text");
    assert_eq!(reply.inputs[0].name, "name");
    assert_eq!(reply.inputs[0].ty, "Text");
    assert!(reply.inputs[0].required);
    assert_eq!(reply.access.as_ref().unwrap().decide, ["owner"]);
    assert!(w
        .workflows
        .iter()
        .any(|w| w.name == "heard" && w.access.is_none()));

    assert!(leash.rules().await.unwrap().is_empty());
    let schedules = leash.get_json("/schedules").await.unwrap();
    assert_eq!(schedules["schedules"], json!([]));

    // A run of a tenant is the tenant's: not seen from the default one.
    let acme = leash.for_tenant("acme");
    let id = acme
        .start_run("reply", json!({"name": "Acme"}))
        .await
        .unwrap();
    assert_eq!(
        acme.wait_until_done_or_waiting(&id, WAIT)
            .await
            .unwrap()
            .state,
        RunState::Waiting
    );
    assert!(leash.run(&id).await.unwrap_err().is_not_found());
    let id2 = leash
        .start(
            StartRun::new("reply")
                .inputs(json!({"name": "B"}))
                .tenant("bolt"),
        )
        .await
        .unwrap()
        .id;
    assert!(leash.for_tenant("bolt").run(&id2).await.is_ok());
    let tenants = leash.tenants().await.unwrap();
    let names: Vec<_> = tenants.iter().map(|t| t.id.as_str()).collect();
    assert!(
        names.contains(&"acme") && names.contains(&"bolt"),
        "{names:?}"
    );
    let t = leash.tenant("acme").await.unwrap();
    assert_eq!(t.runs.get("total"), Some(&1));
    assert!(leash.tenant("nobody").await.unwrap_err().is_not_found());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_token_is_required_and_the_probes_need_none() {
    let s = Served::start(Some("s3cret-token"));
    let none = s.client().as_role("owner");
    let e = none.workflows().await.unwrap_err();
    assert!(e.is_unauthorized(), "{e}");
    assert_eq!(e.server_message(), Some("missing or wrong bearer token"));
    let wrong = none.with_token("nope");
    assert!(wrong
        .start_run("reply", json!({"name": "x"}))
        .await
        .unwrap_err()
        .is_unauthorized());
    assert!(wrong
        .signal("ping", "x")
        .await
        .unwrap_err()
        .is_unauthorized());

    let leash = none.with_token("s3cret-token");
    assert!(!leash.workflows().await.unwrap().workflows.is_empty());
    let id = leash
        .start_run("reply", json!({"name": "T"}))
        .await
        .unwrap();
    let st = leash.wait_until_done_or_waiting(&id, WAIT).await.unwrap();
    leash
        .answer(&id, &st.pending[0].id, "approve", None)
        .await
        .unwrap();
    // The feed is the owner's route too.
    let mut feed = none.events(&id);
    assert!(feed.next().await.unwrap().unwrap_err().is_unauthorized());
    let n = leash.events(&id).count().await;
    assert!(n > 5);

    // The probes answer an orchestrator that holds no token.
    assert_eq!(none.health().await.unwrap().status, "ok");
    let r = none.ready().await.unwrap();
    assert!(r.ready, "{r:?}");
    assert_eq!(r.status, "ready");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_is_not_there_is_said_so_after_the_retries() {
    let port = common::free_port();
    let leash = Client::builder(format!("http://127.0.0.1:{port}"))
        .no_proxy()
        .retry(RetryPolicy {
            max_retries: 2,
            initial_backoff: Duration::from_millis(10),
            max_backoff: Duration::from_millis(50),
        })
        .build()
        .unwrap();
    let began = std::time::Instant::now();
    let e = leash.health().await.unwrap_err();
    assert!(e.is_transient(), "{e}");
    assert!(began.elapsed() >= Duration::from_millis(30));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_start_with_a_key_sent_twice_begins_one_run() {
    let s = Served::start(None);
    let leash = s.client().as_role("owner");
    let start = || StartRun::new("waits").key("order-1234");
    let first = leash.start(start()).await.unwrap();
    assert!(first.new);
    let again = leash.start(start()).await.unwrap();
    assert_eq!(again.id, first.id);
    assert!(!again.new);
    let other = leash
        .start(StartRun::new("waits").key("order-5678"))
        .await
        .unwrap();
    assert_ne!(other.id, first.id);
}
