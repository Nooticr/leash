//! The feed taken up again after a lost connection, against a stand-in
//! server that drops the first one: no event is given twice, none is lost.

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use futures_util::StreamExt;
use leash_client::{Client, Event, EventsOptions, RetryPolicy};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Default)]
struct Seen {
    /// The `Last-Event-ID` of each connection.
    last_ids: Arc<Mutex<Vec<Option<String>>>>,
}

fn line(id: u64, kind: &str) -> String {
    format!("id: {id}\ndata: {{\"kind\":\"{kind}\",\"addr\":\"1\",\"path\":\"main\",\"data\":{{\"output\":\"ok\"}}}}\n\n")
}

fn token(text: &str) -> String {
    format!("event: token\ndata: {{\"path\":\"main/t\",\"kind\":\"text\",\"text\":\"{text}\"}}\n\n")
}

async fn events(State(seen): State<Seen>, Path(id): Path<String>, headers: HeaderMap) -> Response {
    if id != "r1" {
        return (StatusCode::NOT_FOUND, "{\"error\":\"no such run\"}").into_response();
    }
    let last = headers
        .get("last-event-id")
        .map(|v| v.to_str().unwrap_or("").to_string());
    let n = {
        let mut l = seen.last_ids.lock().unwrap();
        l.push(last);
        l.len()
    };
    // As `leash serve` does: every connection gets the run from its start.
    let mut parts = vec![
        line(1, "run.started"),
        token("Hel"),
        line(2, "task.started"),
    ];
    if n > 1 {
        parts.extend([
            token("lo"),
            ": waiting\n\n".to_string(),
            line(3, "run.done"),
        ]);
    }
    let body = futures_util::stream::iter(
        parts
            .into_iter()
            .map(|p| Ok::<_, std::convert::Infallible>(bytes::Bytes::from(p))),
    );
    Response::builder()
        .header("content-type", "text/event-stream")
        .body(Body::from_stream(body))
        .unwrap()
}

async fn serve() -> (String, Seen) {
    let seen = Seen::default();
    let app = Router::new()
        .route("/runs/{id}/events", get(events))
        .with_state(seen.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}"), seen)
}

fn client(base: &str) -> Client {
    Client::builder(base)
        .no_proxy()
        .retry(RetryPolicy {
            max_retries: 3,
            initial_backoff: Duration::from_millis(5),
            max_backoff: Duration::from_millis(20),
        })
        .build()
        .unwrap()
}

#[tokio::test]
async fn a_lost_feed_is_taken_up_without_giving_an_event_twice() {
    let (base, seen) = serve().await;
    let got: Vec<Event> = client(&base)
        .events("r1")
        .map(|e| e.unwrap())
        .collect()
        .await;
    let said: Vec<String> = got
        .iter()
        .map(|e| match e {
            Event::Journal(j) => format!("{}:{}", j.id, j.kind),
            Event::Token(t) => format!("token:{}", t.text),
            _ => unreachable!(),
        })
        .collect();
    assert_eq!(
        said,
        [
            "1:run.started",
            "token:Hel",
            "2:task.started",
            "token:lo",
            "3:run.done"
        ]
    );
    // The second connection said where the reader was.
    assert_eq!(
        *seen.last_ids.lock().unwrap(),
        [None, Some("2".to_string())]
    );
}

#[tokio::test]
async fn a_feed_not_taken_up_says_it_was_lost() {
    let (base, _) = serve().await;
    let opts = EventsOptions {
        reconnect: false,
        ..Default::default()
    };
    let got: Vec<_> = client(&base).events_with("r1", opts).collect().await;
    assert_eq!(got.len(), 4);
    assert!(matches!(
        got.last(),
        Some(Err(leash_client::Error::Stream(_)))
    ));
}

#[tokio::test]
async fn a_feed_resumed_after_an_id_skips_what_came_before() {
    let (base, _) = serve().await;
    let opts = EventsOptions {
        after: 2,
        ..Default::default()
    };
    let ids: Vec<u64> = client(&base)
        .events_with("r1", opts)
        .filter_map(|e| async move { e.unwrap().as_journal().map(|j| j.id) })
        .collect()
        .await;
    assert_eq!(ids, [3]);
}

#[tokio::test]
async fn a_run_that_is_not_there_is_not_asked_again() {
    let (base, seen) = serve().await;
    let got: Vec<_> = client(&base).events("nope").collect().await;
    assert_eq!(got.len(), 1);
    assert!(got[0].as_ref().unwrap_err().is_not_found());
    assert!(seen.last_ids.lock().unwrap().is_empty());
}
