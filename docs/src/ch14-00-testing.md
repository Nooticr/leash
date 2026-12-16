# Tests and evals

A Leash program has two kinds of parts. Some are the program's own: the
order of the steps, the branches, the checks, who is asked what, which tool
is called with which values, what happens when something fails. Others are
the models': what a task hands in, whether a judge says yes. The first kind
does the same thing every time it is given the same inputs. The second does
not, and costs money and time each time it is asked.

So the two are measured apart, with two tools of the language.

A **test** checks the program's part. It plays a whole run on the real
engine, with the same plan, the same `ensure` checks, the same hooks and the
same journal as a real run, but with what the models and the people say
written into the test. No model is asked, no key is needed, no network is
reached. A test runs in milliseconds, gives the same answer every time, and
can therefore guard every change you make, in your editor and in CI. When a
test fails, the program is wrong, not the model.

An **eval** measures the models' part. It plays a workflow on the real
models, on a set of cases you chose, as many times as you ask, and scores
each run: how often the result was right, what the runs cost, how long they
took. When an eval misses, you learn something about a model, a prompt or a
check, and you can compare several models on the same cases before you
choose one.

You reach for a test first, for every workflow: it is cheap and it pins down
what the program promises. You reach for an eval when the question is "is
this model good enough for this job, and at what price?", typically before
you ship, when you change a model, and when you change the words a task is
given.

This chapter builds both around the support desk used throughout the
shipping part of the book: a workflow that reads a customer's message, looks
up the order, asks the owner before it refunds anything, and answers the
customer.

- [Tests](ch14-01-tests.md) writes the desk's tests: scripted answers, the
  outcomes a run can have, time going by, and what `leash test` says about
  checks that would let a wrong result through.
- [Evals](ch14-02-evals.md) plays the same desk on real models: cases,
  scores, `at least`, eval templates, several models side by side, and how
  to read the report.
- [Debugging](ch14-03-debugging.md) plays a test, or a run, step by step in
  the editor: breakpoints, stepping into a workflow, the values where the
  run stands, and the questions of a run answered from the debug console.
