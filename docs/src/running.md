# Running and deploying

## Watching a run

In a terminal, `leash run` shows the run as its plan: every step of it, as
a tree, from the first instant, kept up to date as it goes.

```
◆ outreach  LinkedIn outreach                          credits 63/200 · 4m12s/30m
├─ ✓ find                     Find the people · 2 ensure passed             1m08s
├─ ⠋ prepare                  Prepare the contacts · parallel 5        ▰▰▰▰▱▱▱  2 of 7
│  ├─ ✓ one_contact[0, 1]     2 done
│  ├─ ↻ one_contact[3]
│  │  └─ ↻ research           by researcher                            try 2 · turn 1
│  │        ✗ ensure failed: fact.source.host == lead.company_domain  → asked again
│  ├─ ⠋ one_contact[2]
│  └─ ○ 2 more, not begun · waiting for a slot
└─ ○ ask owner                Approve the contacts before sending
```

A refused try says what was measured; a question for a person opens in the
tree, where it was asked, and is answered right there: the run then goes on
in the same view. To answer it later, `q`: the run is kept in
`.leash/runs/`, and the line printed says how to answer it and go on. In a
pipe or a log, or with `--view lines`, the run is one line an event, as
before.

The keys: `↑↓` pick a step, `⏎` opens it (its goal, its agent and model,
the checks of this try and why one refused, its tool calls, the agent's
last words, what it cost), `e` shows its system prompt and goal, `esc`
closes it. A question is answered with one key, the first letter of the
choice. `ctrl-c` stops the run; it is kept, and the same command with its
`--journal` goes on with it.

A run begun elsewhere, or with `--background yes`, is drawn the same way:

```bash
leash status .leash/runs/main-20261213-104711.jsonl              # this directory's program
leash status run.jsonl examples/welcome --watch yes              # kept up to date until it ends
```

A run that should not go on is told to stop, whoever plays it:

```bash
leash cancel examples/welcome run.jsonl --as owner --reason "wrong customer"
```

