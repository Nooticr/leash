# People and approvals

### People

*SPEC [§8](https://github.com/nooticr/leash/blob/main/SPEC.md#8-people-and-access).* Roles are declared, and a workflow says who may start it,
follow it and decide. `ask` stops the run until a person answers.

```
use roles { owner, marketing }

on fail {
  retry 2
  notify owner "The note did not get there"
  abort
}
```

### Rules for every run

*SPEC [§8](https://github.com/nooticr/leash/blob/main/SPEC.md#8-people-and-access).* The policy is written once and holds
everywhere: approvals before a tool call, ceilings on calls, turns and money.

```
policy {
  owner approves crm.add_note within 24h
  at most 20 calls to crm.add_note
  at most 2.00 USD
  at most 20.00 USD per day
}
```

## The specification: people and access

<!-- spec:begin "8. People and access" intro level=3 -->

### 8. People and access

```
autonomy: auto      // runs and goes on
autonomy: notify    // runs, goes on, tells those who decide
autonomy: ask       // waits for approval before running

access {
  run:    [owner, admin]            // who may start it
  watch:  [owner, admin, member]    // who may follow it
  decide: [owner]                   // who answers questions
}
```

`autonomy: notify` and `autonomy: ask` need someone to tell or ask: a
workflow (or a task) that says either, with no `access { decide: [...] }` in
force, is refused by the compiler.

A question (`ask`) offers closed choices: `retry` grants one more attempt,
`provide` lets the person supply the output (held to the same `ensure`),
`abort` stops. `ask` is also a step in its own right:

```
ask owner -> ok: Approval {
  label: "Approve the contacts before sending"
  show:  unique
  timeout 48h then notify admin "Still unanswered"   // or: then abort
}
```

Once the `timeout` has passed, what is written happens once, and the question
stays open (or the run stops, with `abort`). The server looks at waiting runs
every thirty seconds.

A nested workflow may narrow its parent's access, never widen it. A workflow
that starts another with `run` cannot be started by a role the other does not
allow. A `label` is fixed text.

There is no "skipped" state: a step ends `done`, `waiting` or `failed`. A run
that has ended leaves no question open.

<!-- spec:end -->

<!-- spec:begin "The policy: what holds for every run" level=3 -->

### The policy: what holds for every run

```
policy {
  approve tool_call mail.* by owner timeout 24h         // a person says yes to each call
  gate tool_call linkedin.* { require quota.week < 400 } // a condition, everywhere
  limit tool_call mail.* to 20                           // calls per run
  limit total shop.refund.cents to 50000                 // what one input adds up to, per run
  limit turns 300                                        // model turns per run
  limit tokens input 200000                              // tokens the models read, per run
  limit tokens output 20000                              // tokens they write, per run
  limit tokens 250000                                    // both together
  limit money "2.00" USD                                 // per run
  limit money "20.00" USD per day                        // every run together
  limit rounds 5000                                      // a `repeat until` with no `up to`
  limit tool_call mail.send to 40 per hour                // over a window, a key, an agent: below
  limit steps 1000000000                                 // one evaluation (`unlimited` lifts it)
  limit depth 1000000                                    // calls of an `fn` open at once
  tools verified only                                    // no tool that was not verified
  sign journals with JOURNAL_KEY                         // every journal line is signed (§11)
}
```

Each line can also be written as the sentence it is; both spellings are
read, and mean the same:

```
policy {
  owner approves mail.* within 24h
  at most 20 calls to mail.*
  at most 50000 in total for shop.refund.cents
  at most 300 turns
  at most 200000 input tokens
  at most 20000 output tokens
  at most 2.00 USD
  at most 20.00 USD per day
  at most 5000 rounds
  only verified tools
}
```

`ensure` and `rule` judge a result. The policy frames behaviour: it is written
once, at the level of the file, and stands over every workflow and every task
of every run, whatever they say. A program has one policy; files that are
imported add their lines to it. What holds for one agent alone is a `policy
for` that agent (below).

- **`tools verified only`**: the compiler refuses the program while one of the
  tools it lets in is not verified, and names each with what it lacks. A tool
  is verified when it has a contract with a `describe` and an `output`, when
  a test of the program calls it, and, on an MCP server, when it is in
  `tools.lock`. A tool an agent is offered is called in a test by a scripted
  `calls name(…)`; for a tool only the engine calls, `tool name returns …`
  is enough. It
  says the tool is the one a person read and that its shape is held; it does
  not say the service behind it is honest. That is what `approve`, `limit`
  and each task's `ensure` are for.
- **`approve`**: no such call goes out before a person of that role has said
  yes to that very call, tool and arguments. The run waits, and while it waits
  no model is called. On a yes the agent is told which call was let through
  and makes it. On a no the task fails there and then: nothing is sent, no
  model is called to hear it, nothing is tried again, and the failure policy
  tells who it must. Asked again with other arguments, it is another call and
  another question. Asked again with the same arguments after it was
  answered, the person is told it is a call already made. With `timeout`, a question nobody answered in that time
  is a no, said in the engine's name: a run does not wait on a person for
  ever, and a schedule is not held up by one forgotten question.
- **`keep journals 90d`** and **`redact emails, cards after 7d`**: how long
  what a run held is kept, written once for every run. See *What the engine
  fetches, sends and keeps* ([§3](https://github.com/nooticr/leash/blob/main/SPEC.md#3-tools-and-the-applications-code)). A kept version of the program ([§11](https://github.com/nooticr/leash/blob/main/SPEC.md#11-how-a-task-runs)) goes
  when the last journal on it does.
  `keep notes 180d` and `keep carried 30d` say the same of what workflows
  keep between runs ([§8](https://github.com/nooticr/leash/blob/main/SPEC.md#8-people-and-access), *What outlives a run*).
- **`migrate waiting runs auto`** (or `ask`, `never`; `for workflow, ...`):
  what is done with the runs that wait on an earlier version when a new one
  is deployed. See [§11](https://github.com/nooticr/leash/blob/main/SPEC.md#11-how-a-task-runs), *Waiting runs move by themselves when it is provably
  safe*. Nothing said is `never`.
- **`sign journals with JOURNAL_KEY`**: every line of every journal is signed
  with the Ed25519 key held in that variable of the machine, and a run is
  refused where the variable is not set. Journals are chained whether or not
  they are signed; the signature is what shows a journal rewritten whole ([§11](https://github.com/nooticr/leash/blob/main/SPEC.md#11-how-a-task-runs),
  *A journal that shows when it was edited*).
- **`gate`**: the same as a workflow's gate, for the whole program. Its
  condition reads the context and the team's figures, as they stand at the
  moment of the call, and nothing else.
- **`limit tool_call`**: the call one too many is refused to the agent, as a
  gate would. A call is counted by its key: made again after a refused
  attempt or a crash, it is the same call and counts once. A gate that is shut, or a limit that is reached, is not tried
  again: the task fails on it at once.
- **`limit total`** keeps the sum of one whole-number input of one tool over
  the calls of a run: `limit total shop.refund.cents to 50000`. A call that
  would take the sum past the limit is refused as a limit on calls is, and a
  call made again after a crash counts once. The tool must have a contract
  that names that input, of type `Int`, or the compiler refuses the line. A
  `require` ([§3](https://github.com/nooticr/leash/blob/main/SPEC.md#3-tools-and-the-applications-code)) holds one call, this holds the run: together they say a
  refund is at most 200.00, and 500.00 in all.
- **`limit tokens`** counts what the models of one run have read and written,
  as the providers report it, on the same record as turns and money: `input` is
  every token a turn was sent (fresh, read back from the provider's cache, and
  written to it), `output` every token it wrote, a bare number both together.
  It is looked at before each model turn, a judge's included, as the limit on
  turns is: a turn begun is not cut and can take a run past the limit, the
  next is not taken, and the run fails saying which limit and how much was
  spent. The count is of the journal, so it holds across resumes; a turn
  played again from the journal adds nothing. Several lines may be given
  (one per side, one for both); the first reached stops the run.
- **`limit turns`** and **`limit money`** are looked at before each model
  turn, a judge's included: a turn begun is not cut, the next is not taken.
  The count of turns is exact, even with tasks side by side. Money is only
  known once a turn is over, so a run can go past its limit by the turns
  then under way.
  The run fails, says why, and tells those who decide. Money can only be
  limited if it is counted: every agent needs a `price` in that currency.

- **`limit rounds`**, **`limit steps`**, **`limit depth`** are what makes
  computing without a bound safe to leave running: the rounds of a `repeat
  until` with no `up to`, the expressions one evaluation works out, the calls
  of an `fn` open at once. Each takes a number or `unlimited`, and the run
  that reaches one fails there and says which ([§6](https://github.com/nooticr/leash/blob/main/SPEC.md#6-order-loops-and-branches), *Computing without a
  bound*, has the defaults and the reasons). A program with a `repeat until`
  with no `up to` that calls a model, and no `limit turns` of its own, is held
  to 1 000 turns per run.

What is spent is read from the journal, so a limit holds across resumes. A
spawned or scheduled run is a run of its own, with its own count. `limit
money … per day` is the exception, and the one limit for a whole team: every
run of the program adds what it spends to the same total for the day (UTC),
kept on the board beside the journals, and no run takes a turn once the total
has reached the limit. As with the limit per run, a turn under way is not cut.

The compiler refuses a line that could never apply: a tool that does not
exist, a role that is not declared, a currency no agent is priced in.

<!-- spec:end -->

<!-- spec:begin "Rules the owner can adjust" level=3 -->

### Rules the owner can adjust

`autonomy` says how far a whole workflow or task goes alone; `approve` and
`gate` hold every call to a tool the same way. A `rule` in the policy says it
call by call, from what the call is given, and lets the owner move it while
the program runs, without a new version, within bounds the code sets:

```
policy {
  rule refunds for shop.refund {
    auto       when cents <= 2000             // the agent refunds alone
    notify     when cents <= 10000            // alone, and those who decide are told
    ask owner  when cents <= 50000            // a person of that role says yes first
    never      otherwise                      // refused
    owner may change it up to auto when cents <= 20000
  }
}
```

- *What decides a call.* A rule speaks of the calls to the tools its target
  names (a tool, or `set.*`, as `approve` matches). Its arms are read in
  order, and the first whose condition holds decides; a condition reads the
  call's arguments by name, as a tool's `require` does ([§3](https://github.com/nooticr/leash/blob/main/SPEC.md#3-tools-and-the-applications-code)). The last arm is
  `otherwise`, and the compiler refuses a rule without one. The four levels,
  from the loosest: `auto` makes the call; `notify` makes it and tells the
  workflow's `decide` roles (or, with none, the roles that may change the
  rule); `ask <role>` is `approve`: no call goes out before a person of that
  role says yes to that very call, no model is called while the run waits, and
  a no fails the task there and then, not tried again; `never` refuses the
  call as a shut gate does. An arm that cannot be read on a call (a name the
  call does not give) decides it as the strictest arm of the rule.
- *Bounds in the code.* `owner may change it up to auto when cents <= 20000`
  says which role may loosen the rule, the loosest level it may set, and,
  with `when`, for which calls. A rule may have several such lines. What no
  line covers can only be tightened, and a call the code says `never` to stays
  `never` whatever is set. Tightening is always allowed, to the roles of the
  rule's `may change` lines and the roles it asks. The compiler refuses a
  `may change` that names a role not in `use roles`, a ceiling of `never`
  (it lets nothing more), a ceiling no looser than the arms already are, and
  one that reaches calls the code says `never` to: where the arms and the
  bound compare one number of the call, the compiler works out which, and a
  bound with no `when` beside a `never` arm is refused.
- *The setting.* What a person sets lives on the board, beside notes and
  carried work ([§8](https://github.com/nooticr/leash/blob/main/SPEC.md#8-people-and-access), *What outlives a run*): for each rule, what is set now
  and every change (who, when, from what to what, why, by which way), each
  counting one more version. `leash rules <program>` shows each rule as the
  code writes it, what is set now, and its history; `leash rules <program>
  set <rule> <level> [when <condition>] --as ROLE [--reason TEXT]` sets it,
  for the calls the condition holds for (all, without one), and `leash rules
  <program> reset <rule> --as ROLE` gives it back to the code. The server has
  `GET /rules` and `POST /rules/{name}` `{"level", "when"?, "as", "reason"?}`
  (or `{"reset": true, "as"}`), with the same checks. A change looser than
  the role may set is refused, and the message names the ceiling.
- *When it counts.* The setting is read as each call a rule speaks of is
  weighed, so a change counts from the next call. What was used (the level,
  the rule, the arm, whether it came from the code or the setting, and the
  version of the setting) is written on the journal, a line `rule.applied`. A
  call weighed again after a crash, a run played again, and `leash audit`
  read that line: they never read the board. A setting is held to the bounds
  of the version of the program a run is on, call by call: a run parked on an
  older version ([§11](https://github.com/nooticr/leash/blob/main/SPEC.md#11-how-a-task-runs)) is held to that version's ceiling, a new run to the
  newest's.
- *The strictest wins.* A rule, `approve`, a `gate` and a limit each hold
  the call on their own: a call goes out only if every one of them lets it.
  `approve` asks even where a rule says `auto`, and where both ask, both are
  asked (once, when they name the same role). Two rules over one call: the
  stricter decides.
- *"Yes, and from now on".* A person answering a rule's question may answer
  `approve` with `always` (`leash answer RUN ask-id approve --always [--when
  COND]`, or `"always": true` and `"when"` on the server's answers route).
  That lets this call through and sets the rule to `auto` for calls like it:
  those the code puts in the same arm, and those the `when` holds for. It is
  done only if the person holds a role that may loosen the rule that far for
  this very call; otherwise it is refused with the ceiling named, the question
  stays open, and the person may still approve this call alone. `reject
  always` does the opposite: this call is refused, and calls like it are set
  to `never`.
- *In a test.* `rule refunds set auto [as owner] [when cents <= 10000]` and
  `rule refunds reset` change a rule as a person would, held to the same
  bounds (a change out of bounds fails the test): before the run if written
  before the first answer, `later`, signal or `cancel`, else while the run
  waits. `answer settle with approve always [when ...]` answers a rule's
  question so, and `expect rule refunds notify` says at which level the last
  call the rule weighed went. `examples/refund-rules` plays each level.

- *An agent proposes, a person decides.* A step `propose rule refunds auto
  when cents <= 5000 because "thirty refunds this month, none disputed"`
  asks the roles of the rule's `may change` lines, with the change and the
  reason. A yes sets the rule as `leash rules … set` would, held to the bounds
  of whoever said yes; a no sets nothing, and the run goes on either way. The
  step's journal line (`rule.proposed`) says what was proposed, who decided,
  and the version it made. The compiler refuses a proposal nobody could say
  yes to.

What a rule does not do: nothing a run does changes the setting but a
person's yes (to a proposal, or an `always`), and no setting reaches past the
bounds the code writes.

<!-- spec:end -->

<!-- spec:begin "Data in flight" level=3 -->

### Data in flight: `mask`, `deny`, `allow`

`redact emails, cards after 7d` ([§3](https://github.com/nooticr/leash/blob/main/SPEC.md#3-tools-and-the-applications-code), *What the engine fetches, sends and
keeps*) says what a finished run no longer holds. The same detectors say what
a run may *send*: to a model, which reads whatever the prompt holds, and to a
tool, which is given whatever a call carries.

```
policy {
  mask emails, phones before model            // the model reads [email#1]; the engine swaps it back
  deny cards, ssns to model *                 // never sent to a model, whichever
  deny pii to tool *                          // never given to a tool ...
  allow emails to tool crm.*                  // ... but these two, whose work it is
  allow ibans to tool bank.*
  deny ibans to model *
  allow ibans to model local                  // an iban stays on this machine
}
policy for care { mask pii(email, phone) before model as tokens }
```

- *Kinds.* The words are those of `redact`, and the same detectors find them
  (`emails`, `phones`, `cards`, `ibans`, `ssns`): one, a list, `pii` for all
  five, `pii(email, iban)` for some (a kind may be written in the singular).
  `secrets` is the value of a key of the machine ([§3](https://github.com/nooticr/leash/blob/main/SPEC.md#3-tools-and-the-applications-code)): `deny secrets to model
  *` refuses a turn that would send one; a secret is never masked, since
  nothing gives it back.
- *`mask <kinds> before model [as tokens]`.* Each value a detector finds, in
  everything a model is sent (its goal and system text, what it reads, what
  tools answered, what a judge is asked), is replaced by a placeholder that
  names its kind and is the same for the same value: the first address is
  `[email#1]` wherever it is read again, the next `[email#2]`. A placeholder
  is made from what the attempt reads, in the order it reads it, so an
  attempt played again from the journal makes the same ones.
  What the model writes back is read with the real values put back, once,
  where the program needs them and nowhere else: in the arguments of a
  call (the contract, `require`, the policy and the tool see the real value,
  as does the person asked to approve), and in the result it hands in (its
  `ensure`s read the real value). A placeholder that stands for no value the
  attempt was shown is not a value: the call is refused and the model told
  (`tool.denied`, reason `placeholder`). `as tokens` is the only way of masking
  there is, and may be said.
- *`deny <kinds> to model <door>`.* The turn that would send the data is not
  made, and the attempt fails there as a shut gate does (it is not tried
  again): `data.denied`, with the kinds and how many, never the values. A door
  is `*` (every agent's model), an agent (and the agents that start from it),
  or `local`, the models that run on this machine (`provider: local`). What is
  masked is not looked for: after `mask`, nothing of the kind is left.
- *`deny <kinds> to tool <glob>`.* A call whose arguments hold the data is
  not made, and not put before a person: `tool.denied` with the reason
  `data`, and the attempt fails as a shut gate does. It reads the values the
  tool would be given, which is the restored ones. It holds for the engine's
  own `call` and `check` as for an agent's calls.
- *`allow`.* An exception to a `deny` written in the same place: `allow
  emails to tool crm.*` beside `deny pii to tool *`. The compiler refuses an
  `allow` with nothing to be an exception to.
- *Beside an agent.* The lines may be written in a `policy for <agent>` ([§8](https://github.com/nooticr/leash/blob/main/SPEC.md#8-people-and-access),
  *Policy for one agent*), where `to model` is that agent's own. The strictest
  holds: an agent's `deny` adds to the program's, an agent's `allow` is an
  exception to its own `deny` only, and its `mask` adds to the program's. A
  policy for an agent can tighten and never loosen.
- *At compile time.* Fields, inputs and tools can say what they hold, written
  after the type as `untrusted` is: `email: Text pii(email)`, `iban: Text
  pii(iban)`, `token: Text secret`, `-> Customer pii` on a tool's contract.
  The compiler follows them through the program, name by name, as it follows
  untrusted text ([§3](https://github.com/nooticr/leash/blob/main/SPEC.md#3-tools-and-the-applications-code)): a `call` that gives a tool a value that holds a kind it
  is denied, and a task that reads one and is offered such a tool, are
  refused. What a value is made from carries what it holds, a closed value
  (a `Bool`, a choice) carries nothing, and `.vouch` says in words that a
  value holds none. This is the compiler's part, and it is a floor: the
  engine looks at every call and every turn at run time, since a name cannot
  tell what a customer typed into a free text, which only a detector can.
  What is not followed at compile time is which agent's model reads a value:
  that is held when the turn is made.
- *The journal.* `agent.turn` keeps `sent`, the masked words of what the turn
  added to the prompt; `data.masked` `{turn, agent, kind, n, values}` says
  how many occurrences of a kind the turn sent as placeholders and how many
  different values there are; `data.denied` and `tool.denied` say what was
  refused. The raw values stay in the places `keep` and `redact` already
  govern (the task's goal, the calls and answers of tools). A run played
  again reads these lines and sends and calls nothing; the audit finds a
  placeholder left in a call's arguments, which no run makes.
- *What it does not do.* It reads text by what it looks like, as `redact`
  does: a name, an address of a house, a customer number it has no detector
  for pass. A model that is told a value in words (`the first customer`) is
  not stopped from saying it. A handler is the application's own code and is
  given the whole scope of its hook: the policy does not read it. `leash policy
  show` prints the lines.

<!-- spec:end -->
<!-- spec:begin "What a policy would have done" level=3 -->

### What a policy would have done: `leash policy check`

A change to the policy is a change to what agents may do. Replay calls nothing:
every call a run made, and every answer it was given, is in its journal. So a
policy can be put to the journals of runs that really happened before it is
adopted:

```
leash policy check new.leash --against runs/
leash policy check new.leash --against runs/r41.jsonl,runs/r42.jsonl --format json
```

`--against` is a folder of journals (found to a depth of three), or journals
separated by commas. For each call a run made, or was refused, the command
weighs the program's `approve`, `gate`, `limit` and `rule` lines as the engine
does (the gates first, then the limits on calls, then who must say yes, then
the rules) and says what each would do now against what happened:

| Fate | Meaning |
|---|---|
| `let through` | nothing in the policy holds the call |
| `notified` | a rule at `notify`: it goes, and those who decide are told |
| `asked` | a person of a role must say yes first (`approve`, or a rule's `ask`) |
| `refused` | a gate that does not hold, a limit reached, a rule at `never` |

Nothing is played: no model is asked, no tool is called, no journal is written
to. The output is a count of calls by what happened and what would happen now
(`let through -> refused  5`), then each call that would be treated
differently, with the journal and the event it is, its arguments, and the
reason, then and now. `--format json` has the same, call by call, for a
review or a pipeline. The command exits 1 when any call would be treated
differently, or a run would have been stopped by a limit; 0 when none would.

- *What is counted.* A limit on calls or on a total counts the calls the new
  policy would have let through before the call, in the order the run made
  them: a call it would have refused did not happen, and does not count. A
  call counted twice in a journal (made again after a crash) counts once.
- *Limits on the whole run.* `limit turns` and `limit money` (per run) say
  where the run would have stopped: before which model turn, and which later
  calls would never have been made (they are marked, and left out of the
  counts of changes). `limit money … per day` counts every run of a day
  together and is not replayed; the report says so.
- *The rules' settings.* A rule's setting lives on the board ([§8](https://github.com/nooticr/leash/blob/main/SPEC.md#8-people-and-access), *Rules the
  owner can adjust*). If the folder holds `board.json` its settings are read
  and held to the bounds of the program as it is now, and the report says so;
  `--settings code` puts the code's own arms alone, `--settings board` insists
  on a board.
- *What a gate reads.* A policy gate reads the context and the team's figures.
  The journal holds the context the run was given, the figures as it began,
  and each `post` it made; that is what the gate reads here. A gate that reads
  something the journal does not hold is not guessed: the call is listed apart
  as one the journal cannot settle.
- *Arguments on record.* A call a policy refused before the call was made has
  its arguments in the `gate.blocked` line from this version on; in an older
  journal it is listed, but a rule or a total that needs its arguments cannot
  be settled for it, and is said so. Calls to `check` tools of an `ensure` and
  `autonomy` of workflows and tasks are not part of the policy and are not
  replayed.
- *Runs on other versions.* A journal from an earlier version of the program is
  put to the program given, whatever plan it was played on: the point is to ask
  what the policy as it is now would have done.

<!-- spec:end -->

