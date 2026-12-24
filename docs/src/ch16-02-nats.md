# NATS and several machines

A workspace is several programs, its **members**, that talk only through
signals ([Workspaces and the organisation](ch13-02-workspaces.md)). `leash
serve <workspace>` holds them all in one process, and a signal passes from
one to another in memory. That is simple, and it puts every member on one
machine: one deploy restarts them all, one busy member slows the others,
and one machine's disk holds everyone's runs.

To give each member a machine (or a container) of its own, serve each alone
and give them a **transport**: the thing that carries a signal between
processes. Leash's transport is [NATS](https://nats.io) with JetStream, its
persistent log. Nothing is written in a program for it: a member's code,
its `public` interface and its tests are exactly what they were. The
transport is deployment.

## Three members, three processes

[`examples/org`](https://github.com/nooticr/leash/tree/main/examples/org)
is a shop: `care` answers customers, `finance` bills and refunds,
`shipping` packs. An order placed outside the shop begins work in `care`
and `finance`; `finance` says `order_paid`, which `shipping` hears; and so
on. Served as one process, then each alone:

```bash
leash serve examples/org                                      # every member, one process

nats-server -js                                               # NATS with JetStream, somewhere all can reach
leash serve examples/org/employees/care     --transport nats://nats:4222 --port 7701 --runs /runs/care
leash serve examples/org/employees/finance  --transport nats://nats:4222 --port 7702 --runs /runs/finance
leash serve examples/org/employees/shipping --transport nats://nats:4222 --port 7703 --runs /runs/shipping
```

- **`--transport URL`** on `serve`, `emit` and `org`, or the variable
  `LEASH_TRANSPORT`, which keeps a password out of the process list.
  `nats://host:4222` (with more hosts after commas) is NATS JetStream: the
  first address that answers is used, and the connection is made again when
  it drops. `tls://host:4222` is the same over TLS.
- **A member served alone** must be listed by a `workspace.leash` above its
  folder: that is where it learns its workspace's name and its own.
- **Each member has its own folder of runs**, on a disk that survives a
  restart (a volume): a run lives in its member's folder.

`memory://name` is a transport in memory, shared by the members of one
process. With it, the whole workspace in one process talks the way several
machines would, which is how to try the transport without a NATS server:

```bash
leash serve examples/org --port 7746 --transport memory://shop
```

```text
leash: serving workspace shop: 3 member(s) on http://127.0.0.1:7746  runs in runs/<member>  (no LEASH_TOKEN: open to anyone who can reach it)
leash: member `care`: 4 workflow(s)  plan e21591ab2159  http://127.0.0.1:7746/members/care/
leash: member `finance`: 3 workflow(s)  plan aba7b6a89de4  http://127.0.0.1:7746/members/finance/
leash: member `shipping`: 1 workflow(s)  plan 42bb779effe5  http://127.0.0.1:7746/members/shipping/
leash: [care] on memory://shop as a member of shop
leash: [finance] on memory://shop as a member of shop
leash: [shipping] on memory://shop as a member of shop
```

## How a signal travels

The design has one aim: a signal said by a run in one member is taken
**exactly once in effect** by every member that hears it, even when
processes die, connections drop and messages are delivered twice.

**The journal is the outbox.** An `emit` is written on the run's journal
(`signal.emitted`) before anything leaves the process, as it always was. A
publisher in each member reads its journals for those lines and publishes
each signal the member declares `public` (or took with `use`) to the
stream, under the message id `<member>:<run>-<step>`. JetStream drops a
second message with the same id, so publishing again is harmless. What was
published is marked in `<runs>/transport/published.jsonl`; a process killed
between the publication and the mark publishes again, under the same id. A
run played again from its journal publishes nothing: the publisher reads
lines, it never plays a run.

**Subjects and the stream.** A signal travels on
`leash.<workspace>.signal.<name>` (with `.<tenant>` after it for a tenant
other than `default`), in one stream, `LEASH_<workspace>`, that keeps
messages 7 days. The members' interfaces stay the authority: a publisher
publishes only what its member declares, and a name no member declares is
heard by none.

**Taking it: at least once in, once in effect.** For each signal it hears
(`on signal`, `wait for signal`, `wake on`), a member has one **durable
consumer** named `<member>-<signal>`, which keeps what the member missed
while it was down. A delivery is handled in order: the value is held to the
signal's declared type; it is kept in the member's inbox, a file named by
the message id; each workflow that listens begins a run whose id is made
from the message id; each parked run it fits is woken. **Only then** is the
message acknowledged. A message delivered again finds the inbox file, the
runs and the parked runs as they were, and does nothing a second time.

**What is refused.** A value that is not the declared type, or a signal the
member has no declaration of, begins nothing: it is written to
`<runs>/transport/dead-letters.jsonl`, published on
`leash.<workspace>.dead.<name>`, and acknowledged so that it is not offered
again. A delivery that could not be completed (a full disk) is refused with
a growing delay and dead-lettered after 8 offers.

**Figures stay with their member.** A team's figures (`post x += 1`) are
on the board of the member that posts them, not on the transport. Two
members that must agree on a number agree through a signal that carries it.

**Locks of the workspace are held there.** A
[`public lock`](ch12-04-locks.md#held-by-several-programs) keeps out the runs
of every member, on every machine. Who holds what is one small document for
each tenant, in the key-value bucket `leash_<workspace>_locks`, on the server's
disk. Each change is made on the last one or not at all, so two members that
ask at the same moment are answered one after the other. No clock decides, and
nothing is let go of because time has passed. The document holds what is held
and waited for *now*, and is limited to 1 MB: some thousands of runs at once.
Keep that disk as you keep the runs: a NATS server that comes back empty has
forgotten who holds what, and lets the next one in.

## Seeing it

Each member says it is up every 5 seconds, in a key-value bucket of NATS.
`leash org <workspace> --transport URL` shows each member `up`, with its
Leash version, plan, host and process, or `down`.

`GET /transport` on a member says what it publishes, what it hears, how many
it took, and how many it dead-lettered:

```bash
curl localhost:7748/transport
```

```text
{"transport":"tls://127.0.0.1:4299","workspace":"shop","member":"care","version":"1.0.0","published":0,"taken":0,"dead_letters":0,"hears":[{"signal":"order_placed","how":"on signal"},{"signal":"order_shipped","how":"on signal"},{"signal":"complaint_received","how":"on signal"},{"signal":"refund_issued","how":"on signal"}]}
```

That member was started with no NATS server at its address. A member in
that state still serves, says so, and is not ready:

```text
leash: serving member `care` of workspace shop on http://127.0.0.1:7747  plan e21591ab2159  runs in /runs/care  signals over tls://127.0.0.1:4299  (no LEASH_TOKEN: open to anyone who can reach it)
leash: [care] the transport is not ready: 127.0.0.1:4299: Connection refused (os error 111)
```

(The folder of runs was a scratch folder; it is shown here as `/runs/care`.)

```bash
curl -i localhost:7748/ready
```

```text
HTTP/1.1 503 Error
{"status":"starting","waiting_for":["care: transport"]}
```

so an orchestrator sends it no traffic until NATS answers.

A signal from outside the workspace (a storefront's webhook) is published
to the stream with `leash emit`:

```bash
leash emit examples/org order_placed --as support --transport tls://nats:4222 \
  --value '{"id":"o-1","customer":{"name":"Ann","email":"ann@example.com"},"cents":4200}'
```

The value is held to the declared type first, under the id `outside:<id>`;
`--id` makes a retry the same message. `POST /signals` on a member served
alone tells that member only.

## TLS

Beyond one machine, the connection must be encrypted. `tls://host:4222`
speaks TLS: the server says in its first message that it requires or offers
TLS, and the member upgrades the connection before it sends anything else.

- **The server's certificate is always verified**, against the machine's CA
  roots, or, when `LEASH_NATS_CA` names a PEM file, against that CA alone (a
  CA of your own). There is no switch to turn verification off: for a
  development server, make a CA and name it.
- **`LEASH_NATS_CERT` and `LEASH_NATS_KEY`** (PEM files) give a client
  certificate, for a server that verifies its clients (mutual TLS).
- A `tls://` address that reaches a server offering no TLS is refused, never
  served in clear text. A `nats://` address that reaches a server requiring
  TLS is upgraded, and verified all the same.

## Credentials

A member proves who it is to NATS in one of three ways:

| Way | How it is given | What goes over the wire |
|---|---|---|
| a user and password, or a token | in the address: `nats://user:pass@host` | the secret itself |
| an **NKey** | `LEASH_NATS_NKEY` names a file holding the seed (`SU...`) | a signature of the server's nonce, made with the seed's ed25519 key |
| a **JWT user** | `LEASH_NATS_CREDS` names a `.creds` file (the JWT and its seed) | the JWT and a signature |

The variables name **files**, not secrets, so that no secret is in a process
list, an environment dump, a journal or a message. An address is always
printed without its `user:pass@`. A password or token goes over the wire as
it is, so it is **never sent without TLS to a host that is not this
machine**: the connection is refused, saying so.
`LEASH_NATS_ALLOW_CLEARTEXT_AUTH=yes` lifts that for a network you trust;
an NKey or a JWT sends a signature, not a secret, and is not held to it.

`leash doctor <member> --transport URL` says how the connection will go,
before you start anything. With an NKey seed and a CA of your own:

```bash
LEASH_NATS_CA=nats/ca.pem LEASH_NATS_NKEY=keys/care.seed \
  leash doctor employees/care --transport tls://nats.example.com:4222
```

```text
leash: employees/care/.env can be read by the other accounts of this machine, and what keys it holds with it: `chmod 600 employees/care/.env`
agent writer             ANTHROPIC_API_KEY          set, from employees/care/.env
agent writer             anthropic claude-haiku-5-5
transport tls://nats.example.com:4222
  TLS: required, server certificate verified, trusting only the CA in nats/ca.pem
  credentials: an NKey (the server's nonce signed with ed25519)
```

With a seed file that is not one, the transport's line reads:

```text
transport tls://nats.example.com:4222: PROBLEM: LEASH_NATS_NKEY keys/care.seed: not an NKey seed (a seed is 58 characters and starts with `S`)
```

And with a password over `nats://` (the agent's lines left out):

```text
transport nats://nats.example.com:4222
  TLS: not asked for; if the server requires it, the connection is upgraded (trusting this machine's CA roots); the server's certificate is always verified
  credentials: a user and password
  a password or token is sent only if the server requires TLS (otherwise it is refused: use tls://, or an NKey)
```

A seed file others on the machine can read is reported too (`keys/care.seed
can be read by others on this machine (chmod 600 it)`).

## Putting it together with Compose

`examples/org/compose.nats.yaml` runs the shop as four containers: NATS and
one for each member. Before the first start, make, beside it:

- `nats/ca.pem`, `nats/server.pem`, `nats/server.key`: a CA, and a
  certificate signed by it for the host `nats`;
- `keys/care.seed`, `keys/finance.seed`, `keys/shipping.seed`: one NKey
  user each (`nk -gen user -pubout` prints the seed, then the public key);
- `nats/nats.conf`: JetStream, the certificate, and the three public keys as
  users:

  ```text
  jetstream { store_dir: /data }
  tls { cert_file: /nats/server.pem  key_file: /nats/server.key }
  authorization { users: [ { nkey: <care public> }, { nkey: <finance public> },
                           { nkey: <shipping public> } ] }
  ```

Each member's part of the file then reads:

```yaml
x-env: &env
  LEASH_TOKEN: ${LEASH_TOKEN:?set a token the server's own routes ask for}
  LEASH_TRANSPORT: tls://nats:4222
  LEASH_NATS_CA: /nats/ca.pem
  ANTHROPIC_API_KEY: ${ANTHROPIC_API_KEY:-}
  PAYMENTS_URL: ${PAYMENTS_URL:-}

services:
  care:
    image: leash
    depends_on: [nats]
    restart: unless-stopped
    command: ["serve", "/org/employees/care", "--host", "0.0.0.0", "--port", "7700", "--runs", "/runs"]
    environment:
      <<: *env
      LEASH_NATS_NKEY: /keys/care.seed
    volumes: ["./:/org:ro", "care:/runs", "./nats/ca.pem:/nats/ca.pem:ro", "./keys/care.seed:/keys/care.seed:ro"]
    ports: ["7701:7700"]
```

(`x-member` and the other two members are the same, with their names.) The
members trust that CA alone and sign with their own seed; neither is in a
command line, an address or an image.

`leash deploy` writes all of this for you, for Compose or for Kubernetes,
from the `[nats]` table of `deploy.toml`, including `nats.conf` and, on
Kubernetes, a cert-manager `Certificate` ([Containers and
`deploy.toml`](ch16-01-deploy.md)).

## What the transport does not do

It does not start a member that is down, or move a run to another machine:
a run lives in its member's folder, which must survive. It does not make an
`emit` wait for the other members: `emit` returns when the signal is in the
journal and the member's own listeners have begun, and the others hear it a
moment later. And since the emitting run no longer knows what its signal
began elsewhere, the receiver says where each run came from: `leash status`
on it reads `signal order_paid, from member finance`. A
[lock](ch12-04-locks.md) that is not `public` stays with its member: it keeps
out the runs that share the member's folder, and no other's. Between machines,
keep clocks within seconds of each other: a signal's moment is read on the
receiver's clock. (A lock does not depend on them.)

The next section, [Models on your own hardware](ch16-03-hardware.md), takes
the last outside dependency, the model provider, onto your own machines too.
