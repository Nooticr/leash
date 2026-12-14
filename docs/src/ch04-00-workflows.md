# Workflows

A program that uses a model has two kinds of decision in it. Some are the
model's: what to write in a reply, which words sum up a report, whether a
message is a complaint. Others are yours: what happens first, what happens
next, who must say yes before money moves, what counts as finished. Most
agent frameworks hand both kinds to the model and hope. Leash keeps them
apart, and the **workflow** is where your half lives.

A workflow is a named container of steps with a typed result. Its steps are
written in the order they run: compute a value, ask a model for a piece of
work, ask a person, call another workflow, return. The model is asked for its
work *inside* a step, and it never chooses the next one. Whatever it says, the
step after a task is the step written after it in the file.

Because the order is written down, the compiler can turn a workflow into a
**plan** before anything runs: a numbered list of every step, with a
fingerprint. The engine walks that plan and writes each thing it does to a
journal. That is what lets a run stop for three days while a person decides,
resume after a crash without asking a model twice, and be proven afterwards to
have played every step. None of that is possible when the next step is
whatever a model said.

This chapter builds a small order desk that needs no model at all, so that
you can run every listing on your laptop with no key. Agents come in the
[next chapter](ch05-00-agents.md); everything here holds unchanged once they
do.

- [Declaring a workflow](ch04-01-declaring.md) covers the form
  `workflow name(inputs) -> Output { ... }`, `main`, `say`, `return` and
  `yield`, and the settings a workflow carries: its agent, its failure
  policy, its budget.
- [The plan](ch04-02-the-plan.md) shows the plan the compiler makes, the
  journal a run writes, and what the two give you: resuming, answering,
  auditing, and a run that finishes on the version it began on.
- [Calling workflows](ch04-03-calling.md) puts workflows together: `run`,
  workflows written inside others, `start … await`, `spawn`, and tasks
  declared once at the top of a file.
