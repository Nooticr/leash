# leash-client

An async Rust client for a Leash server (`leash serve`). A backend (an
`axum` service on `tokio`, say) runs Leash beside it, as its own process or
container, and drives it with this crate: start runs, follow them live,
answer what they ask of people, send signals, stop runs, list them, and
probe the server.

```toml
[dependencies]
leash-client = { git = "https://github.com/nooticr/leash", package = "leash-client" }
```

It uses `reqwest` with rustls (no OpenSSL), `tokio` and `serde`.

## Use

```rust
use futures_util::StreamExt;
use leash_client::{Client, Event, RunState};
use serde_json::json;
use std::time::Duration;

let leash = Client::new("http://leash:7700")?
    .with_token(std::env::var("LEASH_TOKEN")?)   // the server's LEASH_TOKEN
    .as_role("owner");                            // the role the backend acts as

// Begin a run. A wrong input or a role that may not run it is refused at once.
let id = leash.start_run("reply", json!({"name": "Ann"})).await?;

// Either follow it live...
let mut feed = leash.events(&id);
while let Some(event) = feed.next().await {
    if let Event::Journal(e) = event? {
        if let Some(q) = e.question() {
            leash.answer(&id, &q.id, "approve", None).await?;
        }
    }
}

// ...or poll until it ends or waits on someone.
let status = leash.wait_until_done_or_waiting(&id, Duration::from_secs(60)).await?;
match status.state {
    RunState::Waiting => { /* status.pending: the questions open */ }
    RunState::Done => println!("{}", status.output),
    _ => println!("{:?}", status.reason_text()),
}
```

| Method | Route |
|---|---|
| `health()`, `ready()` | `GET /health`, `GET /ready` (no token needed; `ready()` gives `ready: false` on a 503) |
| `workflows()` | `GET /workflows` |
| `start_run(workflow, inputs)`, `start(StartRun)` | `POST /runs` (`StartRun`: context, tenant, `who`, role) |
| `run(id)` | `GET /runs/{id}?as=role` |
| `runs(RunsFilter)` | `GET /runs?as=role&state=&called=` |
| `events(id)`, `events_with(id, EventsOptions)` | `GET /runs/{id}/events` as a `Stream<Item = Result<Event>>` |
| `wait_until_done_or_waiting(id, timeout)`, `wait_until_ended`, `wait_until` | polls `GET /runs/{id}` |
| `answer(run, ask, answer, value)`, `answer_with(run, Answer)` | `POST /runs/{id}/answers` |
| `signal(name, value)`, `signal_with(Signal)` | `POST /signals` (`Signal::id`: idempotent) |
| `cancel(run, reason)`, `cancel_with(run, reason, spawned)` | `POST /runs/{id}/cancel` |
| `pause(run, reason)`, `resume(run)` | `POST /runs/{id}/pause`, `POST /runs/{id}/resume` |
| `tell(run, text, step)` | `POST /runs/{id}/tell` |
| `pause_all(workflow, reason)`, `resume_all(workflow)` | `POST /pause`, `POST /resume` |
| `tenants()`, `tenant(id)`, `for_tenant(id)` | `GET /tenants`, `GET /tenants/{id}`, `X-Leash-Tenant` |
| `rules()`, `set_rule(...)`, `reset_rule(...)` | `GET /rules`, `POST /rules/{name}` |
| `get_json(path)` | any other `GET` route (`/schedules`, `/team`, `/versions`) |

`Client::builder(url)` sets the timeout of a call (30s), the connect timeout
(5s), the retry policy, a user agent, `no_proxy()`, or a `reqwest::Client`
of your own. Clones share one connection pool; `with_token`, `as_role` and
`for_tenant` give a copy that acts otherwise.

**Errors.** `leash_client::Error::Api { status, message, body }` carries what
the server said (`{"error": "..."}`), with `is_unauthorized()`,
`is_forbidden()`, `is_not_found()`, `is_conflict()`, `is_rate_limited()` and
`is_transient()`. `Transport` is a connection that failed; `Timeout` a run
that did not get where it was waited for.

**Retries.** `GET`s are tried again, with a growing wait, when the server
cannot be reached or answers 503. A `POST` is never sent twice, but for a
signal sent with its own id, which the server recognises.

**The feed.** Each line of the run's journal is an `Event::Journal`, with its
place in the run as `id`; with `leash serve --stream yes`, the pieces of the
models' answers come as `Event::Token`. The stream ends when the run does. A
connection lost before then is opened again (`EventsOptions`): the client
sends `Last-Event-ID`, the server goes on from there, and the client still
skips anything it has already given. A feed that says nothing for 45 seconds
is taken to be lost (the server sends a keep-alive every five).

**Starting twice.** `StartRun::new("w").key("order-1234")` sends an
`Idempotency-Key`: sent again, the server gives back the run it began the
first time (`Started::new` is `false`), so such a start is retried when the
server cannot be reached; one without a key never is.

The types follow what `src/serve.rs` writes; each keeps the fields it does
not name in `extra`, and an unknown state is `RunState::Other`.

## Example

`examples/axum_backend.rs` is a small `axum` service that begins a run on
`POST /replies`, relays its events as its own server-sent events, and passes
on a person's decision:

```bash
LEASH_TOKEN=dev leash serve my-program/ --port 7700
LEASH_URL=http://127.0.0.1:7700 LEASH_TOKEN=dev cargo run --example axum_backend
```

## Tests

```bash
cargo test
```

The integration tests start `leash serve` on a free port with a small
program, and a stand-in model on another: nothing leaves the machine. They
use `LEASH_BIN` if set, else the repository's `target/release/leash`, built
with `cargo build --release` if it is not there.

The deployment around it (Leash beside the backend, the backend's own tools
given to Leash over MCP, a token each way) is in the book:
[Calling Leash from a Rust server](../../docs/src/ch15-05-rust-client.md).
