# Versions and migration

A run can wait for days: for a person, for a `wait 90d`, for a signal. In
that time you will change the program and deploy it again. Two things must
not happen then. A parked run must not wake up in a program whose steps
have moved under it, reading an answer at an address that now means
something else. And you must not be stuck with every old run on old code
forever, when the change you made does not concern them.

Leash handles the first by keeping, beside the journals, the exact version
of the program each run began on: **a run finishes on its own version**. It
handles the second by **migration**: a parked run can be carried to the new
version when the compiler proves the move is safe, by a person, or by
itself when the program's policy says so.

## Every run keeps its version

*Listing 15-8: a refund that waits ninety days for the parcel (refunds/main.leash)*

```leash
use roles { owner, support }

workflow refund(order: Text) -> Text {
  access { run: [support, owner]  decide: [owner] }

  ask owner -> approve_refund: Approval { label: "Refund this order?"  show: order }
  wait 90d
  ask owner -> parcel_back: Approval { label: "Did the parcel come back?"  show: order }
  return "refund of {order} closed"
}
```

Begin two runs. The first is approved and parks on the `wait`; the second
parks on the first question:

```bash
leash run . refund order=A-17 --as support --journal runs/a17.jsonl
leash answer runs/a17.jsonl 1.1 approve --as owner
leash run . --journal runs/a17.jsonl
```

```text
-- resuming: 4 event(s) already in the journal
#5    1.1           approve_refund   ask.done            
#6    1.2           wait             wait.started        for 90d
-- waiting: a `wait` until 2027-03-14 19:41 UTC; `leash serve` goes on with it then, or play it again with `leash run <program> --journal runs/a17.jsonl`
```

```bash
leash run . refund order=B-2 --as support --journal runs/b2.jsonl
leash versions . --runs runs
```

```text
c55b8ec8dd3b  2 live, 0 ended  kept 2026-12-14 19:41 UTC  newest: new runs begin here
    a17
    b2
```

When a run is played for the first time on a version of the program, the
engine copies that version into `runs/.versions/<plan>/`: the `.leash`
files, the texts they import, the folders of their skills, the `tools.lock`
and `models.lock`, each with a checksum. A version is named by its plan, the
hash of its words, so all the runs of one version share one copy. The data
the program works on (the files its tools read and write) is not copied.
`leash versions` lists the versions kept, newest first, with the runs on
each.

Now edit the program. The second question gets new words:

```leash,fragment
  ask owner -> parcel_back: Approval { label: "Has the parcel come back to the warehouse?"  show: order }
```

The runs do not change. `leash status` on the first says where it stands:

```text
plan c55b8ec8dd3b   run: waiting   6 event(s)
version: an earlier one (the program is now 12215760ba72): the run finishes on it; `leash migrate . runs/a17.jsonl` moves it if what it waits for is in the new one
cost: 0 model turn(s), 0 tokens in, 0 out, 0 tool call(s), 0 attempt(s) refused, 0.0s busy
1              ● refund  running
1.1              ✓ approve_refund  done
```

`leash run`, `leash serve`, `leash cancel`, `leash audit`, `leash status`
and `leash fork` all read a run's own version, whatever the program is now.
A parked run resumes on it, hooks included; a stopped run is wound up on it;
an audit is made against it. **New runs** begin on the newest version: the
program as it is when the command or the server starts. Only the newest
version fires its schedules, listens to its signals and serves its exposed
paths.

## Moving a run: what the compiler proves

Keeping every run on its old version is always safe, but it means a
waiting run will ask the old question in the old words, and a bug you fixed
stays in it. `leash migrate` carries one parked run to the program as it is
now, when it can be done without changing anything the run has already
lived through.

The conditions, which the compiler checks step by step against the version
the run is on:

