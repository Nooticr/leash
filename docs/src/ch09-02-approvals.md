# Approvals and gates

An `ask` is written at one place in one workflow. Many decisions are not
about a place but about an *action*: every refund, from whichever workflow,
by whichever agent, through a `call` or a model's choice, should be seen by
someone in finance first. Writing an `ask` before each of them would miss
the one written next month. The **policy** says it once, for every run:

```leash,fragment
policy {
  approve tool_call shop.refund by owner timeout 24h
}
```

A program has one `policy` block, at the top level of a file; files it
imports add their lines to it. This section covers its lines about people
and conditions: **approvals**, which put a person before each call;
**gates**, which hold each call to a condition; **limits**, which cap what a
run may do; and **policies for one agent**, which narrow what that agent may
touch. Its lines about data and the network are in
[Protecting data](ch08-03-data.md), and its rules the owner can move are in
the [next section](ch09-03-autonomy.md).

## A person says yes to each call: `approve`

*Listing 9-8: every refund waits for the owner (main.leash)*

```leash
use roles { owner, clerk }

type Order { number: Text, cents: Int }

api shop {
  url: SHOP_URL
  key: SHOP_TOKEN
  tool find_order(order: Text) -> Order                get  "/orders/{order}"         "Find an order by its number."
  tool refund(order: Text, cents: Int) -> Text once    post "/orders/{order}/refund"  "Refund an order, in cents."
}

policy {
  approve tool_call shop.refund by owner timeout 24h
}

main(order: Text = "A-17") -> Text {
  access { run: [owner, clerk]  decide: [owner] }
  call find_order(order: order) -> found: Order
  call refund(order: found.number, cents: found.cents) -> receipt: Text
  return receipt
}
```

The form:

```leash,fragment
approve tool_call <set>.<tool | *> by <role> [, not starter] [, quorum <N> of [<role>, ...]] [, timeout <duration>] [, refused skip ["<words>"]]
```

- `tool_call shop.refund` names the calls: one tool, or every tool of a
  set with `shop.*`.
- `by owner` is the role that answers.
- `timeout 24h`: a question nobody answers in that time is a no, given in
  the engine's name. A run does not wait on a forgotten question for ever.
- The same line may be written as a sentence: `owner approves shop.refund
  within 24h`.

No such call goes out before a person of that role has said yes to *that
very call*, tool and arguments. Against the test server of
[Declaring tools](ch08-01-declaring.md), the run looks the order up, then
stops before the refund:

```bash
leash run . --as clerk --journal run.jsonl --view lines
```

```text
#1    1             main             run.started         main by clerk  plan 0836eb779860…
#2    1             main             workflow.started    
#3    1.1           found            tool.called         shop.find_order({"order":"A-17"})
#4    1.1           found            tool.returned       ok  {"number":"A-17","cents":4500,"email":"ana@example…
#5    1.1           found            call.done           
#6    1.2           receipt          ask.waiting         owner: Allow this call to shop.refund? {"order":"A-17","cents":4500}  [approve | reject]
-- waiting for a human
   1.2!55244a7b  owner: Allow this call to shop.refund? {"order":"A-17","cents":4500}  [approve | reject]
```

The question shows the arguments. Its id, `1.2!55244a7b`, is the step and a
mark of the call: asked again with other arguments, it would be another
call and another question.

```bash
leash answer run.jsonl '1.2!55244a7b' approve --as owner
leash run . --journal run.jsonl --view lines
```

```text
recorded: owner answered `approve` to 1.2!55244a7b. Run again with the same journal to continue.
-- resuming: 7 event(s) already in the journal
#8    1.2           receipt          tool.called         shop.refund({"order":"A-17","cents":4500})
#9    1.2           receipt          tool.returned       ok  refunded A-17
#10   1.2           receipt          call.done           
#11   1             main             workflow.done       
#12   1             main             run.done            refunded A-17
-- done
"refunded A-17"
```

`leash audit` reads the journal afterwards and lists every call that acted,
and who said yes:

```bash
leash audit . run.jsonl
```

