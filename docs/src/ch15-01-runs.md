# Runs and journals

A **run** is one playing of a workflow, from its inputs to its end. Its
**journal** is the file that records it: one JSON line for each change of
state, appended as it happens. This section plays a run from the command
line and follows its journal through everything a run can go through:
waiting for a person, being answered, being resumed after the process died,
being stopped, and being audited afterwards.

## A run that waits

The program is a refund that the owner must approve. It has no model in it,
so every output below can be reproduced on any machine.

*Listing 15-1: a refund the owner approves (refund/main.leash)*

```leash
use roles { owner, support }

workflow main(order: Text, cents: Int) -> Text {
  access { run: [support, owner]  decide: [owner] }
  on cancel { notify owner "The refund of {order} was stopped" }

  say "{cents} cents asked back for {order}"
  ask owner -> ok: Approval { label: "Refund this order?"  show: order }
  say "approved: the refund of {order} goes out"
  return "refunded {cents} cents on {order}"
}
```

Before running it, look at its plan. `leash plan` prints every step with its
**address**, the place of the step in the program, which the journal, the
questions and the commands all use:

```bash
leash plan .
```

```text
plan 70511fe4adf2
1               main                       workflow  
1.1               say                      say       
1.2               ok                       ask       owner decides
1.3               say                      say       
```

The first line is the program's **fingerprint**, the start of a hash of its
words (blind to comments and layout). A run carries it, and it names the
version of the program the run is on ([Versions and
migration](ch15-03-versions.md)).

Now play it, keeping the run in a journal:

```bash
leash run . order=A-17 cents=4500 --as support --journal run.jsonl
```

```text
#1    1             main             run.started         main by support  plan 70511fe4adf2…
#2    1             main             workflow.started    
#3    1.1           say              said                4500 cents asked back for A-17
#4    1.2           ok               ask.waiting         owner: Refund this order?  [approve | reject]
-- waiting for a human
   1.2  owner: Refund this order?  [approve | reject]
```

- `order=A-17 cents=4500` are the inputs, by name; `--input '{...}'` gives
  them as JSON, and `name=@file.txt` gives a file's text.
- `--as support` is the role the run is begun as, held to the workflow's
  `access { run: ... }`.
- `--journal run.jsonl` is where the run is kept. Without it, `leash run`
  keeps the run under `.leash/runs/`, named for the workflow and the second
  it began (`main-20261214-101500.jsonl`, with `-2`, `-3` after it for runs
  begun in the same second), and says where.

Each line printed is one event of the journal: its number, the step's
address and name, the kind of event, and what it says. The run reached the
question at `1.2` and stopped there. The process exited with status 2, which
means "waiting for a human". Nothing is held in memory: the run is now the
file, and any process can pick it up.

In a terminal, `leash run` draws the run as a live tree of its plan instead,
and a question can be answered right there with one key; `--view lines`
prints one line an event as above, which is also what a pipe or a log gets.
`--background yes` starts the run and returns at once; `--quiet yes` prints
only what the program says.

## What the journal holds

One line of `run.jsonl`, the third, pretty-printed:

```json
{
    "ts": 1797277699867,
    "plan": "70511fe4adf209b43a9c39a89bb1aa2b9355808c484828d4069260308a057d1f",
    "addr": "1.1",
    "path": "main/say",
    "kind": "said",
    "k": "1.1|said|0|0",
    "data": {
        "text": "4500 cents asked back for A-17",
        "def": 3765281806
    },
    "prev": "ab9ebc87561f57cd417c4b9994daea21abfb3a484c989543cb7b1632cfa2ea47",
    "h": "974a281a80a4ddafcdbcfaa1ad117a00484d5889f2e7fda93a9e3e612b9aa4de"
}
```

