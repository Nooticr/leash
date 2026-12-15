# Serving

The command line plays one run at a time, and someone has to be there to
type `leash answer`. An application wants more: to start runs when a
customer clicks, to show the owner what waits for them, to answer from a web
page, to tell the program that something happened outside. `leash serve`
plays a program's runs in one long-lived process and offers all of that over
HTTP. It also fires the program's schedules, resumes the runs that were in
progress when it stopped, and moves parked runs to a new version when the
policy says so.

This section serves the refund program of [Runs and
journals](ch15-01-runs.md), with one addition: a signal that the shop's
system sends when it wants a refund.

## The program, and the server

*Listing 15-3: the refund, and a workflow begun by a signal (serve/main.leash)*

```leash
use roles { owner, support, shop }

type Asked { order: Text, cents: Int }
signal refund_asked: Asked

workflow main(order: Text, cents: Int) -> Text {
  access { run: [support, owner]  decide: [owner] }
  on cancel { notify owner "The refund of {order} was stopped" }

  say "{cents} cents asked back for {order}"
  ask owner -> ok: Approval { label: "Refund this order?"  show: order }
  say "approved: the refund of {order} goes out"
  return "refunded {cents} cents on {order}"
}

workflow from_shop(a: Asked) -> Text {
  on signal refund_asked as shop
  access { run: [shop, owner]  decide: [owner] }
  ask owner -> ok: Approval { label: "The shop asks for a refund. Agree?"  show: a.order }
  return "refund of {a.order} agreed"
}
```

`signal refund_asked: Asked` declares a signal and the type of what it
carries; `on signal refund_asked as shop` begins a `from_shop` run each time
it is said, as the role `shop` ([Signals](ch11-01-signals.md)).

Serve it:

```bash
LEASH_TOKEN=s3cret leash serve . --port 7700 --runs runs
```

```text
leash: serving 2 workflow(s) on http://127.0.0.1:7700  plan 96105fc3e128  runs in runs
```

- **`--port`** is the port (7700 by default); **`--host`** the address it
  listens on, `127.0.0.1` by default, so only programs of this machine reach
  it.
- **`--runs runs`** is the folder of runs: every journal the server plays
  is there, with `.versions/` for the versions the runs are on and
  `signals/` for the signals it took. The folder is the server's whole
  state. Stop the server, start it again on the same folder, and it resumes
  every run that was in progress, each on the version of the program it
  began on.
- **`LEASH_TOKEN`** is a secret every call must carry, as `Authorization:
  Bearer s3cret`. Without one, the server is open to the programs of this
  machine and says so when it starts (`no LEASH_TOKEN: open to anyone who
  can reach it`).
- **`--max-runs N`** plays at most N runs at once, the others waiting in a
  fair queue ([Tenants](ch15-04-tenants.md)); **`--stream yes`** sends the
  models' words on the live feed as they are written; **`--transport`**
  connects a member of a workspace to the others
  ([NATS and several machines](ch16-02-nats.md)).

## Starting a run

Every call below carries the token; leave it out and the answer is a 401:

```bash
curl -i localhost:7700/workflows
```

```text
HTTP/1.1 401 Unauthorized
{"error":"missing or wrong bearer token"}
```

(Here and below, `curl -i` output is shown with its status line and body,
the other headers left out.)

`GET /workflows` says what the program can start, with each workflow's
inputs and access:

```bash
curl -H "Authorization: Bearer s3cret" localhost:7700/workflows
```

```text
{"plan":"96105fc3e128472561368cd581e6516e5e881427cc0e08c4fe5e74383838288d","workflows":[{"name":"main","label":null,"inputs":[{"name":"order","type":"Text","required":true},{"name":"cents","type":"Int","required":true}],"output":"Text","access":{"run":["support","owner"],"watch":[],"decide":["owner"]}},{"name":"from_shop","label":null,"inputs":[{"name":"a","type":"Asked","required":true}],"output":"Text","access":{"run":["shop","owner"],"watch":[],"decide":["owner"]}}]}
```

`POST /runs` begins one. The body says the workflow, its inputs, its
context if the program uses one, and the role:

```bash
curl -H "Authorization: Bearer s3cret" -X POST localhost:7700/runs \
  -d '{"workflow": "main", "inputs": {"order": "A-17", "cents": 4500}, "as": "support"}'
```

