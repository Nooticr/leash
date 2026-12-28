# Ratings, round 24

The reader's report as it gave it, but for its first two paragraphs, which say where on the machine its files stood. `L` is the compiler of that day. Book paths are under `docs/src/`.
A program named here stands in `patterns/` or `features/` if it passes today. The others show a refusal, a fault of their own expectation, or need the stand-in service, and are left out.

# Part 1: Cancel Region is `+/-`

**The sentence not met:** "a region of tasks, *wherever they stand in the process*, can be denoted … that task may itself lie in the region".

`stop` only reaches work in *another branch of a `parallel`* around it. Anything else needs the model changed.

**What works fully** (plain, `--crash`, `--orders`):
- `r1_region`: a task, a call and a question, in a sequence, in a loop plus `if`, and in a nested parallel, across three lines of work.
- `r3d_deep`: steps inside `match`, `try`, `hold`, `repeat` and `race`, plus a wait for a signal (plain and `--crash` only).
- `r5_two_cancellers`: overlapping regions.
- `i1_stop_blocks`: a whole `try`, `for`, `race`, `hold`, `repeat` or `run`, stopped by its name.

**What the compiler refuses, or what cannot be said:**

| Program | Region that cannot be denoted | What you must change |
|---|---|---|
| `r3b_after_in_line`, `r2e_selfregion` | Tasks in the canceller's own line, after it. The canceller's own branch. | Put them in an `if`. The error itself says "what comes after it is left out with an `if`". That is a bypass (`r7_workarounds`). |
| `r3a_race_way` | A task in another way of the same `race` | Rewrite the race as a `parallel` |
| `r2c_items` | A step of the items of a `for … parallel`, from inside one of its items | Restructure |
| `r2b_nested_wf` | One task inside a workflow begun with `run` | Only the whole `run` can be stopped |
| `r2a_unnamed_wait` | A timer (`wait`) in the middle of a sequence. It has no name, and `parallel pause { wait 3d }` is refused ("has one branch"). | Wrap it in a named `try` |
| `r6_later_rounds` | Only the round under way of a loop. The step stays off for all later rounds (documented, `ch11-05-side-by-side.md:391`). | Move the `parallel` into the loop |

If the canceller stands in its own branch and the region is in the other branches, it is a genuine `+`. `appendix-07-patterns.md:107` says a plain "yes" and should name these limits.

# Part 2: faults, most serious first

**1. `on error` is played for a workflow that was stopped, each time its run is taken up again. No crash is needed.** Sure.
- **Smallest:** `k5_no_crash_parked`. A `parallel` in a `try`: one branch runs `job`, the other fails; then an `ask`.
- **Command:** `L test k5_no_crash_parked --holes off` fails plainly. For real: `L run k5_no_crash_parked --as owner --view lines --journal J` twice. The first play records `workflow.cancelled` for `job`. The second adds `workflow.failed` and "job failed: no". `status` then shows `job` as failed.
- **Consequence:** with `on error { emit alarm(…) }`, a false signal goes out and begins a run (`k4_error_after_crash_min`, `--crash`).
- **Where:** a sibling's failure ends the workflow, and a `try`, or a `run … { on fail { skip } }`, handles it. `k3_hooks_matrix --crash`: 5 of 14 ways fail (parallel + `fail`, parallel + failed call, parallel `for`, `trip`, nested `trip`). `stop`, `while`, `race`, `first`, `once`, `within` and `return` hold.
- **Real `kill -9`:** `k2_trip_min`, and 12 of 15 stress runs.
- **Second face, `real11`:** `leash cancel` with a call out, process killed, resumed. The journal has both `workflow.cancelled` and `workflow.failed`, and `on cancel`, `on finalize` and `on error` all play. `leash test --crash` does not show this one (`m1_cancel_doubt`).
- **Book:** `ch10-01-on-fail.md:1182-1183`, "`on error` does not, since a run that was stopped did not fail".

