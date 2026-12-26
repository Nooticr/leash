# Autonomy rules

`approve` puts a person before *every* call of a tool. For refunds that is
too much and too little at once: too much for a 5.00 refund, which nobody
wants to be asked about, and too little for a 2000.00 one, which should
never be the agent's at all. And the right lines move. A shop that starts
by asking about everything above 20.00 may, after a calm month, want the
agent to handle up to 50.00 alone, without a new version of the program.

An **autonomy rule** says, call by call, from the call's own arguments, how
far an agent goes alone. The code sets the levels and the bounds within
which the owner may move them; the owner moves them while the program runs;
and every call records which level it went at, so a run played again, or
audited, never depends on the setting of the day.

## A rule in the policy

*Listing 9-15: refunds an agent may give alone, and how far the owner may
let it (main.leash)*

```leash
use roles { owner, clerk }

api shop {
  url: SHOP_URL
  tool refund(order: Text, cents: Int) -> Text   once post "/orders/{order}/refund"  "Refund an order, in cents."
}

policy {
  rule refunds for shop.refund {
    auto       when cents <= 2000
    notify     when cents <= 10000
    ask owner  when cents <= 50000
    never      otherwise
    owner may change it up to auto when cents <= 20000
  }
}

main(order: Text, cents: Int) -> Text {
  access { run: [owner, clerk]  decide: [owner] }
  call refund(order: order, cents: cents) -> receipt: Text
  return receipt
}
```

The form:

```leash,fragment
policy {
  rule <name> for <set>.<tool | *> {
    <level> when <condition>
    ...
    <level> otherwise
    <role> may change it up to <level> [when <condition>]
    ...
  }
}
```

- `rule refunds for shop.refund` names the rule and the calls it speaks of:
  one tool, or every tool of a set with `shop.*`.
- Each **arm** is a level and a condition. The condition reads the call's
  arguments by name, as a tool's `require` does. The arms are read in order,
  and the first whose condition holds decides the call.
- The last arm is `otherwise`, for every call the others leave.
- A **`may change`** line says which role may loosen the rule while the
  program runs, the loosest level it may set, and, with `when`, for which
  calls. A rule may have several, or none.

The four levels, from the loosest to the strictest:

| Level | The call |
|---|---|
| `auto` | is made |
| `notify` | is made, and the workflow's `decide` roles are told |
| `ask <role>` | waits until a person of that role says yes to this very call, as with `approve`; a no fails the task, not tried again |
| `never` | is refused, as by a shut gate: the task that made it fails, not tried again |

The program has no agent: the `call` step goes through the same rule an
agent's call would. Three runs, against the test server of
[Declaring tools](ch08-01-declaring.md):

```bash
leash run . --as clerk --view lines order=A-1 cents=1500
leash run . --as clerk --view lines order=A-2 cents=8000
leash run . --as clerk --view lines order=A-5 cents=90000
```

```text
#1    1             main             run.started         main by clerk  plan 913c8274b58a…
#2    1             main             workflow.started    
#3    1.1           receipt          rule.applied        refunds shop.refund: auto (code, version 0)
#4    1.1           receipt          tool.called         shop.refund({"order":"A-1","cents":1500})
#5    1.1           receipt          tool.returned       ok  refunded A-1
#6    1.1           receipt          call.done           
#7    1             main             workflow.done       
#8    1             main             run.done            refunded A-1
-- done
"refunded A-1"
#1    1             main             run.started         main by clerk  plan 913c8274b58a…
#2    1             main             workflow.started    
#3    1.1           receipt          rule.applied        refunds shop.refund: notify (code, version 0)
#4    1.1           receipt          notify.sent         -> owner: shop.refund {"order":"A-2","cents":8000} goes out: rule `refunds` lets it go alone, and tells you
#5    1.1           receipt          tool.called         shop.refund({"order":"A-2","cents":8000})
#6    1.1           receipt          tool.returned       ok  refunded A-2
#7    1.1           receipt          call.done           
#8    1             main             workflow.done       
#9    1             main             run.done            refunded A-2
-- done
"refunded A-2"
#1    1             main             run.started         main by clerk  plan 913c8274b58a…
#2    1             main             workflow.started    
#3    1.1           receipt          rule.applied        refunds shop.refund: never (code, version 0)
#4    1.1           receipt          gate.blocked        shop.refund: require rule `refunds` does not allow this call
#5    1             main             workflow.failed     `shop.refund` blocked by gate: rule `refunds` does not allow this call
#6    1             main             notify.sent         -> owner: `main` failed: `shop.refund` blocked by gate: rule `refunds` does not allow this call
#7    1             main             run.failed          `shop.refund` blocked by gate: rule `refunds` does not allow this call
-- failed: `shop.refund` blocked by gate: rule `refunds` does not allow this call
   at main.leash:20, in main/receipt
```

