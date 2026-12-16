# Calling Leash from Python

A Python application can hand its critical workflows to Leash and keep the
rest of its code as it is. The `leashlang` package, in the repository's
`python/` folder, starts the `leash` program installed on the machine and
reads the journal it writes: Leash checks, plays and records the run; Python
gets the result, or the question a person must answer.

```python
import leashlang

run = leashlang.run("support", "handle", inputs={"ticket": ticket}, role="owner")
if run.waiting:                      # the workflow asked a person
    q = run.questions[0]
    print(q.message, q.choices, q.context)
    run = run.answer(q.id, "approve", role="owner")
print(run.outcome, run.result)       # "done", and the workflow's result
```

- **`leashlang.run(program, workflow="main", inputs=..., role=..., journal=...)`**
  plays a workflow of the program in the folder `program` until it is done,
  fails or waits on a person. `run.outcome` is `"done"`, `"failed"`,
  `"waiting"` or `"cancelled"`. `run.result` is the workflow's result, a
  record or a list read as Python values; `run.reason` says why it failed;
  `run.questions` lists what it waits for (each with its `id`, `roles`,
  `message`, `choices` and `context`); `run.events` is the journal, a line
  each.
- **`run.answer(id, choice, role, value=None)`** answers a question
  (`approve`, `reject`, `retry`, `provide`, `abort`) and plays the run on.
  A run that waits can be picked up later, from another process, by giving
  the same `journal` to `leashlang.run`.
- **`leashlang.check(program)`** gives the compiler's errors (`[]` when the
  program is sound); **`leashlang.test(program)`** says whether every test
  of the program passes. A program the compiler refuses raises
  `leashlang.LeashError` from `run`, with what it said.

The package needs the `leash` program, on the `PATH` or named by
`LEASH_BIN`. Install it from the repository's `python/` folder with
`pip install ./python`.