**2. When `try within` (or `run … { within: }`) runs out, the `undo`s of the workflows it ends are cut by the same expired deadline.** Sure.
- **Smallest:** `l1_within_undo`. `L test l1_within_undo --holes off`: an undo whose call takes 1s is never finished.
- **For real:** `real10 how=nested` and `how=run`. `free` is sent, dropped after about 0.25s, and not sent again. `undo.failed`: "it was not done within 2s, and it was not waited for any longer". The server answers 503 the first time, so the booking stands.
- **Contrast:** the same undo in a `race`, or written directly in the `try` (`how=race`, `how=direct`), waits, resends after the 503, and succeeds.
- The owner is told, but the undo should have worked.
- **Book:** `ch10-01-on-fail.md:871`, "the room is let go by its `undo`".

**3. A signal is lost when the work that took it is given up, unless it was taken by a `wait` or `listen` of the way itself.** Sure of the behaviour. For `race` it contradicts the book.
- **Smallest:** `b6_signal_nested_min`. A losing way runs a workflow that waits for the signal; the next wait gets nothing.
- **Matrix:** `d4_signal_matrix` (10 places × 4 ways to end), 16 of 40 lost. That is everything taken inside a `run`, everything taken by `for … and each signal`, and everything where a sibling *fails*.
- **Also lost:** `try … retry` does not see the signal again (`b6b_signal_try_retry`). It is also lost as soon as the way did anything after hearing it, even a `say` (`real7c` test "say"; `real7` for real). The journal says "a signal one had *only heard* is given back"; the book never mentions that condition.
- **Book:** `ch11-05-side-by-side.md:900-901`, "A signal that a way took before it lost is given back, for the next wait."

**4. A call is out, its work is ended, and the process dies: the `undo` is never played and nobody is told.** Sure.
- **Smallest:** `b3_inflight_nested --crash`. `stop`, `race`, `return`, `first` and `cancel` fail; a sibling's failure holds.
- **For real:** `real1` (killed at 4s, resumed with `end_bad=true`) and `real11`. The server had the booking.
- On resume the call is neither sent again under its key, as it is when nothing was stopped, nor undone. The journal gets `"doubt": true` ("nobody knows whether it was done"). The run can end `done` with no notice.
- An `undo` written *ahead* of the call holds (`b4_ahead`).
- **Book:** `ch11-05-side-by-side.md:312` ("is waited for"), `ch15-01-runs.md:372` ("let finish"), `ch10-03-undo.md:70`. The doubtful case is described nowhere. At the least the owner must be told.

**5. An `undo` written directly in a branch that `stop` or `while` ends is silently skipped if the workflow then ends well.** Sure of the behaviour; I hold it to be a fault.
- **Smallest:** `c2_stop_undo` (tests "stop" and "while"): "freed" is never said, and the note stays at 1. `b1_undo_in_branch` shows it with a call.
- **Same for a stopped call that went through:** `b2_undo_after_stopped_step`, and `real1` for real. The name is `none`, the booking exists, `undo.ready` is on record, and nothing plays it.
- The compiler refuses exactly this in a way of a `race` (`c1_race_undo`), with `first`, and in a `parallel` left by `return`: "steps it gives up on are not undone one by one. Put them in a workflow of their own". It lets it pass for `stop` and `while`, and `analyze` says nothing.
- **Book:** `ch11-05-side-by-side.md:307` ("wound up as a run that is cancelled is") and `:393` ("it is played where the step was done").

**6. A bare `undo` of a note that a lock guards is played after the lock is let go.** Sure.
- **Smallest:** `e1_guard_undo --orders`.
- **For real:** `e2_guard_undo_real`. Ana's card fails, `lock.released`, her undo begins, Bo takes the lock and reads 0 rooms, then the room is put back. Result: "no room for bo", with one room free.
- The same undo written out, `undo { note hotel.rooms += 1 }`, is refused for lack of the lock. The bare form is not.
- **Book:** `ch12-04-locks.md:252`, "To change it takes the lock alone". The exceptions at `:256` do not list `undo`.

**7. After a stop, an `undo` that would have to park is given up at once, with a false reason.** Sure.
- **`real2b`:** the undo needs a lock that another branch of the same run holds through an `ask`.
- **`b11_undo_retry`:** the undo's call has `retry 3 backoff 2h`. It is tried once under `stop`, `race`, `within` and `cancel`, and retried when the workflow failed by itself.
- **Reason given:** "it waits for an answer, and the run was told to stop". It waits for a lock or for time, and in the `stop`, `race` and `within` cases nobody told the run to stop.
- When *another run* holds the lock, the undo does wait (`real3`).
- **Book:** `ch10-03-undo.md:218` allows a call "with its own `on fail`"; `ch12-04-locks.md:117,123` says branches exclude each other "as two runs do", and a hold waits an hour. The compiler should refuse such an undo, or the engine should wait.

