# The plan

Before a run plays its first step, the compiler has already turned the
program into a **plan**: a numbered list of every step it can play, with a
fingerprint. This section shows that plan, the **journal** a run writes as it
walks it, and the four things the pair gives you: a run that waits for days
and picks up where it stopped, a run that survives a crash without doing
anything twice, a proof afterwards that every step was played, and a run that
finishes on the version of the program it began on.

## Seeing the plan

Take the order desk of the last section and add a person's approval before
the invoice goes out. `ask` stops the run until someone answers; it is
covered in [Roles and `ask`](ch09-01-ask.md), and here it is a step
that waits.

*Listing 4-12: the order desk, with an approval (desk/main.leash)*

```leash
use roles { owner }

type Line { item: Text, cents: Int }

workflow main(lines: List<Line>, discount: Int = 0) -> Text {
  let sum = lines.map(l => l.cents).sum
  ensure sum >= discount   else "the discount is larger than the order"
  say "{lines.len} line(s), {sum} cents"

  ask owner -> ok: Approval {
    label: "Send the invoice?"
    show:  "{lines.len} line(s), {sum - discount} cents"
  }

  return "invoice sent: {sum - discount} cents"
}
```

`leash plan` prints the plan without running anything:

```bash
leash plan desk
```

```text
plan ff08e23feda8
1               main                       workflow  
1.1               say                      say       
1.2               ok                       ask       owner decides
```

The first line is the plan's **fingerprint**, the start of a hash. Each line
after it is one step: its **address**, its name, its kind, and a note. The
workflow is `1`; its steps are `1.1`, `1.2`, in the order written. A step
inside a nested block gets one more number (`1.3.2`), and a step inside a
loop gets the item in brackets (`1.4[2]`, the third item; `1[i]` in the plan,
where the item is not known yet). Steps that only compute, such as `let`,
have no address: they leave nothing to record. A workflow's `ensure` has none
either, but the run records that it passed.

The plan is fixed. A model cannot add a step to it, skip one, or choose which
comes next: the only way a run takes another path is a branch or a loop that
the program wrote, on values the program can read. That is the whole idea of
a workflow, and everything below rests on it.

## The fingerprint

The fingerprint is a hash of what the program says: its words, the texts it
imports, the files of its skills. It is blind to comments and to layout, so
reformatting a file, or explaining it, does not change it. Add a comment at the
top of Listing 4-12 and the plan is the same:

```text
plan ff08e23feda8
```

Change one word of the label, `"Send the invoice?"` to `"Send this
invoice?"`, and it is another plan:

```text
plan e215930c2752
```

A run carries the fingerprint of the plan it began on, which is how the
engine knows, later, whether the program under it has changed.

## The journal

Run the desk with `--journal`, which names the file where the run is kept:

```bash
leash run desk --view lines --journal order-run.jsonl lines=@order.json discount=500
```

```text
#1    1             main             run.started         main by owner  plan ff08e23feda8…
#2    1             main             workflow.started    
#3    1             main             ensure.passed       sum >= discount
#4    1.1           say              said                2 line(s), 6000 cents
#5    1.2           ok               ask.waiting         owner: Send the invoice?  [approve | reject]
-- waiting for a human
   1.2  owner: Send the invoice?  [approve | reject]
```

The process has ended, with exit code `2`: waiting for a person. Nothing is
left running. Everything the run knows is in `order-run.jsonl`, one JSON line
per event. Here is the first:

```text
{"ts":1797278625994,"plan":"ff08e23feda8e262e67381aad8f8acd840b0e8c5f16c7c8abf155374dcaf6a5b","addr":"1","path":"main","kind":"run.started","k":"1|run.started|0|0","data":{"workflow":"main","inputs":{"lines":[{"item":"mug","cents":1800},{"item":"teapot","cents":4200}],"discount":500},"context":{},"by":"owner","decl":1084111296,"id":"1a2762770ca-3350-0","board":{},"notes":{},"origin":null,"tenant":"default"},"prev":"bcbdefb14f4f5a7fcea5461d3c5ae6e717e18ce2eb6e797dbd73e5d13725893a","h":"c0a0e683e7daaed377ad890e1d708dc181fdc035ada5682580fa9a9260fc725f"}
```

It names the plan in full, the step's address, the kind of event, and what
the run was given. The last two fields chain the lines: each holds the hash of
the line before it (`prev`) and its own (`h`). The journal *is* the run. The
view `leash run` draws, `leash status`, the audit, a resumed run: all of them
read these lines and nothing else.

