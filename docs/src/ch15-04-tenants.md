# Tenants

The same program often works for many businesses. A support desk sold to a
hundred shops is one program, with one set of workflows, checks and tests,
but each shop has its own name, its own refund limit, its own customers, its
own owner to ask, its own runs. Each must never see another's, and one busy
shop must not hold the others back.

Each such client business is a **tenant**. A run belongs to exactly one
tenant, from its first line to its last, and everything the program keeps
(journals, notes, figures, memory, lessons, locks, questions, versions, the
owner's settings of rules, the windows of its limits) is that tenant's and no
other's. A program that says nothing of tenants serves one, called
`default`, and is exactly as the previous sections described.

This section turns the refund program into one that serves two shops.

## What the program must know of each client: `tenant`

*Listing 15-10: a refund desk for many shops (shops/main.leash)*

```leash,unplayed
use roles { owner, support }

tenant Shop {
  name:               Text
  refund_limit_cents: Int = 5000
}

quota {
  runs 120 per hour
  concurrent 3
  weight 1
}

workflow main(order: Text, cents: Int) -> Text {
  access { run: [support, owner]  decide: [owner] }
  notes { refunds: Int = 0 }

  if cents > tenant.refund_limit_cents {
    ask owner -> ok: Approval { label: "Above this shop's limit. Refund?"  show: order }
  }
  note refunds += 1
  return "{tenant.name}: {cents} cents refunded on {order}"
}

test "acme refunds up to its own limit without asking" {
  tenant acme
  run main(order: "A-1", cents: 6000) as support
  expect done
  expect result == "Atelier Acme: 6000 cents refunded on A-1"
  expect refunds == 1
}

test "bolt keeps the default limit, and the owner is asked" {
  tenant bolt
  run main(order: "B-1", cents: 6000) as support
  answer ok with approve
  expect done
}
```

```leash,fragment
tenant <Name> {
  <field>: <Type> [= <default>]
  ...
  [from tool <tool>]
}
```

`tenant Shop { ... }` declares the **profile**: what the program must know
of each client. It is a record type named `Shop`, and `tenant.field` reads
it anywhere a value can be read: in a workflow, a gate, a rule, a test.
Here the refund limit is no longer the program's: it is each shop's, with
5000 cents for a shop that says nothing.

The values are the operator's, not the program's. By default they are a
file for each tenant, `tenants/<id>.json`, beside the program:

```json
{ "name": "Atelier Acme", "refund_limit_cents": 8000 }
```

```json
{ "name": "Bolt Cycles" }
```

`LEASH_TENANTS` names another folder. With `from tool crm.client` in the
declaration, the profile is instead the answer of a tool of your
application, called with `{"tenant": id}`, so the settings can live in your
own database.

The profile is read once, as a run begins, held to the declaration (a
missing field with no default, an unknown field or a value of the wrong
type refuses the run, naming the tenant and the field), and written on the
run's first line. A run played again reads it from there and calls nothing,
so a profile changed in the middle of a run does not change that run.

`leash check` holds every `tenants/*.json` to the declaration:

```bash
leash check .
```

```text
ok: 1 workflow(s), 0 agent(s), 2 test(s) in 1 file(s)
  tenants: 2 profile(s) hold
```

and `leash tenants` lists and checks them:

```bash
leash tenants . list
leash tenants . check
```

```text
acme  runs 0  profile ok
bolt  runs 0  profile ok
default  runs 0  profile: none (the default tenant: runs that name no tenant)
```

```text
ok: tenant `acme`
ok: tenant `bolt`
```

### In a test

A program that declares `tenant` is tested for one. `tenant acme` plays the
test for `acme`, with its profile from `tenants/acme.json`; `tenant shop9 =
Shop { name: "Nine", refund_limit_cents: 100 }` writes a profile in the test
itself. A test that names no tenant fails, saying so.

```text
ok    acme refunds up to its own limit without asking  (6 events)
ok    bolt keeps the default limit, and the owner is asked  (9 events)
2 test(s), 0 failed
```

The same 6000 cents goes through alone for Acme, whose limit is 8000, and
asks Bolt's owner, whose limit is the default 5000.

### The tenant's day: `zone`

A field `zone: Text` of the profile is the tenant's time zone. Its runs read
`today`, the day the run began, there, in place of the program's own `zone`
(see [the day the run began](std/time.md#the-day-the-run-began-today-and-started)):

```leash
zone "Europe/Paris"

tenant Shop {
  name: Text
  zone: Text = ""        // empty: the program's zone
}

workflow stamp() -> Text {
  return today
}

test "in Tokyo it is already the second" {
  tenant tokyo = Shop { name: "Kissa", zone: "Asia/Tokyo" }
  clock "2027-01-01T15:30:00Z"
  run stamp()
  expect result == "2027-01-02"
}

test "a shop that names no zone has the program's" {
  tenant paris = Shop { name: "Atelier" }
  clock "2027-01-01T15:30:00Z"
  run stamp()
  expect result == "2027-01-01"
}
```

A profile whose `zone` is not a zone of the IANA database is refused like
any profile that does not hold: the run is not begun (``tenant `acme`: field
`zone`: `Europe/Pari` is not a time zone of the IANA database (did you mean
`Europe/Paris`?)…``), and `leash check` says the same of its file. The zone
is written on the run's first line with the profile, so changing it in the
middle of a run does not change that run's day.

## A folder for each tenant

`--tenant ID` says which client a run is for:

```bash
leash run . order=A-1 cents=6000 --as support --tenant acme --runs runs --journal a1.jsonl
```

```text
#1    1             main             run.started         main by support  plan 72837b8b5625…
#2    1             main             workflow.started    
#3    1             main             branch.taken        cents > tenant.refund_limit_cents  (else branch)
#4    1.2           note_refunds     note.written        refunds += 1 -> now 1 (version 1)
#5    1             main             workflow.done       
#6    1             main             run.done            Atelier Acme: 6000 cents refunded on A-1
-- done
"Atelier Acme: 6000 cents refunded on A-1"
```

```bash
leash run . order=B-1 cents=6000 --as support --tenant bolt --runs runs --journal b1.jsonl
```

```text
#1    1             main             run.started         main by support  plan 72837b8b5625…
#2    1             main             workflow.started    
#3    1             main             branch.taken        cents > tenant.refund_limit_cents  (then branch)
#4    1.1           ok               ask.waiting         owner: Above this shop's limit. Refund?  [approve | reject]
-- waiting for a human
   1.1  owner: Above this shop's limit. Refund?  [approve | reject]
```

Where the runs went:

```text
runs:
tenants

runs/tenants:
acme
bolt

runs/tenants/acme:
a1.jsonl
board.json
quota.starts

runs/tenants/bolt:
b1.jsonl
quota.starts
```

**Isolation is the folder.** A tenant's state is `<runs>/tenants/<id>/`:
its journals, its `board.json` (and `board.json.log`; notes, figures, memory, sessions, lessons,
locks, rule settings, the windows of its limits), its signals, its versions, its
quota counts. The engine finds all of it beside the journals, so the folder
is chosen once, from the id, where a run, a server or a command begins, and
nothing inside the engine ever builds a path from a tenant again. A program
has no word for a path or for another tenant: no step can name or read
another tenant's data. Acme's `refunds` note above counts Acme's refunds;
Bolt has its own. And `account("A-17")` held by a run of Acme's keeps none of
Bolt's runs waiting ([Locks](ch12-04-locks.md)).

The `default` tenant is the runs folder itself, so a folder of runs written
before tenants existed is the default tenant's, unchanged. A program that
declares a profile needs one for `default` too, or a run that names no
tenant is refused:

```text
tenant `default`: no profile: /path/to/shops/tenants/default.json: No such file or directory (os error 2) (the program declares `tenant Shop`: its values are in a file `tenants/default.json`, or served by a tool; a run that says no tenant is the default tenant's: `--tenant ID` says which client it is for)
```

(The path is shortened here.)

A tenant id is 1 to 63 characters of `a-z`, `0-9`, `-` and `_`, beginning
with a letter or a digit, checked wherever one enters (a flag, a header, a
path) before any path is made from it. A run's tenant is said once, on its
first line, and never changes: a journal resumed as another tenant, or found
in another tenant's folder, is not played.

### The commands, for one tenant

Every command that reads a folder of runs takes `--tenant ID`: `status`,
`audit`, `answer`, `cancel`, `versions`, `prune`, `emit`, `memory`, `notes`,
`rules`, `team`, `steps`, `scores` and the others. Without it, they read the
default tenant, whose runs do not include any other's.

```bash
leash status runs/tenants/bolt/b1.jsonl . --tenant bolt
```

```text
plan 72837b8b5625   run: waiting   4 event(s)
version: the newest
cost: 0 model turn(s), 0 tokens in, 0 out, 0 tool call(s), 0 attempt(s) refused, 0.0s busy
1              ● main  running
1.1              ⏸ ok  waiting
   1.1  owner: Above this shop's limit. Refund?  [approve | reject]
```

`leash tenants . show bolt --runs runs` shows one tenant: its folder, its
profile as read, its runs by state and the quota it has used:

```text
tenant bolt
  folder   runs/tenants/bolt
  profile  ok
    name: "Bolt Cycles"
    refund_limit_cents: 5000
  runs     1: 1 waiting
  quota    1 of 120 run(s) this hour
```

`--format json` gives the same as data:

```json
{
  "id": "bolt",
  "folder": "runs/tenants/bolt",
  "exists": true,
  "serving": false,
  "profile": {
    "ok": true,
    "values": {
      "name": "Bolt Cycles",
      "refund_limit_cents": 5000
    }
  },
  "runs": {
    "total": 1,
    "waiting": 1
  },
  "quota": [
    {
      "runs_per": "hour",
      "used": 1,
      "most": 120
    }
  ]
}
```

## Quotas and the fair queue

One server plays the runs of every tenant. Without limits, one tenant with a
burst of work would take all of it. `quota` says what one tenant may use:

```leash,fragment
quota {
  runs 120 per hour            // runs it may begin in a window: per hour, day, week, month, 30d
  runs 1000 per day
  concurrent 3                 // runs of it played at once; more wait their turn
  weight 2                     // its share in the fair queue (1 if unsaid)
  money "40.00" USD per day    // a limit of the policy, counted per tenant
}
```

A run begun over a window of the quota (`runs ... per ...`) is refused
before it exists: a `429` from the server, an error from `leash run`, a
failed `spawn` step. A run past `concurrent` is not refused by the server: it
is accepted, kept, and waits until one of the tenant's own runs ends, the
other tenants' runs going by it meanwhile. A burst (a dozen mails at once,
six hires) is played a few at a time, and the caller does not have to send it
again. A run parked until a person answers, a signal comes, a
[lock](ch12-04-locks.md) is free or a `wait` of more than five seconds is over is not
being played, and does not count. With `runs 2 per hour`, the third run of the hour for Acme:

```text
tenant `acme`: 2 run(s) begun this hour, and the quota is 2 (the window ends 2026-12-14 20:00 UTC)
```

A run somebody asked for is not made to wait behind the ones that began by
themselves. A run begun with `POST /runs`, a run just answered, and one begun by
a queue marked `ahead` (`on ready questions as owner ahead`) go before the
tenant's other waiting runs, and a full hour does not refuse them: they are
counted, and only a window of a day or longer refuses them. They never go before
another tenant's turn.

A scheduled run refused by a full hour is not lost: its moment stays due and
begins once the hour turns, on the next server if this one stops. When the day is
full it is missed: its run is on the tenant's list as failed, with the reason
`missed: ...`, and the server's log says so.

A run accepted before the tenant has its key is `starting` until the key comes
(`PUT /tenants/{id}`), then it begins. If it still cannot after a quarter of an
hour (`LEASH_BEGIN_WITHIN_SECS`), it ends as failed and says why.

`leash serve --max-runs N` plays at most N runs at once, over all tenants.
When there are fewer places than runs ready to play, the next place goes to
the tenant that has had the fewest for its weight, and within a tenant to
its oldest run. A tenant with a hundred runs waiting cannot keep another,
with one run waiting, behind them. Without `--max-runs`, the server plays
every run at once.

A plan that is sold with a bigger share says so in the profile. `weight
tenant.share` reads it there, from an `Int` of the profile (`share: Int = 1`),
each time a run is taken up: change `tenants/acme.json`, and the next run
counts by it. It is not read from a profile a tool serves.

The policy's windowed limits (`limit tool_call mail.send to 40 per hour`,
`limit money "2.00" USD per day`) are always counted on the tenant's board,
so they are per tenant already; `per tenant` may be written after them to
say so.

## On the server

`leash serve` takes no `--tenant`: it serves all of them. For each tenant
folder and profile file it finds, it does what it does for the default
tenant: resumes the runs under way, begins the schedules' runs, takes the
signals.

```bash
leash serve . --port 7745 --runs runs --max-runs 4
```

Every route of [Serving](ch15-02-serving.md) is also under
`/tenants/{id}`, answered over that tenant's folder alone; the header
`X-Leash-Tenant: id` says the same:

```bash
curl -X POST localhost:7745/tenants/acme/runs \
  -d '{"workflow": "main", "inputs": {"order": "A-2", "cents": 100}, "as": "support"}'
curl -X POST localhost:7745/runs -H "X-Leash-Tenant: bolt" \
  -d '{"workflow": "main", "inputs": {"order": "B-2", "cents": 100}, "as": "support"}'
```

```text
{"id":"r1a27613a72a000","workflow":"main","plan":"72837b8b56257d6c7ddc3d97e3ff7214685c1fce505ca2c67de38c21d2b09b3b"}
{"id":"r1a27613a73b000","workflow":"main","plan":"72837b8b56257d6c7ddc3d97e3ff7214685c1fce505ca2c67de38c21d2b09b3b"}
```

The routes with neither are the default tenant's, and show nothing of the
others': `GET /runs?as=owner` on this server answers `{"runs":[]}`, while
with `X-Leash-Tenant: bolt` it lists Bolt's two runs.

The server refuses what would mix tenants up or make one by accident:

| Call | Answer |
|---|---|
| a tenant with no valid profile begins a run (`/tenants/zed/runs`) | `422`, with the profile's error |
| a look at a tenant that does not exist (`GET /tenants/nobody`) | `404 {"error":"no tenant `nobody`"}`, and nothing is made |
| a path and a header naming two tenants | `400 {"error":"the path is for tenant `acme` and the header X-Leash-Tenant for `bolt`: one call, one tenant"}` |

`GET /tenants` lists the tenants and `GET /tenants/{id}` shows one, as
`leash tenants show --format json` does:

```text
{"id":"acme","folder":"runs/tenants/acme","exists":true,"serving":true,"profile":{"ok":true,"values":{"name":"Atelier Acme","refund_limit_cents":8000}},"runs":{"total":2,"done":2},"quota":[{"runs_per":"hour","used":2,"most":120}]}
```

An exposed workflow ([`expose`](ch15-02-serving.md#a-door-for-others-expose))
is reached under the tenant's path, and its key is the variable
`<KEY>__<TENANT>` (`REFUNDS_KEY__ACME`, the tenant in capitals, `-` as `_`).
A tenant with no such variable has no door the shared key opens, since a
caller of one tenant must not be able to name another's. `LEASH_TOKEN`, the
owner's, opens all of them.

## A token for each tenant

`LEASH_TOKEN` is the operator's: whoever holds it holds every tenant. A
tenant can be given a token of its own, which opens its routes and nothing
else:

```sh
curl -X POST -H "Authorization: Bearer $LEASH_TOKEN" localhost:7700/tenants/acme/tokens
# {"id":"3f9a0c1d2e4b","tenant":"acme","token":"lt1.acme.9c...","made":...}
leash tenants . token acme --runs runs          # the same, from the command line
```

The token is shown once; the server keeps its SHA-256 in
`runs/.access/acme.json`, outside the tenant's folder. With it, every
`/tenants/acme/...` route answers; `/tenants/bolt/...`, the default tenant's
routes, `GET /tenants`, `PUT /tenants/{id}`, `/metrics` and the routes that
give tokens out are a 403 that says whose token it is. `GET
/tenants/acme/tokens` lists them (never the token), `DELETE
/tenants/acme/tokens/<id>` takes one back, and a feed of events opened
with it closes within a second. An application that calls with
`LEASH_TOKEN` alone goes on as before.

A tenant token is that tenant's operator: it says which role it acts as
(`?as=owner`), as `LEASH_TOKEN` does, so it can approve the tenant's own
gated steps. Give it to a backend you trust to act for that one tenant,
never to the tenant's people or to a page in a browser. A workspace served
in one process keeps one store for all its members; a member served alone
keeps its own, under its own runs folder.

## Thousands of tenants

A platform where anyone can hire an employee has thousands of tenants, and
most of them have nothing to do at most moments of most schedules. Two words
at the end of a schedule keep that from costing anything:

```leash,fragment
workflow inbox_sweep() -> Text {
  access { run: [owner] }
  notes { last: Text = "" }
  schedule every 1h as owner spread 50m when tenant.hired.contains("support") && last != today
  …
}
```

- `spread 50m` puts each tenant's moments off by a share of fifty minutes
  that is its own and the same every hour: the tenants begin over fifty
  minutes, not all in the first second. The run is still named for the moment
  written.
- `when …` is read at the moment, before anything is made. For a tenant that
  has not hired the support employee, or was swept today already, there is no
  journal, no profile fetched for a run, no token: the moment is only counted
  (`leash_schedule_passed_over_total` in `/metrics`). It reads the profile,
  `today`, the workflow's notes and the shared sets; the compiler refuses
  anything else, since nothing else exists before a run.

A tenant whose profile cannot be read at a moment (its profile tool refuses
its key, or does not answer) has it asked for again every half a minute; a
quarter of an hour later each schedule with a `when` is passed over, and
counted. The server says so once for the tenant, with the reason, not once for
each schedule at each moment. It says it again only if the reason changes, and
once more when the profile can be read again. The `default` tenant of a server
that serves many is often one of these: it asks with the operator's key, which
a platform's profile tool does not take.

`GET /tenants/acme/schedules` says Acme's own next moment, as its `when` stands
now, and its `offset_ms`. One clock, one sweeper and one look at carried work serve all
the tenants: a tenant costs no thread.

### A client's own hours

Acme wants its pricing analyst at 9:15, in New York, and not on Sundays. The
program names the hours each part of it works, and says which schedules are
part of them:

```leash,fragment
shift pricing cron "30 7 * * *"

workflow pricing_day() -> Text {
  access { run: [owner] }
  schedule shift pricing as owner spread 30m
  return "done"
}
workflow pricing_letter() -> Text {
  access { run: [owner] }
  schedule cron "40 9 * * mon" in shift pricing as owner spread 30m
  return "done"
}
```

`schedule shift pricing` begins at the shift's own moments. A schedule `in
shift pricing` has moments of its own, and moves with it. Your application then
sets Acme's, and only Acme's:

```sh
curl -X PUT $LEASH/tenants/acme/shifts -d '{"shifts": {"pricing":
  {"time": "09:15", "zone": "America/New_York"}}}'
```

The day moves as one: the run of 7:30 is at 9:15 and Monday's letter, written
at 9:40, at 11:25. Moved late, a day is drawn closer rather than past midnight.
Instead of a `time`, `"cron": "15 9 * * 1-6"` (or a list) gives the shift other
moments and other days, and `"every": "2h"` an interval; what a schedule wrote
for a day no longer worked comes the next day that is. `"off": true` gives it
none: say so when the employee is paused, and no profile is asked for it.

Nothing of a shift begins in its quiet hours: with `"quiet": {"from": "20:00",
"to": "08:00"}`, the run of 7:30 is at eight, once.

To skip one moment, take the `next_run` of `GET /tenants/acme/schedules` and
post it: `POST /tenants/acme/schedules/skip` with `{"run": "sched-..."}`.

All of this is kept in Acme's folder, across restarts. A run is named for the
moment the program wrote, wherever it is moved to, so changing the hours after
the day's run has begun does not begin it twice.

### A client's own model

If Acme may pick the model its analyst runs on, the agent says among which:

```leash
agent analyst {
  provider: anthropic
  model:    "claude-sonnet-5-5"
  choices { model: ["claude-sonnet-5-5", "claude-haiku-5-5"]  thinking: [low, medium, high] }
}
```

and your application sets it: `PUT /tenants/acme/agents` with `{"agents":
{"analyst": {"model": "claude-haiku-5-5"}}}`. It holds for the runs that begin
after; one that waits for an answer goes on with the model it began with.
Anything that is not on the list is not used. If the agent has a `price`, each
other model of the list needs an agent of the program that gives its own.

A door that is open to anyone (`open: yes`) makes no tenant: `/tenants/zed/hello` is
a `404` while you know no `zed`. A tenant is known when it has a profile file or a folder,
a key of its own for that door, or a claim in its people's sign-in, or when the
caller holds the server's own token.

A tenant whose profile a tool serves has no file the server can find at
start. Whoever hires says so: `PUT /tenants/acme` makes its folder and starts
its schedules, before it has begun anything.

A service whose token is one client's (a platform's API key belongs to one
workspace) must be called with each client's own token, never the operator's:

```leash
tools nooticr {
  url: NOOTICR_MCP_URL
  key: NOOTICR_TOKEN per tenant
  use: [workspace_profile, care_list_threads]
}
```

An `api` takes `per tenant` after its `key:` in the same way. A server that has tenants and a default one, which the operator's own
schedules and calls run as, asks for `NOOTICR_TOKEN` too as it starts.

The token comes with the tenant: `PUT /tenants/acme` with `{"keys":
{"NOOTICR_TOKEN": "nk_..."}}` keeps it in Acme's folder (never shown back,
never in a journal), or the variable `NOOTICR_TOKEN__ACME` holds it. A tenant
with neither calls nothing on that set; the shared `NOOTICR_TOKEN` is the
default tenant's alone.

When one process is not enough, share the tenants out:

```bash
leash serve . --runs runs --shard 0/4 --port 7745
leash serve . --runs runs --shard 1/4 --port 7746   # … up to 3/4
leash shard acme 4                                   # 2: the shard that serves acme
```

Each process serves the tenants whose number (FNV-1a of the id, modulo 4) is
its own, and the default tenant on shard 0. A call for another shard's tenant
is `421 Misdirected Request`, naming the right shard, and makes nothing: a
proxy in front sends each call by the same number.

## Between members

In a workspace ([Workspaces and the organisation](ch13-02-workspaces.md)),
a signal that one member's run says is handed to the tenant of the same name
in the members that hear it: Acme's order reaches Acme's finance, never
Bolt's. Over NATS, the subject carries the tenant
(`leash.<workspace>.signal.<signal>.<tenant>`), each tenant's consumer
filters on its exact subject, and a message that arrives on another tenant's
subject is buried, not taken. `leash emit --tenant ID` publishes for one
tenant.

## What tenants do not do

No step names or reads another tenant, no profile changes during a run, and
a tenant that is not yet a folder cannot be looked at into being. A tenant's
folder is not a security boundary against the operator: one process serves
all of them and holds the token. Where tenants must be kept apart from each
other's operators, give each its own server and its own folder of runs.

## Summary

A run is a journal: one JSON line a step, chained by hashes and signed if
you ask, so `leash audit` can say it was not changed and the engine can
resume it after a crash without doing a step twice. `leash serve` puts the
same runs behind an HTTP API with a token, and `expose` gives a workflow an
endpoint of its own. A run that waits keeps the version it started on, until
the policy moves it to a newer one that a proof says it can take. Tenants
share one program and one server, each with its own profile, quota and
folder of runs. A Rust backend drives such a server with the `leash-client`
crate ([Calling Leash from a Rust server](ch15-05-rust-client.md)).
[Deploying](ch16-00-deploying.md) puts these servers in
containers, on several machines, next to your own models.
