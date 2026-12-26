# List

`List<T>` holds any number of values of one type `T`, in order. It is what
a workflow goes through with `for`, what a tool hands back when it finds
several things, what a task hands in when it is asked for several, and what a
`for` loop gives when each round `yield`s a value. Its methods are the way a
program works on many values at once without a loop: keep some, change each,
count, add up, sort, group.

Lists count from **1**: the first item is `.at(1)`, `enumerate` numbers the
items 1, 2, 3, and `position` and `find` say where something stands in the
same way. This is how a person counts, and how a model counts in its answers.

## Making a list

A list is written between square brackets, its items separated by commas
(or by line breaks). Its type is written `List<T>`: `List<Text>`,
`List<Int>`, `List<Lead>`, `List<(Text, Int)>`. The empty list is `[]`; where
nothing says what it holds, give the type (`let tags: List<Text> = []`).
`+` puts two lists of the same type end to end.

```leash
type Lead { name: Text, size: Int }

main {
  let names = ["Ana", "Louis"]
  let more = names + ["Mia"]
  let none_yet: List<Text> = []
  let leads = [
    Lead { name: "Nord", size: 40 }
    Lead { name: "Sud", size: 3 }
  ]
  say "{more.len} {none_yet.len} {leads.len}"
}

test "lists are written in brackets" {
  run main()
  expect ["Ana", "Louis"] + ["Mia"] == ["Ana", "Louis", "Mia"]
  expect [1, 2] != [2, 1]
  expect range(1, 3) == [1, 2, 3]
  expect ["Ana", ...["Louis", "Mia"], "Zoe"] == ["Ana", "Louis", "Mia", "Zoe"]
}
```