Nothing new begins in it, every workflow under way plays its `on cancel`,
and it ends `cancelled`, which is neither `done` nor `failed` (SPEC [§11](https://github.com/nooticr/leash/blob/main/SPEC.md#11-how-a-task-runs)).

## Keys

**Keys** live in a `.env` file beside the program, never in the program.
`leash doctor <program>` lists the keys a program needs and says which are
missing.

## Serving

### The server

*SPEC [§12](https://github.com/nooticr/leash/blob/main/SPEC.md#12-the-server).* An application starts runs, follows them and answers
their questions over HTTP. Set `LEASH_TOKEN` to require a token.

```bash
leash serve examples/outreach --port 7700 --runs runs/

curl -X POST localhost:7700/runs -d '{
  "workflow": "outreach",
  "inputs":   {"segment": {"name": "Industrial SMEs"}, "n": 5},
  "context":  {"quota": {"week": 120}},
  "as":       "owner"
}'                                                   # -> {"id": "r…"}

curl "localhost:7700/runs/r…?as=owner"               # where it stands, who is awaited, the cost
curl -N "localhost:7700/runs/r…/events?as=owner"     # the live feed
curl -X POST localhost:7700/runs/r…/answers \
  -d '{"ask": "1.4", "answer": "approve", "as": "owner"}'
```

[`examples/outreach`](https://github.com/nooticr/leash/tree/main/examples/outreach/) is the complete program behind this:
several files, Markdown prompts, seven tests. It points its tools at local
addresses (`127.0.0.1:7801`, `:7802`); replace them with your own.

### Open to the outside

*SPEC [§12](https://github.com/nooticr/leash/blob/main/SPEC.md#12-the-server).* The routes above are the owner's. A door
for others is written in the program, on the workflow it opens:

```
workflow main(goal: Text, seller: Text = "Atelier Nord") -> Outreach {
  expose "/sdr" as client {
    key:     SDR_KEY                        // or  open: yes
    limit:   30 per hour
    origins: ["https://app.example.com"]
  }
  access { run: [owner, client]  decide: [owner] }
  …
}
```

The agent behind `main`, with its tools, tasks and checks, now answers at
`/sdr`, and every caller acts as `client`, whatever it sends. Every exposed
workflow of every Leash program is called the same way (the contract is
named `leash.endpoint/1`), over REST or one WebSocket:

```bash
SDR_KEY=s3cret leash serve examples/sdr --port 7700

curl localhost:7700/.well-known/leash.json           # what this server exposes
curl -H "Authorization: Bearer s3cret" localhost:7700/sdr               # what /sdr takes and answers
curl -H "Authorization: Bearer s3cret" localhost:7700/sdr/openapi.json  # the same, as OpenAPI 3.1

curl -X POST "localhost:7700/sdr?wait=20" -H "Authorization: Bearer s3cret" \
  -H "Idempotency-Key: order-118" \
  -d '{"inputs": {"goal": "Forge Sud, they make bikes"}}'
# -> 201 {"id": "e…", "state": "running" | "waiting" | "done" | "failed" | "cancelled",
#         "result": …, "asks": […], "said": […], "usage": {…}}

curl    -H "Authorization: Bearer s3cret" "localhost:7700/sdr/runs/e…?wait=20"   # held until it moves
curl -N -H "Authorization: Bearer s3cret" localhost:7700/sdr/runs/e…/events      # as it happens
curl -X POST -H "Authorization: Bearer s3cret" localhost:7700/sdr/runs/e…/answers \
  -d '{"ask": "1.2", "answer": "approve"}'           # what the run asked its caller
curl -X DELETE -H "Authorization: Bearer s3cret" localhost:7700/sdr/runs/e…      # the caller stops its run
# ws://localhost:7700/sdr/socket carries all of it: auth, start, events, answer, cancel
```

A caller sees its run's state, result, the workflow's own `say`, and the
questions put to its role. It never sees the steps, the prompts or another
caller's run. The inputs are checked before a run exists; the same
`Idempotency-Key` never begins two runs; the limit answers `429`.

## In a container

The engine is one image, a program is another on top of it (SPEC [§13](https://github.com/nooticr/leash/blob/main/SPEC.md#13-the-tools-around-the-language)).

```bash
docker build -t leash .                    # the engine, once, from this repository
docker run --rm -v "$PWD/examples/hello:/app" leash run /app name=Ana

leash docker my-program/                   # writes Dockerfile, .dockerignore, compose.yaml
cd my-program && docker compose up --build # serves it on :7700, runs kept in a volume
```

The program's image is not built if the compiler refuses the program or one
of its tests fails: both are played during the build, with no model and no
network. Keys and addresses are given to the container when it starts and
never copied into the image; `.env` stays out of it. Runs live in a volume,
so a container that replaces another resumes what was in progress and keeps
the questions people have yet to answer. Two things to know:

- What a program reaches on `127.0.0.1` is not there inside a container.
  Write the address as a variable (`url: MODEL_URL`) and give it to the
  container; `leash docker` names the addresses that are in that case.
- Set `LEASH_TOKEN`: the server listens beyond the container.

One run and no server: `docker run --rm -e ANTHROPIC_API_KEY my-program run /app name=Ana`.

## The specification: the server

<!-- spec:begin "12. The server" level=3 -->

### 12. The server

```
leash serve my-program/ --port 7700 --runs runs/      # --host 0.0.0.0 to listen beyond this machine

GET  /workflows                 what the program can start
GET  /schedules                 the scheduled workflows and when each begins next
GET  /team                      the team's goal, figures, targets, spending and runs
POST /signals                   {signal, value, as}   -> the runs it began
GET  /runs?as=role&state=       the runs this role may watch
POST /runs                      {workflow, inputs, context, as}   -> {id}
GET  /runs/{id}?as=role         the state, every step, the open questions, the cost
GET  /runs/{id}/events?as=role  the live feed (server-sent events)
POST /runs/{id}/answers         {ask, answer, value, as, always, when}   (`always`: §8, Rules the owner can adjust)
GET  /rules                     the policy's rules: the code, what is set now, the history
POST /rules/{name}              {level, when, as, reason} or {reset: true, as}
POST /runs/{id}/migrate         {as, dry_run}   carry a parked run to the newest version (§11)
GET  /versions                  the versions kept, the runs on each, which can be pruned
POST /runs/{id}/cancel          {as, reason, spawned}   stops it (§11): 200 stopped, 202 being stopped
DELETE /runs/{id}?as=role&reason=…&spawned=true         the same
GET  /tenants                   the tenants: profile, runs by state, quota used (§8, *tenants*)
GET  /tenants/{id}              one tenant
GET  /health                    200 while the process answers (no token: for a probe)
GET  /ready                     200 once the program is loaded, the transport (if any) is connected and the
                                migration pass is done; 503 and what it waits for until then (no token)
     /tenants/{id}/…            any route above, for that tenant (or the header `X-Leash-Tenant: id`)
```

Runs are the journals in the `--runs` directory (a tenant's, in `<runs>/tenants/<id>/`: a call
under `/tenants/{id}` is answered over that folder alone, and the routes without it are the
default tenant's). On start the server resumes
those that were in progress, each on the version of the program it began on:
only a run begun after the start is on the program the server holds ([§11](https://github.com/nooticr/leash/blob/main/SPEC.md#11-how-a-task-runs), "A
run finishes on its own version"). An invalid launch (unknown workflow, input or
context, wrong type, a role without the right) is refused at once, before a run
exists. If `LEASH_TOKEN` is set every call must carry it. The role (`as`) is
the one the calling application announces: it is the one that knows its users.

A server with no token is open to the applications of this machine and to no
page in a browser: a call that says where a page came from (`Origin`, or a
`Sec-Fetch-Site` of another site) is refused, as is one that reaches the
address under a name that is not this machine's (a DNS rebinding), since a
browser reaches `127.0.0.1` as easily as its owner does and the routes serve
no page. Beyond this machine (`--host 0.0.0.0`) it does not start without a
`LEASH_TOKEN`, unless `--open yes` says that is meant.

These routes are for the application that owns the program: whoever may
call them says which role it acts as, and sees every step. They are not a
door for strangers. That door is written in the program.

#### A workflow reached from outside: `expose`

```
workflow main(goal: Text, seller: Text = "Atelier Nord") -> Outreach {
  expose "/sdr" as client {
    describe: "Qualifies one company and drafts the first message to it"
    key:      SDR_KEY                        // or  open: yes
    limit:    30 per hour                    // runs one caller may begin
    origins:  ["https://app.example.com"]    // pages that may call; or  any
    wait:     20s                            // how long a call may be held
  }
  access { run: [owner, client]  decide: [owner] }
  …
}
```

`expose` puts one workflow, with its agents, tasks, tools and checks behind
it, at a path of the server. It says the two things a door must say: **as
whom** a caller acts (a role of the program, which must be allowed to run
the workflow: a caller is never anything else, whatever it sends), and
**who may call** (`key:` names the variable of the server that holds the
token callers present; `open: yes` lets anyone in who can reach the
address). There is no default for either: a door nobody decided on is not
opened. `leash serve` refuses to start while a key's variable is unset.

What a caller can do is the same for every exposed workflow of every Leash
program, so that one client, or one `remote` agent ([§2](https://github.com/nooticr/leash/blob/main/SPEC.md#2-agents)), speaks to all of
them. That contract is named `leash.endpoint/1`:

```
GET  /.well-known/leash.json     the endpoints this server has, each shown to who it would let in
GET  /sdr                        the card: what it takes, what it answers, how to call it
GET  /sdr/openapi.json           the same, as an OpenAPI 3.1 document
POST /sdr                        {"inputs": {…}}  -> 201 and the run        ?wait=20
GET  /sdr/runs/{id}              the run, as its caller sees it             ?wait=20
GET  /sdr/runs/{id}/events       the same as it happens (server-sent events)
POST /sdr/runs/{id}/answers      {"ask", "answer", "value"}  what the run asked its caller
POST /sdr/runs/{id}/cancel       {"reason"}  stops the run                  ?wait=20
DELETE /sdr/runs/{id}            the same
GET  /sdr/socket                 all of it on one WebSocket
```

**The card** gives `contract`, `name`, `describe`, `plan`, `auth` (`bearer`
or `none`), `input` and `output` as JSON Schemas worked out from the
workflow's inputs and its result's type, `limit`, `wait_ms` and the calls
above. An input that holds an `Agent` is not on it: a stranger gives
values, not the program's workers, so such an input must have a default.

**A run, as its caller sees it:**

```
{ "id": "e3f9a1c2b-…", "state": "running" | "waiting" | "done" | "failed" | "cancelled",
  "result": …,                       // when done: of the type the card gives
  "error":  "…",                     // when failed
  "cancelled":  { "by", "reason" },  // when stopped
  "cancelling": true,                // told to stop, and not there yet
  "asks":   [{ "ask", "message", "choices", "context" }],   // open questions put to the caller's role
  "said":   ["Reading about the company", …],               // the workflow's own `say`
  "usage":  { "model_turns", "input_tokens", "output_tokens" } }
```

Nothing else leaves: not the steps, not the prompts, not what tools
answered, not questions put to other roles, not other runs. The steps and
the journal stay with the owner's routes.

**Beginning a run.** `POST` with `{"inputs": {…}}`, held to the workflow's
inputs as any launch is: a missing one, an unknown one or one of the wrong
type is a `400` that says which, before a run exists. The answer is `201`
with the run and a `Location`. A call that must not begin two runs sends
`Idempotency-Key: <its own name for the request>`: asked again under the
same key, the endpoint answers `200` with the run it had begun; under the
same key with other inputs, `409`.

**Waiting.** `?wait=N` (seconds), or `Prefer: wait=N`, holds a `POST` or a
`GET` of a run until it is done, failed or asks its caller something, at
most the endpoint's `wait` (30s if unsaid). A client with no patience for
events polls with it.

**Streaming.** `leash run --stream yes` asks the models for their answers
as they come and prints each piece on the error output, under the step
that asked (`--stream thinking` shows their thinking too, where the model
says it). Beside a journal the pieces are also kept in `<journal>.stream`,
one JSON line each (`path`, `task`, `attempt`, `kind`: `text`, `thinking`
or `tool`, `text`). `leash serve --stream yes` streams every run it plays,
and the owner's feed (`GET /runs/{id}/events`) sends each piece as an
`event: token`, with no id: a reader's place in a run is still counted in
its events. Nothing of it is the record: the journal keeps each turn once
it is whole, with what it cost, as it does without streaming. A caller of
an endpoint is not sent the pieces (what a model writes is not among what
leaves a run). Streamed: Anthropic's API and servers that speak OpenAI's,
with tools of their own; a model that answers in JSON for want of them,
and the models that hear, speak and draw, answer whole.

**Events** (`text/event-stream`): `said`, `step` (a task began or ended, by
name), `ask`, `answered`, `waiting`, `done`, `failed`, `cancelled`. Each has an `id`;
`Last-Event-ID` takes the feed up from where a reader lost it. The feed
ends when the run does.

**Answering.** When the workflow asks its caller's role (`ask client -> …`),
the run is `waiting` and the question is in `asks`. The caller answers with
`{"ask": <its id>, "answer": <one of its choices>, "value": …}`. It can
answer only what was put to its role, on its own runs.

**Stopping.** The caller that holds a run's id may stop it ([§11](https://github.com/nooticr/leash/blob/main/SPEC.md#11-how-a-task-runs)), as the
endpoint's role: `POST …/cancel` with an optional `{"reason": "…"}`, or
`DELETE` of the run. The answer is the run: `200` when it is `cancelled`,
`202` with `"cancelling": true` when whoever plays it has yet to get there
(`?wait=N` holds the call until it has). Asked twice, it is the same
answer. A run that had ended is a `409` that shows the run as it ended. A
stopped run stays what its key names: asked again under the same
`Idempotency-Key`, the endpoint answers with it, stopped. The runs it began
on its own are not the caller's to stop.

**The socket** carries the same over one line, as JSON text messages:

```
->  {"type": "auth", "token": "…"}                 first, where the endpoint has a key
<-  {"type": "ready"}
->  {"type": "start", "inputs": {…}, "key": "…"}   key: as Idempotency-Key
<-  {"type": "started", "run": "…", "new": true}
<-  {"type": "said" | "step" | "ask" | "answered" | "waiting" | "done" | "failed" | "cancelled", "run": "…", "n": 3, …}
->  {"type": "answer", "run": "…", "ask": "…", "answer": "approve"}
->  {"type": "cancel", "run": "…", "reason": "…"}   <-  {"type": "cancelling", "run": "…"}, then its events to `cancelled`
->  {"type": "watch", "run": "…", "after": 3}      follow a run begun earlier
->  {"type": "ping"}                               <-  {"type": "pong"}
<-  {"type": "error", "message": "…"}
```

A client that can set headers sends `Authorization: Bearer …` with the
handshake and needs no `auth` message. A browser cannot, hence the first
message; it is never put in the address, where it would be logged.

**What holds the door.**

- *Runs are their endpoint's.* A run's id is long, made with a secret of
  the server, and answers only under the path that began it: no id is
  guessed, and one endpoint does not show another's runs. Who holds the id
  holds the run, so an `open` endpoint's callers keep theirs to themselves.
- *The token* is compared in constant time. A wrong or missing one is a
  `401`; on the socket, an `error` and the line is closed. `LEASH_TOKEN`,
  the owner's, opens every endpoint too.
- *The limit* counts the runs one caller begins (asking again under a known
  key is free), and answers `429` with `Retry-After`. A caller is the
  address it comes from, or the one a proxy on this machine says it comes
  from (`X-Forwarded-For`, its last entry).
- *Pages.* With `origins`, a browser page of a listed origin may call
  (CORS), and a socket opened by a page of another is refused. With none,
  no page may: a call that names an origin not on the list is refused
  whatever it is. A call that says no `Origin` is not a page's.
- *Size and time.* A body over 1 MiB is refused, as are over-long headers;
  a caller that stops sending is dropped after thirty seconds.
- *The owner's routes.* Once a program exposes anything, `/runs`,
  `/workflows`, `/signals` and the rest answer only with `LEASH_TOKEN`, or,
  when none is set, only to a program of this machine: a call from another
  address, one a proxy says it passed on, one a browser page sent, or one
  made under a name that is not this machine's is refused. A proxy that
  says nothing of what it passes on cannot be told from a local program:
  behind one, set `LEASH_TOKEN`, or forward the endpoints' paths only.
- *No context.* A run begun from outside has none: a workflow that needs
  one (`use context`) cannot be exposed. What a caller may set is an input.

The server speaks plain HTTP. To the internet, it stands behind a proxy
that holds the certificate.

<!-- spec:end -->

## The specification: in a container

<!-- spec:begin "In a container" level=3 -->

### In a container

The repository's `Dockerfile` builds the engine's image, the `leash` command
and nothing else: `docker build -t leash .`. A program gets an image of its
own on top of it. `leash docker my-program/` writes three files beside
`main.leash`, and refuses to replace any that is there unless `--force yes`:

- **`Dockerfile`**: the program is copied in, then `leash check` and `leash
  test` are played, so an image of a program the compiler refuses, or whose
  tests fail, is not built. It serves the program (`leash serve /app --host
  0.0.0.0 --runs /runs`); `docker run … <image> run /app name=value` plays
  one run and no server.
- **`.dockerignore`**: `.env`, journals and `.git` stay out of the image.
- **`compose.yaml`**: the port, the variables the program names (keys and
  addresses, passed through from the shell or a `.env`, never built in), a
  volume for the runs, and a fixed `hostname`.

What the files rest on:

- **Runs live in a volume**, `/runs`. A container that replaces another
  resumes the runs that were in progress and keeps the questions people have
  yet to answer.
- **A run is held by the machine that plays it**, by its name. A container
  given a new name each time would wait out the old one's hold on its runs;
  the fixed `hostname` lets the new one take them over at once.
- **Keys and addresses are the container's**, given when it starts. What a
  program reaches on `127.0.0.1` is not there in a container: write such an
  address as a variable (`url: MODEL_URL`). `leash docker` says which
  addresses of the program are in that case.
- **The engine stops when asked**, as the first process of a container or
  under `--init`.
- **The server listens beyond the container**: set `LEASH_TOKEN`.
- An agent with `provider: local` has the server of its model's kind
  (`llama-server`, `whisper-server`, `sd-server`) built by the engine at
  the first run in the container, as on any machine: the Dockerfile that
  `leash docker` writes adds git, CMake and a compiler to the image for
  that, and keeps what is built with the models (`/models`, a volume), so
  a container that replaces another builds and fetches nothing again. A
  server named by the program's own `serve` is one the image must hold,
  and `leash docker` says so. What a model says aloud or draws is kept in
  a volume of its own (`/out`).
  Programs a `tools … { allow }` set lists must be installed in the image too.

<!-- spec:end -->

## The specification: deploying

<!-- spec:begin "Deploying" level=3 -->

### Deploying

`leash deploy <dir> --target compose|kubernetes` turns a deployment file into
what runs a workspace, or one program, on servers: one container for each
member, coordinated through NATS, serving many tenants. The file is
`deploy.toml` beside `workspace.leash`; it is TOML and not a declaration of
the language because it names nothing the compiler could check (no workflow,
step or type), and a `.leash` file in a workspace is a member. What the
compiler can check is checked against the members it names. It holds
**names of secrets, never values**:

```toml
name      = "shop"                       # the prefix of every resource
namespace = "shop"                       # optional: a Namespace is written and used
image     = "registry.example.com/shop:1.0.0"   # or --image; Kubernetes needs one

[secrets]                                # one Secret; each member takes the keys its program names
name = "shop-secrets"
keys = ["LEASH_TOKEN", "ANTHROPIC_API_KEY", "PAYMENTS_URL"]

[config]                                 # values that are no secret (an address); not a name that holds a key
[nats]                                   # deploy = true: a server of this deployment; or url = "tls://..."
deploy = true
issuer = "shop-ca"                       # cert-manager issues the certificate; or tls_secret = "existing"
[nats.nkeys]                             # the public NKey of each member; seeds are in the Secret `shop-nats-nkeys`
care = "U..."

[ingress]                                # TLS is required: tls_secret, cluster_issuer or issuer
host = "shop.example.com"
class = "nginx"
cluster_issuer = "letsencrypt"

[model.llm]                              # url = "https://vllm.example/v1" (an existing server, as vLLM on
                                         # AWS Inferentia), or image/args/storage for one of this deployment
[member.care]                            # replicas = 1, cpu, cpu_limit, memory, memory_limit, storage,
expose = true                            # storage_class, models_storage, max_runs, env, config, tenants, host
max_runs = 8
```

What it writes, in `--out` (`deploy/<target>/` beside the file by default; written again each time):

- **`Dockerfile`** and `Dockerfile.dockerignore`: the one `leash docker`
  writes, for the whole workspace: it is copied in, `leash check` and `leash test`
  are played, so an image of something the compiler refuses is not built; each
  container serves the member its command names (`serve /app/employees/care
  --runs /runs`, over `LEASH_TRANSPORT` when there is a `[nats]`). Build it with
  the workspace as context: `docker build -f deploy/compose/Dockerfile -t IMAGE .`
- **`compose.yaml`**: a service, a volume for the runs and a fixed `hostname` for
  each member, read-only root, no capabilities; keys by name, taken from the
  shell or `.env` (`${NAME:?}`); NATS with `nats/nats.conf` (JetStream, TLS, the
  members as NKey users). The certificate (`nats/`) and the seeds (`keys/`) are the
  machine's. Published ports are on `127.0.0.1`: a proxy with TLS goes in front.
- **Kubernetes**: per member a `Service` and a `StatefulSet` of one pod with a
  volume claim for `/runs` (runs need stable storage and one writer: the
  rolling update stops the old pod before the new starts), a ConfigMap of the
  tenants' `ID.json` files if `tenants` is given, resource requests and limits,
  non-root (10001), read-only root filesystem (writable only for a program
  that uses `write_file`), no capabilities, no service-account token, a
  `/tmp` volume, and probes: startup and readiness on `/ready`, liveness on
  `/health`. With `[nats] deploy = true` a StatefulSet with JetStream, its
  `nats.conf` and, with `issuer`, a cert-manager `Certificate`; members trust the
  CA in the certificate's Secret (`LEASH_NATS_CA`) and sign with their seed
  (`LEASH_NATS_NKEY`). `[ingress]` routes the members that say `expose = true`
  (`/<member>` on one host with ingress-nginx, or a `host` of their own). A
  `kustomization.yaml` lists the files; plain `kubectl apply -k` works, no Helm.
  `examples/secrets.example.yaml` has placeholders (`REPLACE_ME`) for the Secrets the
  cluster must hold and is not in the kustomization.

Decisions the file makes for you:

- **One copy of each member.** Two processes on the same folder of runs would
  play a run twice, and the engine has no way yet to give each its own tenants
  (their consumers on NATS are per member and tenant). `replicas` other than 1 is
  refused. A member serves its tenants as `--max-runs` and CPU allow.
- **NATS is TLS, with users.** `nats://` to anything but this machine, a
  deployed server without `tls_secret` or `issuer`, or without a public NKey for each
  member, is refused. A password in the address is refused: `nkey_secret` or
  `creds_secret` hold the seed or `.creds` files, mounted read-only.
- **The server speaks plain HTTP**, so an ingress without TLS is refused and the
  `LEASH_TOKEN` of every call travels only inside it.
- **Model servers.** `provider: local` models are built and fetched by the member's
  container at its first run, kept in a `models` volume. A `[model.NAME]` is the other
  way: its address becomes the variable the agent names (`url: MODEL_URL`), for every member.
- **Secrets**: a variable the program names (a key, an address) must be in
  `secrets.keys`, given in `config` or be a `[model]`'s, or the file is refused.
  A name that holds a key (`KEY`, `TOKEN`, `SECRET`, `PASSWORD`) cannot be given a value in `config`.

`--check yes` writes nothing and needs no cluster: it compiles every member,
plays their tests, holds the file to the programs as above, and prints what
would change versus the files already in `--out` (added, changed with the lines,
no longer generated). `--runs-snapshot DIR`, a copy of the runs (a folder for
each member, or the runs themselves for one program), also plays `leash
versions plan --check yes` against it for each member: a waiting run that
would stay on an earlier version is a problem ([§11](https://github.com/nooticr/leash/blob/main/SPEC.md#11-how-a-task-runs)). `--apply yes` then runs
`kubectl apply -k` or `docker compose up -d` if the tool is on the machine and
prints the command if it is not; `leash deploy` never stores credentials.

<!-- spec:end -->