Each call writes `rule.applied` first: the rule, the level, and where the
level came from (`code`, and the version of the setting). A run played again
from its journal reads that line, and never the setting as it is now. The
refused refund ends the run failed, and, as every failure does, tells
someone: the owner.

### What the compiler refuses

A rule is checked like the rest of the policy. A rule with no `otherwise`:

*Listing 9-16: a rule that leaves calls with no level*

```leash,fails
use roles { owner, clerk }
api shop {
  url: "https://api.shop.example/v1"
  tool refund(order: Text, cents: Int) -> Text   once post "/orders/{order}/refund"  "Refund an order, in cents."
}
policy {
  rule refunds for shop.refund {
    auto       when cents <= 2000
    ask owner  when cents <= 50000
  }
}
main { say "x" }
```

```text
main.leash:7:8: policy: rule `refunds`: it has no `otherwise` arm: say what holds for every other call (`never otherwise`, `ask owner otherwise`)
       7 |   rule refunds for shop.refund {
         |        ^^^^^^^
not checked until these are fixed: where each agent's failure goes, where text from outside goes
1 error(s): nothing was run
```

A condition that reads an argument the tool does not take is refused,
naming those it does take (``amount <= 2000 reads amount, which
shop.refund does not take (it takes order, cents)``). So are a `may change`
line for a role not in `use roles`, a ceiling of `never` (it would let
nothing more), and a ceiling no looser than the arms already are. And a
ceiling must not reach the calls the code says `never` to:

*Listing 9-17: a ceiling that would reach what the code forbids*

```leash,fails
use roles { owner, clerk }
api shop {
  url: "https://api.shop.example/v1"
  tool refund(order: Text, cents: Int) -> Text   once post "/orders/{order}/refund"  "Refund an order, in cents."
}
policy {
  rule refunds for shop.refund {
    auto       when cents <= 2000
    ask owner  when cents <= 50000
    never      otherwise
    owner may change it up to auto
  }
}
main { say "x" }
```

```text
main.leash:11:5: policy: rule `refunds`: `owner may change it up to auto`: it has no `when`, and the rule says `never` to some calls: give it a condition that keeps to the calls the code does not forbid
      11 |     owner may change it up to auto
         |     ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
not checked until these are fixed: where each agent's failure goes, where text from outside goes
1 error(s): nothing was run
```

What the code says `never` to stays `never`, whatever anyone sets.

## The owner moves the rule: `leash rules`

The setting of a rule lives on the **board**, the file `board.json` beside
the runs, with the notes and carried work of the program. `leash rules`
shows each rule as the code writes it, what is set now, and every change:

```bash
leash rules .
```

```text
rule refunds for shop.refund
  auto         when cents <= 2000
  notify       when cents <= 10000
  ask owner    when cents <= 50000
  never        otherwise
  owner may change it up to auto when cents <= 20000
  now: code (version 0)
```

```leash,fragment
leash rules <program> [--runs DIR | --board FILE]
leash rules <program> set <rule> <level> [when <condition>] --as <ROLE> [--reason <TEXT>]
leash rules <program> reset <rule> --as <ROLE> [--reason <TEXT>]
```

`set` changes the rule for the calls the condition holds for (all, without
one); `reset` gives it back to the code. `--runs` names the folder of runs,
`runs` by default (with no `runs/board.json`, the `board.json` of this
directory, where runs kept with `--journal run.jsonl` keep it), and
`--board` the file itself; the server has `GET /rules` and `POST /rules/{name}` with
the same checks. Each change is held to the `may change` lines:

```bash
leash rules . set refunds auto when 'cents <= 5000' --as clerk
leash rules . set refunds auto when 'cents <= 5000' --as owner --reason "a calm week"
leash rules . reset refunds --as owner --reason "back to the code"
```

```text
`clerk` may not change rule `refunds`: it is for owner
rule refunds: code -> auto when cents <= 5000 (version 1)
rule refunds: auto when cents <= 5000 -> code (version 2)
```

Each change gets the next version number, and the reset is a change like
any other: the rule is back to the code at version 2, and the history keeps
both lines.

Tightening is always allowed, to the roles of the `may change` lines and the
roles the rule asks: `leash rules . set refunds ask owner --as owner` makes
every refund wait, small ones too. Loosening is allowed only up to the
level a role's lines reach. A setting wider than a ceiling's `when` (`set
refunds auto` with no condition) is kept, and held to the ceiling call by
call: a refund of 300.00 still waits for the owner. A change counts from the
next call.

## "Yes, and from now on": `approve --always`

When a rule asks a person about a call, the answer can also move the rule.
A refund of 150.00 waits for the owner:

```bash
leash run . --as clerk --journal runs/r1.jsonl --quiet yes order=A-7 cents=15000
```

```text
-- waiting for a human
   1.1!670be544~refunds  owner: Allow this call to shop.refund? {"order":"A-7","cents":15000} (rule `refunds`; answer `approve always` to let calls like it go alone from now on)  [approve | reject]
```

The owner answers `approve --always`: this call goes, and calls like it go
alone from now on.

```bash
leash answer runs/r1.jsonl '1.1!670be544~refunds' approve --always --as owner
leash run . --journal runs/r1.jsonl --quiet yes
leash rules .
```

```text
recorded: owner answered `approve` to 1.1!670be544~refunds, and from now on: auto for calls under `cents <= 50000` (version 3). Run again with the same journal to continue.
refunded A-7
rule refunds for shop.refund
  auto         when cents <= 2000
  notify       when cents <= 10000
  ask owner    when cents <= 50000
  never        otherwise
  owner may change it up to auto when cents <= 20000
  now: auto for calls under `cents <= 50000` (version 3)
  2026-12-14 19:59:02Z  owner    code -> auto when cents <= 5000: a calm week  [leash rules]
  2026-12-14 19:59:02Z  owner    auto when cents <= 5000 -> code: back to the code  [leash rules]
  2026-12-14 19:59:05Z  owner    code -> auto for calls under `cents <= 50000`: approve always, answering 1.1!670be544~refunds  [answer]
```

The setting is version 3, after the two changes of the last section, and the
history lists all three, each with who made it, why, and where it came
from. "Calls like it" are the calls the code puts in the same arm, here every
refund up to 500.00, narrowed by `--when` if the person gives one. The
setting is still held to the owner's ceiling, call by call. Two more runs
show both sides of it:

```bash
leash run . --as clerk --journal runs/r2.jsonl --view lines order=A-8 cents=18000
leash run . --as clerk --journal runs/r3.jsonl --view lines order=A-9 cents=30000
```

```text
#1    1             main             run.started         main by clerk  plan 913c8274b58a…
#2    1             main             workflow.started    
#3    1.1           receipt          rule.applied        refunds shop.refund: auto (override, version 3)
#4    1.1           receipt          tool.called         shop.refund({"order":"A-8","cents":18000})
#5    1.1           receipt          tool.returned       ok  refunded A-8
#6    1.1           receipt          call.done           
#7    1             main             workflow.done       
#8    1             main             run.done            refunded A-8
-- done
"refunded A-8"
#1    1             main             run.started         main by clerk  plan 913c8274b58a…
#2    1             main             workflow.started    
#3    1.1           receipt          rule.applied        refunds shop.refund: ask owner (override, version 3): set to `auto` by owner, held to `ask owner`: the most the code lets owner set for this call
#4    1.1           receipt          ask.waiting         owner: Allow this call to shop.refund? {"order":"A-9","cents":30000} (rule `refunds`; answer `approve always` to let calls like it go alone from now on)  [approve | reject]
-- waiting for a human
   1.1!4e691f91~refunds  owner: Allow this call to shop.refund? {"order":"A-9","cents":30000} (rule `refunds`; answer `approve always` to let calls like it go alone from now on)  [approve | reject]
```