```text
{"id":"r1a2761af59c000","workflow":"main","plan":"96105fc3e128472561368cd581e6516e5e881427cc0e08c4fe5e74383838288d"}
```

The answer is the run's id. A launch that is wrong is refused at once,
before a run exists:

```text
{"error":"input `cents` is missing"}
{"error":"input `cents`: expected Int, got a lot"}
{"error":"role `shop` may not run `main`"}
```

The role (`as`) is the one the calling application announces. The server
does not know your users; the application does, and says which role each
acts as. Whoever holds the token can claim any role, which is why these
routes are for the application that owns the program, not for strangers
([A door for others](#a-door-for-others-expose) is).

## Following a run

`GET /runs/{id}?as=role` gives the run as `leash status` reads it. Here is
a second run, begun the same way for order C-3, while it waits for the
owner (printed through `python3 -m json.tool`):

```bash
curl -H "Authorization: Bearer s3cret" "localhost:7700/runs/r1a2761c550e000?as=owner"
```

```json
{
    "plan": "96105fc3e128472561368cd581e6516e5e881427cc0e08c4fe5e74383838288d",
    "kept": true,
    "state": "waiting",
    "events": 4,
    "cost": {
        "money": {},
        "model_turns": 0,
        "input_tokens": 0,
        "output_tokens": 0,
        "cache_read": 0,
        "cache_write": 0,
        "tool_calls": 0,
        "attempts_refused": 0,
        "failures": {},
        "tools_broken": [],
        "busy_ms": 0,
        "model_ms": 0
    },
    "workflow": "main",
    "steps": [
        {
            "addr": "1",
            "path": "main",
            "state": "running"
        },
        {
            "addr": "1.2",
            "path": "main/ok",
            "state": "waiting"
        }
    ],
    "origin": null,
    "unread_lines": 0,
    "pending": [
        {
            "id": "1.2",
            "n": 0,
            "roles": [
                "owner"
            ],
            "message": "Refund this order?",
            "choices": [
                "approve",
                "reject"
            ],
            "context": {
                "show": "C-3"
            },
            "at": 1797277898001
        }
    ],
    "wakes_at": null,
    "waits_for": [],
    "follows": [],
    "output": null,
    "reason": null,
    "cancelled": null,
    "cancelling": false,
    "unchecked": null,
    "id": "r1a2761c550e000",
    "newest": true,
    "newest_plan": "96105fc3e128472561368cd581e6516e5e881427cc0e08c4fe5e74383838288d"
}
```

`pending` lists the questions open, with their ids, the roles asked, the
choices and what they show. `cost` is what the run spent (turns, tokens,
money); `output` is its result once done, `reason` why it failed, and
`cancelled` who stopped it. `wakes_at` and `waits_for` say when a `wait`
ends and which signals the run waits for; `origin` says what began it (a
signal, a schedule, a `spawn`). `newest`
says whether the run is on the program the server now holds
([Versions and migration](ch15-03-versions.md)). `GET /runs?as=owner&state=waiting`
lists the runs a role may watch, with the same summary for each.

`GET /runs/{id}/events?as=role` is the live feed, as server-sent events:
each line of the journal as it is written, with its number as the event's
`id`:

```text
id: 1
data: {"ts":1797277808031,"plan":"96105fc3e128472561368cd581e6516e5e881427cc0e08c4fe5e74383838288d","addr":"1","path":"main","kind":"run.started", ...}

id: 2
data: {"ts":1797277808031,"plan":"96105fc3e128472561368cd581e6516e5e881427cc0e08c4fe5e74383838288d","addr":"1","path":"main","kind":"workflow.started", ...}
```

(Each `data:` line is a whole journal line; they are cut short here.) A
reader that lost the connection sends `Last-Event-ID` and the feed takes up
from there. The feed ends when the run does. With `--stream yes`, the
models' words are also sent as they come, as `event: token`.

## Answering

`POST /runs/{id}/answers` is `leash answer` over HTTP:

```bash
curl -H "Authorization: Bearer s3cret" -X POST localhost:7700/runs/r1a2761af59c000/answers \
  -d '{"ask": "1.2", "answer": "approve", "as": "support"}'
```

```text
{"error":"role `support` may not decide this: it is for owner"}
```

```bash
curl -H "Authorization: Bearer s3cret" -X POST localhost:7700/runs/r1a2761af59c000/answers \
  -d '{"ask": "1.2", "answer": "approve", "as": "owner"}'
```

```text
{"recorded":true}
```

Unlike the command line, the server goes on with the run by itself: the
feed sent five more events (`ask.answered`, `ask.done`, `said`,
`workflow.done`, `run.done`) and the run is `done` with its result,
`"refunded 4500 cents on A-17"`. The body also takes `value` for a
`provide`, and `always` and `when` for an approval that should stand for
calls like it ([Autonomy rules](ch09-03-autonomy.md)).

## Signals

`POST /signals` says that something happened. Every workflow that listens
begins, and every run that waits for the signal wakes:

```bash
curl -H "Authorization: Bearer s3cret" -X POST localhost:7700/signals \
  -d '{"signal": "refund_asked", "value": {"order": "B-2", "cents": 1200}, "as": "shop"}'
```

```text
{"signal":"refund_asked","id":"refund_asked-1a2761b3366-p7f21n0","duplicate":false,"begun":[{"workflow":"from_shop","id":"sig-refund_asked-7772fca8e3b4da37-from_shop"}],"woke":[],"skipped":[],"gathered":[],"urgent":[]}
```

The value is held to the signal's type first. The answer says which runs it
began (`begun`), which it woke (`woke`), and those it did not because of the
listener's own conditions (`skipped`, `gathered`). A signal is taken once:
sent again under the same id, it is a `duplicate` and begins nothing. `leash
emit . refund_asked --as shop --value '{...}'` does the same from the command
line.

## Stopping

`POST /runs/{id}/cancel` with `{as, reason, spawned}`, or `DELETE
/runs/{id}?as=role&reason=...`, is `leash cancel`:

```bash
curl -i -H "Authorization: Bearer s3cret" -X POST \
  localhost:7700/runs/sig-refund_asked-7772fca8e3b4da37-from_shop/cancel \
  -d '{"as": "shop", "reason": "sent by mistake"}'
```

```text
HTTP/1.1 200 OK
```

The answer is the run, now `cancelled`, with `"cancelled": {"by": "shop",
"reason": "sent by mistake"}`. It is `200` when the run is stopped, `202`
with `"cancelling": true` when another process plays it and has yet to get
there, and `409` with the run as it ended when it had already ended.

## Health and readiness

Two routes need no token, for a load balancer or an orchestrator:

```bash
curl localhost:7700/health
curl localhost:7700/ready
```

```text
{"status":"ok"}
{"status":"ready"}
```

- **`/health`** answers 200 as long as the process answers: a liveness
  probe.
- **`/ready`** answers 200 once the program is loaded, the transport (if
  any) is connected, and the start-up migration of waiting runs is done;
  until then, 503 and what it waits for. A member whose NATS server cannot
  be reached answers:

  ```text
  HTTP/1.1 503 Error
  {"status":"starting","waiting_for":["care: transport"]}
  ```

`leash deploy` wires these as the probes of each container
([Containers and `deploy.toml`](ch16-01-deploy.md)).

## Every route

| Route | What it does |
|---|---|
| `GET /workflows` | what the program can start |
| `GET /schedules` | the scheduled workflows and when each begins next |
| `GET /team` | the team's goal, figures, targets, spending and runs |
| `POST /signals` | `{signal, value, as}`: begins what listens, wakes what waits |
| `GET /runs?as=role&state=` | the runs this role may watch |
| `POST /runs` | `{workflow, inputs, context, as}`: begins a run, answers its id |
| `GET /runs/{id}?as=role` | the state, every step, the open questions, the cost |
| `GET /runs/{id}/events?as=role` | the live feed (server-sent events) |
| `POST /runs/{id}/answers` | `{ask, answer, value, as, always, when}` |
| `POST /runs/{id}/cancel` | `{as, reason, spawned}`; `DELETE /runs/{id}` does the same |
| `POST /runs/{id}/migrate` | `{as, dry_run}`: carries a parked run to the newest version |
| `GET /versions` | the versions kept, the runs on each, which can be pruned |
| `GET /rules`, `POST /rules/{name}` | the rules the owner can adjust |
| `GET /tenants`, `GET /tenants/{id}` | the tenants, their runs and quotas |
| `/tenants/{id}/...` | any route above, for that tenant |
| `GET /transport` | for a member on NATS: what it publishes, hears, took and refused |
| `GET /health`, `GET /ready` | the probes, without a token |

## Tokens, and who can reach the server

The server keeps three doors shut by default:

- **Beyond this machine, a token is required.** `--host 0.0.0.0` with no
  `LEASH_TOKEN` does not start:

  ```text
  0.0.0.0:7743 is beyond this machine, and the server has no `LEASH_TOKEN`: anyone who can reach it could start runs and answer what they ask of people. Set `LEASH_TOKEN` (callers present it as a bearer token), or say it is meant with `--open yes`
  ```

  `--open yes` (or `LEASH_OPEN=yes`) says that is meant, on a network that
  is itself closed.
- **No page in a browser.** Without a token, a call that says it comes from
  a web page (an `Origin`, or a `Sec-Fetch-Site` of another site) is
  refused, as is one that reaches the server under a name that is not this
  machine's. A browser reaches `127.0.0.1` as easily as its owner does, so
  this is what keeps a web page from driving your runs.
- **Plain HTTP.** The server speaks HTTP, not HTTPS. On the internet it
  stands behind a proxy or an ingress that holds the certificate, and the
  token travels only inside.

The token is compared in constant time. A body over 1 MiB is refused, and a
caller that stops sending is dropped after thirty seconds.

## A door for others: `expose`

The routes above let the caller choose its role and see every step: they
are for the application that owns the program. A door for strangers (a
customer's browser, another company's system) is written in the program, on
the workflow it opens:

*Listing 15-4: a workflow exposed to customers (exp/main.leash)*

```leash
use roles { owner, customer }

workflow refund_request(order: Text, cents: Int) -> Text {
  expose "/refunds" as customer {
    describe: "Asks for a refund of an order; the owner decides"
    key:      REFUNDS_KEY
    limit:    10 per hour
    wait:     20s
  }
  access { run: [customer, owner]  decide: [owner] }

  say "Your request for {order} is with the owner"
  ask owner -> ok: Approval { label: "Refund this order?"  show: order }
  return "refunded {cents} cents on {order}"
}
```

- **`expose "/refunds" as customer`**: the path, and the role every caller
  acts as, whatever it sends. The role must be allowed to run the workflow.
- **`key: REFUNDS_KEY`** names the variable that holds the token callers
  present; `open: yes` lets in anyone who can reach the address. One of the
  two must be said: a door nobody decided on is not opened.
- **`limit: 10 per hour`**: runs one caller (one address) may begin; over
  it, `429` with `Retry-After`.
- **`wait: 20s`**: how long a call may be held waiting for the run to move.
- `origins: ["https://app.example.com"]` lets pages of those origins call it
  from a browser.

```bash
REFUNDS_KEY=k3y leash serve . --port 7701 --runs runs
```

```text
leash: serving 1 workflow(s) on http://127.0.0.1:7701  plan 5d237aa35a30  runs in runs
leash: `refund_request` is exposed at http://127.0.0.1:7701/refunds as customer
leash: no LEASH_TOKEN: the server's own routes (/runs, /workflows, ...) answer only to programs of this machine. Behind a proxy, set one
```

```bash
curl -i -X POST "localhost:7701/refunds?wait=2" \
  -H "Authorization: Bearer k3y" -H "Idempotency-Key: req-118" \
  -d '{"inputs": {"order": "A-17", "cents": 4500}}'
```

```text
HTTP/1.1 201 Created
{"id":"e79635a17-c11bdea4f4440d9ed785d2cd9a05b850","state":"waiting","asks":[],"said":["Your request for A-17 is with the owner"],"usage":{"model_turns":0,"input_tokens":0,"output_tokens":0}}
```

A caller sees its run's state, its result, the workflow's own `say`, and
the questions put to its own role: never the steps, the prompts, what tools
answered or another caller's run. The same `Idempotency-Key` asked again
answers `200` with the run it began, and with other inputs `409`; a call
with no token is a `401`. `GET /refunds` is the endpoint's card (its inputs
and output as JSON Schemas), `GET /refunds/openapi.json` the same as OpenAPI
3.1, and `/refunds/socket` carries it all on one WebSocket.
`GET /.well-known/leash.json` lists the endpoints of the server, each to
whoever it would let in: without a token, only the `open: yes` ones (here,
none: `"endpoints":[]`); with `REFUNDS_KEY`'s token, `/refunds` too. Every exposed
workflow of every Leash program is called the same way: the contract is
named `leash.endpoint/1`, and the [reference](appendix-01-reference.md#expose)
has its every route and field.

The next section, [Versions and migration](ch15-03-versions.md), is what
happens to the runs in the `runs` folder when you serve a new version of the
program.
