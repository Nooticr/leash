# Money

`Money` is an amount with its currency: `18.50 EUR`, `1500 JPY`. It is exact,
it knows how many decimals its currency has, and it is never added to or
compared with an amount in another one.

An amount of cents in an [`Int`](numbers.md) is exact too, but the number
does not say what it counts. `1500` is fifteen euros, or fifteen hundred yen,
which have no cents; a program that reads one as the other is wrong by a
hundred times, and nothing says so. A program that deals in one currency can
go on with whole numbers. One that deals in two should hold `Money`.

## Writing an amount

A number and the three letters of a currency, on one line:

*Listing N-1: a purchase in two currencies (main.leash)*

```leash
type Line { what: Text  qty: Int  price: Money }

fn worth(lines: List<Line>) -> Money = lines.sum_by(l => l.price * l.qty) ?? 0 JPY

main(rate: Text = "0.0061") {
  let lines = [
    Line { what: "ink", qty: 3, price: 1500 JPY },
    Line { what: "paper", qty: 2, price: 900 JPY },
  ]
  let total = worth(lines)
  let euros = total.converted(rate, "EUR")
  say "{total.grouped} is {euros} at {rate}"
}

test "an amount keeps its currency" {
  run main()
  expect (1500 JPY).converted(0.0061, "EUR") == 9.15 EUR
  expect (18.50 EUR).minor == 1850
  expect (1500 JPY).minor == 1500
  expect 18.5 EUR == 18.50 EUR
}
```

```bash
$ leash run . --quiet yes
6,300 JPY is 38.43 EUR at 0.0061
```

Decimals left out are zeros: `18 EUR` is 18.00 EUR. More decimals than the
currency has are refused, since rounding is a decision the program has to
make: `18.505 EUR` and `1.5 JPY` do not compile. The currencies are those of
ISO 4217, in capitals.

A type the program itself names `Money` is the program's: the built-in one
gives way to it.

## What can be done with it

| Written | Gives |
|---|---|
| `a + b`, `a - b` | the sum, the difference, in the same currency |
| `a * 3`, `3 * a`, `-a` | the amount so many times, or with the other sign |
| `a < b`, `a >= b`… | which is larger, in the same currency |
| `a == b` | whether they are the same amount in the same currency |
| `xs.sum`, `xs.sum_by(x => …)` | `Money?`: the sum, or none of an empty list, which is in no currency |
| `xs.min`, `xs.max`, `xs.sort`, `.sort_by`, `.max_by`, `.min_by` | as of numbers |

