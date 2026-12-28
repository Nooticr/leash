# Ratings, round 25

The reader's report as it gave it, but for its first three paragraphs, which say that it was asked to stop early and where on the machine its files stood. `leash` is the compiler of that day, `W` its folder. Book paths are under `docs/src/`.
A program named here stands in `patterns/` or `features/` if it passes today. The others show a refusal or a fault of their own expectation, have no test, or are scripts for its stand-in service, and are left out. So are `dead1`, `d1`, `d2` and `e3`, which the compiler refuses now.

**Where I left the rules**
- Two of my greps over `*.md` printed two lines of `appendix-07-patterns.md` before I had rated. They were line 74 (pattern 15) and line 184 (idempotency). Neither is about pattern 25, and I read nothing else there.
- Early on I ran light `leash test`s beside a real campaign. Once I had two servers on one port, and I threw that attempt (`runsB_k`) away.
- All my processes are stopped.

---

## Part 1. Cancel Region: `+`

A region is denoted by naming its steps in one `stop a, b, c`. The steps may be of different kinds and stand anywhere in the lines of work beside the canceller. The rest goes on.

**Programs that show it** (each passes `leash test`; all the variants also pass `--crash`, which I did not run on `r1`):

| Program | What it cancels |
|---|---|
| `W/r1` | One `stop` of seven steps: a question, a service call and an agent's task in sequence and in an `if`; two steps in a `for`; one in a way of a `race`; one in a nested `parallel` in a `for … parallel`. Cancelled at three moments. |
| `W/variants/v1`, `v8` | Canceller in a nested `parallel`, and in a way of a `race`; region both beside it and further out |
| `W/variants/v2` | Canceller in a `once` block |
| `W/variants/v7` | `repeat`, `hold`, `try`, `match` |
| `W/variants/v11` | Canceller inside the region (`stop a, other, tell`, said by one `a` of a parallel loop), with a second line of work |
| `W/variants/v12` | An unnamed `wait` (as `parallel pause {…}`), a `run`, a step not yet begun |
| `W/variants/v13`, `v14` | An `Approval`, a block with a note, an agent's task two levels down |

**What I weighed and did not count against it**
- Whoever reads a stopped step must say what stands for `none` (`exam ?? "…"`). That is data, not control flow.
- A step later in the canceller's own line is refused and must go in an `if`. It cannot be under way when the canceller completes, so nothing is there to withdraw.
- `stop` is refused in a loop with `trip`.
- The book says a step inside a `run` cannot be named. I did not test that refusal.
- A stopped step stays off until the block ends, even in later rounds.

**Limits of the evidence**
- Agent's tasks and questions to people were cancelled only in scripted tests. In real runs I cancelled only service calls, waits, `run`s, loops and queue work.
- Faults 1 and 2 below touch this pattern: two cancellers that name each other, and a region that is a loop with `once`.

---

## Part 2. Faults, most serious first

### 1. Two branches that stop each other can both be stopped, and the stopped one still sends its order
**Sure.** It happens only in real runs, when both come due together.

- **Smallest program:** `W/mutual` (two branches: `wait 300ms`, `stop` the other, go on). With a service: `W/mutual2` (two suppliers confirm; each lets the other off, then orders).
- **Commands:** `leash run W/mutual --as owner --journal J --quiet yes`; `python3 W/srv/m2.py 100 1`.

| Program | Both stopped | Runs |
|---|---|---|
| `mutual` | 3 | 160 |
| `mutual2` (both answers after 0.1 s) | 8 | 100 |
| `realD`, with `kill -9` | 9 | 60 |
| `realD`, with `leash cancel` | 1 | 40 (18 ran to the end) |
| `realD`, with both | 1 | 60 (10 ran to the end) |
| `realD`, plain | 0 | 20 |

- Killing is not the cause. Three of the bad `realD` runs had no kill, and in the journal I read the kill came afterwards.
- In all 8 bad runs of `mutual2` one order was placed and the result was `-|-`, so the program believes nobody has the order.
- **Journal of `W/runs/D_k/k2/j.jsonl`:** #59 `b` is stopped by `a`; #60 `b`, already stopped, stops `a`; #61 `a`, already stopped, calls `s.make`.
- **Book:** `ch11-05-side-by-side.md:311`, "It begins nothing new." Both #60 and #61 break it. The book never says what two branches that stop each other do.
- `leash test`, `--orders` and `--crash` say `ok` for `mutual`. `check` and `analyze` say nothing.

### 2. The `once N` block is silently dropped when its loop is named in a `stop`, even if that `stop` is never reached
**Sure.** It happened every time.