180.00 now goes alone. 300.00 is past what the code lets the owner set, so
it still waits, and the journal says why. `approve --always` is recorded
only if the person's role may loosen the rule that far for the call being
answered; otherwise it is refused with the ceiling named, and the question
stays open for a plain `approve`. `reject --always` does the opposite: this
call is refused, and calls like it are set to `never`.

### "Yes, for this run": `--always run`

A yes that lasts for ever is often more than a person wants to give. A storm holds up
forty parcels, and one run refunds them all: the owner wants to say yes once for the
forty, and be asked again next week. `approve --always run` answers this call and lets
calls like it go alone until the run ends.

*Listing 9-17a: a yes that lasts as long as the run (main.leash)*

```leash
use roles { owner, clerk }

api shop {
  url: SHOP_URL
  tool refund(order: Text, cents: Int) -> Text   once post "/orders/{order}/refund"  "Refund an order, in cents."
}

policy {
  rule refunds for shop.refund {
    auto       when cents <= 2000
    ask owner  otherwise
    owner may change it up to auto in one run when cents <= 50000
  }
}

type Late { order: Text, cents: Int }

workflow settle(late: List<Late>) -> Int {
  access { run: [owner, clerk]  decide: [owner] }
  done = for l in late {
    call refund(order: l.order, cents: l.cents) -> receipt: Text
    yield receipt
  }
  return done.len
}

test "one yes for all the parcels of a storm" {
  tool refund returns "refunded"
  run settle(late: [Late { order: "A-1", cents: 4500 }, Late { order: "A-2", cents: 9000 }, Late { order: "A-3", cents: 12000 }]) as clerk
  answer receipt with approve always this run
  expect result == 3
}

test "but not for a larger one" {
  tool refund returns "refunded"
  run settle(late: [Late { order: "A-1", cents: 4500 }, Late { order: "A-2", cents: 90000 }]) as clerk
  answer receipt with approve always this run
  expect waiting
  expect called refund 1 time
}
```

The first test has one answer and three refunds: the second and the third go
alone. Where several calls wait at once (three refunds of one turn of an
agent, steps side by side), a "yes, always" also answers the questions that
the rule would no longer ask, and nobody is asked them again.

`in one run`, after the level, makes this a bound for one run only: here the owner may
let refunds go for a run, up to 500.00 each, and may not change the rule for good. A
`may change` line without the words covers both. The first refund waits, and the two
answers show the difference:

```bash
leash run . settle late='[{"order":"A-1","cents":4500},{"order":"A-2","cents":9000},{"order":"A-3","cents":90000}]' --as clerk --journal runs/r1.jsonl --quiet yes
leash answer runs/r1.jsonl '1.1[0]!5a012137~refunds' approve --always --as owner
leash answer runs/r1.jsonl '1.1[0]!5a012137~refunds' approve --always run --as owner
leash run . --journal runs/r1.jsonl --view lines
```

```text
-- waiting for a human
   1.1[0]!5a012137~refunds  owner: Allow this call to shop.refund? {"order":"A-1","cents":4500} (rule `refunds`; answer `approve always` for this run to let calls like it go alone for the rest of it)  [approve | reject]
not recorded: rule `refunds` lets owner loosen this call up to `ask owner` at most (owner up to `auto` in one run when cents <= 50000). Answer `always` for this run alone (`--always run`, or `"always": "run"`), or without it to let this one call through
recorded: owner answered `approve` to 1.1[0]!5a012137~refunds, and for the rest of this run: auto for calls under `otherwise`. Run again with the same journal to continue.
-- resuming: 6 event(s) already in the journal
#7    1.1[0]        receipt[0]       tool.called         shop.refund({"order":"A-1","cents":4500})
#8    1.1[0]        receipt[0]       tool.returned       ok  refunded A-1
#9    1.1[0]        receipt[0]       call.done           
#10   1.1[1]        receipt[1]       rule.applied        refunds shop.refund: auto (for this run, set by owner)
#11   1.1[1]        receipt[1]       tool.called         shop.refund({"order":"A-2","cents":9000})
#12   1.1[1]        receipt[1]       tool.returned       ok  refunded A-2
#13   1.1[1]        receipt[1]       call.done           
#14   1.1[2]        receipt[2]       rule.applied        refunds shop.refund: ask owner (for this run, set by owner): set to `auto` by owner, held to `ask owner`: the most the code lets owner set for this call
#15   1.1[2]        receipt[2]       ask.waiting         owner: Allow this call to shop.refund? {"order":"A-3","cents":90000} (rule `refunds`)  [approve | reject]
-- waiting for a human
   1.1[2]!30cb9a8c~refunds  owner: Allow this call to shop.refund? {"order":"A-3","cents":90000} (rule `refunds`)  [approve | reject]
```

