# Part two: eight features, used by a newcomer (leash 2.8.0)

A first program with all of it: `F-claims/main.leash` (a claims desk: `spawn`, `wait until !….alive`, `budget`, `explore: 3 at least 1`, `draft`, memory, notes, lock, a payment that happens once); 3 tests, `--crash` and `--orders` pass. Served for real against stand-ins (`lib/letters.py`, `lib/bank.py`): the server was killed (`kill -9`) five times, in the estimate's end, in the letters, in the payment; the same request was sent twice under one `Idempotency-Key`. One payment (three posts under one key), notes and memory written once, one run.

## F7 `draft:` in an `ask`
Tried (`F7-draft/main.leash` 9 tests, 4 of them fail to show what does not hold; `F7-draft/cli/`; served on a port; `F7-draft/refused_then_wrong.py`):
- held: `provide` alone takes the draft; a field over HTTP and on the command line; `null` takes an optional field out; an unknown field refused with the list of fields; refused by `ensure`, the next answer starts from what was written; half an answer (`draft`), `claim`, `pass` to another role, `release fresh`; server killed between half an answer and the answer; two that correct one remembered record at once: the second run fails, nothing is overwritten.
- did not hold: **BUG** after an `ensure` refused an answer, a wrong answer to the question asked again (a text for a number, an unknown field, a list for a record) is told `409 question 1.2 was already answered provide by clerk`, though the question is open (`n: 1`) and a right answer is taken; before the refusal the same body gets `400 the question wants Customer: …`. `F7-draft/refused_then_wrong.py`.
- not said by the book: only the outermost fields are kept. `{"address":{"zip":"999"}}` against a draft with a whole address is `Customer.address: Address has no street`: a record in a record, and a map, is given whole. The book says "A record is corrected field by field; a list, a text or a number is the draft's or a new one" and says nothing of a record inside.
- half an answer is not looked at when it is kept: `draft {"address":{"zip":"999"}}` is `recorded`, and then every answer that does not repeat the address whole fails on it.
- Listing 12-5c writes every field back, so two people who correct *different* fields collide and the second correction's run fails ("neither is lost" in the book: the second is, but for the journal).

## F4 `budget { cost: … }`
Tried: `F4-budget/main.leash` (9 tests), `more/`, `noprice/`, `race/`, real runs against `lib/letters.py` (0.002 USD a turn).
- held: a turn is begun only below the limit (exactly at it: no more); a hair under goes on; zero, less than nothing, another currency, no `price`: refused with what is wrong; a refused attempt's turn counts; candidates count; a `try` or a candidate's `skip` does not set it aside, its own or a nested one's (`more/`); a spawned run has its own; each run of the workflow has it anew; four side by side went to 0.016 of 0.01 USD, as the book says.
- did not hold: only turns that came back are counted. Killed (`kill -9`) three times, a run limited to 0.01 USD asked the model 10 times (0.020 USD at the stand-in) and counted 6 (`F4-budget/runs/k.jsonl`; 4 `task.attempt_interrupted`). The book: "A `budget` holds across pauses and crashes, since what a run spent is counted from its journal" (ch15-01-runs.md:323). The same with ways of a `race` that lose: 4 turns asked, 1 counted, limit 0.003 USD never reached (`F4-budget/race/r.jsonl`). ch09-02 says nothing of either.
- message: `most=0.007 USD` for a `Money` input: "expected an amount of money, as {"money": "18.50", "currency": "EUR"}, got "0.007 USD"": not that USD ends at the cent. So a limit finer than a cent cannot be an input (the book says so in half a sentence).
- noticed by the way: a task whose result is a text equal to the result's name is refused, "`x` is its own name ("x"), not a result: write the result itself"; the book does not say so.