`+` joins two lists, and `...` puts the items of one among those written: `[first, ...others]`.
Two lists are equal when they hold equal items in the same order. A list of
numbers from one to another is made by [`range`](functions.md#rangefrom-int-to-int---listint).
A list is never changed in place: every method gives a new one. Inside an
expression the new one shares its items with the old, so `+`, `take`, `skip`,
`slice` and `at` cost about the same on a long list as on a short one.

## Lambdas

Many methods take a **lambda**: a small function written in the call,
`x => <expression>`. It is worked out once for each item, with the item
named `x` (any name will do). `(a, b) => …` takes apart a list of tuples.
The body may be a block: its `let`s, then the value on its last line.

```leash
type Line { qty: Int, unit_cents: Int }

main {
  let lines = [Line { qty: 2, unit_cents: 150 }, Line { qty: 1, unit_cents: 999 }]
  let totals = lines.map(l => {
    let cents = l.qty * l.unit_cents
    cents.to_money
  })
  let shown = [("Nord", 40), ("Sud", 3)].map((name, size) => "{name}: {size}")
  say "{totals.join(", ")} / {shown.join(", ")}"
}

test "a lambda is worked out for each item" {
  run main()
  expect [1, 2, 3].map(x => x * 10) == [10, 20, 30]
  expect [("Nord", 40)].map((name, size) => "{name}: {size}") == ["Nord: 40"]
}
```

A lambda is written only as the argument of one of the list methods below; a
program's own `fn` and methods do not take lambdas. See
[Functions](../ch03-03-functions.md) and the
[Reference](../appendix-01-reference.md#lambdas).

## How methods are written

A method is written after the list: `leads.len`, `leads.filter(l => l.size > 10)`.
One that takes nothing is written with empty brackets or without:
`list.len` and `list.len()` are the same. Methods
chain from left to right. In the headings, `self` is the list, `T` the type
of its items, and `f: T => U` a lambda that takes an item and gives a `U`.

---

## Size

### `len(self) -> Int`

How many items the list holds. `[].len` is 0.

```leash
main(tags: List<Text> = ["billing", "urgent"]) {
  say "{tags.len} tags"
}

test "len" {
  run main()
  expect ["billing", "urgent"].len == 2
  expect [[1, 2]].len == 1
}
```

### `is_empty(self) -> Bool`

Whether the list holds no item.

```leash
main(found: List<Text> = []) {
  let shown = if found.is_empty { "nothing found" } else { found.join(", ") }
  say shown
}

test "is_empty" {
  run main()
  expect [1].is_empty == false
  expect range(1, 0).is_empty
}
```

### `exists(self) -> Bool`

On a list, whether it holds at least one item: the opposite of `is_empty`.
See [Methods on every value](index.md#methods-on-every-value).

```leash
main(found: List<Int> = [3]) {
  say "{found.exists}"
}

test "exists on a list" {
  run main()
  expect [3].exists
  expect !range(1, 0).exists
}
```

---

## Reading items

### `first(self) -> T?`

The first item, or `none` when the list is empty: a `T?`, so the compiler
holds it like any value that may be none. Follow it with `??` to say what
stands for none (`names.first ?? "nobody"`), read it with `?.`
(`names.first?.len`), or ask `names.first != none` first. `names.first.len`
is refused.

```leash
main(queue: List<Text> = []) {
  say queue.first ?? "nobody waiting"
}

test "first, or what stands for none" {
  run main()
  expect ["Ana", "Louis"].first == "Ana"
  expect (range(1, 0).first ?? 0) == 0
}
```

### `last(self) -> T?`

The last item, or `none` when the list is empty: a `T?`, as
[`first`](#firstself---t) is.

```leash
main(steps: List<Text> = ["drafted", "checked", "sent"]) {
  say steps.last ?? "not started"
}

test "last" {
  run main()
  expect ["drafted", "checked", "sent"].last == "sent"
  expect (range(1, 0).last ?? -1) == -1
}
```

### `at(self, n: Int) -> T`

The item at place `n`, counting from 1: a `T`, never none. A place below 1 or
past the end stops the run: ``.at(3)`: the list has 2 item(s), numbered from 1``. Check
`n <= list.len` first when it may be out of range, or use
[`take`](#takeself-n-int---listt) and [`skip`](#skipself-n-int---listt), which
never stop.

```leash
main(podium: List<Text> = ["Ana", "Louis", "Mia"]) {
  say "second: {podium.at(2)}"
}

test "at counts from 1" {
  run main()
  expect ["Ana", "Louis", "Mia"].at(1) == "Ana"
  expect ["Ana", "Louis", "Mia"].at(3) == "Mia"
}
```

### `contains(self, item: T) -> Bool`

Whether an item equal to `item` is in the list. Records and lists are equal
when all they hold is.

```leash
type Kind = "billing" | "bug" | "question"

main(kind: Kind = "bug") {
  let mine: List<Kind> = ["bug", "question"]
  say "{mine.contains(kind)}"
}

test "contains" {
  run main()
  expect ["bug", "question"].contains("bug")
  expect ![1, 2].contains(3)
}
```

### `find(self, f: T => Bool) -> T?`

The first item for which `f` is true, or `none`. It stops at the first.

```leash
type Lead { name: Text, size: Int }

main {
  let leads = [Lead { name: "Nord", size: 40 }, Lead { name: "Sud", size: 3 }]
  say leads.find(l => l.size < 10)?.name ?? "no small lead"
}

test "find" {
  run main()
  expect [1, 2, 3].find(x => x > 1) == 2
  expect [1, 2, 3].find(x => x > 5) == none
}
```

### `position(self, f: T => Bool) -> Int?`

Where the first item for which `f` is true stands, counting from 1, or
`none`.

```leash
main(steps: List<Text> = ["drafted", "checked", "sent"]) {
  say "{steps.position(s => s == "checked") ?? 0}"
}

test "position counts from 1" {
  run main()
  expect ["drafted", "checked", "sent"].position(s => s == "checked") == 2
  expect [1, 2].position(x => x > 5) == none
}
```

---

## Numbers in a list

### `sum(self) -> Int`

The items of a `List<Int>` added up. The empty list sums to 0, and a sum too
large for an `Int` stops the run, as `+` does: it is a plain `Int`, never
`none`. Asked only of a list of numbers.

```leash
main(cents: List<Int> = [1250, 899, 40]) {
  say cents.sum.to_money
}

test "sum" {
  run main()
  expect [1250, 899, 40].sum == 2189
  expect range(1, 0).sum == 0
}
```

### `average(self) -> Int?`

What the items of a `List<Int>` come to on average, to the nearest whole number, or `none` when the list is empty. That of a `List<Number>` is a
[`Number`](number.md), with its decimals.

```leash
main(days: List<Int> = [3, 12, 7]) {
  say "{days.average ?? 0} days on average"
}

test "average" {
  run main()
  expect [3, 12, 7].average == 7
  expect [1, 2].average == 2
  expect range(1, 0).average == none
}
```

### `min(self) -> Int?`

The smallest item of a `List<Int>`, or `none` when it is empty. Asked of
any other list, it is refused: ``.min` is asked of a list of numbers``. For
the item that gives the least, use [`min_by`](#min_byself-f-t--u---t).

```leash
main(quotes: List<Int> = [1200, 990, 1100]) {
  say "{quotes.min ?? 0}"
}

test "min" {
  run main()
  expect [1200, 990, 1100].min == 990
  expect range(1, 0).min == none
}
```

### `max(self) -> Int?`

The largest item of a `List<Int>`, or `none` when it is empty.

```leash
main(waits: List<Int> = [3, 12, 7]) {
  say "{waits.max ?? 0} days at most"
}

test "max" {
  run main()
  expect [3, 12, 7].max == 12
  expect range(1, 0).max == none
}
```

### `sum_by(self, f: T => Int) -> Int`

What `f` gives for each item, added up. 0 for the empty list. A sum too large
stops the run.

```leash
type Line { qty: Int, unit_cents: Int }

main {
  let lines = [Line { qty: 2, unit_cents: 150 }, Line { qty: 1, unit_cents: 999 }]
  say lines.sum_by(l => l.qty * l.unit_cents).to_money
}

test "sum_by" {
  run main()
  expect [Line { qty: 2, unit_cents: 150 }, Line { qty: 1, unit_cents: 999 }].sum_by(l => l.qty * l.unit_cents) == 1299
}
```

### `count(self, f: T => Bool) -> Int`

How many items `f` is true for. For all of them, use
[`len`](#lenself---int).

```leash
main(scores: List<Int> = [4, 9, 2, 8]) {
  say "{scores.count(s => s >= 8)} passed"
}

test "count" {
  run main()
  expect [4, 9, 2, 8].count(s => s >= 8) == 2
  expect range(1, 0).count(s => true) == 0
}
```

### `max_by(self, f: T => U) -> T?`

The item for which `f` gives the most, or `none` for the empty list. `f`
gives a number or a text (texts are compared character by character, by
their Unicode order). Of several items that give the most, the first wins.

```leash
type Lead { name: Text, size: Int }

main {
  let leads = [Lead { name: "Nord", size: 40 }, Lead { name: "Sud", size: 3 }]
  say leads.max_by(l => l.size)?.name ?? "nobody"
}

test "max_by" {
  run main()
  expect ["aa", "b", "ccc"].max_by(t => t.len) == "ccc"
  expect ["a", "b"].max_by(t => 1) == "a"
}
```

### `min_by(self, f: T => U) -> T?`

The item for which `f` gives the least, or `none` for the empty list. Of
several, the first wins.

```leash
main(offers: List<(Text, Int)> = [("Nord", 1200), ("Sud", 990)]) {
  say offers.min_by(o => o.1)?.0 ?? "none"
}

test "min_by" {
  run main()
  expect ["aa", "b", "ccc"].min_by(t => t.len) == "b"
}
```

---

## All, any

### `all(self, f: T => Bool) -> Bool`

Whether `f` is true for every item. True for the empty list. It stops at the
first item that fails.

```leash
main(lines: List<Text> = ["- one", "- two"]) {
  say "{lines.all(l => l.starts_with("- "))}"
}

test "all" {
  run main()
  expect ["- one", "- two"].all(l => l.starts_with("- "))
  expect range(1, 0).all(x => x > 100)
}
```

### `any(self, f: T => Bool) -> Bool`

Whether `f` is true for at least one item. False for the empty list. It stops
at the first item that passes.

```leash
main(words: List<Text> = ["fine", "URGENT"]) {
  say "{words.any(w => w.is_upper)}"
}

test "any" {
  run main()
  expect ["fine", "URGENT"].any(w => w.is_upper)
  expect !range(1, 0).any(x => true)
}
```

---

## Making a list from another

### `map(self, f: T => U) -> List<U>`

What `f` gives for each item, in order.

```leash
main(names: List<Text> = ["ana", "louis"]) {
  say names.map(n => n.upper).join(", ")
}

test "map" {
  run main()
  expect ["ana", "louis"].map(n => n.upper) == ["ANA", "LOUIS"]
  expect ["a", "bb"].map(t => t.len) == [1, 2]
}
```

### `filter(self, f: T => Bool) -> List<T>`

The items for which `f` is true, in order.

```leash
main(sizes: List<Int> = [40, 3, 12]) {
  say "{sizes.filter(s => s >= 10)}"
}

test "filter" {
  run main()
  expect [40, 3, 12].filter(s => s >= 10) == [40, 12]
}
```

### `filter_map(self, f: T => U?) -> List<U>`

What `f` gives for each item, the `none`s left out. It turns a list of texts
into the numbers some of them spell, in one step.

```leash
main(cells: List<Text> = ["12", "n/a", "7"]) {
  say "{cells.filter_map(c => c.to_int).sum}"
}

test "filter_map drops the nones" {
  run main()
  expect ["12", "n/a", "7"].filter_map(c => c.to_int) == [12, 7]
}
```

### `flat_map(self, f: T => List<U>) -> List<U>`

The lists `f` gives for each item, end to end.

```leash
main(lines: List<Text> = ["a b", "c"]) {
  say "{lines.flat_map(l => l.to_words).len} words"
}

test "flat_map" {
  run main()
  expect ["a b", "c"].flat_map(l => l.to_words) == ["a", "b", "c"]
  expect [1, 2].flat_map(x => [x, x]) == [1, 1, 2, 2]
}
```

### `flatten(self) -> List<U>`

Asked of a `List<List<U>>`: its lists, end to end. `[[1], [2, 3]].flatten` is
`[1, 2, 3]`. Asked of a list that does not hold lists, it is refused.

```leash
main {
  let pages = [["a", "b"], ["c"]]
  say pages.flatten.join("")
}

test "flatten" {
  run main()
  expect [[1], [2, 3]].flatten == [1, 2, 3]
}
```

### `enumerate(self) -> List<(Int, T)>`

Each item with its place, from 1, as a tuple. Take it apart in a `for`:
`for (i, item) in list.enumerate`.

```leash
main(names: List<Text> = ["Ana", "Louis"]) {
  for (i, name) in names.enumerate {
    say "{i}. {name}"
  }
}

test "enumerate counts from 1" {
  run main()
  expect ["Ana", "Louis"].enumerate == [(1, "Ana"), (2, "Louis")]
}
```

### `zip(self, other: List<U>) -> List<(T, U)>`

The two lists side by side, as pairs, as far as the shorter goes.

```leash
main(names: List<Text> = ["Ana", "Louis"], scores: List<Int> = [9, 7, 5]) {
  say names.zip(scores).map((n, s) => "{n}={s}").join(" ")
}

test "zip stops at the shorter" {
  run main()
  expect [1, 2, 3].zip(["a", "b"]) == [(1, "a"), (2, "b")]
}
```

---

## Order

### `sort(self) -> List<T>`

The items in order: numbers from the smallest, texts by the Unicode order of
their characters, so capitals come before small letters and `"é"` after
`"z"`. A list of anything else (records, lists, `Bool`s) has no order of its
own, and `.sort` of it is refused (`` `.sort` puts numbers or texts in
order, and this is a list of Bool: say by what with `.sort_by(x => ...)` ``):
sort those with [`sort_by`](#sort_byself-f-t--u---listt).

```leash
main(names: List<Text> = ["louis", "Ana", "mia"]) {
  say names.sort.join(", ")
}

test "sort" {
  run main()
  expect [3, 1, 2].sort == [1, 2, 3]
  expect ["b", "B", "a"].sort == ["B", "a", "b"]
  expect ["louis", "Ana", "mia"].map(n => n.lower).sort == ["ana", "louis", "mia"]
}
```

### `sort_by(self, f: T => U) -> List<T>`

The items in the order of what `f` gives for each: a number (smallest first)
or a text. Items that give the same keep their order. For the largest first,
give the opposite number (`l => -l.size`) or [`reverse`](#reverseself---listt)
the result.

```leash
type Lead { name: Text, size: Int }

main {
  let leads = [Lead { name: "Sud", size: 3 }, Lead { name: "Nord", size: 40 }]
  say leads.sort_by(l => -l.size).map(l => l.name).join(", ")
}

test "sort_by" {
  run main()
  expect ["aa", "b", "ccc"].sort_by(t => t.len) == ["b", "aa", "ccc"]
  expect ["bb", "a", "cc"].sort_by(t => t.len) == ["a", "bb", "cc"]
}
```

### `reverse(self) -> List<T>`

The items in the opposite order.

```leash
main(steps: List<Text> = ["drafted", "checked", "sent"]) {
  say steps.reverse.join(" < ")
}

test "reverse" {
  run main()
  expect [3, 1, 2].reverse == [2, 1, 3]
}
```

### `unique(self) -> List<T>`

The items without repeats, each kept where it first appears.

```leash
main(tags: List<Text> = ["bug", "vip", "bug"]) {
  say tags.unique.join(", ")
}

test "unique keeps the first" {
  run main()
  expect [1, 1, 2, 1].unique == [1, 2]
}
```

### `unique_by(self, f: T => U) -> List<T>`

The items without those for which `f` gives what it gave for an item before;
each first one is kept.

```leash
main(emails: List<Text> = ["Ana@Nord.example", "ana@nord.example", "mia@sud.example"]) {
  say "{emails.unique_by(e => e.lower).len} people"
}

test "unique_by" {
  run main()
  expect ["Ana@x.io", "ana@x.io", "mia@x.io"].unique_by(e => e.lower) == ["Ana@x.io", "mia@x.io"]
}
```

---

## Parts of a list

### `take(self, n: Int) -> List<T>`

The first `n` items; the whole list when it has fewer; none for `n` of 0 or
below. It never stops the run.

```leash
main(results: List<Text> = ["a", "b", "c", "d"]) {
  say results.take(3).join(", ")
}

test "take" {
  run main()
  expect [1, 2, 3, 4].take(2) == [1, 2]
  expect [1, 2].take(9) == [1, 2]
  expect [1, 2].take(-1) == []
}
```

### `take_last(self, n: Int) -> List<T>`

The last `n` items, in the order they stand; the whole list when it has
fewer; none for `n` of 0 or below. It is how a conversation is kept to a
length: `history: turns.take_last(20)`
([What was said before](../ch05-03-variants.md#what-was-said-before-history)).

```leash
main(readings: List<Int> = [18, 19, 23, 22]) {
  say "the last two: {readings.take_last(2)}"
}

test "take_last" {
  run main()
  expect [1, 2, 3, 4].take_last(2) == [3, 4]
  expect [1, 2].take_last(9) == [1, 2]
  expect [1, 2].take_last(-1) == []
}
```

### `skip(self, n: Int) -> List<T>`

The items after the first `n`; the empty list when it has `n` or fewer; the
whole list for `n` of 0 or below.

```leash
main(rows: List<Text> = ["header", "a", "b"]) {
  say rows.skip(1).join(", ")
}

test "skip" {
  run main()
  expect [1, 2, 3, 4].skip(3) == [4]
  expect [1, 2].skip(5) == []
  expect [1, 2].skip(-1) == [1, 2]
}
```

### `take_while(self, f: T => Bool) -> List<T>`

The items from the start, as long as `f` is true for them; it stops at the
first for which it is false.

```leash
main(lines: List<Text> = ["# title", "# more", "body", "# late"]) {
  say "{lines.take_while(l => l.starts_with("#")).len}"
}

test "take_while" {
  run main()
  expect [1, 2, 3, 1].take_while(x => x < 3) == [1, 2]
}
```

### `skip_while(self, f: T => Bool) -> List<T>`

The items from the first for which `f` is false, to the end.

```leash
main(lines: List<Text> = ["", "", "Dear Ana,", ""]) {
  say "{lines.skip_while(l => l.is_blank).len}"
}

test "skip_while" {
  run main()
  expect [1, 2, 3, 1].skip_while(x => x < 3) == [3, 1]
}
```

### `chunks(self, n: Int) -> List<List<T>>`

The list cut into lists of `n` items; the last may hold fewer. `n` below 1
stops the run.

```leash
main(ids: List<Int> = [1, 2, 3, 4, 5]) {
  for batch in ids.chunks(2) {
    say "{batch}"
  }
}

test "chunks" {
  run main()
  expect [1, 2, 3, 4, 5].chunks(2) == [[1, 2], [3, 4], [5]]
  expect [1, 2].chunks(5) == [[1, 2]]
}
```

### `chunks_by_bytes(self, n: Int) -> List<List<T>>`

The list cut into lists that are each at most `n` bytes when written as JSON,
brackets and commas counted: for a service that takes no more in one request.
An item that is larger by itself stands alone. `n` below 1 stops the run.

```leash
main(notes: List<Text> = ["aaaa", "bbbb", "é", "c"]) {
  for batch in notes.chunks_by_bytes(15) {
    say "{batch.len} in one request"
  }
}

test "chunks_by_bytes" {
  run main()
  expect ["aaaa", "bbbb", "é", "c"].chunks_by_bytes(15) == [["aaaa", "bbbb"], ["é", "c"]]
  expect [100000000, 1].chunks_by_bytes(3) == [[100000000], [1]]
}
```

For at most so many items and so many bytes, both:
`rows.chunks_by_bytes(500000).flat_map(b => b.chunks(100))`.

### `windows(self, n: Int) -> List<List<T>>`

Every run of `n` items side by side, in order: each with the ones after it.
A list shorter than `n` has none.

```leash
main(stops: List<Text> = ["Lille", "Paris", "Lyon"]) {
  for leg in stops.windows(2) {
    say leg.join(" to ")
  }
}

test "windows" {
  run main()
  expect [1, 2, 3].windows(2) == [[1, 2], [2, 3]]
  expect [1].windows(2) == []
}
```

### `partition(self, f: T => Bool) -> (List<T>, List<T>)`

Two lists: the items for which `f` is true, and the others, each in order.
Take the tuple apart with `let (kept, left) = …`.

```leash
main(sizes: List<Int> = [40, 3, 12, 1]) {
  let (big, small) = sizes.partition(s => s >= 10)
  say "{big.len} big, {small.len} small"
}

test "partition" {
  run main()
  expect [1, 2, 3, 4].partition(x => x % 2 == 0) == ([2, 4], [1, 3])
}
```

### `group_by(self, f: T => K) -> List<(K, List<T>)>`

The items grouped by what `f` gives: one pair for each key, with the items
that gave it, in the order the keys first appear. `.to_map` makes it a
[map](map.md) from each key to its items.

```leash
type Ticket { id: Text, kind: Text }

main {
  let tickets = [
    Ticket { id: "1", kind: "bug" }
    Ticket { id: "2", kind: "billing" }
    Ticket { id: "3", kind: "bug" }
  ]
  for (kind, group) in tickets.group_by(t => t.kind) {
    say "{kind}: {group.len}"
  }
}

test "group_by keeps the order keys come in" {
  run main()
  expect ["ab", "ac", "b"].group_by(t => t.len) == [(2, ["ab", "ac"]), (1, ["b"])]
}
```

### `to_map(self) -> Map<Text, T>`, `to_map(self, f: T => Text) -> Map<Text, T>`

A [map](map.md). Of a list of `(Text, T)` pairs, each value under its key;
of any list, with `f`, each item under the text `f` gives. Keys keep the
order they first come in; a key that comes again takes the later value.

```leash
type Lead { company: Text, size: Int }

main {
  let leads = [Lead { company: "Nord", size: 40 }, Lead { company: "Sud", size: 3 }]
  let by_company = leads.to_map(l => l.company)
  say "{by_company.get("Sud")?.size ?? 0}"
}

test "to_map" {
  run main()
  expect [("a", 1), ("b", 2), ("a", 3)].to_map == Map { "a": 3, "b": 2 }
  expect ["x", "yy"].to_map(t => "{t.len}").keys == ["1", "2"]
}
```

---

## Two lists as sets

### `intersect(self, other: List<T>) -> List<T>`, `minus(self, other: List<T>) -> List<T>`, `union(self, other: List<T>) -> List<T>`

`intersect` gives the items that are in both lists, once each, in the order of the
first. `minus` gives those that are not in the other, in order. `union` gives the
items of both, once each: those of the first, then what the other adds.

```leash
main(asked: List<Text> = ["ana", "ben"], came: List<Text> = ["ben", "cleo"]) {
  say "missing: {asked.minus(came).join(", ")}"
}

test "two lists as sets" {
  run main()
  expect [1, 2, 2, 3].intersect([3, 2]) == [2, 3]
  expect [1, 2, 3].minus([2]) == [1, 3]
  expect [1, 2].union([2, 3]) == [1, 2, 3]
}
```

## Writing a list

### `join(self, sep: Text) -> Text`

The items written as text, `sep` between each. Numbers and other values are
written as `"{x}"` would write them. The empty list gives `""`.

```leash
main(names: List<Text> = ["Ana", "Louis", "Mia"]) {
  say names.join(", ")
}

test "join" {
  run main()
  expect ["Ana", "Louis", "Mia"].join(", ") == "Ana, Louis, Mia"
  expect [1, 2, 3].join("-") == "1-2-3"
  expect range(1, 0).join(", ") == ""
}
```

A list written into a text with braces is written as JSON:
`"{[1, 2]}"` is `"[1,2]"`. Use `join` to write it for a person.

### `to_text(self) -> Text`

The list as `"{list}"` writes it: JSON on one line.

```leash
main(ids: List<Int> = [1, 2]) {
  say ids.to_text
}

test "to_text" {
  run main()
  expect [1, 2].to_text == "[1,2]"
  expect ["a"].to_text == "[\"a\"]"
}
```

### `to_json(self) -> Text`

The list as JSON, laid out over several lines with an indent, as the
built-in [`json`](functions.md#jsonvalue-t---text) writes it.

```leash
main(ids: List<Int> = []) {
  say ids.to_json
}

test "to_json" {
  run main()
  expect range(1, 0).to_json == "[]"
  expect [1].to_json.contains("1")
}
```

---

## Methods every value has

A list also has `or` and `vouch`, described in
[the standard library's index](index.md#methods-on-every-value).
`.or(other)` on a list stands in for `none` and for the empty list, as
`.exists` says neither is there: `range(1, 0).or([1])` is `[1]`.

## See also

- [Control flow](../ch03-05-control-flow.md) for `for`, `for … parallel`
  and loops that `yield` a list.
- [Map](map.md) for looking items up by a key, and `.to_map`.
- [Reference: Methods on lists](../appendix-01-reference.md#methods-on-lists).