**8. `leash test` hangs on an undo whose call `takes` time, after a `stop` or a `race`.** Sure; the harness only.
- **Smallest:** `b10_slow_undo_min`: "the run is waiting", whatever `later` says, and with no reason. The same thing for real is fine (`real4`).
- **Book:** `ch14-01-tests.md:561`, such a test "says for what".

**Smaller, documented or by design**
- `try within` gives up a call in flight, so an `undo` *after* that call never plays (`b3_inflight_nested` "within"). `ch10-01-on-fail.md:877` says so, but the compiler gives no warning.
- A queue item taken by a stopped branch stays "taken" until the whole run ends (`n1_retry_stop_spawn`). `ch11-05` does not say so.

# Part 3: the words

- **`stop` and names.** `ch11-05-side-by-side.md:331` and `appendix-01-reference.md:5293` say `stop` takes "the name of what a step gives". For a task it takes the task's own name. The compiler says this well; the book does not.
- **A named `if`.** It cannot be stopped (`e = if … { yield … }`, then `stop e`). The message claims "another step that of what it gives". It should name what can be stopped.
- **`let x = try { … }`.** The message is "expected a step … found `{`". `let` works before `for` and `hold`. It should say: write `x = try { … }`, without `let`.
- **"The race is over".** This is the `failure_reason` given to `on cancel` and `undo` when a `try within`, a `run within` or a `first N` ends the work. There is no race in the program. It should say "it was not done within 2s" or "enough have come".
- **`--orders`** prints "ok … (nothing side by side)" for programs full of branches, if one has a `stop`. `ch14-01-tests.md:1542` explains why, but the output reads as if there were nothing to try. It should say "not turned around: it has a `stop`".
- **A guarded note in an `undo` inside a `hold`.** The message is "change it inside `hold desk { … }`", and it *is* inside. It should say that an `undo` is played after the lock is let go, so it takes the lock itself.
- **`ch10-03-undo.md:250`** lists `race` and `first` as places where `undo` is refused. The compiler also refuses it in a `parallel` that a branch leaves with `return`.
- **`ch11-05-side-by-side.md:393`**, "it is played where the step was done", reads as "played at the stop". It is only written down there.
- **`after 2 of`.** The book does not say what happens when too few can still end. The branch is silently left out (`g2_after2`).
- **`ch14-01-tests.md:629`**, "A call made again because it failed is one", can be read either way. The test's own message is clear: "a call made again after it failed is one call".

# What held

- **Plain, `--crash`, and `--orders` where it turns anything around:**
  - nested stops and a branch `after` a stopped one (`b8`, whose slow-undo test hangs by fault 8)
  - `trip`, and an isolated loop, with a lock, a note and an undo (`d1`)
  - `first`, `once`, a failing `once`, and a stopped loop with `once` (`d2`)
  - loops of loops ended by `first`, a failure, and a stop in each round (`f1`; its "return" test fails on my own expectation, because the result is worked out before the others are undone)
  - `after`, `after 2 of`, and `while` on `while` (`g1`)
  - `together`, a queue, a note and a retry, under `stop` and `cancel` (`h1`)
  - stopped holders and waiters of a lock (`b7`)
  - a region for one item of a loop (`r4b`)
- **Real, `real9`:** 15 runs, about 145 `kill -9` at random moments. Every booking was made under one key and freed under one key, the note was back at 0, the lock was free, and nothing hung. Only fault 1 appeared.
- **Real cancel:** 14 more runs of `real9` told to stop by two `leash cancel` at once, 8 of them also killed. All ended `cancelled`, with everything sent back once.
- **`real8`:** a parked run, its canceller killed in the middle of the undo, then cancelled again. The undos were finished in order, innermost first, each once.
- **`real4`:** killed twice inside undos. Resent under the same key, done once.
