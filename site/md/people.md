## People and approvals

A person can be a step, a gate in front of a tool call, or the owner of a failure. The run waits without holding a process.

### Roles, autonomy, access

_access and autonomy_

```leash
use roles { owner, admin, member }

autonomy: auto      // runs and goes on
autonomy: notify    // runs, goes on, tells those who decide
autonomy: ask       // waits for approval before running

access {
  run:    [owner, admin]            // who may start it
  watch:  [owner, admin, member]    // who may follow it
  decide: [owner]                   // who answers questions
}
```

A nested workflow may narrow its parent's access, never widen it. There is no "skipped" state: a step ends `done`, `waiting` or `failed`.

### ask: stopping for a person

`ask` is a step. The run stops until a person of that role answers. While it waits, no model is called.

_an ask with a timeout_

```leash
ask owner -> ok: Approval {
  label: "Approve the contacts before sending"
  show:  unique
  timeout 48h then notify admin "Still unanswered"   // or: then abort
}
```

A question in an `on fail` offers closed choices: `retry` grants one more attempt, `provide` lets the person supply the output (held to the same `ensure`), `abort` stops.

_answering from the command line_

```sh
leash answer run.jsonl 1.2 approve --as owner
leash answer run.jsonl <ask-id> provide --as owner --value JSON
```

In a test, the answer is written in the test: `answer ok with approve`.

### policy: rules for every run

The policy is written once and holds everywhere, whatever a workflow or a task says.

_policy block_

```leash
policy {
  approve tool_call mail.* by owner timeout 24h         // a person says yes to each call
  gate tool_call linkedin.* { require quota.week < 400 } // a condition, everywhere
  limit tool_call mail.* to 20                           // calls per run
  limit total shop.refund.cents to 50000                 // what one input adds up to, per run
  limit turns 300                                        // model turns per run
  limit money "2.00" USD                                 // per run
  limit money "20.00" USD per day                        // every run together
  tools verified only                                    // no tool that was not verified
}
```

Each line can also be written as the sentence it is. Both spellings mean the same.

_the same, as sentences_

```leash
policy {
  owner approves crm.add_note within 24h
  at most 20 calls to crm.add_note
  at most 2.00 USD
  at most 20.00 USD per day
  only verified tools
}
```

- **`approve`**: no such call goes out before a person has said yes to that very call, tool and arguments. On a no, the task fails there and then, and nothing is sent. With `timeout`, a question nobody answered is a no.
- **`gate`**: a condition read at the moment of the call. It may read the team's figures.
- **`limit total`**: the sum of one whole-number input of one tool over a run. A `require` holds one call; this holds the run.
- **`keep journals 90d`** and **`redact emails, cards after 7d`**: how long what a run held is kept.

### Stopping a run

```sh
leash cancel examples/welcome run.jsonl --as owner --reason "wrong customer"
```

Nothing new begins, every workflow under way plays its `on cancel`, and the run ends `cancelled`, which is neither `done` nor `failed`. `--spawned yes` also stops the runs it began.
