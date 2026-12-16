//! A Rust backend that hands its approval workflow to a Leash server running
//! beside it (`leash serve`, its own process or container).
//!
//!   POST /replies                       {"name": "Ann"}  -> {"run": "..."}
//!   GET  /replies/{run}                 where the run stands
//!   GET  /replies/{run}/events          the run's events, relayed as SSE
//!   POST /replies/{run}/decision        {"ask": "1.2", "answer": "approve"}
//!   GET  /healthz                       this service, and whether Leash is ready
//!
//! Run it next to `leash serve`:
//!
//!   LEASH_TOKEN=dev leash serve my-program/ --port 7700
//!   LEASH_URL=http://127.0.0.1:7700 LEASH_TOKEN=dev cargo run --example axum_backend

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::{Stream, StreamExt};
use leash_client::{Answer, Client, Event, StartRun};
use serde::Deserialize;
use serde_json::{json, Value};
use std::convert::Infallible;

#[derive(Clone)]
struct App {
    leash: Client,
}

/// A failure of Leash, as this service answers it: the status Leash gave
/// (a refused input stays a 400), or 502 when Leash could not be reached.
struct ApiError(leash_client::Error);

impl From<leash_client::Error> for ApiError {
    fn from(e: leash_client::Error) -> Self {
        ApiError(e)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = self
            .0
            .status()
            .and_then(|s| StatusCode::from_u16(s).ok())
            .unwrap_or(StatusCode::BAD_GATEWAY);
        let message = self
            .0
            .server_message()
            .map(String::from)
            .unwrap_or_else(|| self.0.to_string());
        (status, Json(json!({"error": message}))).into_response()
    }
}

#[derive(Deserialize)]
struct NewReply {
    name: String,
    /// The signed-in user, put on the run's first line.
    #[serde(default)]
    user: Option<String>,
}

async fn start(
    State(app): State<App>,
    Json(req): Json<NewReply>,
) -> Result<impl IntoResponse, ApiError> {
    let mut run = StartRun::new("reply").inputs(json!({"name": req.name}));
    if let Some(u) = req.user {
        run = run.who(u);
    }
    let started = app.leash.start(run).await?;
    Ok((StatusCode::CREATED, Json(json!({"run": started.id}))))
}

async fn status(State(app): State<App>, Path(run): Path<String>) -> Result<Json<Value>, ApiError> {
    let s = app.leash.run(&run).await?;
    Ok(Json(json!({
        "state": s.state,
        "questions": s.pending,
        "output": s.output,
        "reason": s.reason,
    })))
}

/// The run's events, relayed: each journal line under its own kind, with its
/// id, and the model's words as they come under `token`.
async fn events(
    State(app): State<App>,
    Path(run): Path<String>,
) -> Sse<impl Stream<Item = Result<SseEvent, Infallible>>> {
    let feed = app.leash.events(&run).map(|ev| {
        Ok(match ev {
            Ok(Event::Journal(e)) => SseEvent::default()
                .id(e.id.to_string())
                .event(e.kind.clone())
                .json_data(json!({"step": e.path, "data": e.data}))
                .unwrap_or_default(),
            Ok(Event::Token(t)) => SseEvent::default().event("token").data(t.text),
            Ok(_) => SseEvent::default().comment("unknown event"),
            Err(e) => SseEvent::default().event("error").data(e.to_string()),
        })
    });
    Sse::new(feed).keep_alive(KeepAlive::default())
}

#[derive(Deserialize)]
struct Decision {
    ask: String,
    answer: String,
    #[serde(default)]
    value: Option<Value>,
    #[serde(default)]
    user: Option<String>,
}

async fn decide(
    State(app): State<App>,
    Path(run): Path<String>,
    Json(d): Json<Decision>,
) -> Result<StatusCode, ApiError> {
    let mut a = Answer::new(d.ask, d.answer);
    a.value = d.value;
    a.who = d.user;
    app.leash.answer_with(&run, a).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn healthz(State(app): State<App>) -> impl IntoResponse {
    match app.leash.ready().await {
        Ok(r) if r.ready => (StatusCode::OK, Json(json!({"leash": "ready"}))),
        Ok(r) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"leash": r.status, "waiting_for": r.waiting_for})),
        ),
        Err(e) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"leash": e.to_string()})),
        ),
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let url = std::env::var("LEASH_URL").unwrap_or_else(|_| "http://127.0.0.1:7700".into());
    let leash = Client::new(url)?
        .with_token(std::env::var("LEASH_TOKEN").unwrap_or_default())
        .as_role(std::env::var("LEASH_ROLE").unwrap_or_else(|_| "owner".into()));
    let app = Router::new()
        .route("/replies", post(start))
        .route("/replies/{run}", get(status))
        .route("/replies/{run}/events", get(events))
        .route("/replies/{run}/decision", post(decide))
        .route("/healthz", get(healthz))
        .with_state(App { leash });
    let addr = std::env::var("ADDR").unwrap_or_else(|_| "127.0.0.1:8080".into());
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    println!("listening on http://{addr}");
    axum::serve(listener, app).await?;
    Ok(())
}
