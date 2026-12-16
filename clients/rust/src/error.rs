//! What can go wrong when talking to a Leash server.

use serde_json::Value;
use std::time::Duration;

/// The result of every call of this crate.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// What went wrong.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The server answered, with a status that is not a success. `message` is
    /// what it said in `{"error": "..."}`, or the body as text when it said
    /// something else.
    #[error("leash server answered {status}: {message}")]
    Api {
        /// The HTTP status.
        status: u16,
        /// The server's own words.
        message: String,
        /// The whole body, as JSON (`Value::Null` when it was not JSON).
        body: Value,
    },
    /// The server could not be reached, or the connection was lost.
    #[error("cannot reach the leash server: {0}")]
    Transport(#[from] reqwest::Error),
    /// The server answered something this client cannot read.
    #[error("unexpected answer from the leash server: {message}")]
    Decode {
        /// What could not be read, and why.
        message: String,
        /// The body as it came.
        body: String,
    },
    /// The base URL (or a path made from it) is not a URL.
    #[error("invalid URL: {0}")]
    InvalidUrl(String),
    /// A run did not get where it was waited for in time.
    #[error("run {run} is still {state} after {waited:?}")]
    Timeout {
        /// The run waited for.
        run: String,
        /// Its state at the last look.
        state: String,
        /// How long it was waited for.
        waited: Duration,
    },
    /// The event stream of a run broke and could not be taken up again.
    #[error("event stream: {0}")]
    Stream(String),
}

impl Error {
    /// The HTTP status, when the server answered.
    pub fn status(&self) -> Option<u16> {
        match self {
            Error::Api { status, .. } => Some(*status),
            Error::Transport(e) => e.status().map(|s| s.as_u16()),
            _ => None,
        }
    }

    /// The server's message, when it answered with one.
    pub fn server_message(&self) -> Option<&str> {
        match self {
            Error::Api { message, .. } => Some(message),
            _ => None,
        }
    }

    /// 401: no bearer token, or the wrong one (`LEASH_TOKEN`).
    pub fn is_unauthorized(&self) -> bool {
        self.status() == Some(401)
    }

    /// 403: the role (`as`) may not do this.
    pub fn is_forbidden(&self) -> bool {
        self.status() == Some(403)
    }

    /// 404: no such run, tenant, rule or route.
    pub fn is_not_found(&self) -> bool {
        self.status() == Some(404)
    }

    /// 409: too late (the run has ended) or busy (it is being played).
    pub fn is_conflict(&self) -> bool {
        self.status() == Some(409)
    }

    /// 429: a tenant over its quota.
    pub fn is_rate_limited(&self) -> bool {
        self.status() == Some(429)
    }

    /// Whether trying again later may succeed: the server could not be
    /// reached, timed out, is starting (503) or is over a quota (429).
    pub fn is_transient(&self) -> bool {
        match self {
            Error::Transport(e) => e.is_connect() || e.is_timeout(),
            Error::Api { status, .. } => matches!(status, 429 | 502 | 503 | 504),
            Error::Stream(_) => true,
            _ => false,
        }
    }
}
