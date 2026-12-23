# Calling Leash from a Rust server

A backend written in Rust (an `axum` service on `tokio`, say) keeps its own
code and hands its critical workflows to Leash: the ones that call models,
wait for people, and must leave a record. Leash does not run inside the
backend's process. It runs beside it, as its own process or container,
behind `leash serve` ([Serving](ch15-02-serving.md)); the backend talks to it
over HTTP with the `leash-client` crate, in the repository's `clients/rust/`
folder.

## The shape of a deployment

```text
            browser / app
                  |
     +------------v-------------+   LEASH_TOKEN    +-------------------------+
     |  your Rust backend       | ---------------> |  leash serve            |
     |  (axum + leash-client)   |   runs, events,  |  the program, its runs  |
     |                          |   answers,       |  (journals in --runs)   |
     |  /mcp  <-----------------| <--------------- |  tools backend { url }  |
     +--------------------------+   MCP over HTTP  +-------------------------+
                                    (key: a token)
```

- **Leash runs on its own.** `leash serve my-program/ --host 0.0.0.0 --port
  7700 --runs /data/runs` in a container of its own (`leash docker` writes
  its `Dockerfile` and `compose.yaml`), or several programs as one workspace
  with `leash deploy` ([Containers and `deploy.toml`](ch16-01-deploy.md)).
  Its runs are the journals in its `--runs` folder, on a volume: when it
  restarts, every run in progress is picked up where it was.
- **The backend drives it** with `leash-client`: it starts runs when a user
  asks, relays the live feed to its own pages, passes on what people decide,
  says when something happens (signals), and stops runs.
- **Leash calls the backend back** for what only the backend can do (read a
  customer, open a ticket): the backend serves those as tools of an MCP
  server over HTTP, and the program imports them as a set of tools
  ([Declaring tools](ch08-01-declaring.md)).
- **A token each way.** Beyond its own machine, `leash serve` does not start
  without `LEASH_TOKEN`, and every call of the backend carries it as a bearer
  token. The MCP server checks the token Leash presents, read from the
  variable the tools' `key:` names.

## Driving runs from Rust

Add the crate by path or from the repository:

```toml
[dependencies]
leash-client = { git = "https://github.com/nooticr/leash", package = "leash-client" }
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
futures-util = "0.3"
serde_json = "1"
```

A client is made once and cloned freely; each copy shares one connection
pool. `with_token` gives the server's `LEASH_TOKEN`, and `as_role` the role
of the program the backend acts as (`as` in the routes): the backend knows
its users, Leash knows what each role may do.

```rust,ignore
use futures_util::StreamExt;
use leash_client::{Client, Event};
use serde_json::json;

let leash = Client::new("http://leash:7700")?
    .with_token(std::env::var("LEASH_TOKEN")?)
    .as_role("owner");

// Begins a run; an unknown workflow or a wrong input is a 400 at once.
let id = leash.start_run("handle", json!({"ticket": "My order is late"})).await?;

// The live feed: every line of the run's journal, as it is written.
let mut feed = leash.events(&id);
while let Some(event) = feed.next().await {
    if let Event::Journal(e) = event? {
        if let Some(q) = e.question() {
            // The run waits on a person: show q.message and q.choices to
            // them, and pass on what they decide.
            leash.answer(&id, &q.id, "approve", None).await?;
        }
        if let Some(reply) = e.output() {
            println!("done: {reply}");
        }
    }
}
```

What the client offers, route by route:

| Method | Route | What it does |
|---|---|---|
| `workflows()` | `GET /workflows` | the workflows, their inputs and output types, who may run them |
| `start_run(workflow, inputs)`, `start(StartRun)` | `POST /runs` | begins a run; `StartRun` adds context, tenant, the person who started it |
| `run(id)` | `GET /runs/{id}` | where it stands: steps, open questions (`pending`), cost, output |
| `runs(RunsFilter)` | `GET /runs` | the runs the role may watch, by state |
| `events(id)` | `GET /runs/{id}/events` | the live feed, a `Stream` of events, ending with the run |
| `wait_until_done_or_waiting(id, timeout)` | `GET /runs/{id}` | polls until the run ends or waits on something from outside |
| `answer(run, ask, answer, value)` | `POST /runs/{id}/answers` | answers a question; the run goes on |
| `signal(name, value)`, `signal_with(Signal)` | `POST /signals` | says something happened: runs begin, waiting runs go on |
| `cancel(run, reason)` | `POST /runs/{id}/cancel` | stops a run |
| `pause(run, reason)`, `resume(run)` | `POST /runs/{id}/pause`, `/resume` | holds a run, and lets it go on |
| `tell(run, text, step)` | `POST /runs/{id}/tell` | says something to the agents at work in a run |
| `pause_all(workflow, reason)`, `resume_all(workflow)` | `POST /pause`, `/resume` | the same for every run of a workflow, or of the program (`None`) |
| `tenants()`, `for_tenant(id)` | `GET /tenants`, `X-Leash-Tenant` | the tenants; a client for one of them |
| `rules()`, `set_rule(...)` | `GET /rules`, `POST /rules/{name}` | the rules the owner can adjust |
| `health()`, `ready()` | `GET /health`, `GET /ready` | the probes, which need no token |

