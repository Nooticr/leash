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
  fair queue ([Tenants](ch15-04-tenants.md)); a run parked until a person
  answers, a signal comes, a [lock](ch12-04-locks.md) is free or a `wait` of
  more than five seconds is over is not one of the N; **`--stream yes`** sends the
  models' words on the live feed as they are written; **`--transport`**
  connects a member of a workspace to the others
  ([NATS and several machines](ch16-02-nats.md)).
- **`--model MODEL`** puts every agent that asks a provider's model
  (`anthropic`, `openai`) on one model while the server runs, without
  changing a line of the program: a model of this machine
  (`--model hub::text::qwen3_1_7b`, or any `hub::text("owner/name",
  "Q8_0")`, served by the engine as for `provider: local`), any server that
  speaks OpenAI's chat completions (`--model http://127.0.0.1:8080/v1`,
  asked with no key), or another model of the same provider
  (`--model claude-haiku-5-5`). A rehearsal of the whole application with no
  paid key, or a machine with no way out. The server says what moved as it
  starts (`leash: --model ...: 12 agent(s) on ...`); `leash run --model`
  does the same for one run, and `leash eval --model` for the evals.
  Restart a server on the same `--model`: the runs it resumes are played on
  the agents it holds now.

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

`GET /workflows` says [what the program is](ch15-03-versions.md#what-a-program-says-it-is) and what it can start, with each workflow's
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
{"id":"r1a2761af59c000","workflow":"main","plan":"96105fc3e128472561368cd581e6516e5e881427cc0e08c4fe5e74383838288d","new":true}
```

The answer is the run's id. A start sent with an `Idempotency-Key` header
(or `"key"` in the body) is begun once: sent again under the same key,
after a response that was lost, after a restart, to another replica over
the same folder, it answers 200 with the same id and `"new": false` (and
409 if the key began a run of another workflow). A launch that is wrong is refused at once,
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

`GET /runs/{id}?as=role` gives the run as `leash status` reads it, to any role unless the workflow's
`access` says who may [`watch`](ch11-08-people.md#who-sees-it-and-who-may-meddle). A run
is listed by its journal's name (`sig-…`, `gather-…`, `sched-…` for one a
signal or a schedule began), and names itself in its tool calls
(`_meta.leash.run`) by the id on its first line: while it goes, it is read
by either. Here is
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
    "waits_until": [],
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
ends and which signals the run waits for, `waits_until` what has to hold before it goes on; `origin` says what began it (a
signal, a schedule, a `spawn`). `newest`
says whether the run is on the program the server now holds
([Versions and migration](ch15-03-versions.md)). With `&values=yes` the answer has the values themselves too: `inputs`, what the run was
given, and on each step that ended a `value`, what it gave, whole. What a `let`, a `yield` or a `run` gives has none: it is worked out
from the values of the steps in it. They are for whoever may watch the run, and may be long, so they are
sent only where they are asked for. `GET /runs?as=owner&state=waiting`
lists the runs a role may watch, each with its `id`, `workflow`, `state`, `cost`, `started_at` and `ended_at`, and `waiting_on`, how many questions are open. The rest
is in the answer about one run; `&last=50`
gives only the fifty written to last, without reading the others.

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
reader that lost the connection sends `Last-Event-ID: N` (or `?after=N`)
and the feed takes up after the Nth event. A comment (`: open`) is sent at
once and another every five seconds of quiet, so a proxy keeps the line. The feed ends when the run does. With `--stream yes`, the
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

Where the question starts from a [`draft`](ch09-01-ask.md#an-answer-that-starts-from-what-is-there-draft) (`draft`, in its
`context`), `{"ask": "1.2", "answer": "provide", "value": {"copies": 2}}` says what is another, and the rest of the record stays.

A `410` says that the answer was not taken, since this run can no longer go on: [the version it began on](ch15-03-versions.md) was not kept, or does not read
with this Leash. Nothing is written then. A caller of an [exposed workflow](#a-door-for-others-expose) gets the same `410`, without the reason.

Unlike the command line, the server goes on with the run by itself: the
feed sent five more events (`ask.answered`, `ask.done`, `said`,
`workflow.done`, `run.done`) and the run is `done` with its result,
`"refunded 4500 cents on A-17"`. The same answer sent again, as a client
that lost the response would, is `{"recorded":true,"again":true}`; another
answer to a question already answered is a 409. The body also takes `value` for a
`provide`, `reason` for a `reject`, `edits` for a queued call approved with some of its inputs
changed ([Approvals and gates](ch09-02-approvals.md)), and `always` and
`when` for an approval that should stand for
calls like it: `true` from now on, `"run"` for the rest of this run ([Autonomy
rules](ch09-03-autonomy.md)).

## Looking at runs in a browser

`leash serve . --view yes` adds a page, and says where it is:

```text
leash: serving 1 workflow(s) on http://127.0.0.1:7700  plan cf48d528888b  runs in runs  (no LEASH_TOKEN: open to anyone who can reach it)
leash: its runs, in a browser: http://127.0.0.1:7700/view
```

It is for the person who runs the program, on their own machine or on a
server they hold the token of. It shows:

- **the runs**, the last to begin first: their state, when they began, how
  long they took, what they cost, and which wait for an answer. *Waiting* or
  *Failed* shows only those;
- **one run, as it goes**: each step with its time and its agent. Open a step
  to read what the model was asked, what it handed in, which checks held or
  refused it, and which tools were called with what. A step that failed is
  open already;
- **the questions it asks**, with what they show. An approval has its
  buttons, a type of a few words has one for each, and anything else has a
  box to write in. A tool call that needs a yes is shown with everything it
  would send, however long. Give your name at the top and it is kept with
  each answer, beside the role;
- **a way to say something to the agent at work**, and whether it has read it;
- **a way to pause it** and let it go on, and **to stop it**, with why;
- **a form to start one**, for a role that may: the workflow, and a box for
  each of its inputs.

Pick at the top which role you act as. The page has no way in of its own: it
calls the routes of this chapter, so what a role may not watch or decide
elsewhere it may not here. In a workspace you also pick the member, and in a
program with tenants the tenant.

If the server has a `LEASH_TOKEN` the page asks for it, and forgets it when
the tab is closed. A tenant's own token
([Tenants](ch15-04-tenants.md#a-token-for-each-tenant)) shows that tenant and
nothing else; in a workspace, give its holder the member too:
`/view?member=desk`.

What a run holds was written by models and by strangers, so the page shows it
as text and never as part of the page: a letter with a `<script>` in it is a
letter with those words in it.

The page is off unless you ask for it, and it takes the address `/view`: a
program that exposes a workflow there is refused at the start.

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

In a folder of many hundred journals, a run that *another* process parked there a moment ago (`leash run`, a
second server) can be missing from `woke`: it is found within some two seconds, and hears the signal then.

With `begun`, `woke` and `lives` all empty, nobody has heard it yet: the run it was meant for has ended, or
never was, has not come to its wait yet (the signal is kept for it for seven days, or as long as it says: `kept 30d`), or is begun later: a run does not hear what was said before it was asked for. Where a caller should be told, give them a
[`route`](#pages-and-calls-of-your-own-route) that asks first, and says the signal itself:
`let asked = approval.status(got.request)`, `if !asked.alive { return HttpReply { status: 404  body: "no such request" } }`, then `emit decided(got)`. A `503` means that a run of
the same thing was busy ending or beginning: nothing was kept, and the same signal is to be sent again.

## What another service says: `webhook`

GitHub, Stripe, Slack and most services say that something happened by calling
an address you give them. A `webhook` is that address, written in the program.
It checks who calls, reads the call, and says one of your signals:

*Listing 15-3b: an issue on GitHub begins a run (hooked/main.leash)*

```leash
use roles { robot }

type Issue { number: Int, title: Text untrusted }
type IssueEvent { action: Text, issue: Issue }

signal issue_opened: Issue

webhook "/github" from github key GITHUB_WEBHOOK_SECRET as robot {
  on "issues" e: IssueEvent where e.action == "opened" emit issue_opened(e.issue)
}

workflow greet(it: Issue) -> Text {
  on signal issue_opened as robot
  say "Issue {it.number}: {it.title}"
  return "seen"
}
```

- **`from github`** says how the call is signed, and **`key`** names the variable
  that holds the secret you typed on GitHub. A call that is not signed with it is
  refused with a `401`. The server does not begin while the variable is not set.
- **`on "issues" e: IssueEvent`** is the event, and what to read of it. GitHub sends
  some two hundred fields; the type names the ones you use, and the rest is
  dropped. A call without them is refused with a `422` that says what is missing.
  The type is read before `where`, so a field that some of the events leave out is
  `Text?`: Slack sends no `text` with a message that was deleted.
- **`where`** leaves out what you do not want: here, an issue that is edited or
  closed. The first line that fits is played. A call that no line hears gets a
  `200`, since a service that hears errors ends by not calling any more.
- **`emit`** says the signal, `as robot`. What listens begins, and a run that
  waits for it goes on, as in [Signals](ch11-01-signals.md).

Save what GitHub shows under *Recent deliveries* in a file, and see what the
program makes of it. Nothing is begun, and no server is needed:

```bash
leash webhook . /github --event issues --body issue.json
```

```text
`issues`: heard at ./main.leash:9, as robot
  signal issue_opened {"number":7,"title":"It crashes when the cart is empty"}
  begins greet as robot
```

With `--to http://localhost:7700`, the same command signs the file with the key
and sends it to your server, as GitHub would.

### In a test, the service calls too

A test sends the body as the service would. `run … from webhook` plays the run that the call
begins, and a `webhook` line is a call that comes while the run waits:

*Listing 15-3c: an issue and an invoice (hooked/main.leash)*

```leash
use roles { robot, till }

type Issue { number: Int, title: Text untrusted }
type IssueEvent { action: Text, issue: Issue }
type Object { id: Text, amount_paid: Int }
type Data { object: Object }
type Paid { data: Data }

signal issue_opened: Issue
signal invoice_paid: Object

webhook "/github" from github key GITHUB_WEBHOOK_SECRET as robot {
  on "issues" e: IssueEvent where e.action == "opened" emit issue_opened(e.issue)
}

webhook "/stripe" from stripe key STRIPE_WEBHOOK_SECRET as till {
  on "invoice.paid" p: Paid where p.data.object.amount_paid > 0 emit invoice_paid(p.data.object)
}

workflow greet(it: Issue) -> Text {
  on signal issue_opened as robot
  say "Issue {it.number}: {it.title}"
  return "seen"
}

workflow order(id: Text) -> Text {
  wait for signal invoice_paid where paid.id == id timeout 7d -> paid
  return if paid == none { "not paid" } else { "paid {paid.amount_paid}" }
}

test "an issue that is opened is greeted" {
  run greet from webhook "/github" "issues" {
    action: "opened", sender: { login: "ana" },
    issue: { number: 7, title: "It crashes", state: "open" }
  }
  expect said "Issue 7: It crashes"
}

test "one that is closed begins nothing" {
  run greet from webhook "/github" "issues" { action: "closed", issue: { number: 7, title: "x" } }
  expect refused
}

test "the order goes on once it is paid" {
  run order(id: "in_1") as till
  webhook "/stripe" { id: "evt_0", type: "invoice.paid", data: { object: { id: "in_1", amount_paid: 0 } } }
  webhook "/stripe" { id: "evt_2", type: "invoice.paid", data: { object: { id: "in_1", amount_paid: 900 } } }
  expect result == "paid 900"
}
```

```text
ok    an issue that is opened is greeted  (5 events)
ok    one that is closed begins nothing  (0 events)
ok    the order goes on once it is paid  (6 events)
3 test(s), 0 failed
```

GitHub names the event in a header, so the test names it after the address. Stripe names it in
the call. A file that holds a true call, saved from the service's own page, does as well as one
typed by hand: `run greet from webhook "/github" "issues" "calls/issue.json"`. The body is held to
the type as on the server, so a field you expect and the service does not send fails the test.

**The same call twice.** A service that has no answer in time calls again. The
call has an id, which becomes the signal's: the second one is a `duplicate`, and
begins nothing.

**A stranger wrote it.** The signature proves that GitHub sent the call. It does
not prove who typed the title. So everything in a call is [untrusted
text](ch08-02-untrusted.md), and the compiler stops it from reaching a tool that
acts, unless the type says which fields are a stranger's: with `title: Text
untrusted`, the number is taken for GitHub's own.

| `from` | Who |
|---|---|
| `github`, `stripe`, `slack`, `shopify`, `linear` | that service. For `slack`, the event is the inner event's type, or the command typed: `on "/deploy" c: Command`; the value is the whole of what Slack posts, so a joiner is in `event.user`; the challenge Slack sends when you give it the address is answered |
| `gitlab` | GitLab: a signing token (`whsec_…`) or the older secret token. The event is what `X-Gitlab-Event` says: `on "Push Hook" p: Push` |
| `telegram` | a bot's updates, with the `secret_token` you gave to `setWebhook`. The event is what the update holds: `"message"`, `"callback_query"` |
| `standard` | the many that follow [Standard Webhooks](https://www.standardwebhooks.com/) (a key that begins with `whsec_`) |
| `cloudevents` | any program that sends [CloudEvents](#events-between-programs-cloudevents), with the key itself in `Authorization: Bearer` or in the address |
| `a2a` | an agent you gave a task to, that says how it goes on ([An agent that is a service](ch08-01-declaring.md#an-agent-that-is-a-service)). The event is the state of the task: `"completed"`, `"failed"`, `"input-required"`; the value is a `RemoteTask`. These names are known, and one that is none of them is an error |
| `from header "X-Acme-Signature"` | one that signs the body with HMAC-SHA256 in a header of its own; `event: "X-Acme-Event"` and `id: "X-Acme-Delivery"`, inside the braces, name its other two |
| `from token "X-Acme-Token"` | one that signs nothing and sends the key itself in a header. Whoever reads one such call can make another: take a signature where there is one |

Four things to know:

- **The event's name is the service's own**, and is not checked: `on "issue.opened"` is never
  heard, since GitHub's is `issues`. `leash webhook` with a body the service sent says which line hears it.
- **Give the `id:`** of a service you name by its header. Without it, a call sent
  twice begins two runs.
- **To change a secret**, set `GITHUB_WEBHOOK_SECRET_PREVIOUS` to the old one
  beside the new. Both open the door until you take it away.
- **WhatsApp, Messenger and Instagram** sign as GitHub does, under a header of their own, and first ask with a `GET` whether the
  address is yours. The word you and Meta agreed on goes into a variable, and `verify:` names it:

  ```leash,fragment
  webhook "/whatsapp" from header "X-Hub-Signature-256" key META_APP_SECRET as messenger {
    verify: WHATSAPP_VERIFY
    on any m: Message emit message_came(m)
  }
  ```
- **What it does not hear.** Twilio and Discord sign in ways of their own,
  which Leash does not check. Put something in front that does, and that says the
  signal with `POST /signals`.

[`examples/webhooks`](https://github.com/nooticr/leash/tree/main/examples/webhooks/)
sorts the issues of a repository with an agent, asks a maintainer before it puts a
label on one, and answers a Slack command.

## Events between programs: CloudEvents

[CloudEvents](https://cloudevents.io) is one form for an event, whoever says it. Knative, EventBridge, Event Grid, Eventarc and most
brokers' bridges speak it over HTTP, so a program that speaks it is heard by programs that never heard of Leash. A `webhook` hears them,
and an `events` block sends your signals as them:

*Listing 15-3d: a shop that hears of orders and tells of parcels (parcels/main.leash)*

```leash
use roles { robot }

type Order { id: Text, city: Text }
type Parcel { order: Text }

signal order_placed: Order
signal parcel_sent: Parcel

webhook "/events" from cloudevents key EVENTS_KEY as robot {
  on "com.example.order.placed" o: Order emit order_placed(o)
}

events parcels {
  url:    BUS_URL
  key:    BUS_KEY
  source: "https://parcels.example"
  send parcel_sent as "com.example.parcel.sent"
}

workflow ship(o: Order) -> Text {
  on signal order_placed as robot
  emit parcel_sent(Parcel { order: o.id }) { id: o.id  subject: "orders/{o.id}" }
  return "sent to {o.city}"
}

test "an order is shipped once it is placed" {
  run ship from webhook "/events" "com.example.order.placed" { id: "A7", city: "Lyon" }
  expect result == "sent to Lyon"
  expect emitted parcel_sent
}
```

**Hearing.** The value is the event's `data`. Its id, subject, source, time and other attributes are what [`received(o)`](ch11-01-signals.md#what-a-signal-says-of-itself) says.
The one that sends shows your key in `Authorization: Bearer`, or in the address as `?access_token=`. The event may be whole in the body, or with its attributes
in `ce-` headers, or one of several: you write nothing for it. The same event sent twice (one `source` and one `id`) begins one run.

**Sending.** `ship` does not change, and does not know. Each `parcel_sent` becomes one `POST`:

```json
{"specversion": "1.0", "id": "parcel_sent/A7", "source": "https://parcels.example",
 "type": "com.example.parcel.sent", "subject": "orders/A7", "time": "2027-01-04T09:00:00.120Z",
 "datacontenttype": "application/json", "data": {"order": "A7"}}
```

- **Nothing is lost.** What a run said is on its journal, and the event is sent from there. If the other side is down, or says no to the key, the server tries again, after a second and then
  less and less often, and those after it wait their turn. The run is not held up: it went on as soon as it had said it.
- **It may come twice**, after a crash at the wrong moment, with the same `id`: whoever hears it can tell.
- **An event the other side cannot read** (it answers `400`, `413`, `415` or `422`) is not sent again. The server says why, and `runs/events/parcels.jsonl` keeps it.
  To have the run wait, and hear when it cannot go, write [`sent within`](#until-it-has-gone-sent-within).
- `leash run` sends what its run said before it ends, and says what it could not send.
- `form: headers` puts the attributes in `ce-` headers. `header: "aeg-sas-key"` puts the key in a header of the service's own.
- **A place that is signed in to**: `oauth { … }`, `basic { … }`, `digest { … }`, `aws { … }` or `oci { … }` in place of the `key`, as in an [`api`](ch08-01-declaring.md#a-service-that-wants-more-than-a-key), or `oauth: erp`, a sign-in with a name.
  A token is had before the first event and renewed when it is over. The events go in the program's name, not in that of the run or of a person.
- **`type`** may be said with the signal, for one event: `emit parcel_sent(p) { type: "com.example.parcel.sent.v2" }`.
- **`ids: own`** gives each event the id its signal says and nothing before it, `A7`. Two signals of two sorts with one id are then one event to the other side.
- **What is no JSON** says so: `emit label(xml) { attributes: Map { "datacontenttype": "application/xml", "dataschema": "https://…" } }`, of a `signal label: Text`, sends the text as it is.
  An event you hear has the same two in `received(o).attributes`, and a signal declared as a `Text` is given its data as they came, unread.
- A signal [taken back](ch11-01-signals.md#what-a-signal-says-of-itself) before it went is not sent.

### Until it has gone: `sent within`

An `emit` is done as soon as the signal is on the journal. Where the next step must know that the other side has it, say how long
it may take. The step then ends once the event was taken, and fails if it could not be:

*Listing 15-3m: a shop that rings the warehouse when it cannot tell it (told/main.leash)*

```leash
use roles { desk, owner }

type Order { id: Text, city: Text }
signal order_placed: Order

events warehouse {
  url:    WAREHOUSE_URL
  source: "https://shop.example"
  send order_placed as "com.example.order.placed"
}

main(o: Order) -> Text {
  access { run: [desk] }
  told = try {
    emit order_placed(o) { id: o.id } sent within 10s
    yield true
  } on fail { retry 1 then skip }
  if told == none {
    notify owner "The warehouse was not told of {o.id}: {work(told).failure?.reason ?? ""}"
    return "ring the warehouse"
  }
  return "on its way to {o.city}"
}

test "the warehouse has it at the second try" {
  events warehouse fails "503" then sends
  run main(o: Order { id: "A7", city: "Lyon" }) as desk
  expect result == "on its way to Lyon"
}

test "the warehouse is down" {
  events warehouse fails "503"
  run main(o: Order { id: "A7", city: "Lyon" }) as desk
  expect result == "ring the warehouse"
  expect notified owner "not told of A7"
}
```

- **What was given up does not go later.** The owner may ring the warehouse and be sure that no event comes after the call. This holds too when the run is cancelled while it waits, or the time of a `try within` around it is over.
- **An event the other side cannot read** ends the step at once, with the kind `validation`. Anything else is tried again until the time is over: after a quarter of a second, then less and less often. A try that is under way at that moment is waited for, half a minute at most.
- **Give it an `id` where it may be said again.** The second try above then says the same event, and a workflow of this program that listens for `order_placed` begins once. Without an `id` it is another signal.
- **What failed is a value**, as for a `call`: `work(told).failure?` has the `kind`, the `status`, the `reason`, and as `step` the signal's name.
- It works with a [broker](#a-message-broker-kafka-rabbitmq-mqtt-sqs-and-others) as well. The event is taken once the broker says so, not once somebody has read it.
- Two blocks that send one signal are given it one after the other, in the same time. If the second cannot, the first has it all the same.
- In a test an `events` block sends whatever it is given. `events warehouse fails "503" then sends` says what becomes of each one that a step waits for, and the last stands from then on.

`leash check` refuses it where no `events` block sends the signal, inside `together { }`, whose signals are said when all of it is kept, and in what `on fail` does.

### From one program to the next: `trail: shared`

Inside a program, the engine keeps [where a signal has been](ch11-01-signals.md#where-a-signal-has-been-trail). An event that leaves it says nothing of that, and the next program begins anew.
With `trail: shared` the event takes its history along, and the program that hears it goes on from there:

*Listing 15-3j: an office that sees how a bill came to it (office/main.leash)*

```leash
use roles { bus }

type Bill { id: Text, cents: Int }
signal bill_came: Bill
signal bill_stamped: Bill

webhook "/bills" from cloudevents key EVENTS_KEY as bus {
  trail: shared
  on "com.example.billed" b: Bill emit bill_came(b)
}

events out {
  url:    SHOP_URL
  key:    SHOP_KEY
  source: "https://office.example"
  trail:  shared
  send bill_stamped as "com.example.bill.stamped"
}

workflow stamp(b: Bill) -> List<Text> {
  on signal bill_came as bus
  emit bill_stamped(b) { id: b.id }
  return (received(b)?.trail ?? []).map(h => "{h.name} by {h.by} at {h.source ?? "this office"}")
}

test "a bill comes with all that led to it" {
  run stamp from webhook "/bills" {
    specversion: "1.0", id: "billed/A7", type: "com.example.billed", source: "https://shop.example",
    trail: r"""[{"name": "paid", "id": "p7", "by": "till", "at": "2026-01-04T09:00:00Z"},
                {"name": "billed", "id": "A7", "by": "bill", "at": "2026-01-04T09:00:02Z", "after": ["p7"]}]""",
    data: { id: "A7", cents: 1850 }
  }
  expect result == [
    "paid by till at https://shop.example",
    "billed by bill at https://shop.example",
    "bill_came by bus at this office",
  ]
}
```

What `stamp` says goes back to the shop with four lines: the two that came, that the bill came to the office, and that it was stamped there. The shop reads the first two as `https://shop.example`, whose they are.

- In an `events` block it holds both ways: for what it sends, and for what it [hears of a broker](#a-message-broker-kafka-rabbitmq-mqtt-sqs-and-others). In a `webhook` it is for `from cloudevents`.
- **You say it, since it tells something.** Who hears the event learns the names of your workflows and the ids of your signals and runs.
- **What another program wrote is its word, not the engine's.** In a program that says `trail: shared`, the names in a trail are [untrusted text](ch08-02-untrusted.md), as its ids always are.
- A program that is no Leash program takes part too. The attribute is `trail`, a JSON list as in the test above: it reads that, and sends its own event with one more line at the end. `run`, `after` and `source` may be left out.
- The 100 lines a trail may have go in one event. With `form: headers` there is room for the last 15 to 20.

## A message broker: Kafka, RabbitMQ, MQTT, SQS and others

Give an `events` block the address of a broker, and the program speaks to it itself. `to` says where a signal goes there, and `hear` what the program listens to:

*Listing 15-3e: a desk that sends orders to a broker and follows parcels there (desk/main.leash)*

```leash
use roles { shop, carrier }

type Order { id: Text, city: Text }
type Parcel { number: Text, state: Text }

signal order_placed: Order
signal parcel_moved: Parcel

events desk {
  url:    BROKER_URL
  key:    BROKER_KEY
  source: "https://shop.example"
  send order_placed o as "com.example.order.placed" to "orders/{o.city}"
  hear "parcels/#" as carrier {
    on "com.carrier.parcel" p: Parcel where p.state != "draft" emit parcel_moved(p)
    on "parcels/raw" p: Parcel emit parcel_moved(p)
  }
}

workflow sell(o: Order) -> Text {
  access { run: [shop] }
  emit order_placed(o)
  return "sold"
}

workflow follow(p: Parcel) -> Text {
  on signal parcel_moved as carrier
  return "{p.number} is {p.state}"
}

test "a parcel is followed" {
  run follow from events desk "parcels/7" "com.carrier.parcel" { number: "P1", state: "out" }
  expect result == "P1 is out"
}

test "a message that is no CloudEvent" {
  run follow from events desk "parcels/raw" Parcel { number: "P2", state: "in" }
  expect result == "P2 is in"
}

test "an order is told" {
  run sell(o: Order { id: "A7", city: "lyon" }) as shop
  expect emitted order_placed
}
```

`BROKER_URL` says which broker it is, and the names of places are written as that broker writes them:

| Address | `send … to` | `hear` |
|---|---|---|
| `mqtts://mq.example` | `"orders/{o.city}"` | `"parcels/#"`, `"parcels/+/moved"` |
| `amqps://mq.example/shop` (RabbitMQ) | `"shop/orders.{o.city}"`: an exchange, and a routing key | `"shop/parcels.*"`, or a queue there is, `"parcels"` |
| `tls://nats.example` | `"orders.{o.city}"` | `"parcels.>"` |
| `kafkas://k1.example,k2.example` | `"orders"` | `"parcels"` |
| `mqtt5s://mq.example` (MQTT 5) | `"orders/{o.city}"` | `"parcels/#"` |
| `amqp1s://shop.servicebus.windows.net` (AMQP 1.0: Azure Service Bus, ActiveMQ) | `"orders"` | `"parcels"`, or `"parcels/Subscriptions/desk"` |
| `rediss://cache.example` (a stream of Redis) | `"orders:{o.city}"` | `"parcels"` |
| `rediss+pubsub://cache.example` (a channel of Redis) | `"orders:{o.city}"` | `"parcels:*"` |
| `sqs://sqs.eu-west-1.amazonaws.com/123456789012` | `"orders"` | `"parcels"`: a queue |
| `sns://sns.eu-west-1.amazonaws.com/123456789012` | `"orders"`: a topic | in the queue of SQS it gives to |
| `pubsub://pubsub.googleapis.com/my-project` (Google Cloud) | `"orders"` | `"parcels"`, or a subscription by its name, `"parcels/desk"` |
| `stomps://mq.example` (STOMP: RabbitMQ, ActiveMQ) | `"/topic/orders.{o.city}"`, `"/queue/orders"` | `"/topic/parcels.*"`, `"/queue/parcels"` |
| `pulsar+ssl://p.example` | `"orders"`, or `"persistent://shop/desk/orders"` | `"parcels"` |
| `mercure://hub.example/.well-known/mercure` | `"https://shop.example/orders/{o.city}"` | `"https://shop.example/parcels"` |
| `anypointmq://mq-eu-central-1.anypoint.mulesoft.com/ORG/ENV` (MuleSoft) | `"orders"`: a queue or an exchange | `"parcels"`: a queue |
| `wss://feed.example/v1` (a WebSocket) | `"/orders"` | `"/feed?of=eur"` |

The key is `name:password`. For Amazon's it is `ACCESS_KEY_ID:SECRET`, or `aws { id: …  secret: … }` stands in its place, for Google's the JSON of a service account, and on a machine of that cloud `aws { identity: machine }` or `oauth { identity: google  scopes: […] }` needs none; for Anypoint MQ the id and the secret of a client app, and for a WebSocket or a Mercure hub the token it wants. Use the address with the `s` (for NATS, `tls://`): a server does not begin when a password would cross a network in clear text.

A broker that wants a token from your company's sign-in takes `oauth { … }` in place of the `key`, with the same words as an [`api`](ch08-01-declaring.md#a-service-that-wants-more-than-a-key):

```leash,fragment
events desk {
  url: "kafkas://k1.example,k2.example"
  oauth {
    token:  "https://login.example.com/token"
    client: DESK_ID
    secret: DESK_SECRET
  }
  source: "https://shop.example"
  send order_placed to "orders"
}
```

The server asks for the token, shows it to Kafka, RabbitMQ, Pulsar or another of them, and asks for a new one when it is over. Only Amazon's SQS and SNS take keys alone.

- **An event or a plain message.** A CloudEvent is known by its `type`. Anything else is an event of the name of its topic: `on "parcels/raw"`, or `on any`. Its value is what is in it, JSON or a text.
- **Nothing is lost between the two.** The broker is told that a message was taken once its signal is on disk. If the server stops, the broker keeps what comes, and it is heard when the server is back.
- **It may come twice**, and begins one run: it is known by its id. Only a plain MQTT message has none. Have its sender write a CloudEvent, or let the workflow [see whether the work was done](ch11-07-one-for-each.md).
- **What cannot be read** is written to `runs/events/desk.refused.jsonl` with the reason, and the next one comes.
- **Several servers.** Of those that share a folder, one listens. For servers with folders of their own, write `group: "desks"`: each message goes to one of them.
- **The order of Kafka and Pulsar.** `emit order_placed(o) { attributes: Map { "partitionkey": o.id } }` keeps the events of one order in order.
- **A value cannot choose a topic.** A city called `lyon/#` is not sent, and the block's file says why.
- **Some keep nothing.** NATS keeps messages where you made a stream for the subject. Where there is none, and with a channel of Redis or a WebSocket, only who listens at that moment hears. The server says so as it begins.

What comes is [untrusted](ch08-02-untrusted.md), like all that strangers can write. `received(p)?.attributes?.get("topic")` says where a message came.
Its headers are attributes too, each under its name in small letters and digits alone: `X-Order-Id` is `.get("xorderid")`. (The `?.` is there because a run can also be begun
by hand, and a wait can end with nothing.)

A request that wants an answer says two things beside it: a name for itself, and where the answer goes. MQTT 5 and AMQP keep a place in the message for both. `headers { "correlation-id": o.id  "reply-to": "answers/desk" }`
puts them there, and `.get("correlationid")` and `.get("replyto")` read what others sent.

### A message that is its value alone

Not everybody who listens wants a CloudEvent. `form: plain` sends the value and nothing around it, and `headers` says what stands beside it, where the broker has headers:

```leash,fragment
events desk {
  url:  BROKER_URL
  key:  BROKER_KEY
  form: plain
  send order_placed o to "orders" headers { "x-order": o.id, "x-gift": o.gift }
}
```

A header whose value is none is left out. MQTT 3.1.1, a channel of Redis, a Mercure hub and a WebSocket have no headers, and a block that says some for them is refused. A signal that is a `Text` goes as the text it is. Without an event around it, a message has
no `type`, no `source` and no id of its own: who hears it knows it by its topic. Prefer the CloudEvent, the default, where you write both sides.

The same goes for a web address: there `to "/orders/{o.city}"` is a path under the block's `url`, and what the value puts in it stays one part of that path.

### Held to the broker's own document

What an [OpenAPI document](ch08-01-declaring.md#held-to-an-openapi-document) is to a service that is asked, an AsyncAPI document is to one that is told things: it says where the
broker is, which topics there are, and what a message on each of them holds. This is `shop.yaml`, kept beside the program:

```yaml
asyncapi: 3.0.0
info: { title: Shop, version: "2" }
servers:
  live: { host: "mq.shop.example", protocol: mqtts, security: [{ type: userPassword }] }
  test: { host: "mq.test.example", protocol: mqtts }
channels:
  orders:
    address: "orders/{city}"
    parameters: { city: { description: Where it goes } }
    messages:
      placed: { payload: { $ref: "#/components/schemas/Order" } }
  parcels:
    address: "parcels/{number}/moved"
    parameters: { number: {} }
    messages:
      moved:
        payload:
          type: object
          required: [number, state]
          properties: { number: { type: string }, state: { enum: [out, in, lost] } }
components:
  schemas:
    Order:
      type: object
      required: [id, city, total]
      properties: { id: { type: string }, city: { type: string }, total: { type: integer } }
```

*Listing 15-3f: a desk that is held to the document of its broker (main.leash)*

```leash,with=shop.yaml
use roles { shop, carrier }

type Order from "shop.yaml#/components/schemas/Order"
type State = "out" | "in" | "lost"
type Parcel { number: Text, state: State }

signal order_placed: Order
signal parcel_moved: Parcel

events desk {
  asyncapi: "shop.yaml"
  server:   "live"
  key:      BROKER_KEY
  form:     plain
  send order_placed o to "orders/{o.city}"
  hear "parcels/+/moved" as carrier { on any p: Parcel emit parcel_moved(p) }
}

workflow sell(o: Order) -> Text {
  access { run: [shop] }
  emit order_placed(o)
  return "sold"
}

workflow follow(p: Parcel) -> Text {
  on signal parcel_moved as carrier
  return "{p.number} is {p.state}"
}

test "a parcel is followed" {
  run follow from events desk "parcels/7/moved" Parcel { number: "P1", state: "lost" }
  expect result == "P1 is lost"
}
```

The block has no `url`: the document says where the server `live` is, and that whoever speaks to it signs in, so a block without a `key` is refused. `type Order from …` takes the type of a message from the document. You may write it yourself
as well, as `Parcel` is here, and then it is held to it. This program does not know that parcels get lost, and names a topic that is not there:

*Listing 15-3g: what the document does not say (main.leash)*

```leash,fails,with=shop.yaml
use roles { shop, carrier }

type Order from "shop.yaml#/components/schemas/Order"
type State = "out" | "in"
type Parcel { number: Text, state: State }

signal order_placed: Order
signal parcel_moved: Parcel

events desk {
  asyncapi: "shop.yaml"
  server:   "test"
  form:     plain
  send order_placed o to "order/{o.city}"
  hear "parcels/+/moved" as carrier { on any p: Parcel emit parcel_moved(p) }
}
```

```text
main.leash:14:3: events desk: `send order_placed`: the document has no such place. It has "orders/{city}", "parcels/{number}/moved"
      14 |   send order_placed o to "order/{o.city}"
         |   ^^^^^^^^^^^^^^^^^
main.leash:15:39: events desk: `on any`: in the document the message `moved` at "parcels/{number}/moved" has a field `state` that may be "lost" too, which `State` has not
      15 |   hear "parcels/+/moved" as carrier { on any p: Parcel emit parcel_moved(p) }
         |                                       ^^^^^^
```

`leash check` says it, before a message goes to a topic where nobody listens. When the document changes, it names each line that no longer fits. The document may also stay at its address, `asyncapi: "https://shop.example/asyncapi.yaml"`:
[`leash fetch`](ch13-04-documents.md) reads it.

#### An operation by its name

Most documents also say what the service does, and give each of these a name. This is `desk.yaml`:

```yaml
asyncapi: 3.0.0
info: { title: Shop, version: "2" }
servers:
  test: { host: "mq.test.example", protocol: mqtts }
channels:
  orders:
    address: "orders/{city}"
    parameters: { city: {} }
    messages:
      placed:
        payload: { type: object, required: [id, city], properties: { id: { type: string }, city: { type: string } } }
  parcels:
    address: "parcels/{number}/moved"
    parameters: { number: {} }
    messages:
      moved:
        payload: { type: object, required: [number], properties: { number: { type: string } } }
operations:
  placeOrder: { action: send, channel: { $ref: "#/channels/orders" } }
  onMoved: { action: receive, channel: { $ref: "#/channels/parcels" } }
```

A block may name them, and leave the topics to the document:

*Listing 15-3k: what the desk does, by the names of the document (main.leash)*

```leash,with=desk.yaml
use roles { shop, carrier }

type Order { id: Text, city: Text }
type Parcel { number: Text }

signal order_placed: Order
signal parcel_moved: Parcel

events desk {
  asyncapi: "desk.yaml"
  form:     plain
  send order_placed o to operation "placeOrder" { city: o.city }
  hear operation "onMoved" as carrier { on any p: Parcel emit parcel_moved(p) }
}

workflow follow(p: Parcel) -> Text {
  on signal parcel_moved as carrier
  return p.number
}

test "a parcel is followed" {
  run follow from events desk "parcels/7/moved" Parcel { number: "P1" }
  expect result == "P1"
}
```

`{ city: o.city }` fills in the address. What a `hear` does not fill in is any word: this one hears `parcels/+/moved`. When the shop moves its orders to another topic, the program follows its document.

The document also says which way each message goes. `placeOrder` is what the shop *sends*, so this block speaks as the shop itself. A block that is the shop on one line and one of its customers on the next is refused:

*Listing 15-3l: two sides in one block (main.leash)*

```leash,fails,with=desk.yaml
use roles { shop, carrier }

type Order { id: Text, city: Text }
type Parcel { number: Text }

signal order_placed: Order
signal parcel_moved: Parcel

events desk {
  asyncapi: "desk.yaml"
  form:     plain
  send order_placed o to operation "placeOrder" { city: o.city }
  send parcel_moved p to "parcels/{p.number}/moved"
}
```

```text
main.leash:13:3: events desk: `send parcel_moved`: by the document it is whoever uses the service that sends at "parcels/{number}/moved", and line 12 of this block speaks as the service. A block is one of the two: the other has a block of its own, with the same document
      13 |   send parcel_moved p to "parcels/{p.number}/moved"
         |   ^^^^^^^^^^^^^^^^^
```

Who is both writes two blocks, each with the document.

### A feed over a WebSocket

Many services say what happens over a WebSocket: prices, trades, the state of a job. Most want to be told first what you are interested in, and `subscribe` says it:

*Listing 15-3h: a desk that watches a price (market/main.leash)*

```leash
use roles { desk, feed }

type Price { of: Text, is: Number }

signal priced: Price

events market {
  url:       FEED_URL
  key:       FEED_KEY
  form:      plain
  subscribe: r"""{"op": "subscribe", "to": ["eur"]}"""
  hear "/prices" as feed {
    on any p: Price where p.is > 1.2 emit priced(p)
  }
}

workflow look(p: Price) -> Text {
  on signal priced as feed
  return "{p.of} is at {p.is}"
}

test "a price above the line begins a run" {
  run look from events market "/prices" Price { of: "eur", is: 1.25 }
  expect result == "eur is at 1.25"
}
```

`FEED_URL` is `wss://feed.example/v1`, and `/prices` a path under it. The key goes as `Authorization: Bearer`; `header: "X-Api-Key"` puts it in a header of the service's own. `oauth { … }` or `basic { … }` in place of the `key` signs in for each connection. When the connection ends, the server
makes another and says `subscribe` again. What was said in between is lost: a WebSocket keeps nothing. Where each message counts, ask the service for what you missed, or use a broker that keeps.

### Avro, Protobuf and a schema registry

On many a Kafka the values are not in JSON. They are bytes, written by a schema that both sides have. This is `parcel.avsc`, in Avro:

```json
{
  "type": "record", "name": "Parcel", "namespace": "com.acme",
  "fields": [
    {"name": "number", "type": "string", "doc": "On its label."},
    {"name": "weight", "type": {"type": "bytes", "logicalType": "decimal", "precision": 9, "scale": 2}},
    {"name": "state", "type": {"type": "enum", "name": "State", "symbols": ["OUT", "DONE"]}},
    {"name": "seen", "type": {"type": "long", "logicalType": "timestamp-millis"}},
    {"name": "note", "type": ["null", "string"], "default": null}
  ]
}
```

*Listing 15-3i: a depot whose parcels come and go in Avro (depot/main.leash)*

```leash,with=parcel.avsc
use roles { depot }

type Parcel from "parcel.avsc"

signal parcel_seen: Parcel
signal parcel_done: Parcel

events depot {
  url:      BROKER_URL
  key:      BROKER_KEY
  form:     plain
  data:     avro
  registry: SCHEMAS_URL
  send parcel_done to "parcels-done"
  hear "parcels" as depot { on any p: Parcel where p.state == "OUT" emit parcel_seen(p) }
}

workflow close(p: Parcel) -> Text {
  on signal parcel_seen as depot
  emit parcel_done({ ...p, state: "DONE", note: "closed" })
  return "{p.number}, {p.weight} kg, seen {p.seen}"
}

test "a parcel is closed" {
  run close from events depot "parcels" {
    "number": "P1", "weight": 2.5, "state": "OUT", "seen": "2026-05-01T09:30:00Z"
  }
  expect result == "P1, 2.5 kg, seen 2026-05-01T09:30:00Z"
}
```

`type Parcel from "parcel.avsc"` reads the type from the schema, so that the two cannot differ. A `decimal` is a `Number`, a moment is a text, and what may be `null` may be none. `data: avro` says that the values of the block go in it. With a
`.proto`, write `type Parcel from "parcel.proto#Parcel"` and `data: protobuf`.

`registry` is the address of the schema registry, if you have one:

- **What comes** has the number of the schema it was written by. The server asks the registry for that schema, and makes the value into the program's type: a field your program does not know is left out, and one that was not written has its `default`.
- **What goes** has the number of your own schema. It must be registered under the topic, as `parcels-done-value`. A program never registers one: until somebody does, the message waits, and the server says so.
- **What cannot be read**, or is of another record, is in `runs/events/depot.refused.jsonl` with the reason.

In a test you write the value as any other. It is put in Avro and read back, so a value that its schema cannot hold fails the test.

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

When a form was wrong, or a customer is gone, every run of one workflow can be stopped at
once, whatever each is at. `POST /runs/cancel` with `{workflow, as, reason, spawned}` tells all those that have not
ended. It answers with the ids: `cancelled`, `cancelling` (they stop before
their next step), and `refused`, with why, where this role may not. Runs that
begin afterwards are begun as ever: [pause](#pausing) the workflow first if none should.

## Pausing

`POST /runs/{id}/pause` and `POST /runs/{id}/resume` with `{as, reason}` hold one
run and let it go on ([Pausing](ch15-01-runs.md#pausing-leash-pause-and-leash-resume)).
`POST /pause` and `POST /resume` do so for every run of the program, or of one
workflow: `{as, reason, workflow}`.

```bash
curl -H "Authorization: Bearer s3cret" -X POST localhost:7700/pause \
  -d '{"as": "owner", "reason": "the price list is wrong"}'
```

The answer, and that of `GET /pause`, is what is paused: `{"paused": [{"of":
"program", "by": "owner", "reason": "the price list is wrong", "at":
1797999598774}]}`. The server goes on taking runs, signals, webhooks and answers,
and plays them once it is resumed. `/pause` on a server of a
[workspace](ch13-02-workspaces.md) holds every member.

`POST /runs/{id}/tell` with `{as, text, step, who}` says something to the agents at
work in a run, which read it before their next turn
([Telling an agent something](ch15-01-runs.md#telling-an-agent-something-leash-tell)).
It is `409` when none is at work.

## Going back

`GET /runs/{id}/history?as=role` lists the points of a run worth going back to, and `POST
/runs/{id}/fork` begins a new run from one of them, as [`leash
fork`](ch15-01-runs.md#going-back-history-fork-and-trace) does:

```bash
curl -H "Authorization: Bearer s3cret" -X POST localhost:7700/runs/r1a2a2fde049000390d/fork \
  -d '{"before": "ok", "set": {"cents": 2000}, "as": "owner"}'
```

```text
{"id":"r1a2a2fde839001390d","from":"r1a2a2fde049000390d","workflow":"main","kept":3,"dropped":6,"changed":[{"step":"cents","was":4500}],"again":[]}
```

The new run is played at once, and the old one stays as it was. Whoever may run the workflow
may go back in a run of it. Changing something on the way takes a role that decides in it:

```text
{"error":"role `support` may not go back in a run of `main` with something changed: that is for owner"}
```

`{"failed": true, "as": "owner"}` [goes on from what failed](ch15-01-runs.md#going-on-from-what-failed---failed):
no step is named, all that ended is kept, and `again` in the answer names the steps that are tried again.

`{"before": "ok", "instead": true, "as": "owner"}` [redoes the step in the place of the old run](ch15-01-runs.md#the-same-case-again---instead),
which ends. The answer comes once what came after the point has been put right, and `not_undone` lists what could not be. It takes a role that may
stop the run too. A `503` says that it is still at it: ask again, and it goes on where it was. A run that has ended is a `409`.

## Who holds what: `/locks`

A program whose runs [take turns](ch12-04-locks.md) has one more thing to
watch: a run that waits because another holds its lock. Here is one, served:

*Listing 15-3a: a credit that a person approves (credit/main.leash)*

```leash
use roles { owner }

lock account(id: Text)

workflow credit(id: Text, cents: Int) -> Text {
  let ref = uuid()
  hold account(id) {
    ask owner -> ok: Approval { label: "Credit this account?"  show: cents }
    say "{cents} cents to {id}"
  }
  return ref
}
```

Two runs are begun for account `A-17`. The first asks its owner; the second
waits for the first. `GET /locks` is `leash locks` over HTTP:

```bash
curl -H "Authorization: Bearer s3cret" localhost:7700/locks
```

```text
{"locks":[{"lock":"account(\"A-17\")","held":[{"run":"1a29b74827a-181d-0","by":"credit","shared":false,"since":"2026-12-22T01:53:53Z"}],"waiting":[{"run":"1a29b748726-181d-1","by":"credit","since":"2026-12-22T01:53:54Z"}]}]}
```

`run` is the id the run gives itself, which `GET /runs/{id}` reads as well as
the one `POST /runs` answered. The run that waits is `waiting`, and
`waits_lock` in it says for which lock, who holds it, and until when it waits
(an hour, or what its `within` says).

The program asks its question *inside* the `hold`, so the second run waits for
as long as the owner takes. That is a mistake the compiler does not see: move
the `ask` above the `hold`, and only the credit itself is done one at a time.

When the run that holds a lock will never go on, a person lets go of it:

```bash
curl -H "Authorization: Bearer s3cret" -X POST \
  localhost:7700/locks/account/release -d '{"key": ["A-17"]}'
```

```text
{"lock":"account(\"A-17\")","released":1,"runs":["1a29b74827a-181d-0"]}
```

The run that waited goes on. Look first at what the other had done: one that is
only slow is then inside its block with somebody else. A lock with no key takes
no body.

A [lock of the workspace](ch12-04-locks.md#held-by-several-programs) is in the
list of every member that uses it, as `finance::account("A-17")`, with the
member of each run before its id (`finance/1a29b74827a-181d-0`). Any of them can
let go of it, by the same address.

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
  HTTP/1.1 503 Service Unavailable
  {"status":"starting","waiting_for":["care: transport"]}
  ```

  Once the server is told to stop, `/ready` answers 503
  `{"status":"draining"}` while `/health` still answers 200
  ([In production](#in-production)).

`leash deploy` wires these as the probes of each container
([Containers and `deploy.toml`](ch16-01-deploy.md)).

## Traces

```bash
leash serve . --trace http://collector:4318 --service support-desk
```

Every run is sent to an OpenTelemetry collector (Jaeger, Grafana Tempo,
Logfire, Datadog, Langfuse...) while it goes on: each workflow, task, model
turn, tool call and question is a span, sent once, some seconds after it ends.
A collector that is down is sent what it missed when it is back, and no run
waits for it. `OTEL_EXPORTER_OTLP_HEADERS="authorization=Bearer ..."` adds what
the collector asks for.

- **Several collectors.** Each `--trace URL` is one more: `--trace http://collector:4318 --trace https://langfuse.example.com/api/public/otel`. Each is sent
  the whole. The second reads its headers from `OTEL_EXPORTER_OTLP_HEADERS_2`, the third from `…_3`, so that no collector is shown the key of another.
- **What was said is not sent** unless you ask: `--trace-words yes` adds what
  the models and the tools were given, what they answered, and the reason of
  each failure. That is your customers' text, going to another system. What a
  policy masks before a model is masked in the trace (`[email]`), and of an agent
  of `record: result` there is only what it handed in. Each workflow and task also has what it was given and what it gave, and the run says
  what every step has given so far each time it stops to wait (`leash.state`); there, long texts and lists are cut. Without the words, a failure is told
  by its kind, status and code (`capability, status 404`), and a question about
  a call by the name of the tool.
- **A task that nobody outside should know of** says `trace: no`: neither it, nor its model turns, nor the tools it called are in
  the trace. They are in the journal, which stays with you.
- **A call from your own service joins its trace.** Where a request has a
  `traceparent` header, as an instrumented client sends it, the run it begins
  is shown under the call.
- A run that waits for a person shows what it did before; the question's span
  comes with the answer, and is as long as the person took.

### What begins and happens, as it does

A span is sent when its step has ended, so a collector does not see what is still under way. Add `--trace-events yes`:

```bash
leash serve . --trace http://collector:4318 --trace-events yes
```

The same collector is then sent log records too, within about two seconds of what they tell. Each says which span it is of, so the
collector shows them together:

| Record | When | What it has |
|---|---|---|
| `leash.span.started` | a run, a workflow, a task, an attempt, a tool call, a question or a wait begins | what is known of it then, and the span above it (`leash.span.parent`) |
| `leash.branch`, `leash.ensure.failed`, `leash.notify`... | something happens in a step | which branch was taken, which check refused |
| `leash.span.ended` | it is over | all that its span has, and how long it took (`leash.span.ms`); its severity is `ERROR` if it failed |

- A model's turn is told as the model is asked, and again when it has answered or failed. A call that hangs is a `chat` that has begun and not ended.
- Each record is sent once, and has an id of its own (`leash.event.id`).
- Many places that take spans take no log records. They answer `404`, the server's log says so, and the spans go on as before.
- `leash run` takes it as well, and `leash trace run.jsonl --trace-events yes` writes all the records of a run that is over.
- `--trace-events pieces` tells all of this and one record more, `leash.piece`, for each piece of an answer as the model writes it: which one it is, its kind and
  how many characters it has. Its words (`leash.piece.text`) go only if you also say `--trace-words yes`. No check has read them yet. The words are left out in
  a program whose `policy` masks personal data, because half an address cannot be told from a word. A page of your own reads an answer
  [as it is written](#the-answer-as-it-is-written-streams), without a trace.

**A service of your own that must know when a step begins** can be told by the program. A hook sends each event as it happens, with its `kind`, `path` and `data`,
to an address of yours:

```leash
use roles { owner }
agent writer { provider: anthropic  model: "claude-haiku-5-5" }

handlers watcher {
  url: "https://watch.example/steps"
  use: [begun]
}

main() -> Text {
  access { run: [owner]  decide: [owner] }
  on event task.started { call begun }
  on event ask.waiting { call begun }
  task plan -> plan: Text { by: writer  goal: "Plan the week."  ensure plan.words <= 80 }
  ask owner -> ok: Bool { label: "Good?" }
  return plan
}
```

`task.started` is sent before the model is asked. The data has what the task was asked, so send it only where that may go. For one run,
`GET /runs/{id}/events` is the [live feed](#following-a-run) of all its events.

## Every route

| Route | What it does |
|---|---|
| `GET /workflows` | what the program can start, and its roles |
| `GET /schedules` | the scheduled workflows and when each begins next |
| `GET /listeners` | the workflows that begin when work is ready (`on ready`): each queue, whether work is ready now, how many runs begun for it failed in a row, and until when it is held back after them; `changes`: the workflows that begin [when something changes](ch12-03-notes.md#something-changed-when-and-on-change) |
| `GET /team` | the team's goal, figures, targets, spending and runs |
| `POST /signals` | `{signal, value, as}`: begins what listens, wakes what waits |
| `GET /runs?as=role&state=&last=` | the runs this role may watch: in one state, or the last so many |
| `POST /runs` | `{workflow, inputs, context, as}`: begins a run, answers its id |
| `GET /runs/{id}?as=role&values=` | the state, every step, the open questions, the cost; with `values=yes`, what it was given and what each task, call, question, signal and follow gave |
| `GET /runs/{id}/events?as=role` | the live feed (server-sent events) |
| `POST /runs/{id}/answers` | `{ask, answer, value, reason, edits, as, who, always, when}`; `answer` may be what a person [does with a question](ch11-08-people.md#in-whose-hands-it-is) besides answering it: `claim`, `begin`, `pass` and `share` (with `to`), `release`, `note` (with `note`), `draft` (with `value`), `suspend`, `resume`; `fresh` drops the draft; `then` asks for [the next piece](ch11-08-people.md#one-piece-after-another), `next` in the reply |
| `POST /runs/{id}/cancel` | `{as, reason, spawned}`; `DELETE /runs/{id}` does the same |
| `POST /runs/cancel` | `{workflow, as, reason, spawned}`: every run of a workflow that has not ended |
| `POST /runs/{id}/pause`, `/resume` | `{as, reason}`: the run does nothing new until it is resumed |
| `POST /pause`, `POST /resume` | `{as, reason, workflow}`: every run of a workflow, or of the program |
| `GET /pause` | what is paused: by whom, why, since when |
| `POST /runs/{id}/tell` | `{as, text, step, who}`: says something to the agents at work in it |
| `GET /runs/{id}/history?as=role` | the points of the run worth going back to |
| `POST /runs/{id}/fork` | `{before or at, set, as}`: a new run from that point; `{failed: true, as}`: one that goes on from what failed; `instead: true`: in the place of this one, which ends |
| `POST /runs/{id}/migrate` | `{as, dry_run}`: carries a parked run to the newest version |
| `GET /worklist?as=&who=` | [what waits for a person](ch11-08-people.md#what-waits-for-me): the open questions of every run, the items of the queues people work; `workflow`, `run`, `step`, `queue`, `state`, `where`, `sort` and `limit` too |
| `POST /worklist/next` | `{as, who}`, and the same words: the first of them that nobody has, theirs from now on, and begun with `begin: true` |
| `GET /worklist/away`, `POST /worklist/away` `{name, until or for, cover, fresh, as, who}`, `POST /worklist/back` `{name, as, who}` | [who is away](ch11-08-people.md#somebody-is-away), and that somebody is, or is back: what they have in hand goes on |
| `GET /carried`, `/carried/{queue}?state=`, `/carried/figures` | the queues, the items of one, the [work figures](ch12-03-notes.md#work-figures-figures) |
| `POST /carried/{queue}`, `/carried/{queue}/{id}/take`, `/begin`, `/pass`, `/share`, `/note`, `/draft`, `/suspend`, `/resume`, `/release`, `/ready`, `/close` | [hands on a queue](ch12-03-notes.md#hands-on-the-queue): `{as, who}`, and `to`, `note`, `value`, `fresh`, `evidence`, `reason`, `outcome` (`done` or `blocked`), `then`; `DELETE` drops |
| `GET /notes/{workflow}`, `PUT /notes/{workflow}/{name}` `{"value": …}`, `DELETE /notes/{workflow}[/{name}]` | the [notes](ch12-03-notes.md) of a workflow |
| `GET /memory`, `GET`, `DELETE /memory/{name}/{subject}` | what a [memory](ch12-01-memory.md) holds of somebody |
| `GET /once`, `DELETE /once/{tool}[/{value}]` | what is done [once by](ch08-01-declaring.md#done-once-across-attempts-and-across-runs) an input |
| `GET /accounts`, `POST /accounts/{tools}` `{"for", "minutes"}`, `DELETE /accounts/{tools}/{person}` | who signed in to which service [on their own account](ch08-06-accounts.md); a link for one to do so; and taken away, here and at the service |
| `/connect/{ticket}`, `/connected` | where a person signs in to a service, and where they come back to (or the [`redirect`](ch08-06-accounts.md#what-the-service-has-to-know) of the sign-in) |
| `GET /follows` | the [watches](ch11-03-watchers.md) under way |
| `GET /locks` | the locks held and waited for: by which run, since when |
| `POST /locks/{name}/release` | `{key}`: lets go of one whose run is gone |
| `GET /versions` | the versions kept, the runs on each, which can be pruned |
| `GET /rules`, `POST /rules/{name}` | the rules the owner can adjust |
| `GET /agents`, `PUT /agents` | what each agent is set to, and the settings of a machine or a tenant |
| `GET /shifts`, `PUT /shifts`, `POST /schedules/skip` | the hours of the [shifts](ch15-04-tenants.md), and a scheduled run that is to be left out |
| `GET /tenants`, `GET /tenants/{id}`, `PUT /tenants/{id}` | the tenants, their runs and quotas; one put in place |
| `/tenants/{id}/...` | any route above, for that tenant |
| `GET /transport` | for a member on NATS: what it publishes, hears, took and refused |
| `GET /view` | the page to look at runs, with `--view yes` |
| `POST /<path>` | a [`webhook`](#what-another-service-says-webhook) or an [`expose`](#a-door-for-others-expose) of the program, held to its own key |
| `/<path>/runs/{id}`, and under it `/events`, `/answers`, `/cancel`, `/pass`, `/files/{name}` | a run begun through an `expose`, for whoever may see it |
| `GET /<path>/openapi.json`, `POST /<path>/a2a` | what an `expose` takes and gives, and the same door for [another agent](#an-agent-to-others-a2a) |
| `GET /org`, `GET /members`, `/members/{name}/...` | for an [organisation](ch13-02-workspaces.md) served whole: its programs, and any route of one of them |
| `GET /health`, `GET /ready` | the probes, without a token |
| `GET /metrics` | Prometheus metrics, with the token unless `--metrics open` |

## Tokens, and who can reach the server

The server keeps three doors shut by default:

- **Beyond this machine, a token is required.** `--host 0.0.0.0` with no
  `LEASH_TOKEN` does not start:

  ```text
  0.0.0.0:7743 is beyond this machine, and the server has no `LEASH_TOKEN`: anyone who can reach it could start runs and answer what they ask of people. Set `LEASH_TOKEN` (callers present it as a bearer token), or say it is meant with `--open yes`
  ```

  `--open yes` (or `LEASH_OPEN=yes`) says that is meant, on a network that
  is itself closed.
- **No page in a browser, but its own.** Without a token, a call that says it comes from
  a web page (an `Origin`, or a `Sec-Fetch-Site` of another site) is
  refused, as is one that reaches the server under a name that is not this
  machine's. A browser reaches `127.0.0.1` as easily as its owner does, so
  this is what keeps a web page from driving your runs. With `--view yes`
  the server's own page is let in, by an address and not by a name:
  `http://localhost:7700/view` or `http://10.0.0.5:7700/view`. Under a name
  of its own (`http://leash.example.com`), give the server a token.
- **HTTPS, if asked.** `--tls-cert cert.pem --tls-key key.pem` (or
  `LEASH_TLS_CERT` and `LEASH_TLS_KEY`) serves every route over TLS; without
  them the server speaks plain HTTP, and on the internet stands behind a
  proxy or an ingress that holds the certificate, the token travelling only
  inside.
- **A token per tenant.** `LEASH_TOKEN` is the operator's and opens every
  route. A tenant's own token, issued by the operator, opens that tenant's
  routes and no other's ([Tenants](ch15-04-tenants.md#a-token-for-each-tenant)).

The token is compared in constant time. To replace it without a moment
refused, start the server with the new one in `LEASH_TOKEN` and the old in
`LEASH_TOKEN_PREVIOUS`, move the callers, then remove the old. A request's
head must arrive within 10 seconds and its body within 60 more (408
otherwise); a body over 16 MiB, or 1 MiB at an endpoint, is a 413.

## In production

A server that runs for months, in a container, beside an application:

```bash
LEASH_TOKEN=s3cret leash serve . --host 0.0.0.0 --runs /runs \
  --max-runs 8 --max-connections 1024 --drain-timeout 25 --log json \
  --keep-alive 5 --rate-limit 50/s
```

- **Stopping.** `SIGTERM` (what Kubernetes and `docker stop` send) or
  `SIGINT` (Ctrl-C; on Windows Ctrl-Break too) drains the server: `/ready` turns 503, every call that would
  begin or change something is answered 503 with `Retry-After: 5`, reads
  are still answered, and the runs being walked are given
  `--drain-timeout` seconds (25 by default) to reach a question, a `wait` or
  their end. In the last third of it none begins another step, so that a call is not
  sent only to be cut. Then the process exits 0. A run that has more to do, or one
  accepted and still waiting for a place, is picked up from its journal at
  the next start. Where several servers share the folder, another begins it within
  a minute. A second signal stops it at once. On Windows, closing the window or shutting the
  machine down drains it too, for the few seconds that the system gives a program.
- **Crashes.** After a `kill -9` the next start resumes every run that was
  under way; a tool call that was sent and not answered is sent again under
  the same idempotency key. The same goes for a machine that
  [loses its power](ch15-01-runs.md#when-the-power-goes): what was answered with a 2xx is on the disk. What had no
  answer, send again as it was, under the same `Idempotency-Key` or the same `id` of the signal: it is done once.
- **A full disk.** What the server cannot write down, it does not do. A new run, a signal, an answer, a cancel gets a
  503 with `Retry-After: 30`, and can be sent again as it was; what only reads is still answered. The runs under way
  are [held](ch15-01-runs.md#when-the-disk-is-full) where they are, and go on by themselves within half a minute of
  there being room: nothing is to be started again. A `schedule` whose moment comes meanwhile begins its run then, if it is not
  too late for it. `GET /runs/{id}` says `held_up` and why. Watch
  `leash_runs{state="held"}` on `/metrics`: over 0, somebody has to make room.
- **Limits.** `--max-connections` (1024) connections at once; one more is
  answered 503 with `Retry-After: 1`. `--max-runs` runs walked at once.
- **Memory.** The program is held once, whatever the runs and the tenants; a
  run that waits or has ended holds nothing. What grows is the runs walked
  at one time: give `--max-runs` in production, since without it every run
  is walked at once. Leave room beside it for reading the program again, at
  the start and once for each earlier version runs are still on.
- **Connections kept open.** A connection answers request after request
  (HTTP/1.1 keep-alive), and waits at most `--keep-alive` seconds (5) for
  the next; it is closed after `--keep-alive-requests` (1000), when the
  caller says `Connection: close`, when the server stops, and while three
  quarters of `--max-connections` are taken. A feed keeps its connection
  to itself. A client with a pool of connections (`leash-client`, any
  `reqwest`, `curl` with several URLs) pays for one connection, not one a
  call.
- **Rate.** `--rate-limit 50/s` (or `600/min`): each caller of the owner's
  routes (its token and role, or its address) gets that many calls a
  second, `--rate-burst` at once; one more is 429 with `Retry-After`. Off
  by default; the probes, `/metrics` and the exposed workflows are not
  counted.
- **Request ids.** Every answer carries `x-request-id`, the caller's own if
  it sent one.
- **Metrics.** `GET /metrics`, in the Prometheus format: requests by method
  and status and their durations, connections, runs started, ended, by
  state, walking and queued, how long runs took, model turns, tokens and
  cost, tool calls and errors. It asks for the token; `--metrics open`
  serves it to anyone, `--metrics off` not at all. Your own numbers are
  there too: each `Int` or `Bool` metric of the `team` as `leash_figure{name="..."}`, and what
  the program counts itself:

  ```leash,fragment
  use tools { count }

  call count(name: "payments_refused_total", labels: Map { "reason": why }, describe: "Payments refused, by reason.") -> n: Int
  ```

  `describe` is what the page says of the counter. A label is a kind or a reason, not an id: each new one is a line more on the page.
- **Logs.** `--log json`: one JSON object a line (`ts`, `level`, `msg`),
  and one line for each request with its `request_id`, `status` and `ms`. A run that fails is a line
  too, in both forms (`run failed`): its id, the step and the [kind](ch10-02-kinds.md) of the failure. Why is on its journal.
  `--says yes`: what the runs `say` is written there too, each line with the id of its run, and why one failed.
- **A proxy, a certificate of your own.** Where the machine reaches the internet through a proxy, the engine reads
  `HTTPS_PROXY`, and `NO_PROXY` for the addresses it reaches without it; a variable that is empty names none. Where that proxy or a service signs with a certificate authority of your own,
  `SSL_CERT_FILE=/etc/ssl/company.pem` names a PEM file that holds it. That file takes the place of the machine's
  list: put both in it if the engine is to reach the web as well. For some hosts alone, or to show them a certificate of
  yours, write a [`tls` block](ch08-01-declaring.md#a-service-that-wants-a-certificate-tls) in the program.
- **Replicas.** Several servers may share one folder of runs: a run is
  walked by one of them at a time, whichever answers the call, and run ids,
  idempotency keys and endpoint ids are the same on all. A
  [lock](ch12-04-locks.md) held on one is held on all. Each counts its
  own `--max-runs` and metrics. See SPEC.md §12, "In production", for what
  the folder must be.
- **A server that dies.** The runs it was playing are taken up by those that are
  left, from where their journals end, each by one of them. A server looks for runs
  that others have begun every 30 seconds, and a process of its own machine that is
  gone is known to be at once: such a run stands still for half a minute at most
  (`LEASH_SWEEP_SECS=5` in the server's environment looks every five seconds). One of
  another machine cannot be asked: its mark is given up once it is 15 minutes old.
  Starting the server again takes its runs up at once.
- **On time.** A `wait`, the `timeout` of a question or a signal, a backup role:
  the server knows the moment each waiting run goes on at, and plays it then. A run
  that only waits costs it next to nothing.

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
  present; `open: yes` lets in anyone who can reach the address; `signed_in:` takes people
  who signed in elsewhere ([Callers who signed in](#callers-who-signed-in-signed_in)). One of the
  three must be said: a door nobody decided on is not opened.
- **`limit: 10 per hour`**: runs one caller (one address) may begin; over
  it, `429` with `Retry-After`.
- **`wait: 20s`**: how long a call may be held waiting for the run to move, if
  it asks to be: `?wait=20` in its address, or a header `Prefer: wait=20`. One
  that does not ask is answered at once, with a run that has only begun: `wait:` alone holds nobody.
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
named `leash.endpoint/1`. The [reference](appendix-01-reference.md#expose) lists its
routes, and [SPEC §10](https://github.com/nooticr/leash/blob/main/SPEC.md) every field and
every message of the socket.

A caller answers what a run asked its role at `POST /refunds/runs/{id}/answers`, as
the owner does at `/runs/{id}/answers`. Each question in the run's `asks` says which
asking of it this is (`"n": 0`, counting up each time the question is asked again),
and an answer that says it back (`{"ask": "1.2", "n": 0, "answer": "approve"}`) can
only ever answer that asking: sent late, after the run has asked again, it is a 409,
or `{"recorded":true,"again":true}` when it is the answer already recorded.

### Callers who signed in: `signed_in`

A `key` says that a caller knows a secret. It does not say who they are, and a workflow that reads "the
orders of this customer" has to know. If your application's people already sign in somewhere (Auth0, Entra ID, Okta,
Keycloak, Cognito, Google and the like), each has a token which that place signed. Let the endpoint take it:

*Listing 15-4b: a workflow that knows who is asking (orders/main.leash)*

```leash
use roles { owner, customer }

type Order { id: Text, what: Text, state: Text }

api shop {
  url: "https://api.shop.example/v1"
  key: SHOP_KEY
  tool orders_of(person: Text) -> List<Order> reads get "/people/{person}/orders" "The orders of one person."
}

agent clerk {
  provider: anthropic
  model:    "claude-haiku-5-5"
  key:      ANTHROPIC_API_KEY
  on fail { notify owner "The order desk did not answer"  abort }
}

workflow orders(question: Text, person: Text) -> Text {
  expose "/orders" as customer {
    signed_in: "https://login.shop.example" for "orders-api"
    claims:    { person: "sub" }
    limit:     30 per hour
    wait:      20s
  }
  access { run: [customer, owner]  decide: [owner] }

  call orders_of(person: person) -> theirs: List<Order>
  task answer -> text: Text {
    by:    clerk
    reads: [question, theirs]
    goal:  "Answer the question from their orders alone."
    ensure text.words <= 120 else "a short answer"
  }
  return text
}

test "the orders read are those of who asks" {
  run orders(question: "Where is my lamp?", person: "u-7") as customer
  tool orders_of when person == "u-7" returns [{ id: "A1", what: "lamp", state: "sent" }]
  task answer returns "Your lamp is on its way."
  expect result == "Your lamp is on its way."
}
```

- **`signed_in: ISSUER for AUDIENCE`** says where people sign in, and the name that place has for this
  program. Both are in the token (`iss` and `aud`): paste one into a decoder to see them. Either may be the name of a variable
  instead (`signed_in: LOGIN_URL for LOGIN_AUDIENCE`), so that a test server and the real one differ in their `.env` alone.
- **`claims: { person: "sub" }`** fills an input from the token. `sub` is who they are; `"email"`, `"scope"` or a claim of
  your own do as well, and `"realm_access.roles"` finds one inside another. Such an input is not the caller's to give: it is not on the card,
  and a call that gives it is refused. So the agent above can be talked into anything, and has still read one person's orders.
  `token: bearer` is the token itself, a `Secret`, to [ask the next service as the same person](ch08-07-given-keys.md#as-the-person-who-signed-in).
- **What a person began is theirs.** Another who learns the run's id is told there is no such run. `limit` counts for each
  person, and so does an `Idempotency-Key`. The journal has who began the run and who answered it, which is what
  [`not starter`](ch09-02-approvals.md) goes by.
- A token is read again at each call. One that has run out, is for another program or was signed by someone else is a `401` that says which. While the
  sign-in cannot be reached and its keys are not known, callers get a `503`: come back, not "you are wrong".
- **`introspect: { client: ORDERS_ID  secret: ORDERS_SECRET }`** has the place that gave the token asked about it. A signed token is good until it runs out, also when the person was
  signed out or dismissed a minute ago; and some places give tokens that say nothing themselves. With `introspect` both are settled there: a token that was taken back opens nothing any more. `client` and
  `secret` are what that place gave your program to ask with. An answer holds for 30 seconds, so that not every call waits for a second one; `keep: 0s` asks each time.

```bash
curl -X POST "localhost:7700/orders?wait=20" -H "Authorization: Bearer $THEIR_TOKEN" \
  -d '{"inputs": {"question": "Where is my lamp?"}}'
```

It works in a [`route`](#pages-and-calls-of-your-own-route) too, for A2A, and for an assistant: with `mcp: yes`, a client
that has no token is told where to send its person to sign in. Where you serve [tenants](ch15-04-tenants.md), add the claim that names
theirs (`… for "orders-api" tenant "org_id"`): a token then opens its own tenant and no other.

Your application, or the assistant, signs the person in, and what it sends here is the token. With no application at all, the engine's
own page does it: [A page people sign in to](#a-page-people-sign-in-to). And the *role* is the door's: all who come by `/orders` are a `customer`. Give staff a door of their own.
[SPEC §12](https://github.com/nooticr/leash/blob/main/SPEC.md#callers-who-signed-in-signed_in) has every rule.

### The answer as it is written: `streams`

An answer that takes twenty seconds to write is easier to wait for when it can be read on the way.
Name the tasks whose words a caller is sent while they are written:

*Listing 15-4a: a workflow whose answer is read as it is written (desk/main.leash)*

```leash
use roles { owner, client }

agent clerk {
  provider: local
  model:    hub::text::qwen_0_5b
  on fail { notify owner "The desk did not answer"  abort }
}

workflow desk(question: Text) -> Text {
  expose "/desk" as client {
    open:    yes
    limit:   30 per hour
    origins: ["https://app.example.com"]
    streams: [answer]
  }
  access { run: [client, owner]  decide: [owner] }

  task answer -> text: Text {
    by:    clerk
    reads: [question]
    goal:  "Answer the question in a short paragraph."
    ensure text.words <= 120 else "one short paragraph"
  }
  return text
}
```

A `POST` that asks for events begins the run and is answered with them:

```bash
curl -N -X POST localhost:7701/desk -H "Accept: text/event-stream" \
  -d '{"inputs": {"question": "Why are there two tides a day?"}}'
```

```text
event: started
data: {"type":"started","run":"e27dfb5c3-c35973f2153c50aabb5df70e46efe1cf","new":true}

id: 3
event: step
data: {"type":"step","step":"answer","state":"started"}

event: token
data: {"type":"token","step":"answer","path":"answer","attempt":1,"turn":0,"begins":true,"text":"The moon"}

event: token
data: {"type":"token","step":"answer","path":"answer","attempt":1,"turn":0,"begins":false,"text":" pulls the sea"}

...

id: 6
event: step
data: {"type":"step","step":"answer","state":"done","path":"answer","result":"The moon pulls the sea toward it, and the far side bulges too."}

id: 8
event: done
data: {"type":"done","result":"The moon pulls the sea toward it, and the far side bulges too."}
```

A page needs three rules to show them well:

1. **`token`**: add `text` to what you have for its `path`. When `begins` is `true`, drop what you had first.
2. **`taken_back`**: the checks refused that answer. Take it off the screen; another begins.
3. **`step` with `state: "done"`**: its `result` is the answer. Show that in place of the pieces.

The same feed has what the workflow shows and says. `show value` is `event: shown`, with the `value`; `say progress:
{ at: 2, of: 5 }` is `event: progress`, and a page listens for that name alone.

A task whose result is a record sends `partial` instead of `token`: the whole record, as far as it has come.

> **The checks have not read these words.** They read an answer once it is whole. If something must
> never be seen before it is checked, do not stream the task that writes it.

What the model thinks, the tools it calls and the tasks you did not name are not sent. `page: yes` (next) shows the
words by itself. A task of a workflow that this one runs is named with it: `streams: [helper.answer]`.

### A pass to one run

The key of an endpoint opens every run of it, so it stays on your server. A browser that is to follow one run is given a
**pass**: it opens that run, to look at, for a few minutes. Your server asks for it with the key:

```bash
curl -X POST localhost:7701/desk/runs/$RUN/pass -H "Authorization: Bearer $DESK_KEY" -d '{"minutes": 5}'
```

```text
{"pass":"leash-pass.1798102200.Zk3…","until":"2026-12-24T09:30:00Z","events":"/desk/runs/e27dfb5c3-…/events?pass=leash-pass.1798102200.Zk3…"}
```

The page opens `events` with an `EventSource`, which could send no key. Ten minutes if you say nothing, a day at most. A pass
answers no question, cancels nothing, and opens no other run.

The program can hand one out itself, to whoever begins the work at an address of yours:

*Listing 15-4c: begin the work, and give a pass to follow it (passes/main.leash)*

```leash
use roles { visitor, app }
use tools { pass }

type Begun { eventId: Text, pass: Text }

workflow desk(question: Text) -> Text {
  expose "/desk" as app { key: DESK_KEY }
  access { run: [app, visitor] }
  return "About {question}"
}

workflow begin(question: Text) -> Begun {
  route post "/begin" as visitor { open: yes  limit: 60 per hour }
  access { run: [app, visitor] }
  spawn desk(question: question) -> id
  call pass(run: id, at: "/desk", minutes: 5) -> p: Text
  return Begun { eventId: id, pass: p }
}
```

An endpoint shows its callers only the runs that they began there. A pass from the program opens this one all the same: the program answers
for it. It cannot be taken back, so give it few minutes.

## A page for people: `page`

Not every caller is a program. `page: yes` gives the endpoint a page: somebody opens its address
in a browser, fills a form, follows the run, answers what it asks and reads what it gives.
There is no page to write. It is drawn from the workflow:

*Listing 15-5: a workflow with a page (brief/main.leash)*

```leash
use roles { owner, client }

type Audience = "customers" | "colleagues" | "press"
type Brief { title: Text, body: Text }

agent writer {
  provider: local
  model:    hub::text::qwen_0_5b
  on fail { notify owner "The brief was not written"  abort }
}

workflow brief(
  /// What it is about, in a sentence or two
  topic: Text,
  audience: Audience = "customers",
  words: Int = 200,              /// how long, more or less
) -> Brief {
  label: "Write a brief"
  expose "/brief" as client {
    describe: "Asks you one question, then writes it"
    key:      BRIEF_KEY
    page:     yes
  }
  access { run: [client, owner]  decide: [client, owner] }

  ask client -> angle: Text { label: "What should they remember of it?" }
  say "Writing for {audience}"
  task write -> text: Brief {
    by:    writer
    reads: [topic, audience, words, angle]
    goal:  "Write the brief, so that the angle is what stays with the reader."
    ensure text.body.words <= words * 2 else "it is far longer than asked"
  }
  return text
}
```

```bash
BRIEF_KEY=k3y leash serve . --port 7703 --runs runs
```

At `http://localhost:7703/brief` a browser finds "Write a brief", with a box for the topic, a choice of
three audiences and a number that already says 200. The key is asked for first, since the endpoint
has one, and is forgotten when the tab is closed.

- **The form.** Each input has a box of its type, named after it (`research_topic`
  is "Research topic"), with its `///` comment beside it and its default filled in. Records,
  lists and enums have the boxes they need.
- **The run.** What it says (`say`), how it stands (`show`), and its questions to the caller's role,
  each with boxes for its answer. Loaded again, the page is at the same run.
- **When it fails**, the page gives the words after the `else` of the check, and the form as it was
  left. Write them for the person who reads them: "a depth from 1 to 5".
- **`/brief?topic=Spring%20menu`** opens the form with that box filled. A link never begins a run.

A program that calls the same address is given the card, as before: a browser says that it reads pages
(`Accept: text/html`). The page has no more rights than any caller. Its own calls are let in without an
`origins:` line; behind a domain name, start the server with
`LEASH_PUBLIC_URL=https://brief.example.com`, so that it knows its own page from another's.

It is made for one person who begins something and sees it through. When you want your own words, colours or
steps, write a page of your own over the same endpoint.

### A page to talk on: `page: chat`

With `page: chat` the page is a conversation. What the person writes begins a run, its answer stands under it, and
the box is there for the next:

*Listing 15-5f: a guide one can talk to (guide/main.leash)*

```leash
use roles { owner, visitor }

session talk by thread {
  window 20 turns
  keep 7d
}

agent guide {
  provider: anthropic
  model:    "claude-haiku-5-5"
  on fail { retry 1 then notify owner "The guide did not answer" then abort }
}

workflow visit(
  /// What you want to know of the town
  question: Text,
  thread: Text,
  language: Text = "English",
) -> Text {
  label: "Town guide"
  expose "/guide" as visitor {
    open: yes
    limit: 30 per hour
    page: chat {
      hello: "Good morning. What would you like to see?"
      try: ["Where to eat on a Sunday?", "A walk of two hours"]
    }
    streams: [reply]
  }
  access { run: [visitor, owner]  decide: [visitor, owner] }

  task reply -> answer: Text {
    by:        guide
    reads:     [talk(thread)]
    history:   talk
    remembers: talk(thread) { user: question, assistant: answer }
    prompt:    "{question}\n\nAnswer in {language}."
    ensure answer.words <= 200 else "at most two hundred words"
  }
  return answer
}
```

Each message is a run of its own, with its own limits, journal and cost. The page finds the inputs by what they are:

- **The message** goes to the first `Text` that must be given: here `question`.
- **`thread: Text`** is given the name of the conversation, the same for each of its messages and one that nobody can
  guess. It is the key of a `session`, which gives the agent what was said before.
- **A list of turns** (records of `user` and `assistant`, or of `role` and `text`) is given what was said and answered on
  the page so far, for a workflow that keeps nothing.
- **The other inputs** have their boxes above the message, those that may be left out under *More*, and hold for each message.

Between braces is what the page shows before the first message, all of it optional: `hello`, what it says first; `try`, up
to six messages one can send with a click; `placeholder`, what stands in the empty box. Its title is the workflow's
`label`, and the line under it what `describe` or the comment above the workflow says. The agent is told none of it.

`leash check` refuses `page: chat` on a workflow that has no such text, or nothing to tell it what was said before. Where each
message is to stand on its own, take `thread: Text` and read it nowhere: that says so. A
question of the run (`ask visitor`) is answered where it stands. A message that failed says why and goes back into the box, and is no part of what
the agent is told later. The conversation stays on the page until its tab is closed; *New conversation* begins another.

### A page people sign in to

A key is one word for everybody. For a tool of your own company, people have an account already, and the workflow
should know whose hand is on the mouse. Say where they sign in, as for any [caller who signed in](#callers-who-signed-in-signed_in),
and the page does the rest:

*Listing 15-5g: days off, each their own (leave/main.leash)*

```leash
use roles { owner, employee, manager }

workflow leave(
  person: Text,
  name: Text = "Somebody",
  days: Int,          /// how many, from 1 to 30
  from: Text,         /// the first of them
) -> Text {
  label: "Days off"
  expose "/leave" as employee {
    signed_in: LOGIN_URL for LEAVE_PAGE
    claims:    { person: "sub"  name: "name" }
    page: yes { secret: LEAVE_PAGE_SECRET  lasts: 4h }
  }
  access { run: [employee]  decide: [manager, owner] }
  ensure days >= 1 && days <= 30 else "from 1 to 30 days"
  ask manager -> booked: Approval {
    label: "Give them these days?"
    show:  { who: name, days: days, from: from }
  }
  return "{days} days from {from} are yours"
}

test "the manager reads who asks" {
  run leave(person: "u-7", name: "Ana", days: 3, from: "2 March") as employee
  answer booked with approve as manager
  expect result == "3 days from 2 March are yours"
}
```

Somebody who opens `/leave` finds a button, signs in at the place they know, and is back at the form, their name above it. The
form asks for the days and not for who they are: `person` and `name` come from the sign-in, and no page can change them.
A run is there for the person who began it and nobody else. A link to one (`/leave#…`) still leads to it after the sign-in.

The place where people sign in has to know the page. There, register an application for the web, and give it the address
that people come back to: `leash serve` prints it as it starts (`https://desk.example.com/leave/signed-in`). It gives you a name and a secret for it:

- **the name** is what `for` holds, in a variable or as it is. Where the endpoint is called by an application as well, whose tokens are for another
  name, the page says its own: `signed_in: LOGIN_URL for "leave-api"` and `page: yes { client: LEAVE_PAGE … }`;
- **`secret:`** names the variable that holds the secret. Leave it out where the place gave none;
- **`scopes: ["groups"]`** asks for more than who they are, where a claim that you read needs it;
- **`lasts:`** is how long they stay signed in, 8 hours if you do not say. Somebody who leaves the company is let in until it is over: keep it short where that matters.

`page: chat { … }` takes the same four. Behind a proxy, start the server with `LEASH_PUBLIC_URL=https://desk.example.com`: people come back to that address,
and the session's cookie is then sent over HTTPS alone. *Sign out* ends the session on the server. It does not sign anybody
out of their account. To sign everybody out, delete the folder `.signed-in` beside the runs.

## A chat page you have already: `ag_ui`

Some front ends are made to talk to any agent: they draw the conversation, the state beside it and the buttons,
and need an agent that speaks their protocol. For [AG-UI](https://docs.ag-ui.com), which CopilotKit and others
speak, that is one line:

*Listing 15-5e: a cook in a chat page (cook/main.leash)*

```leash
use roles { owner, guest }

type Who = "user" | "assistant"
type Turn { role: Who, text: Text }
type Dish { name: Text, serves: Int, steps: List<Text> }

agent cook {
  provider: local
  model:    hub::text::qwen_0_5b
  on fail { notify owner "The cook did not answer"  abort }
}

workflow chat(said: Text, before: List<Turn> = [], state: Dish? = none) -> Text {
  expose "/chat" as guest {
    open:    yes
    limit:   60 per hour
    origins: ["https://app.example.com"]
    ag_ui:   yes
    streams: answer
  }
  access { run: [guest, owner]  decide: [guest, owner] }
  shows Dish

  task plan -> dish: Dish {
    by:    cook
    reads: [state]
    goal:  "Write or change the recipe as asked: {said}"
    ensure dish.serves > 0
  }
  show dish

  ask guest -> keep: Approval { label: "Keep this recipe?"  show: dish }
  say kept: { name: dish.name }

  task answer -> words: Text {
    by:      cook
    history: before
    goal:    "Say in one sentence what changed: {said}"
    ensure words != ""
  }
  return words
}
```

The page is given the endpoint's address (`new HttpAgent({ url: "https://desk.example.com/chat" })`), and each part
of the program is a part of the page:

- **What the person writes** goes in `said`, the first `Text` input. What was said before goes in the input that is a list
  of turns, and what the page holds of the recipe in the one named `state`.
- **`show`** is the page's state. Each one takes the place of the one before.
- **`streams`** names the tasks whose words are the messages of the chat.
- **`say kept: …`** is an event of the page's own, with a value: draw what you like with it.
- **`ask`** is a question the page puts to the person. It is given the JSON Schema of the answer, so it can draw the
  buttons or the form. The run waits, as long as it takes, and goes on when the answer comes.

A page has **tools of its own** too: to change a colour, or read where the person is. Give an `ask` the name of the tool as
its `label`, and the page does it instead of asking the person:

```leash,fragment
ask guest -> done: Bool { label: "set_colour"  show: { colour: "green" } }
```

The program names the tools it asks for: a tool of the page that no `ask` names is passed over, and so is what the page
forwards (`forwardedProps`) under a name that is no input of the workflow.

An ordinary caller of `/chat` is answered as before. What the agent's own tools do is not sent.

## Pages and calls of your own: `route`

`expose` gives every workflow the same contract, and `page` draws the page for you. Sometimes the
address and the answer are not yours to choose: a form on your own site, a service that posts JSON
where you tell it to, a link in a letter. A `route` puts a workflow at a plain address of the web. The
request begins a run, and what the workflow returns is the answer:

*Listing 15-5b: a ticket desk of three addresses (tickets/main.leash)*

```leash
use roles { owner, visitor }

notes desk { tickets: Map<Text, Text> = {} }          // what each ticket is about, by its id
lock desk_book

// A page with a title. The title may be anybody's; what goes inside is HTML the program made.
fn page(title: Text, inside: Text) -> Text =
  "<!doctype html><title>{title.escape_html}</title><h1>{title.escape_html}</h1>{inside}"

workflow new_ticket() -> Text {
  route get "/tickets/new" as visitor { open: yes  reply: html }
  access { run: [visitor, owner]  decide: [owner] }
  return page("A new ticket",
    "<form method=post action=/tickets><textarea name=about></textarea><button>Send</button></form>")
}

workflow open_ticket(about: Text) -> HttpReply {
  route post "/tickets" as visitor { open: yes  reply: html  limit: 20 per hour }
  access { run: [visitor, owner]  decide: [owner] }
  ensure about != "" else "Say what it is about"
  let id = uuid()
  hold desk_book {
    note desk.tickets = desk.tickets.with(id, about)
  }
  return HttpReply { status: 303  body: ""  location: "/tickets/{id}" }
}

workflow show_ticket(id: Text) -> HttpReply {
  route get "/tickets/{id}" as visitor { open: yes  reply: html }
  access { run: [visitor, owner]  decide: [owner] }
  let about = desk.tickets.get(id)
  if !about.exists {
    return HttpReply { status: 404  body: page("No such ticket", "") }
  }
  return HttpReply { status: 200  body: page("Your ticket", about.to_html) }
}

test "a ticket nobody opened is not found" {
  run show_ticket(id: "x") as visitor
  expect result.status == 404
}
```

```bash
leash serve tickets --port 7703 --runs runs
curl -i localhost:7703/tickets -d 'about=The **lamp** came broken'
```

```text
HTTP/1.1 303 See Other
location: /tickets/01a2a50e-60c8-7291-9642-8d98ff63da69
```

```bash
curl localhost:7703/tickets/01a2a50e-60c8-7291-9642-8d98ff63da69
```

```text
<!doctype html><title>Your ticket</title><h1>Your ticket</h1><p>The <strong>lamp</strong> came broken</p>
```

**Where it is.** `route get "/tickets/{id}" as visitor`: the method (`get`, `post`, `put`, `patch` or
`delete`), the path, and the role its callers act as. `{id}` is the workflow's input of that name, one
whole part of the path. Where two routes fit, the one with a word there goes first: `/tickets/new` is
never the ticket `new`. As with `expose`, a route says who may call it, `open: yes` or `key: VARIABLE`,
and may say `limit:`, `origins:` and `wait:`.

**What it is given.** The inputs that are not in the path are taken from the address
(`?lang=fr`) or from the body: a form as a browser sends it, with files or without, or a JSON object, whatever the request calls it. Each is read as
the type of its input, so `count=four` for an `Int` is a 400 that says so, and no run is begun. A field
the workflow has no input for is passed over: links come with `utm_source`, forms with the name of
their button. Where the whole body is one value, say which input takes it: `body: payment`. What
only a header of the request says is read from it: `headers: { browser: "User-Agent" }` gives the input `browser`
(it is what the caller wrote, and no proof of who they are). An
input of type `Json` takes any JSON, a `Text` takes the body as it was sent, and a record takes the fields it has. An input that is
a file (`photo: Image`) takes the file of a form (`<input type=file name=photo>` in a `<form enctype=multipart/form-data>`), as
[below](#files-sent-and-given).

**What it answers.** `reply: json` (when nothing is said), `html` or `text` says how the result is
sent. That is a 200. To say more, return a `HttpReply`, a type every program with a route has:

```leash,fragment
HttpReply { status: 303  body: ""  location: "/tickets/{id}" }
HttpReply { status: 200  body: table  type: "text/csv" }
HttpReply { status: 200  body: text  type: "text/csv"  headers: Map { "content-disposition": "attachment; filename=\\"may.csv\\"" } }
```

Of `headers`, those that speak of the answer itself are sent: `etag`, `last-modified`, `expires`, `vary`, `allow`,
`link`, `retry-after`, `content-disposition` and `content-language`. The others are the server's own to say, and are
left out.

Under `reply: json`, a `body` that is JSON already is sent as it is (`body: { ok: true }.to_json`); any
other text is sent as a JSON text.

A `location` is a path of this server, or an `https` address whose host is in the policy's `egress
allow`: a stranger who chooses part of an address cannot send your visitors elsewhere.

| The answer | When |
|---|---|
| 200, or the `HttpReply`'s own status | the run is done |
| 400 | an input is missing, or not of its type: no run was begun |
| 401, 403 | the key is missing or wrong; the page that asks is of another site |
| 404, 405 | nothing is there; it is asked with another method |
| 429 | over the `limit` |
| 500 | the run failed. It says the words after the `else` of the check that failed, or of its `fail`, and nothing else |
| the `status` of its `fail` | the run failed by a failure the program made: `fail Failure { kind: "validation", reason: "the name is taken", status: 409 }` answers 409, with those words |
| 202 | the run is not done after `wait` (20 seconds, unless it says otherwise): `{"state": "accepted"}`, and it goes on |

What a visitor may get wrong is worth an answer of its own: return a 400 with your words, and keep
`ensure` for what should not happen.

### An answer that comes as it is written

A person who waits for a long answer would rather read it as it comes. `streams` names the tasks whose words the caller is
sent while a model writes them:

*Listing 15-5d: a chat at an address of your own (chat/main.leash)*

```leash
use roles { owner, visitor }

agent clerk { provider: anthropic  model: "claude-haiku-5-5" }

workflow chat(question: Text) -> Text {
  route post "/api/chat" as visitor {
    open:    yes
    limit:   20 per minute
    origins: ["https://app.example.com"]
    streams: answer
    reply:   text
  }
  agent: clerk
  task answer -> a: Text {
    goal: "Answer: {question}"
    ensure a.words <= 300
  }
  return a
}

test "it answers" {
  run chat(question: "Are you open on Sunday?") as visitor
  task answer returns "Yes, from ten to four."
  expect result == "Yes, from ten to four."
}
```

With `reply: text` the body is the words themselves, piece by piece. A page reads it with nothing but the browser's own:

```js,fragment
const r = await fetch("/api/chat", { method: "POST", body: JSON.stringify({ question }) });
const words = r.body.pipeThrough(new TextDecoderStream()).getReader();
for (let p; !(p = await words.read()).done; ) out.textContent += p.value;
```

What was sent cannot be taken back. Where a check refuses an answer that has begun, or the run fails, the body **breaks off
without its end**: the last `read()` above throws, and the page can say so and ask again. It never takes half an
answer for a whole one. To show the second try in place of the first, leave `reply` out: the caller is
then sent [events](#the-answer-as-it-is-written-streams), `taken_back` among them, at this same address.

A run that wrote nothing that could be sent (it returned before it asked a model) is answered as by any other route. A page (`reply: html`) is sent whole.

### Writing HTML safely

What goes into a page may be anybody's text, a model's included. Two methods write it so that it cannot become part of the page:

- **`text.escape_html`** shows the text as it is: `<b>` is four characters on the page.
- **`text.to_html`** reads it as Markdown, which is what models write, and gives headings, lists,
  tables, quotes, code and links. HTML written in it is shown, not used. A link goes to the web, to a mail
  address or to a place of the same site; a picture becomes a link to it, since a picture that loads tells whoever
  holds it that the page was opened.

As a second guard, every page is sent with a rule browsers keep (`content-security-policy`): no script written in it runs,
whatever it holds.

A script of yours is a file beside the program, that the route names. *Listing 15-5c: a page with a script
(chat/main.leash)*

```leash,fragment
import "chat.js" as chat_js

workflow chat_page() -> Text {
  route get "/" as visitor { open: yes  reply: html  scripts: [chat_js] }
  access { run: [visitor]  decide: [owner] }
  return "<!doctype html><title>Ask</title><form id=ask><input name=q></form><ul id=said></ul>"
}
```

It is put at the end of the page, and the browser runs that text and no other. It may call this server and nowhere else: a
route of yours with `fetch("/ask", …)`, or an [`expose`](#a-door-for-others-expose) whose answer it shows [as it is
written](#the-answer-as-it-is-written-streams). `leash analyze` says where a page has a `<script>` that would never run.

### What to know of routes

- `route get "/"` is the front page. A path begins with none of the words the server
  answers under itself (`/runs`, `/health`, `/pause`...): `leash check` names the one in the way.
- Every request is a run, with its journal: also a `get`. `policy { keep journals last 1000 }` keeps the
  newest thousand finished runs of each workflow, and deletes the others within the hour.
- A `get` may be asked again by a browser, a proxy or a search engine. Let it read, and do in a `post`
  what changes something.
- A call with an `Idempotency-Key` header, sent twice, is one run with one answer.
- The body is at most 1 MB, or 16 MB where an input is a file.
- An answer is sent once it is whole, or as it is written where the route says [`streams:`](#an-answer-that-comes-as-it-is-written).
- A test plays the workflow (`run show_ticket(id: "x")`), not the address.

## Files, sent and given

A path is no use to a caller: it names a file on your server. So where an input is an `Image`, a
`Document` or a `File`, the caller **sends** the file, and what the run makes is fetched back:

*Listing 15-5a: a workflow that takes a photo (receipts/main.leash)*

```leash
use roles { owner, employee }

type Receipt { shop: Text, total: Money, day: Text }

agent reader {
  provider: anthropic
  model:    "claude-haiku-5-5"
  on fail { notify owner "A receipt could not be read"  abort }
}

workflow receipt(
  /// A photo of the whole receipt, flat and in focus
  photo: Image,
) -> Receipt {
  label: "Send a receipt"
  expose "/receipts" as employee { key: RECEIPTS_KEY  page: yes }
  access { run: [employee, owner]  decide: [employee, owner] }

  task read -> found: Receipt {
    by:    reader
    reads: [photo]
    goal:  "Read the shop, the total with its currency, and the day."
    ensure found.total.is_positive else "no total could be read: take the photo again, closer"
    ensure found.day.is_date
    ensure found.shop.words <= 8
  }
  ask employee -> right: Approval { label: "Is this right?"  show: { photo: photo, found: found } }
  return found
}

test "a receipt is read, and whoever sent it says it is right" {
  run receipt(photo: "receipt.jpg") as employee
  task read returns Receipt { shop: "Bakery", total: 12.40 EUR, day: "2026-05-02" }
  answer right with approve
  expect result.total == 12.40 EUR
}
```

```bash
RECEIPTS_KEY=k3y leash serve . --port 7704 --runs runs
```

On its page, `http://localhost:7704/receipts`, the photo is chosen in a box and shown again beside the
question. Over HTTP, a file is its name and its bytes in base64:

```bash
curl -s "localhost:7704/receipts?wait=20" -H "Authorization: Bearer k3y" \
  -d "{\"inputs\": {\"photo\": {\"name\": \"receipt.png\", \"data\": \"$(base64 -w0 receipt.png)\"}}}"
```

```text
{"id":"e7f0a8bc6-…","state":"waiting","asks":[{"ask":"1.2","n":0,"message":"Is this right?","choices":["approve","reject"],
 "context":{"show":{"photo":"/receipts/runs/e7f0a8bc6-…/files/receipt-e4047d147308ee7a.png","found":{"shop":"Bakery","total":{"money":"12.40","currency":"EUR"},"day":"2026-05-02"}}}}],
 "said":[],"usage":{"model_turns":1,"input_tokens":1840,"output_tokens":71},
 "files":[{"name":"receipt-e4047d147308ee7a.png","href":"/receipts/runs/e7f0a8bc6-…/files/receipt-e4047d147308ee7a.png"}]}
```

- **What was sent** is kept in `out/files/` beside the program, which has its path as it would have any
  other. Its first bytes must be of the kind the input asks for; 11 MB at most. An `https://` address does
  as well.
- **What a run gives** is in `files`, each with the address it is fetched at, with the same key.
- **A path is refused**, whether or not there is such a file:

```bash
curl -s localhost:7704/receipts -H "Authorization: Bearer k3y" -d '{"inputs": {"photo": "/etc/passwd"}}'
```

```text
{"error":"`photo`: a file is sent, not named: {\"name\": \"report.pdf\", \"data\": \"<its bytes, in base64>\"}, or its https:// address"}
```

Only what the engine made goes back by itself: what was sent, what a model drew, what a tool answered as a
file. When your own tools write a report in `reports/`, say that it may leave: `expose "/report" as client
{ key: REPORT_KEY  files: "reports" }`. Without that line the result still says where the file is, and nobody
can fetch it. An agent may have been led by what it read to name another file, so the program says which
folders are for callers.

A server reads no file outside the program's folder because some text names it. When it should, say so
when it starts: `LEASH_FILES=/srv/plans leash serve .`.

## An agent to others: `a2a`

An assistant built with another framework does not know Leash's contract. It
may know [Agent2Agent](https://a2a-protocol.org) (A2A), the open protocol by
which agents find and call one another. One line in the `expose` makes the
workflow such an agent:

*Listing 15-6: a workflow other agents can call (quotes/main.leash)*

```leash
use roles { owner, visitor }

type Quote { item: Text, total: Money }

workflow quote(item: Text, count: Int = 1) -> Quote {
  expose "/quote" as visitor {
    describe: "Prices a number of items"
    open:     yes
    limit:    60 per hour
    a2a:      yes
  }
  access { run: [visitor, owner]  decide: [owner] }

  let total = 7.00 EUR * count
  ask visitor -> ok: Approval { label: "Is this price fine?"  show: total }
  ensure total > 0 EUR
  return Quote { item: item, total: total }
}
```

```bash
leash serve . --port 7702 --runs runs
```

Its card is at `/quote/.well-known/agent-card.json`, and, since the server has
only this one, at `/.well-known/agent-card.json` too: that address is all
another agent needs. A message begins a run, and the run is a *task* of the
protocol:

```bash
curl -s localhost:7702/quote/a2a -H "A2A-Version: 1.0" -d '{
  "jsonrpc": "2.0", "id": 1, "method": "SendMessage",
  "params": {"message": {"messageId": "m-1", "role": "ROLE_USER",
    "parts": [{"data": {"item": "cup", "count": 3}}]}}}'
```

```text
{"jsonrpc":"2.0","id":1,"result":{"task":{"id":"e168fda26-f917…","contextId":"e168fda26-f917…",
 "status":{"state":"TASK_STATE_INPUT_REQUIRED",…,"message":{…,"role":"ROLE_AGENT","parts":[
  {"text":"Is this price fine? (answer `approve` or `reject`)\n\n21.00 EUR",…},
  {"data":{"ask":"1.1","n":0,"choices":["approve","reject"],…},…}]}},…}}}
```

- **What it takes.** A data part holds the inputs by name. A text alone goes
  to the input named `goal`, or else to the first `Text` input that must be
  given: here, `"cup"` is one cup.
- **What it asks.** A question to the caller's role is `INPUT_REQUIRED`; a
  message that names the task (`"taskId"`) answers it with one of the words
  offered. "Sounds good" is not `approve`, and is refused: a yes is said, not
  guessed.
- **What it hands over.** `COMPLETED`, the task has one artifact, the result, and its files
  beside it. A list of tasks (`ListTasks`, for the holder of a key) gives the address of each
  file, and not the file.
- **What holds.** The key, the limit and the wait of the endpoint, and what a
  caller may see, are the same as above. The card itself is for anyone to
  read, even where there is a key, for it says that one is needed.
- Behind a proxy, `LEASH_PUBLIC_URL=https://agents.example.com` says the
  address the card gives.

Versions 1.0 and 0.3 of the protocol are spoken, over JSON-RPC, with streaming
(`SendStreamingMessage`) and files both ways; calls back (push notifications) are not.
The other way round, a task of yours handed to such an agent, is
[`provider: remote`](ch05-02-providers.md#an-agent-built-with-something-else).

## A tool for assistants: `mcp`

The assistant you talk to, or the editor you write in, may know neither. What
it knows is *tools*, given to it over the [Model Context
Protocol](https://modelcontextprotocol.io) (MCP). One line makes the workflow
such a tool:

*Listing 15-7: a workflow any assistant can call (quotes/main.leash)*

```leash
use roles { owner, visitor }

type Quote { item: Text, total: Money }

workflow quote(item: Text, count: Int = 1) -> Quote {
  expose "/quote" as visitor {
    describe: "Prices a number of items"
    key:      QUOTE_KEY
    limit:    60 per hour
    mcp:      yes
  }
  access { run: [visitor, owner]  decide: [owner] }

  let total = 7.00 EUR * count
  ask visitor -> ok: Approval { label: "Is this price fine?"  show: total }
  ensure total > 0 EUR
  return Quote { item: item, total: total }
}
```

```bash
QUOTE_KEY=k1 leash serve . --port 7702 --runs runs
```

All the tools of the program are at one address, `http://localhost:7702/mcp`.
That address, and the key as a bearer token, are what an assistant's settings
ask for. In [Claude Code](https://code.claude.com/docs/en/mcp), for one:

```bash
claude mcp add --transport http quotes http://localhost:7702/mcp --header "Authorization: Bearer k1"
```

What the assistant then sends, and what it is answered:

```bash
curl -s localhost:7702/mcp -H "Authorization: Bearer k1" -d '{
  "jsonrpc": "2.0", "id": 1, "method": "tools/call",
  "params": {"name": "quote", "arguments": {"item": "cup", "count": 3}}}'
```

```text
{"jsonrpc":"2.0","id":1,"result":{"content":[…],"structuredContent":{
  "id":"e168fda26-daae…","state":"waiting","asks":[{"ask":"1.1","n":0,
   "message":"Is this price fine?","choices":["approve","reject"],
   "context":{"show":{"money":"21.00","currency":"EUR"}}}]}}}
```

- **The answer is the result**, in `content`, once the run is `done`; the run itself, with its `state`, is in
  `structuredContent`. Where the workflow also spoke (`say`), showed something (`show`) or made files, `content` holds the whole run as JSON,
  so that an assistant which reads `content` alone misses nothing: leave these out of a workflow whose bare result is wanted there. A run that takes longer than the endpoint's `wait` goes on by itself, and the
  assistant is told to look at it again with `run_look`, a tool that is there
  beside yours, like `run_answer` and `run_cancel`.
- **What it asks goes to the person**, when their client can ask them: they are
  shown the question, the amount, and the words to choose from, and the model
  is not in between. A client that cannot do this gives the question to the
  model, with `run_answer` to answer it and the instruction to ask first.
- **Your user can start it themselves.** Each workflow is also a *prompt*: in a
  client that shows them, `/quote` asks for the item and the count and has the
  model call the tool with just that. In Claude Code it is `/quotes:quote`. A
  count that is no number is refused before any model is asked.
- **A run can be read again.** Each is a *resource*, at `leash://runs/` and its
  `id`, so a client can list the runs of its key and put the result of one into a
  conversation (`@quotes:leash://runs/…` in Claude Code). An endpoint that is
  `open` lists none: who has the `id` reads it.
- **What goes wrong** is told to the model in words: an input of the wrong type, a
  run that failed, a limit that is reached.
- **What holds.** The key, the limit and the wait, and what a caller may see, are
  the endpoint's. A caller is shown the tools that its key opens.

### On your own machine: `leash mcp`

An assistant on your own machine needs no server and no key. Give it a command
to start, and it speaks to that command directly:

```bash
claude mcp add quotes -- leash mcp /home/ana/quotes
```

Many assistants read the same thing from a settings file:

```json
{ "mcpServers": { "quotes": { "command": "leash", "args": ["mcp", "/home/ana/quotes"] } } }
```

Give the whole path of the program: the assistant may start the command from
anywhere. The program works in its own folder, where its `.env` is read and its
runs are kept, under `runs/`, so `leash status` and `leash serve . --view yes` show
them as they do any other. The tools, prompts and runs are the same as above. The
key is not asked for, since whoever starts the command could run the program; the
role, the limit and what a person must decide are as you wrote them.

If the assistant says that the tool did not start, its log has the reason: it is
what `leash mcp` printed, a program that is refused or a variable that is not set.

> **Note.** A model can be told to ask first, and may not. When a yes must be a
> person's, ask it of a role that is not the caller's: `ask owner`, answered
> at your own door.

### A client that asks for an SSE address

The first version of the protocol (2024-11-05) held a stream open for the
answers, and some clients still speak no other: their settings ask for an *SSE
endpoint*. Give them `/mcp/sse` on the same server, with the same key:

```text
http://localhost:7702/mcp/sse
```

They find the same tools there. Each such client keeps a connection open, and its
messages must reach the server that holds it: behind a balancer with several
servers, that takes one which sends a client always to the same. Give `/mcp` to
any client that takes it.

The versions of the protocol are found out by themselves, from 2024-11-05 to
2026-07-28, here and where your program calls [the tools of a
server](ch08-01-declaring.md#a-tool-server-tools).

The next section, [Versions and migration](ch15-03-versions.md), is what
happens to the runs in the `runs` folder when you serve a new version of the
program.
