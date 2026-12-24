# G. Workflow patterns

Is there a way of putting work together that Leash cannot write? There is a
published list to hold a language to: the [Workflow Patterns
Initiative](http://www.workflowpatterns.com/patterns/control/) describes
forty-three control-flow patterns, collected from the workflow systems in use
and used since to compare them. This appendix goes through all of them, and
then through the ways agents are put together in Anthropic's [Building
effective agents](https://www.anthropic.com/engineering/building-effective-agents).

Each is a small workflow with a test, in
[`examples/patterns/`](https://github.com/nooticr/leash/tree/main/examples/patterns/).
A workflow is named by the numbers it is for: `p16_deferred_choice`,
`p02_p03_split_and_synchronize`. To play them, with no model:

```bash
leash test examples/patterns
```

The tables below are ours: 39 of the forty-three are called *yes*, written as they are described, and 4 *another
way*, where the work comes out the same but the program is not a drawing of the pattern. Leash has blocks and no arrows, so
a pattern that leads from anywhere to anywhere becomes a loop.

**Somebody else rated it lower.** In December 2026 four readers who had never seen Leash rated it by the initiative's own criteria, with this book
and the compiler. They gave direct support to 23 of these forty-three, partial support to 19 and none to one, the general synchronizing merge (38): a
merge that finds out by itself whether another branch may still come. **That was before** a branch could come `after` others,
be left out, be stopped or `return`, before a loop could go on after the first few or take more items (9, 15, 25, 26, 28, 30, 31, 34, 36 to 38 and 43 below), and before a run could
wait until something holds or hear only what is said from now on (18 and 23); nobody has rated these. The page
[*Published workflows*](https://github.com/nooticr/leash/blob/main/compare/published/README.md#the-thirteenth-by-somebody-elses-list)
has their verdicts and their programs, and where to be careful with them.

## Splitting, choosing and coming together

`branches.leash` has patterns 1 to 8, 37 and 38, and `joins.leash` 9 and 28 to
35.

| No. | Pattern | Fits | In Leash |
|---|---|---|---|
| 1 | Sequence | yes | one step below the other |
| 2 | Parallel Split | yes | `parallel { … }`, or `parallel { … } and { … }` |
| 3 | Synchronization | yes | the end of the `parallel` block |
| 4 | Exclusive Choice | yes | `if`, `match` |
| 5 | Simple Merge | yes | the step after the `if`; `yield` hands the value out |
| 6 | Multi-Choice | yes | `parallel papers if abroad { … } and cover if dear { … }` |
| 7 | Structured Synchronizing Merge | yes | its end: only the branches begun are waited for |
| 8 | Multi-Merge | another way | what follows is written in the loop's body, and is played for each branch |
| 9 | Structured Discriminator | yes | a branch that comes `after 1 of north, south` |
| 28 | Blocking Discriminator | yes | the same in a loop: the next round begins once every branch of this one has ended |
| 29 | Cancelling Discriminator | yes | `race { … } or { … }` |
| 30 | Structured Partial Join | yes | a branch that comes `after 2 of north, south, east` |
| 31 | Blocking Partial Join | yes | `for … parallel … { … } once 2 { … }` in a loop |
| 32 | Cancelling Partial Join | yes | `for … parallel … first N` |
| 33 | Generalised AND-Join | another way | a run for each case, with a `parallel` of two `wait for signal` |
| 34 | Static Partial Join for Multiple Instances | yes | `for … parallel … { … } once 2 as first { … }` |
| 35 | Cancelling Partial Join for Multiple Instances | yes | `for … parallel … first N` |
| 37 | Local Synchronizing Merge | yes | a branch that comes `after papers, value`, either of which may be left out by its `if` |
| 38 | General Synchronizing Merge | yes | the same, where what one branch found says whether another will come |

The *discriminator* and *partial join* come in two sorts. When the first is in,
the others are stopped (29, 32, 35: `race` and `first`), or they go on and are finished (9,
30, 34: `after 2 of` and `once`), beside what follows the first. Work that goes on after the whole workflow has ended is a run of its own: `spawn` it.

## The same work many times

`instances.leash` has patterns 12 to 15, 26, 27, 36, 41 and 42.

| No. | Pattern | Fits | In Leash |
|---|---|---|---|
| 12 | Multiple Instances without Synchronization | yes | `for x in xs { spawn … }` |
| 13 | Multiple Instances with a Priori Design-Time Knowledge | yes | `for n in range(1, 3) parallel 3 { … }` |
| 14 | Multiple Instances with a Priori Run-Time Knowledge | yes | `for x in xs parallel 5 { … }` |
| 15 | Multiple Instances without a Priori Run-Time Knowledge | yes | `for w in witnesses and each signal came_forward parallel 10 { … }`; or a `queue`, which holds nobody twice, worked off in rounds |
| 26 | Cancel Multiple Instance Activity | yes | the loop is a branch, and another says `stop` |
| 27 | Complete Multiple Instance Activity | yes | a `race` with a deadline in each item: those that ended are kept |
| 36 | Dynamic Partial Join for Multiple Instances | another way | 15, with `once so_far.len >= 3 && … as so_far { … }`: the condition is read after each. Items that come once it holds are played too, where the pattern takes no more |
| 41 | Thread Merge | yes | the end of the loop |
| 42 | Thread Split | yes | `for … parallel` |

## What happens meanwhile

`events.leash` has patterns 16 to 18, 23, 24, 39 and 40.

| No. | Pattern | Fits | In Leash |
|---|---|---|---|
| 16 | Deferred Choice | yes | a `race` of two `wait for signal` |
| 17 | Interleaved Parallel Routing | yes | `parallel { … } and { … }`, each step in a `hold` of the same lock |
| 18 | Milestone | yes | how far it has got is a note: `wait until stage == "packed" timeout 30d`, and a `race` of what may be done with `wait until stage == "gone"` |
| 23 | Transient Trigger | yes | `wait for signal bell_rang from now timeout 1h -> b` |
| 24 | Persistent Trigger | yes | `on signal`, `wait for signal`, or a `queue` |
| 39 | Critical Section | yes | `hold desk { … }` |
| 40 | Interleaved Routing | yes | a `parallel` of `hold`s of the same lock |

## Going round, and stopping

`stopping.leash` has patterns 10, 11, 19 to 22, 25 and 43.

| No. | Pattern | Fits | In Leash |
|---|---|---|---|
| 10 | Arbitrary Cycles | another way | a `repeat` whose value says where to go next |
| 11 | Implicit Termination | yes | a run ends when its last step has |
| 19 | Cancel Task | yes | a `race` of the task and a signal |
| 20 | Cancel Case | yes | `leash cancel`, and the workflow's `on cancel` |
| 21 | Structured Loop | yes | `repeat … until`, `for`, `break` |
| 22 | Recursion | yes | a workflow that says `depth: 5` runs itself; an `fn` calls itself |
| 25 | Cancel Region | yes | the region is some branches of a `parallel`, and another one ends them with `stop packed, billed`: their locks are let go of and their `on cancel` played |
| 43 | Explicit Termination | yes | `return`, wherever it stands: what is under way beside it is stopped, and the run ends well |

**Why a workflow that runs itself says how deep.** Its [plan](ch04-02-the-plan.md) is
known before it runs: how many steps there are, which of them a person approves,
which act outside. With [`depth`](ch04-03-calling.md#a-workflow-that-runs-itself-depth) it
has an end. Work of no known depth is put in a queue and worked off (pattern 15), and a value
as deep as its data is worked out by a function.

## Agents

`agents.leash` has the ways *Building effective agents* describes, and one more.

| Pattern | In Leash |
|---|---|
| Prompt chaining | one `task` after another; the `ensure`s of each are the gate to the next |
| Routing | a `task` whose result is a choice type, then `match`, which must cover every choice |
| Parallelization: sectioning | a `parallel` of different `task`s |
| Parallelization: voting | `for reader in [a, b, c] parallel 3 first 2 { … }` |
| Orchestrator and workers | a `task` that hands in a `List<Part>`, held to its shape and length, then `for part in parts parallel 6` |
| Evaluator and optimizer | `repeat up to 4 until review.good`, with `previous(review)` told to the writer; or [`ensure judge by`](ch06-03-judges.md) |
| Autonomous agent | a `task` with `tools`, under a [`policy`](ch09-02-approvals.md): what it may do, what waits for a person, how long it may go on |
| Hedged call | `race isolated as lost { … } or { … } or { wait 60s … }` |
| Saga, or compensation | [`undo { … }`](ch10-03-undo.md) next to each step that did something: played, the last first, when the workflow fails or is stopped |
| Entity, or actor | [`one per user`](ch11-07-one-for-each.md) with `on signal`: one run at a time for each, with notes of its own. One that stays waits for the signals that concern it and ends with [`begin again(...)`](ch11-06-long-lives.md) |
| Query, and update | `show` in the run, [`account.status(user)`](ch11-07-one-for-each.md) in the one that asks: answered while the run is busy. A signal changes it |
| Cancel or hurry a child | [`cancel report(id) "why"`, `tell report(id) "..."`](ch11-07-one-for-each.md) |
| Continue as new | `begin again(input: value)` |
| A schedule for each person | `wait until`, then `begin again(day: day.add_days(1))` |
| Person in the loop, who may say no and why | [`approve … refused skip`](ch09-02-approvals.md): the agent hears the reason and goes on |
| Pipeline over a stream | [`for s in reply.sentences as it comes`](ch03-05-control-flow.md#an-answer-as-it-is-written): each sentence is spoken, sent or translated while the next is written |
| Sliding window | `for x in xs parallel n { … }`, where `n` may be an input |
| Early answer | [`return`](ch04-01-declaring.md) in a branch |

## Who does the work

The same authors describe [who is given a piece of
work](http://www.workflowpatterns.com/patterns/resource/). `who.leash` has those about
choosing one of several, by their numbers; [Who does the work](ch12-05-who.md) explains them, and [Work
given to people](ch11-08-people.md) has those about offering, taking, passing on and giving back.

| No. | Pattern | In Leash |
|---|---|---|
| R1, R3 | Direct, and Deferred Distribution | `by: ana`, `ask clerk("ana")`; or `by: who`, `ask clerk(who)`, where `who` is a value the run found |
| R5 | Separation of Duties | `ask clerk(not first.who)`, with `let first = work(checked)` |
| R7 | Retain Familiar | `let same = work(sort).by`, and `work(checked).who` of a person |
| R8 | Capability-Based Distribution | `can: ["French"]` on an agent, and `team.filter(a => a.can.contains("French"))` |
| R15 | Random Allocation | `let who = random(team)` |
| R16 | Round Robin Allocation | `let who = in_turn(team)` |
| R17 | Shortest Queue | `lock inbox(who: Text) at most 2`, and `hold inbox(one of team) -> who { … }` |

## Many events, few runs

Platforms that start work from events have words for not starting too much of it. `bursts.leash` has the first seven of these,
each with a test.

| Word | What is meant | In Leash |
|---|---|---|
| Debounce | a burst is one run, once it has been quiet for a while, on the last that came | [`one per first.doc`](ch11-07-one-for-each.md), then `repeat until next == none { wait for signal … timeout 30s -> next … }` |
| Batch | what comes within a while is one run, given it all | [`on signal item_sold as owner gather 2m`](ch11-02-waiting.md#signals-that-do-not-flood-gather-at-most-skip): the workflow takes a `List` |
| Rate limit on runs | so many runs an hour, what is over it in the next | `gather 2m at most 6 per hour` |
| Throttle | so many calls a second or a minute, the rest wait for room | [`limit tool_call office.ship to 5 per sliding 1s else wait`](appendix-01-reference.md#limits-over-time-and-by-key) in the policy, for all runs together; `per carrier(with)` counts for each |
| Concurrency | so many at a time, of all or for each key | [`lock packers(house: Text) at most 3`](ch12-04-locks.md), and `hold packers("north") { … }` |
| Singleton | never two at a time for the same thing | `one per payment`; for the whole workflow, `one per "drive"` |
| Idempotency | the same event told twice does its work once | the run's id: `Idempotency-Key`, or the delivery's own; within a day, `one per` and a note of when |
| Priority | the pressing first | a [`queue`](ch12-03-notes.md#work-items-priority-due-next-evidence): `add fixes f "found" priority high`, and `for f in fixes.ready { … }`, the most pressing first |
| Cancel on an event | what was under way is stopped when something happens | a `race` of the work and `wait for signal …` |

## What this does not show

These patterns are about the order work is done in. The same authors list
patterns of data, of who does the work and of exceptions, and the four readers rated Leash by those as well:

| | Patterns | Direct support | Partial | None |
|---|---|---|---|---|
| Control | 43 | 23 | 19 | 1 |
| Data | 40 | 31 | 9 | 0 |
| Who does the work | 43 | 17 | 26 | 0 |
| Exceptions | 26 | 17 | 9 | 0 |

Who does the work is where Leash has the least: it knows roles, and not what each person of them can do, or whom they report to.
[Work given to people](ch11-08-people.md) and [Who does the work](ch12-05-who.md) were added after they had looked, and nobody has rated them.

That a pattern can be written does not make it the right one,
either: most programs need the first seven, and an agent with one good task often
needs fewer.