- **Smallest program:** `W/once_lost`. Also `W/variants/p5`, `p7`, `u5b`.
- **Commands:** `leash test W/once_lost`; `leash run W/once_lost --as owner --journal J --view lines` (1 real run, same result).
- **What happened:** three items yield, `once 2` is never played, and the run ends `done`. The journal says `branch 2 is left out: 0 of the 2 items it waits for came in`, though three had. `leash audit` says `6 of 6 planned step(s) played`.
- **Controls that work:** no `stop` (`p8`), stopping the branch around the loop (`p9`, `p10`), stopping a step in the loop (`p11`).
- **Book:** `ch11-05-side-by-side.md:792`, and line 319, which offers stopping a whole loop.
- I put `first`, `isolated`, `break`, `repeat`, `race`, `hold`, `if`, `match` and a queue loop through the same comparison. Only `once` broke. My `try` version did not compile, so it is untested.

### 3. An `undo` can deadlock on locks, which the book says the compiler rules out
**Sure.**

- **Smallest program:** `W/dead1`. `la` is declared before `lb`. One workflow holds `lb`, and its `undo` inside that block takes `la`. The other holds `la` and takes `lb`.
- **Commands:** `leash check W/dead1` and `analyze` say ok. `leash test W/dead1` fails: result `" 2"`, both items failed after the hour. In the real run (1 of 1), `leash locks W/dead1 --runs W/runs/dead1` shows each lock held by the run and waited for by the same run. I cut it off at 20 s.
- **Consequence:** neither side gets on until the one-hour limit. I infer that the `undo` is then not played and what it guards is left standing. I saw both items fail, but did not check the `undo` itself.
- The check exists but does not look inside an `undo`. `W/variants/d2` (a `run` under the `hold`, with the `undo` in the callee) is refused with a good message. `d1` (written directly) and `e3` (an `undo` that `run`s a workflow taking the lock) are accepted.
- **Book:** `ch12-04-locks.md:298-299`, "The compiler rules it out for every lock". Line 105 says the `undo` is played before the lock is let go.

### 4. `stop <call>` leaves the work standing when its `undo` is written ahead of the call
**Sure of the behaviour.** Whether you call it a fault or a gap is yours to say.

- **Program:** `W/variants/u4`; `leash test W/variants/u4` fails every time.
- **What happened:** `undo { … }`, then `call act(…) -> b`, and `stop b` while the call is out. The call is done, `b` is `none`, the run ends `done`, and the `undo` is never played.
- `check` and `analyze` say nothing.
- **Book:** `ch10-03-undo.md:88` tells you to write it ahead. `ch11-05-side-by-side.md:395` covers only an `undo` right after a step. Following the first with a `stop` by name loses the booking.
- **The same gap for tasks:** `W/variants/u3b`. An agent calls an acting tool, its task is stopped by name, and the `undo` right after the task is not played. Line 395 says "where the step was done, and not where it never began". This step began, acted and was not done.
- Wrapping both in `parallel x { … }` and stopping `x` should cover it. The compiler should say so. I wrote that program (`W/realE`) but did not run it.

### 5. After a crash, a stopped call to a tool that is not `once` is left standing
**Sure.** It is partly documented.

- **Program:** `W/realA`; `python3 W/srv/a.py 40 k`.
- **What happened:** 8 of 40 killed runs left a call standing whose `undo` was not played. With kill and cancel together, at least 4 of 60 did (I did not collect the final count). The owner is told "nobody knows whether it was done, and no `undo` after it is played".
- With `once` on the tools (`W/realB`), 0 of 120 runs were bad.
- **Book:** `ch15-01-runs.md:373` says this of `leash cancel` only. `ch11-05-side-by-side.md:314` ("is waited for") and `ch10-03-undo.md:70` and `:319` ("each once, a crash included") promise more and do not mention `once`.
- In the same resumed run, calls that were *not* stopped were sent again under their key without being `once`. So the engine could ask here too.

### 6. A signal is lost if the work given up had only made a call that reads
**Sure of the behaviour.** The book contradicts itself.

- **Program:** `W/variants/sr`; `leash test` gives `lost`, not `one`. In real runs of the first form of `W/realD`, every run where the branch was stopped before using the signal lost it: 5 of 10 runs.
- **Book:** `ch11-05-side-by-side.md:983` says "called a tool" is a use. Line 986 says "what the program only reads" is not.

---

## Part 3. The words

