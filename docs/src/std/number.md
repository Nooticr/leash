# Number

`Number` is a number that need not be whole: a score of 0.87, a rate of 5.5%,
a temperature. What counts things (words, items, days) is an
[`Int`](numbers.md), and an amount that is paid is a [`Money`](money.md).

A `Number` is worked out in **decimal**, as a person does it with a pencil.
`0.1 + 0.2` is 0.3 and `4.35 * 100` is 435, where most languages, which
work in binary, give 0.30000000000000004 and 434.99999999999994.

*Listing R-1: a share of answers, and a price with tax (main.leash)*

```leash
fn share(right: Int, asked: Int) -> Number {
  right.to_number / asked
}

fn tax_of(price: Money, rate: Number) -> Money { price * rate }

main(right: Int = 7, asked: Int = 8, price: Money = 19.99 EUR, rate: Number = 0.2) {
  say "{share(right, asked).percent(1)} right"
  say "{price} and {tax_of(price, rate)} of tax"
}

test "a share is not cut to a whole number" {
  run main()
  expect share(7, 8) == 0.875
  expect tax_of(19.99 EUR, 0.2) == 4.00 EUR
}
```

```bash
$ leash run . --quiet yes
87.5% right
19.99 EUR and 4.00 EUR of tax
```

## What a Number holds

A `Number` keeps **15 digits**, however large or small it is: `6.02e23` and
`1.5e-20` are held as exactly as `0.87`. A sum, a
product or a division that needs more digits is rounded to those 15, a half
away from zero: `1 / 3.0` is `0.333333333333333`. One that is whole keeps every
digit where an [`Int`](numbers.md) can hold it, up to about nine billion billion.

The largest is what a JSON number holds, about 1.8 × 10^308. One that would be
larger stops the run.

A number written in a program with more than 15 digits is refused:

```leash,fails
main {
  let pi = 3.1415926535897932
  say "{pi}"
}
```

```text
main.leash:2:12: `3.1415926535897932`: a Number keeps 15 digits
```

Outside the program it is a JSON number, in a tool's inputs, a model's
answer, a journal. A database's `numeric` and `double precision` columns are
read into one, and a cell of a CSV file.

## Int and Number

A whole number may be given wherever a `Number` is expected: `share: 1` in a
record, `half(3)`, `[1, 2.5]`, which is a `List<Number>`. An operator with a
`Number` on either side gives a `Number`.

