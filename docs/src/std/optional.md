# Optional values

A value that may not be there has a type written with a `?` after it:
`Text?` is a text or `none`, `Int?` a number or `none`, `Lead?` a lead or
`none`. It is how a program says, in its types, that something can be
missing: a note a customer did not write, the date an email may not give, the
first item of a list that may be empty. Leash has no `null` that any value
may turn out to be. A value of a type without `?` is always there, and the
compiler refuses to read a value that may be `none` as if it were.

This is the same idea as Rust's `Option<T>`, written shorter: `T?` is
`Option<T>`, `none` is `None`, and a value that is there is written as itself
(there is no `Some(...)`).

## Where optional values come from

- A field of a record declared with `?` may be left out when the record is
  built; it is then `none`.
- An input with `?` may be left out when the workflow is started, or given
  the default `none`.
- Methods that may find nothing give one: [`to_int`](text.md#to_intself---int),
  [`to_cents`](text.md#to_centsself---int), [`to_date`](text.md#to_dateself---text),
  [`find`](text.md#findself-part-text---int), [`strip_prefix`](text.md#strip_prefixself-prefix-text---text),
  [`labelled`](text.md#labelledself-label-text---text), and on lists
  [`find`](list.md#findself-f-t--bool---t), [`position`](list.md#positionself-f-t--bool---int),
  [`min`](list.md#minself---int), [`max`](list.md#maxself---int),
  [`max_by`](list.md#max_byself-f-t--u---t) and [`min_by`](list.md#min_byself-f-t--u---t).
- A task, a tool or an `ask` whose result type ends in `?` may hand in
  `none`.
- `wait for signal … timeout …` gives `none` when the time runs out.

```leash
type Lead { company: Text, note: Text? }

main(referrer: Text? = none) {
  let lead = Lead { company: "Nord" }
  let size = "about 40 people".to_int
  say "{lead.note} {referrer} {size}"
}

test "what is left out is none" {
  run main()
  expect Lead { company: "Nord" }.note == none
  expect "about 40 people".to_int == none
}
```

Written into a text, `none` shows as `none`.

## What the compiler refuses

A `T?` cannot be used where a `T` is wanted: not read with a method, not
added, not compared with a value, not given to a function that takes a `T`.
Each refusal says what to write instead.

```leash,fails
type Lead { company: Text, note: Text? }

main {
  let lead = Lead { company: "Nord" }
  say "{lead.note.len} characters"
}
```

```text
main.leash:5:18: `.len` is read of a Text?, which may be none: read it with `?.len`, say what stands for none with `??`, or `match` it and name what is there (`none => ..., it => it.len`)
```

Comparing a value that may be `none` with a value is refused too, because
the answer when it is `none` would be a guess:

```leash,fails
main(note: Text? = none) {
  let same = note == "hi"
  say "{same}"
}
```

```text
main.leash:2:19: `==` compares a Text?, which may be none: ask `== none`, or say what stands for none with `??`, before comparing it with a value
```

The other way round, `??`, `?.` and `== none` are refused on a value that is
never `none`, since they would say nothing; `T??` is refused (a type is
optional or it is not); and `Approval?` is refused, since a person's answer
is always there.

```leash,fails
main(count: Int = 3) {
  let n = count ?? 0
  say "{n}"
}
```

```text
main.leash:2:11: the left of `count ??` is an Int, which is never none: `??` has nothing to stand in for
```

There are four ways to use an optional value: give a fallback, read through
it, ask whether it is there, or `match` it.

## A fallback: `??` and `or`

### `a ?? b`

`a` when it is there, `b` when it is `none`. `b` is worked out only when it
is needed. Its type is the plain type: `note ?? ""` is a `Text`. When `b` is
itself optional, the whole stays optional, and `a ?? b ?? c` reads from the
left: the first that is there.

```leash
fn shown(note: Text?) -> Text {
  note ?? "nothing said"
}

main(note: Text? = none) {
  say shown(note)
}

test "?? gives the fallback for none" {
  run main()
  expect shown(none) == "nothing said"
  expect shown("call after 5") == "call after 5"
  expect ("x".to_int ?? "y".to_int ?? 7) == 7
}
```

### `or(self, other: T) -> T`

The value, or `other` when it is not there, as [`exists`](index.md) says:
when it is `none`, the empty text or the empty list. `note.or("")` is
`note ?? ""`. `or` also stands in for the empty text and the empty list,
which `??` does not: `"".or("x")` is `"x"` and `[].or(["x"])` is `["x"]`,
while neither is ever `none`. On any other value it stands in only for
`none`.

```leash
main(name: Text = "") {
  say name.or("friend")
}

test "or" {
  run main()
  expect "".or("friend") == "friend"
  expect "Ana".or("friend") == "Ana"
  expect "x".to_int.or(0) == 0
}
```

## Reading through: `?.`

### `a?.field`, `a?.method(...)`

The field or the method of `a` when it is there, `none` when it is not. The
result is optional, so it is usually followed by `??`. A chain stops at the
first `none`: `lead?.contact?.email`.

```leash
type Lead { company: Text, note: Text? }

fn note_size(lead: Lead) -> Int {
  lead.note?.len ?? 0
}

main {
  let lead = Lead { company: "Nord", note: "call after 5" }
  say "{note_size(lead)}"
}

test "?. reads through" {
  run main()
  expect note_size(Lead { company: "Nord", note: "call after 5" }) == 12
  expect note_size(Lead { company: "Nord" }) == 0
  expect "Re: hi".strip_prefix("Re: ")?.upper == "HI"
}
```

## Asking whether a value is there

### `a == none`, `a != none`

Whether `a` is `none`, or is there. These are the only comparisons a `T?`
takes as it is.

After the compiler has seen the answer, it reads the value as the plain type
where it cannot be `none`:

- inside `if x != none { ... }`, and after `if x == none { fail "..." }`;
- after `ensure x != none`;
- to the right of `x != none &&` (and of `x == none ||`).

```leash
fn describe(note: Text?) -> Text {
  if note != none && note.len > 20 {
    "a long note"
  } else if note != none {
    "a note of {note.words} words"
  } else {
    "no note"
  }
}

main(note: Text? = none) {
  say describe(note)
}

test "after != none the value reads as a Text" {
  run main()
  expect describe(none) == "no note"
  expect describe("call after 5") == "a note of 3 words"
  expect describe("please call after five o'clock") == "a long note"
}
```

```leash
main(due: Text = "Paid on 2027-03-30") {
  let date = due.to_date
  if date == none {
    fail "no date in {due}"
  }
  say date.add_days(30)
}

test "after fail, the value is there" {
  run main()
  expect done
}
```

### `exists(self) -> Bool`

`false` for `none`, and also for the empty text and the empty list; `true`
otherwise. It asks "is there something here", where `!= none` asks "is this
none". See [Methods on every value](index.md#methods-on-every-value).

```leash
main(note: Text? = none) {
  say "{note.exists}"
}

test "exists" {
  run main()
  expect !"x".to_int.exists
  expect "4".to_int.exists
}
```

## `match`

A `match` on a `T?` takes `none` as a pattern, and must cover it. A name in
an arm takes the value when it is there, as the plain type.

```leash
fn greeting(name: Text?) -> Text {
  match name {
    none => "Hello!"
    n if n.is_blank => "Hello!"
    n => "Hello, {n}!"
  }
}

main(name: Text? = none) {
  say greeting(name)
}

test "match covers none" {
  run main()
  expect greeting(none) == "Hello!"
  expect greeting("Ana") == "Hello, Ana!"
}
```

## Lists of optional values

A list of values some of which are `none` is turned into a list of those
that are there with [`filter_map`](list.md#filter_mapself-f-t--u---listu):

```leash
main(cells: List<Text> = ["12", "n/a", "7"]) {
  say "{cells.filter_map(c => c.to_int)}"
}

test "filter_map keeps what is there" {
  run main()
  expect ["12", "n/a", "7"].filter_map(c => c.to_int) == [12, 7]
}
```

## Reads that may give `none`

[`first`](list.md#firstself---t) and [`last`](list.md#lastself---t) of a
list, and [`Text.int`](text.md#intself---int), are typed with a `?`: an
empty list has no first item, and a text may spell no number. They are held
like any other optional value: `names.first ?? "nobody"`,
`names.first?.len`. [`at`](list.md#atself-n-int---t) is a plain `T`: a
place out of range stops the run. [`sum`](list.md#sumself---int) is a
plain `Int`: the empty list sums to 0, and a sum too large stops the run. A
method that cannot be worked out (`"x".weekday`) stops the run, written
with brackets or without: nothing goes missing silently.

## See also

- [Reference: Optional values](../appendix-01-reference.md#optional-values).
- [Types](../ch03-02-types.md) for declaring fields and inputs with `?`.
