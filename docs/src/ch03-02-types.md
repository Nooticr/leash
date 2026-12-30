# Types

Every value in Leash has a type, and the compiler checks every type before
anything runs. In most languages that is a matter of catching mistakes
early. In Leash it does a second job, which is the reason types matter so
much here: **a type is also what a model is held to.** A task whose result is
an `Int` is refused if the model hands in `"about forty"`; a task whose
result is `"refund" | "question"` is refused if the model hands in
`"Refund"`. The type you write is part of what "done" means.

This section goes through the types Leash has: the simple ones (`Text`,
`Int`, `Bool`, `Url`), lists, values that may be missing, tuples, records,
and choice types. Each has a page in the [standard library](std/index.md)
with every method; here we look at what each is for and how it behaves.

## The simple types

| Type | Holds | Written |
|---|---|---|
| `Text` | a text, of any length, in any alphabet | `"Ana"` |
| `Int` | a whole number, 64 bits | `42`, `-7` |
| `Number` | a number that need not be whole | `0.87`, `-2.5` |
| `Bool` | `true` or `false` | `true` |
| `Url` | an address, read as a text | `"https://shop.example"`, where a `Url` is expected |

### Text

`Text` is the type you will use most: messages, goals, answers, names. Its
methods are called with a dot, and those that take nothing may be written
with or without brackets (`message.trim` or `message.trim()`):

*Listing 3-13: a few methods of `Text` (text/main.leash)*

```leash
main(message: Text = "  Where is my parcel? Order A-17.  ") {
  let clean = message.trim
  say "{clean.len} characters, {clean.words} words"
  say "{clean.upper}"
  say "mentions an order: {clean.contains("Order")}"
  say "the words: {clean.split(" ")}"
  return clean
}
```

```text
31 characters, 6 words
WHERE IS MY PARCEL? ORDER A-17.
mentions an order: true
the words: ["Where","is","my","parcel?","Order","A-17."]
Where is my parcel? Order A-17.
```

`.trim` removes the spaces at both ends, `.len` counts characters, `.words`
counts words, `.upper` writes it in capitals, `.contains(x)` asks whether
`x` is in it (capital letters included), and `.split(sep)` cuts it into a
list of texts. Methods chain, from left to right.

These are the methods you will write most in the checks of a task:
`answer.words <= 60`, `note.contains(name)`, `reply.lower.contains("refund")`.
There are many more: for dates (`.to_date`, `.add_days(n)`), for amounts
written in a text (`.to_cents`), for the language a text is in
(`.language`), for the sections of a long Markdown text (`.section("Risks")`).
They are all listed, with examples, in [Text](std/text.md).

### Numbers

There are two kinds of number. `Int` is a whole number of 64 bits, from about
minus nine billion billion to plus nine billion billion: it counts things.
`Number` need not be whole: it measures, and holds a score, a rate, a share.

*Listing 3-14: a share of answers (share/main.leash)*

```leash
main(right: Int = 7, asked: Int = 8, enough: Number = 0.8) {
  let share = right.to_number / asked
  say "{share}, or {share.percent(1)}"
  say "in whole numbers: {right / asked}"
  return "{share >= enough}"
}
```

```text
0.875, or 87.5%
in whole numbers: 0
true
```

`/` of two `Int`s is a whole division, and drops what is left: `7 / 8` is 0.
With a `Number` on either side it is not. `right.to_number` makes one of an
`Int`, and a number written with a point, `7.0`, is one already.

A `Number` far from one is written with an exponent: `6.02e23`, `1.5e-20`. It
is worked out in decimal, so `0.1 + 0.2` is 0.3. Leash has no
binary floating-point number, the `float` of other languages: it cannot hold
0.10 exactly, and ten of them do not make 1.00.

An amount of money has its own type, [`Money`](std/money.md), which carries
its currency: `18.50 EUR`. A program that deals in a single currency may also
hold amounts as whole numbers of the smallest unit, cents. An `Int` has the
methods to read amounts from texts and write them back:

*Listing 3-15: amounts held in cents (cents/main.leash)*

```leash
main(quantity: Int = 3, unit_cents: Int = 1250, paid: Text = "EUR 37.50") {
  let total = quantity * unit_cents
  let paid_cents = paid.to_cents ?? 0
  say "total {total.to_money}, paid {paid_cents.to_money}"
  say "half each: {total / 2} cents, rounded: {div_round(total, 7)}"
  say "as a decimal: {decimal(total, 2)}"
  return "{total == paid_cents}"
}
```