## F5 `explore: N at least M`
Tried: `F5-explore/main.leash` (8 tests, also with `--crash` and `--orders`: all hold), `b/` for the bounds, real runs (killed twice: only the turns under way were asked again; model down).
- held: the pick is among those that passed, a number outside them is refused and asked again; one left: no pick; fewer than M: one notice, `skip` goes on; a candidate whose model is down counts as dropped; its own retries; M of 0 or above N and N outside 2..8 are refused with what is allowed; the budget ends the run and is not a candidate less.
- did not hold / not said: if the *picker* fails (its model is down, or hands in no number three times), the task fails and with `skip` the result is `none`, though enough candidates passed (test "the picker fails, two good lines are there"; it happened by itself in the first real run of `F-claims`). The page speaks only of candidates that fail.
- the book says `line_dropped` holds "the number and the reason of each", not how they are read: it is a tuple, `.0` and `.1` (the compiler's message says so).

## F6 `wait until !w.status(id).alive`
Tried: `F6-wait/main.leash` (5 tests, `--crash` 220 kills, `--orders`), real runs with two servers on one folder (ports 30526, 30527) and with `leash run` alone.
- held: done, failed, cancelled (over HTTP), never there (`none`, at once), by `one per` value and by the id of `spawn`; three waited for in a `for … parallel`; server killed while both slept, begun again: right; the run on one server, the waiter on the other: woken within a second; the server of the job killed for good: the other took the job up within half a minute, as the book says, and the waiter went on; a new run of the same `one per` begun at once: both waiters had gone on with the right one; without a server the two go on by themselves.
- did not hold: nothing found.
- test only: `cancel as owner` cannot stop a run in the middle of a `wait 99s` (a test lets the time of a `wait` pass at once): it needs a question to stand at. The message says so.

## F1 `leash test --crash`
Tried: `F1-crash/main.leash` (a memory, notes, a list note, a queue, a signal, a question, a loop of notices, a `try`, a wait, a spawn, SQL that writes, in one run), `F1-crash/once/`, `F1-crash/weak/`, and every other program here (F-claims 240 kills, F5 548, F6 220, F4 216).
- held: found the one real fault I built in: SQL declared `acts` writes the row twice (`the rows are [{"n":2}]`, killed before `tool.returned`); with `once` it does not. All the rest came out once.
- limit, not said: the second sending always gets the first one's answer. A service that refuses it ("409 already paid"), the very case the page tells the reader to go and ask about, cannot be written in the test: `tool pay returns "ok" then fails "409 already paid"` is refused first "with no crash", since nobody asks twice (`F1-crash/weak/main.leash`).

## F2 `leash test --orders`
Tried: `F2-orders/main.leash` (lost updates in a memory, in a database, in a begun run), `parallel/`, `groups/`, `start/`, `loop2/`, `each/`, `queue/`, `locks/`.
- held: loops, `start … await`, `parallel { } and { }`, candidates, loops in a begun run: the lost update is found, with the line; two locks the other way round are refused by the compiler already.
- did not hold: **BUG** the branches of a `parallel` that have *names* are never turned round. `F2-orders/parallel/main.leash` is the book's own hotel (Listing 14-7d) with `parallel ana { … } and bo { … }`: `ok  one room, two guests  (nothing side by side)`, though `leash run` gives the room to both, three times of three. Without the names (`F2-orders/groups/main.leash`, the only difference) the same test fails in 3 of 11 orders. Appendix 4 says "what is side by side (the branches of a `parallel`, the items of a loop)"; the list "What it does not turn around" does not name them.

## F3 `run begun`, `run above`
Tried: `F3-begun/main.leash` (3 of its 8 tests fail to show limits), `cancelled/`, `later/`, `time/`; `--crash` on them all.
- held: which of several, by input, in any order; the same twice; a chain to its end, one too many refused; a run begun by a signal, by `begin again`; one clock for all of them (`later 3h` in the job lets the boss's 2h run out); a signal said while the other slept; a run stopped while it stands at its question is `cancelled` when gone back to.
- did not hold: **BUG** a run that is cancelled before the test has played it is played all the same, to its end: `spawn job(…) -> j  cancel job(j) "no need"`, then `run begun job`, `answer ok with approve`, `expect result == "sent"`, `expect called send 1 times`: `ok` (`F3-begun/cancelled/main.leash`, "and yet it is played to its end"). Served for real, the job is `cancelled` and nothing is sent. Once `run begun` has played it a first time, it is right (`later/`).
- limits: a run that sleeps an hour or less goes on at once, so what it began cannot be played during that hour: `spawn job  wait 1h  job.status(j)` always reads `running` in such a test (`given job(…) done after 5m` is the other way, and then the job is not played). After `cancel … -> stopped`, `job.status(j)` says `cancelled` in the test and said `starting`, alive, in the real run.
- message: `expect cancelled job "no need"`: "a test takes `run`, `fork`, … found `job`"; it wants the id, `cancelled job("…")`, and the id a `spawn` gave is not known in a test.

## F7, more (the page, half an answer, twice)
- **BUG** on the page (`page: yes`, tried in a headless browser) an empty list or an empty text cannot be sent: the box is `required` ("Please fill out this field."), though `[]` and `""` are valid and `provide` alone takes them in a test, over HTTP and on the command line. So the last tag cannot be taken out (`F7-draft/page/drive2.js`), and a draft that is right with `tags: []`, `ps: ""` cannot be accepted as it is (`F7-draft/page2/main.leash`, `drive.js`): Send does nothing but point at the box.
- held on the page: all boxes filled with the draft (enum, money, map as JSON, records in a record, a list of records); refused by `ensure`: asked again with what was written, also after loading the page anew; an emptied optional box is `none`.
- half an answer kept twice: the second `draft` takes the place of the first (`{"name":"Half"}`, then `{"phone":"5"}`: the name is gone), while an answer after a refusal, or after a draft, is laid over what was there. Not said.
- held: the same answer sent twice: `"again": true`; another: 409; two people at one moment: one is taken, the other told by whom; a server killed after a half answer: it is there; a terminal: Enter alone takes the draft; an answer made of an untrusted draft stays untrusted (`F7-draft/trust/`).

## F8 the first page opened: enough by itself?
- F1 yes (ch14-01, "Killed at every line"). F2 yes, but its list of what is not turned round is short of the named branches. F3 yes.
- F4 yes (ch09-02); that crashes and stopped turns are not counted is nowhere, and ch15-01 says the contrary.
- F5 nearly (ch06-01): how to read `line_dropped`, and what a failed picker does, are missing.
- F6 yes (ch11-02), the best of them: program, three tests, what `alive` means, what happens with no server.
- F7 no: ch09-01 has the command line and the test; the body of the HTTP answer is in ch15-02, half answers and `pass` in ch11-08, the memory in ch12-01 (linked). That a record inside a record is given whole stands on none of the four.
