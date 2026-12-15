# Generics, traits and methods

The types so far hold values. This section gives them behaviour, and lets
one piece of code serve several types. It covers four things Leash takes
from Rust, each for a reason that shows up as soon as a program grows:

- **methods** (`impl`): functions that belong to a type, called with a dot,
  so that what a ticket can say about itself is written next to the ticket;
- **traits** (`trait`): what several types can do, so that one function can
  list tickets and verdicts alike;
- **generics** (`Page<T>`, `fn first<T>`): types and functions that take a
  type, so that a page of tickets and a page of orders are one declaration;
- **rules** (`rule`): a condition with a name, written once and asked in
  every `ensure`, `if`, gate or tool `require` that needs it.

All four are settled by the compiler. When a run is played there are only
plain values and plain functions: nothing is looked up while it runs, and a
run played again from its journal calls exactly the same code.

## Methods: `impl`

The desk's tickets have things to say about themselves: a label for a list,
whether they waited too long. Listing 7-32 writes them as methods:

*Listing 7-32: methods of a record, and of `Text` (main.leash)*

```leash
type Kind = "billing" | "bug" | "question"
type Ticket { id: Text, kind: Kind, waited: Int }

impl Ticket {
  fn label(self) -> Text = "{self.id} ({self.kind})"
  fn late(self, after: Int = 24) -> Bool = self.waited > after
  fn sooner(self, other: Self) -> Bool = self.waited > other.waited
}

impl Text {
  fn shout(self) -> Text = "{self.upper}!"
}

main {
  let a = Ticket { id: "T-1", kind: "billing", waited: 30 }
  let b = Ticket { id: "T-2", kind: "bug", waited: 5 }
  let tickets = [a, b]
  let late = tickets.filter(t => t.late()).map(t => t.label())
  say "{late.join(", ")} {b.late(4)} {a.sooner(b)} {"late".shout()}"
}
```

```text
T-1 (billing) true true LATE!
```

The form:

```leash,fragment
impl <Type> {
  fn <name>(self, <input>: <type>, ...) -> <type> = <value>
  fn <name>(self, ...) -> <type> {
    let <name> = <value>
    <value>
  }
}
```

- `impl Ticket` opens the methods of `Ticket`. A type may have several
  `impl` blocks; their methods add up.
- A method is an `fn` whose first input is `self`: the value it is called
  on. Everything else about it is an `fn` ([Functions](ch03-03-functions.md)):
  it is pure, it is typed at both ends, it may call itself, and its body is
  one value (`= ...`) or a block of `let`s ending in a value.
- `Self`, with a capital, is the type of the `impl`. `sooner` takes another
  ticket.
- A method is called with a dot: `a.label()`. Its other values are given in
  order, after the dot, and one with a default may be left out:
  `t.late()` is `t.late(24)`. Unlike an `fn`, a method is not given values by
  name; `b.late(after: 4)` is refused with the form to use.
- `impl` is for a type or an enum of the program, or for `Text`, `Int`,
  `Bool` and `Url`. `impl Text` gives every text a `shout`.

A method may share its name with a field: `t.name` reads the field and
`t.name()` calls the method. It may not take the name of one of the
language's own methods (`map`, `filter`, `len`...), which every value of a
list or a text already answers to:

*Listing 7-33: a method named like the language's own*

```leash,fails
type Ticket { id: Text, waited: Int }

impl Ticket {
  fn filter(self) -> Bool = self.waited > 24
}

main { say "x" }
```

```text
main.leash:3:1: `.filter(...)` is the language's own: give the method another name
       3 | impl Ticket {
         | ^^^^^^^^^^^^^
not checked until these are fixed: the rules of the language, the types, where each agent's failure goes, where text from outside goes
1 error(s): nothing was run
```

A method that leaves out `self` is refused too, with the form it needs:
`a method is given the value it is called on, first and by the name self:
fn label(self, ...)`.

## Traits: what several types can do

The desk lists tickets in its report, and verdicts, and counts. Each of
those can be said in one line, each in its own way, and each list is then
written the same way: a dash and the line. A **trait** names that
capability once:

*Listing 7-34: a trait, three types that answer to it, and a function that
asks for it (main.leash)*