```text
3 of 3 planned step(s) played
1 call(s) to tools that act:
  1.2  shop.refund(order: A-17, cents: 4500)  approved by owner
chain: intact, 12 line(s) chained; head efa0097f58dd2d4c52474bd65a21bfdfc412ff0cc479dcf98d668dad6343e364
head: the head the engine kept beside it (efa0097f58dd) is its last line
```

When an agent makes the call, the same happens in the middle of its task:
the run waits, and *no model is called while it waits*. On a yes, that call is
made and the agent goes on from there. What it did before is read back from the
journal: no turn is paid for twice, and no call it had made is made again. The
wait is not an attempt
of its own: the task goes on as the same attempt (the journal says
`task.attempt_resumed`), and none of its retries is spent on it. In a test,
the first `returns` answers that attempt, before and after the answer:

```leash,fragment
test "the retry finds the refund the owner let through" {
  run main() as owner
  task pay calls refund(order: "A-1") returns "refunded"
    then calls refund(order: "A-1") returns "A-1 refunded"
  answer pay with approve
  tool refund returns "ok"
  expect event once.found
}
```

Attempt 1 asks for the refund and waits; the owner says yes, the refund is
made, and the attempt hands in `"refunded"`, which a check that wants the
order named refuses.
Attempt 2 asks for the same refund, and is told it was done (a `once`
tool). On a no, the task fails
there and then: nothing is sent, no model is called to hear it, and nothing
is tried again, since another attempt would only ask the same question.

When an agent asks for several calls in one turn, they are asked about one at a time,
since a no to the first ends the task, and the others with it. Under `refused skip`,
next, a no ends nothing: their questions are then put together, and may be answered in
any order. It is the same for calls that a [rule](ch09-03-autonomy.md) asks about.

### A no the agent hears: `refused skip`

Sometimes a no is not the end of the work: the refund is refused, and a voucher would
do. `refused skip` at the end of the line has the agent hear it and go on:

*Listing 9-9: refused, the agent does something else (main.leash)*

```leash
use roles { owner }

agent desk { provider: local  model: hub::text::qwen_0_5b }

api shop {
  url: SHOP_URL
  key: SHOP_TOKEN
  tool refund(order: Text, cents: Int) -> Text once   post "/orders/{order}/refund"  "Refund an order, in cents."
  tool voucher(order: Text, cents: Int) -> Text once  post "/orders/{order}/voucher" "Give the customer a voucher, in cents."
}

policy {
  approve tool_call shop.refund by owner, timeout 24h, refused skip "Offer a voucher instead"
}

main(order: Text = "A-17", complaint: Text = "It came broken.") -> Text {
  agent: desk
  said: Text = task settle {
    goal:  "Order {order} cost 45.00. The customer writes: {complaint}\nSettle it, and say in one sentence what was done."
    tools: [refund(order: order), voucher(order: order)]
    ensure said.words <= 30 else "one sentence"
  }
  return said
}

test "refused, the desk offers a voucher" {
  run main() as owner
  task settle calls refund(cents: 4500) calls voucher(cents: 2000) returns "The customer has a voucher of 20.00."
  answer settle with reject "too soon after the last one"
  tool voucher returns "ok"
  expect !called refund
  expect called voucher(order: "A-17", cents: 2000)
}
```

Whoever says no can say why:

```bash
leash answer run.jsonl '1.1!c372f60a' reject --as owner --reason "too soon after the last one"
```

The refund is not made. The agent reads, as the answer to its call, that a person refused it,
the reason, and the words of the line:

```text
refund: `refund` was not called: a person refused its call to shop.refund: too soon after the last one. Offer a voucher instead. Do not make this very call again. Go on without it, or make another one that answers what was said; if the task is done, hand in the result with `submit`.
```

It is the same attempt, so what it had read and done is not paid for again. A question left past its
`timeout` is a no like any other. The reason is kept on the journal with or without
`refused skip`; without it, the task fails and its failure says why.

An approval is also one of the four ways to let untrusted text reach a tool
that acts ([Untrusted text and acting tools](ch08-02-untrusted.md)): a
person sees each call before it is made.

## Who may say yes: separation of duties

Some yeses should come from someone other than the person who asked, or
from two people. Two more parts of `approve` say so:

- **`not starter`**: the person who started the run cannot say yes to its
  calls.
- **`quorum 2 of [finance, owner]`**: two different people, each of one of
  those roles, must say yes. The engine asks one question for each.

A person is named with `--who`, when a run starts and when a question is
answered (`leash run --as clerk --who ana`, `leash answer ... --as finance
--who dana`), or by the token or the application that calls the server. `Ana` and `ana` are one
person. A yes that gives no name is refused where it could be the starter's, or that of the one who
already said yes: name both. A question of your own, an `ask`, can leave people out too, or be for one alone:
[Work given to people](ch11-08-people.md).

A gate may read the clock, through `business_hours`, true on a weekday from
09:00 to 17:00 in a time zone (or the hours given), except on the days you
list as `holidays: ["2026-12-24", "12-25"]` (a date, or the same day every
year). Listing 9-10 puts these together, with a limit:

*Listing 9-10: two people, neither the starter, in office hours, and 500.00
a run at most (main.leash)*

```leash
use roles { owner, finance, clerk }

agent desk { provider: local  model: hub::text::qwen_0_5b }

api shop {
  url: "https://api.shop.example/v1"
  tool refund(order: Text, cents: Int) -> Text once post "/orders/{order}/refund" "Refund an order, in cents."
}

policy {
  approve tool_call shop.refund by finance, not starter, quorum 2 of [finance, owner] timeout 4h
  gate tool_call shop.refund { require business_hours("Europe/Berlin") }
  limit total shop.refund.cents to 50000
}

main(order: Text = "A-17", cents: Int = 1500) -> Text {
  agent: desk
  access { run: [owner, clerk, finance]  decide: [owner, finance] }
  receipt: Text = task pay {
    goal:  "Refund order {order} for {cents} cents with refund, then say it is done"
    tools: [refund]
    ensure receipt.contains(order)   else "it names the order"
  }
  return receipt
}

test "two people, neither the starter, in office hours" {
  clock "2026-03-02T10:00:00Z"
  run main() as clerk who ana
  task pay calls refund(order: "A-17", cents: 1500) returns "A-17 refunded"
  tool refund returns "ok"
  answer pay with approve as finance who dana
  answer pay with approve as owner who omar
  expect done
}

test "on a Sunday the gate is shut" {
  clock "2026-03-01T10:00:00Z"
  run main() as clerk
  task pay calls refund(order: "A-17", cents: 1500) returns "A-17 refunded"
  expect failed
  expect event gate.blocked in pay
}

test "more than 500.00 in one run is refused" {
  clock "2026-03-02T10:00:00Z"
  run main(cents: 60000) as clerk
  task pay calls refund(order: "A-17", cents: 60000) returns "A-17 refunded"
  expect failed
  expect event gate.blocked in pay
}
```

In a test, `clock "..."` sets the moment the run begins, `as clerk who ana`
names the starter, and `answer pay with approve as finance who dana` is one
person's yes.

```bash
leash test .
```

```text
ok    two people, neither the starter, in office hours  (22 events)
ok    on a Sunday the gate is shut  (12 events)
ok    more than 500.00 in one run is refused  (12 events)
3 test(s), 0 failed

checks that would let a wrong result through (wrong results made from what the tests hand in, played with no model):
  main/pay
      `receipt` would pass as its input `order` given back (A-17); the same said over and over, a thousand words long
  to close one: name what the text must say, bound its length (`.words`), compare it with what the task read, or have a model read it (`ensure judge "..."`)
```

A yes the policy does not take is refused where it is given. A test in
which `dana` starts the run and then approves it fails with:

```text
answer `pay`: `dana` began this run and may not approve its call (the policy says `not starter`): someone else must say yes
```

To test that this is so, say it: `answer pay with approve as finance who dana refused "began this run"`. The test then fails if the
yes is taken, and the question waits for the next `answer`.

## When nobody answers: a backup, and how it ends

A question waits for a person, and people are away. `else <role> after
<duration>` puts a question nobody answered to a second role, and
`timeout` says when waiting is over: unanswered, the call is a no; with
`skip "why"`, the call is let go and the agent goes on without it.

