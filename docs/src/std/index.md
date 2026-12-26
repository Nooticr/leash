# Standard library

The standard library is what every Leash program has without declaring it:
the built-in types, the methods on their values, and a few functions. It is
small on purpose. A workflow's own logic lives in its tasks, tools and
steps; what the standard library gives is the exact, deterministic part of
the work that a model must not be trusted to do: count the words of a reply,
read an amount however it was written, add thirty days to a date, check an
IBAN, sort the leads by size. Each of these is a line of the engine, the same
on every machine and in every replay of a run, and each can stand in an
`ensure`, where the engine, not the model, decides whether a result is done.

These pages describe every type, method and function the compiler knows, one
heading for each, as the Rust standard library does: the signature, what it
does, what it does at the edges (the empty text, `none`, a number out of
range), and a whole program with a `test` that proves it. The source of
truth is the compiler in this repository; every example on these pages is
checked by `leash check` and played by `leash test`.

## The pages

| Page | What it covers |
|---|---|
| [Text](text.md) | texts: size, case, searching, cutting, reading numbers, amounts and dates out of them, languages, IBANs, large texts; `Url`, `Audio`, `Image` and the other file types share its methods |
| [Int](numbers.md) | whole numbers, why there is no `Float`, and how amounts are computed without one |
| [Number](number.md) | numbers that need not be whole, a score or a rate, worked out in decimal |
| [Money](money.md) | amounts with their currency, `18.50 EUR`: adding, converting, sharing them out, and limits on what is spent |
| [Bool](bool.md) | `true` and `false`, `!`, `&&`, `\|\|` |
| [List](list.md) | lists and every method on them: `map`, `filter`, `sort_by`, `group_by` and the rest |
| [Map](map.md) | `Map<Text, T>`: values under texts, `get`, `with`, `to_map` and the rest; and when a record is better |
| [Json](json.md) | any JSON value: read by its path, built, and sent to a tool as it is |
| [Optional values](optional.md) | `T?`, `none`, `??`, `?.` and how the compiler keeps them apart |
| [Time and durations](time.md) | dates as `YYYY-MM-DD` texts, `today`, and the durations, `Duration`: `3d`, `1h30m` |
| [Approval and other built-in types](builtin-types.md) | `Approval`, `Agent`, `Url`, `Audio`, `Image`, `Video`, `Document`, `Model3D`, `File` and tuples |
| [Built-in functions](functions.md) | `range`, `json_at`, `Type.from_csv`, `read`… and the engine's tools (`calc`, `word_count`…) |

## How a method is called

A method is asked of a value by writing it after the value, with a dot:

```leash
main(name: Text = "  ana lima ") {
  let clean = name.trim.upper
  let first = clean.to_words.first ?? ""
  let shown = "Dear {first}, your {[1250, 899].sum.to_money} EUR order has shipped."
  say shown
}

test "methods chain from left to right" {
  run main()
  expect "  ana lima ".trim.upper == "ANA LIMA"
  expect [1250, 899].sum.to_money == "21.49"
}
```

- **Chaining.** Methods are read from left to right: `name.trim.upper` trims,
  then writes in capitals. Each gives a new value; none changes the one it is
  asked of.
- **Brackets.** A method that takes values has them in brackets, in order,
  without their names: `text.replace("a", "b")`, `n.clamp(0, 100)`. A method
  that takes nothing is written with empty brackets or without: `text.len`
  and `text.len()`, `n.abs` and `n.abs()` are the same, and one that cannot
  be worked out stops the run with the reason either way.