The second parcel went alone. The third, of 900.00, is past the bound, and waits. The
yes is written in the run's journal and nowhere else: `leash rules` shows the rule as
the code has it, and the next run asks again. `reject --always run` refuses calls like it
for the rest of the run. In a test, the words are `answer receipt with approve always this
run`, with a `when` if it is for some of the calls only.

## A run proposes, a person decides: `propose rule`

A workflow can notice that a rule is stricter than it needs to be (thirty
refunds this month, none disputed) and propose a change. It cannot make it:

```leash,fragment
propose rule <rule> <level> [when <condition>] because "<why>"
```

`propose rule` is a step. It asks the roles of the rule's `may change`
lines, with the change and the reason. A yes sets the rule as `leash rules
set` would, held to the bounds of whoever said yes; a no sets nothing. The
run goes on either way. Added to Listing 9-15:

```leash,fragment
workflow calm() -> Text {
  access { run: [owner, clerk]  decide: [owner] }
  propose rule refunds auto when cents <= 5000 because "a month of small refunds, none disputed"
  return "proposed"
}
```

```bash
leash run . calm --as clerk --journal runs/p1.jsonl --view lines
leash answer runs/p1.jsonl '1.1#propose' approve --as owner
leash run . --journal runs/p1.jsonl --view lines
leash rules .
```

```text
#1    1             calm             run.started         calm by clerk  plan 9057e3d5d5ab…
#2    1             calm             workflow.started    
#3    1.1           propose_refunds  ask.waiting         owner: The agent proposes to set rule `refunds` to `auto` when cents <= 5000, because: a month of small refunds, none disputed. Approve to set it.  [approve | reject]
-- waiting for a human
   1.1#propose  owner: The agent proposes to set rule `refunds` to `auto` when cents <= 5000, because: a month of small refunds, none disputed. Approve to set it.  [approve | reject]
recorded: owner answered `approve` to 1.1#propose. Run again with the same journal to continue.
-- resuming: 4 event(s) already in the journal
#5    1.1           propose_refunds  rule.proposed       refunds auto when cents <= 5000: set
#6    1             calm             workflow.done       
#7    1             calm             run.done            proposed
-- done
"proposed"
rule refunds for shop.refund
  auto         when cents <= 2000
  notify       when cents <= 10000
  ask owner    when cents <= 50000
  never        otherwise
  owner may change it up to auto when cents <= 20000
  now: auto when cents <= 5000 (version 1)
  2026-12-14 19:57:52Z  owner    code -> auto when cents <= 5000: a month of small refunds, none disputed  [proposed by a run]
```

(This run used a fresh `runs` folder, so the setting starts from the code.)
The compiler refuses a proposal nobody could say yes to, and one for a rule
the policy does not have.

Nothing a run does changes a rule but a person's yes, to a proposal or with
`always`, and no setting reaches past the bounds the code writes.

## One rule for every action, set by each client