*Listing 9-11: a backup for refunds, and notes that may be skipped (main.leash)*

```leash
use roles { owner, finance, admin }

agent billing { provider: http  url: "http://agent.invalid" }

api shop {
  url: SHOP_URL
  tool refund(order: Text, cents: Int) -> Text  post "/orders/{order}/refund"  "Refund an order, in cents."
  tool note(order: Text, text: Text) -> Text  post "/orders/{order}/notes"  "Note on an order."
}

policy {
  approve tool_call shop.refund by finance, else admin after 4h, timeout 24h
  approve tool_call shop.note by finance, timeout 24h skip "nobody was there to approve the note"
}

workflow settle(order: Text) -> Text {
  agent: billing
  access { run: [owner]  decide: [owner] }
  task pay -> said: Text {
    goal:  "Refund order {order}, then say what was done."
    tools: [refund]
    ensure said.contains(order)
    on fail { notify owner "{order} was not settled" }
  }
  return said
}

workflow annotate(order: Text) -> Text {
  agent: billing
  access { run: [owner]  decide: [owner] }
  task jot -> said: Text {
    goal:  "Note order {order}, then say what was done."
    tools: [note]
    ensure said.contains(order)
    on fail { notify owner "{order} was not settled" }
  }
  return said
}

test "nobody of finance answers in four hours: admin does" {
  run settle(order: "A-1") as owner
  task pay calls refund(order: "A-1", cents: 300) returns "refunded A-1"
  tool refund returns "ok"
  later 5h
  answer pay with approve as admin
  expect done
  expect event ask.escalated in pay
}

test "nobody answers the note in a day: it is not made" {
  run annotate(order: "A-2") as owner
  task jot calls note(order: "A-2", text: "called") returns "nothing noted on A-2"
  later 25h
  expect done
  expect event approval.skipped in jot
}
```

- The backup is asked once the time has passed (under `leash serve`, at that
  moment; without it, when the run is next played): a line `ask.escalated`,
  once, and the question now names both roles. Before then, `admin` may not
  answer it.
- `timeout 24h` alone is a no in the engine's name; `skip "why"` lets the
  call go: the agent is told it was not made and why, and the run says so
  (`approval.skipped`). A `call` step needs what its tool answers, so the
  compiler refuses one whose approval may be skipped.
- An `ask` step takes the same backup: `ask finance -> ok: Approval {
  label: "Go?"  else admin after 2h  timeout 1d then abort }`.
