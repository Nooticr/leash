# Kinds of failure

Failures differ, and so do the cures. A credential that expired needs a
person to reconnect it; retrying is useless. A server that is briefly
overloaded needs patience: try again in a few seconds. A quota that is used up
for the hour needs a longer wait. A call that was written wrongly fails the
same way however often it is made. A plain `on fail` treats all of these
alike: it retries a 401 twice and then tells someone a message too vague to
act on.

So the engine reads every failure of a model or a tool into one of nine
*kinds*, and `on fail <kind>` gives each kind its own handling. This section
keeps the welcome note of [the previous section](ch10-01-on-fail.md), and
points its agent at small local servers that answer every request with an
error, so that each kind can be seen in a real run without a model.

## The kinds

| Kind | What it is | Read from |
|---|---|---|
| `transient` | passing: asked again later, it works | 408, 425, any 5xx; a timeout, a dropped or reset connection, "try again", "overloaded" |
| `auth` | the credential is missing, expired or refused | 401, 403, 407; "unauthorized", "forbidden", "invalid api key", "token expired"; a sign-in answered with `invalid_client`, `invalid_grant`, `unauthorized_client` or `access_denied` |
| `quota` | a limit is reached; there is room later, not now | 402, 429; "rate limit", "quota", "too many requests". A 402 that names a price ([x402](ch08-04-buying.md#paying-by-the-call)), or says that a card was declined (`card_declined`, `card_error`, `expired_card`), is `validation` |
| `validation` | the call was malformed: the same call fails the same way | 400, 409, 413, 415, 422; "invalid argument", "missing required", "bad request" |
| `capability` | the tool cannot do this | 404, 405, 410, 501; "not supported", "not implemented", "unknown tool" |
| `unavailable` | the tool or model is not connected, or its server is not there | "not connected", a connection refused, a host name not found |
| `output` | the model's own result was refused: not of its type, or an `ensure` did not hold | the engine itself |
| `declined` | the model will not do it, and said so | the provider's own word for it (`refusal`), or a filter that kept the answer back |
| `other` | none of these: a gate that is shut, a person's no, a limit of the policy | |

The engine reads the HTTP status first, then the words of the answer: a 502
that says "not connected" is `unavailable`. What neither places is `other`.
A model's failure is read the same way as a tool's: a model that answers 401
is `auth`, one that answers 429 is `quota`. `output` is the one kind that no
service produces; it is the kind of an attempt that a task's `ensure`
refused. A model that `declined` says the same when asked the same, so give it a section of its own,
`on fail declined { ask owner "The model will not do this" { provide | abort } }`, and spare the retries.

The set is closed. Any other name after `on fail` is refused, with the list:

*Listing 10-17: a kind that does not exist (main.leash)*

```leash,fails
use roles { owner }
agent writer { provider: local  model: hub::text::qwen_0_5b }
main(name: Text = "Ana") {
  agent: writer
  on fail network { retry 2 }
  on fail { retry 1 notify owner "x" abort }
  return task "A note for {name}"
}
```

```text
main.leash:5:11: `network` is not a kind of failure (the kinds: transient, auth, quota, validation, capability, unavailable, output, declined, other)
```

## The form

*Listing 10-18: the form of a section for a kind*

```leash,fragment
on fail [<kind>[, <kind>]] [when <condition>] {
  retry <N>
  backoff <duration> [by <N> | plus <duration>] [up to <duration>] [jitter ...]
  wait [<duration>]
  notify <role> "<message>"
  ask <role> "<message>" { retry | abort } | abort
}
```

A section is written beside the plain `on fail`, in a workflow, an agent or
a task, in any order. Its parts:

- `<kind>[, <kind>]`: one kind, or several that share the section
  (`on fail transient, quota { … }`). A kind has at most one section per
  level.
- `retry <N>`: that many more attempts, counted for this section alone. Three
  transient failures do not use up the retries of the plain `on fail`. A section for several kinds
  counts them together: with `on fail transient, quota { retry 2 }`, the third failure of the two is the last.
- `backoff <duration>`: a pause before each retry, doubled each time:
  `backoff 2s` waits 2s, then 4s, then 8s, and never more than an hour, or than you say:
  `backoff 2s up to 30s` stops growing at 30 seconds. After
  it, `jitter` takes up to half off each pause, a part that differs from run
  to run: a hundred runs that failed at the same moment do not all come back
  at the same moment ([other ways to spread them](#spread-the-retries)).
- A pause may also be worked out, from what the step can read and what is known of the failure: `backoff base`,
  `backoff n * 1s jitter 0s to n * 1s`, `retry for patience`, each a [`Duration`](std/time.md#durations).
- `when <condition>`: this section is only for the failures the condition is
  true of ([below](#a-section-with-a-condition)).
- `wait <duration>`: a pause before each retry, the same each time. `wait`
  with no duration waits as long as the service asked in its `Retry-After`
  header, or a minute if it did not say.
- `notify` and `ask`/`abort`, as in a plain `on fail`. `escalate to` belongs
  to the plain block only.

`retry`, `backoff` and `wait` come first, in any order among themselves; then
the `notify`s; then one `ask` or `abort`.

Unlike the plain block, **a section need not say how it ends**. One that says
only how to try again leaves the end to the plain `on fail`: when its retries
are spent, the plain block's `escalate to`, `notify`, `ask` or `abort` is
played. If there is no plain block, the task fails with the reason, and the run
tells whoever started it, as for any failure. The rule of the chapter holds:
someone hears.

## A section for each kind

Here is the note with four sections and a plain `on fail` for the rest:

*Listing 10-19: a policy by kind (main.leash)*

```leash
use roles { owner }

agent clerk {
  provider: openai
  url:      "http://127.0.0.1:7811/v1"
  model:    "qwen2.5:0.5b"
}

main(name: Text = "Ana") {
  agent: clerk
  on fail transient { retry 3 backoff 2s }
  on fail auth      { ask owner "Reconnect {source}: {failure_reason}" { retry | abort } }
  on fail quota     { wait 1h  retry }
  on fail { retry 2  notify owner "The note for {name} failed"  abort }
  note: Text = task draft {
    goal: "A welcome note for {name}"
    ensure note.contains(name) else "the note names the person"
  }
  return note
}
```

Each section is the cure for its kind:

- **`transient`**: try again soon, a little later each time.
- **`auth`**: no retry would help; ask the owner to reconnect (or the person, where it is
  [an account of theirs](ch08-06-accounts.md)), and let them say `retry` once they have.
- **`quota`**: wait an hour, then try once more.
- everything else (`validation`, `capability`, `unavailable`, `output`,
  `other`): the plain `on fail`.

### An expired key: `auth`

The server at port 7811 answers every request with `401` and
`{"error": {"message": "invalid api key"}}`.

```bash
$ leash run . --view lines --journal run.jsonl
```

```text
#1    1             main             run.started         main by owner  plan 90ad4495d21f…
#2    1             main             workflow.started    
#3    1.1           draft            task.started        attempt 1  agent clerk
#4    1.1           draft            turn.asked          turn 0 of clerk (qwen2.5:0.5b)
#5    1.1           draft            task.attempt_failed auth: agent `clerk`: HTTP 401 from http://127.0.0.1:7811/v1/chat/completions: {"error": {"message": "in
#6    1.1           draft            ask.waiting         owner: Reconnect openai: agent `clerk`: HTTP 401 from http://127.0.0.1:7811/v1/chat/completions: {"erro
-- waiting for a human
   fail:auth:openai  owner: Reconnect openai: agent `clerk`: HTTP 401 from http://127.0.0.1:7811/v1/chat/completions: {"error": {"message": "invalid api key"}}
```

One attempt, read as `auth` (line 5), and the owner is asked at once: no
retries were spent on a key that cannot work. The question's id is
`fail:auth:openai`: the kind and the source. A question in a section is put
**once for a kind and a source**, however many tasks meet the failure. If a
loop of fifty tasks running side by side all meet the same lapsed credential,
the owner gets one question, and its answer holds for each of them.

### A passing outage: `transient`

Point the agent at port 7813, which answers `503` with `overloaded`:

```text
#1    1             main             run.started         main by owner  plan 6803d088bb20…
#2    1             main             workflow.started    
#3    1.1           draft            task.started        attempt 1  agent clerk
#4    1.1           draft            turn.asked          turn 0 of clerk (qwen2.5:0.5b)
#5    1.1           draft            task.attempt_failed transient: agent `clerk`: HTTP 503 from http://127.0.0.1:7813/v1/chat/completions: 
#6    1.1#retry1    draft            wait.started        for 2000ms
#7    1.1#retry1    draft            wait.done           
#8    1.1           draft            task.started        attempt 2  agent clerk
#9    1.1           draft            turn.asked          turn 0 of clerk (qwen2.5:0.5b)
#10   1.1           draft            task.attempt_failed transient: agent `clerk`: HTTP 503 from http://127.0.0.1:7813/v1/chat/completions: 
#11   1.1#retry2    draft            wait.started        for 4000ms
#12   1.1#retry2    draft            wait.done           
#13   1.1           draft            task.started        attempt 3  agent clerk
#14   1.1           draft            turn.asked          turn 0 of clerk (qwen2.5:0.5b)
#15   1.1           draft            task.attempt_failed transient: agent `clerk`: HTTP 503 from http://127.0.0.1:7813/v1/chat/completions: 
#16   1.1#retry3    draft            wait.started        for 8000ms
#17   1.1#retry3    draft            wait.done           
#18   1.1           draft            task.started        attempt 4  agent clerk
#19   1.1           draft            turn.asked          turn 0 of clerk (qwen2.5:0.5b)
#20   1.1           draft            task.attempt_failed transient: agent `clerk`: HTTP 503 from http://127.0.0.1:7813/v1/chat/completions: 
#21   1.1           draft            task.failed         transient: agent `clerk`: HTTP 503 from http://127.0.0.1:7813/v1/chat/completions: 
#22   1             main             workflow.failed     main/draft: agent `clerk`: HTTP 503 from http://127.0.0.1:7813/v1/chat/completions:
#23   1             main             notify.sent         -> owner: `main` failed: main/draft: agent `clerk`: HTTP 503 from http://127.0.0.1:7813/v1/chat/completions: 
#24   1             main             run.failed          main/draft: agent `clerk`: HTTP 503 from http://127.0.0.1:7813/v1/chat/completions: 
```

Three retries, held 2, 4 and 8 seconds by the backoff (lines 5, 9 and 13).
Each hold is written on the journal as it begins (`wait.started` at
`1.1#retry1`), so a run killed while it waits waits only what is left. The
`transient` section says nothing after its retries, so the task fails and the
run tells the owner who started it (line 23), as the engine always does.

This run took about a minute, more than the fourteen seconds of backoff.
That is because **the engine has its own patience** before a failure reaches
your policy: a service that answers 429, 500, 502, 503 or 529 is asked again
by the engine itself, up to four tries for a model and six for an `api` tool,
waiting as the service's `Retry-After` says or 2s, 4s, … (at most 20 seconds
a try). Only what still fails after that is read as a kind. `backoff` is for
the longer wait that follows.

The two multiply: `retry 1` on a `call` to a service that answers 503 is two attempts of
six requests each. Where the number of requests matters, because each is paid for or the
service counts them, say it in the `api` or in the agent: `tries: 1` sends each attempt once, and what is
tried again is then what your `on fail` says and nothing else.

An answer that breaks off is `transient` too. A model's reply that comes in pieces and stops before its end is not taken for
the whole of it.

**A retry goes on where the model was lost.** An agent that has made nine calls and loses its provider before
the tenth does not begin again: the next attempt has the conversation as it stood, from the run's record, and asks only for the turn that was
lost. No tool is called a second time, and the model is told nothing of it. So it is with every failure of the model itself (`transient`,
`quota`, `auth`, `unavailable`). After a result that the checks refused, or with another agent (`escalate`), the attempt starts anew.

### Until it works: `retry unlimited`

Some work has no use for giving up: an order has to reach the warehouse, today or on Monday. Write `unlimited` in the place of the number,
with how long to wait between two tries:

*Listing 10-19b: a call that is made until it works (main.leash)*

```leash
use roles { owner }

api warehouse { url: "https://warehouse.example"
  tool place(order: Text) -> Text post "/orders" "Hands an order to the warehouse."
}

main(order: Text = "A-17") -> Text {
  call place(order: order) -> receipt: Text {
    on fail transient { retry unlimited backoff 2s up to 5m }
  }
  return receipt
}

test "it is back after an hour" {
  tool place fails "503 closed" then fails "503 closed" then returns "R-1"
  run main() as owner
  later 1h
  expect result == "R-1"
}
```

The waits are 2, 4, 8 seconds and so on, then five minutes each. Past five minutes a wait keeps no process: the run is parked, costs nothing,
and goes on after a restart. `leash status` says what the last failure was, and when the next try is:

```text
1.1              ↻ receipt  retrying  [transient] HTTP 503: closed  (try 5 at 2026-12-24 07:23:08Z)
```

 A refusal of the service (`422`) is no `transient` failure, and ends the run as before. `retry unlimited` with no
`backoff` and no `wait` does not compile: what fails at once would be tried again at once, for ever.

**For so long, and no longer.** `retry for 1h backoff 1m` goes on for an hour, however many tries that makes, and then plays what
follows: `retry for 1h backoff 1m plus 1m  notify owner "still closed"  abort`. `retry 5 for 1h` is five tries at the most. A try that would begin after the
hour is not waited for.

**A thousand runs that fail together** come back together, and the service falls over again. `jitter`, after the `backoff`, takes up to half off each
wait, a part that is each run's own.

#### Spread the retries

What each `jitter` makes of a wait:

| Written | What is waited |
|---|---|
| `backoff 10s up to 1m jitter` (or `jitter equal`) | between half of the wait and the whole of it |
| `backoff 10s up to 1m jitter full` | anything from nothing to the whole wait: the widest spread, and the shortest wait on average |
| `backoff 1s by 3 up to 1m jitter decorrelated` | anything from the first wait to `by` times the wait before |
| `backoff 10s up to 1m jitter 1s to 10s` | the wait, and between one and ten seconds more |

None is longer than `up to`: there, a wait with `jitter 1s to 10s` is shortened so that what is added still fits, though never under the first wait. Each kind of failure may have its own:
`on fail quota { retry 6 backoff 30s jitter }  on fail transient { retry 5 backoff 1s jitter full }`.

### A used-up quota: `quota`

Port 7812 answers `429` with `rate limit reached`:

```text
#1    1             main             run.started         main by owner  plan a43740db290c…
#2    1             main             workflow.started    
#3    1.1           draft            task.started        attempt 1  agent clerk
#4    1.1           draft            turn.asked          turn 0 of clerk (qwen2.5:0.5b)
#5    1.1           draft            task.attempt_failed quota: agent `clerk`: HTTP 429 from http://127.0.0.1:7812/v1/chat/completions: {"error": {"message": "r
#6    1.1#retry1    draft            wait.started        for 3600000ms
-- waiting: a `wait` until 2026-12-14 20:42 UTC; `leash serve` goes on with it then, or play it again with `leash run <program> --journal run.jsonl`
```

The wait of an hour does not keep a process asleep. A hold of more than five
minutes **parks** the run on its journal, as a long `wait` step does
([Waiting](ch11-02-waiting.md)): the process ends, and `leash serve`, or
`leash run --journal`, goes on with the run when the moment comes.

```bash
$ leash status run.jsonl .
```

```text
plan a43740db290c   run: waiting   6 event(s)
version: the newest
cost: 0 model turn(s), 0 tokens in, 0 out, 0 tool call(s), 1 attempt(s) refused (1 quota), 0.0s busy
1              ● main  running
1.1              ↻ draft  retrying  [quota] agent `clerk`: HTTP 429 from http://127.0.0.1:7812/v1/chat/completions: {"error": {"message": "rate ...
```

The refused attempts are counted by kind on the `cost` line, and a step
that failed or is being tried again says why, with its kind.

A section may end the matter for its kind, `skip` included. Here a note that
the model gets wrong twice is gone on without, while a service that is down
still goes to the owner:

```leash
use roles { owner }
agent writer { provider: local  model: hub::text::qwen_0_5b }
main(name: Text = "Ana") -> Text {
  agent: writer
  on fail { retry 1 notify owner "the notes have stopped" abort }
  task note -> line: Text? {
    goal: "A note for {name}"
    ensure line == none || line.contains(name)
    on fail output { retry 1 skip }
  }
  return line ?? "no note"
}
test "a note that is wrong twice" {
  run main(name: "Ana") as owner
  task note returns "Dear Bob" then returns "Dear Bob"
  expect result == "no note"
}
```

One difference in the engine's own patience, for a program with an
`on fail quota`: a service that asks for more than 20 seconds in its
`Retry-After` is not waited for in the process. Its failure goes straight to
the program, whose `wait` holds the work as long as it says. Programs with no
`on fail quota` keep the engine's in-process waiting.

`wait` and `backoff` are refused where they mean nothing. In a plain
`on fail` there is no kind to say how long to wait:

*Listing 10-20: a wait in the plain `on fail` (main.leash)*

```leash,fails
use roles { owner }
agent writer { provider: local  model: hub::text::qwen_0_5b }
main(name: Text = "Ana") {
  agent: writer
  on fail { retry 1 wait 1h notify owner "x" abort }
  return task "A note for {name}"
}
```

```text
main.leash:5:3: a plain `on fail` is for an answer that was refused, which waiting does not mend: `wait` and `backoff` belong in an `on fail` for a kind of failure, `on fail transient { retry 3 backoff 2s }` for a service that is down or busy
```

And for `output`, the failure is the model's own answer: waiting would not
change it.

*Listing 10-21: holding back a refused answer (main.leash)*

```leash,fails
use roles { owner }
agent writer { provider: local  model: hub::text::qwen_0_5b }
main(name: Text = "Ana") {
  agent: writer
  on fail output { retry 2 backoff 2s }
  on fail { retry 1 notify owner "x" abort }
  return task "A note for {name}"
}
```

```text
main.leash:5:3: `on fail output`: the model's own result is not held back: no `wait`, no `backoff`
```

`escalate to` is the plain block's, since it decides who takes over the task,
whatever went wrong:

*Listing 10-22: escalating in a section (main.leash)*

```leash,fails
use roles { owner }
agent writer { provider: local  model: hub::text::qwen_0_5b }
main(name: Text = "Ana") {
  agent: writer
  on fail quota { retry 1 escalate to writer }
  on fail { retry 1 notify owner "x" abort }
  return task "A note for {name}"
}
```

```text
main.leash:5:3: `on fail quota`: `escalate to` belongs in the plain `on fail`, which plays for every failure that has no section of its own
```

## Which section plays

A failure of some kind looks for its handling level by level, nearest first,
as a plain `on fail` does: the task's own, its agent's, then the workflows
around it. At each level:

1. A level with a section for the kind plays that section.
2. A level with a plain `on fail` but no section for the kind plays the plain
   one, and the levels beyond it are not read.
3. A level with only sections for other kinds says nothing about this one,
   and the next level is read.

So a program that writes no section behaves exactly as before, and a section
in a workflow does not take a task's plain `on fail` away from it.

The same rule decides between the section and the plain block at one level.
Here is the note pointed at an address where nothing listens, with a section
for `unavailable` beside a plain policy that would retry twice:

*Listing 10-23: a section beside the plain policy (main.leash)*

```leash
use roles { owner }

agent clerk {
  provider: openai
  url:      "http://127.0.0.1:9/v1"
  model:    "qwen2.5:0.5b"
}

main(name: Text = "Ana") {
  agent: clerk
  on fail unavailable { notify owner "{source} is not there: {failure_reason}"  abort }
  on fail { retry 2  notify owner "The note for {name} failed"  abort }
  note: Text = task draft {
    goal: "A welcome note for {name}"
    ensure note.contains(name) else "the note names the person"
  }
  return note
}
```

```text
#1    1             main             run.started         main by owner  plan 50a61ce07fe5…
#2    1             main             workflow.started    
#3    1.1           draft            task.started        attempt 1  agent clerk
#4    1.1           draft            turn.asked          turn 0 of clerk (qwen2.5:0.5b)
#5    1.1           draft            task.attempt_failed unavailable: agent `clerk`: http://127.0.0.1:9/v1/chat/completions could not be reached (Connection Failed: Connect error: Connection refused (os error 111)): nothing is listening there. Start the server, or correct the address (`url:` of the agent or the tool set)
#6    1.1           draft            notify.sent         -> owner: openai is not there: agent `clerk`: http://127.0.0.1:9/v1/chat/completions could not be reached (Connection Failed: Connect error: Connection refused (os error 111)): nothing is listening there. Start the server, or correct the address (`url:` of the agent or the tool set)
#7    1.1           draft            task.failed         unavailable: agent `clerk`: http://127.0.0.1:9/v1/chat/completions could not be reached (Connection Failed: Connect error: Connection refused (os error 111)): nothing is listening there. Start the server, or correct the address (`url:` of the agent or the tool set)
#8    1             main             workflow.failed     main/draft: agent `clerk`: http://127.0.0.1:9/v1/chat/completions could not be reached (Connection Failed: Connect error: Connection refused (os error 111)): nothing is listening there. Start the server, or correct the address (`url:` of the agent or the tool set)
#9    1             main             run.failed          main/draft: agent `clerk`: http://127.0.0.1:9/v1/chat/completions could not be reached (Connection Failed: Connect error: Connection refused (os error 111)): nothing is listening there. Start the server, or correct the address (`url:` of the agent or the tool set)
```

One attempt, then the section's message. Compare [Listing
10-3](ch10-01-on-fail.md#retry-then-tell-someone): the same failure under
the plain policy alone took three attempts.

## What a message can read

The `notify` and `ask` of an `on fail`, plain or by kind, can name ten
values that describe the failure:

| Name | Holds |
|---|---|
| `failure` | the kind, as text: `auth` |
| `source` | the tool set (`crm`), or the provider of a model (`openai`) |
| `failed_tool` | the tool, `crm.find`; empty for a model |
| `failure_status` | the HTTP status, empty if there was none |
| `failure_code` | the service's own word for it, `card_declined`, read from the JSON it answered, or [the engine's](#the-engines-own-codes), `timed_out`; empty if there was none |
| `failure_title` | what the service calls such a failure, `Out of stock`; empty if it does not say |
| `failure_step` | the name of the step that failed: that of its result, `held`; empty for one that gives none |
| `failure_path` | where in the run it began, `main/order[1]/held` |
| `failure_at` | where in the program, `main.leash:12` |
| `failure_reason` | what the service said |

The hooks at a workflow's end read less: `on error` has `failure` and `failure_reason`, `on cancel` has `failure_reason` (the
reason that was given), and `on finalize` has `failure_reason` and `stopped`. The other hooks have none of them, and `leash check` says so.

In Listing 10-23, `{source}` became `openai` and `{failure_reason}` the
words of the refused connection. If the program has a value of its own by
one of these names, the name means the program's value.

The kind is also written on the journal (`task.attempt_failed`,
`task.failed`, `tool.returned`) and in the run's trace. A loop that sets
failed items aside can keep it: `isolated as lost with kind` makes each item
of `lost` a `(Int, Text, Text)`: position, reason and kind. `isolated as lost with failure` gives
[all that is known of it](ch10-01-on-fail.md#what-failed-as-a-value).

## A tool that is not connected

A tool that says that it is not connected (kind `unavailable`) will not
be connected in the same instant. Calling it again at once only wastes
time, and a model offered it keeps trying. So when a tool says it,
**the engine leaves it alone for a while**:

- `tool.broken` is written on the journal, with until when;
- until then the tool is not offered to a model at the start of an attempt;
- a call to it anyway (from a model that was offered it earlier, or a `call`
  step) is answered by the engine without reaching the tool: `tool.denied`,
  "not connected".

Then it is tried again. A tool is left alone for 5 seconds where nobody answered at its
address, for a minute where a service answered that it is not connected, and
twice as long each time in a row, up to 10 minutes. One answer, and it is a tool like
any other. A `call` that says how it retries (`on fail { retry 3 backoff 2s }`) does as it says.

Here a loop looks up two contacts with a tool whose server is not there:

*Listing 10-24: a tool that is not connected (main.leash)*

```leash
use roles { owner }

api crm {
  url: "http://127.0.0.1:9/v2"
  tool find(email: Text) -> Text  get "/contacts/{email}"  "Find a contact."
}

main(emails: List<Text> = ["ana@nord.example", "bo@nord.example"]) {
  names = for e in emails isolated as lost {
    call find(email: e) -> who: Text
    yield who
  }
  return "{names.len} found, {lost.len} set aside"
}
```

```bash
$ leash run .
```

```text
#1    1             main             run.started         main by owner  plan cca6b41d20d9…
#2    1             main             workflow.started    
#3    1             main             loop.expanded       2 x e
#4    1.1[0]        who[0]           tool.called         crm.find({"email":"ana@nord.example"})
#5    1.1[0]        who[0]           tool.broken         crm.find is not called again for 5s: http://127.0.0.1:9/v2/contacts/ana%40nord.exa
#6    1.1[0]        who[0]           tool.returned       error (unavailable)  http://127.0.0.1:9/v2/contacts/ana%40nord.example …
#7    1.1[0]        who[0]           call.failed         http://127.0.0.1:9/v2/contacts/ana%40nord.example could not be reached
#8    1.1[1]        who[1]           tool.denied         crm.find is not connected
#9    1.1[1]        who[1]           call.failed         not connected (http://127.0.0.1:9/v2/contacts/ana%40nord.example could not be
#10   1             main             item.failed         `call find`: http://127.0.0.1:9/v2/contacts/ana%40nord.example could not be reached
#11   1             main             item.failed         `call find`: not connected (http://127.0.0.1:9/v2/contacts/ana%40nord.example could
#12   1             main             workflow.done       
#13   1             main             run.done            0 found, 2 set aside
-- done
"0 found, 2 set aside"
```

The first call reached for the server and found nothing (line 5). The second
never left the engine (line 8). The loop set both items aside, and the
program says so itself, from `lost`: a program that names its failures has
them in hand, and the engine tells nobody. `isolated as _lost` says that they
do not matter. A name that nothing reads is a loss nobody would hear of:
`leash check` warns of it, and those who decide are told how many were left
out.

The `on fail` of the workflow around such a loop speaks for the workflow. A
step of the loop is retried as it says, but its `notify` ("the daily run
stopped") waits: it is said once, if the run itself then fails, and not at
all if it ends well. A `notify` written on the task is said as it stands.

This holds for one run: another tries the tool at once. The journal holds `tool.broken`, so a run that
is resumed, or played again from its journal, keeps it.

**A refused connection** is read as `unavailable`, and most often it passes: the service is being started again. So
where a level has no section for `unavailable` and has one for `transient`, that one is played:
`calls { on fail transient { retry 5 backoff 2s } }` holds through a restart of the service.

## A tool that says what its failures mean

The engine's reading is a default. Some services use statuses their own way:
a 409 that means "this note is already there", or an error whose words say
"plan limit" whatever its status. A tool's declaration can correct the reading with `fails`, a status
or some words, then `as` a kind, or `as ok`:

*Listing 10-25: a tool that reads its own failures (main.leash)*

```leash
use roles { owner }

agent clerk { provider: local  model: hub::text::qwen_0_5b }

api crm {
  url: "https://api.crm.example/v2"
  key: CRM_TOKEN
  tool add_note(id: Int, text: Text) -> Text  once post "/notes/{id}"  "Add a note."
    fails 409 as ok
    fails "plan limit" as quota
    fails 423 as transient
}

main(id: Int = 7) {
  agent: clerk
  on fail quota { wait  retry }
  on fail { retry 1  notify owner "No note on contact {id}"  abort }
  said: Text = task write {
    goal:  "Add a one-line note to contact {id} with add_note, then say what you did"
    tools: [add_note]
    ensure said.words >= 3
  }
  return said
}
```

`fails 409 as ok` is not a failure at all: what the service said is the
tool's answer. `fails "plan limit" as quota` matches those words anywhere in
what the service said, whatever the status, without regard to case; not in what the engine says
of a service that gave no answer. The first `fails`
that matches holds, and it outranks the engine's reading. Here `wait` has no
duration: the run waits as long as the service asked. [Declaring
tools](ch08-01-declaring.md) shows the rest of a tool's declaration.

## A section with a condition

The kind says what a failure is in general. The service often says more, and
only the program knows what it means: a database that picked one of two
transactions to give up will take it if it comes back at once, while the same
status with other words means that it is down. `when`, after the kind, keeps a
section for the failures its condition is true of:

*Listing 10-26: a deadlock, a lock, and the rest (main.leash)*

```leash
use roles { owner }

api stock {
  url: "https://stock.example"
  tool reserve(sku: Text) -> Text  once by sku post "/reservations"  "Reserves an item."
}

main(sku: Text = "a-17") {
  call reserve(sku: sku) -> kept: Text? {
    on fail transient when failure_reason.contains("deadlock") { retry 5 backoff 200ms jitter }
    on fail when failure_status == "423" { wait 1m  retry }
    on fail transient { retry 2 backoff 5s }
    on fail { notify owner "Not reserved: {failure_reason}"  skip }
  }
  return kept ?? "nothing"
}

test "a deadlock is worth trying again at once" {
  run main() as owner
  tool reserve fails "HTTP 500: deadlock, chosen as the victim" then fails "HTTP 500: deadlock, chosen as the victim" then returns "r-1"
  expect result == "r-1"
}

test "the item is locked for a moment" {
  run main() as owner
  tool reserve fails "HTTP 423: being counted" then returns "r-1"
  later 1m
  expect result == "r-1"
}
```

```bash
leash test .
```

```text
ok    a deadlock is worth trying again at once  (20 events)
ok    the item is locked for a moment  (14 events)
2 test(s), 0 failed
```

The condition is an expression that gives a yes or a no. It reads the
values of [the messages](#what-a-message-can-read), and what the program has
there; it calls no tool. `failure_status` is text, since there may be none.

- With no kind before `when`, as in the second section, it is for a failure of
  any kind.
- At one level, the sections with a condition are asked first, in the order
  they are written, then the one without.
- Each section counts its own retries, whatever the kinds of the failures it takes charge of.

None of the first three sections says how it ends, so each leaves that to the
plain one: the owner is told, and the run goes on without the item.

### The engine's own codes

Not every failure comes from a service. An `ensure` does not hold, a person says no, an hour is over. The engine found these itself,
and gives each a code of its own:

| Code | What it says |
|---|---|
| `wrong_type` | a value is not of the type it has to be: an answer, an input, a result, what `T.from_json(…)` was given |
| `ensure_failed` | an `ensure` does not hold |
| `expression` | something cannot be worked out: a division by zero, an `.at(n)` outside its list, a value that a setting does not take (`parallel n` with a zero, `wait until t` with no date) |
| `timed_out` | a `within`, the `timeout` of a question, a `wait until` or a `hold` ran out, or a service did not answer in time |
| `went_quiet` | nothing came for as long as `quiet` allows |
| `unreachable` | nobody listens at the address, its host is not found, or the service is left alone for now ([`rest`](#a-service-that-is-down-rest)) |
| `connection_lost` | the connection broke before the whole answer was there |
| `no_result` | a model gave no result in its turns |
| `model_declined` | a model will not do it |
| `rejected` | a person said no, to a question or to a call |
| `not_allowed` | a gate, the policy, a breaker or a tool's own `require` did not let the call out |
| `limit_reached` | a limit of the policy, a budget, or the rounds of a `repeat` |
| `tripped` | so many items of a loop failed that [its `trip`](ch03-05-control-flow.md#several-items-at-once) stopped it |
| `not_sent` | what a call of an `api` was given cannot be sent, and no request went out: a file that is not there, a header of two lines, an address of another host |

A service that answered keeps its own word, and so does a `fail … code "…"` of the program: `failure_code` is the engine's only
where neither gave one.

Here a claim is approved by a manager. No answer within a day is not the same as a no:

*Listing 10-26b: a no, and no answer (main.leash)*

```leash
use roles { owner, manager }

workflow decide(claim: Text, cents: Int) -> Text {
  ensure cents > 0 else "a claim of nothing"
  ask manager -> ok: Bool {
    label: "Pay this claim?"
    show: claim
    timeout 1d then abort
  }
  return "paid"
}

main(claim: Text = "C-7", cents: Int = 4200) -> Text {
  got = try { run decide(claim, cents) -> done  yield done } on fail { skip }
  let why = work(got).failure
  if why == none { return got ?? "" }
  match why.code ?? "" {
    "timed_out" => {
      notify owner "{claim}: no answer in a day. It broke at {why.at ?? "?"}, in {why.path ?? "?"}"
      return "asked again tomorrow"
    }
    "rejected" => { return "refused" }
    _ => { return "not looked at: {why.reason}" }
  }
}

test "nobody answers" {
  run main() as owner
  later 1d
  expect result == "asked again tomorrow"
  expect notified owner "C-7: no answer in a day. It broke at main.leash:5, in main/decide[0]/ok"
}

test "the manager says no" {
  run main() as owner
  answer ok with reject as manager
  expect result == "refused"
}

test "nothing to pay" {
  run main(cents: 0) as owner
  expect result == "not looked at: ensure failed: cents > 0: a claim of nothing"
}
```

`path` and `at` are those of the step that broke, however many workflows and `try`s handed the failure on. A person reads the same
under the reason of a run that failed:

```bash
leash run . --workflow decide --as owner claim=C-7 cents=0 --quiet yes
```

```text
-- failed: ensure failed: cents > 0: a claim of nothing
   at main.leash:4, in decide/ensure
```

## A step that takes too long, and one that has stopped

A service that needs ten minutes and one that hung after ten seconds look the
same to a program that only waits. Three limits tell them apart:

| | Written on | How long |
|---|---|---|
| `quiet` | an `agent`, a `tools`, an `api`, a `task`, between the braces of a `call` | nothing at all may come |
| `timeout` | an `agent`, a `tools`, an `api` | one whole answer of the model, or one call, may take |
| `within` | a `task`, between the braces of a `call` | one attempt of the task, or one try of the call, may take |

A `within` can also hold for [several steps, or a whole workflow](ch10-01-on-fail.md#so-long-and-no-longer-try-within).

*Listing 10-27: films, each in its own time (main.leash)*

```leash
use roles { owner }

agent narrator {
  provider: anthropic
  model:    "claude-haiku-5-5"
  quiet:    30s
}

api studio {
  url:     "https://studio.example"
  timeout: 10m
  quiet:   20s
  tool render(scene: Text) -> Text  once by scene post "/films"  "Renders a scene."
}

type Scene { name: Text, seconds: Int }

main(scenes: List<Scene>) {
  agent: narrator
  films = for s in scenes parallel 2 {
    call render(scene: s.name) -> film: Text? {
      within: s.seconds * 20s
      on fail transient { retry 1 }
      on fail { notify owner "{s.name}: {failure_reason}"  skip }
    }
    yield film ?? "{s.name}: not in time"
  }
  words: Text = task tell {
    goal: "One line for each film: {films}"
    within: 2m
    ensure words.exists
    on fail transient { retry 2 }
  }
  return words
}

test "the long one has more time than the short one" {
  run main(scenes: [Scene { name: "a", seconds: 3 }, Scene { name: "b", seconds: 30 }]) as owner
  tool render takes 5m returns "a film"
  task tell returns "two lines"
  later 1m
  later 1m
  later 4m
  expect result == "two lines"
  expect told tell "a: not in time"
  expect told tell "a film"
}
```

```bash
leash test .
```

```text
ok    the long one has more time than the short one  (28 events)
1 test(s), 0 failed
```

- **`quiet: 30s`** counts from the last sign of life: a piece of a model's
  answer or of its thinking, a piece of a service's answer, a message or a
  report of progress of a tool server. A model that writes for ten minutes is
  let write. One that says nothing for thirty seconds is given up. A step can have
  a silence of its own, which stands before its agent's or its service's: `quiet: 2m` in a
  `task` that thinks long, `quiet: s.pages * 10s` in the `call` of one item of a loop.
- **`within: s.seconds * 20s`** is worked out for each film as its call begins:
  a scene of three seconds has a minute, one of thirty has ten. On a task,
  `within: 2m` is for one attempt, its turns and its tools together.
- **`timeout: 10m`** stays the most that any call to this service may take. On an agent it is the most that one
  whole answer of its model may take: `quiet` lets a model write for an hour, `timeout: 3m` does not.

Whichever limit is passed, the failure is `transient`, and what the program
says of that kind is played: here, one retry, then the owner is told. The
engine does not try again by itself after one of these. In the test,
`takes 5m` is how long the tool takes, and each `later` lets that much time go by.

A call that was given up may still have been carried out. `once by scene`
gives the second try the same key as the first, so a service that reads the key does
not render the film twice ([Declaring
tools](ch08-01-declaring.md)).

## A service that is down: `rest`

A service that is down fails every task of every run. Each of them tries, waits and tries again before it goes to another
agent. `rest` keeps count over all the runs, and leaves the agent alone once it has failed often enough:

*Listing 10-28: a spare agent takes over while the first one rests (main.leash)*

```leash
use roles { owner }

agent quick {
  provider: anthropic
  model:    "claude-haiku-5-5"
  rest:     10m after 2 failures
}
agent spare { provider: openai  model: "gpt-5-mini" }

main(name: Text) -> Text {
  task greet -> line: Text {
    by: quick
    goal: "Greet {name}."
    ensure line.words <= 20 else "at most twenty words"
    on fail { retry 1  escalate to spare  notify owner "{failure_reason}"  abort }
  }
  return line
}

test "the second run does not ask it, and a later one does" {
  task greet when name == "Ana" fails "503 busy" then fails "503 busy" then returns "Hello, Ana."
  task greet returns "Hello."
  run main(name: "Ana") as owner
  expect event agent.rests
  expect event task.escalated
  run main(name: "Ben") as owner
  expect !asked quick
  expect asked spare
  later 11m
  run main(name: "Cem") as owner
  expect asked quick
  expect !asked spare
}
```

- Two failures in a row, in one run or in several, and `quick` is left alone for ten minutes. Ben's run sends it no request:
  its task fails at once and goes to `spare`. The plain `retry` is not spent, as it would find the same.
- Only the service counts: no answer, no room, a key it refuses. An answer that an `ensure` refuses is an answer.
- After ten minutes one task tries it, and the others still go to `spare`. If it answers, the rest is over. If
  not, another ten minutes begin.
- A task with no other agent can wait for it: `on fail unavailable { retry 3 wait 5m }`.

`agent.rests` is on the journal of the run whose failure began it, with the reason and until when.

### The service of a tool

An `api` says `rest` in the same words, and so does a set of `tools`. It is said of the service, and holds for every tool of it:

*Listing 10-28a: a shop that is down is not asked again by the next run (main.leash)*

```leash
use roles { owner }

api shop {
  url:  "https://shop.example"
  key:  SHOP_TOKEN
  rest: 10m after 2 failures
  tool price(sku: Text) -> Int reads get "/price/{sku}" "What it costs, in cents."
  tool stock(sku: Text) -> Int reads get "/stock/{sku}" "How many are left."
}

workflow quote(sku: Text) -> Text {
  access { run: [owner] }
  call price(sku: sku) -> cents: Int? { on fail { retry 2  skip } }
  return if cents == none { "ask us for a price" } else { "{cents} cents" }
}

workflow left(sku: Text) -> Int {
  access { run: [owner] }
  call stock(sku: sku) -> n: Int
  return n
}

test "neither tool is called until ten minutes have gone by" {
  tool price fails "503 busy" then fails "503 busy" then returns 1250
  tool stock returns 3
  run quote(sku: "teapot") as owner
  expect result == "ask us for a price"
  expect event service.rests
  run left(sku: "teapot") as owner
  expect failed "`shop` is left alone until"
  expect !called stock
  later 11m
  run quote(sku: "teapot") as owner
  expect result == "1250 cents"
}
```

- The two tries of the first run are two failures in a row, and the third is not made. The run after it sends nothing.
- What the service says of the thing asked for is an answer: a `404`, a `422`, a `403`, a price to pay. No answer in time, a `503`,
  a `429` or a key it does not know (`401`) are failures of the service. What the engine sends again by itself is one call.
- A `call` that is not made fails as `unavailable`. `on fail unavailable { retry 3 wait 5m }` outlasts the rest.
- An agent that calls a tool of it reads why there is no answer, and goes on without.
- When the ten minutes are over, one call tries the service and the ones beside it are not made. If it fails, another ten minutes begin.

`service.rests` is on the journal of the run whose failure began it.

## Summary

- `rest: 10m after 5 failures` leaves an agent, or the service of an `api`, alone while it is down, over all the runs.
- Every failure of a model or a tool has one of nine kinds, read from its
  status and its words; `output` is a refused answer.
- `on fail <kind> { … }` handles a kind: its own retries, a `backoff` that
  doubles, a `wait`, then `notify` and `ask` or `abort`. One that only tries
  again leaves the end to the plain `on fail`.
- `when` keeps a section for the failures its condition is true of.
- `quiet` says how long nothing may come, `within` how long one attempt may
  take. Both are `transient` failures.
- Levels are read nearest first; a plain `on fail` ends the search.
- An `ask` in a section is one question per kind and source.
- A tool that is not connected is left alone for a while, then tried again.

A cure that fits its kind still leaves what was already done when nothing helped:
the hotel that is booked, for a trip that is not. The next section, [Putting right
what was done](ch10-03-undo.md), takes it back.