1. **What was played is the same.** Every step the run has played is still
   in the program, at the same address, written the same way, fed the same
   values and inside the same blocks: a loop that has begun, the branch an
   `if` took, a workflow `ensure` that passed, the type of an output, the
   settings and hooks of every workflow it has entered, and everything
   declared outside workflows (agents, tools, types). A `let` that stands
   before a step the run has played, or before the one it waits at, is the
   same too: the steps after it are to read the value the run went on with.
   What was said (`say`, `notify`) and a `wait` that is over may be worded
   anew. Everything not reached yet is free to change.
2. **What it waits for is there, and compatible.** At the same address, the
   same kind of step. For a question: the same role, the same name for the
   answer, the same kind of answer and, for a value, the same type down to
   its fields. For a `wait`: nothing more; its moment is on record and
   stays. For a `wait for signal`: the same step, written the same way.
3. **Whoever asks may.** With `--as`, the rule for stopping a run applies:
   whoever began it, a role that may run the workflow, or one that decides
   in it.
4. **Nobody is playing it.** A run being played is refused; it is moved
   when it waits.

Both runs pass after the first edit, since neither has reached the question
whose words changed. Now make a second edit, to the question the first run
has already answered:

```leash,fragment
  ask owner -> approve_refund: Approval { label: "Refund this order in full?"  show: order }
```

`--dry-run yes` asks without moving anything:

```bash
leash migrate . runs/a17.jsonl --as owner --dry-run yes
```

```text
this run cannot be carried over:
  `approve_refund` (1.1) was played, and has changed since
It finishes on the version it began on.
```

```bash
leash migrate . runs/b2.jsonl --as owner --dry-run yes
```

```text
it can be carried over: 0 step(s) already played are kept as they are, and everything it waits for is in the new program
```

The owner said yes to "Refund this order?", not to "Refund this order in
full?". Moving run `a17` would put on record an answer to a question that
was never asked, so it stays. Run `b2` has not been asked yet: it can be
asked the new question. Without `--dry-run`, the move writes one line to
the journal, `run.migrated`, with the plan it came from and goes to, who
moved it, and the proof. A move can be made again, to another version or
back. A run that has ended is not moved.

Over HTTP, `POST /runs/{id}/migrate` with `{as, dry_run}` does the same.

## Before deploying: `leash versions plan`

Asking run by run does not scale. `leash versions plan` asks for every run
not ended that is on an earlier version, and writes nothing:

```bash
leash versions plan . --runs runs
```

```text
version 272daf639261 (policy: migrate waiting runs never)
2 run(s) not ended are on an earlier version: 1 can move, 1 would stay
  stays     a17 (refund, from c55b8ec8dd3b):
              `approve_refund` (1.1) was played, and has changed since
  can move  b2 (refund, from c55b8ec8dd3b): 2 step(s) compared, waiting at refund/approve_refund (1.1); left as it is by the policy (`never`); the owner can still approve it
```

For each run: whether it can move and, if not, the compiler's reason; then
what the policy would do with it. `--json yes` gives the same as data.
`--check yes` makes it a gate for a deployment pipeline: it exits with 1 if
a run would be left on an earlier version, because the proof fails or
because the policy (`never`) keeps it there. Here both runs would be:

```bash
leash versions plan . --runs runs --check yes
```

```text
2 run(s) would finish on an earlier version
```

A run the policy puts to the owner (`ask`) is not counted: it is asked
about, not left.

## Moving by themselves: `migrate waiting runs`

The program says, in its `policy`, what is done with waiting runs when a new
version is deployed:

*Listing 15-9: waiting runs move by themselves, and the owner is told (refunds/main.leash)*

```leash
use roles { owner, support }

policy {
  migrate waiting runs auto
}

workflow refund(order: Text) -> Text {
  access { run: [support, owner]  decide: [owner] }

  ask owner -> approve_refund: Approval { label: "Refund this order in full?"  show: order }
  wait 90d
  ask owner -> parcel_back: Approval { label: "Has the parcel come back to the warehouse?"  show: order }
  return "refund of {order} closed"
}

workflow tell_the_owner(d: VersionDeployed) -> Text {
  on signal version_deployed as owner
  access { run: [owner] }
  say "{d.moved} waiting run(s) moved, {d.stayed} stayed, {d.proposed} wait for you"
  return "{d.member} runs {d.plan}"
}
```