A program with many tools, many agents and many workflows does not need a
rule, or an `approve` line, for each tool. One rule can speak of every tool
that acts, and each client (each tenant) chooses in its own settings what
goes alone. [`examples/client-rules`](https://github.com/nooticr/leash/blob/main/examples/client-rules/main.leash)
is a whole program built so; its policy is this:

```leash,fragment
policy {
  rule actions for every action {
    never for shop.close_account                                            // nobody may allow it
    always ask owner for shop.refund when cents > 5000, else admin after 4h // over 50.00: always a yes
    ask owner for mail.send, else admin after 4h, timeout 1d skip "nobody approved the reply: the mail comes back tomorrow"
    ask owner otherwise, else admin after 4h
    owner may change it up to auto even untrusted
  }
}
```

- `for every action` speaks of every tool that acts: a tool whose contract
  says `acts` or `once`, an api tool that is not a `get`, a tool its set does
  not list in `reads:`, a tool nothing describes. A tool that only reads is
  not an action, and is not asked about. `for every action in [mail, shop]`
  keeps to some sets; `for [mail.send, shop.refund]` names tools.
- An arm, or a `may change` line, may say `for shop.refund`: it speaks of
  those tools alone, with a `when` that reads their inputs, or of all their
  calls without one.
- `always` keeps an arm's level: no setting loosens what it decides. Here a
  refund over 50.00 waits for the owner even when the client has made
  everything automatic, as `never` keeps closing an account out of reach.
- An `ask` arm takes what an `approve` line takes: a backup (`else admin
  after 4h`), a `timeout`, and a `timeout … skip "why"` that lets the agent
  go on without the call. A program can replace its `approve` lines by one
  rule and lose nothing of what they did.

The client then chooses, for the whole program or for one part of it:

```bash
leash rules client-rules --tenant acme set actions auto for send --as owner
leash rules client-rules --tenant acme set actions ask owner for agent billing --as owner
leash rules client-rules --tenant acme reset actions for send --as owner
```

A setting speaks of every call, or of a tool (`for send`, `for tool
mail.send`), a set (`for set mail`), an agent (`for agent billing`, and the
agents that start from it), a workflow (`for workflow reply`), or several
together (`for agent care and tool mail.send`). Of the settings that speak of
a call, the most specific decides: what the call is first (a tool, then a
set), then where it is made (a workflow, then an agent); between two as
specific, the last written. Whatever decides is held to the code's bounds,
call by call, and a stricter rule, an `approve`, a gate or a limit still win.

`leash rules` lists every scope a client can set, with what holds there now
and where it comes from; `GET /rules` (and `GET /tenants/{id}/rules`) gives
the same as JSON, with what the code says in each scope and how far each role
may go: enough for an application to draw its screen of settings. `POST
/rules/actions` takes the scope as `"for": "send"` or `"scope": {"agent":
"billing"}`. The settings live on the tenant's board, so one client's choice
is never another's. Answering `approve always` to a question of a rule that
speaks of several tools sets that one tool.

### Text from outside, and a client's yes to automatic

A task that reads a customer's mail and is offered a tool that acts is
refused ([Untrusted text](ch08-02-untrusted.md)) unless a person says yes to
each call. A rule that asks a person of every call to a tool counts as that
yes, as `approve` does. But a `may change` line lets the owner make those
calls automatic, and then nobody reads them before they go. The compiler
asks the code to say that this is meant:

```leash,fails
use roles { owner }

agent care { provider: http  url: "http://agent.invalid" }

type Mail { from: Text, body: Text untrusted }

api mail {
  url: "https://mail.example"
  tool next() -> Mail                      get  "/next" "The next customer mail."
  tool send(to: Text, body: Text) -> Text  once post "/send" "Send an email."
}

policy {
  rule actions for every action {
    ask owner otherwise
    owner may change it up to auto
  }
}

workflow reply() -> Text {
  agent: care
  access { run: [owner]  decide: [owner] }
  call next() -> mail: Mail
  task answer -> said: Text {
    goal: "Answer {mail.from}: {mail.body}"
    tools: [send]
    ensure said.words <= 60
  }
  return said
}
```

```text
main.leash:16:5: policy: rule `actions`: `owner may change it up to auto` lets untrusted text that task `answer` reads
```

With `even untrusted` at the end of the line, the owner's choice is the
decision. Each call that goes out on it is marked on the journal: its
`rule.applied` line says `untrusted: true`, the scope of the setting it went
out on, who set it (`set_by`), when (`set_at`) and the version:

```leash
use roles { owner }

agent care { provider: http  url: "http://agent.invalid" }

type Mail { from: Text, body: Text untrusted }

api mail {
  url: "https://mail.example"
  tool next() -> Mail                      get  "/next" "The next customer mail."
  tool send(to: Text, body: Text) -> Text  once post "/send" "Send an email."
}

policy {
  rule actions for every action {
    ask owner otherwise
    owner may change it up to auto even untrusted
  }
}

workflow reply() -> Text {
  agent: care
  access { run: [owner]  decide: [owner] }
  call next() -> mail: Mail
  task answer -> said: Text {
    goal: "Answer {mail.from}: {mail.body}"
    tools: [send]
    ensure said.words <= 60
  }
  return said
}
```

A line that keeps to `ask` (or a rule nobody may loosen) needs nothing more,
and `even untrusted` on such a line is refused: it says nothing.

The same words go on an arm that lets calls go alone, in a rule that asks a
person of the others. An assistant that reads customers' mail may answer most
of it by itself, and asks about anything over 50.00:

```leash,fragment
rule refunds for shop.refund {
  ask owner when cents > 5000
  auto      otherwise even untrusted
}
```

Without them the program is refused, because the mail decides which calls the
agent makes, and nobody would see the small ones. With them the rule says that
this is meant. A rule that asks nobody cannot say it.

In a test, `rule actions set auto for send as owner` (and `for agent care`,
`for workflow reply`, `for set mail`) sets the rule for the test's tenant
before the run.

## Rules beside the rest of the policy

A rule is one more line that must let a call through. `approve` still asks
where a rule says `auto`; a gate or a limit still refuses where a rule says
`ask`; where two rules speak of one call, the stricter decides. A rule may
also be written in a `policy for <agent>`, for that agent's calls only
([Approvals and gates](ch09-02-approvals.md#policy-for-one-agent)).

`autonomy:` on a workflow or a task ([Roles and `ask`](ch09-01-ask.md))
holds the whole of it; a rule holds each call, by what the call carries.

## In a test

[`examples/refund-rules`](https://github.com/nooticr/leash/blob/main/examples/refund-rules/main.leash)
is the same rule with an agent doing the refunds, and a test for each level.
Its tests use four lines made for rules:

```leash,fragment
test "the owner lets refunds up to 100.00 go alone" {
  rule refunds set auto when cents <= 10000         // as `leash rules set` would, before the run
  run main(order: "A-6", cents: 8000) as clerk
  task settle calls refund(order: "A-6", cents: 8000) returns "refunded A-6"
  tool refund returns "ok"
  expect done
  expect rule refunds auto                          // the level of the last call the rule weighed
}

test "yes, and from now on: the owner answers approve always" {
  run main(order: "A-7", cents: 15000) as clerk
  task settle calls refund(order: "A-7", cents: 15000) returns "refunded A-7"
  tool refund returns "ok"
  answer settle with approve always when cents <= 20000
  expect done
}
```

- `rule refunds set <level> [as <role>] [when <condition>]` and `rule
  refunds reset` change the rule as a person would, held to the same bounds:
  a change out of bounds fails the test.
- `answer <task> with approve always [when <condition>]` answers a rule's
  question so.
- `expect rule refunds <level>` says at which level the last call the rule
  weighed went.

Run on a copy of the example:

```bash
leash test refund-rules
```

```text
ok    a small refund goes alone  (14 events)
ok    a larger one goes, and the owner is told  (15 events)
ok    a large one waits for the owner  (19 events)
ok    the owner says no: nothing is sent, nothing is tried again  (13 events)
ok    past what the code allows, never  (11 events)
ok    the owner lets refunds up to 100.00 go alone  (14 events)
ok    yes, and from now on: the owner answers approve always  (19 events)
ok    set looser than the code allows, it is held to the code's ceiling  (19 events)
ok    the owner tightens: small refunds now wait too  (13 events)
ok    a run proposes, the owner agrees  (7 events)
10 test(s), 0 failed
```

The Reference has the exact rules under
[Rules the owner can adjust](appendix-01-reference.md#rules-the-owner-can-adjust).

## Summary

People are part of a Leash program. Roles are declared and given access;
an `ask` puts a typed question to a role and parks the run on its journal
until someone answers, for days if need be; `notify` tells without waiting.
The policy puts a person before every call of a tool with `approve`, holds
calls to conditions with gates and limits, and narrows each agent's reach.
Autonomy rules grade each call by what it carries, from `auto` to `never`,
and let the owner move those grades within bounds the code sets, by `leash
rules`, by answering `approve --always` (or `--always run`, for one run), or by
saying yes to a run's proposal.

The next chapter, [Failures](ch10-00-failures.md), is about what happens
when a task, a tool or a person's answer does not go the way the plan
hoped, and who is told.