- **Lambdas.** The list methods that go through each item take a lambda,
  `x => <expression>`: `leads.filter(l => l.size > 10)`. See
  [List](list.md#lambdas).
- **Literals.** A literal takes methods like any value: `7.padded(3)`,
  `"a,b".split(",")`. A minus in front of a name applies after the method
  (`-cents.abs` is `-(cents.abs)`); a number written with its sign is one
  value (`-5.abs` is 5).
- **Optional values.** A method cannot be asked of a value that may be
  `none`; write `?.` to ask it only when the value is there:
  `note?.len ?? 0`. See [Optional values](optional.md).
- **A program's own methods.** An `impl` block adds methods to a program's
  own types. It may not take the name of a built-in method (`len`, `upper`,
  `to_cents`, `is_empty`, …), whatever its type, so `x.len` and `x.len()`
  are always the language's. See [Generics, traits and methods](../ch07-04-traits.md).

A method that does not exist is refused before anything runs, with the
nearest one the type has, or the name Leash uses for what another language
calls it:

```leash,fails
main(name: Text = "Ana") {
  say "{name.length}"
}
```

```text
main.leash:2:13: a Text has no `.length` (did you mean `len`?)
```

## How to read a signature

Each method's heading is its signature, written as Rust writes one:

```leash,fragment
split(self, sep: Text) -> List<Text>
```

- `split` is the method's name.
- `self` is the value it is asked of, here a text: `line.split(",")`.
- `sep: Text` is what it takes: a value named `sep` of type `Text`.
- After `->`, what it gives: a list of texts.

`T` stands for the type of a list's items, `T?` for a value that may be
`none`, and `f: T => Bool` for a lambda that takes an item and gives a
`Bool`.

---

## Methods on every value

Six methods are asked of a value of any type.

### `exists(self) -> Bool`

Whether there is something here: `false` for `none`, for the empty text and
for the empty list, `true` for anything else, `0` and `false` included. It is
written with empty brackets or without. Use it in an `ensure` that only asks that a task
handed in something.

```leash
main(note: Text = "") {
  say "{note.exists}"
}

test "exists" {
  run main()
  expect !"".exists
  expect !range(1, 0).exists
  expect !"x".to_int.exists
  expect 0.exists
  expect false.exists
}
```

### `or(self, other: T) -> T`

The value, or `other` when it is not there, as `exists` says: when it is
`none`, the empty text or the empty list. On a value
of a type with `?`, the result has the plain type. See
[Optional values](optional.md#orself-other-t---t).

```leash
main(name: Text = "") {
  say "Hello, {name.or("friend")}"
}

test "or" {
  run main()
  expect "".or("friend") == "friend"
  expect "x".to_int.or(0) == 0
  expect "7".to_int.or(0) == 7
}
```

### `to_text(self) -> Text`

The value written as text, as `"{x}"` writes it: a text as it is, a number in
digits, `true` or `false`, `none` as `none`, an agent as its name, a record or
a list as JSON on one line.

```leash
type Lead { name: Text, size: Int }

main {
  say Lead { name: "Nord", size: 40 }.to_text
}

test "to_text" {
  run main()
  expect 42.to_text == "42"
  expect [1, 2].to_text == "[1,2]"
  expect Lead { name: "Nord", size: 40 }.to_text == "{\"name\":\"Nord\",\"size\":40}"
}
```

### `to_json(self) -> Text`

The value written as JSON: a record as an object, a list as an array, a text
quoted and escaped, `none` as `null`. Objects and arrays are laid out over
several lines, indented by two spaces. The function
[`json(value)`](functions.md#jsonvalue-t---text) is the same.

```leash
main(name: Text = "say \"hi\"") {
  say name.to_json
}

test "to_json quotes a text" {
  run main()
  expect "say \"hi\"".to_json == "\"say \\\"hi\\\"\""
  expect 3.to_json == "3"
  expect [1].to_json == "[\n  1\n]"
}
```

### `to_xml(self, root: Text) -> Text`

The value written as XML, inside an element called `root`: each field of a record, and each key of a
map, as an element of its name, a list as its element once for each item, `none` left out. A key that begins with `@` is an
attribute, and `#text` the words of the element itself. A name that XML cannot have stops the run, and so does a list with no field around it.

```leash
type Line { sku: Text, qty: Int }
type Order { id: Text, line: List<Line>, note: Text? }

main(id: Text) -> Text {
  return Order { id: id, line: [Line { sku: "a & b", qty: 2 }], note: none }.to_xml("order")
}

test "to_xml writes the fields as elements" {
  run main(id: "A-7")
  expect result == "<order><id>A-7</id><line><sku>a &amp; b</sku><qty>2</qty></line></order>"
  expect Map { "@id": "7", "#text": "open" }.to_xml("state") == "<state id=\"7\">open</state>"
  expect Order.from_xml(result).line.at(1)?.qty == 2
}
```

A tool of a service [sends its inputs so](../ch08-01-declaring.md#a-service-that-speaks-xml-as-xml) by itself.
[`Type.from_xml(text)`](functions.md#typefrom_xmltext-text---type) reads one.

### `vouch(self, why: Text) -> T`

The value itself, with the program's word, in `why`, that it is safe where
untrusted text may not go. Text written by someone outside the program (a
field marked `untrusted`, what a tool fetched) is followed by the compiler,
and refused where a tool that acts would take it. `vouch` is how a program
says, in writing and on the journal, that it has made sure. It changes
nothing in the value. See [Untrusted text and acting tools](../ch08-02-untrusted.md).

```leash
main(reply: Text = "Your refund of 12.00 EUR is on its way.") {
  let checked = reply.vouch("it holds only figures its sources give")
  say checked
}

test "vouch gives the value back" {
  run main()
  expect "x".vouch("a test") == "x"
}
```

### `is(self) -> Text`

On a value of an `enum`, the name of its shape, as a text. It is how a
program asks which shape a value has without a `match`. Asked of any other
value, it is refused.

```leash
enum Outcome {
  Sent(to: Text)
  Bounced(reason: Text)
  Skipped
}

main {
  let out = Sent(to: "ana@nord.example")
  say out.is
}

test "is names the shape" {
  run main()
  expect Sent(to: "ana").is == "Sent"
  expect Skipped.is == "Skipped"
}
```

## See also

- [Common concepts](../ch03-00-common-concepts.md), where values and types are
  introduced.
- [Reference](../appendix-01-reference.md), for every construct of the
  language.
- [Operators](../appendix-03-operators.md) and
  [Keywords](../appendix-02-keywords.md).
