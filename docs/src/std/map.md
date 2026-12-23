# Map

`Map<Text, T>` holds values of one type `T`, each under a text of its own,
as Python's `dict` and Rust's `HashMap` do: `Map<Text, Int>` is numbers
under texts. It is for what is looked up by a name the program does not know
when it is written: a region, a team, a file, a code a tool hands back. What
has names known in advance is a [record type](#known-keys-a-record-type),
whose fields the compiler checks.

Three things set a Leash map apart:

- **Its keys are texts.** Outside the program a map is a JSON object, whose
  keys are texts, so a map goes out to a model, a tool, a caller or the
  journal and comes back with nothing lost. A number is a key written as a
  text (`"{n}"`); `Map<Int, T>` is refused.
- **Its keys keep their order**: the order they came in. A run, its journal
  and what it hands out are the same each time it is played.
- **It is never changed in place.** As every value of the language, a map
  is made anew: `.with`, `.without`, `.merge`, `.map_values` and `.filter`
  each give a new one.

## Making a map

A map is written `Map { … }`: each key a text in quotes, which may hold a
value like any text (`"{name}"`), then `:` and its value. All the values are
of one type. `Map {}` is the empty map, of the type its place says. A list
becomes a map with `.to_map`: a list of `(key, value)` pairs, or any list
with the key of each item given by a lambda.

```leash
type Lead { company: Text, region: Text }

main(region: Text = "north") {
  let goals: Map<Text, Int> = Map { "north": 50, "south": 10, "{region}-extra": 5 }
  let none_yet: Map<Text, Int> = Map {}
  let from_pairs = [("tea", 250), ("cake", 400)].to_map
  let leads = [Lead { company: "Nord", region: "north" }, Lead { company: "Sud", region: "south" }]
  let by_company = leads.to_map(l => l.company)
  say "{goals.len} {none_yet.len} {from_pairs.keys.join(",")} {by_company.len}"
}

test "maps are written, or made from lists" {
  run main()
  expect Map { "a": 1, "b": 2 }.keys == ["a", "b"]
  expect [("a", 1), ("b", 2), ("a", 3)].to_map == Map { "a": 3, "b": 2 }
  expect ["ana", "bo"].to_map(n => n.upper).keys == ["ANA", "BO"]
}
```

A key that comes again takes the later value, in the place of the first, as
Python's `dict` does. In a `Map { … }` a key written twice is refused, and so
are values of two types. `{ "a": 1 }` without `Map` in front is a record,
not a map.

Two maps are equal when they hold the same keys with the same values, in
whatever order. A map is written into a text as JSON: `{"a":1,"b":2}`.

## Reading a map

A key is not a field: `m.north` is refused, and the refusal says to write
`m.get("north")`. Nor is it read with brackets, `m["north"]`: the language
reads a list by `.at(n)` and a map by `.get(key)`.

### `get(self, key: Text) -> T?`

The value under the key, or `none` when the key is not there. A key looked
up is never assumed to be there: the program says what stands for none, with
`??`, a `match`, or `!= none` first.

```leash
main(item: Text = "cake") {
  let prices = Map { "tea": 250, "cake": 400 }
  say "{prices.get(item) ?? 0}"
}

test "get" {
  run main()
  expect (Map { "tea": 250 }.get("tea") ?? 0) == 250
  expect Map { "tea": 250 }.get("pie") == none
  expect (Map { "tea": 250 }.get("pie") ?? 0) == 0
}
```

### `has(self, key: Text) -> Bool`

Whether the key is there.

### `keys(self) -> List<Text>`, `values(self) -> List<T>`

The keys, and the values, in the order the keys came.

### `entries(self) -> List<(Text, T)>`

Each key with its value, in order. Everything a list can do is done on
these three: `m.values.sum`, `m.entries.sort_by((k, v) => v)`.

### `len(self) -> Int`, `is_empty(self) -> Bool`

How many keys it has; whether it has none.

```leash
main {
  let stock = Map { "mug": 3, "teapot": 0, "cup": 12 }
  let empty = stock.filter((item, n) => n == 0).keys
  say "{stock.len} items, {stock.values.sum} in all, out of {empty.join(", ")}"
}

test "keys, values and entries" {
  run main()
  expect Map { "b": 2, "a": 1 }.keys == ["b", "a"]
  expect Map { "b": 2, "a": 1 }.values == [2, 1]
  expect Map { "b": 2 }.entries == [("b", 2)]
  expect Map { "b": 2 }.has("b")
  expect Map { "b": 2 }.len == 1
  expect !Map { "b": 2 }.is_empty
}
```

Every method that takes nothing may be written with `()` or without, as
everywhere in the language (`m.keys` or `m.keys()`). A map may hold a key
called `"keys"` or `"len"`: `m.keys` is still its keys.

## A new map from another

### `with(self, key: Text, value: T) -> Map<Text, T>`

The map with the value under the key: in the place of the value there, or
last when the key is new.

### `without(self, key: Text) -> Map<Text, T>`

The map without the key; the same map when the key is not there.

### `merge(self, other: Map<Text, T>) -> Map<Text, T>`

The map with the other's keys too: the other's value where both have a key,
its new keys last, in its order.

### `map_values(self, f: T => U) -> Map<Text, U>`

Each value turned into another, under the same key.

### `filter(self, f: (Text, T) => Bool) -> Map<Text, T>`

The keys a condition keeps, given each key with its value.

```leash
main {
  let prices = Map { "tea": 250, "cake": 400 }
  let raised = prices.with("cake", 450).with("pie", 300).without("tea")
  let doubled = prices.map_values(cents => cents * 2)
  let cheap = prices.filter((item, cents) => cents < 300)
  say "{raised} {doubled} {cheap.keys.join(",")}"
}

test "a new map from another" {
  run main()
  expect Map { "a": 1 }.with("b", 2) == Map { "a": 1, "b": 2 }
  expect Map { "a": 1, "b": 2 }.with("a", 9).keys == ["a", "b"]
  expect Map { "a": 1, "b": 2 }.without("a") == Map { "b": 2 }
  expect Map { "a": 1, "b": 2 }.merge(Map { "b": 3, "c": 4 }) == Map { "a": 1, "b": 3, "c": 4 }
  expect Map { "a": 1 }.map_values(n => n * 10) == Map { "a": 10 }
  expect Map { "a": 1, "b": 2 }.filter((k, n) => n > 1) == Map { "b": 2 }
}
```

## Going through a map

`for (key, value) in m` goes through the keys in order, each with its value,
as `for (key, value) in m.entries` does.

## Gathering by a key

Counting or gathering items by a key is
[`group_by`](list.md#group_byself-f-t--k---listk-listt), which gives one pair
for each key with the items that gave it; `.to_map` makes it a map.

```leash
type Ticket { id: Text, kind: Text }

fn counts(tickets: List<Ticket>) -> Map<Text, Int> {
  tickets.group_by(t => t.kind).to_map.map_values(group => group.len)
}

main {
  let tickets = [
    Ticket { id: "1", kind: "bug" }
    Ticket { id: "2", kind: "billing" }
    Ticket { id: "3", kind: "bug" }
  ]
  for (kind, n) in counts(tickets) {
    say "{kind}: {n}"
  }
}

test "group_by and to_map count by a key" {
  run main()
  expect counts([Ticket { id: "1", kind: "bug" }, Ticket { id: "3", kind: "bug" }]) == Map { "bug": 2 }
}
```

## Outside the program

A map goes out and comes in as a JSON object. A model asked for a result
with a `Map<Text, Int>` in it is told `{"type": "object",
"additionalProperties": {"type": "integer"}}`, and so is a caller of a
workflow that takes one. What a model, a tool, a caller or
[`Type.from_json`](functions.md#typefrom_jsontext-text---type) hands in is
held to the type value by value: `{"tea": "cheap"}` is not a
`Map<Text, Int>`, and the attempt or the call is refused, naming the key.

```leash
type Rates { base: Text, per_100: Map<Text, Int> }

main(raw: Text = "{\"base\": \"EUR\", \"per_100\": {\"USD\": 108, \"GBP\": 85}}") {
  let rates = Rates.from_json(raw)
  say "USD {rates.per_100.get("USD") ?? 0}, {rates.per_100.len} codes"
}

test "a map is read from JSON" {
  run main()
  expect Rates.from_json("{\"base\": \"EUR\", \"per_100\": {\"USD\": 108}}").per_100.keys == ["USD"]
}
```

The keys of a map that came from outside are text from outside: a model
chose them. A key read back out (`m.keys`, `for (k, v) in m`) is followed by
the compiler as any such text is, up to a tool that acts.

To read one key of a JSON text without declaring a type, there is still
[`json_at(text, path)`](functions.md#json_attext-text-path-text---text), and for a
document with values of several kinds, [`Json`](json.md).

## Known keys: a record type

When the keys are known when the program is written, they are the fields of
a record type, not the keys of a map. Each field has its own type, a field
with `?` may be left out, and a misspelt one is refused before anything runs;
a model handing in the record is held to those fields and no others. A
record is "changed" by making a new one with `...`: every field of the old
one, then those given.

```leash
type Limits { refunds: Int, emails: Int, note: Text? }

main {
  let base = Limits { refunds: 5, emails: 20 }
  let raised = Limits { ...base, emails: 40 }
  say "{raised.refunds} {raised.emails}"
}

test "a record has known keys" {
  run main()
  expect Limits { ...Limits { refunds: 5, emails: 20 }, emails: 40 }.emails == 40
  expect Limits { refunds: 5, emails: 20 }.note == none
}
```

A map whose keys are known in advance would lose that: a misspelt key is
only a `none` from `.get`, found when the run reaches it. Use a map where the
keys are data.

## See also

- [Records](../ch07-01-records.md) for declaring record types.
- [List](list.md) for what `.keys`, `.values` and `.entries` can do.
- [Built-in functions](functions.md#reading-data) for `json_at`, `csv_rows`
  and `Type.from_csv`.
- [Reference: Maps](../appendix-01-reference.md#maps).