```leash
type Ticket { id: Text, subject: Text, waited: Int }

enum Verdict {
  Answer(reply: Text)
  Refund(amount: Int, order: Text?)
  Escalate(to: Text, why: Text)
}

trait Summary {
  fn line(self) -> Text
  fn bullet(self) -> Text = "- {self.line()}"
}

impl Summary for Ticket {
  fn line(self) -> Text = "{self.id}: {self.subject}, {self.waited}h"
}

impl Summary for Verdict {
  fn line(self) -> Text = match self {
    Answer(_) => "answered"
    Refund(amount, _) => "refund of {amount} EUR"
    Escalate(to, _) => "sent to {to}"
  }
}

impl Summary for Int {
  fn line(self) -> Text = "{self} waiting"
}

fn listed<T: Summary>(items: List<T>) -> Text = items.map(i => i.bullet()).join("\n")

main {
  let tickets = [Ticket { id: "T-1", subject: "Charged twice", waited: 30 },
                 Ticket { id: "T-2", subject: "Crash on start", waited: 5 }]
  let verdicts = [Refund(20, "A-17"), Escalate("engineering", "crash")]
  say listed(tickets)
  say listed(verdicts)
  say listed([tickets.len])
}
```

```text
- T-1: Charged twice, 30h
- T-2: Crash on start, 5h
- refund of 20 EUR
- sent to engineering
- 2 waiting
```

The forms:

```leash,fragment
trait <Name> {
  fn <name>(self, ...) -> <type>
  fn <name>(self, ...) -> <type> = <value>
}

impl <Trait> for <Type> {
  fn <name>(self, ...) -> <type> = <value>
}

fn <name><T: <Trait> + <Trait>>(<input>: T, ...) -> <type> = <value>
```

- **`trait Summary`** names methods. A method with no body (`line`) is one
  each type writes. A method with a body (`bullet`) is written once, here,
  and every type that answers to the trait has it.
- **`impl Summary for Ticket`** says that `Ticket` answers to `Summary`, and
  writes each method the trait leaves open, with the same inputs and result.
  It may also write its own `bullet`, which then replaces the trait's. A
  type answers to a trait once.
- **`<T: Summary>`** after an `fn`'s name says that the `fn` takes a type,
  called `T` inside it, and that `T` must answer to `Summary`. Inside, a `T`
  may be asked `line()` and `bullet()`, and nothing else. `+` asks for
  several traits: `<T: Summary + Rank>`.

The compiler holds each of these where it is written. A call of `listed`
with a type that does not answer is refused at the call:

*Listing 7-35: a type that does not answer to the trait*

```leash,fails
trait Summary {
  fn line(self) -> Text
  fn bullet(self) -> Text = "- {self.line()}"
}

impl Summary for Int {
  fn line(self) -> Text = "{self} waiting"
}

fn listed<T: Summary>(items: List<T>) -> Text = items.map(i => i.bullet()).join("\n")

main {
  say listed([true, false])
}
```

```text
main.leash:13:7: `listed` needs a Summary, and a Bool is not one: there is no `impl Summary for Bool`
      13 |   say listed([true, false])
         |       ^^^^^^
1 error(s): nothing was run
```

An `impl` that leaves out a method the trait only names is refused, naming
it (`impl Summary for Ticket leaves out line`). And a trait is not a type: a
list holds values of one type, so `List<Summary>` is refused, with the
`<T: Summary>` form to use instead. A value that may be one of several
types is an [enum](ch07-02-enums.md).

For each type `listed` is used with, the compiler writes `listed` out with
that type's `line` in place. That is why a `T` may only be asked what its
traits say, and why nothing is left to look up when the run is played.

## Generics: types that take types

A report shows the first few tickets and says how many more there are. The
same page could hold orders, or texts. Rather than a `TicketPage`, an
`OrderPage` and a `TextPage`, one declaration takes the type of its items:

*Listing 7-36: a generic record, a generic enum and a generic function
(main.leash)*

```leash
type Page<T> { items: List<T>, more: Int }

enum Checked<T> {
  Fine(value: T)
  Off(why: Text)
}

type Ticket { id: Text, waited: Int }

fn first_page<T>(all: List<T>, n: Int) -> Page<T> = Page { items: all.take(n), more: max(all.len - n, 0) }

fn checked(p: Page<Ticket>) -> Checked<Page<Ticket>> =
  if p.items.is_empty { Off("nothing to show") } else { Fine(p) }

main {
  let tickets = [Ticket { id: "T-1", waited: 30 }, Ticket { id: "T-2", waited: 5 }, Ticket { id: "T-3", waited: 1 }]
  let page = first_page(tickets, 2)
  let ids = first_page(["a", "b", "c"], 1)
  let said = match checked(page) {
    Fine(p) => "{p.items.len} shown, {p.more} more"
    Off(why) => why
  }
  say "{said}; {ids.items.join(",")} and {ids.more} more"
}
```

