# Teams and signals

### Time and background work

*SPEC [§6](https://github.com/nooticr/leash/blob/main/SPEC.md#6-order-loops-and-branches).* A workflow can start on a schedule,
beside another step, or as a run of its own.

```
schedule cron "0 9 * * 1-5" zone "Europe/Paris" as owner
schedule every 1d as owner with (topic: "yesterday")   // what the run is given

start note_for(email) -> job      // goes on beside what follows
post signups += count
await job -> note
spawn celebrate(Spike { day: day, signups: count }) -> child   // a run of its own
run welcome(name, company: "Atelier Nord") -> note             // values in order, or by name
```

### A run every morning on a mailbox

*SPEC [§6](https://github.com/nooticr/leash/blob/main/SPEC.md#6-order-loops-and-branches), [§11](https://github.com/nooticr/leash/blob/main/SPEC.md#11-how-a-task-runs),
[`examples/desk`](https://github.com/nooticr/leash/blob/main/examples/desk/main.leash).* Three things a production
workflow asks that are not about the model: items that fail alone, timers of
days, and a trace.

```
let handled = for t in open parallel 4 isolated as lost { ... }   // one email's failure does not stop the others
let report  = lost.map((n, why) => "{open.at(n).id}: {why}")      // (position, reason), told to those who decide
wait 3d                                                           // the run is parked on its journal, not a process asleep
```

```
leash trace run.jsonl --to http://localhost:4318 --service support-desk   # the run as OpenTelemetry spans
```

### Teams

*SPEC [§8](https://github.com/nooticr/leash/blob/main/SPEC.md#8-people-and-access), [`examples/company`](https://github.com/nooticr/leash/blob/main/examples/company/main.leash).* Several
workflows work towards one goal. One says what happened, others begin because
of it, and all read and move the same figures. Agents never talk to each other.

```
signal signup_spike: Spike

team {
  goal: "More people signing up"
  metric signups: Int = 0
  target signups >= 500
}

post signups += count                                   // in one workflow
if count > 100 { emit signup_spike(Spike { day: day, signups: count }) }

on signal signup_spike as marketing                     // in another
```

### An organization

*SPEC [§8](https://github.com/nooticr/leash/blob/main/SPEC.md#8-people-and-access), [`examples/org`](https://github.com/nooticr/leash/tree/main/examples/org/).* A team is the
workflows of one program. An organization is several programs, each an
employee with its own agents, roles, rules and runs, in one **workspace**: a
folder with a `workspace.leash` that lists them. Each member stays a program of
its own, run alone as ever. What one lets the others hear is marked `public`,
and what another takes is named with `use`. Nothing else passes between them:
a signal, typed, on record, never a call into another's workflows.

```
// workspace.leash
workspace shop {
  members: ["shared/types", "employees/care", "employees/finance", "employees/shipping"]
  outside: [order_placed]              // said by the world, not by a member
}

// employees/finance/main.leash
use types { order_placed }
public signal order_paid: Payment      // what finance lets the others hear

// employees/shipping/main.leash
use finance { order_paid }             // Payment comes with it
```

```
leash new --workspace shop       # two members that talk by a signal, with their tests
leash check examples/org         # each member, and how they fit: nobody hears what no one says, no ring between members
leash test  examples/org         # every member's tests, no model
leash org   examples/org         # how the whole thing works (--format mermaid | json)
leash serve examples/org         # all members in one process; runs in runs/<member>/
```

## The specification: time, signals and watchers

<!-- spec:begin "Waiting for days" level=3 -->

### Waiting for days: `wait 3d`

```
task write_to_customer -> note: Text { … }
wait 3d                                // a reply has three days
task follow_up -> reminder: Text { goal: "Follow up on: {note}" … }
```

A `wait` of an hour or less is slept through by the process that plays the
run. A longer one (up to 90 days) is **parked**: the moment it ends is written
to the journal (`wait.started`, with `until`), the run says `waiting`, nothing
is held in memory and no process sleeps. When the moment has passed, whoever
plays the run again goes on from there: `leash serve` looks at its waiting
runs every thirty seconds, `leash run <program> --journal run.jsonl` does it
by hand, and a restart changes nothing. Played before its moment, the run
parks again, asking no one and calling no model. What came before the `wait`
is read back from the journal, not done again; `on finalize` and `on error`
do not play, since the run has not ended; a run told to stop while parked is
wound up as when it waits on a person ([§11](https://github.com/nooticr/leash/blob/main/SPEC.md#11-how-a-task-runs)).

`leash status` and `GET /runs/{id}` give `"state": "waiting"` with an empty
`pending` and `"wakes_at"` (milliseconds since 1970) for the earliest parked
moment. In a test, `later 3d` brings the moment on, as it does a question's
`timeout` ([§9](https://github.com/nooticr/leash/blob/main/SPEC.md#9-tests-checking-the-whole-loop-inside-the-language)). For something that recurs, a `schedule` (below) begins a run
of its own; a parked `wait` is for the run that is already there, with the
customer, the order or the draft it holds.

<!-- spec:end -->

<!-- spec:begin "Starting on its own" level=3 -->

### Starting on its own: `schedule`

```
workflow digest(topic: Text = "the week") -> Text {
  schedule cron "0 9 * * 1-5" zone "Europe/Paris" as owner   // weekdays at nine
  schedule every 6h as owner                                 // 00:00, 06:00, 12:00, 18:00
  schedule at "2027-01-04T09:00" zone "Europe/Paris" as owner // once
  schedule every 1d as owner with (topic: "yesterday")       // what the run is given
  …
}
```

- `cron` takes the five usual fields (minute, hour, day of month, month, day
  of week), with lists, ranges, steps and names (`mon`, `jan`). `every` is
  counted from the round hour in UTC, not from when the server woke. `at`
  happens once. `zone` is an IANA time zone, UTC if unset; an hour the clocks
  skip does not happen, one they repeat happens once.
- A schedule belongs to a workflow of the file and starts a whole run as the
  role it names. Nobody is there to give it anything: `with (name: value)`
  says what the run is given, in values written out, and the compiler wants
  every input either given there or with a default, a role that may run the
  workflow, and a program that reads no context. Two schedules of one
  workflow can give it different things.
- `leash serve` is what begins them, from the moment it starts: what was due
  while it was down is not made up for. The run's id is made from the workflow
  and the moment, so a server started again begins that moment once.
- While the last run a schedule began has not ended (it may be waiting on a
  person), the next moment is skipped and the server says so. Add
  `overlap allow` to begin it anyway.
- `leash schedule <program>` and `GET /schedules` give the next moments.

<!-- spec:end -->

<!-- spec:begin "Waiting for a signal" level=3 -->

### Waiting for a signal: `wait for signal`

```
signal customer_replied: Reply

task write_to_customer -> note: Text { … }
wait for signal customer_replied where reply.thread == tid timeout 3d -> reply
// `reply` is a Reply, or none when the three days went by
```

The run is parked on its journal, as for `wait 3d`: no process holds it. A
signal that arrives by `emit`, `leash emit` or `POST /signals` wakes **that**
run, and `on signal` workflows begin new runs as they always did: one signal
can do both.

- **Matching.** Inside `where`, the name the step gives its result (`reply`)
  is the signal's value; everything else is what the run has. The step needs
  a `timeout` (1 second to 90 days) and the condition must be true or false.
  A signal is the run's own when its `where` holds, read when the run is
  played. So that the server does not play every waiting run for every
  signal, the engine also writes on the journal, when the wait begins, a hint
  made of the `==` between a field of the signal and a value the run has
  (`reply.thread == tid` becomes `thread = t1`), joined by `&&`; a signal
  that does not fit the hint wakes nobody. The hint only decides who is
  played, never who takes: a wait with a `where` of any other shape still
  works, it is played for every signal of that name.
- **Exactly once.** Signals are kept in the inbox, the folder `signals/`
  beside the journals (7 days), one file for each id; the sender's own id
  (`--id`, the `id` of the body, or `Idempotency-Key`) makes a retried
  delivery one signal. A run takes a signal by writing `signal.received` on
  its own journal, with the signal whole: that line is the commit. A run
  killed before it takes the signal when it is played again; one killed after
  it reads the signal from its journal and never asks the inbox again, so the
  same signal reaches a run once, however often it is played, and a second
  wait of the same run does not take it again. The same signal is taken
  separately by each run whose wait it fits.
- **A signal just before the wait** is kept: a run takes the signals that
  arrived from the moment it began, up to the end of its wait. One that came
  before the run began is not its own.
- **Time.** `timeout` is written to the journal as a moment
  (`signal.waiting`, with `until`); played before it with nothing to take,
  the run parks again, calling no model and no tool. At the moment it writes
  `signal.timeout` and `reply` is none. A signal that arrives after is not
  taken.
- **Seen from outside.** `leash status` and `GET /runs/{id}` give
  `waits_for` (the signal, the hint, `until`) and `wakes_at`; the state is
  `waiting`. `leash serve` plays a run when a signal fits it (and looks at the
  waiting runs every thirty seconds, which also covers a signal that came while
  the server was down); `leash emit` plays it in a process of its own.
- **Stopped while waiting**: wound up as a run that waits on a person ([§11](https://github.com/nooticr/leash/blob/main/SPEC.md#11-how-a-task-runs)).
- **Tests**: `signal customer_replied(Reply { … })` sends the signal while
  the run waits, `later 3d` brings the timeout on.

<!-- spec:end -->

<!-- spec:begin "Events that do not flood" level=3 -->

### Events that do not flood: `gather`, `at most`, `skip`

```
workflow triage(batch: List<Review>) -> Text {
  on signal review_received as owner gather 2m at most 6 per hour skip r when r.stars >= 4
  …
}
```

- **`skip r when …`** is read for each signal, with the signal as `r` and the
  program's own values, before anything else: no model, tool or person is
  asked. A signal it holds for begins no run for this workflow (the journal of
  an `emit` says `skipped`).
- **`gather 2m`**: the signals of this name that arrive are kept, and once
  the first of them has waited two minutes one run begins, given the **list**
  (the first input is `List<Signal>`). `at most 6 per hour` counts the runs
  begun in the last hour; what arrives over it waits and rides on the next run,
  which is given it all. `at most` needs `gather`.
- **A batch is a file**, written whole and once (`signals/batches/<run>.json`)
  before its run begins, and the run's id is made from it. A process that dies
  between the two leaves a batch that the next look begins; no signal is in two
  batches. A signal waits at most a day to be gathered.
- **Who looks**: `leash serve` every five seconds, `leash tick <program>`
  when asked, and `leash emit` after it kept the signal. `GET /follows` lists
  what each gathering workflow holds.

<!-- spec:end -->

<!-- spec:begin "Watchers that cost no model" level=3 -->

### Watchers that cost no model: `watch`

```
watch r: Review in list_reviews() every 10m as owner by r.id from now emit review_received(r)
watch r: Review in list_reviews() every 1h  as owner by r.id changed from start emit review_received(r)
```

A `watch` is a workflow of its own, named `watch_<signal>`, with a `schedule
every …` as the role, so it is on the plan, begins as schedules do ([§6](https://github.com/nooticr/leash/blob/main/SPEC.md#6-order-loops-and-branches)) and
each look is a run with a journal. It calls the tool (which answers a
`List<Review>`), reads each item's key with `by`, and compares the keys with
those the engine has seen (`watch/` beside the journals, only ever added to).
A new item is told with `emit`, with the value written after it. `changed`
also tells an item seen again with other content. **`from now`** (the
default): the first look only notes what is there; **`from start`**: it tells
everything. Before anything is emitted or kept, what is to be told is written to
the journal (`watch.looked`), so a look that dies half way tells each item
once and keeps what it saw; played again it calls no tool. `every` is 1 minute
to 1 day.

<!-- spec:end -->

<!-- spec:begin "Following" level=3 -->

### Following: `follow`

```
follow get_pr(id: pr.id) -> now: Pr every 30m for 2d until now.checks == "green"
       wake on pr_updated as u where u.id == pr.id {
  say "still {now.checks}"
}
```

The tool is called at once, then after each interval, until the condition
holds or the two days are over; `now` is the last look. It is a `call` for
each look (recorded and played back like one). After a look that did not
end it, the steps between the braces (optional) are played, and the run is
parked, as for a wait for a signal: with `wake on`, a signal that fits brings
the next look forward. The journal says `follow.looked` for each look and
`follow.done` with `until` or `deadline`; after it, the run goes on either
way (it can test the value again). `leash status` and `GET /follows` list each
run's open follows: the tool, the look it is at, the next look and the deadline.

<!-- spec:end -->

## The specification: teams and what outlives a run

<!-- spec:begin "A team: several workflows, one goal" level=3 -->

### A team: several workflows, one goal

```
signal signup_spike: Spike              // something that can happen, and what is known of it

team {
  goal: "More people signing up, on a platform that stays up"
  metric signups_this_week: Int = 0     // a figure everyone reads and moves
  metric open_incidents:    Int = 0
  target signups_this_week >= 500       // what "the goal is met" means
  target open_incidents == 0
}

workflow watch() -> Text {
  schedule every 1h as owner
  task measure -> stats: Stats { … }
  post signups_this_week += stats.signups          // moves the figure
  emit signup_spike(Spike { day: stats.day, signups: stats.signups })
  …
}

workflow celebrate(spike: Spike) -> Text {
  on signal signup_spike as marketing              // begins because of the signal
  …
}
```

A team is the workflows of one program: each has its own job, its own agent,
its own plan, and each run of each is guaranteed as any run is. What makes
them a team is three things, and none of them is agents talking to each other.

- **Signals.** `emit name(value)` says that something happened. Every workflow
  that carries `on signal name as role` then begins a run of its own, as that
  role, with the value as its first input. The one that emits does not know
  who listens, and does not wait. A signal has a type; the compiler checks
  what is emitted and what each listener expects. A signal nobody listens to
  is emitted all the same, and on record. The runs are begun the way `spawn`
  begins one, under an id made from the emitting run, its step and the
  listener: a run played again begins nobody twice.
- **Figures.** The `team` block declares `metric`s: an `Int`, a `Text` or a
  `Bool`, with what it is before anyone moves it. Any workflow reads one by
  its name, in a goal, an `ensure`, an `if`, a gate. `post name = value` sets
  it and `post name += value` adds to it. They live on a board outside the
  runs (a file beside the journals for `leash run` and `leash serve`, whatever
  `Engine::board` is given in a Rust program). A run reads them as they stand
  at each step, at the start of each attempt and at each gate: what another
  run posted a moment ago counts for this one. What a run has decided from
  them (a branch taken, a check passed, a result handed in) is on record and
  is not decided again; what it has yet to decide, it decides on the figures
  of that moment. A post is applied once, whatever is retried, and posts made
  side by side add up exactly.
- **The goal.** Every agent of every workflow is told the team's `goal`, the
  `target`s that say when it is met, and where the figures stand. `leash team
  <program> --runs DIR` and `GET /team` say the same to people.

The `policy` already stands over every run of every workflow: it is the
team's as it is each member's. A gate of the policy may read the figures:
`gate tool_call social.* { require open_incidents == 0 }` stops every post
while an incident is open, including one from a run that began before it.

A signal can also come from outside the program: `leash emit <program>
<signal> --as role --value '{…}'`, or `POST /signals {signal, value, as}` on
the server. The value is held to the signal's type, and every workflow that
listens begins a run, as it would for a signal emitted by a workflow. This is
how the application says that something happened (a webhook, a mail, a
payment) without naming who should care.

Every run records what began it on its first line: the run and the step that
spawned it or emitted the signal, the schedule and its moment, or who said it
from outside. `leash status` shows it, and `leash team <program> --runs DIR`
(or `GET /team`) lists every run of the team with its state and what began
it, beside the figures, the targets and the day's spending.

What a team cannot do, on purpose: no agent sends a message to another, and
no workflow reads another's results except through a signal's value or a
figure. Everything that passes between them is typed, on record, and in the
audit. A ring of signals (one that would, through its listeners, be emitted
again) does not compile: it would begin runs without end.

<!-- spec:end -->

<!-- spec:begin "An organization: several programs, one workspace" level=3 -->

### An organization: several programs, one workspace

A team is the workflows of one program. An organization is several programs,
each an employee with its own agents, roles, rules and runs, that work towards
one goal. Several members in one **workspace** are to programs what a Cargo
workspace is to crates: each stays a program of its own, run alone as ever,
and the workspace says which they are, what each lets the others see, and
checks that they fit.

```
shop/
  workspace.leash            the organization: its members, and what comes from outside
  shared/types/main.leash    a member with no workflow: the shapes of what is said
  employees/care/main.leash
  employees/finance/main.leash
  employees/shipping/main.leash
```

```
// workspace.leash
workspace shop {
  goal:    "Customers are answered, billed and shipped to"
  members: ["shared/types", "employees/care", "employees/finance", "employees/shipping"]
  outside: [order_placed]          // said by the world, not by a member: a webhook, `leash emit`
}
```

```
// employees/finance/main.leash
use types { order_placed }                  // what it takes from another member

public type Payment { order: Text, cents: Int }
public signal order_paid: Payment           // what it lets the others hear

workflow bill(order: Order) -> Text {
  on signal order_placed as billing
  emit order_paid(Payment { order: order.id, cents: order.cents })
  return order.id
}

// employees/shipping/main.leash
use finance { order_paid }
workflow pack(payment: Payment) -> Text { on signal order_paid as warehouse ... }
```

- **The workspace file** is Leash, not another format: a `workspace.leash` at
  the root, read by the same lexer, with no second syntax to learn and no
  dependency. `members` lists folders, each holding a `main.leash`; a member is
  named by the last folder of its path (`employees/care` is `care`), and two
  members of one name are refused, as are `roles`, `context` and `tools`, which
  `use` already means. `outside` lists signals that no member says and the
  outside world does ([§8](https://github.com/nooticr/leash/blob/main/SPEC.md#8-people-and-access), a signal "from outside"). `goal` is for the people who
  read `leash org`. A folder with a `workspace.leash` is a workspace and not a
  program: `leash check`, `test`, `org`, `serve` and `emit` take it; the others
  take a member, which is a program like any.
- **A member is a program.** It has a `main.leash`, its own agents, models,
  roles, policy, notes and tests, and `leash run`, `test`, `serve` and `audit`
  take its folder, exactly as for a program that is in no workspace. A member
  with no workflow is a library: the shapes the others read.
- **`public` is the interface.** A `public` signal or type of a member is what
  the other members may name; the rest is private to it, as a private name of a
  module is. (A `public` name at the top of a program that is in no workspace
  says nothing more than it did.) A workflow is no part of an interface: no
  member starts another's workflow, reads its notes or answers its questions.
  What passes between members is a signal, typed, on record, and begun and
  heard as within one program (above). A `public` signal or type that is made
  of a type that is not `public` is refused: the others could not read it.
- **`use member { names }`** brings a public signal, type or rubric of another
  member in (a `public rubric brand_voice { … }` is the organization's one voice,
  judged by each member's tasks, with the judges each member names), as that
  member declares it, with the types it is made of (a signal comes
  with its type, and what that is made of). The declaration is the other's, not
  a copy that could differ: the two sides of a signal hold the same type
  because they hold the same declaration. Names are plain, so that an
  organization has one `Order` and one `order_paid`; a member that declares a
  name itself and also takes another by it is refused, naming both. A name that
  is not public, not there, or a member that is not one is refused with the
  members' own names (`did you mean`). Two members may `use` each other (care
  hears finance's `refund_issued`, finance hears care's `refund_requested`). A
  type that takes types does not cross yet. Taken names are part of the
  member's plan: a run goes on under the interfaces it began with, which a kept
  version holds in its own folder (`.members/`), so that it is read back
  without the workspace.
- **What `leash check <workspace>` refuses**, besides all that it refuses of
  each member, each time naming the members and files: a member that is not
  there, listed twice or named like another; a `use` of a member or name that
  does not exist or is not public; a signal declared by two members (a signal
  is declared once, by one member, and the others `use` it); a signal a
  member hears (`on signal`, `wait for signal`, `wake on`) that no member emits
  and `outside` does not list; an `outside` name no member declares; and **a
  ring of signals across members**: where a workflow says a signal that
  begins one of another member, which in turn leads back to the first (the
  compiler already refuses one inside a program), the message follows the ring
  from workflow to workflow. What a member emits that nobody hears is allowed,
  as in a program.
- **`leash org <workspace> [--format text|mermaid|json]`** says how the whole
  thing works: each member with its agents and their models, its roles, its
  `public` interface and what it `use`s; each workflow with its schedules, the
  signals it begins on or waits for (and as which role), the signals it says,
  where it asks a person (`ask`, `autonomy: ask`) and what it exposes; the
  `approve` lines of its policy; its `rule`s that the owner may adjust and how
  far; and, at the end, each signal of the organization with its type, who
  declares it, who says it and who hears it (or `outside`). `mermaid` draws the
  same as a graph, a box for each member and an arrow, named by the signal, from
  the workflow that says it to the workflow it begins (dotted for one that
  waits); `json` is the same data for a tool.
- **`leash test <workspace>`** plays every member's tests. A member's test can
  say `expect emitted order_paid`: the run said that signal, whether or not
  anything in the member listens to it.
- **`leash serve <workspace>`** runs every member in one process, on one
  address: each member answers as a server would, at `/members/<name>/...`
  (`/members/care/runs`, its `expose` paths too), and the organization at
  `/org` (the data of `leash org`), `/members` and `POST /signals` (a signal
  from outside, told to every member that hears it). **Each member keeps its
  own folder** of journals, `<runs>/<member>/`, with its own inbox, board and
  kept versions, so its replay, its audit (`leash audit care <runs>/care/R.jsonl`)
  and its retention are what they are for a program served alone. A signal
  that a member's run emits is handed to the members that hear it as one
  that comes from outside is: kept in the receiver's own inbox, under an id
  made from the emitting member, run and step, so that every run it begins has
  an id made from them too. A step played again after a crash hands the same
  signal over, and begins nobody a second time; a run played again from its
  journal does not hand anything over, calls no model and no tool. The
  journal of the emitting run says what it began elsewhere (`to` on its
  `signal.emitted` line), and each run begun says which member's run began it
  (`leash status`, `leash team`: "signal order_paid, from member finance").
  `leash emit <workspace> <signal> --as ROLE` tells every member that hears
  it, each in its own folder (the runs it begins are processes of their own, as
  for a program: what those emit reaches their own member's listeners, and
  crosses to another member only in `leash serve`, which holds them all, or over a transport, below).
- **Scaffold.** `leash new --workspace <dir>` writes a workspace of two
  members, a writer that says `draft_ready` and an editor that begins on it,
  with a test each that needs no model.

A member served or run alone, outside its workspace's process, still works: a
signal it emits reaches the listeners of its own program and no other, because
nothing else is running to hear it. What it `use`s is read from the workspace
around it; a program that `use`s a member and is in no workspace is refused.

What an organization cannot do, on purpose: no member calls another's workflow,
no member reads another's notes, queues or figures, and nothing passes between
members but a signal. A signal is not a message from one agent to another: it
says that something happened, to whoever listens.

<!-- spec:end -->

<!-- spec:begin "Across machines: NATS" level=3 -->

### Across machines: NATS

`leash serve <workspace>` holds every member in one process. To run each
employee on a machine of its own, serve each **member** alone and give them a
**transport**, the thing that carries a signal between processes. Nothing is
written in a program for it: a member's code, its `public` interface and its
tests are what they were, and a program that does not ask for a transport
hands signals over exactly as before. The transport is deployment.

```
nats-server -js                                        # NATS with JetStream, somewhere all can reach
leash serve shop/employees/care     --transport nats://nats:4222 --port 7701 --runs /runs/care
leash serve shop/employees/finance  --transport nats://nats:4222 --port 7702 --runs /runs/finance
leash serve shop/employees/shipping --transport nats://nats:4222 --port 7703 --runs /runs/shipping
leash emit  shop order_placed --as support --transport nats://nats:4222 --value '{…}'
leash org   shop --transport nats://nats:4222          # …and which members are up
```

`examples/org/compose.nats.yaml` is the same as a docker-compose file: a
`nats` service and one container for each member of `examples/org`.

- **Where it is said.** `--transport URL` on `serve`, `emit` and `org`, or the
  variable `LEASH_TRANSPORT` (so that a password stays out of the process list).
  `nats://[user:pass@|token@]host[:4222][,host2]` is NATS JetStream; the first
  address that answers is used and the connection is made again when it goes.
  `memory://name` is a log in memory, shared by the members of one process (for
  a test, or to try a workspace over the same path as several machines). A
  member served alone must be listed by a
  `workspace.leash` above it: that is where it takes its workspace's name, and
  its name in it. `leash serve <workspace> --transport URL` serves every member
  in one process but with signals going through the transport as well, which is
  how to try the way several would talk.
- **TLS and credentials.** `tls://host:4222` speaks TLS: the server says in its
  first `INFO` that it requires or offers TLS, and the client upgrades the
  connection (rustls) before it sends `CONNECT`. The server's certificate is
  always verified, against the CA roots of the machine, or, when
  `LEASH_NATS_CA` names a PEM file, against that CA alone (a CA of one's own).
  There is no switch that turns verification off: for a development server,
  make a CA and name it. `LEASH_NATS_CERT` and `LEASH_NATS_KEY` (PEM) give a
  client certificate, for a server that verifies clients (mutual TLS). A
  `tls://` address that reaches a server offering no TLS is refused, never
  served in clear text; a `nats://` address that reaches a server requiring TLS
  is upgraded, and verified all the same. Credentials are one of: a user and
  password or a token in the address (`nats://user:pass@host`); an **NKey**,
  `LEASH_NATS_NKEY` naming a file with its seed (`SU…`), whose ed25519 key signs
  the nonce the server sends, so that the seed never leaves the machine; or a
  **JWT user**, `LEASH_NATS_CREDS` naming a `.creds` file (the JWT and its
  seed). The files, not their contents, are named by variables, so that no
  secret is in a process list, an environment dump, a journal or a message: an
  address in any message of Leash is printed without its `user:pass@`, and a
  server's `-ERR` is too. A password or token goes over the wire as it is, and
  so is **never sent without TLS to a host that is not this machine**
  (`localhost`, `127.0.0.0/8`, `::1`): the connection is refused, saying so.
  `LEASH_NATS_ALLOW_CLEARTEXT_AUTH=yes` lifts that for a network one trusts
  (the one escape; an NKey or a JWT sends a signature, not a secret, and is not
  held to it). `leash doctor <program>` with a transport configured says how
  TLS and credentials will go.
- **Subjects.** A signal travels on `leash.<workspace>.signal.<name>`, in one
  stream, `LEASH_<workspace>`, that keeps messages 7 days (as long as an inbox
  does). What a member refuses goes to `leash.<workspace>.dead.<name>`. The
  declarations in the compiler-checked interfaces remain the authority: a name
  that no member `public`ly declares is on no one's `use` list and is heard by
  none.
- **Outbox: the journal is the source of truth.** An `emit` is written on the
  run's journal (`signal.emitted`) as it always was, before anything leaves the
  process. A publisher in each served member reads the journals of its folder
  for those lines (each second, and at once when a run says something) and
  publishes each signal that is `public` in this member, or that it took with
  `use` from another, under the message id `<member>:<run>-<step>` (the header
  `Nats-Msg-Id`): the same id the run keeps the signal in its own inbox under.
  JetStream deduplicates by that id (the stream's window is 24 hours), so
  publishing is idempotent. What has been published is written, after the log
  has answered, in `<runs>/transport/published.jsonl` (fsynced), not on the
  journal, which is chained and written by its own run alone. A process killed
  between the publication and the mark publishes it again, under the same id.
  A run played again from its journal publishes nothing, because the publisher
  reads lines and never plays a run; neither does a journal copied to another
  machine whose mark file is missing do harm: the receiver below takes an id
  once. A signal emitted by a run of `leash run` or `leash emit`, in a process
  of its own, is published too: the journals are the outbox, whoever wrote them.
- **Taking: at least once in, once in effect.** For each signal it hears
  (`on signal`, `wait for signal`, `wake on`) a member has one **durable
  consumer** on the stream, named `<member>-<signal>`, with explicit
  acknowledgements, that has what it missed while it was down (the first time
  it exists it is given everything the stream holds). A single consumer serves
  both the workflows that begin on the signal and the runs parked on it: what a
  delivery does is `receive_signal`, which does each part under the message's
  id, so that none is done twice. In the order it is done: the signal is held
  to the type the member declares for it; it is kept in the inbox, a file named
  by the id (that file is the record that the id was taken); each workflow that
  listens begins a run under an id made from the signal's id (a run that exists
  is not begun again); each parked run it fits is played. **Only then is the
  message acknowledged.** A message delivered again (the acknowledgement was
  lost, the process was killed after the record and before the ack, JetStream
  redelivers after 30 seconds) finds the inbox file, the journals and the
  parked runs as they were and does nothing a second time. A delivery that
  could not be completed (the disk, a begin that failed) is refused with
  `nak` and a growing delay, and is dead-lettered after 8 offers.
- **Early arrivals** are as in one process: the inbox keeps the signal 7 days
  with the moment its sender said it happened (`at`, the sender's clock), a run
  takes the signals that arrived from the moment it began to the end of its
  wait, and one that comes while the run still waits for something else is
  there for the next wait. A message for a run that is not parked is not lost
  and not offered to any other. (Between machines `at` is read on the
  receiver's clock against the run's own: keep clocks within seconds, as for
  `timeout`.)
- **A signal that is not what it says.** The receiving member holds the payload
  to the type its own program declares for that signal, which is the sender's
  declaration (`use` brings the declaration, not a copy). A payload that is
  not that type, one that is not a message, or a signal the member has no
  declaration of, begins nothing and wakes nothing: it is written to
  `<runs>/transport/dead-letters.jsonl` (id, subject, reason, the payload, the
  attempts), published on the dead subject, and acknowledged, so that it is not
  offered again and not recorded twice. `GET /transport` gives the count.
- **Figures stay with the member.** A team's figures (`post x += 1`, `post x
  = v`) are on the board of the member that posts them, in its own folder; they
  are not on the transport. This is the design of an organization already:
  "no member reads another's notes, queues or figures; nothing passes between
  members but a signal". A shared counter between employees would be exactly a
  channel that bypasses the typed, journaled signal, and over a network it
  would need a compare-and-set loop (a JetStream key-value bucket with
  revisions) whose retries are not in any journal, so that replay could not
  tell what a run had seen. Two members that must agree on a number agree
  through a signal that carries it. A member runs in one process: two copies
  of one member on one folder share its board as two `leash serve` on one
  folder always did, and on two folders they are two members.
- **Who is up.** Each member says it is up every 5 seconds, in a key-value
  bucket (`leash_<workspace>_presence`, whose entries last 20 seconds), with
  its Leash version, the plan it serves, its host and process. `leash org
  <workspace> --transport URL` (and `"presence"` in its json) shows each member
  `up` with those, or `down`. `GET /transport` of a member says what it
  publishes, hears, has taken and has refused.
- **Signal loops** are refused by the compiler for the workspace as before
  (`leash check <workspace>` follows the ring through the members' interfaces);
  the transport adds no way to say a signal that no member declared: a
  publisher publishes only what its member says that is `public` or taken with
  `use`, and a message that is anything else on a subject a member hears is
  dead-lettered.
- **From outside.** `leash emit <workspace> <signal> --as ROLE --transport URL`
  publishes a signal from outside to the stream (held to the declared type
  first, under the id `outside:<id>`: `--id` makes a retry the same message);
  every member that hears it takes it as above, wherever it runs. `POST
  /signals` of a member served alone tells that member only.
- **What it does not do.** It does not start a member that is down, or move a
  run to another machine: a run lives in its member's folder, which has to
  survive (a volume). It does not make an emit in a run's own member wait for
  the others: `emit` returns when the signal is in the journal and the member's
  own listeners have begun, as it always did, and the other members hear it a
  moment later. The journal of the emitting run no longer says what a signal
  began in another member (`to`): the receiver says where each run came from
  (`leash status`: "signal order_paid, from member finance").

<!-- spec:end -->

<!-- spec:begin "What outlives a run: notes, and work carried" level=3 -->

### What outlives a run: notes, and work carried

The application's own data (settings, goals, customers) stays in the
application's database, and a program reads it through tools. What a program
keeps itself, from one run to the next, is of two kinds: what the workflow
knows about its own past (when it last ran, what it has noticed), and work
that was not finished and must not be forgotten or found a second time. Both
live on the board, beside the team's figures, and both are on the journal.

```
queue fixes: Fix by store                // work carried between runs; `store` names an item
rule connected(store: Text) = check store_status(store: store) == "connected"

workflow desk(scan: List<Fix> = []) -> Text {
  on ready fixes as ops                  // a run also begins when work is ready (below)
  notes {
    last_run: Text = ""                  // kept for this workflow: its type, and what it is
    themes:   List<Text> = []            // before any run has written it
    runs:     Int = 0
  }
  say "run {runs + 1}; the last was {last_run}"

  for f in scan {
    defer fixes f until connected(f.store) "waiting for the store"
  }
  for f in fixes.ready limit 20 {
    if f.attempts > 3 {
      close fixes f blocked "tried {f.attempts - 1} times; last: {f.reason}"
    } else {
      call repair(store: f.store, problem: f.problem) -> out: Text
      close fixes f done "repaired: {out}"
    }
  }
  note last_run = today
  note runs += 1
}
```

**Notes.** A workflow that begins a run (not one nested in another, and not
one another `run`s: that one is `spawn`ed, scheduled or started by a signal)
may declare `notes { name: Type = start }`. Each is a value of any type, read
by its name like an input and written with `note name = value`, or, for a
number or a list, `note name += value` (a number is added; an item or a list
is appended). A note is typed: what is written is held to it, and what is
kept is held to it again when it is read.

- *Read at the start, and recorded.* As a run begins, it reads the notes of
  its workflow, and they go on its first line with the version of each. That
  is what the run sees of them, from its first step to its last, but for what
  it writes itself (it reads that back). A run played again, or resumed, reads
  the first line, not the store: it cannot read a value a later run wrote.
- *Written once.* Each `note` step is one transaction on the store, named by
  the run and the step, and then a line of the journal (`note.written`, with
  the value, what the note became, and its version). A step played again
  after a crash finds its answer in the store, or its line in the journal,
  and changes nothing; a run played again from a finished journal does not
  reach the store at all. `leash audit` counts a `note` like any step.
- *Two runs at once.* Every note has a version, counted by writes. `note x =
  v` writes only if the note is still at the version this run last read or
  wrote; if another run wrote it since, the step fails, on record, saying who
  wrote it and when, and writes nothing: the run is begun again and reads
  what the other wrote. `note x = v anyway` writes over whatever is there
  (last writer wins). `note x += v` is applied to what is there at that
  moment, so that additions made side by side all count, and never fails for
  that. A note is not live: another run's later write is not seen by this
  run before it ends.
- *When the program changes.* A kept value that no longer fits the type the
  note is declared with stops the run before it does anything, and says which
  note, what it holds and how to put it right (`leash notes <program>
  <workflow> set NAME JSON`, or `clear NAME`, to start again from the start
  value). A value that still fits is read as it is. A note the program no
  longer declares stays on the board, listed as such, until it is cleared or
  the retention rules take it.
- *Untrusted text.* What was written by someone outside does not become the
  program's own by waiting a day. A note written a value that untrusted text
  reached is refused by the compiler unless the note is declared `Text
  untrusted` (it is then untrusted when read), the text is narrowed to a
  choice type, or `.vouch("why")` says it is safe ([§3](https://github.com/nooticr/leash/blob/main/SPEC.md#3-tools-and-the-applications-code)).
- A note is at most 64 KB as JSON: a note is what the next run must know, and
  the journal is the record of what happened.

**Carried work.** `queue fixes: Fix by store` declares a durable queue of
items, each a `Fix` (a record), named by the field after `by` (a text or a
number): the same store is the same item, whichever run finds it.

| Step | What it does |
|---|---|
| `add fixes item` | carries the item, ready at once |
| `defer fixes item until 2027-01-04` | carries it, ready on that date (or a moment, `"2027-01-04T09:00:00Z"`, or any text that is one) |
| `defer fixes item for 1d` | carries it, ready this long after the step |
| `defer fixes item until connected(item.store)` | carries it, ready when the rule holds; asked of the item each time a run looks for what is ready |
| `for f in fixes.ready { … }` | takes what is ready, oldest first (`limit N`: at most N), and loops over it |
| `close fixes f done` / `close fixes f blocked "why"` | ends the item; a blocked item says why |

Any of the first four takes a reason after it, a text: `defer fixes f for 1d
"the store is asleep"`.

- *Identity.* An item found again while it is still open (ready, deferred or
  held by a run) is the same item: nothing is added, and what it has been
  through is not lost. Found again after it was closed, it is opened again:
  its attempts start from none, its history stays.
- *What an item is, in a loop.* `f` has the fields of its type, and what the
  queue knows of it: `f.attempts` (how many times a run has taken it,
  counting this one) and `f.reason` (the last reason given by whoever carried,
  deferred, closed or let go of it, `""` if none). Each item keeps its last 40
  lines of history (`added`, `deferred`, `taken`, `released`, `done`,
  `blocked`, `reopened`: when, which run, why), which `leash carried` shows.
  `f` can be given back to `defer`, `add` and `close` as it is.
- *Taken, not shared.* Taking an item is one transaction: two runs side by
  side never take the same one, each takes what the other left. A taken item
  is held by the run; one the run does not close is let go as the run ends
  (done, failed or cancelled), ready again with the reason on its history, its
  attempts one more. A run parked on a `wait` or a question keeps what it
  took. A run that died without ending holds it until it is resumed, or until
  a person says `leash carried <program> fixes release ID`.
- *Ready.* An item is ready if it was added, if its moment has come on the
  clock of the run (`leash test` can move it), or if its rule holds when the
  run asks. A rule that fails, or answers something other than true or false,
  leaves the item deferred and says so on the journal line of the step
  (`unsure`). A rule named by an `until` may `check` a tool, which is how an
  application's own data decides: the rule is the only place a `check` is
  allowed outside an `ensure`.
- *On record.* Each `add` and `defer` is a line `queue.put`, each `for … in
  q.ready` a line `queue.taken` (with the items, how many are still
  waiting, and why a rule could not say), each `close` a line `queue.closed`.
  Like a note, each is one transaction named by its run and step: played
  again, it changes nothing, and a run played again from its journal takes
  the items its journal says it took, without asking the queue.
- *Untrusted text* is held as for notes: untrusted text carried into a field
  of an item that is not declared `untrusted` is refused by the compiler, and
  a field that is, is untrusted when taken.

**Same-day continuation.** `on ready fixes as ops` in a workflow (every input
needs a default) begins a run of it, as `ops`, when `fixes` has an item that
is ready by `add`, by a `defer` whose moment has come, or by a person or the
application saying so. `leash serve` looks every ten seconds, and begins one
unless a run it began that way is still going; an item that has been taken
three times without being closed no longer begins runs (a failing run does
not begin itself without end: the item waits for the next scheduled or hand-made
run). An item waiting on a rule does not begin one by itself, since a rule is
asked by a run; the application, which knows when a store is connected, says
so with `POST /carried/fixes/ID/ready`. The run's first line says what began
it (`work ready in fixes`, in `leash team`).

**Showing, editing, clearing.** Whoever may reach the server's own routes (the
`LEASH_TOKEN`, or the machine itself) may use them; on the command line the
board is `--runs DIR`'s `board.json`.

| | Command line | Server |
|---|---|---|
| notes of every workflow, or one | `leash notes <program> [workflow]` | `GET /notes`, `GET /notes/{workflow}` |
| write one, held to its type | `leash notes <program> <workflow> set NAME JSON` | `PUT /notes/{workflow}/{name}` `{"value": …}` |
| clear one, or all | `… clear [NAME]` | `DELETE /notes/{workflow}[/{name}]` |
| queues, and what is in each state | `leash carried <program>` | `GET /carried` |
| the items of a queue, with history | `leash carried <program> <queue> [state]` | `GET /carried/{queue}[?state=]` |
| hand work in from outside | `… <queue> add JSON [until DATE]` | `POST /carried/{queue}` `{"item": …, "until"?, "reason"?}` |
| let go, make ready, close, drop | `… <queue> release\|ready\|drop ID`, `close ID done\|blocked [why]` | `POST /carried/{queue}/{id}/release\|ready\|close`, `DELETE /carried/{queue}/{id}` |

**What is kept, for how long.** The `policy` says it, as for journals:

```
policy {
  keep notes 180d        // a note nobody has written for this long is cleared
  keep carried 30d       // an item is dropped this long after it was closed
  redact emails after 7d // and, as for journals, a note nobody has written
}                        // and a closed item lose these kinds of data
```

`leash prune` (and `leash serve`, hourly) carries these out beside the
journals'. What is still open (ready, deferred or taken) is the work itself
and is never dropped or scrubbed by `redact`. Because a run reads its notes
from its own journal, the journal's `keep journals` and `redact` hold what a
run saw of them, and what a note held is not recoverable from a finished run
once the journal is old. The first line holds only the notes of the
workflow, and `redact` scrubs it like the rest of the journal.

**In a test.** `given last_run = "2026-12-13"` sets a note as an earlier run
left it; an `expect` reads each note as the run left it, and each queue as a
list of its items (their fields, with `id`, `state`, `attempts`, `reason`):
`expect fixes.first.state == "done"`. A test plays one run, on a board of its
own; a second run of the same workflow is tested by a Rust test over
`Engine::board`, with a `FileBoard` (`tests/carried.rs`). `Engine::clock_skew`
moves the clock a run reads, for a deferral of days.

What cannot be done, on purpose: no step reads a queue except by taking what
is ready, so that no run decides on a list another run is changing; no
workflow reads another's notes (what they share goes through a figure, a
signal or a queue); and an item cannot be taken without being counted.

<!-- spec:end -->

<!-- spec:begin "What is remembered of each subject" level=3 -->

### What is remembered of each subject: `memory`

A note belongs to a workflow, and a queue holds work. What a program learns
about one customer, one order, one repository, and needs the next time it
meets that subject, is a `memory`: one record per subject, kept between runs,
read by the task that needs it, written by the engine once that task is done.

```
type Lang  = "en" | "de" | "fr"
type Profile {
  customer_id: Text                 // names the subject
  language:    Lang?                // none until someone writes it
  visits:      Int
  last_words:  Text untrusted       // what the customer wrote: someone else's text
}

memory customer: Profile by customer_id {
  keep 365d                         // a subject nobody wrote about for this long is dropped
  redact emails after 30d           // and what is kept loses these before that
  erase on request                  // `leash memory ... erase` may forget a subject
}

task reply(ticket: Ticket) -> r: Reply {
  reads:     [customer(ticket.customer_id)]         // read as the task begins
  remembers: customer(ticket.customer_id) {         // written once every `ensure` passed
    language,                                        // = language: r.language
    visits:     customer.visits + 1,
    last_words: ticket.text
  }
  goal: "Answer {ticket.text}. They came {customer.visits} time(s) before."
  ensure r.text.words >= 3
}
```

**The declaration.** `memory customer: Profile by customer_id` names a record
type and the field that names a subject (a text or a number). The key given
to `customer(...)` is the value of that field. A subject nobody has written
about is read as the *blank* of its type: nothing in a text, 0, false, an
empty list, none, and its own key in `by`; so every other field of the type
is a `Text`, an `Int`, a `Bool`, a list, an optional type, or a record of
those, and a field that is one of a few texts is written `Lang?`. A memory
shares no name with an input, a note, a queue, a figure or a value of the
program.

**Read as the task begins, and recorded.** `reads: [customer(key)]` gives the
task a value `customer`, of the memory's type, that its goal, its `ensure`s
and its `remembers` read by that name and that the agent is shown with what
else it reads. A task reads one subject of each memory. The read happens once,
before the task's first attempt, and goes on the run's journal as
`memory.read` with the value and the version it had (0 for a subject never
written). Within a run, a subject that the run has already read or written is
not asked of the store again: the run reads back what it saw or wrote, so a
second task of the run sees what the first stored. A run played again, or
resumed, reads the journal and does not reach the store at all.

**Proposed by the task, written by the engine.** `remembers: customer(key) {
field, field: expression }` says what the task proposes to keep. Each field
is one of the record's (not the key's); `language` alone is `language:
r.language`. The proposal is worked out when the task's result is in and
every `ensure` has passed: it is the record as the task read it with these
fields put in, and it goes on the `task.done` line (`remembers`). The engine
then writes it (`memory.written`, with the value and the new version). A task
that does not get that far writes nothing: a reply that failed its checks, or
a task that was abandoned, leaves the memory as it was. A task writes only a
subject it has read, with the same key written the same way, so that every
write is held to a version. A task that is open (`explore`) may not
`remembers`: remember what the picked candidate says in a task after it.

**Two runs at once.** Every subject has a version, counted by writes. A write
is made only if the subject is still at the version the run read: if another
run or a person wrote or erased it meanwhile, the step fails, on record,
saying who wrote it and when, and nothing is written. Begun again, the run
reads what is there now. A write is one transaction named by the run and the
step: played again after a crash, it changes nothing, and finds its answer in
the store or its line on the journal.

**Untrusted text.** What was written by someone outside does not become the
program's own by being kept. Text that untrusted text reached (the ticket,
and what a model wrote after reading it) may be written only to a field of
the record that is marked `untrusted`, or narrowed to a choice type, or
vouched for with `.vouch("why")`; the compiler refuses the rest. A field
marked `untrusted` is untrusted when read, so a task that reads a memory with
such a field is a task that reads untrusted text, and the rules of [§3](https://github.com/nooticr/leash/blob/main/SPEC.md#3-tools-and-the-applications-code) hold
for it: it is not offered a tool that acts.

**What is kept, for how long.** `keep 365d` drops a subject nobody wrote
about for that long; `redact emails after 30d` takes these kinds of personal
data out of what is kept (the kinds of [§8](https://github.com/nooticr/leash/blob/main/SPEC.md#8-people-and-access)'s `redact`: emails, phones, cards,
ibans, ssns), counted from the last write. `leash prune` and `leash serve`
(hourly) carry them out beside the journals' own. Because a run reads a
subject from its journal, the journal's `keep journals` and `redact` hold
what the run saw of it.

**Erasing.** `erase on request` declares that subjects of this memory may be
forgotten: `leash memory <program> erase customer c-42` (or `DELETE
/memory/customer/c-42` on the server) writes a *tombstone*: a version that
holds nothing, read afterwards as the blank, and counted as a write by every
run that had read the subject before it (their writes are refused). The
erasure also takes the subject's value out of what the journals of *finished*
runs under `--runs` hold of it (`memory.read`, `memory.written`, and what
`task.done` proposed), leaving the events, their order and their addresses;
and it is on a journal of its own, `memory.erasures.journal` beside them
(`memory.erased`: which subject, who, when, which version). What a task made
of the value (a reply that quotes it) is the run's result, and is held by the
run's own `keep journals` and `redact`. A memory that does not say `erase on
request` is not erased by hand: a program says it, so that what the plan
promised is what the people who read it saw.

| | Command line | Server |
|---|---|---|
| what is remembered | `leash memory <program>` | `GET /memory` |
| the subjects of one | `leash memory <program> list customer` | `GET /memory/customer` |
| one subject, with its version | `leash memory <program> show customer c-42` | `GET /memory/customer/c-42` |
| forget one | `leash memory <program> erase customer c-42` | `DELETE /memory/customer/c-42` |

**In a test.** `given customer("c-42") = Profile { ... }` sets what a memory
held before the run; an `expect` reads each memory as the list of what it
holds of its subjects (`expect customer.first.visits == 4`), and `expect event
memory.written in reply` reads the journal.

What cannot be done, on purpose: no step reads a memory except through a
task that names it, so that every read and write is on the task's line and
its version; a model cannot write a memory (it proposes a value of the
record's type, and the program's own expressions say which field it fills);
and a subject cannot be read for a key the task has not said.

<!-- spec:end -->

<!-- spec:begin "What is said in a conversation" level=3 -->

### What is said in a conversation: `session`

A customer's ticket goes back and forth. A `session` gives a task the last
turns of the conversation it belongs to, and keeps the turn it is about to
add, as a memory keeps a record: by a key, versioned, on the journal.

```
session chat by ticket {
  window 20 turns                    // what a task is given, and what is kept
  keep 30d                           // a conversation nobody added to for this long is dropped
  redact emails after 7d
  erase on request
}

task answer(m: Message) -> r: Reply {
  reads:     [chat(m.ticket)]                                  // `chat`: the turns so far
  remembers: chat(m.ticket) { user: m.text, assistant: r.text }  // one more, once the checks pass
  goal: "Answer {m.text}. The conversation so far: {chat}"
  ensure r.text.words >= 3
}
```

`chat` is a list of turns, each `{ user: Text, assistant: Text }` (the type
is `ChatTurn`: the session's name, capitalized, and `Turn`), oldest first, at
most `window` of them; a conversation with none yet is the empty list. A turn is what was said and what the agent
answered, and both are untrusted: what a customer wrote, and what a model
made after reading it. A task that reads a session is a task that reads
untrusted text, and the rules of [§3](https://github.com/nooticr/leash/blob/main/SPEC.md#3-tools-and-the-applications-code) hold for it. Everything else is as for a
memory ([§8](https://github.com/nooticr/leash/blob/main/SPEC.md#8-people-and-access)): the key may be a text or a number; the read goes on the journal
as `memory.read` with the version, and the turns in it are what the task
was given; the turn is added after every `ensure` has passed (`memory.written`,
the turns as they are now, the oldest dropped past `window`); a write is held
to the version read, so two runs on one conversation do not both add; `keep`,
`redact`, `erase on request` and `leash memory <program>` work as they do
for a memory. In a test, a session is given as the list of its turns
(`given chat("t-1") = [ChatTurn { user: "Hi", assistant: "Hello" }]`), and
`expect chat.first.len == 2` reads the turns of its first conversation.

What is not done: a conversation that grows past its window loses its oldest
turns; a task that summarizes them first (a declared task that reads the
turns about to leave and writes a memory) is how a program keeps what matters
longer, and the engine does not do it for it.

<!-- spec:end -->

<!-- spec:begin "One program, many client businesses" level=3 -->

### One program, many client businesses: tenants

The same employee often serves many businesses. Each is a **tenant**: a run
belongs to exactly one, from its first line to its last, and everything the
program keeps (journals, board, notes, queues, memory, lessons, the inbox,
versions, questions, the owner's settings of rules, samples) is that tenant's
and no other's. A program that says nothing of tenants serves one, `default`,
and is as it always was.

```
tenant Shop {                        // what the program must know of each client
  name:               Text
  voice:              Text
  refund_limit_cents: Int  = 5000    // a default: the profile may leave it out
  zone:               Text = "Europe/Paris"
}

quota {                              // what one tenant may use of a server
  runs 120 per hour
  runs 1000 per day
  concurrent 3                       // runs of it played at once
  weight 2                           // its share in the fair queue (1 if unsaid)
  money "40.00" USD per day          // a `limit` of the policy, counted per tenant
}

workflow main(order: Text, cents: Int) -> Text {
  if cents > tenant.refund_limit_cents { return "{tenant.name}: the owner decides" }
  …  "Voice: {tenant.voice}"
}
```

- *Identity.* A tenant id is 1 to 63 of `a-z`, `0-9`, `-` and `_`, beginning
  with a letter or a digit: a safe identifier, checked wherever one enters (a
  flag, a header, a path, a file name) before any path is made from it. A
  run's tenant is said once, in the `tenant` of its first line, and never
  changes. `leash run --tenant ID`, a call to `leash serve` for the tenant
  (below), a signal or `emit` for it, a schedule of it, a `spawn`, `start`
  or `emit` step of one of its runs: all are the same tenant, since all are in its
  folder. A resumed run whose first line says another tenant than the one it is
  asked as, or than the folder it is in, is not played; `leash audit` reports
  a journal whose first line and folder are not one tenant.
- *Isolation is the folder.* A tenant's state is `<runs>/tenants/<id>/`: its
  journals, `board.json` (figures, notes, carried work, memory, sessions,
  lessons, rule settings, sampling state, the windows of its limits),
  `signals/`, `watch/`, versions kept, `quota.starts`, `transport/`. The engine
  finds all of it *beside the journals*, so a path is never made from a tenant
  in a feature: the folder is chosen once, from the id, where the run, the
  server or the command begins, and the engine refuses a journal outside the
  folder of the tenant it is told the run is for (`tenant `x`: its runs are kept in
  <runs>/tenants/x/`). `default` is the runs folder itself, so a folder of runs
  written before tenants is the default tenant's, unchanged, and nothing is
  migrated. A program has no word for a path or for another tenant: it cannot name
  or read one. A `limit … per hour`, `limit money … per month` and the rest of the
  policy's windowed limits are counted on the tenant's board, so they are
  *per tenant*; `per tenant` may be written after them to say so
  (`limit tool_call mail.send to 40 per hour per tenant`).
- *The profile.* `tenant Name { field: Type [= default] … }` declares what the
  program must know of each client; the type is a record, `Name`, and
  `tenant.field` reads it in a workflow, a gate, a rule or a test. The values
  are the operator's: a file `tenants/<id>.json` beside the program
  (`LEASH_TENANTS` names another folder), or, with `from tool crm.client` in
  the declaration, the answer of a tool of the application called with
  `{"tenant": id}` (settings live in the application's database and are read
  through a tool). It is read once, as the run begins, held to the declaration
  (a missing field with no default, an unknown field, a value of the wrong type
  refuse the run, naming the tenant and the field), and written on the run's
  first line as `profile`: a run played again reads it from there and calls
  nothing. `leash check` holds every `tenants/*.json` to the declaration (and
  fails if one does not hold); `leash tenants <program> check` says the same
  for each. `default` is a tenant like another where a program declares a
  profile: it needs `tenants/default.json`.
- *Quotas and fairness.* `quota` names, for each tenant of a server, the runs
  it may begin in a window (`per hour`, `day`, `week`, `month`, `30d`: windows
  as in *Limits over time and by key*), how many of its runs are played at
  once, its weight, and its money (a line of the policy's limits, counted
  per tenant as above). A run begun over a quota is refused before it exists:
  `429` on the server, with a message saying which tenant and which quota, an
  error of `leash run`, a failed `spawn` step. The starts are counted in the
  tenant's own `quota.starts`. `leash serve --max-runs N` plays at most N runs at
  once, over all tenants, in a fair queue: when places are fewer than runs that
  are ready, the next place goes to the tenant that has had the fewest for its
  weight, the oldest run first within it, so a tenant with a hundred runs
  waiting cannot keep another with one waiting behind them. Without
  `--max-runs` the server plays every run at once, as it did.
- *The command line.* `--tenant ID` on a command that reads `--runs` points it at
  the tenant's folder: `status`, `audit`, `answer`, `cancel` (the journal
  named must be that tenant's), `scores`, `score`, `steps`, `judges`,
  `learn`, `memory`, `notes`, `carried`, `emit`, `tick`, `rules`, `team`,
  `versions`, `prune`. Without it they read the default tenant (a tenant's
  runs are not among the default's: they are in a folder of their own).
  `leash run --tenant ID` keeps the run in `<runs>/tenants/ID/` (`.leash/runs`
  if `--runs` is not given; a `--journal` named with no folder goes there, one
  named elsewhere is refused). `leash tenants <program> [list | show ID |
  check] [--runs DIR] [--format json]` lists the tenants (folders and profile
  files), shows one (its folder, profile or why it has none, runs by state,
  quota used) or checks every profile file. `leash serve` takes no `--tenant`:
  it serves all of them.
- *On the server.* `POST /tenants/{id}/runs`, `GET /tenants/{id}/runs/{id}`,
  `POST /tenants/{id}/signals`, `GET /tenants/{id}/rules`, … : every route of
  [§12](https://github.com/nooticr/leash/blob/main/SPEC.md#12-the-server) under `/tenants/{id}`, answered by that tenant's server over its folder;
  the header `X-Leash-Tenant: id` says the same (a call that says two tenants
  is a `400`). The routes without either are the default tenant's, and show none
  of another's. `GET /tenants` lists the tenants; `GET /tenants/{id}` shows one
  (as `leash tenants show`). A tenant that has no folder is made when a call
  begins something in it (a program that keeps profiles in files makes none
  for an id with no valid profile: `422`); a look at one that does not exist is
  a `404` that makes nothing. The server starts, for each folder and profile
  file it finds, what it starts for the default tenant: the runs under way
  are resumed, the schedules begin their runs *for each tenant*, ready work
  begins what listens. An endpoint (`expose`) is reached under the tenant's
  path, and its key is the variable `<KEY>__<TENANT>` (`SDR_KEY__ACME`, the
  tenant in capitals, `-` as `_`): a tenant with no such variable has no door
  that the shared key opens, since a caller of one tenant must not be able to
  name another's. `LEASH_TOKEN`, the owner's, opens all.
- *Between members, and over NATS.* A signal one member's run emits is handed
  to the tenant of the same name in the members that hear it. Over a
  transport its subject is `leash.<workspace>.signal.<signal>.<tenant>` (the
  `default` tenant's is as before, `leash.<workspace>.signal.<signal>`; the
  dead-letter subject follows the same rule) and its message id begins with
  `<tenant>~`: a tenant's consumer filters on its exact subject, and a message
  that arrives by another tenant's subject is buried, not taken. `leash emit
  --tenant ID` publishes to it.
- *In a test.* `tenant acme` plays the test for a tenant, its profile from
  `tenants/acme.json`; `tenant acme = Shop { name: "Acme", voice: "plain" }`
  gives it inline. A program that declares `tenant` is tested for one: a test
  that says none fails, saying so. `examples/tenants` has two tenants and
  tests for each.

What cannot be done, on purpose: no step names or reads another tenant, no
profile can change during a run, and a tenant that is not yet a folder cannot be
looked at into being. What is not done: a tenant's folder is not a security
boundary against the operator (one process serves all of them and holds the
token), and the per-tenant memory of a model is not a thing the engine has.

<!-- spec:end -->
