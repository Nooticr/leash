# Failures

A task can fail. Its model may hand in an answer that no `ensure` accepts, try
after try. The model's server may be down. A tool may refuse a call because a
token expired, or because the account has used its quota for the day. None of
this is a bug in your program: it is what happens to work that depends on
models and on other people's services. The question is not whether a task
fails, but what happens next.

In many agent frameworks the answer is an exception that someone forgot to
catch, a log line nobody reads, or a loop that keeps calling the model until
the bill is noticed. Leash takes the opposite view: **a failure must always
reach someone**. Every task has a failure policy, written or not, and every
policy that ends the run tells a person or asks one. A program where a run
could fail so and nobody be told does not compile; only `skip`, which goes on
without the result, may be silent, and the result is `none` then for all to
see. When you write no policy at all, the engine's
own applies: two more attempts, then the run fails and whoever started it is
told why.

You write the policy with `on fail`. It says, in the order it is played, how
many more attempts a task gets, which larger agent takes over when the first
gives up, who is told, and whether a person decides what happens next. It can
also treat failures differently according to their kind: an expired
credential is not mended the way a passing outage is, and retrying a call
that was written wrongly only fails it again the same way.

Around the failure policy sit the other *hooks* of a workflow: small blocks
that observe the run as it goes (`before task`, `after workflow`, `on event`)
and as it ends (`on error`, `on finalize`, `on cancel`), and that tell people
or call your application. They change nothing in the run; they make sure the
people and systems around it hear what it did.

This chapter has three sections:

- [`on fail`](ch10-01-on-fail.md) writes a failure policy step by step:
  `retry`, `escalate to`, `notify`, `ask` and `abort`, where a policy may be
  written and which one plays, what the compiler refuses, and the hooks that
  observe a workflow's end.
- [Kinds of failure](ch10-02-kinds.md) shows how the engine sorts each
  failure into one of nine kinds, how `on fail transient`, `on fail auth`
  and the others give each its own handling, with waits and backoff, and why
  a tool that is not connected is left alone for a while.
- [Putting right what was done](ch10-03-undo.md) takes back the hotel when the flight
  cannot be had: `undo`, which is played when a workflow fails or is stopped, the last
  thing done first.
