# Language guide

The reference for the language is [SPEC.md](https://github.com/nooticr/leash/blob/main/SPEC.md).
This guide follows its sections in order. Each chapter begins with short tours
taken from programs in the repository that the test suite keeps compiling, and
ends with the specification's own text on its subject, so nothing here is a
loose paraphrase of the language: where the two differ, the specification is right.

`§` numbers in the text refer to the specification's sections:

| § | Subject | Where in this book |
|---|---|---|
| 1 | A program | [Programs and workflows](programs.md) |
| 2 | Agents | [Agents and models](../agents.md) |
| 3 | Tools and the application's code | [Tools](../tools.md) |
| 4 | Workflow and task | [Tasks and `ensure`](tasks.md) |
| 5 | `ensure`, and types | [Tasks and `ensure`](tasks.md), [Types, values and methods](types.md) |
| 6 | Order, loops and branches | [Order, loops and branches](order.md), [Teams and signals](../teams.md) |
| 7 | Hooks | [Hooks, failures and what the compiler refuses](failures.md) |
| 8 | People and access | [People and approvals](../people.md), [Teams and signals](../teams.md) |
| 9 | Tests | [Tests and evals](../tests.md) |
| 10 | What the compiler refuses | [Hooks, failures and what the compiler refuses](failures.md) |
| 11 | How a task runs | [How a run is played](runs.md) |
| 12 | The server | [Running and deploying](../running.md) |
| 13 | The tools around the language | [CLI reference](../cli.md), [Running and deploying](../running.md) |
| 14 | What this version does not do yet | [Status and limits](../status.md) |
