## Failures

A failure retries, then notifies or asks a declared role. The compiler refuses an `on fail` that tells nobody.

### on fail

Where a program writes none, a task is tried three times, then the run fails with its reason and whoever started it is told. `on fail` can sit on a workflow, an agent or a task. The nearest one plays.

_a plain on fail_

```leash
on fail {
  retry 2
  ask owner "The note is not getting there" { retry | provide | abort }
}

on fail { retry 2 then escalate to senior then notify owner "…" then abort }
```

`escalate to` hands the task to another agent, whose own `on fail` plays from there.

### Failure kinds

A credential that lapsed, a service that is briefly down and a call that was written wrongly are not mended the same way. The engine reads each failure of a tool or a model into one of eight kinds, and `on fail` can say what each does.

_on fail by kind_

```leash
on fail transient { retry 3 backoff 2s }
on fail auth      { ask owner "Reconnect {source}" { retry | abort } }
on fail quota     { wait 1h  retry }
on fail validation, capability { notify owner "{failed_tool}: {failure_reason}"  abort }
on fail { retry 2  notify owner "…"  abort }          // every other failure
```

- `transient`: Passing: asked again later, it works. (408, 425, any 5xx; a timeout, a reset connection, "overloaded")
- `auth`: The credential is missing, expired or refused. (401, 403, 407; "unauthorized", "token expired")
- `quota`: A limit is reached. There is room later, not now. (402, 429; "rate limit", "too many requests")
- `validation`: The call was malformed: the same call fails the same way. (400, 409, 413, 415, 422; "missing required")
- `capability`: The tool cannot do this. (404, 405, 410, 501; "not supported", "unknown tool")
- `unavailable`: The tool is not connected, or its server is not there. ("not connected", connection refused, host not found)
- `output`: The model's own result was refused: wrong type, or an `ensure` that does not hold. (the engine, not a service)
- `other`: None of these: a gate that is shut, a person's no, a policy limit.

The status is read first, then the words. The kind is on the journal, in `leash status`, and in the trace as `leash.failure.kind`. A message in an `on fail` can read `failure`, `source`, `failed_tool`, `failure_status` and `failure_reason`.

- **Sections.** In a section, in order: `retry n` with `backoff 2s`, `wait 1h`, then `notify`, then one `ask` or `abort`. `wait` and `backoff` hold the work before each retry; a hold of more than five minutes parks the run.
- **Which one plays.** The nearest level with a section for the kind, else its plain `on fail`. A section in a workflow does not take a task's plain `on fail` from it.
- **One question per source.** An `ask` in a section is put once for the kind and source, however many tasks meet the failure.
- **A tool that is not connected is not called again** in that run.

### A tool can say how its failures read

_fails_

```leash
tool add_note(id: Int, text: Text) -> Text once post "/notes/{id}" "Add a note."
  fails 409 as ok                       // the note was already there: that is the answer
  fails "plan limit" as quota
  fails 423 as transient
```

### The engine's own retries

A service that answers 429, 500, 502, 503 or 529 is asked again by the engine itself before the run hears of it: up to six tries of an `api` tool, four of a model. That is the transport's patience. An `on fail transient` with `backoff` is for the longer wait that follows.

### Hooks

`before`, `after`, `on event`, `on fail` and `gate` hold for everything a workflow contains. `on error` and `on finalize` hold for the workflow that declares them. `on cancel` plays when the run is told to stop, and holds only `log`, `notify` and `call`. `on error` observes a failure; it does not turn it into a success.