The other way is refused, since something would be lost and the program has
to say how: [`round`](#roundself---int), [`floor`](#floorself---int) or
[`ceil`](#ceilself---int).

```leash,fails
main(score: Number = 2.5, names: List<Text> = ["Ana", "Bo", "Cy"]) {
  say names.at(score)
}
```

```text
main.leash:2:12: the number given to `.at` is a Number, where an Int is expected
```

The type of the two sides decides what `/` does, not how the values happen to
be written. `7 / 2` is 3, because both are `Int`s. `score / 2` is 1.5 when
`score` is a `Number` that is 3.

## Making a Number

It is written with a point and a digit on each side: `0.5`, `-2.75`, `3.0`.
There is no `.5`. An exponent says by how many places the point moves:
`6.02e23`, `1.5e-20`, `1e6`. An `Int` becomes one with
[`to_number`](numbers.md#to_numberself---number), and a text with
[`to_number`](text.md#to_numberself---number), which gives `none` when the
text is no number.

A model asked for a `Number` is held to answering one. What the number may be
is for an `ensure` to say:

```leash,fragment
type Verdict { score: Number, why: Text }

verdict: Verdict = task grade {
  goal: "How well does this answer the question, from 0 to 1? {answer}"
  ensure verdict.score >= 0 && verdict.score <= 1  else "a score from 0 to 1"
}
```

## Operators

| Written | Gives | Notes |
|---|---|---|
| `a + b`, `a - b`, `a * b` | `Number` | exact, or rounded to 15 digits |
| `a / b` | `Number` | `7.0 / 2` is 3.5; by zero, it stops the run |
| `a % b` | `Number` | what is left, with the sign of `a`: `5.5 % 2` is 1.5 |
| `price * a`, `a * price` | `Money` | an amount at a rate, to the nearest of its smallest unit |
| `-a` | `Number` | minus |
| `a == b`, `a != b` | `Bool` | `3 == 3.0` is true |
| `a < b`, `a <= b`, `a > b`, `a >= b` | `Bool` | with an `Int` on either side too |

---

## Rounding

### `rounded(self, places: Int) -> Number`

To so many places after the point, a half away from zero.

```leash
main(score: Number = 0.875) {
  say "{score.rounded(2)}"
}

test "rounded" {
  run main()
  expect 0.875.rounded(2) == 0.88
  expect (-2.5).rounded(0) == -3
  expect 1.5.rounded(4) == 1.5
}
```

### `round(self) -> Int`

The nearest whole number, a half away from zero.

### `floor(self) -> Int`

The whole number at or below it: `-0.5.floor` is −1.

### `ceil(self) -> Int`

The whole number at or above it.

```leash
main(hours: Number = 3.2) {
  say "{hours.ceil} hours to pay, {hours.floor} of them whole"
}

test "to a whole number" {
  run main()
  expect 2.5.round == 3
  expect 3.7.floor == 3
  expect (-0.5).floor == -1
  expect 1e6.floor == 1000000
  expect 3.2.ceil == 4
  expect 3.0.ceil == 3
}
```

## Writing it for a person

Written into a text, a `Number` has the digits it needs and no more: 3 is
`3`, not `3.0`. From 10^21 up, and under 10^-18, it has an exponent: `6.02e23`.
These write it with a fixed number of places, and round it to
them.

### `fixed(self, places: Int) -> Text`

### `grouped(self, places: Int) -> Text`

The same, with a comma between thousands.

### `percent(self, places: Int) -> Text`

A share, written in hundredths.

```leash
main(total: Number = 1060.5, share: Number = 0.875) {
  say "{total.fixed(2)}, {total.grouped(2)}, {share.percent(0)}"
}

test "for a person" {
  run main()
  expect 1060.5.fixed(2) == "1060.50"
  expect 1060.5.grouped(2) == "1,060.50"
  expect 0.875.percent(1) == "87.5%"
  expect 0.875.percent(0) == "88%"
}
```

## Comparing and bounding

### `min(self, other: Number) -> Number`

### `max(self, other: Number) -> Number`

### `clamp(self, least: Number, most: Number) -> Number`

Held between a least and a most. A least above the most stops the run.

### `abs(self) -> Number`

### `is_zero`, `is_positive`, `is_negative` → `Bool`

```leash
main(score: Number = 1.2) {
  say "{score.clamp(0, 1)}"
}

test "bounds" {
  run main()
  expect 1.2.clamp(0, 1) == 1
  expect 1.4.min(2) == 1.4
  expect (-0.5).abs == 0.5
  expect (-0.5).is_negative
}
```

## Powers and roots

### `pow(self, times: Int) -> Number`

Multiplied by itself so many times. Below zero, one divided by that.

### `sqrt(self) -> Number?`

Its square root, or `none` below zero.

```leash
fn grown(start: Number, rate: Number, years: Int) -> Number {
  start * (rate + 1).pow(years)
}

main(rate: Number = 0.05, years: Int = 10) {
  say "1000 becomes {grown(1000, rate, years).fixed(2)}"
}

test "powers" {
  run main()
  expect grown(1000, 0.05, 10).fixed(2) == "1628.89"
  expect 1.05.pow(2) == 1.1025
  expect 2.0.pow(-2) == 0.25
  expect 6.25.sqrt == 2.5
  expect (-1.0).sqrt == none
}
```

## Lists of numbers

A `List<Number>` has what a [`List<Int>`](list.md) has: `sum`, `min`, `max`,
`sort`, `sum_by` and the rest. One of them differs. The `average` of `Int`s is
the nearest `Int`; the `average` of `Number`s is a `Number`:

```leash
fn mean(scores: List<Number>) -> Number { scores.average ?? 0 }

main(scores: List<Number> = [1, 0.5, 0.75]) {
  say "{mean(scores)}"
}

test "a mean" {
  run main()
  expect mean([1, 2]) == 1.5
  expect [1, 2].average == 2
}
```

## Its name

A type a program itself names `Number` is used in place of this one, and what
only a `Number` is asked (`rounded`, `percent`…) may still name a program's
methods.

## See also

- [Int](numbers.md) for whole numbers, and [Money](money.md) for amounts.
- [Text](text.md#reading-numbers-and-amounts) for reading a number written for
  people (`"1 060,50"`).
- The engine's [`calc`](functions.md#the-engines-tools) tool, which a model
  uses for its own arithmetic, and which works in fractions.
