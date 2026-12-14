# Tasks and `ensure`

A model asked for a sentence may hand back a sentence, a paragraph, an
apology, the question it was asked, or nothing at all. Most programs that call
a model take whatever comes back and hope. A Leash program says, next to the
request, what the answer must be, and the engine holds the model to it.

The request is a **task**: a goal, written in words for the model, and a typed
result. What the answer must be is one or more **`ensure`** lines: conditions
on the result that the engine checks after the model hands it in. If every
`ensure` holds, the task is done. If one does not, the attempt failed; the
next attempt is told what was refused and why, and the task's failure policy
decides how many more attempts there are and who is told when they run out.
The model never declares itself done. The engine does, by checking.

Not every condition can be computed. "At most forty words" can; "promises
nothing the product cannot do" cannot. For those, a task can ask a model to
judge, preferably another, larger model than the one that wrote. A judge is
a weaker check than a computation, so the language makes you pair it with at
least one computed check, and gives you ways to spend a judge's turns only
where they count: several judges with a quorum, a cheap judge before an
expensive one, judging a sample of runs once a step has earned trust.

Finally, refusals are information. A program can keep what was refused, show
it to the writer next time, and propose, from the record, a new `ensure` that
would have caught it, for its owner to accept or not.

- [Tasks](ch06-01-tasks.md) covers the task: its forms, typed results, short
  tasks, its settings, `unchecked: ok`, and `explore` with `pick`.
- [`ensure`: what done means](ch06-02-ensure.md) covers computed checks,
  `else`, `check` of a tool, checks on a workflow, and how a refusal is fed
  back to the next attempt.
- [Judges](ch06-03-judges.md) covers `ensure judge`, judges named `by`,
  quorums, cascades, sampling, judges shown pictures, and rubrics.
- [Best of N, lessons and learning](ch06-04-learning.md) covers `best of`,
  `lessons` with `learns:` and `teaches:`, and the commands that read finished
  runs: `leash steps`, `leash judges` and `leash learn`.
