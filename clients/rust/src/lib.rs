//! # leash-client
//!
//! An async client for a Leash server (`leash serve`), for a Rust backend
//! that runs Leash workflows beside it: start runs, follow them live, answer
//! what they ask of people, send signals, stop runs, list them, probe the
//! server.
//!
//! Leash runs in its own process or container; the application talks to it
//! over HTTP with this crate. Every call carries the server's `LEASH_TOKEN`
//! as a bearer token ([`Client::with_token`]) and acts as a role of the
//! program ([`Client::as_role`]).
//!
//! ```no_run
//! use futures_util::StreamExt;
//! use leash_client::{Client, Event};
//! use serde_json::json;
//!
//! # async fn demo() -> leash_client::Result<()> {
//! let leash = Client::new("http://127.0.0.1:7700")?
//!     .with_token(std::env::var("LEASH_TOKEN").unwrap_or_default())
//!     .as_role("owner");
//!
//! let id = leash.start_run("reply", json!({"name": "Ann"})).await?;
//! let mut feed = leash.events(&id);
//! while let Some(event) = feed.next().await {
//!     if let Event::Journal(e) = event? {
//!         if let Some(q) = e.question() {
//!             // A person decides; here, the application approves.
//!             leash.answer(&id, &q.id, "approve", None).await?;
//!         }
//!         if let Some(out) = e.output() {
//!             println!("done: {out}");
//!         }
//!     }
//! }
//! # Ok(()) }
//! ```
//!
//! The types follow what the server writes (`src/serve.rs` of the Leash
//! repository); each keeps the fields it does not name in `extra`, so a
//! newer server is still read.

#![forbid(unsafe_code)]
#![warn(missing_debug_implementations)]

mod client;
mod error;
mod events;
mod models;

pub use client::{Client, ClientBuilder, EventStream, EventsOptions, RetryPolicy};
pub use error::{Error, Result};
pub use events::{Event, RunEvent, Token};
pub use models::*;