`ts` is when it happened, `plan` the version, `addr` and `path` the step,
`kind` what happened, `k` a key that makes the line unique in the run, and
`data` the rest. `prev` and `h` are the chain of hashes described
[below](#a-journal-that-shows-when-it-was-edited). The first line,
`run.started`, holds the workflow, the inputs, the role, the run's id and its
tenant; a task's lines hold each model turn whole, with its tokens and cost.

Beside the journal, the engine keeps two more things:

- **`.versions/<plan>/`**: a copy of the program the run began on, so that
  it can finish on it whatever happens to the program
  ([Versions and migration](ch15-03-versions.md)).
- **`run.jsonl.playing`**: while a process plays the run, a mark with its
  process number, its machine and when it began. A second process that tries to play the same
  run is refused and told who holds it; a mark whose process is gone is
  taken over. A server keeps its mark fresh, so another server on the same folder
  takes over the runs of one whose machine is gone
  ([Serving](ch15-02-serving.md)).

## All of them: `leash runs`

```bash
leash runs
```

```text
run            began (UTC)       workflow  state      cost
runs/f6.jsonl  2026-12-23 04:54  main      cancelled  -     by support: sent by mistake
runs/e5.jsonl  2026-12-23 04:54  main      done       -     refunded 200 cents on E-5
runs/d4.jsonl  2026-12-23 04:31  main      waiting    -     asks owner: Refund this order?

3 run(s): 1 cancelled, 1 done, 1 waiting
```

The runs of `runs/`, or of the folder you name, the last written to first: what each
waits for, why it failed or what it gave, and what it cost when its agents have a
price. `--state waiting` keeps those that need someone, `--workflow NAME` one
workflow's, `--since 7d` the recent ones; 50 are shown unless `--last` says another
number, and `--json yes` gives them as data. The runs of tenants and of the members
of a workspace are in it, by their folder.

## Where a run stands: `leash status`

```bash
leash status run.jsonl .
```

```text
plan 70511fe4adf2   run: waiting   4 event(s)
version: the newest
cost: 0 model turn(s), 0 tokens in, 0 out, 0 tool call(s), 0 attempt(s) refused, 0.0s busy
1              ● main  running
1.2              ⏸ ok  waiting
   1.2  owner: Refund this order?  [approve | reject]
```

`leash status <journal> [program]` reads the journal and says how the run
stands, which version it is on, what it cost (model turns, tokens, tool
calls, refused attempts, busy time and, where agents have a `price`, the
money), each step, and the questions open. In a terminal it draws the same
tree as `leash run`; `--watch yes` keeps it up to date until the run ends,
which is how you follow a run that another process plays.

A step that waits for a model or a tool says so, and for how long:

```text
1              ● main  running
1.1              ● answer  running  (asked claude-haiku-5-5 12s ago)
```

The record has the same from the moment the model is asked, as a line `turn.asked`, so a call that hangs is told from a run that
does nothing. To end one by itself, give the task a [time limit](ch10-02-kinds.md#a-step-that-takes-too-long-and-one-that-has-stopped).

## What runs cost: `leash costs`

`leash status` gives what one run spent. `leash costs` adds up every run in a
folder of runs, grouped as you ask:

```console
$ leash costs . --by step
step                                     runs  turns  input  output  cache read  tools  money
support/answer [task] ./main.leash:26       1      1    142      52           0      0  no price
support/classify [task] ./main.leash:21     1      1    151       7           0      0  no price
------------------------------------------------------------------------------------------------
total                                       1      2    293      59           0      0  no price
```

`--by` takes `workflow` (the default, with the mean and the 90th percentile per
run), `step`, `agent`, `model`, `version`, `tenant` or `day`; `--since` and
`--until` take a date or a duration ago (`7d`); `--format` takes `text`, `json`
or `csv`. Money is counted only for agents with a `price`, each currency apart;
an agent with none shows its tokens and "no price", as above. Nothing is
called: the journals are only read.

For one run, name its journal: its steps come with the dearest first, and
`--turns yes` gives every turn in the order it was taken.

```console
$ leash costs run.jsonl
step                 turns  input  cache write  cache read  output  money
main/report              3     57          900         900    9003  0.110100 USD
main/read (2 items)      4     30         2400        2000     140  0.007600 USD
--------------------------------------------------------------------------------
total                    7     87         3300        2900    9143  0.117700 USD
```

`input` is what the model read afresh, `cache write` what the provider kept of
it for the next turn (a quarter dearer over Anthropic's API), `cache read` what
it read back (a tenth of the price, or less), `output` what it wrote, the
dearest of the four. The table above says where to look: a report written
twice.

## Answering: `leash answer`

```bash
leash answer run.jsonl 1.2 approve --as support
```

```text
role `support` may not decide this: it is for owner
```

The question was put to `owner`, and the workflow's `access { decide:
[owner] }` says so too. Answer as the owner:

```bash
leash answer run.jsonl 1.2 approve --as owner
```

```text
recorded: owner answered `approve` to 1.2. Run again with the same journal to continue.
```

The form is `leash answer <journal> <ask-id> <answer> --as <role>`. The
answer is one of `approve`, `reject`, `retry`, `provide` and `abort`, as the
question allows; `provide` takes the value with `--value JSON`, and an
`approve` of a queued call the inputs to change in it with `--edits JSON`. `--who
NAME` names the person, for a policy that keeps who asked apart from who
approved ([Approvals and gates](ch09-02-approvals.md)). `--always` with
`approve` also says "from now on, calls like this go alone", within what
the program's rule allows ([Autonomy rules](ch09-03-autonomy.md)).

Answering writes one line, `ask.answered`, to the journal, and plays
nothing. Of two people answering the same question at once, one is recorded
and the other is told it is no longer open.

## Resuming

The same command with the same journal goes on:

```bash
leash run . --journal run.jsonl
```

```text
-- resuming: 5 event(s) already in the journal
#6    1.2           ok               ask.done            
#7    1.3           say              said                approved: the refund of A-17 goes out
#8    1             main             workflow.done       
#9    1             main             run.done            refunded 4500 cents on A-17
-- done
"refunded 4500 cents on A-17"
```

No inputs, no role: they are in the journal. Resuming walks the plan again
from the start. What is on record is read back and not played again; a
decision already written (a branch taken, a round judged, an `ensure`
passed) is not made again; nothing is written twice. Played once more, the
ended run does nothing at all:

```text
-- resuming: 9 event(s) already in the journal
-- done
"refunded 4500 cents on A-17"
```

A run belongs to what it was begun with. Resuming it with other inputs or
another role is refused:

```text
-- resuming: 7 event(s) already in the journal
this run was started with other inputs: resume it without any, or start a new run
```

### After a crash

Because the journal is the run, a process that dies is a process that can be
started again with the same command. What is in the journal stands; what is
not is played. In detail:

- **A half-written last line** was never recorded. It is cut off when the
  run is next played, and the chain of hashes goes on from the last whole
  line. Here a journal ends in the middle of a line, as it would if the
  machine lost power while writing:

  ```text
  {"ts":1797277702823,"plan":"70511fe4adf209b43a9c39a89bb1aa2b9355808c484828d4069260308a057d1f","addr":"1.2","path":"main/
  ```

  and `leash run . --journal crash.jsonl` goes on as if it were not there:

  ```text
  -- resuming: 5 event(s) already in the journal
  #6    1.2           ok               ask.done            
  #7    1.3           say              said                approved: the refund of B-2 goes out
  #8    1             main             workflow.done       
  #9    1             main             run.done            refunded 1200 cents on B-2
  -- done
  "refunded 1200 cents on B-2"
  ```

- **A task cut short** is recorded as `task.attempt_interrupted` and its
  attempt is played again in full, without counting as a failure. Each model
  turn is recorded whole with a fingerprint of what it was asked, so a turn
  the dead process had already been answered is read back, not asked again
  (`"replayed": true`, no tokens counted), and so is the answer to each call
  that turn made. A task that worked over several
  turns pays only for the turn it was cut in.
- **A tool call** carries a key made of the run, the step, the tool and the
  arguments. Played again, it is the same key (sent to an MCP server as
  `_meta.idempotencyKey`), so a tool that writes can do the thing once.
  An MCP server is also told which run, step and agent made each call, in
  `_meta.leash`, so it can charge the call to the run that made it.

A `budget` holds across pauses and crashes, since what a run spent is
counted from its journal. What is not on it is not counted: a turn that was under way when the
process ended, and one that a `race` no longer waited for. The provider may charge for these, so set a cap there too.

### When the disk is full

A run whose journal cannot be written stops there, and is *held*:

```text
-- held: the journal cannot be written: No space left on device (os error 28)
   nothing was done past what is on its record: once that is seen to, the same command goes on from there
```

It has not failed: no `on fail` ran, and nothing was undone. The command exits 1. Make room, run it again with the same
`--journal`, and it goes on after the last line it wrote. The same goes for any file the run needs that the machine
does not let it write or read: too many files open, a disk that broke, a folder that somebody closed.

What cannot be read is never taken for what is not there. If the journal is there and cannot be read, the run does not
begin again from the start; if a pause or a signal cannot be read, the run is held and does not go on as if there were none.

### When the power goes

A system does not put on the disk at once what a program writes: it holds it in memory for some seconds. A process that dies loses
nothing by that. A machine that loses its power does, and so does a virtual machine that is switched off. So Leash waits for the disk before
anything leaves a run: before it calls a tool that acts, asks a model or a person, says a signal, takes a lock, or begins another
run. After a power cut the same command goes on, and what is missing at the end of the journal is only what nobody outside had seen.

You need to do nothing for this, but it has two consequences:

- **Mark the tools that only read** (`reads`). They wait for no disk. Every other call waits until the disk has answered: less than a
  thousandth of a second on a fast one, several on a slow one.
- **Keep the runs on a real disk.** A folder in memory (`tmpfs`), or a container's own file system that goes with the container, is gone
  with everything in it.

A run that another one begins in the background (`spawn`, `begin again`, a signal) is not lost either. If the power went before it had begun, the next
`leash run` or `leash tick` of that program in the same folder begins it, and says so:

```text
leash: run 1a2c0fd1e99-3455-0-r2 (main) had been promised and never began: begun now
```

## Stopping a run: `leash cancel`

A run that should not go on is told to stop, whoever plays it:

```bash
leash run . order=C-3 cents=800 --as support --journal c3.jsonl
leash cancel . c3.jsonl --as support --reason "the customer withdrew"
```

```text
cancelled: c3.jsonl
```

```bash
leash status c3.jsonl .
```

```text
plan 70511fe4adf2   run: cancelled   7 event(s)
version: the newest
stopped by: support (the customer withdrew)
cost: 0 model turn(s), 0 tokens in, 0 out, 0 tool call(s), 0 attempt(s) refused, 0.0s busy
1              ■ main  cancelled
1.2              ■ ok  cancelled
```

`leash cancel . --workflow refund --as support --runs runs` tells every run of
that workflow that has not ended, each as if it were told alone.

The word to stop is a small file beside the journal (`c3.jsonl.stop`), so it
reaches the run whoever plays it: this process, a server, another machine on
the same disk. What it does:

- **Nothing new begins**: no task, no model turn, no tool call, no question,
  no `emit`, no `spawn`. A model that is writing is cut off: nobody will
  read it. A tool that was called is let finish, because a call that left cannot
  be unmade. If the process died with the call out, and is told to stop before it goes on, a tool marked `once` is asked again under its key, to know what
  it did. Of any other nobody knows, and those who decide are told.
  (`leash cancel` plays such a run itself, to its end: a `leash run` beside it is told that another process is playing it.)
- **Every workflow under way plays its `on cancel`**, then its `on
  finalize`, innermost first. The refund's `on cancel` told the owner; the
  journal ends with `workflow.cancelled`, `notify.sent` and `run.cancelled`.
- **A stopped run is not a failed one.** Nothing is tried again, no `on
  fail` is played. It ends `cancelled`, and is never played again: `leash
  run` on it says who stopped it and exits with 3.

  ```text
  -- resuming: 7 event(s) already in the journal
  -- cancelled by support: the customer withdrew
  ```

- **Its questions are closed** once it has stopped, which a call under way holds up until it is answered. `leash answer c3.jsonl 1.2 approve --as
  owner` says `nothing is waiting under 1.2: the run was cancelled by
  support: the customer withdrew`.

Who may stop a run: whoever began it, a role that may run the workflow or
one that decides in it. Others are refused and told who may:

```text
three.jsonl: role `nobody` may not stop `main`: that is for whoever began the run, runs the workflow or decides in it (support, owner)
```

A run that has ended cannot be stopped (`run.jsonl: the run has already
ended: done`). Runs begun by this one with `spawn` or a signal go on unless
`--spawned yes` stops them too.

## Pausing: `leash pause` and `leash resume`

A stop is for good. When a price list turns out wrong, or an agent does
something you want to look at first, what you want is for it to wait. `leash
pause` holds one run, every run of a workflow, or every run of the program:

```bash
leash pause . --as owner --reason "the price list is wrong"
```

```text
the program is paused: what is under way finishes its turn, and nothing new is done until `leash resume`
```

A run that begins meanwhile is taken, and stands at its first step:

```bash
leash run . order=D-4 cents=800 --as support --journal runs/d4.jsonl
```

```text
-- paused by owner (the whole program): the price list is wrong
```

With no role, `leash pause` says what is paused; `leash resume` lets it go on:

```bash
leash pause .
leash resume . --as owner
```

```text
paused: everything, by owner: the price list is wrong
the program goes on: `leash serve`, if it plays these runs, does so within half a minute
```

- **A run whose process was killed is not paused.** It goes on when it is run again as it was begun, with the same
  `--journal`; `leash serve` does so by itself.
- **One run**: `leash pause . runs/d4.jsonl --as support`. **One workflow**:
  `leash pause . --workflow refund --as owner`. Who may is who may stop it.
- **It goes on from where it was.** What was under way when it was paused (a
  model answering, a tool called) is let finish and is on the journal. An agent
  in the middle of a task goes on with its next turn: nothing it did is paid for
  or done twice.
- **Nothing that comes meanwhile is lost.** Runs begin and wait; an answer to a
  question is kept until the run goes on. Only the moments of a `schedule` are
  passed over, so that a day of them does not begin all at once.
- **Time does not stop.** A `wait 1h` paused for two hours goes on at once when it
  is resumed, and a question whose limit has passed has passed it. A run paused
  inside a `hold` keeps its lock.
- **Pauses add up.** A run paused by itself and with the program waits for both to
  be lifted; `leash status` says who holds it.

The pauses are in `runs/.pauses`, one line for each and one for what lifts it, so
who held the agents, when and why is on record.

## Telling an agent something: `leash tell`

An agent is on its third turn, and you see that it works from an old address. No
need to stop it:

```bash
leash tell . runs/d4.jsonl "The customer moved to Lyon." --as owner
```

```text
told: `write` before the next turn
```

It finishes the turn it is in and reads this before the next one. If it was just
handing in its result, that result is not taken: it reads you first and hands in
again, and no retry is spent.

```bash
leash status runs/d4.jsonl
```

```text
told by owner: The customer moved to Lyon. (read by `write` at turn 4)
```

- It reaches **the agents at work**: with several, `--step write` picks one. With
  none, you are told so.
- It changes **what the agent knows, and nothing else**. The result is held to the
  same `ensure`s, the policy allows the same calls, and "I approve" said this way
  approves nothing.
- **Who may** is whoever decides in the workflow. A customer who began a run may
  not: what they write is [untrusted](ch08-02-untrusted.md).
- It is **on record**: a run played again after a crash reads the same words at the
  same turn. Should the attempt fail, the next one is told too.

It is told, not made to obey. A small model on one machine (Qwen2.5 3B), told of a
new address halfway through a letter, used it in 17 letters out of 20. What must hold
belongs in an `ensure`, and what must be right before it goes out in an approval.

To look before you speak, `leash pause` the run first: what you say is read when it
goes on.

## Was everything played? `leash audit`

Before writing `run.done`, the engine walks the plan and requires, for each
step, the record of its end; a run with a step missing ends `failed`. `leash
audit` does the same check at any time:

```bash
leash audit . run.jsonl
```

On the run while it waited:

```text
1 of 4 planned step(s) played
  not played yet: 1 main
  not played yet: 1.2 ok
  not played yet: 1.3 say
no call to a tool that acts
chain: intact, 4 line(s) chained; head 77c4e4a29955b11f1392ee7743750c534735a7828fc2772325f7751c0c551039
head: the head the engine kept beside it (77c4e4a29955) is its last line
```

And once it was done:

```text
4 of 4 planned step(s) played
no call to a tool that acts
chain: intact, 9 line(s) chained; head 67673deffae4a6b6447ca78209a151379105e0b0bbf8eb536f163b4ec26b1f34
head: the head the engine kept beside it (67673deffae4) is its last line
```

The audit says three things:

1. **How much of the plan was played**, and for a run in progress what is
   left. The audit exits with 0 when the whole plan was played, with 2 for a
   run that has not ended (its steps are not missing, only not reached yet),
   and with 1 when something is wrong: a run that ended with steps missing,
   a step that is not in the plan, or a broken chain.
2. **Every call to a tool that acts** (one that changes the world: a
   refund, an email), in order, with its arguments and, when a person was
   asked, who said yes. A call that was refused did nothing and is not
   listed. This refund program calls no tool, hence "no call to a tool that
   acts".
3. **How the chain of hashes stands**, and the **head**: the hash of the
   last line.

### A journal that shows when it was edited

Each line carries the hash of the line before it (`prev`) and its own
(`h`), SHA-256 over the line up to its `h`. The first line's `prev` is made
from the plan's fingerprint, so the journal is bound to the program it was
played on, and every line to every line before it.

Change the result on the last line of `run.jsonl` from 4500 to 9500 cents,
and audit it with `--verify`:

```bash
leash audit . edited.jsonl --verify
```

```text
4 of 4 planned step(s) played
no call to a tool that acts
chain: BROKEN at line 9 (event 9, run.done 1): its hash does not match what it says: the line was edited
  the 8 event(s) before it hold; nothing from it on can be trusted
```

The audit exits with 1 on the first line that does not hold: one that was
edited, one that does not follow the line before it (a line removed,
inserted or moved), one with no hash among lines that have. `--verify`
holds the journal to more: a journal with no chain at all (one written
before chaining) fails it too, and so does a signed one whose signatures
cannot be checked. `--format json`
gives the same as data.

A chain cannot show a journal cut short at its end: what is left still holds.
So each time a process lets a journal go, the engine keeps the hash of the
last line it wrote beside it, in `.heads/<file>.head` (signed, where journals
are signed), and `leash audit` holds the journal to it:

```text
head: CUT SHORT: no line of the journal has the head the engine kept beside it (67673deffae4): lines were taken from its end, or it was written again
```

A journal that goes on past its kept head is fine: an answer was added since.
Someone who can cut the journal can also delete the head file, or put back an
older one; against that, write the head down elsewhere (a ticket, a
timestamping service) and give it back with `--head HASH`.

### Signing journals

A chain shows an edit to whoever checks it, but someone who can write the
file can also rewrite it whole and chain it again. A signature cannot be
remade without the key. The policy asks for one:

*Listing 15-2: the refund, with signed journals (refund/main.leash)*

```leash
use roles { owner, support }

policy {
  sign journals with JOURNAL_KEY
}

workflow main(order: Text, cents: Int) -> Text {
  access { run: [support, owner]  decide: [owner] }
  on cancel { notify owner "The refund of {order} was stopped" }

  say "{cents} cents asked back for {order}"
  ask owner -> ok: Approval { label: "Refund this order?"  show: order }
  say "approved: the refund of {order} goes out"
  return "refunded {cents} cents on {order}"
}
```

`JOURNAL_KEY` is the name of a variable holding an Ed25519 seed, 64
hexadecimal characters (`openssl rand -hex 32`). A run is refused where it
is not set:

```text
this machine is missing 1 variable(s):
  the policy's `sign journals` needs the variable JOURNAL_KEY
Set them in the environment, in a `.env` file beside the program, or in a file given with --env-file. For instance:
  echo 'JOURNAL_KEY=...' >> /path/to/refund/.env
(`leash doctor` lists what a program needs and where each comes from; keep `.env` out of version control.)
```

(The path of the `.env` is printed whole; it is shortened here.)

With the key set, every line carries a `sig`, the first line names the
public key, and `--verify` checks every signature:

```text
4 of 4 planned step(s) played
no call to a tool that acts
chain: intact, 9 line(s) chained; head ea4fa05c2fdeedab4af26d83a2853cd182f3f1aa879ab27f17c3e914b0541e99
head: the head the engine kept beside it (ea4fa05c2fde) is its last line
signatures: 9 of 9 verified (ed25519, key b2a942ff4c98718bed76e255987f6d59b1a72d3b2cd2510003e6170ac63a9ffb)
```

An auditor who does not hold the key gives the public key they trust with
`--pubkey HEX`; the key a journal names itself proves nothing. Without
either, `--verify` fails and says what to give:

```text
signatures: NOT CHECKED: this journal is signed (ed25519, key b2a942ff4c98718bed76e255987f6d59b1a72d3b2cd2510003e6170ac63a9ffb); set JOURNAL_KEY to the key, or give --pubkey b2a942ff4c98718bed76e255987f6d59b1a72d3b2cd2510003e6170ac63a9ffb
```

Lines added later by another process (an answer, a stop, a migration) are
signed too. `leash prune` removing personal data from a finished run
(`redact` in the policy) writes the journal again with a new chain, and its
first line says so. Neither the chain nor the signature keeps anyone from
editing a file: they make the edit show.

## Going back: history, fork and trace

`leash history` lists the points of a run worth going back to:

```bash
leash history run.jsonl
```

```text
    4  1.2            ask.waiting     main/ok                      asks 1.2
    5  1.2            ask.answered    main/ok                      approve by owner
    8  1              workflow.done   main                         
    9  1              run.done        main                         

`leash fork <program> run.jsonl --to NEW.jsonl --at N` goes back to the run as it stood after event N, and `--before STEP` to before that step.
```

`leash fork` writes a new run from one of these points. The old run is not
touched. The easiest point to name is a step: `--before ok` goes back to when the question
had not been asked yet. `--set` changes something on the way, here the amount the run was
given:

```bash
leash fork . run.jsonl --to again.jsonl --before ok --set cents=2000 --as owner
leash run . --journal again.jsonl --quiet yes
```

```text
again.jsonl: a new run, 3 event(s) of run.jsonl kept, 6 to be played again
cents was 4500
play it on with: leash run . --journal again.jsonl
```

```text
-- waiting for a human
   1.2  owner: Refund this order?  [approve | reject]
```

The question is open again, for 2000 cents this time. What lies before the point is kept as
it was: the run has said "4500 cents asked back" already, and does not say it twice.

- **`--set NAME=JSON`** replaces an input, or what a step gave: a task or a `call`.
  It may be written several times, and each value must be of the right type. Without
  `--before` or `--at`, the run goes on from the last thing changed, and everything after it is
  played again on the new value: "what would it have written, had the plan been this one?"
- **`--set` of a step that had not ended** gives its result and goes on past it. A task failed at four in the
  morning, and you know the answer: `--set plan='"by train"'` writes a run that goes on after `plan`,
  without asking its agent. The value is held to the task's checks. A step the run never came to needs to be told
  where to go on from (`--before STEP`), and one in a loop is named with its number, `part[0]`.
- **`--set` changes a `let` too**, what the workflow has gathered on the way:
  `--before age --set named='["Ada", "Paris"]'`. A `let` leaves no record of its own, so say with
  `--before` or `--at` where the run goes on from. What the program makes from it later is made
  from the new value.
- **In a test**, a `fork` line [does the same](ch14-01-tests.md#going-back-in-a-run) in the run above it.
- **`--at N`** goes back to an event by its number, from `leash history`.
- **What a person answered cannot be set.** A no turned into a yes would let out a call that
  nobody allowed. Go back to before the question, and somebody who may answer it answers it
  again:

```text
ok is a question, and what a person answered is theirs alone to change: go back to where it was asked with `--before ok`, then answer it again with `leash answer`
```

**What was done beside the step stands.** Where the step is in a [`parallel`](ch11-05-side-by-side.md), the other branches
read nothing of it, so all they have done is kept, before the point or after it: a payment another branch made is not made again, and
a question answered there is not asked again. The same goes for the other items of a `for … parallel`. These are played again:
a branch that begins `after` the one the step is in, whatever comes after the `parallel`, a race, and a branch that failed, from the step that did.
`--at N` is the run as it stood at a moment, and keeps nothing that came after.

Going back undoes nothing outside. A message sent after that point was sent, and is sent
again if its step is played again.

### The same case again: `--instead`

A fork stands beside the old run, which goes on as if nothing had happened. That is what you want to try something out. It is not what you want when an order
has the wrong address, and the packing and the label have to be done over: there is one order, and it should have one run.

*Listing 15-2a: an order whose address may be wrong (main.leash)*

```leash
use roles { clerk }

notes log { lines: List<Text> = [] }

workflow put(line: Text) -> Text { note log.lines += [line]  return line }

workflow order(id: Text) -> Text {
  one per id
  run put("reserve {id}") -> reserved
  undo { run put("give {id} back") -> _ }
  ask clerk -> address: Text { label: "Where to?" }
  run put("label for {address}") -> labelled
  undo { run put("void the label for {address}") -> _ }
  ask clerk -> sent: Bool { label: "Is it on its way?" }
  return "{address}: {sent}"
}
```

The clerk has answered `Paris`, and it is Oslo:

```bash
leash fork . runs/a.jsonl --to runs/b.jsonl --before address --instead yes --as clerk
leash notes . log
```

```text
runs/b.jsonl: a new run, 7 event(s) of runs/a.jsonl kept, 9 to be played again
runs/a.jsonl has ended: the new run goes on in its place
play it on with: leash run . --journal runs/b.jsonl --as clerk
```

```text
log  (shared: read by put)
  lines            = ["reserve o1","label for Paris","void the label for Paris"]
```

The old run ends (`cancelled`, `goes on as: run b`), and first puts right what it did since that point, with its [`undo`](ch10-03-undo.md)s: the label
is void. The reservation came before the point, so it stays, and is the new run's to give back should that one fail. Its open questions
are gone from every worklist. `on cancel` and `on finalize` are not played, for the order is not off. If the workflow is `one per` something, the new run
is now the one there is. What the old run wrote in [notes](ch12-03-notes.md) or put in a queue since that point stays as it is, unless an `undo` puts it
right: here `log` has kept `label for Paris`. [`undo` alone](ch10-03-undo.md#what-leash-keeps-it-puts-back-undo-alone) under the `note` or the `add` does that. An item it had taken from a [queue](ch12-03-notes.md) before that point, or a [lock](ch12-04-locks.md) it held there, is the new
run's from then on, and at no moment free for a third run to take.

It is for a run that is still under way and waits; one that has ended is forked without it. The new journal lies beside the old one.

### Going on from what failed: `--failed`

A run has failed on its last step: the press was down. What came before it took an hour and
cost money, and none of it was wrong. Once the press is back, `--failed` goes on from there:

```bash
leash run . --input '{"topics": ["tea", "salt"]}' --journal run.jsonl --as owner --quiet yes
leash fork . run.jsonl --failed --to again.jsonl
leash run . --journal again.jsonl --quiet yes
```

```text
-- failed: `call send`: HTTP 503 from POST http://127.0.0.1:9602/send: "the press is down"
   at main.leash:12, in issue/printed
```

```text
again.jsonl: a new run that goes on from what failed in run.jsonl; tried again: issue/printed
play it on with: leash run . --journal again.jsonl --as owner
```

```text
printed
```

You name no step: the new run keeps every step that ended, wherever it stands, and tries again
those that failed. That is where it differs from `--before`, which keeps what came
*before* a point. Of ten texts written side by side, one failed: the nine others are kept. So are the other
items of a loop, and the steps of a workflow the run had started.

- **A task has all its attempts again**, and its agent is told why the last ones were refused, as with one more
  `retry`. What it had done with its tools is on record: a `once` tool is not called twice with the same input.
- **A call is asked again under the key it had** (`Idempotency-Key`), so a service that had done the work before the
  answer was lost does not do it twice. Refused for good (a `422`), it was not done, and has a new key.
- **What the program dealt with stays as it was**: a step gone on without (`skip`), an item that an
  `isolated` loop set aside, a race that was won.
- **It may fail again**, there or further on: take the new run up the same way.

Some runs leave nothing to go on from, and are refused with the reason: one that is done, waits or was
stopped by a person, one ended by an `ensure` of the program or a person's no, and one that had
[undone its work](ch10-03-undo.md) or taken it from a queue, which has it back.

`leash trace run.jsonl` writes the run as OpenTelemetry spans (OTLP/JSON):
printed, written with `--out`, or sent to a collector with `--to
http://collector:4318`; `leash run --trace URL` sends it when the run ends,
and `leash serve --trace URL` [while its runs go on](ch15-02-serving.md#traces).
With `LEASH_TRACE=http://collector:4318` in the environment, both do so without being told; `--trace no` leaves
one run out.
What a model was sent and answered stays in the journal, unless you add
`--trace-words yes`. `--trace-events yes` also tells [what begins and happens as it does](ch15-02-serving.md#what-begins-and-happens-as-it-does),
and `--trace-events pieces` each piece of a model's answer with it.

## Exit codes

Every command that plays a run says how it ended in its exit status, so a
script can tell the cases apart:

| Status | The run |
|---|---|
| 0 | is done |
| 2 | waits for a person (or a `wait`) |
| 3 | was cancelled |
| 1 | failed, or was refused |

`leash run --unchecked fail` adds a fifth: 4 when the run took a text that
no check read ([`ensure`](ch06-02-ensure.md)).

The next section, [Serving](ch15-02-serving.md), drives the same runs over
HTTP. The full list of commands is in the [command line
appendix](appendix-04-cli.md).
