# Bool

`Bool` is the type of a yes or a no: `true` or `false`. It is what every
condition is. An `ensure` is a `Bool` the engine works out on a model's
result; an `if`, a `repeat until`, a `gate` and a policy's `when` each take
one; a method whose name starts with `is_` gives one. A task whose result is
a `Bool` asks a model a yes-or-no question, and the engine holds its answer
to being exactly `true` or `false`.

## Making a Bool

The two values are written `true` and `false`. Every comparison gives one
(`n > 3`, `kind == "bug"`), and so does every `is_…` method
(`email.is_email`, `n.is_even`), `contains`, `starts_with`, `all` and `any`.

```leash
fn needs_review(cents: Int, vip: Bool) -> Bool {
  cents > 50000 || (vip && cents > 10000)
}

main(cents: Int = 20000, vip: Bool = true) {
  say "{needs_review(cents, vip)}"
}

test "a condition is a Bool" {
  run main()
  expect needs_review(60000, false)
  expect needs_review(20000, true)
  expect !needs_review(20000, false)
}
```

A `Bool` is never a number and never a text. `if 1 { … }` is refused, and so
is `true + 1`. Written into a text it is `"true"` or `"false"`.

## Operators

| Written | Gives | Meaning |
|---|---|---|
| `!a` | `Bool` | not: `!true` is `false` |
| `a && b` | `Bool` | and: true when both are |
| `a \|\| b` | `Bool` | or: true when either is |
| `a == b`, `a != b` | `Bool` | the same, not the same |

`&&` and `||` work out their right side only when they must. In
`list.len > 0 && list.at(1) == "x"`, the `.at(1)` is never asked of an
empty list: when the left side of `&&` is false, so is the whole, and when
the left side of `||` is true, so is the whole. The compiler knows this too:
to the right of `note != none &&`, `note` reads as a value that is there
(see [Optional values](optional.md#asking-whether-a-value-is-there)).

```leash
fn first_is_x(items: List<Text>) -> Bool {
  items.len > 0 && items.at(1) == "x"
}

main {
  say "{first_is_x([])}"
}

test "the right side of && is not worked out when the left is false" {
  run main()
  expect !first_is_x([])
  expect first_is_x(["x", "y"])
  expect true || [1].at(5) == 1
}
```

`!`, `&&` and `||` take a `Bool` on each side and nothing else; the words
`not` and `and` are reserved but are not operators. A `Bool` is not ordered:
`true < false` is refused.

```leash,fails
main(count: Int = 3) {
  if count && true {
    say "some"
  }
}
```

```text
main.leash:2:12: the left of `&&` is an Int: it must be true or false
```

The fix is to say what of the number is meant: `count > 0 && true`.

## Choosing with a Bool

`if` gives one of two values, and `match` on a `Bool` must cover `true` and
`false`:

```leash
main(urgent: Bool = true) {
  let tone = if urgent { "today" } else { "this week" }
  let label = match urgent {
    true => "URGENT"
    false => "normal"
  }
  say "{label}: answer {tone}"
}

test "if and match on a Bool" {
  run main()
  expect (if true { "today" } else { "this week" }) == "today"
}
```

## A Bool from outside

A `Bool` input given on the command line is written `true` or `false`
(`leash run . urgent=false`). A column of a CSV read with
[`Type.from_csv`](functions.md#typefrom_csvtext-text---listtype) gives a
`Bool` for `true`, `yes`, `y`, `1`, `oui` or `ja`, and `false` for `false`,
`no`, `n`, `0`, `non`, `nein` or an empty cell, capitals aside; any other word
stops the run with `… is not a yes or a no`.

```leash
type Customer { name: Text, vip: Bool }

main {
  let rows = Customer.from_csv("name,vip\nAna,yes\nLouis,Non\nMia,")
  say "{rows.count(c => c.vip)} VIP"
}

test "yes and no in a CSV" {
  run main()
  expect Customer.from_csv("name,vip\nAna,yes\nLouis,Non\nMia,").map(c => c.vip) == [true, false, false]
}
```

## An Approval is a Bool

The answer to `ask role -> ok: Approval { … }` is an `Approval`: a person's
yes. It reads as a `Bool` wherever one is wanted. See
[Approval and other built-in types](builtin-types.md#approval).

## Methods

A `Bool` has no methods of its own. It has those every value has, described
in [the standard library's index](index.md#methods-on-every-value):

### `exists(self) -> Bool`

Always `true` for a `Bool`, `false` included: `exists` asks whether there is
a value, not whether it is true.

```leash
main(sent: Bool = false) {
  say "{sent.exists}"
}

test "false exists" {
  run main()
  expect false.exists
}
```

### `to_text(self) -> Text`

`"true"` or `"false"`.

```leash
main(sent: Bool = false) {
  let line = "sent: " + sent.to_text
  say line
}

test "to_text" {
  run main()
  expect true.to_text == "true"
  expect "{false}" == "false"
}
```

### `to_json(self) -> Text`

`"true"` or `"false"`, as JSON writes them: the same as `to_text`.

```leash
main {
  say true.to_json
}

test "to_json" {
  run main()
  expect false.to_json == "false"
}
```

## See also

- [Operators](../appendix-03-operators.md) for how `!`, `&&` and `||` bind.
- [Control flow](../ch03-05-control-flow.md) for `if`, `match` and loops.