```leash,fragment
policy {
  migrate waiting runs auto | ask | never  [for <workflow>, ...]
}
```

- **`auto`**: every waiting run the compiler proves can go on in the new
  version is moved; the others stay on theirs.
- **`ask`**: the same runs are proposed to the owner, and nothing moves
  until they approve.
- **`never`**: nothing moves by itself; only `leash migrate` moves a run.
  Saying nothing is `never`, so a program written before this line existed
  behaves as it did.
- **`for refund, intake`** limits a line to those workflows. A line that
  names a workflow beats one that names none; of several lines of one kind,
  the most cautious holds.

The proof is the one `leash migrate` makes, and nothing weaker. A run moves
by itself only if it waits at a question, a `wait` or a signal (a run cut
short goes on from where it is) and only if its own version was kept. The policy line
itself is not part of what a run is compared on, so a program can adopt it
and move its runs in the same deployment.

The plan now says what will happen:

```text
version 1fbc6fd5b2ce (policy: migrate waiting runs auto)
2 run(s) not ended are on an earlier version: 1 can move, 1 would stay
  stays     a17 (refund, from c55b8ec8dd3b):
              `approve_refund` (1.1) was played, and has changed since
  can move  b2 (refund, from c55b8ec8dd3b): 2 step(s) compared, waiting at refund/approve_refund (1.1); moved when the server starts
```

### When runs move

There is no hot reload: deploying is starting the server on the new program.
Runs are moved:

- **when `leash serve` starts**, before any run is played, so a run whose
  moment has come is played on the new version;
- **every hour**, for runs that have since reached a place they can be moved
  from;
- **when `leash versions migrate` is run.**

Start the server on Listing 15-9:

```bash
leash serve . --port 7744 --runs runs
```

```text
leash: serving 2 workflow(s) on http://127.0.0.1:7744  plan 1fbc6fd5b2ce  runs in runs  (no LEASH_TOKEN: open to anyone who can reach it)
leash: run b2 moved to version 1fbc6fd5b2ce: 0 step(s) already played are the same, and it waits where the new program has the same step
leash: run a17 stays on version c55b8ec8dd3b: `approve_refund` (1.1) was played, and has changed since
leash: 1 run(s) are still on the earlier version c55b8ec8dd3b: they finish on it; new runs begin on 1fbc6fd5b2ce
```

A move is made under the mark that says a process plays the run, and is
committed by one line, `run.migrated`, with `from`, `to`, `by` (`auto` or
the person), `policy` (`auto` or `approved`) and `proof` (the steps
compared and where the run waits). A crash before the line leaves the run on
its version, whole; a crash in the middle of it leaves a half line that is
cut off when the run is next played. Replay, `leash audit` and the chain of
hashes read a moved run as any other.

### `version_deployed`

A **deployment** is the first start on a plan other than the one the last
start saw. The engine writes it down in `runs/.versions/deployments.jsonl`
and says the signal `version_deployed` once for it, however often the
server is restarted afterwards. A program that names the signal has it
declared, with this type:

```leash,fragment
type VersionDeployed {
  member: Text, plan: Text, previous: Text, policy: Text,
  moved: Int, stayed: Int, proposed: Int, reasons: [Text]
}
```

`moved` counts the runs this deployment moved, `stayed` those still on an
earlier version, `proposed` those waiting for the owner, and `reasons` says
why each run stayed (twenty lines at most). `tell_the_owner` in Listing 15-9
listens to it. The run it began said:

```text
1 waiting run(s) moved, 1 stayed, 0 wait for you
```

In a workspace, the signal goes to the member that deployed and, over a
transport, to every member that hears it, once.

