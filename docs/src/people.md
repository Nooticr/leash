# People and approvals

### People

*SPEC [§8](https://github.com/nooticr/leash/blob/main/SPEC.md#8-people-and-access).* Roles are declared, and a workflow says who may start it,
follow it and decide. `ask` stops the run until a person answers.

```
use roles { owner, marketing }

on fail {
  retry 2
  notify owner "The note did not get there"
  abort
}
```

### Rules for every run

*SPEC [§8](https://github.com/nooticr/leash/blob/main/SPEC.md#8-people-and-access).* The policy is written once and holds
everywhere: approvals before a tool call, ceilings on calls, turns and money.

```
policy {
  owner approves crm.add_note within 24h
  at most 20 calls to crm.add_note
  at most 2.00 USD
  at most 20.00 USD per day
}
```

## The specification: people and access

<!-- spec:begin "8. People and access" intro level=3 -->

### 8. People and access

```
autonomy: auto      // runs and goes on
autonomy: notify    // runs, goes on, tells those who decide
autonomy: ask       // waits for approval before running

access {
  run:    [owner, admin]            // who may start it
  watch:  [owner, admin, member]    // who may follow it
  decide: [owner]                   // who answers questions
}
```

A question (`ask`) offers closed choices: `retry` grants one more attempt,
`provide` lets the person supply the output (held to the same `ensure`),
`abort` stops. `ask` is also a step in its own right:

```
ask owner -> ok: Approval {
  label: "Approve the contacts before sending"
  show:  unique
  timeout 48h then notify admin "Still unanswered"   // or: then abort
}
```

Once the `timeout` has passed, what is written happens once, and the question
stays open (or the run stops, with `abort`). The server looks at waiting runs
every thirty seconds.

A nested workflow may narrow its parent's access, never widen it. A workflow
that starts another with `run` cannot be started by a role the other does not
allow. A `label` is fixed text.

There is no "skipped" state: a step ends `done`, `waiting` or `failed`. A run
that has ended leaves no question open.

<!-- spec:end -->

<!-- spec:begin "The policy: what holds for every run" level=3 -->

### The policy: what holds for every run

```
policy {
  approve tool_call mail.* by owner timeout 24h         // a person says yes to each call
  gate tool_call linkedin.* { require quota.week < 400 } // a condition, everywhere
  limit tool_call mail.* to 20                           // calls per run
  limit total shop.refund.cents to 50000                 // what one input adds up to, per run
  limit turns 300                                        // model turns per run
  limit money "2.00" USD                                 // per run
  limit money "20.00" USD per day                        // every run together
  limit rounds 5000                                      // a `repeat until` with no `up to`
  limit steps 1000000000                                 // one evaluation (`unlimited` lifts it)
  limit depth 1000000                                    // calls of an `fn` open at once
  tools verified only                                    // no tool that was not verified
}
```

Each line can also be written as the sentence it is; both spellings are
read, and mean the same:

```
policy {
  owner approves mail.* within 24h
  at most 20 calls to mail.*
  at most 50000 in total for shop.refund.cents
  at most 300 turns
  at most 2.00 USD
  at most 20.00 USD per day
  at most 5000 rounds
  only verified tools
}
```

`ensure` and `rule` judge a result. The policy frames behaviour: it is written
once, at the level of the file, and stands over every workflow and every task
of every run, whatever they say. A program has one policy; files that are
imported add their lines to it.

- **`tools verified only`**: the compiler refuses the program while one of the
  tools it lets in is not verified, and names each with what it lacks. A tool
  is verified when it has a contract with a `describe` and an `output`, when
  a test of the program calls it, and, on an MCP server, when it is in
  `tools.lock`. A tool an agent is offered is called in a test by a scripted
  `calls name(…)`; for a tool only the engine calls, `tool name returns …`
  is enough. It
  says the tool is the one a person read and that its shape is held; it does
  not say the service behind it is honest. That is what `approve`, `limit`
  and each task's `ensure` are for.
- **`approve`**: no such call goes out before a person of that role has said
  yes to that very call, tool and arguments. The run waits, and while it waits
  no model is called. On a yes the agent is told which call was let through
  and makes it. On a no the task fails there and then: nothing is sent, no
  model is called to hear it, nothing is tried again, and the failure policy
  tells who it must. Asked again with other arguments, it is another call and
  another question. Asked again with the same arguments after it was
  answered, the person is told it is a call already made. With `timeout`, a question nobody answered in that time
  is a no, said in the engine's name: a run does not wait on a person for
  ever, and a schedule is not held up by one forgotten question.
- **`keep journals 90d`** and **`redact emails, cards after 7d`**: how long
  what a run held is kept, written once for every run. See *What the engine
  fetches, sends and keeps* ([§3](https://github.com/nooticr/leash/blob/main/SPEC.md#3-tools-and-the-applications-code)). A kept version of the program ([§11](https://github.com/nooticr/leash/blob/main/SPEC.md#11-how-a-task-runs)) goes
  when the last journal on it does.
  `keep notes 180d` and `keep carried 30d` say the same of what workflows
  keep between runs ([§8](https://github.com/nooticr/leash/blob/main/SPEC.md#8-people-and-access), *What outlives a run*).
- **`gate`**: the same as a workflow's gate, for the whole program. Its
  condition reads the context and the team's figures, as they stand at the
  moment of the call, and nothing else.
- **`limit tool_call`**: the call one too many is refused to the agent, as a
  gate would. A call is counted by its key: made again after a refused
  attempt or a crash, it is the same call and counts once. A gate that is shut, or a limit that is reached, is not tried
  again: the task fails on it at once.
- **`limit total`** keeps the sum of one whole-number input of one tool over
  the calls of a run: `limit total shop.refund.cents to 50000`. A call that
  would take the sum past the limit is refused as a limit on calls is, and a
  call made again after a crash counts once. The tool must have a contract
  that names that input, of type `Int`, or the compiler refuses the line. A
  `require` ([§3](https://github.com/nooticr/leash/blob/main/SPEC.md#3-tools-and-the-applications-code)) holds one call, this holds the run: together they say a
  refund is at most 200.00, and 500.00 in all.
- **`limit turns`** and **`limit money`** are looked at before each model
  turn, a judge's included: a turn begun is not cut, the next is not taken.
  The count of turns is exact, even with tasks side by side. Money is only
  known once a turn is over, so a run can go past its limit by the turns
  then under way.
  The run fails, says why, and tells those who decide. Money can only be
  limited if it is counted: every agent needs a `price` in that currency.

- **`limit rounds`**, **`limit steps`**, **`limit depth`** are what makes
  computing without a bound safe to leave running: the rounds of a `repeat
  until` with no `up to`, the expressions one evaluation works out, the calls
  of an `fn` open at once. Each takes a number or `unlimited`, and the run
  that reaches one fails there and says which ([§6](https://github.com/nooticr/leash/blob/main/SPEC.md#6-order-loops-and-branches), *Computing without a
  bound*, has the defaults and the reasons). A program with a `repeat until`
  with no `up to` that calls a model, and no `limit turns` of its own, is held
  to 1 000 turns per run.

What is spent is read from the journal, so a limit holds across resumes. A
spawned or scheduled run is a run of its own, with its own count. `limit
money … per day` is the exception, and the one limit for a whole team: every
run of the program adds what it spends to the same total for the day (UTC),
kept on the board beside the journals, and no run takes a turn once the total
has reached the limit. As with the limit per run, a turn under way is not cut.

The compiler refuses a line that could never apply: a tool that does not
exist, a role that is not declared, a currency no agent is priced in.

<!-- spec:end -->