`a / 3` does not compile: a third of 10.00 EUR is no amount of euros. Say
which you mean: [`.shares(3)`](#sharesself-n-int---listmoney), which add up to
the whole, or [`* 0.3333`](#timesself-rate-number---money), which is
rounded.

Two currencies are never put together. Written out, they do not compile:

```leash,fails
main {
  let total = 5 EUR + 3 USD
  say "{total}"
}
```

```text
main.leash:2:3: 5.00 EUR and 3.00 USD are in two currencies: they cannot be put together. Convert one first, `.converted(0.92, "EUR")`, at a rate the program gives
```

When the currencies are only known as the program runs, an amount in one
added to or compared with an amount in the other stops the run, with the same
words.

The language has no rate of its own. A rate is a fact of a day and of a bank:
it comes from a tool or an input, so the journal holds the one that was used.

## Methods

### minor(self) -> Int

How many of the currency's smallest unit: the number that Stripe, Adyen and
the commerce protocols put on the wire. `(18.50 EUR).minor` is 1850,
`(1500 JPY).minor` is 1500, `(1.234 KWD).minor` is 1234. The function
`money(1850, "EUR")` goes the other way.

### currency(self) -> Text

Its three letters: `"EUR"`.

### amount(self) -> Text

The amount alone, with its decimals: `"1060.50"`. Written into a text with no
method, an amount has both: `"{total}"` is `"1060.50 EUR"`.

### grouped(self) -> Text

For a person to read: `"1,060.50 EUR"`.

### converted(self, rate: Number, currency: Text) -> Money

The amount in another currency, `rate` being what one unit of its own is worth
there: `(1500 JPY).converted(0.0061, "EUR")` is 9.15 EUR. The result is worked
out in one step and rounded once, to the nearest smallest unit, a half away
from zero.

### times(self, rate: Number) -> Money

The amount at a rate, in its own currency, rounded the same way, as
`price * rate` is: 20% of 19.99 EUR is `(19.99 EUR).times(0.2)`, 4.00 EUR.

Both also take a rate written in a text, `"0.0061"`, as a file or a setting
may hold it, with up to twelve decimals.

### shares(self, n: Int) -> List&lt;Money&gt;

So many shares that add up to the amount exactly. What does not divide goes to
the first ones, one smallest unit each: `(10.00 EUR).shares(3)` is 3.34, 3.33
and 3.33 EUR.

### abs, min, max, is_zero, is_positive, is_negative

As of an [`Int`](numbers.md). `.min` and `.max` take an amount in the same
currency.

## Reading an amount

`money(minor, currency)` makes one from a whole number: what an API answered,
a column of cents. A currency that does not exist stops the run.

`money_in(text, currency)` reads one however it is written, `Money?`:
`money_in("1 060,50 €", "EUR")` is 1060.50 EUR. The program names the
currency, because a `$` alone does not.

*Listing N-2: amounts from outside (main.leash)*

```leash
main(price: Text = "CHF 1'250.50", cents: Int = 1999) {
  let asked = money_in(price, "CHF") ?? 0 CHF
  ensure asked.is_positive else "no price in `{price}`"
  let fee = money(cents, "CHF")
  say "{asked + fee}"
}

test "read and added" {
  run main()
  expect money_in("1 060,50 €", "EUR") ?? 0 EUR == 1060.50 EUR
  expect money_in("1 060,50", "JPY") == none
  expect money(5, "KWD") == 0.005 KWD
}
```

## Outside the program

Everywhere a value is JSON (a tool's arguments, the journal, an input, what a
model hands in) an amount is

```json
{"money": "18.50", "currency": "EUR"}
```

with exactly the decimals of its currency. A model that answers `"18.5"` or
`"18.505"` is told what is wrong and tries again. A cell of a CSV file, an
input on the command line (`total="18.50 EUR"`) and a tool that answers in
text may write `18.50 EUR`.

A service that wants another form is given it: `amount: price.minor,
currency: price.currency`.

## Limits on what is spent

A rule of the policy compares an amount with one it writes, and a limit adds
amounts up in a currency:

*Listing N-3: who may spend what (main.leash)*

```leash
use roles { buyer, finance }

api bank {
  url: "https://bank.example"
  tool pay(order: Text, amount: Money) -> Text once by order post "/payments" "Pays an order."
}

policy {
  rule payments for bank.pay {
    auto when amount <= 500 EUR
    ask finance when amount <= 10000 EUR
    never otherwise
  }
  limit total bank.pay.amount to 20000.00 EUR per day
}

workflow settle(order: Text, amount: Money) -> Text {
  access { run: [buyer] }
  call pay(order: order, amount: amount) -> receipt: Text
  return receipt
}

test "a small one goes alone" {
  tool pay returns "paid"
  run settle(order: "PO-1", amount: 480 EUR) as buyer
  expect done
}

test "a larger one waits for finance" {
  tool pay returns "paid"
  run settle(order: "PO-2", amount: 4800 EUR) as buyer
  expect waiting
}

test "dollars are not a way round a limit in euros" {
  tool pay returns "paid"
  run settle(order: "PO-3", amount: 1 USD) as buyer
  expect failed
}
```

A limit in euros speaks of euros only, so a payment in a currency the policy
keeps no total of is refused, and so is an amount below zero, which would
make room for a larger one. A rule that cannot be worked out, because it
compares euros with dollars, is held to its strictest arm. To pay in two
currencies, write a limit for each.