Every failure is a `leash_client::Error`. When the server refused, it
carries the status and the server's own words: `e.status()`,
`e.server_message()`, and `is_unauthorized()`, `is_forbidden()`,
`is_not_found()`, `is_conflict()` for the usual ones. A refused input stays a
400 the backend can show as it is.

Calls that only read are tried again, with a growing wait, when the server
cannot be reached or answers 503 (it is starting); a call that begins or
changes something is never sent twice. A signal sent with its own id
(`Signal::new("paid", v).id(webhook_id)`) is the exception: the server
recognises it, so it is retried too, and a webhook delivered twice begins
nothing twice.

The feed is taken up again when the connection is lost before the run ends.
The server sends a run's feed from its first event on every connection, each
event with its place in the run as its `id`; the client skips what it has
already given, so an event comes once and in order.

## Relaying a run to the backend's own pages

`clients/rust/examples/axum_backend.rs` is a whole service in a hundred
lines: `POST /replies` begins a run, `GET /replies/{run}/events` relays the
run's events as its own server-sent events, and `POST
/replies/{run}/decision` passes on a person's answer. Its core:

```rust,ignore
async fn events(State(app): State<App>, Path(run): Path<String>)
    -> Sse<impl Stream<Item = Result<SseEvent, Infallible>>>
{
    let feed = app.leash.events(&run).map(|ev| Ok(match ev {
        Ok(Event::Journal(e)) => SseEvent::default()
            .id(e.id.to_string())
            .event(e.kind.clone())
            .json_data(json!({"step": e.path, "data": e.data}))
            .unwrap_or_default(),
        Ok(Event::Token(t)) => SseEvent::default().event("token").data(t.text),
        Ok(_) => SseEvent::default().comment("unknown event"),
        Err(e) => SseEvent::default().event("error").data(e.to_string()),
    }));
    Sse::new(feed).keep_alive(KeepAlive::default())
}
```

The backend decides what of a run its users see: the journal holds every
step, every prompt and what each tool answered, which is the owner's, not a
customer's.

## Giving Leash the backend's tools

The backend serves the tools Leash may use (read a customer, open a ticket)
as an MCP server over HTTP, at a path of its own such as `/mcp`. The program
names it as a set of tools, with the variables that hold its address and its
token, and lets in the tools it uses:

*Listing 15-10: a program that uses the backend's tools (main.leash)*

```leash
use roles { owner, support }

tools backend {
  url: BACKEND_MCP_URL
  key: BACKEND_MCP_TOKEN
  use: [find_customer, create_ticket]
}

agent helper { provider: http  url: "http://127.0.0.1:9000/turn" }

workflow handle(ticket: Text) -> Text {
  access { run: [owner]  watch: [owner, support]  decide: [support] }
  agent: helper
  task answer -> reply: Text {
    goal: "Answer this ticket: {ticket}"
    tools: [find_customer]
    ensure reply.len > 0
  }
  ask support -> ok: Approval { label: "Send this reply?"  show: reply }
  ensure ok.exists
  return reply
}
```

`leash tools lock` reads what the backend's server says of each tool and
writes `tools.lock`; from then on a run does not begin if a tool has changed
on the backend since, until a person has read the change and locked again
([Declaring tools](ch08-01-declaring.md)). Commit `tools.lock` with the
program, and lock again when the backend's tools change.

The token Leash presents is read from `BACKEND_MCP_TOKEN` in its
environment. The simplest setup holds one shared secret in both services'
environments, as `LEASH_TOKEN` and as the variable the tools' `key:` names;
two secrets, one each way, can be rotated apart. A key is never sent over
plain `http` to another machine: between containers, give the backend's MCP
server an `https://` address, or, on a private network with no
certificates, say it is meant with `LEASH_PLAIN_HTTP=allow`.

## In a compose file

Beside the `compose.yaml` that `leash docker` writes for the program, the
backend is one more service, and the two reach each other by name:

```yaml
services:
  backend:
    build: .
    environment:
      LEASH_URL: http://leash:7700
      LEASH_TOKEN: ${LEASH_TOKEN}
      MCP_TOKEN: ${BACKEND_MCP_TOKEN}
    ports: ["8080:8080"]
  leash:
    build: ./leash            # the program, with the Dockerfile `leash docker` wrote
    init: true
    hostname: leash           # a fixed name: a new container takes over the runs at once
    environment:
      LEASH_TOKEN: ${LEASH_TOKEN}
      BACKEND_MCP_URL: http://backend:8080/mcp
      BACKEND_MCP_TOKEN: ${BACKEND_MCP_TOKEN}
      LEASH_PLAIN_HTTP: allow # a private network with no certificates
    volumes: ["leash-runs:/runs"]
volumes:
  leash-runs:
```

Only the backend is published; Leash is reached on the services' own
network. The backend can wait for it with `leash.ready().await`, which
answers `ready: false`, and what the server still waits for, while it
starts, and use it in its own readiness probe. Several programs, on several
machines, are deployed with `leash deploy` ([Containers and
`deploy.toml`](ch16-01-deploy.md)); the backend then has one client for
each member, at the address of its service.
