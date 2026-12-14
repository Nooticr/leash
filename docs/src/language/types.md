# Types, values and methods

### Values with a shape

*SPEC [§5](https://github.com/nooticr/leash/blob/main/SPEC.md#5-ensure-what-ready-means), [`examples/triage`](https://github.com/nooticr/leash/blob/main/examples/triage/main.leash).* Four things borrowed from Rust, for the part of a program that works values
out instead of asking a model:

```
enum Verdict {                              // one of several shapes
  Answer(reply: Text)
  Refund(amount: Int, order: Text?)         // `?`: may not be there
  Escalate(to: Text, why: Text)
}

fn hours(kind: Kind, urgent: Bool = false) -> Int {   // a value with a name
  let usual = match kind { "billing" => 4  "bug" => 8  "question" => 24 }
  if urgent { usual / 2 } else { usual }
}

outcome = match sorted.verdict {            // each arm is in the plan
  Answer(reply)                   => { yield "replied: {reply}" }
  Refund(amount, _) if amount > 50 => {
    ask owner -> go: Approval { label: "Grant this refund?"  show: amount }
    yield "refund granted"
  }
  Refund(amount, order)           => { yield "refund on {order ?? "no order"}" }
  Escalate(to, why)               => { yield "handed to {to}" }
}
```

An `fn` is pure and typed at both ends, and may call itself. An `enum`
travels as JSON (`{"is": "Refund", "amount": 20}`): a model is shown its
shapes and held to them. `if` and `match` give a value wherever one goes. The
compiler refuses a `match` that leaves a value with no arm, an arm nothing
reaches, and what may be none read as if it were there; `??`, `?.` and
`!= none` are the ways through.

### Types that take types, methods and traits

*SPEC [§5](https://github.com/nooticr/leash/blob/main/SPEC.md#5-ensure-what-ready-means),
[`examples/outline`](https://github.com/nooticr/leash/blob/main/examples/outline/main.leash).* The rest of what is
borrowed, for programs whose values have more to them:

```
type Section { title: Text, parts: List<Section> }   // a type that holds itself
type Page<T> { items: List<T>, more: Int }           // a type that takes a type

trait Summary {                                      // what several types can do
  fn line(self) -> Text
  fn bullet(self) -> Text = "- {self.line()}"        // written once, for all
}

impl Section {                                       // methods: called with a `.`
  fn size(self) -> Int = 1 + self.parts.map(p => p.size()).sum
}
impl Summary for Section { fn line(self) -> Text = "{self.title} ({self.size() - 1} below)" }
impl Summary for Source  { fn line(self) -> Text = "{self.name}, {self.year}" }

fn listed<T: Summary>(items: List<T>) -> Text = items.map(i => i.bullet()).join("\n")
fn widest(parts: List<Section>) -> (Text, Int) { … }  // a tuple: two values at once

let (title, size) = widest(outline.parts)
```

Which method a call means, and which type an `fn` like `listed` is used
with, is settled by the compiler: by the time a run is played there are only
plain values and plain `fn`s, so a run played again from its journal does the
same. A model asked for a `Section` is shown the shape and held to it however
deep its answer goes; a `Page<Lead>` and a `(Lead, Int)` are described to a
model and by an endpoint like any type written out by hand. A `match` on a
tuple or on what a shape carries is refused when it leaves something out, and
told what: `(false, false)`.

## The specification: values and types

<!-- spec:begin "A value with a name: `fn`" level=3 -->

### A value with a name: `fn`

```
fn price(kind: Kind, count: Int = 1) -> Int {
  let each = match kind {
    "billing" => 10
    "bug" | "question" => 5
  }
  each * count
}

fn fact(n: Int) -> Int = if n <= 1 { 1 } else { n * fact(n - 1) }
```

A `rule` answers yes or no; an `fn` gives a value of any type. It is written
once at the level of the file and called wherever a value goes: a `let`, a
goal, an `ensure`, another `fn`. Between its braces: `let`s, each read by
those after it, then the value on the last line. `= value` is the short form
of a body that is one line.

- **It is pure.** It reads what it is given and nothing else: no value of the
  workflow that calls it, no tool, no model, no person. The same inputs give
  the same value, so a run played again from its journal gets the same
  answers without anything being recorded for them.
- **It is typed at both ends.** What it takes and what it gives are checked
  where it is declared and where it is called. Inputs are given in order or
  by name (`price(kind, count: 3)`), and one with a default may be left out.
- **It may call itself**, and two may call each other, to any depth the
  program allows ([§6](https://github.com/nooticr/leash/blob/main/SPEC.md#6-order-loops-and-branches), *Computing without a bound*). A call that is the last
  thing an `fn` does (`else { count(n - 1, acc + 1) }`) replaces the call it
  is in and costs no depth, so a loop written so runs as long as it must
  in no room at all. A call something is done with afterwards (`1 + fact(n -
  1)`) stays open until it gives its value, and the open ones are counted:
  `limit depth` (250 000 unless the policy says more) stops the run at the
  call that goes past it and says which `fn`. The calls are played on a stack
  the engine keeps in memory, not on the thread's, so the depth a run reaches
  is the same on every machine and in every thread, and never ends the
  process.
- **It may give an agent** (`-> Agent`): the compiler follows every agent it
  could give, through the `fn`s it calls, and asks of each what it asks of an
  agent named in the open ([§2](https://github.com/nooticr/leash/blob/main/SPEC.md#2-agents)). Where an agent works (`by:`, `agent:`), give
  the result a name first: `let who = pick(kind)`, then `by: who`.
- Its name begins with a small letter, and is not the name of anything else
  in the program.

<!-- spec:end -->

<!-- spec:begin "One of several shapes: `enum`" level=3 -->

### One of several shapes: `enum`

```
enum Outcome {
  Sent(to: Text, at: Int)
  Bounced(reason: Text, retry: Bool?)
  Skipped
}

let out = Sent(to: "ana", at: 12)     // or Sent("ana", 12); Skipped alone
```

A `type` written with `=` is one of a few words. An `enum` is one of a few
shapes, and each shape carries its own parts. A value of it is written as the
shape's name, with its parts in order or by name; the name begins with a
capital and is said once in the whole program, so that no enum need be
written before it. It may be: `Outcome::Sent(…)` is the same value and the
same pattern, for whoever reads better with the enum in sight.

What a shape carries is read through a `match`, never with a `.`: nothing
says a `Bounced` has a `to`. `.is` alone is always there: the shape's name, as
a text.

Outside the program (an input given as JSON, what a model hands in, an
endpoint's description, the journal) a value of an enum is a record whose
`is` names its shape: `{"is": "Sent", "to": "ana", "at": 12}`. A shape the
enum does not have, a part missing or of the wrong type, is refused like any
value of the wrong type; an agent is shown the shapes as what it may hand in.
On the command line, a shape that carries nothing is its name
(`leash run . o=Skipped`).

An enum may take types (`enum Result<T, E>`) and may hold itself (`enum
Tree`): both are below.

<!-- spec:end -->

<!-- spec:begin "What a field is for" level=3 -->

### What a field is for: `///`

```
type Line {
  item: Text,         /// its code when it has one, like BX-40
  /// digits, a dot and two decimals: "1250.50"
  unit_price: Text
}
```

A `///` comment, before a field or after it on its line, says what the field
holds, as Rust's doc comments do. It is told to the model that fills the type
in, beside the field (the `description` of the shape it is held to), for every
task that hands in that type: the prompt need not list the fields again. `//`
is a comment for people and is told to no one.

<!-- spec:end -->

<!-- spec:begin "A value that may not be there" level=3 -->

### A value that may not be there: `T?`

```
type Lead { company: Text, note: Text? }

let lead  = Lead { company: "Nord" }      // note is none
let size  = lead.note?.len ?? 0           // read it if it is there; else 0
let shown = lead.note ?? "nothing said"
```

A type followed by `?` is that type, or `none`. Everywhere else a value is
always there, and the compiler holds the line between the two:

- a field or a shape's part that may be none may be left out when the value
  is built; an input that may be none still says what it is when nothing is
  given (`note: Text? = none`);
- what may be none is not read as if it were there: `.len`, `+`, `>`, a
  comparison with a value, or handing it where the plain type is wanted, are
  each refused, with the three ways out;
- **`??`** gives what stands for none: `note ?? "-"`; also after `.first`,
  `.last` and `.sum`, which have no value on an empty list (or a sum too
  large to hold): `lines.last ?? 0`;
- **`?.`** reads a field or a method if the value is there, and gives none if
  it is not: `note?.upper` is a `Text?`. The compiler types `.first`, `.last`
  and `.sum` as the plain type, so `?.` after them is refused; `??` after them
  is what gives the value for an empty list;
- **`== none`** and **`!= none`** ask. Past the question, the compiler knows:
  inside `if note != none { … }`, in the `else` of `if note == none`, after
  an `if note == none { fail "…" }` or an `ensure note != none`, to the
  right of `note != none &&` and of `note == none ||`, and through `!`,
  `note` is a plain `Text`. The same holds for a field asked about
  (`lead.note != none`) and for anything that is the same each time it is
  read: what a method gives (`leads.at(1).note != none`), what an `fn`
  gives (`pick(leads, i) != none`), a field of either. It is known by the
  way it is written, and for as long as the names it reads (`leads`, `i`)
  are the same ones: written with another value (`pick(leads, i + 1)`), or
  after one of those names was given again, it is asked again. What a
  tool answers (`check …`) is not: it may answer otherwise the next time;
- a `match` takes it apart: `none => …` and a name for the rest.

`none` shows as `none` in a text. A value that came back with no value at all
where one was promised (`.first` of an empty list) is still what `.or(…)` is
for.

<!-- spec:end -->

<!-- spec:begin "`if` and `match` give a value" level=3 -->

### `if` and `match` give a value

```
let tone = if total > 10 { "formal" } else { "warm" }

let label = match out {
  Sent(to, at) if at > 10 => "late to {to}"
  Sent(to, _)             => "to {to}"
  Bounced(reason: why)    => "bounced: {why}"
  Skipped                 => "skipped"
}
```

Wherever a value goes, an `if` gives one of two and a `match` one of several.
An `if` that gives a value has an `else`, and both sides are of one type; so
are the arms of a `match`. A branch may begin with `let`s of its own.

An arm is a pattern, `=>`, and the value. A pattern is:

| Pattern | Takes |
|---|---|
| `"bug"`, `3`, `-1`, `true`, `none` | that value |
| `Sent(to, at)` | that shape; its parts in order, each a pattern again |
| `Sent(to: who)` | that shape; the parts named, the others left alone |
| `(0, name)` | a tuple; each part a pattern again |
| `name` | anything, and calls it `name` in the arm |
| `_` | anything, and names nothing |
| `a \| b` | what either takes; both give the same names |

`if condition` after a pattern lets the arm pass its turn. The first arm
that takes the value is the one played.

**Every value has an arm, and every arm can be reached.** The compiler knows
the choices of a type written with `=`, the shapes of an enum, the two values
of a Bool, and that a `T?` may be none: a `match` that leaves one out is
refused and told which, and so is an arm that an earlier one already covers.
Of a number or a free text there is no end to the values: the last arm takes
the rest (`_ => …`). An arm with an `if` does not count as covering anything.

Arms that take a value apart are held together. Of a `(Bool, Bool)`, `(true,
_)`, `(false, true)` and `(false, false)` leave nothing out; without the
last, the refusal names what is left: `(false, false)`. The same goes for
what a shape carries (`Node(Leaf(_), Leaf(_))` and `Node(Node(_, _), _)`
leave out `Node(Leaf(_), Node(_, _))`).

Arms are written one to a line. On one line they are parted with `,`: after
an arm that ends on a name, `(` would otherwise read as that name being
called.

<!-- spec:end -->

<!-- spec:begin "Several values side by side: a tuple" level=3 -->

### Several values side by side: a tuple

```
fn best(leads: List<Lead>) -> (Lead, Int) = (leads.first, leads.first.size * 2)

let (lead, score) = best(leads)        // each part under a name; `_` for one not read
let pair = (lead, score)
let who  = pair.0                      // a part by its place, from 0

for (lead, score) in ranked { … }
let lines = ranked.map((lead, score) => "{lead.name}: {score}")
```

`(Lead, Int)` is a lead and a number, in that order: two values or more,
each of its own type, with no name to declare. It is for what an `fn` or a
task gives when it gives more than one thing; what is kept and passed around
is better a `type`, whose parts have names.

- A part is read by its place (`.0`, `.1`), or the tuple is taken apart: by
  `let (a, b) = …`, by `for (a, b) in …`, by a lambda (`(a, b) => …`), by an
  arm of a `match` (`(0, name) => …`).
- Taking apart gives as many names as there are parts: one too many or too
  few is refused, and so is a tuple that may be none (`(Lead, Int)?`) until
  `??` or a `match` has settled it.
- Outside the program a tuple is a list of exactly that many values, each of
  its type: `[{"name": "Nord", …}, 12]`. What a model hands in, an input
  and an endpoint's description say so.
- An agent is not kept in a tuple: give it a field of a `type`, where it has
  a name the compiler can follow.

<!-- spec:end -->

<!-- spec:begin "A type that takes a type" level=3 -->

### A type that takes a type: `Page<T>`

```
type Page<T> { items: List<T>, next: Text? }
enum Result<T, E> { Ok(value: T)  Err(error: E) }

fn first<T>(xs: List<T>) -> T? = if xs.len > 0 { xs.first } else { none }
fn half(n: Int) -> Result<Int, Text> = if n % 2 == 0 { Ok(n / 2) } else { Err("odd") }

let page = Page { items: leads }                 // a Page<Lead>
page: Page<Lead> = task gather { … }             // what the agent hands in is one
```

A `type`, an `enum` and an `fn` may take types, named between `<` and `>`
after their own name. `Page<T>` is not a type yet; `Page<Lead>` is one, with
a `Lead` wherever `Page` wrote `T`, and it is checked, shown to an agent and
described by an endpoint like a type written out by hand.

- **Which types** is worked out from the values: `Page { items: leads }` is a
  `Page<Lead>`, `first(leads)` gives a `Lead?`, `Ok(3)` is a `Result<Int, _>`
  whose other type is settled by where it goes. Where a type is written (an
  input, a field, what an `fn` gives, a `let x: …`), it is written whole:
  `Page` alone is refused, and so is `Page<Lead, Int>`.
- **One name, one type.** `fn same<T>(a: T, b: T)` given a number and a text
  is refused: `T` is one type in one call.
- **An `fn` knows nothing of a type it takes**: `x.name`, `x + 1` are refused
  of a `T`, which could be anything. It may hold it, pass it on, put it in a
  list or a tuple, give it back. To ask more of it, say so with a trait
  (below).
- The name a type is taken under is not the name of a type or a trait of
  the program.

<!-- spec:end -->

<!-- spec:begin "Methods: `impl`" level=3 -->

### Methods: `impl`

```
impl Lead {
  fn label(self) -> Text = "{self.name} ({self.size})"
  fn bigger(self, than: Int = 3) -> Bool = self.size > than
}

impl<T> Page<T> {
  fn head(self) -> T? = self.items.first
}

let shown = lead.label()
let big   = leads.filter(l => l.bigger(10))
let first = page.head()?.label() ?? "nobody"
```

A method is an `fn` that belongs to a type: written in an `impl` of that
type, it takes the value it is called on first, under the name `self`, and
is called with a `.` after the value. It is an `fn` in everything else: pure,
typed at both ends, free to call itself. `Self` is the type of the `impl`.

- **Which method** is settled by the type of the value, before the run:
  `lead.label()` is the `label` of `Lead`, and of a number it is refused. A
  type has one method of a name; a method may share its name with a field
  (`lead.name` reads, `lead.name()` calls) or with an `fn`.
- **What may be none is not asked**: `page.head().label()` is refused like
  any read of what may be none; `?.label()` asks if it is there.
- **Its values go in order**, after the value it is called on; one with a
  default may be left out. It is not given `x => …`: that is for the
  language's own methods, whose names (`map`, `filter`, `count`, `at`, …) a
  program's method does not take.
- **An `impl` is for** a type or an enum of the program, or for `Text`,
  `Int`, `Bool` or `Url`. Of a type that takes types it is for every one of
  them: `impl<T> Page<T>`, not `impl Page<Lead>`. Several `impl`s of one
  type add up.
- A method goes wherever its type goes: it is neither `public` nor
  `private`, and it is not a name of its module.
- A value whose type nothing says (a context value) is given a type first:
  `let who: Lead = user`, then `who.label()`.

<!-- spec:end -->

<!-- spec:begin "What several types can do: `trait`" level=3 -->

### What several types can do: `trait`

```
trait Describe {
  fn describe(self) -> Text                        // each type writes its own
  fn loud(self) -> Text = self.describe().upper    // written once, for all
}

impl Describe for Lead { fn describe(self) -> Text = self.label() }
impl Describe for Int  { fn describe(self) -> Text = "number {self}" }
impl<T> Describe for Page<T> { fn describe(self) -> Text = "{self.items.len} items" }

fn show<T: Describe>(x: T) -> Text = "<{x.describe()}>"

show(lead)      // <Nord (40)>
show(7)         // <number 7>
```

A trait names methods. A type answers to it with `impl Trait for Type`,
which writes each method the trait only names, with the same inputs and the
same result; the ones the trait writes out are the type's too, unless it
writes its own. An `fn` that takes a type may then ask for it: `<T:
Describe>` takes any type that answers, and inside, `x.describe()` and
`x.loud()` are allowed, and nothing else is. Several are asked with `+`:
`<T: Describe + Rank>`.

- **Held where it is called.** `show(true)` is refused: there is no `impl
  Describe for Bool`. An `fn` that passes its own `T` on to `show` says `<T:
  Describe>` itself.
- **Settled before the run.** For each type `show` is used with, the compiler
  writes it out with that type's methods in place. Nothing is looked up
  while a run is played, and a run played again from its journal calls the
  same ones.
- **A trait is not a type.** `fn f(x: Describe)` and `List<Describe>` are
  refused: a value is of one type, and a list holds one. What may be one of
  several things is an `enum`.
- `Self` in a trait is the type that answers: `fn same(self, other: Self) ->
  Bool` takes another of the same type.
- A trait takes no type of its own and says at least one method; a type
  answers to it once. Two traits that say a method of the same name cannot
  both be answered by one type.

<!-- spec:end -->

<!-- spec:begin "A type that holds itself" level=3 -->

### A type that holds itself

```
enum Tree { Leaf(value: Int)  Node(left: Tree, right: Tree) }
type Folder { name: Text, inside: List<Folder> }
type Link { value: Int, next: Link? }
enum Chain<T> { End  Link(head: T, tail: Chain<T>) }

fn total(t: Tree) -> Int {
  match t {
    Leaf(v)    => v
    Node(l, r) => total(l) + total(r)
  }
}
```

A type may hold a value of its own type, directly or through another, as
long as a value of it can end somewhere: through another shape of the enum
(`Leaf`), a part that may be none, or a list, which may be empty. `type A {
a: A }` is refused: every value of it would hold another.

It is walked by an `fn` or a method that calls itself, as deep as `limit
depth` allows (above). What an agent hands in and what comes from outside is held to
the type however deep it goes. The description given to a model and by an
endpoint writes the type out two levels down and then says in words that the
same form goes on: a model is told the shape, and its answer is checked
whole.

<!-- spec:end -->
