# Reader r3: the Amazon States Language, S1 to S31

Compiler: leash 2.8.0 (66fb2b7f0). Stand-in: `stub.py` on 127.0.0.1:23200. "Real" = `leash run` against it.

## S1 A machine: comment, version, StartAt, TimeoutSeconds — `+`
Asks: a comment (machine and states), a language version, a named start, a timeout of the whole that fails the machine with a name (States.Timeout).
File: `01-machine.leash` (tests "hello", "longer than its time", "begins where it says"); `try-slow.leash` real.
Decided: `///` and `//`; `program { leash: "2.0" version }`; `stages from second`; `try within 5s { … } on fail { abort }` round the whole. Real: given up after 2.0 s, the run fails, code `timed_out`.
Also with `stages` going round inside it (`try-06.leash stages_in_within`, real).

## S2 Transitions — `+`
Asks: next by exact name, several ways into one, several terminal states, back-loops, names unique.
File: `02-transitions.leash` (4 tests; `try-02b.leash`: no `go to` out of a loop), `try-02bad.leash` (a name in the wrong case and a stage nobody goes to are refused by the compiler).
Trap: `if done { yield "x" }  go to b` does not end the stages: the `yield` is dropped without a word from `check` or `analyze` (`try-02c.leash`, FAILS on purpose).

## S3 Timestamps — `+`
Asks: RFC 3339, uppercase T, uppercase Z when there is no offset.
File: `03-timestamps.leash` (5 tests). `.is_moment` itself is laxer (takes `t`, `z` and a space); a type with one `require … matches` says the page's rule, and refuses at the door.

