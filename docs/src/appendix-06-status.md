# Status and limits

## How far it has been pushed

Real models, a real MCP server and injected faults, all recorded in
[`stress/README.md`](https://github.com/nooticr/leash/blob/main/stress/README.md) with the way to run it again.

| Campaign | Runs | Result |
|---|---|---|
| 14 Claude models, from the newest to the smallest Haiku, with the engine killed 312 times | 1,143 | 1,136 finished; no duplicate among 1,640 ledger writes |
| Teams, signals and shared figures, Haiku 5.5 and 4.5, 20 of them with faults | 58 | 58 as expected, after one fix (48 before it) |
| `api` tools, `call`, open tasks, approvals and limits, with faults, Haiku 5.5 | 40 | 40 finished with the right result |

The first pass of the first campaign is worth knowing about: all fourteen
models failed it. The engine refused their results without saying which check
had failed or what it had measured. The fault was the engine's, and it now
tells the agent its checks up front and the measured values on a refusal.

Six independent code reviews found defects that the tests had missed, among
them a failure that told nobody and a reader that truncated a file it was only
meant to read. Each fix landed with a test where one could be written. The
suite is about 3,600 tests, which CI (`.github/workflows/ci.yml`) is written
to play on Linux, macOS and Windows, after `cargo fmt --check` and `cargo
clippy --all-targets -- -D warnings`; the same three commands are the bar
for a change made by hand. No run of it on GitHub has passed yet (at present
its jobs are not even started): the suite was played on Linux, and as a
Windows build under Wine.

## What it does not do yet

- **Schedules fire only while `leash serve` is up.** Of what was due while it was
  down, the last moment of each still begins, within the time that its
  [`late`](ch11-03-watchers.md) allows (a quarter of an hour, if it does not say).
- **On the server's own routes, roles are announced, not proved.** `/runs` and the rest check the token (the
  operator's, or a tenant's own, which opens that tenant alone); the calling
  application says who is acting. A door that is
  [`signed_in`](ch15-02-serving.md#callers-who-signed-in-signed_in) knows the person from a token that was signed for them,
  and its page signs them in. The page that shows every run (`--view yes`) still asks for the server's token.
- **Money is limited by the policy only.** A workflow's own `budget` is still
  in credits and time.
- **A run that died holds its lock** until it is played again or a person lets
  go of it ([Locks](ch12-04-locks.md)). Between machines, a lock is held on NATS
  and nothing else, and while NATS does not answer nobody is let in.
- **No realtime voice.** A recording is heard whole and an answer is spoken whole, one
  turn after another. For a call where people talk over each other, put a realtime
  service in front, and let it begin the workflows by HTTP.
- **An open task needs every candidate to pass** before one is picked.
- **In a test, a spawned or signalled workflow is recorded, not played.**
- **A judge is as good as its model.** On this machine, models under 3B
  were not good judges (one said yes to every wrong result it was shown):
  `leash test --holes ask` measures the one a program has.

SPEC [§14](https://github.com/nooticr/leash/blob/main/SPEC.md#14-what-this-version-does-not-do-yet) has the full list.

## The specification's list

<!-- spec:begin "14. What this version does not do yet" intro level=3 -->

### 14. What this version does not do yet

- **Workspaces** ([§8](https://github.com/nooticr/leash/blob/main/SPEC.md#8-people-and-access)): a rule of a policy (`rule refunds for
  payments.refund`) does not cross from one member to another, and will not:
  it speaks of the calls to its member's tools, its bounds name its member's
  roles, and what its people set of it is kept on its member's board, so in
  another program it would hold tools that are not there, or one setting would
  govern two boards. Each member writes its own. Nor does a set of house
  `rules`, which may `check` its member's tools. What members share is the
  shape of data, the signals that carry it, rubrics, `fn`s, rules that are
  conditions, traits, and the methods of the types they share. `leash
  plan`, `run`, `team`, `schedule`, `notes` and the like take a member, not the
  workspace; there is no organization-wide `team` block, figure or policy (each
  member has its own). `leash serve <workspace>` reads the members once, as it
  starts, as `leash serve <program>` reads its program: a changed member is
  served after a restart, and the runs of the old one go on under the version
  they began on. Each member's server holds loops (schedules, its inbox, its
  tenants) over its folder of runs that cannot yet be handed to a newer one in
  the same process. (Servers of separate processes do share a folder: [§12](https://github.com/nooticr/leash/blob/main/SPEC.md#12-the-server), "In
  production".) A member started alone, outside its workspace's process, tells nobody
  else.
- **Runs that go on for ever** ([§6](https://github.com/nooticr/leash/blob/main/SPEC.md#6-order-loops-and-branches)): `begin again` begins the next run on the version
  the program is served in, and hands it inputs and signals, nothing else: what is
  carried in a queue, a note or a lock is the board's, and stays there. A run that
  another waits for (`run`, `await`) cannot go on in a fresh one.
- **Pages** are drawn from the program (`page: yes`, `leash serve --view`): their words are its
  labels and comments, and there is nothing to say of their layout, their colours or a form of
  several steps. That is a page of the application's own, over the endpoint.
- **Files sent by a caller** come in the call, 11 MB each at most: there is no upload in
  parts. What is larger is given by its `https://` address. Nothing under `out/files/` is
  deleted by the engine: how long files are kept is the server's to say.
- **Packages** ([§1](https://github.com/nooticr/leash/blob/main/SPEC.md#1-a-program)) come from git or from a folder: there is no registry. A
  range of versions takes the highest tag in it on its own: two declarations
  of one package whose ranges take two commits are refused, not reconciled
  to a version both would take. A package brings no state or
  knowledge, takes nothing from a workspace, and begins no workflow on its
  own. The machine's cache of packages is trusted as the engine wrote it
  where no lock names the commit (`~/.cache/leash`, as the servers it builds
  are).
- **Assurance.** The journal's chain shows an edit, and the head kept beside it
  a journal cut back; neither shows a journal cut back together with its kept
  head (deleted, or put back to an older one), nor one rewritten whole and, if
  it is not signed, chained again ([§11](https://github.com/nooticr/leash/blob/main/SPEC.md#11-how-a-task-runs)): send the head elsewhere and give it
  back with `--head`, or sign. `leash policy check`
  replays `limit money … per day` over the runs it is given only, and a gate
  that reads what a journal does not hold is left unsettled ([§8](https://github.com/nooticr/leash/blob/main/SPEC.md#8-people-and-access)). `eval live` scores finished runs with one yes or no per criterion; no
  score is a number, and a run that is not in the share is never scored ([§9](https://github.com/nooticr/leash/blob/main/SPEC.md#9-tests-checking-the-whole-loop-inside-the-language)).
- **Policy for agents, windows and people** ([§8](https://github.com/nooticr/leash/blob/main/SPEC.md#8-people-and-access)). A person is a name the
  caller gives (`--who`): the engine tells people apart by it and does not
  prove who they are; that is what stands in front of `leash serve`, or a door
  that is `signed_in` ([§12](https://github.com/nooticr/leash/blob/main/SPEC.md#12-the-server)). A
  window is a fixed slice of time unless it says `sliding`, and a fixed one
  lets a burst across a boundary be twice the limit; a judge's turn is paid
  for in a run's money and is not counted in a window; `business_hours`
  knows the holidays it is given, no country's calendar, and is for the
  policy's gates only. The compiler follows an agent to
  where it is named, handed, chosen or escalated to; an agent behind an
  expression it cannot see through is every agent of the program. A line of
  a `policy for` that asks a person (`approve`) does not stand in for the
  program's own `approve` where the rule about text from outside asks for
  one ([§3](https://github.com/nooticr/leash/blob/main/SPEC.md#3-tools-and-the-applications-code)). Two limits over windows that both hold a call count it on both
  or on neither; a person's no, or a rule's `never`, comes after them, and
  the count is not given back.

- **Memory, knowledge and sessions** ([§3](https://github.com/nooticr/leash/blob/main/SPEC.md#3-tools-and-the-applications-code), [§8](https://github.com/nooticr/leash/blob/main/SPEC.md#8-people-and-access)) are the first form of each.
  A recall by meaning (`cases similar(q)`) and an `index: meaning` compare
  every subject or passage with the question each time, in the process:
  their vectors are kept on disk beside the board, but nothing is indexed for
  a nearest-neighbour search. A passage that holds a kind denied to the embedding model stops
  every search of its source until it is taken out: the policy refuses the
  whole batch rather than compare without it. The one embedding model of the catalogue was served for real once
  (`tests/live.rs`: fetched, built with `llama-server`, and it found the one
  passage of three that answers a question sharing none of its words); how
  well it recalls beyond that is not measured. A knowledge source is read when the program is, whole: very
  large corpora belong behind a tool (`from tool`), not in the program's
  folder. A session that
  is `summarized` keeps what leaves its window until a task the program runs
  summarizes it; the engine decides neither when nor how. Erasing a memory takes the subject out of the journals of finished
  runs under `--runs`, not out of copies of them made elsewhere, and not out
  of what a task made of it (a reply that quotes it), which the run's own
  `keep journals` and `redact` hold. A memory's blank value needs every
  field to have one (a text, a number, a list, a map, an optional type).
- **Data in flight, egress and injection layers** ([§3](https://github.com/nooticr/leash/blob/main/SPEC.md#3-tools-and-the-applications-code), [§8](https://github.com/nooticr/leash/blob/main/SPEC.md#8-people-and-access)). The detectors
  find what looks like an email, a phone number, a card, an IBAN or a social
  security number; a name, a street or a customer number they have no shape
  for pass, and a labelled field (`pii`) is followed by the compiler only
  where a value's type is known. Names and addresses are left out on purpose:
  no pattern tells a name from an ordinary word ("Rose", "Mark"), an
  address's form changes with each country, and a model that found them would
  be a judgment that differs from run to run, and would read the very text
  `mask` keeps from models. Label the fields that hold them (`pii`) instead. A turn is held to what the policy says of the
  agent that makes it, not of a model behind it that another program chose;
  `mask` and `deny ... to model` read what the engine sends, not a `remote`
  agent's own tools or what a provider logs. `egress` holds the requests the
  engine makes for the program: not what a tool's server does, and not a
  model provider's default address. Behind an HTTP proxy a resolved address
  is checked and not pinned (the proxy resolves the name). `spotlight` lowers
  the chance that an injection works, by a measure the literature gives and
  this engine has not made on its own models; `quarantined` is a declaration
  the compiler holds, and a quarantined agent's words are untrusted, not
  safe. The lint of a task that can leak does not see a value built from
  several pieces by an `fn` it cannot follow.

- **Buying** ([§3](https://github.com/nooticr/leash/blob/main/SPEC.md#3-tools-and-the-applications-code): `ucp`, `mandate`, `x402`, `oauth`) was tried against stand-ins
  written from the published specifications, whose signatures other libraries
  checked. No real shop, bank, wallet or network has taken a payment from it.
  Shops are spoken to over MCP only, and requests are not signed (HTTP Message
  Signatures). A mandate is for a purchase a person has just agreed to: none is
  given ahead for an agent to use alone, and a buyer's own wallet cannot sign.
  `x402` is version 2, the scheme `exact`, by EIP-3009 transfers.
  People sign in to a service themselves (`account: per person`): tried against a stand-in and in a browser, with no real service. No rate of exchange, tax, duty or sanctions list
  is in the engine: they are a service's to give (`examples/cross-border`), and
  whether a payment is lawful is for whoever runs the program.

- **Message brokers** ([[§12](https://github.com/nooticr/leash/blob/main/SPEC.md#12-the-server)](#12-the-server), `events`). Tried for real against mosquitto (MQTT 3.1.1 and 5), NATS with
  JetStream, RabbitMQ (AMQP 0-9-1 and 1.0, STOMP), ActiveMQ (AMQP 1.0, STOMP), Kafka, Pulsar, Redis and Mercure hubs, and against a schema registry, on one machine; Amazon SQS
  and SNS against a stand-in, Google Pub/Sub against Google's own emulator, Anypoint MQ against a stand-in written from what MuleSoft publishes, Azure Service Bus against nothing. A token (`oauth`) was taken by RabbitMQ, Kafka and Pulsar, given by a stand-in. What is heard is given at least
  once, never exactly once; a partition added to a Kafka topic later is read from its end. JMS, Solace's and IBM MQ's own protocols
  are not spoken: the brokers speak AMQP 1.0 or STOMP too, or a gateway stands between.
- **Containers** ([[§3](https://github.com/nooticr/leash/blob/main/SPEC.md#3-tools-and-the-applications-code)](#3-tools-and-the-applications-code), `image:`) are run by Docker or Podman on Linux. They have no network or the
  whole of it, not a list of hosts, and a folder of the program's as a volume, not a named one.
- **Sign-ins** (`oauth`, `signed_in`, `introspect`, [[§3](https://github.com/nooticr/leash/blob/main/SPEC.md#3-tools-and-the-applications-code)](#3-tools-and-the-applications-code), [[§12](https://github.com/nooticr/leash/blob/main/SPEC.md#12-the-server)](#12-the-server)) were tried against stand-ins written from the
  published standards, and with no company's own identity provider. An answer of `introspect` that is itself a signed token (RFC 9701) is not read.

- **Signed requests** (`aws`, `oci`, [[§3](https://github.com/nooticr/leash/blob/main/SPEC.md#3-tools-and-the-applications-code)](#requests-that-are-signed-one-by-one-aws-oci)) were held to the clouds' own libraries for Python, on 3,400 random requests, and sent to
  stand-ins; no service of Amazon's or Oracle's was asked, nor a model that a cloud keeps. The signatures are the same, but for a path of S3 that holds one of `+ ( ) , : = @`: it is encoded as Amazon's rule says,
  where the library leaves it as it is.

- **Versions are kept beside each journal's folder**, one copy of a version
  for each folder of journals (a program played from several `--journal`
  folders is copied to each), and a kept version is read by the engine that
  reads it: an engine that later refuses a program it once accepted leaves
  the runs on it as they are, with the reason. A run waiting for something
  other than a question or a `wait` (a task handed to a remote agent) is not
  at a waiting point: it is moved when it has come to one.

- **Skills are read, not run, and not measured.** An agent loads a skill
  when it decides to: whether a given model decides well (loads the right
  skill, and reads the file its instructions point to) has not been
  measured here, and `expect loaded` checks a scripted run, not a model.
  Of the front matter only `name` and `description` are used (`allowed-tools`
  and the other keys are read past, never honored: what an agent may call
  is the task's `tools:`), a skill folder is not reread while a program
  runs (edit it, and the program is another version), and a skill's script
  is run only as a tool the program declares ([§2](https://github.com/nooticr/leash/blob/main/SPEC.md#2-agents), Skills).

- **The short forms** shorten what is written, not what a model can be
  held to: a task written as a call is held to its type and to having
  something in it, and `leash test` reports it as such. Played for real on
  a 3B model, the cookbook's chain written this way was as wrong as its
  Python (five tables in five unsorted or short of a metric, none said
  so), and its router sorted worse than the Python's; a typed result did
  bring back the code and the plan that the Python's tags lost about one
  time in two (compare/README.md). On Claude Haiku 5.5 the same short
  programs were right wherever the Python was, and a little more (every
  reply opened as its team's rules ask, where three of the Python's
  fifteen came back in bold): what a larger model gets right, it gets
  right in either. A chain over a list of prompts whose length is not
  known when the program is written is a `for` whose items read
  `previous(...)` ([§6](https://github.com/nooticr/leash/blob/main/SPEC.md#6-order-loops-and-branches)).
- **What is proven, and what is not.** Played for real on two models
  (compare/README.md): programs that write their checks ended right or
  said they had failed, every time, where the published Python and the
  short forms ended wrong without a word. Python with the same checks
  written by hand did as well to one run in twenty-five, in as many lines
  plus a helper of 58: on those five workflows the checks do the work, and
  the language spares the helper and its first mistake. It costs 250 to
  400 tokens more a call than the Python, and a reader who does not know
  it reads two things in ten wrong from the file. What it has that a
  helper has not (a run that goes on from its journal, people asked in the
  middle, tools held to a contract) was tried once, on a run killed
  halfway; no comparison measures it yet. Nobody but its author has
  written a workflow of their own in it.
- **A workflow of real size** (compare/complex: twenty calls, a person
  asked twice, parallel branches, a review loop) was written in Leash, in
  Python and in LangGraph, and played sixty times. The three were right
  whenever they ended and said so when they did not; Leash's requirements
  took 8 lines where the others took about 100, and it cost 20 to 50% more
  tokens. What it could not say then (a `repeat` inside a `repeat`, a round
  that reads what the round before was answered, a test that answers each
  item of a loop its own way) it says since ([§6](https://github.com/nooticr/leash/blob/main/SPEC.md#6-order-loops-and-branches), [§9](https://github.com/nooticr/leash/blob/main/SPEC.md#9-tests-checking-the-whole-loop-inside-the-language)).
- **House rules** ([§2](https://github.com/nooticr/leash/blob/main/SPEC.md#2-agents)) hold text results. A task whose result is a record or
  a list is held by its own checks alone; a rule for the text fields of one is
  a `rule` or an `fn` the task's `ensure` calls. Where the agent of a task is a
  value that only the run knows, the rules are written into the task when it
  runs: held and on record as any, but `leash check` and the holes `leash
  test` finds read them only where an agent is named. The language of a text is
  told from its script and its function words: nine Latin-script languages and
  nine scripts, no more, and a text of fewer than two such words is not told
  (`und`), which `in_language` lets through. `moderate` and `injection_scan`
  are only as good as the service behind them: a verdict is a service's word,
  and `ensure` on it holds a reply to that word, not to what the reply means.
  `seed` is the provider's best effort; `limit tokens` counts what providers
  report and does not stop a turn already begun.
- **Large texts.** `.pieces` counts words, not the model's tokens: leave
  room. `examples/report` was played once for real, on 1,700 words of
  notes and a 3B model: three pieces read side by side, a report with its
  three headings at the first attempt, every check passed, and a summary
  that left out the quarter's main figures. Its checks hold the form of a
  report; what a report must not leave out is the program's to say. An answer cut at the model's limit is refused, not continued: the
  program raises the limit or asks for the text in parts. A text file
  imported with inputs is read as the `fn` it stands for; the language
  server does not rename its inputs inside the file. `leash explain` shows
  what the tests play: a task no test plays is not shown.
- **Choosing a model** is a report and a person's edit: the `choice` of an
  `against` names an agent, the program still says in the file which one
  does the work, and nothing picks an agent by a run's own confidence or
  price while it plays (a task goes up to another only by `escalate to`).
  The `context` check estimates at four characters a token and so lets
  through a first turn that is a little too long for a model whose tokens are
  shorter (code, other scripts): the server's refusal is then the only one.
- **A conversation that outgrows its model** loses answers of tools and nothing
  else: what the agent itself wrote stays, the texts it gave its tools
  included, so one that writes long files through them can still fill its
  room. Nothing is summed up by a model. It was tried against stand-ins, with
  the refusals the providers document, and on one real model, Qwen2.5 3B with a
  `context` of 4096: three runs of ten to fourteen turns, each of which let go
  of old pages twice and ended with the right parcel. Without a check on it, the
  same model once handed in a number no page held: a value copied from what
  tools answered is held to `ensure worked_out.contains(parcel)`.
- **A `trial`** was tried on hundreds of runs of stand-in models, and on no
  customer.
- **`leash tune`** was tried on two small models running here, Qwen2.5 0.5B and
  3B, on up to eighty messages written for it, and on no paid model. It searches
  one text at a time, not those of several steps together. On the 3B and eighty
  messages, the examples it chose held on the forty held back, in two searches
  (34 right against 25, and 35 against 23); of the eight texts the 3B wrote
  itself none did better than them. On the 0.5B nothing held.
- **An eval's cases are not the customers.** An `against` measures an agent on the cases it is given: a model that holds
  its bars on them may not on emails unlike them (compare/care/README.md).
- **`migrate`** refuses as soon as a played step moved or was rewritten: that
  is the rule, not a gap.
- **Server.** HTTPS takes one certificate, read as it starts: no SNI for
  several names, no client certificates, and a renewed certificate is served
  after a restart. A tenant token is checked against a file on each call (one
  read, no cache), and the store is written by one process at a time: two
  servers that issue tokens for one tenant at once can lose one of them.
- **NATS.** No cluster discovery (the addresses listed are tried in turn), no
  TLS-first handshake (`handshake_first`), no certificate revocation checks,
  and the seed of an NKey is read into memory as a whole, not locked there.
- **An endpoint** has one token, not one per caller, and its limit is per
  address: behind a proxy that hides addresses, per proxy. Nothing removes
  an exposed run but the owner: a caller stops its run, it does not erase
  it. A caller that waits is held by a thread of the server each.
- **Stopping a run** does not interrupt what has already left: a model's
  turn or a tool call under way is let to finish (up to its own time
  limit) before the run stops. The runs it began are stopped only when
  asked for, and not from an endpoint. A stopped run is not begun again.
- **A remote agent** does one turn: the whole task goes over, and nothing
  of this program's tools. What it asks is answered by a workflow
  (`questions:`), which is not told what the attempt before had answered. A
  run that is stopped while a question of the other side is open here tells
  the other side nothing: it waits as long as it does for any caller. The run on the
  other side is told to stop when the task stops waiting; if that word does
  not get through (the address is down, or it is an older server with no
  `cancel`), it goes on to its end unheard. In a test, a remote agent is scripted like any other and
  nothing is called.
- **The Model Context Protocol** is spoken in tools, resources and prompts, both ways: no subscriptions, completions or long
  tasks (its `tasks` extension).
  Its tools were tried against the official Python library, versions 1.30 and
  2.4, both ways, and against the official TypeScript clients, 1.32 and 2.6;
  the HTTP and SSE transport of 2024 against 1.30 of the Python library, both ways;
  its prompts and resources, and `leash mcp`, against those two clients; a
  server's resources, prompts and lists against the protocol's own example server, 2.5; and none of
  it against an assistant in service.
- **Webhooks** are held to the signature their service documents. Three were
  called with calls signed by the services' own libraries (Stripe's, GitHub's,
  Standard Webhooks'), Slack's and GitHub's against the examples they publish, and
  none by the service itself. GitHub and Shopify sign neither a time nor the
  delivery's id: who holds an old call could send it again under another id. A
  service that signs another way (Twilio, Discord, or Standard Webhooks with a public key) is not heard: something
  else must hear it, and say the signal.
- **CloudEvents** 1.0 are heard and sent over HTTP, in JSON, in its three forms, tried between two programs of
  Leash and against the examples the format publishes, and with no broker or cloud in service. Over MQTT (3.1.1 and 5), AMQP (RabbitMQ's and 1.0, with ActiveMQ), NATS, Kafka, Pulsar, STOMP, a Mercure hub and Redis they
  went through the brokers themselves on one machine. Google Pub/Sub was tried with Google's own emulator, Amazon's SQS and SNS with a stand-in (moto), a WebSocket with a service written with another
  library, Anypoint MQ with a stand-in; none in its cloud, and Azure Service Bus not at all. Over gRPC they are not spoken. Data that is no JSON is heard as a text, but for Avro and Protobuf.
- **Avro and Protobuf values** in an `events` block went both ways through each of those brokers, and through Kafka with Confluent's own Python library and a schema registry of Apicurio's. 24,000 random schemas and values of Avro
  were written and read as the library `fastavro` does. No registry in service was asked. Files of Avro, the marks of AWS Glue and Azure, and CloudEvents that are themselves in Avro or Protobuf are not read.
- **An OpenAPI document** a program names is held to: 5,585 requests of 190 published documents, written out by `leash tools add` and named by their operation, were the same request both ways.
  None of those services was asked. A schema's rules on a value (`maxLength`, `pattern`) are not held to there; a type kept in a schema ([§6](https://github.com/nooticr/leash/blob/main/SPEC.md#6-order-loops-and-branches)) holds to them.
- **gRPC** services are called, by their `.proto`. It was tried against the official server library for Go, all four kinds of call, with and without
  TLS, through a proxy, and against no service of a company or a cloud. A program is no gRPC server.
- **Agent2Agent** is spoken over JSON-RPC, not gRPC or plain HTTP, in versions
  1.0 and 0.3. It was tried both ways against the protocol's own Python
  library in both versions, and against no agent in service. Files go over and
  come back (11 MB at most). A program is called back by the agents it calls, and calls nobody back that called it. A card's signature is not
  checked, and what an agent says while it works is shown and not kept: its result is.
- **Untrusted text** is followed by what is written: names, fields, types,
  `fn`s. It is not followed through what a tool does with it behind the
  program's back (a tool that answers its own input back is a tool that
  should be marked `untrusted`), through a remote agent, which has tools
  of its own, or through a `handler`. The marks are the program's: text
  that nobody marked is read as trusted, and `.vouch` is believed. A model
  that reads untrusted text and hands in a choice can still be steered
  among the choices; the choices are the program's to make safe. A person
  asked to approve a call is shown what it holds, and a text can address
  that person as it can a model.
- **Money** is limited per run by the policy; a workflow's own `budget` is still
  in credits and time.
- **The analyzer** finds what is unused by the names written in the
  program: two things of one name in two modules hide each other's
  silence. It does not say that a `_` arm would take a shape added later,
  nor that an arm's name is never read.
- **The language server** cannot see a shape's name inside a longer text
  (`"it was {verdict.is}"` compared with `"it was Answer"`): a rename of
  the shape leaves that text as it is, and no check will say so. It follows
  a field read off a name the workflow binds, not off any value: `.name`
  read of two types in one step, one of them the result of a call, is
  refused until the value is named. A field that a spread brings into
  another type (`Contact { ...lead, email: e }`) is two fields of one name,
  and is refused: rename both types' field by hand. A tool is not renamed:
  one served elsewhere has the name its server gives it, and one an `api`
  declares is refused with the reason. Completions
  know the type of a name, not of every value: after a call or `x => x.`
  they offer every field and method. A run begun under the old names is
  resumed under them: rename between runs.
- **Models that hear, speak and draw** are asked once a task and are not
  stopped mid-request. A recording or a picture is known by its file's name
  and first bytes: how long a recording is, how large a picture, and what
  either holds are not things an `ensure` can ask yet. One recording goes
  in and one file comes out: no picture is read, none is edited, nothing
  is streamed. **A conversation by voice is one turn after another**, heard,
  answered, then spoken: no sound comes in or goes out while it is still being
  said, nobody is spoken over, and no realtime model (one connection that
  hears and speaks at once) is spoken to. A file made by a run stays under `out/` until someone
  removes it. The default way to serve each kind is the one its server's
  own documentation gives. Every model of the catalogue was run for
  real once, on servers the engine built on Linux, on a processor: what
  each is good for beyond one task of its kind is not measured. `Audio` and `Image`
  are names of the language now: a program's own type takes another.
- **The smallest models** write a sentence and sort a message into kinds.
  Asked for a record with a judgment in it, SmolLM2 360M fills its texts
  with lines of the task (a check's words as the reason): the engine now
  refuses those ([§5](https://github.com/nooticr/leash/blob/main/SPEC.md#5-ensure-what-ready-means)), and the task fails where it used to pass. Qwen2.5
  0.5B answers a memo beside the point three times in eight. They are there to try a workflow
  end to end in seconds: a 1.5B model is the smallest that did every task
  it was put here, sixteen times in sixteen.
- **What is learned is text, and what links it to a person is a heuristic.**
  `lessons` keep the refused result, the reason and the owner's words, nothing
  more; they do not make a model better at what it has no words for, and a
  reason that is not understood is shown as it was said. `leash learn` and `leash
  judges` link an owner's answer to a judge's verdict by the text of the result
  (the `show` of a question holds the output of an earlier task), so a result
  the owner saw changed beyond that (a summary, a different field) is not
  counted; grouping uses a fixed list of phrases and shared words, in English,
  and misses a reason said in other words. A rubric asks each judge each
  criterion in turn, so its cost is the criteria times the judges asked.
  There is no alert from inside a run when a judge drifts (`leash judges
  --check yes` on a schedule is the way), and nothing applies a proposal by
  itself: that is the design.
- **A judge is as good as its model, and a small one is not good.** Five
  criteria, two right results and two or three wrong ones each, asked as
  the engine asks a judge (the 3B and 4B models half as many times):

  | Judge | right results accepted | wrong results refused |
  |---|---|---|
  | Qwen2.5 0.5B | 32 of 40 | 16 of 56 |
  | Gemma 3 1B | 40 of 40 | 0 of 56 |
  | Qwen2.5 1.5B | 23 of 40 | 45 of 56 |
  | Qwen2.5 3B | 12 of 20 | 26 of 28 |
  | Gemma 3 4B | 14 of 20 | 23 of 28 |

  Gemma 3 1B says yes to anything. From 1.5B up, three plain criteria
  ("the reply answers this memo") were judged right nearly every time,
  both ways; a criterion said in the negative ("the note promises
  nothing") had its right results refused by every model that could say
  no. Six other ways of asking were tried and none is better on every
  model, so the question is as it was. `leash test --holes ask` measures
  the judge a program has. A judge is asked through the task's own
  agent unless `ensure judge by <agent>` names another: a stronger model can
  judge what a small one writes, and say why it says no ([§5](https://github.com/nooticr/leash/blob/main/SPEC.md#5-ensure-what-ready-means)).
- **Candidates, cascades and sampling are as plain as they look.** The
  candidates of `best of` are made one after the other, not side by side; a
  cascade's "not sure" is what the judge says of itself, which a small model
  does not say well; a sampled judge is spared by the runs' own ids and the
  figures on the board, so it needs a board that lasts between runs (the
  command line and the server keep one); and a judge that is shown pictures
  can only be as good at them as the model behind it ([§5](https://github.com/nooticr/leash/blob/main/SPEC.md#5-ensure-what-ready-means)).
- **What a test says the checks let through** is four kinds of wrong
  result, for texts only, against the checks of a task. Five examples
  (`agents`, `company`, `outline`, `outreach`, `triage`) show other parts
  of the language and are as they were: `leash test` says what theirs let
  through, and `handoff` keeps one text (`out.lead.reason`) that no
  check reads.
- **A server the engine builds** is one version, the one written in the
  engine: a newer model that needs a newer server waits for a newer
  engine, or for `LEASH_BUILD=latest`. A server built earlier is kept when
  the engine moves on, until `leash prepare --rebuild yes`. The build and
  everything it fetches need the network, once.
- **What was run, and what was not.** On Linux, with the machine's own
  compiler: the three servers built by the engine at the versions it
  names; every model of the catalogue played on them
  (`cargo test --test live -- --ignored`); `examples/studio` played from
  its recording to its picture; and the image `leash docker` writes for
  `examples/start` built and run, its server built inside the container
  at the first run. With the engine's own tools instead
  (`LEASH_TOOLS=own`: CMake, Ninja and Zig's compiler, fetched by the
  engine), the three servers were built too, and a model of each kind
  played on them: a minute and a quarter for `whisper-server`, three for
  `llama-server`, three and a half for `sd-server`. A build for a
  graphics card, and
  its fallback, were
  played against a stand-in on a machine with no card: no server was
  built for Metal, CUDA or Vulkan. The suite was played as a Windows
  build under Wine, on Linux; on a real Windows and on a Mac nothing was run
  (for a Mac, everything compiles): `.github/workflows/ci.yml` plays the suite
  and the real servers on the three systems when it is let to. A server the engine started ends
  with it, however that ends: on Windows all that a run started does. On a processor a
  large drawing model takes minutes a picture (six for `sd_1_5` on four
  processors): a drawing is waited for an hour, any other model ten
  minutes.
- **The page of `leash serve --view yes`** is played by a test in Chromium
  (`tests/view_page.js`): lists, answers, refusals, a stop, a phone's width,
  a token, hostile text. Firefox and Safari have what it uses, by their
  documentation, and it was not opened in them. It does not show the queues,
  the schedules, the versions or a `trial`, and a queued call is approved
  there as it stands, not edited.
- **Types** of values that come from outside (context, tools, what a model
  hands in) are checked when they arrive, not before.
- **Borrowed from Rust, and what was left there.** A trait is not a type:
  there is no `dyn`, no list of things that only share a trait; what may be
  one of several things is an `enum`. A trait takes no type, inherits from
  no other, and holds methods only: nothing without `self` (`Lead::new`),
  no constant. An `impl` of a type that takes types is for all of them and
  asks nothing of what they are given (`impl<T: Describe> Page<T>` is
  refused): an `fn` that takes the page says what it needs. There is no
  `impl` for a list, a tuple or what may be none. A program's method does
  not take the name of one of the language's own, takes its values in
  order, and is not given `x => …`: a function is not a value. The types a
  type is given are never written where a value is built (`Page<Lead> { …
  }`): they come from the values, or from the type the value is held to
  (`let p: Page<Lead> = …`); a type nothing settles (`none_of()`) holds
  whatever it is given. An `fn` that asks something of a type is written
  out once for each type it is used with, 500 at most, and types are given
  types 24 deep at most. A value at the level of the file is an `fn` that
  takes nothing. An `fn` is not named directly where an agent works; give
  what it gives a name first.
- **Computing without a bound** ([§6](https://github.com/nooticr/leash/blob/main/SPEC.md#6-order-loops-and-branches)) is Turing complete with these costs. Inside
  an expression a value is shared, not copied: an `fn` that hands a long
  list, a record or a chain (`enum Cells`) to itself pays the same at each
  call however long it is, and so does what it makes of one with `.skip`,
  `.take`, `.at`, `.slice`, `+` or a pattern. What goes through a value
  still pays its length each time: `.contains`, `.map`, a text read by
  `.slice` or put together with `+`, and `.with` on a map, so that a map
  made one key at a time by an `fn` pays for all its keys at each
  (`.to_map` makes it at once). A value is copied where it enters an
  expression from the run and where it leaves it (a `let`, a `return`, an
  argument of a step). What leaves may have 2 000 values inside one another
  at most (a chain of so many cells): past that the run fails and says so,
  and the expression gives what is read from the value instead. An `fn` that calls
  itself is held to `limit depth` and to nothing else, wherever the call
  stands: in a method's own argument too (`kids.map(k => walk(k))`), and in
  a chain of methods. Only a default that asks for itself, and rules inside
  rules, are played by the engine's recursion and stop at 200 deep,
  whatever the policy says. The journal of a loop with many rounds is not compacted
  (one line a round, kept for the audit), and a run resumed walks it again
  from the first round. `repeat until` has no `while` beside it, and a
  workflow runs itself only where it says how deep (`depth: 4`, [§6](https://github.com/nooticr/leash/blob/main/SPEC.md#6-order-loops-and-branches)).
- **A tuple** holds two values or more, and no agent.
- **A type that holds itself** is described to a model two levels down, then
  in words.
- **What may be none** is known to be there by the way the question was
  written: `pick(leads, 1 + 1)` is not known from a question asked of
  `pick(leads, 2)`. Two values that may both be none are not
  compared with each other before one is settled.
- **A value inside a text** holds a text of its own only on one line.
- **Schedules** are begun by `leash serve` only. Of what was due while it was down,
  the last moment of each is made up for, and only within its `late` (a quarter of an
  hour, if it does not say). Their time limits are looked at when a run is
  looked at: by the server every half minute, by the command line when a run
  is played again.
- **The server's roles** are those the calling application announces; the
  server checks the token, not who is behind a role.
- **A spawned or signalled run** tells its own people when it fails; the run
  that began it is not told.
- **An open task** fails if one candidate cannot meet the task's checks: all N
  must get there for one to be picked.
- **An empty text** is refused as a task's whole result, not inside a record
  or a list.
- **A tool's contract**: its types and the server's own schema are not
  compared when locking, only the names of the arguments. An `api` tool
  written with no `input` takes nothing: an agent's call that gives it
  something is not made.
- **The lock** covers what a server says of a tool, not what the tool does;
  and a server that cannot be reached stops a locked program from running.
- **`approve`** covers the calls agents make, not the `check`s the engine makes
  in an `ensure`.
- **In a test**, a workflow begun by a `spawn` or a signal is put on record and
  not played.
- **Where an agent goes** is followed by name, not by position: of a list
  of agents, any item may be any of them, and of a record, any field. A
  task that rests on `desk.worker` asks an `on fail` of every agent `desk`
  holds.
- **A hook's message** is checked for names that exist nowhere in its
  workflow, not for whether each is there yet when the hook is played: a
  name produced further down shows as `{?}` until then.
- **Code the model writes** (`run_python`, `run_shell`, `run_js`) runs
  only on Linux, where the engine can give it user and network namespaces
  of its own; elsewhere it is refused, never run unconfined. It is kept to
  its folder only where the kernel has Landlock; code on the program's
  files (`sandbox { root }`) needs it. A process it leaves running that
  clears its environment and makes a user namespace of its own escapes the
  engine's stop, as a `cli` program that clears its environment does. What a task's tools
  answered (`worked_out`) is counted as given by a check, whatever a tool
  printed: a model that prints a number counts it as worked out. Played
  for real, given `run_python` and told to use it, Claude Haiku 5.5 still
  wrote a difference from its head in one run in ten, three attempts
  running; the check refused it each time (compare/race/README.md).
- **Streaming** covers models reached through the Anthropic and OpenAI
  APIs; a local model in JSON mode and the models that hear, speak or draw
  answer whole. A turn read back from the journal after a crash is not
  streamed again.
- **`isolated`** sets an item aside when it fails, and tells an item's
  failure from one every item will meet only when the loop says `trip`, and
  then only by counting: a rule of thumb, not a diagnosis. A loop that says
  nothing pays for every item while a service is down, and ends `done` with
  them all in `lost` (who decides is told how many only when nothing reads `lost`). A service down for one
  item in three never trips `trip 5`; four short items all failing never
  trip it either; and real, separate failures that happen to come five in a
  row fail the run. In a `parallel` loop a slow item near the front of
  the list holds the count, and up to the loop's width plus its count of
  items behind it are begun before it ends; a loop without `trip` begins
  its items as fast as its width allows, as before. The run's own limits are not set aside. What an item had yielded before it failed is dropped with it. An
  item set aside is not tried again by a resume.
- **Locks** ([§8](https://github.com/nooticr/leash/blob/main/SPEC.md#8-people-and-access)) are held between the processes that share a runs folder; a
  `public lock` of a workspace is held between all its members, on NATS where
  they are on several machines. One NATS server is one place: if it loses its
  disk it forgets who holds what, and while it does not answer nobody new is let
  in. A run that died keeps what it held until it is played again
  or a person lets go of it, since the engine cannot tell a dead run from a
  slow one. The order the compiler holds is that of locks: a `hold` around an
  `ask`, a `wait for signal` or a tool that waits in its turn is not refused,
  and keeps the others out for as long as that takes.
- **`race` and `first N`** ([§6](https://github.com/nooticr/leash/blob/main/SPEC.md#6-order-loops-and-branches)) let go of a model's turn, not of a tool call:
  one that has been sent is waited for, however long it takes, and the run goes
  on after it. What a way did outside is not undone. Neither a race nor a loop
  may be left with `break` from inside one of its ways. In a `parallel`, a step
  that fails stops the others where they are: a wait, a question or a model's turn ends, a call
  already sent is waited for, and no later step begins.
- **A workflow that runs itself** says how deep (`depth: 6`, 32 at most): work as deep as
  its data goes through a `queue`, or an `fn` that calls itself.
- **`now()`** is read to the second, or with `now("ms")` to the millisecond; the moment of a signal is to be carried
  in its value where a run compares the two.
- **A parked `wait`** goes on when something plays the run again: `leash
  serve` within half a minute of the moment, or `leash run` by hand. A
  run played by nothing waits past its moment. `wait` is not a calendar:
  10 years at most, no time of day, and the moment is counted from when the
  step first ran.
- **A trace** is made from the journal: by `leash trace` when asked, by
  `leash serve --trace` some seconds after each step ends. A step that is
  still going is not sent by the server (`--trace-events yes` tells that it began), and is marked open by the command;
  exported again a run gives the same ids, which a collector may keep twice.
  It carries no prompt and no answer of a model unless `--trace-words yes`.
- **A fork** is a new run of the same program; a fork of a run played with
  another version of the program is refused like any resume. A forked run
  asks the model again whatever comes after the point it went back to:
  what the run it came from was answered there is not reused.

<!-- spec:end -->
