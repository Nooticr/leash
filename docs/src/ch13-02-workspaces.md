# Workspaces and the organisation

A [team](ch11-00-teams.md) is the workflows of one program: they share its
agents, roles, policy and board. That is right for a few workflows with one
owner. It is wrong for a shop whose care staff, finance and warehouse each
have their own tools, their own rules about money, their own people to ask,
and their own release schedule. Put them in one program and the finance
policy is one typo away from the care agent; split them into unrelated
programs and nobody checks that what one says, another hears.

A **workspace** is the middle ground, as a Cargo workspace is for crates.
It is a folder with a `workspace.leash` that lists its *members*. Each member
is a program of its own, in a folder of its own, with its own agents, roles,
policy, notes, tests and runs, and is run alone exactly as any program is.
What a member makes `public` is its contract with the others; what it takes
from another, it names with `use`; and the compiler checks that the whole
organisation fits together.

This section starts from the workspace that `leash new` writes, breaks it in
the ways the compiler catches, serves it, and then reads the larger
[`examples/org`](https://github.com/nooticr/leash/tree/main/examples/org/).

## A workspace to start from

```bash
$ leash new --workspace studio
created studio/workspace.leash
created studio/employees/writer/main.leash
created studio/employees/editor/main.leash
created studio/.gitignore
  leash check studio              the members, and how they fit together
  leash test studio               every member's tests: no model, no key, no network
  leash org studio                how the whole organization works (--format mermaid|json)
  leash serve studio              all members in one process, each with its own folder of runs
```

### The workspace file

*Listing 13-8: studio/workspace.leash*

```leash,fragment
// An organization: each member is a program of its own, in a folder of its
// own, and runs alone as any program does. What passes between them is a
// signal, typed and on record, and nothing else.
//
//   leash check .    the members, and how they fit together
//   leash test .     every member's tests
//   leash org .      how the whole thing works
//   leash serve .    all of them in one process

workspace studio {
  goal:    "Drafts are written, then reviewed"
  members: ["employees/writer", "employees/editor"]
}
```

The form:

```leash,fragment
workspace <name> {
  goal:    "<what the organisation works towards>"
  members: ["<folder>", ...]
  outside: [<signal>, ...]
}
```

- `goal` is for the people who read `leash org`.
- `members` lists folders, each holding a `main.leash`. A member is named by
  the last folder of its path: `employees/writer` is `writer`. Two members of
  one name are refused.
- `outside` (optional) lists the signals that no member says and the world
  does: a storefront's web hook, a contact form, `leash emit`.

The file is Leash, read by the same compiler, not a second format. It is not
a program: `leash check`, `test`, `org`, `serve` and `emit` take the
workspace folder; every other command takes a member, which is a program.

### The members and their contract

*Listing 13-9: studio/employees/writer/main.leash*

```leash
// The writer says when a draft is ready. What a member makes `public` is its
// contract with the others: the signal, and the type it carries.

public type Draft { title: Text, words: Int }

public signal draft_ready: Draft

workflow write(title: Text = "Notes") -> Text {
  let draft = Draft { title: title, words: 120 }
  say "draft ready: {title}"
  emit draft_ready(draft)
  return title
}

test "a draft is written and said to be ready" {
  run write(title: "Spring menu")
  expect done
  expect emitted draft_ready
}
```

*Listing 13-10: studio/employees/editor/main.leash*

```leash,fragment
// The editor reviews each draft the writer says is ready. `use` names what
// it takes from another member: only what that member made `public`.

use roles { editor }
use writer { draft_ready }

workflow review(draft: Draft) -> Text {
  on signal draft_ready as editor
  say "reviewing {draft.title} ({draft.words} words)"
  return "reviewed: {draft.title}"
}

test "a draft is reviewed" {
  run review(draft: Draft { title: "Spring menu", words: 120 }) as editor
  expect done
  expect result == "reviewed: Spring menu"
}
```

(The writer is a whole program and is checked as one; the editor reads from
the writer, so it is checked only inside its workspace.)

The contract between the two is three lines:

- **`public signal draft_ready: Draft`** and **`public type Draft`** in the
  writer: what it lets the others hear, and the shape of it. In a member,
  `public` on a signal or a type is what other members may name; the rest is
  the member's own. A workflow is never part of the contract: members do not
  start each other's workflows, they hear each other's signals.
- **`use writer { draft_ready }`** in the editor: what it takes. The form is
  `use <member> { <public signal or type>, ... }`. A signal comes with its
  type, and with the types that type is made of, so `Draft` needs no `use`
  of its own. The names stay plain: `draft_ready`, `Draft`.

What `use` brings in is the writer's own declaration, not a copy. The two
sides of a signal hold the same type because they hold the same declaration,
so they cannot drift apart. Two members may `use` each other.

A member can share a type that takes types and the functions that work on its
shapes, so that the whole organisation formats a price one way:

```leash,fragment
// money/main.leash: a member with no workflow, a library
public type Page<T> { items: List<T>, next: Text? }
public type Price { cents: Int, currency: Text }
public fn units(cents: Int) -> Text = "{cents / 100}.{cents % 100}"
public fn shown(p: Price) -> Text = "{units(p.cents)} {p.currency}"

// care/main.leash
use money { Page, shown }
workflow quote(p: Page<Price>) -> Text { return shown(p.items.first ?? Price { cents: 0, currency: "EUR" }) }
```

`Page` crosses as it is written, and each member makes its own `Page<Price>`
of it. `shown` crosses with what it is made of: `Price`, and `units`, which it
calls. A function that calls one its member keeps private is refused where it
is taken, since the helper would become a name of every program that uses it.

A method goes wherever its type goes, from one member to another as within one
program. A rule that is a condition is shared like a function, and a trait is
shared by name:

```leash,fragment
// money/main.leash
public type Price { cents: Int, currency: Text }
public fn units(cents: Int) -> Text = "{cents / 100}.{cents % 100}"
impl Price { fn label(self) -> Text = "{units(self.cents)} {self.currency}" }
public rule cheap(p: Price) = p.cents < 1000

// care/main.leash
use money { Price, cheap }
workflow quote(p: Price) -> Text { return if cheap(p) { p.label() } else { "ask us" } }
```

`Price` comes with `label`, and `label` with `units`, which must be public for
the same reason as before. A type that answers to a trait (`impl Describe for
Price`) brings the trait, which must be public too. Each member's code calls
the methods its own program would give it: those its member writes, and those
that come with a type or a trait. A method on a type the member does not
declare, such as `impl Text { fn shout(self) ... }`, goes with the code of its
member that calls it, and only that code calls it: `care`'s own code does
not, and if `care` writes a `shout` for `Text` too, or takes code from another
member that gives `Text` one, each piece of code still calls its own member's.
To let the others call a method on `Text`, put it in a public trait. The
methods that go with code are found by the names it calls, on whatever value:
those of the code's member are candidates, and what each calls comes only if
it is kept. If one cannot cross (it, or what it calls, uses something its
member keeps private, or a name `care` declares too), it is left out, and only
if the code really calls it does `care` hear of it, at the call, with the
member that wrote it and why it stayed. No checker is asked, so members may
use each other, through any number of others, and a member with an error of
its own still gives what it makes public: what each call reaches is the same
either way. A ring is read together until nothing more comes. `care`'s own
`label` for `Price` is the one `care`'s code calls, and `money`'s code still
calls `money`'s; two members that each give `Price` a `label` with the type or
a trait are refused, with both named, and a type answers to a trait once in a
program.

A rule of a policy (`rule refunds for payments.refund { ... }`) does not
cross. It speaks of its member's tools and roles, and what the owner sets of it
is kept on that member's board; each member writes its own. Nor does a set of
house `rules`, which may `check` its member's tools.

A lock is shared too: with `public lock account(id: Text)` in one member and
`use finance { account }` in the others, one run of them all is at an account
at a time. [Locks](ch12-04-locks.md#held-by-several-programs) says where it is
held, and what happens when the network is cut.

```bash
$ leash check studio
ok: workspace studio: 2 member(s), 1 signal(s), 1 between members
  writer: 1 workflow(s), 0 agent(s), 1 test(s) in 1 file(s)
  editor: 1 workflow(s), 0 agent(s), 1 test(s) in 1 file(s)
$ leash test studio --holes off
writer:
  ok    a draft is written and said to be ready  (6 events)
editor:
  ok    a draft is reviewed  (5 events)
2 test(s) in 2 member(s), 0 failed
```

A member's test plays that member alone. `expect emitted draft_ready` holds
when the run said the signal, whether or not anything in the member
listens: the listener is another program.

## What the compiler checks across members

`leash check` on a workspace checks every member, then how they fit. Each
check below is the real message, from the studio broken one way at a time.

A public signal that carries a type that is not public, which the others
could not read:

```text
studio/employees/writer/main.leash:6:15: member `writer`: public signal `draft_ready` is a Draft, and `Draft` is not public: the members that use the signal could not read what it carries. Write `public` before `Draft`
```

A `use` of a name the other member does not make public, or does not have:

```text
studio/employees/editor/main.leash:5:1: `use writer { Note }`: member `writer` declares no signal, type, rubric, fn, rule, trait or lock `Note` (it makes public: Draft, draft_ready)
```

A signal a member hears that no member says, and that `outside` does not
list. Here the writer no longer emits `draft_ready`:

```text
studio/employees/editor/main.leash:8:13: member `editor`: workflow `review` (on signal) hears `draft_ready`, and no member of workspace studio says it (it is declared by `writer`). A member must `emit draft_ready`, or studio/workspace.leash must list it in `outside: [draft_ready]` if it comes from outside (a webhook, `leash emit`)
```

A member that declares a name itself and also takes another by it:

```text
studio/employees/editor/main.leash:5:14: this program declares `draft_ready` itself, and `use writer` brings in another: rename one of them, or take the one `writer` declares and drop this program's own
```

A member that is not there:

```text
studio/workspace.leash:12:64: member `designer`: there is no program at "employees/designer" (no studio/employees/designer/main.leash)
```

And **a ring of signals across members**. The editor asks for changes with a
signal of its own, `changes_asked`, and the writer, on hearing it, says
`draft_ready` again, which begins a review, which asks for changes:

*Listing 13-11: the editor asks for changes (studio/employees/editor/main.leash)*

```leash,fragment
use roles { editor }
use writer { draft_ready }

public signal changes_asked: Draft

workflow review(draft: Draft) -> Text {
  on signal draft_ready as editor
  emit changes_asked(draft)
  return "reviewed: {draft.title}"
}
```

*Listing 13-12: the writer rewrites on request (studio/employees/writer/main.leash)*

```leash,fragment
use roles { writer }
use editor { changes_asked }

public type Draft { title: Text, words: Int }

public signal draft_ready: Draft

workflow write(title: Text = "Notes") -> Text {
  emit draft_ready(Draft { title: title, words: 120 })
  return title
}

workflow rewrite(draft: Draft) -> Text {
  on signal changes_asked as writer
  emit draft_ready(draft)
  return draft.title
}
```

```text
studio/employees/editor/main.leash:8:8: the signals between the members of workspace studio form a ring: `editor.review` says `changes_asked` (studio/employees/editor/main.leash:8), which begins `writer.rewrite`; `writer.rewrite` says `draft_ready` (studio/employees/writer/main.leash:15), which begins `editor.review`; and so on, without end. A signal that leads back to the workflow that said it would begin runs for ever
```

The message follows the ring from workflow to workflow. Inside one program,
the same ring is refused as [Signals](ch11-01-signals.md#what-the-compiler-refuses)
showed. A real review loop needs a way out that the compiler can see: a
condition, or a person.

What is allowed: a signal a member says that nobody hears. It is on record,
as in a program, and a member added later may listen.

## Running an organisation

### A member alone

A member is a program, and runs alone:

```bash
$ leash run studio/employees/writer write title="Spring menu"
```

```text
#1    1             write            run.started         write  plan 2ccc95e217cd…
#2    1             write            workflow.started    
#3    1.1           say              said                draft ready: Spring menu
#4    1.2           draft_ready      signal.emitted      {"title":"Spring menu","words":120}  -> nobody listens
#5    1             write            workflow.done       
#6    1             write            run.done            Spring menu
-- done
"Spring menu"
```

Run alone, the writer's signal reaches the listeners of its own program, and
there are none: the editor is not running. What a member `use`s is still read
from the workspace around it. A single file of a member's folder read on its
own (`leash test studio/employees/writer/scratch.leash`, or opened in an
editor) is a program of its own, and takes what its own `use`s say, not what
the writer's `main.leash` takes; `leash check` on that file checks the
writer's whole program, as it does for any file of a program. A program that `use`s a member and is in no workspace is refused.

### All of them: `leash serve`

`leash serve` on the workspace runs every member in one process, on one
address:

```bash
$ leash serve studio --port 7741 --runs sruns
leash: serving workspace studio: 2 member(s) on http://127.0.0.1:7741  runs in sruns/<member>  (no LEASH_TOKEN: open to anyone who can reach it)
leash: member `writer`: 1 workflow(s)  plan 2ccc95e217cd  http://127.0.0.1:7741/members/writer/
leash: member `editor`: 1 workflow(s)  plan 16c5b1f69047  http://127.0.0.1:7741/members/editor/
```

Each member answers as a server would, under `/members/<name>/`. Start a
draft at the writer:

```bash
$ curl -s -X POST http://127.0.0.1:7741/members/writer/runs \
    -H 'Content-Type: application/json' -d '{"workflow":"write","inputs":{"title":"Spring menu"}}'
{"id":"r1a27620dda2000","workflow":"write","plan":"2ccc95e217cd0d5385cc0eaf9df031cacbe993587675545fa39b407a378cb47f"}
```

and the editor's run, begun by the writer's signal, is in the editor's own
folder:

```bash
$ find sruns -name "*.jsonl"
sruns/editor/sig-draft_ready-cdb79f5a87b55bb6-review.jsonl
sruns/writer/r1a27620dda2000.jsonl
$ leash status sruns/editor/sig-draft_ready-cdb79f5a87b55bb6-review.jsonl studio/employees/editor
```

```text
plan 16c5b1f69047   run: done   5 event(s)
version: the newest
begun by: signal draft_ready, from member writer (run 1a27620dda4-219d-0 at step 1_2)
cost: 0 model turn(s), 0 tokens in, 0 out, 0 tool call(s), 0 attempt(s) refused, 0.0s busy
1              ✓ review  done
```

**Each member keeps its own folder** of journals, `<runs>/<member>/`, with
its own inbox, board and kept versions, so its replay, its audit and its
retention are what they would be for a program served alone. A signal one
member emits is handed to the members that hear it as one from outside is:
kept in the receiver's inbox, under an id made from the emitting member, run
and step. A step played again after a crash hands the same signal over and
begins nobody a second time.

The server also answers `/org` (the data of `leash org`), `/members`, and
`POST /signals`, which tells every member that hears the signal.

### A signal from outside

`leash emit` on a workspace tells every member that hears the signal, each
in its own folder:

```bash
$ leash emit studio draft_ready --as editor --value '{"title":"Autumn menu","words":300}' --runs eruns
editor:
began review as editor: eruns/editor/sig-draft_ready-ea44fa97d602c1af-review.jsonl
```

Members can also run on different machines, their signals going through
NATS (`leash serve <member> --transport nats://host:4222`); the program does
not change. [NATS and several machines](ch16-02-nats.md) covers it.

## The whole organisation: `examples/org`

[`examples/org`](https://github.com/nooticr/leash/tree/main/examples/org/)
is a small online shop with four members:

```text
workspace.leash
shared/types/main.leash         a member with no workflow: the shapes the others read
employees/care/main.leash       answers customers
employees/finance/main.leash    bills orders, pays refunds, under a rule the owner adjusts
employees/shipping/main.leash   packs what is paid
```

*Listing 13-13: examples/org/workspace.leash*

```leash,fragment
workspace shop {
  goal:    "Customers are answered, billed and shipped to, and nobody is refunded more than the owner allows"
  members: ["shared/types", "employees/care", "employees/finance", "employees/shipping"]

  // What the outside world tells the shop (a storefront's webhook, a contact
  // form): said by no member, begun by `POST /signals` or `leash emit`.
  outside: [order_placed, complaint_received]
}
```

`shared/types` declares `Customer`, `Order` and the signal `order_placed`,
and has no workflow: a member with no workflow is a library. Finance takes
what it needs and says what it lets others hear:

*Listing 13-14: the contract of finance (examples/org/employees/finance/main.leash, in part)*

```leash,fragment
use roles { owner, billing }

use types { order_placed }
use care  { refund_requested }

public type Payment {
  order:    Text
  customer: Customer
  cents:    Int
}

public signal order_paid:     Payment
public signal refund_issued:  Refund
```

Care and finance use each other: care says `refund_requested`, finance hears
it and says `refund_issued`, which care hears. That is not a ring, because
the two workflows are different and neither leads back to itself.

`leash check examples/org` checks all four, and how they fit:

```text
ok: workspace shop: 4 member(s), 6 signal(s), 4 between members
  types: 0 workflow(s), 0 agent(s), 0 test(s) in 1 file(s)
  care: 4 workflow(s), 1 agent(s), 6 test(s) in 1 file(s)
  finance: 3 workflow(s), 1 agent(s), 6 test(s) in 1 file(s)
  shipping: 1 workflow(s), 1 agent(s), 2 test(s) in 1 file(s)
```

and `leash test examples/org` plays the fourteen tests of the members, with
no model.

### `leash org`: how the whole thing works

`leash org` says, on one page, what each member has (agents and their
models, roles, its public contract and what it uses), what each workflow
does (the signals it hears and says, where it asks a person, its schedules),
the rules the owner may adjust, and, at the end, every signal with who says
it and who hears it:

```bash
$ leash org examples/org
```

```text
organization shop  (4 member(s), examples/org)
goal: Customers are answered, billed and shipped to, and nobody is refunded more than the owner allows

types  (shared/types)  shared: no workflow, only what the others read
  public:    signal order_placed, type Customer, type Order

care  (employees/care)
  agents:    writer (anthropic claude-haiku-5-5)
  roles:     owner, support
  public:    signal refund_requested, type Refund
  uses:      order_placed, Customer from types
  uses:      order_shipped from shipping
  uses:      refund_issued from finance
  workflow confirm
    agent:    writer
    hears:    order_placed (on signal as support)
  workflow announce
    agent:    writer
    hears:    order_shipped (on signal as support)
  workflow triage
    agent:    writer
    hears:    complaint_received (on signal as support)
    says:     refund_requested
  workflow apologise
    agent:    writer
    hears:    refund_issued (on signal as support)

finance  (employees/finance)
  agents:    clerk (anthropic claude-sonnet-5-5)
  roles:     billing, owner
  public:    signal order_paid, signal refund_issued, type Payment
  uses:      order_placed from types
  uses:      refund_requested from care
  workflow bill
    hears:    order_placed (on signal as billing)
    says:     order_paid
    asks:     owner  "Bill this large order?"
  workflow refund
    agent:    clerk
    hears:    refund_requested (on signal as billing)
    says:     refund_issued
  workflow close_day
    schedule: cron "0 18 * * 1-5" zone "Europe/Paris" as owner
  rule refunds for payments.refund: auto cents <= 2000, notify cents <= 10000, ask owner cents <= 50000, never otherwise; may change: owner up to auto when cents <= 20000

shipping  (employees/shipping)
  agents:    packer (anthropic claude-haiku-5-5)
  roles:     owner, warehouse
  public:    signal order_shipped, type Shipment
  uses:      order_paid from finance
  workflow pack
    agent:    packer
    hears:    order_paid (on signal as warehouse)
    says:     order_shipped

signals (who says it -> who hears it)
  complaint_received : Complaint  [care]
    outside -> care.triage (as support)
  order_paid : Payment  [finance, public]
    finance.bill -> shipping.pack (as warehouse)
  order_placed : Order  [types, public]
    outside -> care.confirm (as support), finance.bill (as billing)
  order_shipped : Shipment  [shipping, public]
    shipping.pack -> care.announce (as support)
  refund_issued : Refund  [finance, public]
    finance.refund -> care.apologise (as support)
  refund_requested : Refund  [care, public]
    care.triage -> finance.refund (as billing)
```

This is the page to read before approving a change to an organisation: who
may ask whom for money is in the last section, and it is computed from the
code, not drawn by hand. `--format mermaid` draws the same as a graph, a box
for each member and an arrow, named by the signal, from the workflow that
says it to the one it begins:

```bash
$ leash org examples/org --format mermaid
```

```text
graph LR
  outside(("outside"))
  subgraph care__member["care"]
    care__confirm["confirm"]
    care__announce["announce"]
    care__triage["triage"]
    care__apologise["apologise"]
  end
  subgraph finance__member["finance"]
    finance__bill["bill<br/>asks owner"]
    finance__refund["refund"]
    finance__close_day["close_day<br/>cron '0 18 * * 1-5' zone 'Europe/Paris' as owner"]
  end
  subgraph shipping__member["shipping"]
    shipping__pack["pack"]
  end
  outside -- "complaint_received" --> care__triage
  finance__bill -- "order_paid" --> shipping__pack
  outside -- "order_placed" --> care__confirm
  outside -- "order_placed" --> finance__bill
  shipping__pack -- "order_shipped" --> care__announce
  finance__refund -- "refund_issued" --> care__apologise
  care__triage -- "refund_requested" --> finance__refund
```

`--format json` gives the same data for a tool.

## What an organisation cannot do

No member calls another's workflow, reads another's notes, queues or figures,
or answers another's questions. Nothing passes between members but a signal,
typed and on record in both members' journals. (A public
[lock](ch12-04-locks.md#held-by-several-programs) makes them take turns, and
carries nothing.) A signal is not a message
from one agent to another: it says that something happened, to whoever
listens, and each listener acts under its own roles, policy and checks. That
is what lets finance hold a rule about money that no other member can reach.

## Summary

The chapter in a few lines: a program is a folder of files; a file in a
folder is a module, private unless it says `public`, reached by its path, or
by the path alone for one declaration per file; texts come in with `import`,
as templates whose inputs are checked. Several programs form a workspace,
each a member that runs alone; `public` and `use` are the contracts between
them, and `leash check` refuses an organisation that does not fit together.
`leash org` shows it whole.

The next chapter, [Tests and evals](ch14-00-testing.md), shows how to check
a program, and how often its models get it right.
