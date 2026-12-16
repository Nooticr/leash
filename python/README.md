# leashlang: Leash from Python

Run [Leash](https://nooticr.github.io/leash/) workflows from a Python
application. Leash checks, plays and journals the workflow; this package
starts the `leash` program installed on the machine and reads the journal.

```python
import leashlang

run = leashlang.run("support", "handle", inputs={"ticket": ticket}, role="owner")
if run.waiting:                      # an `ask`: a person must say yes
    q = run.questions[0]
    print(q.message, q.context)
    run = run.answer(q.id, "approve", role="owner")
print(run.outcome, run.result)       # "done", and the workflow's result
```

- `leashlang.run(program, workflow="main", inputs=..., role=..., journal=...)`
  plays until the run is done, fails or waits on a person. `Run.outcome` is
  `done`, `failed`, `waiting` or `cancelled`; `Run.result` is the result (a
  record or a list as Python values), `Run.reason` why it failed,
  `Run.questions` what it waits for, `Run.events` the journal.
- `Run.answer(id, choice, role, value=None)` answers a question and plays on.
  Pass the same `journal` to `run` to go on with a run later, from another
  process.
- `leashlang.check(program)` gives the compiler's errors; `leashlang.test(program)`
  whether its tests pass.

It needs the `leash` program: on the `PATH`, or named by `LEASH_BIN`.