## S4 Data — `+/-`
Asks: JSON input ({} when none), output of a state to the next, any JSON text as output (number, text, boolean); the add example; numbers as in JavaScript (doubles).
File: `04-data.leash` (4 tests, real: 7), `try-num.leash`, `try-num2.leash`.
Decided: all but numbers. "Numbers in JSON generally conform to JavaScript semantics, typically corresponding to double-precision": a double is carried through untouched inside a Json, but cannot be worked with: 1.5e300 or 1e16 → "is too large a Number"; 622.2269926397355 (the page's own, line 1000s) is refused as a constant ("a Number keeps 15 digits, and is under 1,000,000,000,000,000") and read as 622.226992639736 by `.number`.

## S5 Context object — `+`
Asks: a JSON object of what the run knows (contents not laid down by the page); its use in arguments and for items (index, value), entry time.
File: `05-context.leash` (test, real): `this_run()`, `started`, `now()`, `today`, `.enumerate`, `work(x).attempts`.

## S6 Variables — `+`
Asks: named values assigned as a state ends (also per choice rule and per catcher), read by any later state; what is read while assigning is the value at entry (x 42, newOrOld 5); own scope per branch and per item, inner reads outer; gone at the end.
File: `06-variables.leash` (2 tests: the page's two examples), `try-06.leash` (real: own variables per item assigned again and again by stage inputs; branches do not see each other's writes; two branches that write the same one: refused at run time), `try-06c.leash` (out of scope = refused by the compiler), S12 for the catchers.
Decided: `notes v per run { … }`. Several assigned at once with the old values = one record written in one `note`; as two `note`s the second sees the first (42 42). At most 64 KB a note (`try-06d.leash`). An inner scope may write an outer variable (the page forbids it).

## S7 Expressions — `+/-`
Asks: expressions in any field, whole or part of a value; own functions; what cannot be worked out (wrong type, not a value the field takes, nothing) fails with a name that can be retried and caught.
File: `07-expressions.leash` (6 tests, real: the page's example 76.25, 4).
Decided: `expression`, `wrong_type` as codes, `on fail when failure_code == "expression" { retry 2 skip }`. NOT met: "A JSONata expression may evaluate to a value the field will not accept […] In each case, the interpreter will throw States.QueryEvaluationError": where a setting is given a worked-out value it does not take, the failure has no code at all, so `on fail when failure_code == "expression"` does not see it (`try-15.leash a`: `within -3s`, `b`: `parallel -3`; `try-07b.leash w`: `wait until "nonsense"`). It can still be caught by an `on fail` with no name. A narrow gap: all the rest is there.
(`within -3s` also says "comes to 0s".)

## S8 Paths, reference paths, template — `+`
Asks: paths that give one or several nodes, slices, filters, odd names; a template with fields worked out; a path to nothing fails with a name.
File: `08-paths.leash` (4 tests, real). `.at`, `.get` (names with dots), `.jq`, `.jq_all`; a Json literal with values in it.

## S9 Input and output of a state — `+`
Asks: a part of the input as arguments; a selection of the result; the result put into the input at a place (over what is there, making the fields between, or dropped); a part as output; a place that cannot be = an error.
File: `09-input-output.leash` (7 tests, real: sum example). `.with("master.result.sum", 6)`.

## S10 Errors — `+`
Asks: free, case-sensitive names; by default the machine fails; names of the engine's own (Appendix A).
File: `10-errors.leash` (3 tests; ten ways of failing for real): `java.lang.Exception` and `ErrorA` as given; `timed_out`, `went_quiet`, `expression`, `wrong_type`, `unreachable`, `limit_reached`, `ensure_failed`; permissions = kind `auth`.

## S11 Retrying — `+`
Asks: lists of names per retrier, first wait, number (0 = never), growth (may be a fraction), longest wait, jitter, last one for all; own count of each over the whole state; also on a block and a map.
File: `11-retry.leash` (3 tests). Real gaps: scenario A, B, C, B = 1.0, 2.0, 5.0 s, then Z; ×1.5 up to 2 s = 1.0, 1.5, 2.0, 2.0; jitter = 1.09, 1.95, 1.33; all but one = no retry for that one, 1, 2, 4 s for others; a block of two branches played again as a whole; the scenario on a block (`try-11.leash`) = 1, 2, 5 s.

## S12 Fallback — `+`
Asks: catchers in order after the retriers, several names each, one for all; they are handed {Error, Cause}; put into the input at a place; variables per catcher; on a task, a block of branches, a map; where to go on by name.
File: `12-fallback.leash` (5 tests, 3 real runs: the page's example with java.lang.Exception → recovery with `error-info`, any other → end_machine with `critical`).
Decided: `on fail … { skip }`, then `match` on `work(out).failure?.code` with `go to`. Two steps where the page has one, but all of it is there. A failure in working out a call's own arguments is not the call's: `on fail { skip }` of the call does not catch it, a `try` round it does (`try-12.leash args`, `args2`).

## S13 Pass — `+`
Asks: input handed on, fixed data put in at a place or in a variable.
File: `13-pass.leash` (3 tests, real). The page's `622.2269926397355` has to be written as JSON in a text (`Json.from_json(r"""…""")`): see S4.

## S14 Task — `+`
Asks: a piece of work named by an address, its arguments, its output, a comment.
File: `01-machine.leash`, `15-task.leash`, real: `api { url … tool hello(who) post "/hello" "HelloWorld" }`, `call hello(who: who)`.

## S15 Timeouts and heartbeats — `+`
Asks: a time for the whole attempt (60 s when unsaid), a shorter one between signs of life, both given or worked out; past either, a named failure, that can be retried and caught.
File: `15-task.leash` (3 tests; real: `within: timeout * 1s`, `quiet: heartbeat * 1s` against a service that says something every 0.6 s: done after 2.4 s; given up at 2.0 s `timed_out`; at 1 s of silence `went_quiet`; retried twice with the same Idempotency-Key).

## S16 Credentials of a task — `+`
Asks: an object, defined by the interpreter, that says as whom the piece of work is done.
File: `16-credentials.leash` (test; real with `--journal`: two branches, each asked with its own key, seen in stub.log as `Bearer role-one` / `Bearer role-two`, and swapped by a worked-out value). Not per call but per service (`key:`) or from `connect lambda with …` to the end of the block.
BUG found: `leash run` WITHOUT `--journal` fails at the first call: "a secret that this run was given is no longer kept: it is forgotten once the runs that were given it are over. Begin a run with it again" (`try-16.leash one first=@k1.txt`); with `--journal x.jsonl`, and under `leash serve` (tried on 23210), it works.

## S17 Choice — `+`
Asks: rules in order, the first that is true; next, assign and output for each; a default with its own; an error when none fits and there is no default.
File: `17-choice.leash` (7 tests, the page's DispatchEvent, real).
No rule that fits: the compiler demands the case (`try-17.leash`: "this `match` on a Color leaves out "blue""), and the program says the failure by its name.

## S18 Comparisons — `+`
Asks: and/or/not that stop early; texts =, <, <=, >, >= character by character; `*` patterns with escapes; numbers; booleans; timestamps; against a constant or another field; is null, is there, is a number, text, boolean, timestamp; wrong type = false.
File: `18-comparisons.leash` (5 tests, real for null against nothing).
Decided: `<` on texts is refused by the compiler (`try-18.leash`: "`<` puts numbers and amounts in order, not texts"), but the built-in jq has it (`v.jq(r"""type == "string" and . < $s""", s: s)`); null against not there: jq `has`, or `.keys.contains`; patterns as `.matches(r"^foo.*\.log$")`.

## S19 Wait — `+`
Asks: seconds, or until a moment (RFC 3339); given or worked out; 0 allowed.
File: `19-wait.leash` (4 tests, real: 2.0 s; until a moment 3 s ahead).

## S20 Succeed and fail — `+`
Asks: a good end, of the machine or of a branch or item only; a bad end with an error name and a cause, given or worked out.
File: `20-ends.leash` (4 tests, real: exit 1, the journal's last line has `"reason":"Kaiju attack","code":"My.Error"`).

## S21 Parallel — `+`
Asks: branches of several states each, side by side; a list with one result per branch in their order, of any kinds; what goes in; one that fails ends the others and the state, which is retried or caught, else the machine fails; a good end ends its branch only.
File: `21-parallel.leash` (4 tests; real: [3, 2] → [5, 1]; one fails at 1 s: the branch that waits 3 s is ended and its call never made; both tried again as a whole; two that fail at once: both on the journal, the first is handed on). A call that acts and has been sent is waited for before the failure is told (`try-21.leash` real: fails at 0.3 s, told after 8.0 s; the steps after that call are not played); one marked `reads` is given up at once (`try-21b.leash`).
The list is written by the program (`return [sum, difference]`): each branch has a name instead of a place.

## S22 Map — `+`
Asks: a small machine for each item, side by side, independent; results as a list in the order of the items; items from a place in the input; output and assign; an empty list; an item that fails fails the map, ends the others; retried and caught.
File: `22-map.leash` (5 tests: the page's Validate-All with the results put over `detail.shipped`, no items, a machine for each, one fails; real).

## S23 Reading a map's items from elsewhere — `+`
Asks: a source named by an address with arguments; at most so many, given or worked out; a failed reading as a named error.
File: `23-items.leash` (test; real: over HTTP, a CSV file with `Stock.from_csv(read(path))`, a source in pages, a reader that fails).
`call items(prefix) -> all`, `for i in all.take(max)`. The whole list is read into the run first. No signed request to S3 (no "SigV4" in the book): the page asks for none.

## S24 Selecting items — `+`
Asks: what goes in for each: the item, its number from 0, parts of the rest of the input.
File: `22-map.leash` test "the number, the item and the rest" (real). `.enumerate` counts from 1: `i - 1`.

## S25 Batching items — `+/-`
Asks: at most so many items in a batch, at most so many bytes, either or both, given or worked out; an input that goes with each batch; one result for each batch, in order.
File: `25-batches.leash` (2 tests, real).
Decided: number = `.chunks(most)`. "to the maximum size in bytes specified by the "MaxInputBytesPerBatch" field": nothing for it; the program folds the list itself (a jq `reduce` of 4 lines), also for both together.

## S26 Writing a map's results elsewhere — `+`
Asks: a place named by an address, arguments; the map then gives an object that says where; a failed writing as a named error.
File: `23-items.leash` (test, real: `call keep(results: r, where: …) -> kept`, a file with `write_file`, a writer that fails). `write_file` refuses names ending in `.jsonl`.

## S27 How many at a time — `+`
Asks: a number, given or worked out; 1 = strictly one after the other, in order; 0 = as many as possible.
File: `22-map.leash` `at_most` (real, measured by the stand-in: 1 → 1, 2 → 2, 5 → 5, 1000 → 8 of 8), test "one fails, one at a time".
As many as possible is `parallel items.len`; a worked-out 0 is refused as the run goes ("it is a count of items, 1 or more, not 0"), so `parallel (if max == 0 { items.len } else { max })` (`try-27b.leash`, real: 7 of 7, and 2). The reference says "from 1 to 1 000"; 1200 were at work at once (`try-27.leash`).

## S28 The processor's own mode — `+`
Asks: a setting, defined by the interpreter, of how the processor of the items is played; steps that go only to each other; one that fails ends all; a good end ends its item only.
File: `28-mode.leash` (3 tests, real): `run child(i)` inside the run, or `spawn child(i)`, a run of its own for each item with a journal of its own. To wait for a spawned run the program asks `child.status(id)` round and round (or has it send a signal).

## S29 Failures tolerated — `+/-`
Asks: a number and a percentage of the items, each given or worked out, both together; the default 0; past either, the map fails at once with ExceedToleratedFailureThreshold.
File: `29-tolerance.leash` (4 tests, real), `try-29.leash`, `try-29b.leash`, `try-29c.leash`.
Decided: `isolated as lost` sets all failures aside. The language's own breaker is another thing: `trip N` = N *in a row*, `trip P%` = of those that have ended, once five have; both only as numbers written in the program (`trip n`: "expected a number, found `n`"). A total number, or a percentage of all, "provided indirectly": counted by the program after the loop (all items are then done), or with a note counted by hand in the loop to stop at once (`try-29c.leash`). A tripped loop has the code of the last item's failure, no name of its own. The percentage is looked at only when an item fails: items 1, 2, 3 of 10 fail, 60 % of the first five, and `trip 40%` lets the loop go on (`try-29d.leash`, FAILS on purpose; with 1, 2, 5 it trips).

## S30 Functions for text, JSON and lists — `+`
Asks: Format, StringToJson, JsonToString (compact), Array of mixed values with null, ArrayPartition, ArrayContains, ArrayRange with a step, ArrayGetItem (from 0), ArrayLength, ArrayUnique.
File: `30-functions.leash` (3 tests, real). Text with `{…}` in it, `Json.from_json`, `.jq(r"tojson")` (`json(v)` and `.to_json` write it on several lines), a Json list, `.chunks(4)`, `.contains`, `.at(n + 1)`, `.len`, `.unique`. `range(a, b)` has no step: the built-in jq has it, `[range(1; 10; 2)]`.
Hole: a list from outside with a null in it: `.items` is typed `List<Json>`, holds a none, and `x.kind` on it fails as the run goes (`try-30.leash b`, `c`), where `Json?` would have been refused by the compiler.

## S31 Base64, hashes, merging, random numbers, sums, splitting, ids — `+/-`
Asks: Base64 both ways; MD5, SHA-1, SHA-256, SHA-384, SHA-512, the algorithm given as data; merge shallow and deep; a random whole number, the same for the same seed; add; split; a UUID of version 4.
File: `31-functions.leash` (2 tests, real), `try-31.leash`.
Decided: Base64, merge (jq `+`, `*`), add, split are there. Of the hashes only `.sha256` ("a Text has no `.md5`", `.sha1`, `.sha384`, `.sha512`): the four others by a program of the machine (`tools hashes { allow: [sha1sum, …] }`, real: right). "Each use of this function with the same seed value will produce the same result": `random` takes no seed ("expected `)`, found `:`"); the program makes one out of a hash. `uuid()` gives version 7 (`01a2b309-d22e-79ec-…`), not "a version 4".

## Totals
31 items: +: 26, +/-: 5

## Not tried for real
S3 only by tests; the page's own cloud services (Lambda, S3) were stand-ins over HTTP; the default time of 60 s of a call was not waited for; heartbeats only as pieces of an answer over HTTP, not as progress of a tool server; maps of more than 1200 items; no crash or restart in the middle (the page asks for none).