1. **`ch11-05:983/986`**, as in fault 6. It should say whether a `get` or a `reads` tool is a use.
2. **`ch11-05:308-326`** should say what happens when two branches stop each other.
3. **`ch10-03-undo.md:309-310`**: "puts right what it did … in its last step too". `W/variants/u7` shows otherwise when the caller has an `undo` after the `run`. A workflow stopped in its last call is let come to its end, and the *caller's* `undo` is played, not its own. Without the caller's `undo` (`u7b`), its own are played. The work is undone either way, but the sentence is wrong for the first case.
4. **The error for a wait with no `timeout` points at the wrong place.** In `and { wait for signal go -> g  stop x, y }` the caret stood under `stop`. As the first step of a branch, it stood under `parallel`. It should stand under the `wait`. (These were the first forms of `v6` and `v1`, since overwritten.)
5. **`while` may name only branches written above it.** The compiler says so well, but neither `ch11-05:323` nor `appendix-01-reference.md:5298` does. Line 5286 says it for `after`.
6. **"workflow `main` has two steps named `booked`"**: two `ask`s in two ways of a `race` may not share a name, while two `call`s may (Listing 10-33). The message should say why, and the book should have the rule.
7. **`leash test --orders` prints `ok … (played as written …)`** for a program with a `stop`. The book explains it (`ch14-01-tests.md:1538-1546`), but `ok` reads as a pass. It should say "not tried in other orders". That is exactly where fault 1 hides.
8. **`branch 2 is left out: 0 of the 2 items … came in`** (fault 2) is false, and `leash audit` repeats the good news.
9. **`leash cancel` right after a crash:** `leash run` on the same journal then said "this run is being played by another process" and exited 1, in 3 runs. I believe that other process was `leash cancel` itself, finishing the run, but I did not check the id. If so, `ch15-01` should say that `cancel` plays the run when nobody else does.

---

## What held

**Real runs against the slow server.** `kill -9` came 1 to 3 times a run; `leash cancel` came from another process.

| Program | What is in it | Plain | Kill | Cancel | Both | Bad |
|---|---|---|---|---|---|---|
| `realA` | `stop` of runs and of a loop's step | 15 | fault 5 | 40 | fault 5 | 0 in the plain and cancelled runs |
| `realB` | the same, tools `once` | – | 60 | – | 60 | 0 |
| `realC` | `race` of runs with branches, `first 2` of 4, a failing branch in a `try`, `return` from a branch, `on cancel`, `on finalize` | 25 | 50 | 50 | 50 | 0 |
| `realD` | two locks, notes put back by `undo`, a queue, two signals, four stops | 20 | 60 | 40 | 60 | only fault 1 |
| `realF` | `first 1`, isolated `race` and loop, `once`, `return` out of a race in a loop in a `hold`, equal delays | 14 | – | – | – | 0 |

Apart from the faults above, no effect in these runs was done or undone twice, and none was left standing. In `realD` no lock, queue item, note or signal was lost.

**Tests, plain and with `--crash`** (under `W/variants` unless noted):
- **Locks:** let go after the `undo`; a waiter stopped; an `undo` waiting for the canceller's lock; the same lock taken in an `undo` (`k1`–`k3`, `d3`, `d4`, `e1`, `e2`, `e4`, `e5`).
- **Signals given back** after `stop`, `first`, `return`, a failure and `try within` (`s1`, `s2`, `s4`–`s6`).
- **Undos:** a way that won an inner race and lost the outer one (`u1`); ten kinds of block, when stopped, failed or cancelled (`u2`); a stop while a `try` is undoing (`u6`); loops in loops with `first`, `try within`, `race` and `return` (`u8`).
- **`while` chains, `after` and `after 2 of`** with stopped branches (`w2`, `w4`, `w6`).
- **Loops in loops:** `stop` reaches the right level (`n1`, `n2`).
- **`so_far` of a stopped task** (`w_sofar`, `w_sofar2`; plain only).

---

## What I meant to do and did not

- **`realF` with failures, kills and cancels.** I stopped it. Its two "HANG" lines are my own 60 s limit against a service I had set to answer 503 every time. I looked at one of the two and the run was still making its retries. They are not evidence of a fault.
- **`W/realE`:** an agent's task stopped for real, through a fake model on 127.0.0.1. It passes `check` and was never run.
- **`W/ties`:** twelve workflows in which everything falls due at the same moment (two `return`s, a `return` and a failure, a ring of three stops, `first`/`once`/`race` ties, a `try within` ending as its steps do). Passes `check`, never run. Since fault 1 is a tie, I would run this first: `python3 W/srv/ties.py 40 t1,t2,…`.
- **`W/variants/src/x1, x2, x4, x5, x6, x14, x16`**, written and never run: a `once` block that stops its own loop, stops in isolated loops and queue loops, a stopped workflow with stops of its own, `return` and `fail` from a `once` block, an `undo` that fails in a stopped branch, nested `on cancel` with a handler.
- **Not begun:** questions answered in real runs, `leash emit` from outside, `for … and each signal` under a `stop`, `spawn`, `follow`.