### `ask`: the owner approves the moves

With `migrate waiting runs ask`, and one more edit to the second question,
the plan proposes instead of moving:

```text
version 247dcc844158 (policy: migrate waiting runs ask)
2 run(s) not ended are on an earlier version: 1 can move, 1 would stay
  stays     a17 (refund, from c55b8ec8dd3b):
              `approve_refund` (1.1) was played, and has changed since
  can move  b2 (refund, from 1fbc6fd5b2ce): 2 step(s) compared, waiting at refund/approve_refund (1.1); proposed to the owner (`leash versions migrate --approve yes`)
```

`leash versions migrate` is the owner's answer:

```bash
leash versions migrate . --runs runs --dry-run yes
```

```text
can move, waits for the owner (ask policy): b2 (refund): --approve yes, or --run b2
stays on version c55b8ec8dd3b: a17 (refund): `approve_refund` (1.1) was played, and has changed since
```

```bash
leash versions migrate . --runs runs --run b2 --as owner
```

```text
moved b2: 0 step(s) already played are kept as they are, and everything it waits for is in the new program
```

`--approve yes` approves every run that can move; `--run ID` one of them.
Both work whatever the policy says: they are the owner moving the runs.

## What a program says it is

The plan is a fingerprint, made by the compiler: it says whether two programs do
the same, and nothing a person could remember. The number you give a release is
yours to write, with whatever else you want to find a run by later:

*Listing 15-10: a program with a name, a version and tags (orders/main.leash)*

```leash
program shop.orders {
  version:  "1.4.0"
  title:    "Orders of the shop"
  summary:  "What is ordered, paid and sent."
  tags:     ["orders", "eu"]
  metadata: { team: "payments", desk: 12, contacts: ["ana", "bo"] }
}

use roles { owner }

workflow refund(order: Text) -> Text {
  label: "Give the money back"
  tags: ["money"]
  metadata: { team: "refunds" }
  return "refunded {order}"
}

test "it is refunded" {
  run refund(order: "A7") as owner
  expect result == "refunded A7"
}
```

A run keeps these words as it began:

```bash
leash runs --tag money
```

`GET /runs?tag=money` does the same on a server. The run's trace has them as
attributes (`leash.program.version`, `leash.tags`, `leash.metadata.team`), so
that the tool you send traces to can add up what a team's runs cost. A `task`, a
`call` and a `run` may say `metadata: { ... }` too, for a span of their own:
`call charge(order: id) -> r: Receipt { metadata: { cost: "card fees" } }`.
What `metadata` holds may be a list or a map in its turn. `leash doc` begins with the name,
the version and the summary, and the description of an exposed workflow
(OpenAPI, A2A, MCP) says the version, the title and the tags. `metadata` is for
you: callers are not told it.

None of it is in the plan. A run that waits goes on when only the version is
new.

A tag may have a key. A workflow's then stands in the place of the program's
with the same one, and runs are found by the key alone too:

*Listing 15-11: tags with keys, and a run that reads what it is (region/main.leash)*

```leash
program shop.orders {
  leash:   "2.8"
  version: "1.4.0"
  tags:    { region: "eu", tier: "gold" }
}

use roles { owner }

workflow ship(order: Text) -> Text {
  tags: { region: "us" }
  let me = this_run()
  return "{order}, sent by {me.program ?? "nobody"} {me.version ?? ""} ({me.tags.join(", ")})"
}

test "it says who sent it" {
  run ship(order: "A7") as owner
  expect result == "A7, sent by shop.orders 1.4.0 (tier=gold, region=us)"
}
```

```bash
leash runs --tag region=us
```

`--tag region` lists the runs that have a region, whichever it is. `this_run()`
gives the run's `id`, `workflow`, `started`, `program`, `version`, `tags`,
`metadata`, `plan` and `leash`, as they were when it began: what to print at the
foot of a report, or to send with a request.

