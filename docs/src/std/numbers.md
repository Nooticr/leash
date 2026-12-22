# Int

`Int` is Leash's one kind of number: a whole number, signed, 64 bits wide,
from −9,223,372,036,854,775,808 to 9,223,372,036,854,775,807. It counts
things (words, items, days, attempts) and holds amounts of money in their
smallest unit: 18.50 euros is the `Int` 1850. An amount that carries its
currency is a [`Money`](money.md).

## There is no Float

Leash has no `Float` and no decimal numbers at all. A program that handles
money, quantities and due dates needs its sums to be exact, and a binary
floating-point number is not: `4.35 * 100` is `434.99999999999994` in most
languages. So a decimal written in code is refused:

```leash,fails
main {
  let price = 18.50
  say "{price}"
}
```

```text
main.leash:2:15: `18.50`: decimal numbers are not part of the language: use whole numbers, or, for an amount of money, write its currency: `18.50 EUR`
```

If it is a price, the fix is to write its currency, `18.50 EUR`, and hold a
[`Money`](money.md). Otherwise it is to say what unit the number counts. An amount in euros becomes a
number of cents (`1850`); a rate of 12.5% becomes a number of tenths of a
percent (`125`), or of basis points. The methods below then do what a
decimal would have done, exactly:

- [`to_cents`](text.md#to_centsself---int) and
  [`to_scaled`](text.md#to_scaledself-places-int---int) read a decimal
  written in a text into a whole number;
- [`div_round`](#div_roundself-b-int---int) divides and rounds as accounts
  round;
- [`to_decimal`](#to_decimalself-places-int---text),
  [`to_grouped`](#to_groupedself-places-int---text) and
  [`to_money`](#to_moneyself---text) write the whole number back with its
  decimals.

Listing N-1 does a whole computation this way: a price read from a text, a
VAT rate in tenths of a percent, the tax rounded to the cent, and the total
written back.

*Listing N-1: VAT on a price, without a decimal (main.leash)*

```leash
fn with_vat(price_cents: Int, rate_tenths: Int) -> Int {
  let tax = (price_cents * rate_tenths).div_round(1000)
  price_cents + tax
}

main(price: Text = "€18.50", rate_tenths: Int = 200) {
  let cents = price.to_cents ?? 0
  say "total {with_vat(cents, rate_tenths).to_money}"
}

test "20% of 18.50 is 3.70" {
  run main()
  expect with_vat(1850, 200) == 2220
  expect with_vat(1850, 200).to_money == "22.20"
  expect with_vat(999, 55) == 1054
}
```

```bash
$ leash run . --quiet yes
total 22.20
```

`with_vat(999, 55)`: 5.5% of 9.99 is 0.54945, which rounds to 0.55, so the
total is 10.54, held as 1054.

A decimal still appears in two places of a program, both outside
expressions: an agent's `price` and a policy's money limit (`limit money
"2.00" USD`). They are written as texts. The engine's `calc` tool, which a
model uses for its own arithmetic, also works in exact fractions; see
[Built-in functions](functions.md#the-engines-tools).

## Making an Int

A whole number is written with its digits: `42`, `-7`, `0`. There is no `_`
between digits and no hexadecimal. A text becomes a number through
[`to_int`](text.md#to_intself---int) (a whole number) or
[`to_cents`](text.md#to_centsself---int) (an amount), each of which may give
`none`. A model's answer of type `Int` is held to being a whole number by
the engine before any `ensure` reads it.

## Operators

| Written | Gives | Notes |
|---|---|---|
| `a + b`, `a - b`, `a * b` | `Int` | a result past the limits stops the run: `… is too large a number` |
| `a / b` | `Int` | whole division, towards zero: `7 / 2` is 3, `-7 / 2` is −3 |
| `a % b` | `Int` | what is left, with the sign of `a`: `-7 % 2` is −1, `7 % -2` is 1 |
| `-a` | `Int` | minus |
| `a == b`, `a != b` | `Bool` | |
| `a < b`, `a <= b`, `a > b`, `a >= b` | `Bool` | only numbers are ordered; one comparison per expression |

Division by zero, with `/`, `%` or `div_round`, stops the run with
`nothing can be divided by zero`. An operation never wraps around and never
loses a digit: it gives the exact answer or stops. See
[Operators](../appendix-03-operators.md) for how they bind.

```leash
main(a: Int = 7, b: Int = 2) {
  say "{a / b} {a % b} {-a / b} {-a % b}"
}

test "whole division goes towards zero" {
  run main()
  expect 7 / 2 == 3
  expect -7 / 2 == -3
  expect -7 % 2 == -1
  expect 7 % -2 == 1
}
```

One thing to know about `-` in front of a method: a method binds tighter
than a minus, so `-cents.abs` is `-(cents.abs)`, never above 0. A number
written with its sign is one value: `-5.abs` is `(-5).abs`, which is 5.

## How methods are written

A method is written after the number: `n.abs`, `cents.to_money`. One that
takes nothing is written without brackets, or with empty ones
(`n.abs()`, `n.int()`). A literal takes
methods too: `7.padded(3)`. In the headings, `self` is the number the method
is asked of.

---

## Sign and parity

### `abs(self) -> Int`

The number without its sign. The smallest `Int`, which has no positive
counterpart, stops the run (`the number is too large`). The function
[`abs(n)`](functions.md#absn-int---int) is the same.

```leash
main(change: Int = -350) {
  say "{change.abs}"
}

test "abs" {
  run main()
  expect (-350).abs == 350
  expect 0.abs == 0
}
```

### `signum(self) -> Int`

−1 for a number below zero, 0 for zero, 1 above.

```leash
main(balance: Int = -12) {
  let word = match balance.signum {
    -1 => "owed"
    0 => "settled"
    _ => "in credit"
  }
  say word
}

test "signum" {
  run main()
  expect (-12).signum == -1
  expect 0.signum == 0
  expect 40.signum == 1
}
```

### `is_zero(self) -> Bool`

Whether the number is 0.

```leash
main(left: Int = 0) {
  say "{left.is_zero}"
}

test "is_zero" {
  run main()
  expect 0.is_zero
  expect !1.is_zero
}
```

### `is_positive(self) -> Bool`

Whether the number is above zero. Zero is not positive.

```leash
main(stock: Int = 3) {
  say "{stock.is_positive}"
}

test "is_positive" {
  run main()
  expect 3.is_positive
  expect !0.is_positive
}
```

### `is_negative(self) -> Bool`

Whether the number is below zero. Zero is not negative.

```leash
main(balance: Int = -1) {
  say "{balance.is_negative}"
}

test "is_negative" {
  run main()
  expect (-1).is_negative
  expect !0.is_negative
}
```

### `is_even(self) -> Bool`

Whether the number divides by 2. Zero is even, and so is −4.

```leash
main(row: Int = 4) {
  say "{row.is_even}"
}

test "is_even" {
  run main()
  expect 4.is_even
  expect 0.is_even
  expect (-4).is_even
  expect !3.is_even
}
```

### `is_odd(self) -> Bool`

Whether the number does not divide by 2. −3 is odd.

```leash
main(row: Int = 3) {
  say "{row.is_odd}"
}

test "is_odd" {
  run main()
  expect 3.is_odd
  expect (-3).is_odd
  expect !0.is_odd
}
```

---

## Arithmetic

### `pow(self, exponent: Int) -> Int`

The number multiplied by itself `exponent` times. Anything to the power 0 is
1, `0.pow(0)` included. An exponent below zero stops the run (there is no
fraction to give), and so does a result too large. The function
[`pow(n, exponent)`](functions.md#pown-int-exponent-int---int) is the same.

```leash
main(places: Int = 3) {
  say "{10.pow(places)}"
}

test "pow" {
  run main()
  expect 10.pow(3) == 1000
  expect 2.pow(0) == 1
  expect 0.pow(0) == 1
}
```

### `div_round(self, b: Int) -> Int`

The number divided by `b`, rounded to the nearest whole number, a half away
from zero, as accounts round: `7.div_round(2)` is 4 and `(-7).div_round(2)`
is −4. Where `/` drops what is left, `div_round` rounds it. Dividing by zero
stops the run. The function
[`div_round(a, b)`](functions.md#div_rounda-int-b-int---int) is the same.

```leash
fn share(total_cents: Int, people: Int) -> Int {
  total_cents.div_round(people)
}

main(total: Int = 1000, people: Int = 3) {
  say share(total, people).to_money
}

test "div_round rounds a half away from zero" {
  run main()
  expect share(1000, 3) == 333
  expect 7.div_round(2) == 4
  expect (-7).div_round(2) == -4
  expect 5.div_round(3) == 2
  expect 7 / 2 == 3
}
```

### `min(self, other: Int) -> Int`

The smaller of the number and `other`. The function
[`min(a, b)`](functions.md#mina-int-b-int---int) is the same. On a list,
[`min`](list.md#minself---int) is the smallest item.

```leash
main(asked: Int = 120) {
  say "{asked.min(100)}"
}

test "min" {
  run main()
  expect 120.min(100) == 100
  expect 3.min(9) == 3
}
```

### `max(self, other: Int) -> Int`

The larger of the number and `other`. The function
[`max(a, b)`](functions.md#maxa-int-b-int---int) is the same.

```leash
main(left: Int = -5) {
  say "{left.max(0)}"
}

test "max" {
  run main()
  expect (-5).max(0) == 0
  expect 3.max(9) == 9
}
```

### `clamp(self, least: Int, most: Int) -> Int`

The number held between `least` and `most`: `least` when it is below,
`most` when it is above, itself otherwise. `least` above `most` stops the
run (``.clamp(10, 0)`: the least is above the most``).

```leash
main(score: Int = 140) {
  say "{score.clamp(0, 100)}"
}

test "clamp" {
  run main()
  expect 140.clamp(0, 100) == 100
  expect (-3).clamp(0, 100) == 0
  expect 50.clamp(0, 100) == 50
  expect 4.clamp(4, 4) == 4
}
```

### `int(self) -> Int`

The number itself. It exists so that `x.int` reads the same whether `x` is a
number or a text that spells one; see [`Text.int`](text.md#intself---int).

```leash
main {
  say "{7.int}"
}

test "int of a number is the number" {
  run main()
  expect 7.int == 7
}
```

---

## Writing a number

### `to_decimal(self, places: Int) -> Text`

The number written with `places` decimals, the last `places` digits after a
dot: `106050.to_decimal(2)` is `"1060.50"`. It is how a whole number of cents
is written as euros. Zeros are added in front where needed (`5` with two
places is `"0.05"`), the sign is kept, and `places` of 0 writes the number as
it is. `places` must be 0 to 12. The function
[`decimal(n, places)`](functions.md#decimaln-int-places-int---text) is the
same.

```leash
main(cents: Int = 106050) {
  say cents.to_decimal(2)
}

test "to_decimal" {
  run main()
  expect 106050.to_decimal(2) == "1060.50"
  expect 5.to_decimal(2) == "0.05"
  expect (-5).to_decimal(2) == "-0.05"
  expect 1234.to_decimal(0) == "1234"
}
```

### `to_grouped(self, places: Int) -> Text`

The same as `to_decimal`, with a comma between thousands:
`106050.to_grouped(2)` is `"1,060.50"`. The function
[`grouped(n, places)`](functions.md#groupedn-int-places-int---text) is the
same.

```leash
main(people: Int = 1234567) {
  say people.to_grouped(0)
}

test "to_grouped" {
  run main()
  expect 1234567.to_grouped(0) == "1,234,567"
  expect 106050.to_grouped(2) == "1,060.50"
  expect (-123456).to_grouped(2) == "-1,234.56"
}
```

### `to_money(self) -> Text`

A number of hundredths written as an amount: `to_grouped(2)`.
`492009.to_money` is `"4,920.09"`. It writes no currency: put the code or
sign beside it.

```leash
main(cents: Int = 492009) {
  say "EUR {cents.to_money}"
}

test "to_money" {
  run main()
  expect 492009.to_money == "4,920.09"
  expect 0.to_money == "0.00"
  expect (-492009).to_money == "-4,920.09"
}
```

### `padded(self, width: Int) -> Text`

The number written with zeros in front up to `width` characters:
`7.padded(3)` is `"007"`. A minus counts in the width (`(-7).padded(3)` is
`"-07"`). A number already as wide or wider is written as it is. `width`
must be 0 to 40. The function
[`padded(n, width)`](functions.md#paddedn-int-width-int---text) is the same.

```leash
main(number: Int = 42) {
  say "INV-{number.padded(5)}"
}

test "padded" {
  run main()
  expect 42.padded(5) == "00042"
  expect (-7).padded(3) == "-07"
  expect 12345.padded(3) == "12345"
}
```

---

## Methods every value has

A number also has `exists` (always true for a number, zero included),
`or`, `to_text` (`7.to_text` is `"7"`), `to_json` and `vouch`. They are
described in [the standard library's index](index.md#methods-on-every-value).

## See also

- [Text](text.md#reading-numbers-and-amounts) for reading numbers and amounts
  out of a text.
- [List](list.md) for `sum`, `min`, `max` and `sum_by` over many numbers.
- [Built-in functions](functions.md) for `range`, `min`, `max`, `abs`,
  `pow`, `div_round`, `scaled`, `decimal`, `grouped` and `padded`.
