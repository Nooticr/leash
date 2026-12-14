# People and approvals

An agent workflow does not run alone. Someone starts it, someone follows it,
and at the points that matter someone decides: whether this note is sent,
whether this refund goes out, what the right answer was when the model could
not find it. A program that leaves those people out either asks nothing,
and acts on everything a model says, or asks through some channel the
program cannot see, and then cannot say who said yes to what.

Leash makes people part of the language. A program declares the **roles**
it knows (`owner`, `finance`, `clerk`), says which of them may start,
follow and decide each workflow, and asks them questions as steps of the
plan. A question is not a prompt in a terminal: the run is **parked** on its
journal, no process waits, and the answer may come minutes or days later,
from the command line or the server. Every answer is on the journal, with
the role and the person who gave it.

People come in at three levels, from the most local to the most general:

- an **`ask`** step puts one question to a role, at one point of one
  workflow: approve this note, give me the right category;
- an **approval** in the policy, `approve tool_call shop.refund by
  owner`, puts every call of a tool before a person, whatever workflow or
  agent makes it. A **gate** holds every call to a condition, with no
  person at all;
- an **autonomy rule** says, call by call, how far an agent may go alone:
  refunds up to 20.00 alone, up to 100.00 with the owner told, up to 500.00
  with the owner's yes, and never more. The owner may move those levels
  while the program runs, within bounds the code sets.

The sections:

- [Roles and `ask`](ch09-01-ask.md): `use roles`, `access`, `ask` with
  `Approval` and other answer types, timeouts, `notify`, waiting for days,
  and `leash answer`.
- [Approvals and gates](ch09-02-approvals.md): `approve tool_call ... by`
  in the policy, separation of duties, gates and limits, and policies for
  one agent.
- [Autonomy rules](ch09-03-autonomy.md): `rule ... for` in the policy, the
  levels `auto`, `notify`, `ask` and `never`, what the owner may change, and
  `leash rules`, `approve --always` and `propose rule`.

The examples follow
[`examples/welcome`](https://github.com/nooticr/leash/blob/main/examples/welcome/main.leash)
(a note a person approves),
[`examples/desk`](https://github.com/nooticr/leash/blob/main/examples/desk/main.leash)
(a desk that waits days for its customers) and
[`examples/refund-rules`](https://github.com/nooticr/leash/blob/main/examples/refund-rules/main.leash)
(refunds an agent may give alone).