- An `ask` arm of a rule takes them too: `ask owner for mail.send, else
  admin after 4h, timeout 1d skip "…"`. One rule over every action can so
  stand for many `approve` lines, and let each client choose which of those
  calls go alone ([One rule for every action](ch09-03-autonomy.md#one-rule-for-every-action-set-by-each-client)).
- `leash carried <program> --figures` says how long approvals waited, by the
  agent whose run asked and by the role that answered, and how many went to
  a backup.

## A question that does not hold the run: `queued`

While a question waits, the whole run waits with it: what it was to hand in
is not handed in, and the next moment of its `schedule` is skipped. One
unanswered card on a Friday evening would stop an agent's daily runs until
Monday. `queued` puts the call in the person's queue instead, and the run
goes on.

*A reply queued for the owner, and what follows the answer (main.leash)*

```leash
use roles { owner, admin }

agent support { provider: http  url: "http://agent.invalid" }

type Decided { tool: Text, decision: Text, result: Text }

signal approval_decided: Decided

api mail {
  url: "http://mail.invalid"
  tool reply(thread: Text, body: Text) -> Text  once by thread  post "/threads/{thread}/reply"  "Reply on a thread."
}

policy {
  approve tool_call mail.reply by owner, else admin after 4h, timeout 3d queued
}

workflow daily(thread: Text) -> Text {
  agent: support
  access { run: [owner]  decide: [owner] }
  task answer -> said: Text {
    goal:  "Answer the customer on thread {thread}, then say what was done."
    tools: [reply]
    ensure said.exists
  }
  return said
}

workflow follow_up(d: Decided) -> Text {
  on signal approval_decided as owner
  access { run: [owner] }
  return "{d.tool}: {d.decision}"
}

test "the run ends at once; the owner says yes later" {
  run daily(thread: "t-1") as owner
  task answer calls reply(thread: "t-1", body: "On its way") returns "queued the reply"
  tool reply returns "sent"
  answer queued reply with approve
  expect done
  expect event approval.queued
  expect event approval.decided
  expect begun follow_up
}
```

- The call is handed to a run of its own, begun as `spawn` begins one, with
  the tool and its exact inputs: it asks the owner (and `admin` after four
  hours), calls no model, makes the call on a yes, and makes none on a no
  or when three days have passed. `approval.decided` says which (`made`,
  `refused`, `skipped`).
- The agent is told, as the tool's answer: "Queued for the approval of
  owner (id …): `reply` will be made if they approve. Do not call it
  again." Its run ends `done`, and `leash status` lists the queued call
  with the run that asks and where it stands.
- The same call queued twice, by one run or by the run played again, is
  one question. A later run that asks for it while it waits is told it
  already waits, and queues nothing. To make two drafts for one thread the
  same call while it waits, name the input in the set:
  `pending: [send_reply by thread]`. Once decided, the next draft for the
  thread is asked about again; `once by thread` would stop it for good.
- A call the owner refused, with these very inputs, is not asked again for
  seven days: a later run that asks for it begins nothing, and its agent is
  told it was refused and to propose something different. Other inputs, or
  the same call after seven days, are asked about as usual; a call nobody
  answered is asked again.
- The owner may change the call as they approve it, below.
- `signal approval_decided` raised by the run of the call wakes the
  workflows that listen: a reply made closes its item, a post refused is
  drafted again. Its record may name `tool`, `inputs`, `decision`,
  `result`, `run`, `id`, and `agent` and `task`: who asked for the call,
  and in which task, for a tool offered to several agents. `edited` and
  `asked` say what the owner changed, and what it was.
- `, queued` goes on an `ask` arm of a rule too: `ask owner otherwise, else
  admin after 4h, timeout 3d, queued`. A `call` step, which needs its
  answer now, is refused a tool the policy may queue.

### Approving with a change: `edits`

A reply that is right but for one sentence should not be refused, drafted
again and asked about again. Whoever approves a queued call may change its
inputs in the same answer:

```bash
leash answer runs/r1-q-9f2c.jsonl '1.q!55244a7b' approve --as owner --who ana \
  --edits '{"body": "It arrives on Tuesday."}'
```

On a server, `"edits": {"body": "..."}` goes beside `"answer": "approve"`.
Each input named takes the value given, `null` drops an optional one, and
the call is made once, with them. It is held to all a call is held to: the
tool's contract, the data and address lines of the policy, its limits, its
rules. An edit the tool does not take is refused where it is given, and the
question stays open. The journal keeps what was asked and what was made
(`approval.edited`), so a run stopped between the yes and the call makes the
edited one, and `leash audit` names who changed what:

```text
  1.q  mail.reply(body: It arrives on Tuesday., thread: t-1)  approved by ana (owner), who changed body (was: On its way)
```

A question that takes edits says so (`"edits": true` in its `context`). A
call that two people must approve takes none, since each would have said yes
to another call. To hold a call to what was asked, say it on the line or the
arm:

```leash,fragment
approve tool_call shop.refund by finance timeout 24h queued as asked
```

In a test, `answer queued reply with approve edits (body: "...")` is that
answer.

## A condition on every call: `gate`

A gate holds every matching call to a condition, with no person:

```leash,fragment
gate tool_call <set>.<tool | *> { require <condition> }
```

A call that does not meet it is refused to the agent (`gate.blocked`), and
the task fails on it at once, with no retry. Written in the policy, a gate
holds for every run. Written in a workflow, it holds for everything inside
that workflow. Its condition reads what stands at the moment of the call:
the context, the team's figures, the clock through `business_hours`.

The **context** is a set of values given when a run starts, by the
application that starts it (`leash run --context JSON`, or `context` in
`POST /runs`), declared with `use context`. Every workflow reads them by name. With a type (`use context { quota: Int, plan: Plan, note: Text? }`)
a value is held to it before the run begins, and the compiler knows what may be done with it; without one, its type is known only as it is read. Listing 9-12 stops sending mail
once the week's quota is used:

*Listing 9-12: a gate in a workflow, on a context value (main.leash)*

```leash
use roles { owner }
use context { quota }

agent writer { provider: local  model: hub::text::qwen_0_5b }

tools mail {
  url: "https://tools.example/mcp"
  tool send(to: Text, text: Text) -> Text once   "Send a mail."
}

main(to: Text = "ana@nord.example") -> Text {
  agent: writer
  gate tool_call mail.* { require quota.week < 400 }
  sent: Text = task write {
    goal:  "Write and send, with send, a two-line welcome to {to}"
    tools: [send]
    ensure sent.contains(to)   else "it says who it went to"
  }
  return sent
}

test "under the week's quota the mail goes" {
  run main() as owner
  given quota = { week: 120 }
  task write calls send(to: "ana@nord.example", text: "Welcome!\nGlad you are here.") returns "Sent to ana@nord.example."
  tool send returns "sent"
  expect done
}

test "past it, the gate is shut" {
  run main() as owner
  given quota = { week: 400 }
  task write calls send(to: "ana@nord.example", text: "Welcome!") returns "Sent to ana@nord.example."
  expect failed
  expect event gate.blocked in write
}
```

```bash
leash test .
```

```text
ok    under the week's quota the mail goes  (11 events)
ok    past it, the gate is shut  (10 events)
2 test(s), 0 failed

checks that would let a wrong result through (wrong results made from what the tests hand in, played with no model):
  main/write
      `sent` would pass as its input `to` given back (ana@nord.example); the same said over and over, a thousand words long
  to close one: name what the text must say, bound its length (`.words`), compare it with what the task read, or have a model read it (`ensure judge "..."`)
```

`given quota = { ... }` sets the context in a test. A gate's condition may
ask a [rule](ch07-04-traits.md#rules-a-condition-with-a-name). A gate that
matches no declared tool is refused, since it would guard nothing:

*Listing 9-13: a gate on tools that do not exist*

```leash,fails
use roles { owner }
tools mail {
  url: "https://tools.example/mcp"
  tool send(to: Text, text: Text) -> Text once   "Send a mail."
}
policy { gate tool_call crm.* { require true } }
main { say "x" }
```

```text
main.leash:6:25: policy: `crm.*` matches no declared tool (write `set.tool` or `set.*`)
       6 | policy { gate tool_call crm.* { require true } }
         |                         ^^^^^
not checked until these are fixed: where each agent's failure goes, where text from outside goes
1 error(s): nothing was run
```

The same holds for every line of the policy: a line that could never apply,
naming a tool or a role that does not exist, is refused.

## Limits

A limit caps what a run, or every run together, may do:

| Line | Meaning |
|---|---|
| `limit tool_call shop.* to 20` | calls per run; the one too many is refused |
| `limit total shop.refund.cents to 50000` | the sum of one `Int` input over a run's calls |
| `limit tool_call mail.send to 3 per day per customer(to)` | per window, and per value of one input |
| `limit tool_call mail.send to 40 per sliding hour` | in any sixty minutes, not per clock hour |
| `limit turns 60 per 1m else wait` | per window; the one too many waits for the next window |
| `limit turns 300`, `limit tokens input 200000` | model turns, tokens per run |
| `limit money "2.00" USD`, `limit money "20.00" USD per day` | money per run, per day for all runs; every agent needs a `price` |
| `budget { cost: 0.50 USD }`, in a workflow | [money for that workflow](#a-workflows-own-limit-in-money), each time it is run |

A limit reached is refused like a shut gate: `gate.blocked`, and the task
fails without a retry. Where that tool has already answered this attempt, the agent is told instead, once, that
the call was not made and why, and may still hand in its result; a second one over the limit fails the task. A call is counted by its key: made again after a
crash, it counts once. A `require` holds one call; a `limit total` holds the
run: together they say "at most 200.00 a refund, and 500.00 in all".

A limit over a window may have what goes over it wait instead: `else wait`.
It suits a service or a provider that takes so many calls a minute, or a
second, for all your runs together: the call, or the model's turn, goes out
when there is room, and nothing fails. With `limit tool_call crm.find to 5 per
sliding 1s else wait`, a thousand runs that ask at once are served five a
second, in the order they came. The
full list, with the windows and keys, is in the Reference under
[policy](appendix-01-reference.md#policy) and
[Limits over time and by key](appendix-01-reference.md#limits-over-time-and-by-key).

### A workflow's own limit in money

`limit money` holds for a whole run. A `budget` with a `cost` holds for one workflow, each time it is run, and may be worked out from its
inputs: a report ordered for a dollar spends no more than a dollar on models. Listing 9-13b looks at several firms, each with a share of
its own, and all of them with what the caller says.

*Listing 9-13b: so much for each firm, and so much in all (main.leash)*

```leash
use roles { owner }

agent reader { provider: anthropic  model: "claude-haiku-5-5"  price { input: "0.10" output: "0.50" currency: USD } }

type Report { firm: Text, about: Text }

workflow main(firms: List<Text>, most: Money = 1.00 USD) -> Text {
  budget { cost: most }

  reports = for firm in firms isolated as lost {
    run look(firm) -> r
    yield r
  }
  return "{reports.len} report(s), {lost.len} left out"
}

workflow look(firm: Text) -> Report {
  agent: reader
  budget { cost: 0.05 USD }
  on fail { retry 1  notify owner "No report on {firm}"  abort }

  task summary -> about: Text { goal: "What {firm} makes, in three sentences."  ensure about.words >= 3 }
  task check -> better: Text { goal: "Say it more plainly: {about}"  ensure better.words >= 3 }
  return Report { firm: firm, about: better }
}

test "a firm that costs too much is left out" {
  run main(firms: ["Nord", "Sud"]) as owner
  task summary when firm == "Nord" costs 0.06 USD returns "Cups and bowls."
  task summary costs 0.01 USD returns "Plates and jugs."
  task check costs 0.01 USD returns "Plates, and jugs."
  expect result == "1 report(s), 1 left out"
}

test "the whole of it is spent" {
  run main(firms: ["Nord", "Sud", "Est"], most: 0.03 USD) as owner
  task summary costs 0.01 USD returns "Cups and bowls."
  task check costs 0.01 USD returns "Cups, and bowls."
  expect failed "the workflow's budget of 0.03 USD is spent"
}
```

```text
ok    a firm that costs too much is left out  (25 events)
ok    the whole of it is spent  (25 events)
2 test(s), 0 failed
```

What a turn of a model costs is known once it is over, so the budget is looked at before each turn. The first task on `Nord` costs 0.06 USD, which
is more than its share: it is not cut, and the second is not begun. `look` fails there, its loop is `isolated as lost`, and the other firm
goes on. What `look` spends is spent of the budget of `main` too, and once that one is reached the run ends: no item sets it aside.

- An amount written out may be finer than a cent: `cost: 0.005 USD`. One that is worked out is a [`Money`](std/money.md): `cost: most`, `cost:
  order.price * 0.02`.
- A judge's turns count, and so do those of the workflows it runs. One that it `spawn`s is a run of its own, with its own budget.
- Every agent it may ask needs a `price`, in the budget's currency: `leash check` refuses the program otherwise, since what is not counted cannot be
  limited.
- Side by side, several turns may be under way when the limit is reached, and a run goes past it by what they cost.
- A turn whose answer never came is not counted: the process was killed while it waited, or another way of a `race` was first. The provider may charge for it.

In a test no model is asked and nothing is paid. `task summary costs 0.02 USD returns …` says what its turn costs, so that a test can reach
the limit, a policy's `limit money` too.

## The strictest wins

Approvals, gates, limits and the [autonomy rules](ch09-03-autonomy.md) of the
next section each hold a call on their own. A call goes out only if every
one of them lets it: a gate that is shut refuses a call a person would have
approved, and an `approve` still asks where a rule says the agent may act
alone.

## Policy for one agent

Different agents deserve different reach. The agent that answers customers
should find orders and reply, and never refund; the billing agent refunds,
with finance's yes, and never writes to customers. A `policy for <agent>`
block says what holds for that agent, on top of the program's policy:

*Listing 9-14: what each of two agents may do (main.leash)*

```leash
use roles { owner, finance }

agent care    { provider: local  model: hub::text::qwen_0_5b }
agent billing { provider: local  model: hub::text::qwen_0_5b }

type Order { number: Text, cents: Int }

api shop {
  url: "https://api.shop.example/v1"
  tool find_order(order: Text) -> Order               get  "/orders/{order}"         "Find an order by its number."
  tool refund(order: Text, cents: Int) -> Text once   post "/orders/{order}/refund"  "Refund an order, in cents."
  tool reply(to: Text, text: Text) -> Text once       post "/mail/reply"             "Send a reply to a customer."
}

policy {
  limit tool_call shop.reply to 5
}

policy for care {
  allow tools [shop.find_order, shop.reply]
}

policy for billing {
  deny tools shop.reply
  approve tool_call shop.refund by finance
}

main(order: Text = "A-17") -> Text {
  agent: billing
  access { decide: [owner, finance] }
  said: Text = task settle {
    goal:  "Find order {order} and refund it"
    tools: [find_order, refund]
    ensure said.contains(order)   else "it names the order"
  }
  return said
}
```

```leash,fragment
policy for <agent> {
  allow tools [<set>.<tool>, ...]
  deny tools <set>.<tool | *>, ...
  approve tool_call ...
  gate tool_call ...
  limit ...
}
```

- `allow tools [...]`: every tool the list does not name is `never` for
  this agent.
- `deny tools ...`: these are `never`. A `deny` beats an `allow`.
- `approve`, `gate`, `limit` and the autonomy rules are as in the program's
  policy, for this agent's calls.

A policy for an agent can only tighten: the rule for a call is the
strictest of the program's policy and the agent's. It also holds for every
agent that starts from this one (`agent b from a`). `leash check` prints
what each agent may do with each tool:

```bash
leash check .
```

```text
ok: 1 workflow(s), 2 agent(s), 0 test(s) in 1 file(s)
  what each agent may do with each tool (strictest of the program's policy and the agent's):
    agent    shop.find_order  shop.refund  shop.reply
    care     auto             never        auto
    billing  auto             ask finance  never
  policy for care (line 19):
    allow tools [shop.find_order, shop.reply]
  policy for billing (line 23):
    deny tools shop.reply
    approve tool_call shop.refund by finance
```

`leash policy show .` prints the same table at any time. The compiler
follows every agent that may perform a task (the one it names, those an
`Agent` value may hold, those an `escalate to` may hand it to) and refuses a
task offered a tool one of them is denied. With `agent: care` in place of
`agent: billing`, Listing 9-14 is refused:

```text
main.leash:31:21: task `settle` of `main` is offered `shop.refund`, and agent `care` may perform it: the policy for care allows only [shop.find_order, shop.reply]. Take `shop.refund` out of the task's tools, give the task another agent (`by:`), or change the policy
      31 |   said: Text = task settle {
         |                     ^^^^^^
1 error(s): nothing was run
```

## Trying a policy on past runs

A change to the policy is a change to what agents may do, and it can be
tried before it is adopted. Every call a run made is in its journal, so
`leash policy check new/ --against runs/` puts a new policy to the journals
of real runs and says which calls it would now refuse, ask about, notify or
let through, against what happened, calling no model and no tool. It puts
each task to the `autonomy` the new program gives it too, and replays a
`limit money … per day` over the runs it is given, day by day. It exits
1 when any call or task would be treated differently, which makes it a check for a
review or a pipeline. See [Runs and journals](ch15-01-runs.md).

The Reference lists every line under [policy](appendix-01-reference.md#policy),
[gate](appendix-01-reference.md#gate),
[Separation of duties](appendix-01-reference.md#separation-of-duties) and
[Policy for one agent](appendix-01-reference.md#policy-for-one-agent).

The next section, [Autonomy rules](ch09-03-autonomy.md), replaces the single
`approve` for refunds with a scale: small ones alone, larger ones told,
large ones asked, and the owner free to move the lines.