```text
2 shown, 1 more; a and 2 more
```

- `type Page<T>` declares a record that takes one type, named `T` between
  `<` and `>`. Inside, `T` is used wherever a type goes: `List<T>`.
- `Page<T>` alone is not a type yet. `Page<Ticket>` is one: a `Page` with
  `Ticket` wherever `T` was written. It is checked, shown to a model and
  described to the outside like a type written out by hand.
- `enum Checked<T>` does the same for an enum. `Checked<Page<Ticket>>` is a
  verdict on a page of tickets.
- `fn first_page<T>` takes any list and gives a page of the same type. Which
  type `T` is in a call is worked out from the values: `first_page(tickets,
  2)` is a `Page<Ticket>`, `first_page(["a", "b", "c"], 1)` a `Page<Text>`.

Where you write a type (an input, a field, an `fn`'s result, a `let x: ...`)
you write it whole. `Page` without its type is refused:

*Listing 7-37: a type that takes a type, written without it*

```leash,fails
type Page<T> { items: List<T>, more: Int }

fn count(p: Page) -> Int = p.more

main { say "x" }
```

```text
main.leash:3:13: `Page` takes 1 type(s): write which, `Page<Text>`
       3 | fn count(p: Page) -> Int = p.more
         |             ^^^^
not checked until these are fixed: where each agent's failure goes, where text from outside goes
1 error(s): nothing was run
```

Inside a generic `fn`, nothing is known of a `T`: it could be any type, so
`x.name` or `x + 1` is refused (``T could be any type: `.name` is not read of
it``). It may be held, passed on, put in a list or given back. To ask more
of it, ask for a trait: `<T: Summary>`. And `T` is one type in one call: a
`fn same<T>(a: T, b: T)` given a number and a text is refused.

Methods of a generic type are written for every one of its types at once:

```leash,fragment
impl<T> Page<T> {
  fn head(self) -> T? = self.items.first
  fn full(self) -> Bool = self.more == 0
}
```

`impl<T> Page<T>` is for every page; `impl Page<Ticket>` alone is refused. A
trait may be answered by a generic type the same way:
`impl<T> Summary for Page<T> { ... }`.

### Generics and models: the outline example

[`examples/outline`](https://github.com/nooticr/leash/blob/main/examples/outline/main.leash)
puts all of this together around a value a model writes. Its agent hands in
the outline of a report:

```leash,fragment
type Section { title: Text, parts: List<Section> }
```

A section holds sections, to any depth ([Records](ch07-01-records.md)
showed a type that holds itself). The program then measures what the model
wrote with methods that call themselves, lists sections and sources with a
trait, takes the first parts with `first_page<T>`, and judges the outline
with a `Checked<Section>`:

```leash,fragment
impl Section {
  fn size(self) -> Int = 1 + self.parts.map(p => p.size()).sum
  fn depth(self) -> Int = 1 + highest(self.parts.map(p => p.depth()))
}

task draft -> outline: Section {
  goal: "Write the outline of a short report on {topic}: ..."
  ensure outline.parts.len >= 2 else "it has at least two parts"
  ensure outline.depth() <= 3 else "it is at most three levels deep"
}
```

An `ensure` may call a method: `outline.depth() <= 3` is computed by the
engine on whatever the model handed in, at every depth. Its tests hand in
outlines too thin, too deep, and with a part missing its title; each is
refused and the task tried again. Run on a copy of the example:

```bash
leash test outline
```

```text
ok    an outline is measured however deep it goes  (10 events)
ok    an outline that is too deep or too thin is handed back  (20 events)
ok    a part with no title is not a section  (14 events)
3 test(s), 0 failed

checks that would let a wrong result through (wrong results made from what the tests hand in, played with no model):
  main/draft
      nothing computed reads what `outline.title`, `outline.parts[].title`, `outline.parts[].parts[].title` says: an answer beside the point passes there, and so do a thousand words
  to close one: name what the text must say, bound its length (`.words`), compare it with what the task read, or have a model read it (`ensure judge "..."`)
```

## Rules: a condition with a name

The desk holds every reply to the same few conditions: short, no shouting,
and a word of thanks. Written out in each `ensure` they drift apart. A
**rule** gives a condition a name:

*Listing 7-38: rules, asked in an `ensure` (main.leash)*

```leash
agent desk { provider: local  model: hub::text::qwen_0_5b }

rule brief(t: Text, most: Int) = t.words <= most && !t.contains("!!")
rule polite(t: Text) = t.lower.contains("thank") && brief(t, 60)

main(question: Text) -> Text {
  agent: desk
  reply: Text = task answer {
    goal: "Answer this customer: {question}"
    ensure polite(reply)   else "a short reply that thanks the customer"
  }
  return reply
}

test "a reply" {
  run main(question: "When do you open?")
  task answer returns "We open at nine!! Thanks." then returns "Thank you for asking: we open at nine."
  expect done
}
```

The form:

```leash,fragment
rule <name>(<input>: <type>, ...) = <condition>
```

- `rule` is declared at the top level of a file, like an `fn`.
- Its inputs are typed, and its body is one condition: a `Bool`.
- It reads its inputs and nothing else, calls no model and no tool, and may
  ask other rules (`polite` asks `brief`).

A rule is asked wherever a condition goes: an `ensure`, an `if`, a `repeat
... until`, a `gate`, a tool's `require`, another rule. Where an `fn` could
return a `Bool` as well, a rule says more: an agent held to a rule is *told*
what the rule says. `leash explain` shows it:

```bash
leash explain . --test "a reply"
```

```text
test "a reply"

main/answer  (agent desk, attempt 1)
  sent
    | What you can read:
    | {
    |   "question": "When do you open?"
    | }
    | 
    | `reply` is accepted only if every one of these holds:
    | - a short reply that thanks the customer
    |   where polite(t) means: t.lower.contains("thank") && brief(t, 60)
    | 
    | Your task: Answer this customer: When do you open?
  to hand in (the shape the model is held to)
    | {"reply":{"type":"string","minLength":1}}
  the test has the agent answer
    | submit({"reply":"We open at nine!! Thanks."})

main/answer  (agent desk, attempt 2)
  sent again, with this added
    | Your earlier attempts at this task were rejected:
    | - attempt 1: ensure failed: polite(reply) (polite(t) means: t.lower.contains("thank") && brief(t, 60)): a short reply that thanks the customer
    | The result must get past all of these at once.
  the test has the agent answer
    | submit({"reply":"Thank you for asking: we open at nine."})
```

The first reply shouts (`!!`), so `brief` fails inside `polite`, and the
model is told the rule's meaning along with the refusal.

The compiler holds a rule to being a condition, and its calls to its inputs:

*Listing 7-39: a rule that is not a condition*

```leash,fails
rule brief(t: Text) = t.words + 3

main(x: Text = "a") { if brief(x) { say "ok" } }
```

```text
main.leash:1:6: the rule `brief` is an Int: it must be true or false
       1 | rule brief(t: Text) = t.words + 3
         |      ^^^^^
1 error(s): nothing was run
```

A rule asked with the wrong number of values is refused (`rule brief takes 2
value(s), got 1`), and so is a rule that reads a name it was not given.
[Declaring tools](ch08-01-declaring.md) uses rules in a tool's `require`,
and [Approvals and gates](ch09-02-approvals.md) in a gate.

The word `rule` has a second use, inside a `policy`: `rule refunds for
shop.refund { ... }` says how far an agent may act alone on a tool. That is
a different construct, described in [Autonomy rules](ch09-03-autonomy.md).

The Reference lists the exact rules of [impl](appendix-01-reference.md#impl),
[trait](appendix-01-reference.md#trait),
[Generics](appendix-01-reference.md#generics) and
[rule](appendix-01-reference.md#rule).

## Summary

Custom types are how a Leash program says what its values are, so that the
compiler can check every line before a run and the engine can hold every
model to the same shape while it runs. Records group named fields, some
optional and each with a description a model reads. Choice types and enums
say that a value is one of a few words or shapes, and their JSON form is what
a model hands in. `match` takes those values apart, case by case, and the
compiler names any case it leaves out. Methods, traits, generics and rules
let that code be written once, settled entirely before the run.

The values a program acts on often come from outside: from tools, which
can also act on the world. The next chapter, [Tools](ch08-00-tools.md),
declares them and keeps what comes back from them in its place.