`leash status` says where a run stands:

```bash
leash status order-run.jsonl desk --view lines
```

```text
plan ff08e23feda8   run: waiting   5 event(s)
version: the newest
cost: 0 model turn(s), 0 tokens in, 0 out, 0 tool call(s), 0 attempt(s) refused, 0.0s busy
1              ● main  running
1.2              ⏸ ok  waiting
   1.2  owner: Send the invoice?  [approve | reject]
```

## Answering and resuming

The owner answers from the command line (or from the run's view, or over
HTTP when the program is served). The answer is written to the journal:

```bash
leash answer order-run.jsonl 1.2 approve --as owner
```

```text
recorded: owner answered `approve` to 1.2. Run again with the same journal to continue.
```

Running again with the same journal resumes the run:

```bash
leash run desk --view lines --journal order-run.jsonl
```

```text
-- resuming: 6 event(s) already in the journal
#7    1.2           ok               ask.done            
#8    1             main             workflow.done       
#9    1             main             run.done            invoice sent: 5500 cents
-- done
"invoice sent: 5500 cents"
```

No input was given this time: the run's inputs are in the journal. The engine
walked the plan from the top again, found `1.1` already played (its `said`
is on the journal) and did not say it again, found the answer to `1.2`, and
went on.

The same holds when a process dies in the middle of a run. Take a workflow
that waits five seconds between two lines:

*Listing 4-13: a run that can be interrupted (wait/main.leash)*

```leash
main(name: Text = "Ana") {
  say "preparing the order of {name}"
  wait 5s
  say "the order of {name} is ready"
  return "done"
}
```

Start it with a journal and press Ctrl-C during the wait:

```text
#1    1             main             run.started         main  plan d4b884c068d6…
#2    1             main             workflow.started    
#3    1.1           say              said                preparing the order of Ana
#4    1.2           wait             wait.started        for 5s
```

Then run the same command again:

```text
-- resuming: 4 event(s) already in the journal
#5    1.2           wait             wait.done           
#6    1.3           say              said                the order of Ana is ready
#7    1             main             workflow.done       
#8    1             main             run.done            done
-- done
"done"
```

The first line was not said twice. With a model in the run the same rule is
worth money: a task whose result is on the journal is read back, not asked
again, and a tool call that was made is not made twice. How a task's attempts
and a tool's calls are recorded is in [Runs and journals](ch15-01-runs.md).

## The audit

Because the plan lists every step, the engine can prove a run played all of
them. Before it writes `run.done` it walks the plan and requires, for each
step, the record of its end; a run with anything missing ends `failed`
instead. `leash audit` makes the same check whenever you ask. On the waiting
run, it lists what is left:

```bash
leash audit desk order-run.jsonl
```

```text
2 of 4 planned step(s) played
  not played yet: 1 main
  not played yet: 1.2 ok
no call to a tool that acts
chain: intact, 5 line(s) chained; head 167a17d4fc084467cf1f6a6f71c89f7be317ec6a8ddaa88bae9c680bf6f8785a
head: the head the engine kept beside it (167a17d4fc08) is its last line
```

The four planned steps are the workflow, its `say`, its `ask` and its
`ensure`. The audit also lists every call the run made to a tool that acts on
the world (here, none) and checks the chain of hashes. Once the run is done:

```text
this run is on version ff08e23feda8, not the newest
4 of 4 planned step(s) played
no call to a tool that acts
chain: intact, 9 line(s) chained; head c2cc2b451e454f9b227f1ff2f8fde6eed6c49286d19a3269cd3f08d724c2b1f4
head: the head the engine kept beside it (c2cc2b451e45) is its last line
```

A broken chain is an error: the audit exits with 1. Change the result in the last line
of the journal by hand, and the audit finds the line:

```bash
leash audit desk tampered.jsonl --verify
```

```text
this run is on version ff08e23feda8, not the newest
4 of 4 planned step(s) played
no call to a tool that acts
chain: BROKEN at line 9 (event 9, run.done 1): its hash does not match what it says: the line was edited
  the 8 event(s) before it hold; nothing from it on can be trusted
```

## A run finishes on its own version

The first line of the audit above says the run is "not the newest". That is
because the program was changed while the run waited: the label became
`"Send this invoice?"` (plan `e215930c2752`). When the run was resumed, the
engine said so, and went on with the program the run began with:

```text
-- this run is on version ff08e23feda8; the program is now e215930c2752. It finishes on its own version
-- resuming: 5 event(s) already in the journal
-- waiting for a human
   1.2  owner: Send the invoice?  [approve | reject]
```

The question is still `"Send the invoice?"`. When a run is first played on a
version of a program, the engine copies that version beside the journal, in
`.versions/<plan>/`, and every later command on that journal (resuming,
answering, auditing, cancelling) reads that copy. A run that waits ninety days
for a person is therefore never resumed on a program it did not start on; a
new run begins on the newest version. Carrying a waiting run over to a new
version on purpose is `leash migrate`, covered in
[Versions and migration](ch15-03-versions.md).

## The plan and a run as data

`--format json` gives the same plan to a program instead of a person: an
editor, a dashboard, a script. Each workflow is a tree of steps, and each
step says what it is, where it is written and what its kind holds:

```bash
leash plan desk --format json
```

```text
{
  "plan": "ff08e23feda8…",
  "workflows": [
    {
      "addr": "1", "name": "main", "kind": "workflow",
      "file": "desk/main.leash", "line": 5, "default": true,
      "steps": [
        { "addr": "1.1", "name": "say", "kind": "say",
          "file": "desk/main.leash", "line": 8, "children": [] },
        { "addr": "1.2", "name": "ok", "kind": "ask",
          "file": "desk/main.leash", "line": 10, "note": "owner decides",
          "role": "owner", "type": "Approval", "label": "Send the invoice?",
          "children": [] }
      ]
    }
  ]
}
```

(Shortened here: the command prints one field a line.) A task says its
`agent`, how many checks it has (`ensure`) and which (`ensures`), and its
`tools`; an ask, its `role` and `type`; a `call`, its `tool`. An `if` holds
two `branch` steps, the side it takes when its `condition` holds and the
`else`; a `match` is the same, an `if` for each arm (kind `match arm`). A
step in a loop keeps the letter of its loop in its address (`1.2[i]`).
Without `--workflow`, the workflow a run starts by default comes first, then
every other one of the program.

`leash status` does the same for a run. Each step played says its `state`,
and what it did: its attempts, the agent and model that worked, the turns,
tokens and milliseconds they took, every check with its verdict, what it
handed in (the first 500 characters) and the question open at it (`asks`).
Given the program, it adds `graph`: the whole plan, each step with its state,
`skipped` on the side of an `if` the run did not take and `not played` for
what it has not reached:

```bash
leash status order-run.jsonl desk --format json
```

```text
{
  "state": "waiting",
  …
  "graph": {
    "addr": "1", "name": "main", "kind": "workflow", "state": "waiting",
    "steps": [
      { "addr": "1.1", "kind": "say", "state": "done", … },
      { "addr": "1.2", "kind": "ask", "role": "owner", "state": "waiting",
        "asks": [ { "id": "1.2", "roles": ["owner"],
                    "message": "Send the invoice?",
                    "choices": ["approve", "reject"], … } ], … }
    ]
  }
}
```

The VS Code extension draws both: **Leash: Show Workflow** opens the plan
beside the code as a flow of steps, and **Leash: Show Run** colours it with a
run as it goes (see [Setting up an editor](ch01-04-editors.md#visual-studio-code-and-its-relatives)).

## What the plan rules out

The plan is fixed before anything runs, so some things a workflow cannot do,
by design:

- **A model cannot choose the next step.** A task's result can feed an `if`,
  a `match` or a loop, but only along branches the program wrote.
- **A workflow cannot run itself without end.** One that does says how deep it may go,
  [`depth: 4`](ch04-03-calling.md#a-workflow-that-runs-itself-depth); without it the compiler refuses it
  with ``workflow `again` runs itself: it would never end``. `leash plan` draws it once,
  and writes `again` where it goes back to itself.
- **A loop is a step with items.** Its items are numbered as the run reaches
  them, but what each item does is the same plan.

What a run may still spend, in model turns, money and rounds of a loop, is
set by the workflow's `budget` and by the policy's limits, not by the plan.

There is no separate graph command: `leash plan` is the plan, and `leash run`
and `leash status` draw it as a tree in a terminal, or give it as data with
`--format json`. For a workspace of several
programs, `leash org` draws how they talk to each other; see
[Workspaces and the organisation](ch13-02-workspaces.md).

The [next section](ch04-03-calling.md) puts workflows together: one workflow
calling another, two running side by side, and work started in the background.