### What one step is for

A task, a call and a run hold their `metadata:` in their own braces. Any other
step has it said before it, with `with metadata { ... }`:

*Listing 15-12: steps that say what they cost (desk/main.leash)*

```leash
use roles { owner, manager }

workflow refund(order: Text, total: Int) -> Text {
  access { run: [owner] }
  with metadata { cost: "manager", rule: "R-7" }
  ask manager -> ok: Bool { label: "Give it back?"  show: total }
  if !ok { return "kept" }
  with metadata { cost: "card fees" } for part in [1, 2] {
    run transfer(order: order, part: part) -> sent
    say "{sent}"
  }
  return "refunded {order}"
}

workflow transfer(order: Text, part: Int) -> Text {
  access { run: [owner] }
  return "{order}/{part}"
}

test "what it cost is on record" {
  run refund(order: "A7", total: 40) as owner
  answer ok with provide true as manager
  expect event step.marked 2 times
  expect result == "refunded A7"
}
```

The question's facts are on the question's own span in the trace. Those of the
loop are on the span of each `transfer` in it, as if every `run` said them: add
up `leash.metadata.cost` in the tool you send traces to, and you know what a
person's time cost and what the bank took. What a step says itself, nearer,
wins over what the block around it says.

The facts are written out: none is a value of the run. Like the rest of
`metadata`, they are in no plan, so you can add them to a program whose runs
are under way.

### Which Leash it is written for

`leash: "2.9"` says the version of Leash the program needs. A later one takes it,
2.10 or 2.12 (what a later version refuses that an earlier one let pass is at the top of its part of the
[changelog](https://github.com/nooticr/leash/blob/main/CHANGELOG.md)), and an earlier one refuses it in one line instead of twenty errors
about words it does not know:

```text
main.leash:2: this program is written for Leash 2.10 or later, and this is Leash 2.9.0: `leash --version` says which is installed, and a later one is to be put in its place
```

Leash 3 will refuse it too, for what the program says may mean something else
there. Run its tests with the new version, then write `leash: "3"`.

## Pruning versions

Versions take disk space, and the ones no run needs can go:

```bash
leash versions . --runs runs
```

```text
247dcc844158  1 live, 0 ended  kept 2026-12-14 19:41 UTC  newest: new runs begin here
    b2
1fbc6fd5b2ce  0 live, 1 ended  kept 2026-12-14 19:41 UTC  no run under way: can be pruned with --ended yes
c55b8ec8dd3b  1 live, 0 ended  kept 2026-12-14 19:41 UTC  runs finish here
    a17
```

```bash
leash versions prune . --runs runs --dry-run yes
```

```text
kept version 247dcc844158: it is the newest version: new runs begin on it
kept version 1fbc6fd5b2ce: 1 run(s) that ended are on it, and are read on their own version
kept version c55b8ec8dd3b: 1 run(s) not ended are on it
no version is unneeded
```

The newest version is never removed, nor one that a run not ended is on. By
default a version that ended runs are on is kept too, since those are read,
audited and replayed on it; `--ended yes` removes it all the same, and those
journals are then read but no longer audited. `leash prune` and the server's
hourly sweep do the same after the policy's `keep journals` has deleted what
it deletes, so a version goes with its last journal.

## In a deployment pipeline

The pieces fit together as one routine:

1. `leash versions plan <program> --runs <copy of the runs> --check yes`
   in CI: no waiting run will be stranded on an earlier version.
   `leash deploy --check yes --runs-snapshot DIR` runs the same check for
   each member of a workspace ([Containers and `deploy.toml`](ch16-01-deploy.md)).
2. Start the server on the new program. The runs the policy lets move are
   moved before anything is played; `/ready` answers 200 once that is done.
3. `version_deployed` tells whoever listens what moved and what stayed.

The next section, [Tenants](ch15-04-tenants.md), keeps the runs of different
client businesses apart on the same server.