```text
total 37.50, paid 37.50
half each: 1875 cents, rounded: 536
as a decimal: 37.50
true
```

- `paid.to_cents` reads the amount a text writes, as cents. A text may hold
  no amount at all, so it gives an optional `Int?`; `?? 0` says what to use
  then. ([Optional values](#optional-values) are below.)
- `total.to_money` writes cents as an amount: `37.50`, with a comma between
  thousands.
- `/` is whole division; the built-in function `div_round(a, b)` divides and
  rounds to the nearest whole number, a half away from zero.
- `decimal(n, places)` writes a whole number with a decimal point placed
  `places` digits from the right.

A model asked for an `Int` must hand in a whole number, and is told so. If
you need a model to read a price, ask it for a `Money`, for the cents
(`total_cents: Int`), or for the text as printed and read it with
`.to_cents`. The other methods and functions of numbers are in
[Int](std/numbers.md), [Number](std/number.md) and
[Built-in functions](std/functions.md).

An arithmetic result too large for 64 bits is not wrapped round to a
negative number: the run fails at that step and says so, as a division by
zero does ([When a value cannot be worked out](ch03-01-values.md#when-a-value-cannot-be-worked-out)).

### Bool

`Bool` is `true` or `false`. Comparisons give one, and `!`, `&&` and `||`
combine them. Conditions in Leash (`if`, `ensure`, `repeat ... until`)
must be a `Bool`: a number or a text is never taken as true or false.
[Bool](std/bool.md) has its few methods.

### Url, and the types the engine gives

`Url` is an address. It reads as a text everywhere, and `.host` gives its
host. It is worth writing where an input or a tool's argument is an address,
because a value given for it must be one:

*Listing 3-16: a `Url` and a `Bool` (url/main.leash)*

```leash
main(site: Url = "https://shop.example/orders/17", sure: Bool = true) {
  say "{site.host} {!sure} {sure && site.host.ends_with(".example")}"
  return site
}
```

```text
shop.example false true
https://shop.example/orders/17
```

A few more types are given by the engine for its own purposes: `Approval`, a
person's yes or no from an `ask` ([Chapter 9](ch09-00-people.md)); `Agent`,
an agent held as a value ([Chapter 5](ch05-03-variants.md)); and files, each
by its path: `Audio` and `Image`, a recording and a picture, `Video`,
`Document` (a PDF, an office file, a file of text), `Model3D`, and `File`, any
file. A task that reads a file shows it to its model
([Files a model sees](ch05-02-providers.md#files-a-model-sees)).
[Approval and other built-in types](std/builtin-types.md) describes them.

## Lists

A `List<T>` is a list of values of the type `T`: `List<Text>`,
`List<Int>`, `List<Line>`. It is written between square brackets:

*Listing 3-17: a list of prices (prices/main.leash)*

```leash
main(prices: List<Int> = [1250, 800, 2400]) {
  let none_yet: List<Text> = []
  let cheap = prices.filter(p => p < 1000)
  let doubled = prices.map(p => p * 2)
  say "{prices.len} prices, the first is {prices.at(1)}, the largest {prices.max ?? 0}"
  say "cheap: {cheap}, doubled: {doubled}, sum: {prices.sum}"
  say "{none_yet.is_empty} {(prices + [100]).len} {prices.contains(800)}"
  return prices.map(p => p.to_money).join(", ")
}
```

```text
3 prices, the first is 1250, the largest 2400
cheap: [800], doubled: [2500,1600,4800], sum: 4450
true 4 true
12.50, 8.00, 24.00
```

What to notice:

- **An empty list says its type.** `[]` alone does not say what it will
  hold, so write `let none_yet: List<Text> = []`.
- **Lists count from 1.** `prices.at(1)` is the first item. This is unlike
  Rust and most languages, and like the way people count; `.enumerate` and
  `.position` count from 1 too. `.at(n)` past the end fails the
  run, as a division by zero does. (The addresses of a loop's steps in a
  plan and a journal, such as `1.1[0]`, are positions of the engine's own,
  and count from 0.)
- **`.first`, `.last`, `.min`, `.max`** have no value on an empty list: they
  are optional (`Int?` for a `List<Int>`), so write what stands in for none
  after them: `prices.max ?? 0`. `.sum` of an empty list is 0.
- **`filter` and `map` take a lambda**, a small function written in place:
  `p => p < 1000` takes an item `p` and gives a value. Lambdas are only
  written as the argument of a list's method.
- **`+` joins two lists**, end to end.
- A list is written into a text as JSON: `[800]`. `.join(", ")` writes it
  your way.

A list's values all have one type; for values of several types side by side,
use a tuple or a record (below). Lists have the methods you would expect,
`sort_by`, `group_by`, `partition`, `enumerate`, `zip`, `chunks` and
more: [List](std/list.md) has them all.

### Keys and values

What another language keeps in a dictionary is, in Leash, one of two things:

- a **record type** when the keys are known in advance:
  `type Prices { mug: Int, teapot: Int }`, read as `prices.mug`, and a
  misspelt key refused before anything runs;
- a **map**, `Map<Text, T>`, when the keys are data: `Map { "mug": 1250,
  "teapot": 2400 }`, read with `prices.get("mug")`, which is an `Int?`
  since the key may not be there. Its keys are texts, kept in the order they
  came; `.with` and `.without` give a new map, as nothing in Leash is
  changed in place. A list becomes one with `.to_map`
  (`leads.to_map(l => l.company)`, or `.group_by(l => l.item).to_map`).

The [Map](std/map.md) page of the library has every method.

A document whose shape the program does not write down, as a service answers
one, is a [`Json`](std/json.md): `found.at("results.1.title")?.text`, and a [jq](std/json.md#asking-it-with-jq) program can be asked of it or of any other value.

## Optional values

A value that may be missing has a type followed by `?`: a `Text?` is a
`Text`, or `none`. Everywhere else, a value is always there. The compiler
keeps the two apart, so a missing value is never read by accident:

*Listing 3-18: a value that may not be there, read before asking (order/main.leash)*

```leash,fails
main(order: Text? = none) {
  let code = order.upper
  return code
}
```

```text
main.leash:2:19: `.upper` is read of a Text?, which may be none: read it with `?.upper`, say what stands for none with `??`, or `match` it and name what is there (`none => ..., it => it.upper`)
       2 |   let code = order.upper
         |                   ^^^^^^
1 error(s): nothing was run
```

The message gives the three ways through, and here they are at work:

*Listing 3-19: three ways to read an optional value (order/main.leash)*

```leash
main(customer: Text = "Ana", order: Text? = none) {
  let shown = order ?? "no order given"
  let length = order?.len ?? 0
  say "{customer}: {shown} ({length} characters)"
  if order != none {
    say "order {order.upper} found"
  }
  return shown
}
```

```bash
leash run order --quiet yes
leash run order order=a-17 --quiet yes
```

```text
Ana: no order given (0 characters)
no order given
Ana: a-17 (4 characters)
order A-17 found
a-17
```

- **`x ?? y`** is `x` when it is there, and `y` when it is none. The result
  is a plain `Text`.
- **`x?.f`** reads a field or calls a method when `x` is there, and gives
  none when it is not. So `order?.len` is an `Int?`, and `?? 0` makes it an
  `Int`.
- **`x != none`** asks. Inside `if order != none { ... }`, the compiler
  knows `order` is there, and reads it as a plain `Text`: `order.upper` is
  accepted. The same holds after `ensure order != none`, after
  `if order == none { fail "..." }`, to the right of `order != none &&`, and where
  `order.exists` holds, which asks that it is not empty either.
- A `match` can take it apart too, with an arm for `none`; see
  [Control flow](ch03-05-control-flow.md#match).

The compiler also refuses the opposite mistake, a question asked of a value
that is never missing, since it is usually a sign that you have the wrong
value in mind:

*Listing 3-20: `??` on a value that is never none (order/main.leash)*

```leash,fails
main(order: Text = "A-17") {
  let code = order ?? "none"
  return code
}
```

```text
main.leash:2:14: the left of `order ??` is a Text, which is never none: `??` has nothing to stand in for
       2 |   let code = order ?? "none"
         |              ^^^^^^^^
1 error(s): nothing was run
```

An optional value written into a text shows as `none`. The full rules, and
the methods every value has for this (`.exists`, `.or(x)`), are in
[Optional values](std/optional.md).

## Tuples

A **tuple** holds two values or more side by side, each of its own type,
with no names: `(Text, Int)` is a text and a number. It is the type to use
when a function gives back two values at once, or for pairs in a list:

*Listing 3-21: tuples, read by place and taken apart (tuples/main.leash)*

```leash
main {
  let line = ("blue mug", 3, 1250)
  let (item, quantity, _) = line
  say "{item} x{quantity}, {line.2} cents each"
  let lines = [("blue mug", 3), ("teapot", 1)]
  for (name, count) in lines {
    say "{count} {name}"
  }
  return item
}
```

```text
blue mug x3, 1250 cents each
3 blue mug
1 teapot
blue mug
```

A part is read by its place, counted from 0 as in Rust: `line.2` is the
third. (Tuples count from 0 because their parts are positions in a type, not
items of a list.) `let (item, quantity, _) = line` takes the tuple apart
into names, and `_` skips a part. A `for` over a list of tuples, a lambda
`(name, count) => ...` and a `match` arm can take tuples apart the same way.
A place the tuple does not have is refused, with the places it has.

When the parts deserve names, use a record instead.

## Records

A **record** is a value with named fields. Its type is declared at the top
of the file with `type`:

*Listing 3-22: a record type (line/main.leash)*

```leash
type Line { item: Text, quantity: Int, unit_cents: Int, note: Text? }

main {
  let line = Line { item: "blue mug", quantity: 3, unit_cents: 1250 }
  let gift = Line { ...line, note: "wrap it, please" }
  say "{line.quantity} x {line.item}: {(line.quantity * line.unit_cents).to_money}"
  say "note: {line.note ?? "-"} / {gift.note ?? "-"}"
  return line.item
}
```

```text
3 x blue mug: 37.50
note: - / wrap it, please
blue mug
```

A value is built with the type's name and its fields. A field whose type
ends in `?` may be left out, and is then `none`; every other field must be
given, and a field missing is refused (`this Line is missing: unit_cents`).
`{ ...line, note: "..." }` copies every field of `line`, then sets the ones
written after it. A field is read with a dot, and a field the type does not
have is refused, with the list of those it has:

*Listing 3-23: a field the type does not have (line/main.leash)*

```leash,fails
type Line { item: Text, quantity: Int, unit_cents: Int, note: Text? }

main {
  let line = Line { item: "blue mug", quantity: 3, unit_cents: 1250 }
  return line.price
}
```

```text
main.leash:5:15: Line has no field `price` (it has: item, quantity, unit_cents, note)
       5 |   return line.price
         |               ^^^^^
1 error(s): nothing was run
```

Records are how a task asks a model for several values at once: a task whose
result is a `Line` gets back a whole line, each field held to its type.
[Records](ch07-01-records.md) covers them in full, along with `enum`, a type
that is one of several shapes.

### What every value holds to

`Int` says a number of guests is a whole number, not that it is a number of
guests: `-3` is an `Int` too. A `require` line in the type says what else is
so:

*Listing 3-55: a booking that cannot be wrong (booking/main.leash)*

```leash
use roles { owner }

type Booking {
  guests: Int
  nights: Int
  code: Text?
  require guests >= 1 && guests <= 12 else "a table is for 1 to 12"
  require nights > 0 else "a stay is one night at least"
  require code == none || code.matches(r"^[A-Z]{4}$") else "a code is four capitals"
}

workflow book(b: Booking, longer: Int = 0) -> Text {
  let kept = Booking { ...b, nights: b.nights + longer }
  return "{kept.guests} guests, {kept.nights} nights"
}

test "a table for two" {
  run book(b: Booking { guests: 2, nights: 3 }) as owner
  expect result == "2 guests, 3 nights"
}

test "nobody comes: no run begins" {
  run book(b: Booking { guests: 0, nights: 3 }) as owner
  expect refused "a table is for 1 to 12"
}

test "and the program cannot make one either" {
  run book(b: Booking { guests: 2, nights: 3 }, longer: -3) as owner
  expect failed "a stay is one night at least"
}
```

```text
ok    a table for two  (4 events)
ok    nobody comes: no run begins  (0 events)
ok    and the program cannot make one either  (5 events)
3 test(s), 0 failed
```

After `require` comes a condition on the fields, by their names, and after
`else` the reason, which whoever gave the value reads. A field that may be left
out is asked about first: `code == none || ...`. The condition holds wherever a
`Booking` comes from. One that a caller sends is refused, and no run begins. One
that a model hands in goes back to it with the reason, as with an
[`ensure`](ch06-02-ensure.md), so a task that gives a `Booking` needs no
`ensure` for it. One that the program writes fails there, and one written out
that can never hold (`Booking { guests: 0, nights: 3 }`) is refused by `leash
check`.

A value that is no record is held to something in the same way. After `=` stands
the type it is, and in the conditions `it` is the value:

*Listing 3-58: a percentage, and a list with something in it (sale/main.leash)*

```leash
use roles { owner }

type Percent = Int {
  require it >= 0 && it <= 100 else "a percentage is from 0 to 100"
}

type Skus = List<Text> {
  require it.len >= 1 else "a sale is of one thing at least"
}

fn after(price: Int, off: Percent) -> Int {
  price - price * off / 100
}

workflow sale(skus: Skus, off: Percent) -> Text {
  let more: Percent = off + 10
  return "{skus.len} at {after(200, off)}, then {after(200, more)}"
}

test "a tenth off" {
  run sale(skus: ["mug"], off: 10) as owner
  expect result == "1 at 180, then 160"
}

test "of nothing" {
  run sale(skus: [], off: 10) as owner
  expect refused "a sale is of one thing at least"
}

test "more than the whole price" {
  run sale(skus: ["mug"], off: 95) as owner
  expect failed "a percentage is from 0 to 100"
}
```

```text
ok    a tenth off  (4 events)
ok    of nothing  (0 events)
ok    more than the whole price  (5 events)
3 test(s), 0 failed
```

A `Percent` is an `Int` in everything the program does with it: `off + 10` is a
whole number like any other. It is held to its condition again where the program
says that a value is a `Percent`: an input, a field, a `let` with a type, what a
task, a tool or an `fn` gives.

### Names that are none here

JSON from elsewhere has fields such as `first-name` or `@id`. Such a name stands
in quotes, where the field is declared, written and read:

*Listing 3-59: fields with names of any kind (names/main.leash)*

```leash
use roles { owner }

type Person {
  "@id": Int
  "first-name": Text
  require it."first-name" != "" else "a person has a first name"
}

workflow greet(p: Person) -> Text {
  return "{p."@id"}: {p."first-name"}"
}

test "by name" {
  run greet(p: Person { "@id": 7, "first-name": "Ana" }) as owner
  expect result == "7: Ana"
}
```

```text
ok    by name  (4 events)
1 test(s), 0 failed
```

In a condition, `it` is the whole record, and a field in quotes is read from it.

### A type that others read too

The form of an order is often written down already, for the shop's site and the
accounting program as much as for you: in a JSON Schema. Keep the file beside
the program, and the type is read from it:

```json
{
  "type": "object",
  "description": "What a customer ordered.",
  "required": ["id", "lines"],
  "properties": {
    "id": {"type": "string", "pattern": "^ORD-[0-9]{4}$", "description": "The shop's own number."},
    "state": {"enum": ["new", "paid", "sent"]},
    "lines": {"type": "array", "minItems": 1, "items": {"$ref": "#/$defs/line"}}
  },
  "$defs": {
    "line": {
      "type": "object",
      "required": ["sku", "count"],
      "properties": {
        "sku": {"type": "string"},
        "count": {"type": "integer", "minimum": 1}
      }
    }
  }
}
```

*Listing 3-56: an order, as its schema says it (orders/main.leash)*

```leash,with=order.json
use roles { owner }

type Order from "order.json"

workflow take(o: Order) -> Text {
  let pieces = o.lines.map(l => l.count).sum
  return "{o.id}: {pieces} pieces, {o.state ?? "new"}"
}

test "an order" {
  run take(o: Order {
    id: "ORD-0001",
    lines: [OrderLine { sku: "mug", count: 2 }, OrderLine { sku: "cup", count: 1 }]
  }) as owner
  expect result == "ORD-0001: 3 pieces, new"
}

test "a number that is no order's" {
  run take(o: Order { id: "17", lines: [OrderLine { sku: "mug", count: 2 }] }) as owner
  expect refused "`id` has the form"
}

test "an order of nothing" {
  run take(o: Order { id: "ORD-0001", lines: [] }) as owner
  expect refused "`lines` has at least 1 item"
}
```

```text
ok    an order  (4 events)
ok    a number that is no order's  (0 events)
ok    an order of nothing  (0 events)
3 test(s), 0 failed
```

A field that is not `required` ends in `?`. A bound, a length and a pattern
become `require` lines. A record inside is a type named after both: the `line`
of `Order` is `OrderLine`. `leash doc` shows what was read, with its fields:

```text
- `id: Text`: The shop's own number.
- `state: OrderState?`
- `lines: List<OrderLine>`
- `require id.matches(r"^ORD-[0-9]{4}$")`: `id` has the form ^ORD-[0-9]{4}$
- `require lines.len >= 1`: `lines` has at least 1 item
```

The file may be YAML, may name a place in a larger one
(`from "shop.json#/$defs/Order"`), and may refer to others beside it. The
schema is part of the program. When it changes, new runs are held to the new
one, and a run that had begun goes on with the one it began with.

A short schema can stand in the program itself. This one says more than its
fields one by one: a payment has one of two forms, and no field beside those
named.

*Listing 3-57: a payment in two forms, its schema in the program (payment/main.leash)*

```leash
use roles { owner }

type Payment from r"""
  type: object
  required: [amount, by]
  properties:
    amount: { type: number, exclusiveMinimum: 0 }
    by: { enum: [card, bank] }
    card: { type: string, pattern: "^[0-9]{4}$" }
    iban: { type: string }
    mail: { type: string, format: email }
  oneOf:
    - { properties: { by: { const: card } }, required: [card] }
    - { properties: { by: { const: bank } }, required: [iban] }
  unevaluatedProperties: false
  """

workflow pay(p: Payment) -> Text {
  return "{p.amount} by {p.by}"
}

test "by card" {
  run pay(p: Payment { amount: 12.5, by: "card", card: "4242" }) as owner
  expect result == "12.5 by card"
}

test "by bank, with no account" {
  run pay(p: Payment { amount: 12.5, by: "bank", card: "4242" }) as owner
  expect refused "one of these and no other"
}

test "no address" {
  run pay(p: Payment { amount: 1, by: "card", card: "4242", mail: "ana" }) as owner
  expect refused "`mail` is an email address"
}
```

```text
ok    by card  (4 events)
ok    by bank, with no account  (0 events)
ok    no address  (0 events)
3 test(s), 0 failed
```

The two forms are one type here, with the fields of both. A field that one form
does without is `none` there, and the type is held to which fields go together.
A field that is a text in one form and a number in another is a `Json`.
The last line closes the type, so a field with a slip in its name is refused
rather than passed over:

```bash
leash run payment 'p={"amount":3,"by":"card","crad":"4242"}'
```

```text
-- failed: input `p`: Payment: it has no field beside those of its type (`require no other field` does not hold: there is `crad` (did you mean `card`?))
```

A type of your own closes the same way, with the line `require no other field`.

What a type of Leash has no words for, such as `patternProperties` or
`prefixItems`, is held to as well: every value is also checked against the
schema itself, whole. A schema need not be of a record. One of a list, a map, a
number or a text gives a type that is that and more, as `Skus` is in Listing
3-58, and one that may be a text or a record gives a `Json` that is held to it.

## Choice types

The last kind of type is the one that matters most when a model makes
decisions. A **choice type** is a text that is one of a few words and
nothing else:

```leash,fragment
type <Name> = "<word>" | "<word>" | ...
```

*Listing 3-24: a choice type (kind/main.leash)*

```leash
type Kind = "refund" | "question" | "complaint"

main(kind: Kind = "refund") {
  let urgent = kind == "complaint"
  say "{kind.upper} (urgent: {urgent})"
  return kind
}
```

```bash
leash run kind kind=question --quiet yes
leash run kind kind=praise --quiet yes
```

```text
QUESTION (urgent: false)
question
-- failed: input `kind`: expected a Kind, one of "refund", "question", "complaint", got praise
```

A `Kind` reads as a text everywhere: it can be written into a text, compared
with a text, and has the methods of `Text` (`kind.upper`). But a value of it
is always one of the three words. An input given another word is refused
before the run begins, as above. A model asked for a `Kind` is shown the
three words, and an answer that is none of them is refused and asked for
again, which is what made the support desk of
[Chapter 2](ch02-00-support-desk.md) safe to branch on.

Where a `Kind` is wanted, one of its words may be written out, also as one way of an `if` or a `match`:
`let next: Kind = if kind == "question" { "complaint" } else { kind }`.

The compiler knows the words, so a typo in a comparison is caught before
anything runs:

*Listing 3-25: a word that is not one of the choices (kind/main.leash)*

```leash,fails
type Kind = "refund" | "question" | "complaint"

main(kind: Kind = "refund") {
  if kind == "refnud" { say "money back" }
  return kind
}
```

```text
main.leash:4:6: "refnud" is not a Kind: it is one of "refund", "question", "complaint"
       4 |   if kind == "refnud" { say "money back" }
         |      ^^^^^^^^^^^^^^^^
1 error(s): nothing was run
```

A `match` on a choice type must have an arm for each word, so adding a word
to the type makes the compiler show you every place that must now handle it
([Control flow](ch03-05-control-flow.md#match)).

Any other text becomes a choice only through something that checks it: a
task, an `ask`, a tool's answer, an input, or a `let` that says the type.
The `let` is accepted by the compiler, and checked when the run gets there:

*Listing 3-26: a text turned into a choice at run time (sorted/main.leash)*

```leash
type Kind = "refund" | "question" | "complaint"

main(word: Text = "question") {
  let kind: Kind = word
  return "sorted as {kind}"
}
```

```bash
leash run sorted --quiet yes
leash run sorted word=praise --quiet yes
```

```text
sorted as question
-- failed: `kind` is not Kind: expected a Kind, one of "refund", "question", "complaint", got praise
   at main.leash:4, in main/kind
```

### Words that may be joined by others

The words of a service are not yours to fix. A payment service may answer with a
status it did not have last month, and by then the payment is made: an answer
refused for its new word would be a payment your program knows nothing of. End the
words with `| Text`, and any other text is of the type too:

*Listing 3-26b: a status that may be new (payment/main.leash)*

```leash
type Status = "succeeded" | "processing" | "failed" | Text
type Payment { id: Text, status: Status }

api bank {
  url: "https://bank.example"
  tool pay(cents: Int) -> Payment once post "/payments" "Makes a payment."
}

main(cents: Int = 1850) -> Text {
  call pay(cents: cents) -> made: Payment
  return match made.status {
    "succeeded" => "paid"
    "failed" => "try another card"
    _ => "wait: the bank says {made.status}"
  }
}

test "a word nobody has listed yet" {
  tool pay returns Payment { id: "p-1", status: "awaiting_bank" }
  run main()
  expect result == "wait: the bank says awaiting_bank"
}
```

A `match` on it needs an arm for the rest, `_`. The words you write are still held to
the list, so `made.status == "suceeded"` is refused before anything runs; only a test
may write any word, because it plays the service.

Keep the plain form, without `| Text`, where the words are your own: for what a model
decides, for example. Only that one is always one of its words, and only that one is
[safe to act on](ch08-02-untrusted.md) when outsiders wrote the text it came from.

Choice types appear again with tasks in [Chapter 6](ch06-01-tasks.md) and
next to `enum` in [Choices and `enum`](ch07-02-enums.md).

## Where types are written

The compiler works out the type of most values, so most of a program names
no type at all. You write one:

- on the inputs of a workflow and the result after `->`;
- on the result of a task, which is what the model is held to;
- on the inputs and result of a function;
- on the fields of a record type;
- on a `let`, when the value alone does not say (`[]`, `none`), or to turn a
  text into a choice.

Types can also take types, as `List<T>` does: `type Page<T> { items:
List<T> }` is a record that holds a list of anything, and a function can be
written once for every type. That is the subject of
[Generics, traits and methods](ch07-04-traits.md). The full list of
types, with the rules for each, is in the
[Reference](appendix-01-reference.md#types).

## Summary

`Text`, `Int`, `Number`, `Bool` and `Url` are the simple types; an `Int` is
whole, a `Number` need not be, and an amount of money has its currency. A `Json`
is any JSON value. `List<T>` holds values of one type, counted from 1;
a tuple holds a few of different types, counted from 0; a record holds
named fields. `T?` is a value that may be none, and the compiler refuses to
read it until you say what stands for none. A choice type is a text that is
one of a few words, which the compiler and the engine both hold it to. Next,
[Functions](ch03-03-functions.md) name a computation, as `let` names a value.
