# Text

`Text` is the type of every piece of writing a program handles: a name typed
by a person, the answer a model hands in, the body of an email a tool
fetched, the line a `say` prints. Most of what a workflow checks about a
model's work is a question about a text: is it short enough, does it name the
customer, does it hold the amount, is it in French. The methods on this page
are how those questions are written, so that the engine, not the model,
answers them.

A text is a sequence of Unicode characters. It never changes: every method
that seems to change a text gives a new one and leaves the old one as it was.

## Making a text

A text is written between double quotes. Inside it, `{...}` holds any
expression, and its value is written in. A text between three quotes spans
several lines; the margin its lines share is not part of it. `+` puts two
texts end to end; any other value is written into the text that holds it
(`"n={3}"`, not `"n=" + 3`, which the compiler refuses).

```leash
main(name: Text = "Ana", count: Int = 3) {
  let greeting = "Hello, {name}! You have {count * 2} messages."
  let joined = "Dear " + name + ","
  let letter = """
    {joined}
    Your order has shipped.
    """
  say greeting
  say letter
}

test "texts are made by quotes, braces and +" {
  run main()
  expect "Hello, {"Ana"}!" == "Hello, Ana!"
  expect "Dear " + "Ana" + "," == "Dear Ana,"
  expect "n={3}" == "n=3"
}
```

The escapes a text knows are `\n` (a new line), `\t` (a tab), `\r` (a carriage return, which the lines of a mail or of some CSV files end with, before `\n`), `\"` (a
quote), `\\` (a backslash), and `\{` and `\}` (braces that hold no value).
Any other backslash is refused by the compiler.

Two texts are compared with `==` and `!=`, letter for letter, capitals
included. They cannot be ordered: `<`, `>`, `<=` and `>=` take whole numbers
only, and `"b" > "a"` is refused. To put texts in order, use
[`sort`](list.md#sortself---listt) on a list of them.

## Url, Audio, Image and the other files

Several built-in types are texts underneath, and have every method on this
page:

- `Url` is a web address. It reads as a text, and adds
  [`host`](#hostself---text).
- `Audio` and `Image` are a recording and a picture, known by the path of
  their file (`"memo.wav"`, `"out/r1/cover.png"`). A model that hears, speaks
  or draws takes or hands in one of them; see
  [Approval and other built-in types](builtin-types.md).
- `Video`, `Document`, `Model3D` and `File` are other files, by their path
  too ([below that page](builtin-types.md#video-document-model3d-and-file)).

A text stands where a `Url`, an `Audio` or an `Image` is wanted, and the
other way round. A recording never stands where a picture is wanted.

## How methods are written

A method is written after the value, with a dot: `name.upper`. A method that
takes nothing may be written with empty brackets or without: `t.len` and
`t.len()` are the same, as are `t.is_empty` and `t.is_empty()`. Methods chain from left to right:
`raw.trim.lower.to_words`. The headings below give each method's
signature as Rust writes one: `self` is the text the method is asked of,
then what it takes, then, after `->`, what it gives. `Int?` and `Text?` are
values that may be `none`; see [Optional values](optional.md).

---

## Size and emptiness

### `len(self) -> Int`

The number of characters in the text. A character is a Unicode scalar value,
not a byte: `"héllo".len` is 5, though `é` takes two bytes. The empty text
has length 0.

```leash
fn fits(subject: Text) -> Bool {
  subject.len <= 60
}

main(subject: Text = "Your invoice for March") {
  say "{fits(subject)}"
}

test "len counts characters, not bytes" {
  run main()
  expect "héllo".len == 5
  expect "".len == 0
  expect fits("Your invoice for March")
}
```

### `words(self) -> Int`

How many words the text holds: the runs of characters between spaces, tabs
and line breaks. Punctuation stays with its word, so `"Hello, world!"` has
two. A text of spaces only has none. This is the count to use in an `ensure`
that limits a model's answer.

```leash
main(reply: Text = "Thanks, Ana. Your refund is on its way.") {
  say "{reply.words} words"
}

test "words counts what spaces set apart" {
  run main()
  expect "Thanks, Ana. Your refund is on its way.".words == 8
  expect "one\ntwo  three".words == 3
  expect "   ".words == 0
}
```

### `is_empty(self) -> Bool`

Whether the text has no character at all. A text of one space is not empty;
use [`is_blank`](#is_blankself---bool) to treat spaces as nothing.

```leash
main(note: Text = "") {
  say "{note.is_empty}"
}

test "is_empty is true only for the empty text" {
  run main()
  expect "".is_empty
  expect !" ".is_empty
}
```

### `is_blank(self) -> Bool`

Whether the text holds nothing but spaces, tabs and line breaks. The empty
text is blank. Use it on what a person typed, where a few spaces mean
nothing was said.

```leash
main(comment: Text = "  \n ") {
  say "{comment.is_blank}"
}

test "is_blank ignores spaces and line breaks" {
  run main()
  expect " \n ".is_blank
  expect "".is_blank
  expect !" a ".is_blank
}
```

### `exists(self) -> Bool`

On a text, whether it is not empty: `"".exists` is false, `" ".exists` is
true. `exists` is asked of every value; see
[Methods on every value](index.md#methods-on-every-value).

```leash
main(name: Text = "Ana") {
  say "{name.exists}"
}

test "exists is false for the empty text" {
  run main()
  expect "Ana".exists
  expect !"".exists
}
```

---

## Case and spaces

### `upper(self) -> Text`

The text in capitals, by Unicode's rules: a letter may become two
(`"Straße".upper` is `"STRASSE"`). Characters that are not letters stay as
they are. `to_upper` is the same method under another name.

```leash
main(code: Text = "eur") {
  say code.upper
}

test "upper writes capitals" {
  run main()
  expect "eur".upper == "EUR"
  expect "Straße".upper == "STRASSE"
  expect "a-1".upper == "A-1"
}
```

### `lower(self) -> Text`

The text in small letters, by Unicode's rules. Compare two texts
capitals aside by lowering both: `a.lower == b.lower`. `to_lower` is the same
method under another name.

```leash
fn same_email(a: Text, b: Text) -> Bool {
  a.trim.lower == b.trim.lower
}

main {
  say "{same_email("Ana@Nord.example", " ana@nord.example")}"
}

test "lower writes small letters" {
  run main()
  expect "ÉTÉ".lower == "été"
  expect same_email("Ana@Nord.example", " ana@nord.example")
}
```

### `to_upper(self) -> Text`

The same as [`upper`](#upperself---text).

```leash
main {
  say "{"eur".to_upper}"
}

test "to_upper is upper" {
  run main()
  expect "eur".to_upper == "eur".upper
}
```

### `to_lower(self) -> Text`

The same as [`lower`](#lowerself---text).

```leash
main {
  say "{"EUR".to_lower}"
}

test "to_lower is lower" {
  run main()
  expect "EUR".to_lower == "eur"
}
```

### `is_upper(self) -> Bool`

Whether the text has letters, and all of them are capitals. Digits and signs
do not count either way, so `"ABC 12"` is upper, and `"123"`, which has no
letter, is not.

```leash
main(subject: Text = "URGENT: CALL BACK") {
  say "{subject.is_upper}"
}

test "is_upper needs letters, all capitals" {
  run main()
  expect "ABC 12".is_upper
  expect !"Abc".is_upper
  expect !"123".is_upper
}
```

### `is_lower(self) -> Bool`

Whether the text has letters, and none of them is a capital. `"123"`, with
no letter, is not lower.

```leash
main(slug: Text = "spring-sale-2027") {
  say "{slug.is_lower}"
}

test "is_lower needs letters, no capitals" {
  run main()
  expect "spring-sale-2027".is_lower
  expect !"Spring".is_lower
  expect !"123".is_lower
}
```

### `trim(self) -> Text`

The text without the spaces, tabs and line breaks at its two ends. Those
inside stay. Trim what a person typed before checking or storing it.

```leash
main(name: Text = "  Ana Lima \n") {
  say "[{name.trim}]"
}

test "trim takes the spaces off both ends" {
  run main()
  expect "  Ana Lima \n".trim == "Ana Lima"
  expect "   ".trim == ""
}
```

### `trim_start(self) -> Text`

The text without the spaces at its start; those at its end stay.

```leash
main {
  say "[{"  a  ".trim_start}]"
}

test "trim_start keeps the end" {
  run main()
  expect "  a  ".trim_start == "a  "
}
```

### `trim_end(self) -> Text`

The text without the spaces at its end; those at its start stay.

```leash
main {
  say "[{"  a  ".trim_end}]"
}

test "trim_end keeps the start" {
  run main()
  expect "  a  ".trim_end == "  a"
}
```

---

## Looking inside a text

### `contains(self, part: Text) -> Bool`

Whether `part` appears in the text, letter for letter, capitals included.
Every text contains the empty text. To ignore capitals, lower both sides
first.

```leash
fn names(reply: Text, customer: Text) -> Bool {
  reply.lower.contains(customer.lower)
}

main(reply: Text = "Hello Ana, your parcel left today.") {
  say "{names(reply, "ana")}"
}

test "contains looks for a part, letter for letter" {
  run main()
  expect "Hello Ana".contains("Ana")
  expect !"Hello Ana".contains("ana")
  expect names("Hello Ana", "ana")
  expect "abc".contains("")
}
```

### `contains_any(self, parts: List<Text>) -> Bool`

Whether the text holds at least one of the texts of the list, letter for
letter. Empty texts in the list are passed over, so `contains_any([""])` and
`contains_any([])` are false. Use it for a list of words a reply must not
use, or of which it must use one.

```leash
main(reply: Text = "We will refund by Friday.") {
  say "{reply.lower.contains_any(["refund by", "money back"])}"
}

test "contains_any is true when one part is there" {
  run main()
  expect "We will refund by Friday.".lower.contains_any(["refund by", "money back"])
  expect !"Thanks".contains_any(["refund"])
  expect !"abc".contains_any([""])
}
```

### `starts_with(self, prefix: Text) -> Bool`

Whether the text begins with `prefix`, letter for letter. Every text starts
with the empty text.

```leash
main(subject: Text = "Re: your order") {
  say "{subject.starts_with("Re:")}"
}

test "starts_with" {
  run main()
  expect "Re: your order".starts_with("Re:")
  expect !"re: your order".starts_with("Re:")
  expect "x".starts_with("")
}
```

### `ends_with(self, suffix: Text) -> Bool`

Whether the text ends with `suffix`, letter for letter. Every text ends with
the empty text.

```leash
main(file: Text = "report.pdf") {
  say "{file.ends_with(".pdf")}"
}

test "ends_with" {
  run main()
  expect "report.pdf".ends_with(".pdf")
  expect !"report.PDF".ends_with(".pdf")
}
```

### `find(self, part: Text) -> Int?`

Where `part` first starts in the text, counted in characters **from 1**, as
lists are; `none` when it is not there. `"héllo".find("l")` is 3: the count is
in characters, not bytes.

```leash
main(line: Text = "Order 1042: shipped") {
  say "{line.find(":") ?? 0}"
}

test "find counts from 1, and gives none when absent" {
  run main()
  expect "Order 1042: shipped".find(":") == 11
  expect "abcabc".find("c") == 3
  expect "abc".find("z") == none
  expect "héllo".find("l") == 3
}
```

### `count_of(self, part: Text) -> Int`

How many times `part` appears in the text, without overlaps, read from the
left: `"aaaa".count_of("aa")` is 2, not 3. The empty part is counted 0 times.

```leash
main(reply: Text = "Sorry. Sorry again. Very sorry.") {
  say "{reply.lower.count_of("sorry")}"
}

test "count_of counts without overlaps" {
  run main()
  expect "Sorry. Sorry again. Very sorry.".lower.count_of("sorry") == 3
  expect "aaaa".count_of("aa") == 2
  expect "abc".count_of("") == 0
}
```

### `strip_prefix(self, prefix: Text) -> Text?`

What follows `prefix`, when the text begins with it; `none` when it does not.
The `?` is the point: the compiler makes the program say what happens when
the text does not begin so.

```leash
fn topic(subject: Text) -> Text {
  subject.strip_prefix("Re: ") ?? subject
}

main(subject: Text = "Re: invoice 1042") {
  say topic(subject)
}

test "strip_prefix gives what follows, or none" {
  run main()
  expect topic("Re: invoice 1042") == "invoice 1042"
  expect topic("invoice 1042") == "invoice 1042"
  expect "hi".strip_prefix("Re: ") == none
}
```

### `strip_suffix(self, suffix: Text) -> Text?`

What comes before `suffix`, when the text ends with it; `none` when it does
not.

```leash
main(file: Text = "notes.txt") {
  say file.strip_suffix(".txt") ?? file
}

test "strip_suffix gives what comes before, or none" {
  run main()
  expect "notes.txt".strip_suffix(".txt") == "notes"
  expect "notes.md".strip_suffix(".txt") == none
}
```

### `labelled(self, label: Text) -> Text?`

What follows a label on the first line that starts with it, the way emails
and forms write fields: `"Received: 2027-03-09"` labelled `"Received"` is
`"2027-03-09"`. Spaces before the line are passed over. The label is matched
whole, letter for letter, capitals included: after it come spaces, if any,
then a `:` or a `=`, which is taken off (a `:` written at the end of the
label itself is the same one). So the label `"Received"` takes neither
`"ReceivedAt: 5"` nor `"Received by: Ana"`. `none` when no line has the
label. The built-in function
[`labelled(text, label)`](functions.md#labelledtext-text-label-text---text)
is the same.

```leash
main(email: Text = "From: ana@nord.example\nReceived: 2027-03-09\nSubject: refund") {
  say email.labelled("Received") ?? "no date"
}

test "labelled reads a field of a line" {
  run main()
  expect "From: a\nReceived: 2027-03-09".labelled("Received") == "2027-03-09"
  expect "  Total = 42".labelled("Total") == "42"
  expect "From: a".labelled("Received") == none
  expect "Received by: Ana\nReceived: 2027-03-09".labelled("Received") == "2027-03-09"
}
```

---

## Cutting a text into parts

### `split(self, sep: Text) -> List<Text>`

The parts of the text between each `sep`. Two separators side by side give an
empty part between them, and so does a separator at either end. The empty
text gives a list of one empty text. An empty `sep` cuts the text into its
characters.

```leash
fn tags(typed: Text) -> List<Text> {
  typed.split(",").map(t => t.trim).filter(t => !t.is_empty)
}

main(typed: Text = "billing, urgent,,  vip") {
  say tags(typed).join(" | ")
}

test "split keeps empty parts" {
  run main()
  expect "a,b,,c".split(",") == ["a", "b", "", "c"]
  expect "".split(",") == [""]
  expect "ab".split("") == ["a", "b"]
  expect tags("billing, urgent,,  vip") == ["billing", "urgent", "vip"]
}
```

### `lines(self) -> List<Text>`

The lines of the text, without their line breaks (`\n`, or `\r\n`). A line
break at the very end does not make an empty last line. The empty text has
no lines.

```leash
main(notes: Text = "sales up\none outage\n") {
  say "{notes.lines.len} lines"
}

test "lines cuts at line breaks" {
  run main()
  expect "sales up\none outage\n".lines == ["sales up", "one outage"]
  expect "a\n\nb".lines == ["a", "", "b"]
  expect "".lines == []
}
```

### `to_words(self) -> List<Text>`

The words of the text, cut at spaces, tabs and line breaks, the empty runs
left out. Its length is [`words`](#wordsself---int).

```leash
fn initials(name: Text) -> Text {
  name.to_words.map(w => w.to_chars.first ?? "").join("")
}

main(name: Text = "Ana  Maria Lima") {
  say initials(name)
}

test "to_words cuts at spaces" {
  run main()
  expect "Ana  Maria\nLima".to_words == ["Ana", "Maria", "Lima"]
  expect initials("Ana Maria Lima") == "AML"
  expect "  ".to_words == []
}
```

### `to_chars(self) -> List<Text>`

The characters of the text, each as a text of one. A letter with an accent
written as one character is one item.

```leash
main(code: Text = "été") {
  say code.to_chars.join(" ")
}

test "to_chars gives each character" {
  run main()
  expect "été".to_chars == ["é", "t", "é"]
  expect "".to_chars == []
}
```

### `first_words(self, n: Int) -> Text`

The first `n` words of the text, joined by single spaces. Line breaks and
runs of spaces between them become one space. A text with fewer words is
given whole (with its spaces made single); `n` of 0 or below gives `""`.

```leash
main(summary: Text = "The supplier confirmed the delivery for Monday morning.") {
  say summary.first_words(4)
}

test "first_words cuts to a number of words" {
  run main()
  expect "The supplier confirmed the delivery".first_words(3) == "The supplier confirmed"
  expect "a\nb  c".first_words(10) == "a b c"
  expect "a b".first_words(0) == ""
}
```

---

## Changing a text

### `replace(self, from: Text, to: Text) -> Text`

The text with every `from` replaced by `to`, from left to right, without
overlaps. An empty `from` changes nothing.

```leash
main(template: Text = "Dear NAME, thank you, NAME.") {
  say template.replace("NAME", "Ana")
}

test "replace changes every one" {
  run main()
  expect "Dear NAME, thank you, NAME.".replace("NAME", "Ana") == "Dear Ana, thank you, Ana."
  expect "abc".replace("", "X") == "abc"
}
```

### `without(self, chars: Text) -> Text`

The text without any of the characters of `chars`, wherever they are.
`chars` is a set of characters, not a word: `"1 060,00".without(" ,")` takes
out every space and every comma.

```leash
main(phone: Text = "+44 (0)20 7946-0018") {
  say phone.without(" ()-")
}

test "without takes out each character given" {
  run main()
  expect "+44 (0)20 7946-0018".without(" ()-") == "+4402079460018"
  expect "1 060,00".without(" ,") == "106000"
}
```

### `digits(self) -> Text`

The digits `0` to `9` of the text, in order, and nothing else. A sign and a
decimal mark are dropped too: read an amount with
[`to_cents`](#to_centsself---int) instead.

```leash
main(reference: Text = "INV-2027/0042") {
  say reference.digits
}

test "digits keeps 0 to 9" {
  run main()
  expect "INV-2027/0042".digits == "20270042"
  expect "no digits".digits == ""
}
```

### `repeat(self, n: Int) -> Text`

The text `n` times over. `n` of 0 gives `""`. A number below zero stops the
run with ``.repeat` takes a number from 0``, and so does a result over a
million characters.

```leash
main(title: Text = "Report") {
  say title
  say "{"=".repeat(title.len)}"
}

test "repeat" {
  run main()
  expect "=".repeat(6) == "======"
  expect "ab".repeat(0) == ""
}
```

---

## Reading numbers and amounts

These methods read a number out of a text, some as a machine writes it, some
however a person or a model wrote it. An amount in a single currency may be
held as a whole number of its smallest unit, cents for a euro; one that keeps
its currency is a [`Money`](money.md).

### `to_int(self) -> Int?`

The whole number the text spells, spaces around it allowed, a `+` or `-` in
front allowed; `none` when it spells anything else (`"4.2"`, `"12 apples"`,
or a number too large for an `Int`).

```leash
main(typed: Text = " 42 ") {
  say "{typed.to_int ?? 0}"
}

test "to_int reads a whole number, or none" {
  run main()
  expect " 42 ".to_int == 42
  expect "-7".to_int == -7
  expect "4.2".to_int == none
  expect "12 apples".to_int == none
}
```

### `int(self) -> Int?`

The same reading as [`to_int`](#to_intself---int), under an older name: an
`Int?`, none when the text spells no number. `typed.int ?? 0` says what
stands for none. `.int` is also asked of an `Int`, and gives it back, an
`Int`.

```leash
main(typed: Text = "x") {
  say "{typed.int ?? 0}"
}

test "int gives none when there is no number" {
  run main()
  expect " 7".int == 7
  expect "x".int.or(0) == 0
}
```

### `is_int(self) -> Bool`

Whether [`to_int`](#to_intself---int) would read a number.

```leash
main(typed: Text = "+42") {
  say "{typed.is_int}"
}

test "is_int" {
  run main()
  expect "+42".is_int
  expect " 42 ".is_int
  expect !"4.2".is_int
}
```

### `is_digits(self) -> Bool`

Whether the text is one digit or more and nothing else: no sign, no space,
no mark. The empty text is not digits. Use it for codes, where `"007"` is
not the number 7.

```leash
main(code: Text = "0042") {
  say "{code.is_digits}"
}

test "is_digits" {
  run main()
  expect "0042".is_digits
  expect !"-12".is_digits
  expect !"".is_digits
}
```

### `is_number(self) -> Bool`

Whether the text holds a number, however written: with a currency, spaces
between thousands, a comma or a dot for decimals (`"1 060,00 €"`,
`"£1,340.00"`). Words around the number are allowed.

```leash
main(cell: Text = "1 060,00 €") {
  say "{cell.is_number}"
}

test "is_number" {
  run main()
  expect "1 060,00 €".is_number
  expect "Total: 12".is_number
  expect !"abc".is_number
}
```

### `is_decimal(self, places: Int) -> Bool`

Whether the text is digits, then perhaps a dot and at most `places` digits:
the shape of an amount typed in a form. No sign, no comma, no space.

```leash
main(price: Text = "18.50") {
  say "{price.is_decimal(2)}"
}

test "is_decimal" {
  run main()
  expect "18.50".is_decimal(2)
  expect "18".is_decimal(0)
  expect !"18.505".is_decimal(2)
  expect !"-1.5".is_decimal(2)
}
```

### `to_number(self) -> Number?`

The [`Number`](number.md) the text spells, as a program or a machine writes
it: digits, perhaps a point and more digits, perhaps a sign in front and an
exponent. `none` for anything else, spaces around it aside. A number written
for people, with a comma or a currency, is read by
[`to_scaled`](#to_scaledself-places-int---int) or by
[`money_in`](money.md#reading-an-amount).

```leash
main(answer: Text = "0.87") {
  say "{(answer.to_number ?? 0) > 0.8}"
}

test "to_number" {
  run main()
  expect "0.87".to_number == 0.87
  expect "-3".to_number == -3
  expect "1e-4".to_number == 0.0001
  expect "1,340".to_number == none
  expect "high".to_number == none
}
```

### `to_cents(self) -> Int?`

The amount the text writes, in hundredths, however it is written: a
currency sign or code around it is passed over, spaces and apostrophes
between thousands too, and a minus before it is kept. Of a comma and a dot,
the last one written is the decimal mark. A single mark followed by exactly
three digits groups thousands: `"1,340"` is 134000 cents, and so is
`"1.340"`; write `"1.340,00"` to be read without doubt. `none` when the text
writes no number, or one with more than two decimals. The same as
`to_scaled(2)`.

```leash
main(line: Text = "Total due: 1 060,00 €") {
  let cents = line.to_cents ?? 0
  say cents.to_money
}

test "to_cents reads an amount however written" {
  run main()
  expect "1 060,00 €".to_cents == 106000
  expect "£1,340.00".to_cents == 134000
  expect "12,90".to_cents == 1290
  expect "-€3.50".to_cents == -350
  expect "1,340".to_cents == 134000
  expect "no amount".to_cents == none
}
```

### `to_scaled(self, places: Int) -> Int?`

The number the text writes, read as `to_cents` reads it, times ten to
`places`: `"1.5".to_scaled(2)` is 150, `"0.125".to_scaled(3)` is 125. `none`
when the text writes no number, when it has more decimals than `places`
(it would have to be rounded, and that is the program's to say), or when
`places` is outside 0 to 12. The built-in function
[`scaled(text, places)`](functions.md#scaledtext-text-places-int---int) is
the same.

```leash
main(rate: Text = "0.125") {
  say "{rate.to_scaled(3) ?? 0}"
}

test "to_scaled" {
  run main()
  expect "1.5".to_scaled(2) == 150
  expect "0.125".to_scaled(3) == 125
  expect "1.5".to_scaled(0) == none
}
```

### `numbers(self) -> List<Text>`

Every number the text holds, in order, each written as its value: thousands
commas taken out, zeros in front of the whole part and after the decimal part
dropped. A sign or a currency glued to a number is not part of it. Compare
the figures of a model's summary with those of its source this way: one
number written two ways reads the same.

```leash
main(source: Text = "EUR 21,280.00 on 2027-02-09") {
  say source.numbers.join(" ")
}

test "numbers lists each number as its value" {
  run main()
  expect "EUR 21,280.00 on 2027-02-09".numbers == ["21280", "2027", "2", "9"]
  expect "€11.80 and 024".numbers == ["11.8", "24"]
  expect "none here".numbers == []
}
```

### `currencies(self) -> List<Text>`

The currencies the text mentions, by their ISO codes, each once, in the
order they first appear. It reads `€`, `£`, `¥`, `₹`, `$` (a dollar of the
United States, unless a letter is glued before it), `CA$`, `A$`, `NZ$`,
`HK$`, `S$`, `US$`, and 33 codes written out (`EUR`, `CHF`, `JPY`…) when they
stand as a word.

```leash
main(line: Text = "£1,340.00 (EUR 1,567.80)") {
  say line.currencies.join(", ")
}

test "currencies by code" {
  run main()
  expect "£1,340.00 (EUR 1,567.80)".currencies == ["GBP", "EUR"]
  expect "$5 and CA$3".currencies == ["USD", "CAD"]
  expect "EURO".currencies == []
}
```

---

## Dates written in a text

Leash has no date type: a date is a text written `YYYY-MM-DD`, which sorts,
compares and reads the same everywhere. See [Time and durations](time.md)
for the whole picture.

### `to_date(self) -> Text?`

The first date the text writes, however written, as `YYYY-MM-DD`. It reads
`2027-03-08`, `20.3.2027` (a dot is day first), `03/30/2027`, `8 mars 2027`,
`March 28, 2027`, `28th of March 2027`, `15 de mayo de 2027`, with month
names in English, French, German, Spanish, Italian and Finnish. A date like
`05/04/2027`, which could be April or May, is passed over. `none` when it
finds none. The built-in function
[`date_in(text)`](functions.md#date_intext-text---text) is the same.

```leash
main(email: Text = "The goods arrived on 8 mars 2027, as agreed.") {
  say email.to_date ?? "no date"
}

test "to_date reads a date however written" {
  run main()
  expect "arrived on 8 mars 2027".to_date == "2027-03-08"
  expect "20.3.2027".to_date == "2027-03-20"
  expect "03/30/2027".to_date == "2027-03-30"
  expect "05/04/2027".to_date == none
  expect "no date".to_date == none
}
```

### `is_date(self) -> Bool`

Whether the text is a date written exactly `YYYY-MM-DD` (spaces around it
allowed), and a real one: `"2027-02-29"` is not, `"2028-02-29"` is.

```leash
main(due: Text = "2028-02-29") {
  say "{due.is_date}"
}

test "is_date checks the calendar" {
  run main()
  expect "2028-02-29".is_date
  expect !"2027-02-29".is_date
  expect !"29/02/2028".is_date
}
```

### `add_days(self, days: Int) -> Text`

The date `days` after this one, `YYYY-MM-DD`; before it, for a number below
zero. Months and years are crossed as the calendar does. The text must be a
date written `YYYY-MM-DD`: on anything else, it stops the run
(``add_days`: "x" is not a date written YYYY-MM-DD``).

```leash
main(invoiced: Text = "2027-03-30") {
  say "due {invoiced.add_days(15)}"
}

test "add_days moves a date" {
  run main()
  expect "2027-03-30".add_days(15) == "2027-04-14"
  expect "2027-03-01".add_days(-1) == "2027-02-28"
  expect "2028-12-31".add_days(1) == "2029-01-01"
}
```

### `days_until(self, other: Text) -> Int`

How many days from this date to `other`; below zero when `other` comes
first. Both are written `YYYY-MM-DD`.

```leash
main(sent: Text = "2027-03-30", paid: Text = "2027-04-05") {
  say "{sent.days_until(paid)} days"
}

test "days_until counts days" {
  run main()
  expect "2027-03-30".days_until("2027-04-05") == 6
  expect "2027-04-05".days_until("2027-03-30") == -6
}
```

### `weekday(self) -> Text`

The day of the week of the date, in English: `"Monday"`.

On a text that is not a date, `"x".weekday` stops the run with the reason,
written with brackets or without: a wrong date does not pass unseen.

```leash
main(day: Text = "2027-04-05") {
  say day.weekday()
}

test "weekday" {
  run main()
  expect "2027-04-05".weekday() == "Monday"
  expect "2027-04-10".weekday == "Saturday"
}
```

---

## Checking a shape

### `is_email(self) -> Bool`

Whether the text has the shape of an email address: one `@`, something
before it, a dot after it (not first, not last), and no space. It does not
ask whether the address exists.

```leash
main(email: Text = "ana@nord.example") {
  say "{email.is_email}"
}

test "is_email" {
  run main()
  expect "ana@nord.example".is_email
  expect !"ana@nord".is_email
  expect !"ana @nord.example".is_email
}
```

### `is_url(self) -> Bool`

Whether the text begins with `http://` or `https://`, has something after
it, and has no space.

```leash
main(link: Text = "https://nord.example/about") {
  say "{link.is_url}"
}

test "is_url" {
  run main()
  expect "https://nord.example/about".is_url
  expect !"nord.example".is_url
  expect !"http://x".is_url
}
```

### `host(self) -> Text`

The host of a web address: what follows `://`, up to the first `/`, `?` or
`#`, without a `user@` in front or a `:port` behind. A text with no `://` is
read from its start. Asked of a `Url` or a `Text`.

```leash
main(site: Url = "https://ana@nord.example:8080/about?x=1") {
  say site.host
}

test "host" {
  run main()
  expect "https://ana@nord.example:8080/about?x=1".host == "nord.example"
  expect "nord.example/x".host == "nord.example"
}
```

---

## Language

### `language(self) -> Text`

The language the text is written in, as a code: `"en"`, `"fr"`, `"de"`…,
or `"und"` when it is too short or too mixed to tell. It is worked out from
the text's script and its common little words, the same way on every
machine, with no model.

```leash
main(reply: Text = "Ceci est une phrase en français, avec des mots.") {
  say reply.language
}

test "language" {
  run main()
  expect "Ceci est une phrase en français, avec des mots.".language == "fr"
  expect "The cat sat on the mat and looked at the dog.".language == "en"
  expect "hi".language == "und"
}
```

### `in_language(self, code: Text) -> Bool`

Whether the text is not written in another language than `code`: true when
[`language`](#languageself---text) is `code`, and true when it is `"und"`. A
two-word reply passes; a reply in German to a French customer does not. This
is the check to use in an `ensure`.

```leash
main(reply: Text = "Merci, votre remboursement est en route.") {
  say "{reply.in_language("fr")}"
}

test "in_language lets short texts pass" {
  run main()
  expect "Ceci est une phrase en français, avec des mots.".in_language("fr")
  expect !"The cat sat on the mat and looked at the dog.".in_language("fr")
  expect "ok".in_language("fr")
}
```

---

## IBANs

### `is_iban(self) -> Bool`

Whether the text is an IBAN, spaces and dashes aside, capitals or not: its
country is one that has IBANs, its length is that country's, and its check
digits hold (mod 97).

```leash
main(account: Text = "GB82 WEST 1234 5698 7654 32") {
  say "{account.is_iban}"
}

test "is_iban checks the digits" {
  run main()
  expect "GB82 WEST 1234 5698 7654 32".is_iban
  expect !"GB82 WEST 1234 5698 7654 33".is_iban
}
```

### `to_iban(self) -> Text?`

The first IBAN the text writes, checked, in capitals and without spaces;
`none` if it writes none that holds.

```leash
main(email: Text = "Please pay to IBAN: gb82 west 1234 5698 7654 32, thanks") {
  say email.to_iban ?? "no IBAN"
}

test "to_iban finds one in a text" {
  run main()
  expect "IBAN: gb82 west 1234 5698 7654 32 thanks".to_iban == "GB82WEST12345698765432"
  expect "no account here".to_iban == none
}
```

### `iban_country(self) -> Text?`

The country of an IBAN, its first two letters in capitals; `none` when the
text is not an IBAN.

```leash
main(account: Text = "GB82WEST12345698765432") {
  say account.iban_country ?? "?"
}

test "iban_country" {
  run main()
  expect "GB82WEST12345698765432".iban_country == "GB"
  expect "nope".iban_country == none
}
```

### `iban_printed(self) -> Text?`

An IBAN as it is printed, in groups of four; `none` when the text is not an
IBAN.

```leash
main(account: Text = "gb82west12345698765432") {
  say account.iban_printed ?? "?"
}

test "iban_printed" {
  run main()
  expect "gb82west12345698765432".iban_printed == "GB82 WEST 1234 5698 7654 32"
}
```

---

## Finding with a pattern

A pattern is a regular expression, best written as a raw text, `r"..."`, where a backslash
and a brace stand for themselves (`r"\d{4}"`). `(?i)` in front leaves capitals aside. A
pattern written out is read by the compiler, which refuses one that cannot be read.

| Method | What it gives |
|---|---|
| `matches(self, pattern: Text) -> Bool` | whether the pattern is found in it; `^` and `$` ask for the whole text |
| `find_all(self, pattern: Text) -> List<Text>` | every piece it finds, in order; the first group `( )` of each, when the pattern has one |
| `capture(self, pattern: Text) -> Text?` | what the first group holds where it is first found; the whole piece when it has no group |
| `captures(self, pattern: Text) -> List<Text>` | every group where it is first found, or `[]` |
| `replace_all(self, pattern: Text, with: Text) -> Text` | every piece put in place by `with`, where `$1`, `$2` are the groups |
| `split_by(self, pattern: Text) -> List<Text>` | cut wherever the pattern is found |

```leash
main(mail: Text = "Orders PO-3101 and PO-77, due 2027-03-08.") {
  say "orders {mail.find_all(r"PO-(\d+)").join(", ")}"
  say mail.replace_all(r"(\d+)-(\d+)-(\d+)", "$3/$2/$1")
}

test "patterns" {
  run main()
  expect "PO-3101".matches(r"^PO-\d{4}$")
  expect "PO-3101, PO-77".find_all(r"PO-(\d+)") == ["3101", "77"]
  expect "due 2027-03-08".capture(r"(\d{4})-") == "2027"
  expect "none here".capture(r"\d+") == none
  expect "2027-03-08".captures(r"(\d+)-(\d+)") == ["2027", "03"]
  expect "2027-03-08".replace_all(r"(\d+)-(\d+)-(\d+)", "$3/$2/$1") == "08/03/2027"
  expect "a, b;c".split_by(r"[,;] *") == ["a", "b", "c"]
}
```

---

## Pieces, widths and encodings

Counted in characters, not bytes. A place past the end is no error: what is there is given.

| Method | What it gives |
|---|---|
| `slice(self, from: Int, n: Int) -> Text` | `n` characters from a place, counted from 1 |
| `first_chars(self, n: Int) -> Text` | its first `n` characters, all of it when it is shorter |
| `last_chars(self, n: Int) -> Text` | its last `n` characters |
| `shortened(self, n: Int) -> Text` | at most `n` characters, ending in `…` when it was cut |
| `pad_start(self, width: Int, with: Text) -> Text` | one character put in front, up to a width |
| `pad_end(self, width: Int, with: Text) -> Text` | the same, behind |
| `capitalized(self) -> Text` | its first letter a capital |
| `line_count(self) -> Int` | how many lines it has; 0 for no text |
| `sha256(self) -> Text`, `sha384(self) -> Text`, `sha512(self) -> Text` | its hash, in hexadecimal, of its UTF-8 bytes |
| `sha1(self) -> Text`, `md5(self) -> Text` | the same with two old ones, for a service that asks for them. They do not tell whether a text was changed: another text with the same hash can be made |
| `to_base64(self) -> Text`, `from_base64(self) -> Text?` | in base64, and back; `none` when it is not base64 of a text |
| `url_encoded(self) -> Text`, `url_decoded(self) -> Text?` | written to go in a web address, and back |

```leash
main(title: Text = "quarterly report") {
  say title.capitalized
  say title.shortened(10)
}

test "pieces, widths and encodings" {
  run main()
  expect "Leash".slice(2, 3) == "eas"
  expect "Leash".first_chars(2) == "Le"
  expect "Leash".last_chars(2) == "sh"
  expect "Hi".first_chars(10) == "Hi"
  expect "quarterly report".shortened(10) == "quarterly…"
  expect "7".pad_start(3, "0") == "007"
  expect "ab".pad_end(4, ".") == "ab.."
  expect "leash".capitalized == "Leash"
  expect "one\ntwo".line_count == 2
  expect "Leash".to_base64 == "TGVhc2g="
  expect "TGVhc2g=".from_base64 == "Leash"
  expect "a b&c".url_encoded == "a%20b%26c"
  expect "a%20b".url_decoded == "a b"
}
```

Dates and moments are texts too: `add_months`, `formatted`, `next_at` and the others are in
[Dates and time](time.md).

---

## Written as HTML

For a text that goes into a page ([routes](../ch15-02-serving.md#pages-and-calls-of-your-own-route)), or into a mail
that is HTML. Whoever wrote the text, no tag of it is used by the page: it is shown.

| Method | What it gives |
|---|---|
| `from_html(self) -> Text` | the other way: the words of a page, headings as `#`, lists, a table as Markdown writes one (`\| 9 \| 5 \|`, a row a line), a link as `text (address)`, no script and no style |
| `escape_html(self) -> Text` | the text as it is, `& < > " '` written so that they are shown |
| `to_html(self) -> Text` | read as Markdown: headings, lists, quotes, tables, code, bold, italic, links |

```leash
main(answer: Text = "# Hello") {
  say "<main>{answer.to_html}</main>"
}

test "written as HTML" {
  run main()
  expect "a < b & c".escape_html == "a &lt; b &amp; c"
  expect "**Three** nights".to_html == "<p><strong>Three</strong> nights</p>"
  expect "<b>x</b>".to_html == "<p>&lt;b&gt;x&lt;/b&gt;</p>"
  expect "<h1>Hours</h1><p>9 to 5 &amp; <i>late</i></p>".from_html.contains("9 to 5 & ")
}
```

In `to_html` a link goes to an `http`, `https` or `mailto` address or to a place of the same site; any other is
written without its address. A picture is written as a link to it, so that opening the page tells nobody.

---

## XML and feeds

What a feed (RSS, Atom), a site map or an older service answers. An element is asked for by its name, as the document
writes it (`dc:creator`, `pubDate`), however deep it stands.

| Method | What it gives |
|---|---|
| `elements(self, name: Text) -> List<Text>` | each element of that name, written as it was: the same can be asked of it again. One inside another of its name is a part of that one |
| `element(self, name: Text) -> Text?` | the words of the first, entities read (`&amp;`), `CDATA` opened, no spaces around; `none` when there is none |
| `attribute(self, name: Text, key: Text) -> Text?` | what an attribute says, in the first element of that name that has it |

```leash
type Story { title: Text, link: Text, day: Text? }

fn stories(feed: Text) -> List<Story> {
  feed.elements("item").map(i => Story {
    title: i.element("title") ?? "",
    link:  i.element("link") ?? "",
    day:   (i.element("pubDate") ?? "").to_date,
  })
}

main(feed: Text) -> List<Story> {
  return stories(feed)
}

test "two stories, the newest first" {
  run main(feed: """
    <rss><channel>
      <title>Harbour news</title>
      <item><title>Ferries &amp; trams</title><link>https://news.example/2</link>
        <pubDate>Mon, 21 Dec 2026 10:00:00 GMT</pubDate></item>
      <item><title><![CDATA[Quay 3 <b>closed</b>]]></title><link>https://news.example/1</link></item>
    </channel></rss>
  """)
  expect result.len == 2
  expect result.at(1)?.title == "Ferries & trams"
  expect result.at(1)?.day == "2026-12-21"
  expect result.at(2)?.title == "Quay 3 <b>closed</b>"
  expect "<entry><link href='https://b.example/1'/></entry>".attribute("link", "href") == "https://b.example/1"
}
```

A document whose form you know is read whole, as a value of a type, with [`Type.from_xml(text)`](functions.md#typefrom_xmltext-text---type).

Nothing a document names is fetched, and an entity it declares for itself stands as it is written. What is not well
formed is read as far as it goes. Words of HTML in an element are read with
[`from_html`](#written-as-html). What came from outside stays `untrusted`, element by element.

---

## Large texts

A long text to read is read in pieces; a long text to write is held by its
parts. These methods are how a workflow does both. The
[Reference](../appendix-01-reference.md#large-texts) shows them in a whole
workflow with tasks.

### `paragraphs(self) -> List<Text>`

The parts of the text that blank lines set apart, each without the spaces
around it. Several blank lines in a row count as one.

```leash
main(doc: Text = "First part.\n\n\nSecond part,\nstill second.") {
  say "{doc.paragraphs.len} paragraphs"
}

test "paragraphs" {
  run main()
  expect "a\n\n\nb\nc".paragraphs == ["a", "b\nc"]
  expect "".paragraphs == []
}
```

### `sentences(self) -> List<Text>`

The sentences of the text, in order, each with the mark it ends with. The
end of a line ends a sentence too. A point that ends none does not cut:
`Dr. Smith`, `3.5`, `e.g. this`. Right after a task, `for s in
reply.sentences as it comes` goes through them [while the model
writes](../ch03-05-control-flow.md#an-answer-as-it-is-written).

```leash
main(reply: Text = "It is late. Dr. Lee left at 6.30! Call tomorrow") {
  for s in reply.sentences { say s }
}

test "sentences" {
  run main()
  expect "It is late. Dr. Lee left at 6.30! Call tomorrow".sentences == ["It is late.", "Dr. Lee left at 6.30!", "Call tomorrow"]
  expect "".sentences == []
}
```

### `headings(self) -> List<Text>`

The titles of the text's Markdown headings, in order: a line of one to six
`#`, a space, then the title. `"## Risks ##"` is `"Risks"`. A `#` with no
space after it (`#tag`) is not a heading.

```leash
main(report: Text = "# Summary\nAll good.\n## Risks\nNone.\n#tag") {
  say report.headings.join(", ")
}

test "headings" {
  run main()
  expect "# Summary\nAll good.\n## Risks\nNone.\n#tag".headings == ["Summary", "Risks"]
}
```

### `section(self, title: Text) -> Text`

What stands under the heading of that title, up to the next heading of the
same rank or above, trimmed. The title is matched capitals aside, whatever
the heading's rank. `""` when the text has no such heading.

```leash
main(report: Text = "# Summary\nAll good.\n## Risks\nNone known.\n# Next\nShip it.") {
  say report.section("risks")
}

test "section reads under a heading" {
  run main()
  expect "# Summary\nAll good.\n## Risks\nNone known.\n# Next\nShip it.".section("risks") == "None known."
  expect "# A\ntext\n## B\nmore\n# C".section("A") == "text\n## B\nmore"
  expect "no headings".section("A") == ""
}
```

### `pieces(self, n: Int, again: Int = 0) -> List<Text>`

The text cut into pieces of at most `n` words. Paragraphs are kept whole and
put together while they fit; one too long alone is cut between its lines, and
a line too long alone between its words. `n` below 1 stops the run.

With a second number, each piece begins with the last so many words of the one
before it, those counted in its `n`: what is said across a cut then stands whole in
one of them, which is what a search by meaning wants of what it is given.

```leash
main(doc: Text = "a b c\n\nd e\n\nf") {
  say "{doc.pieces(3).len} pieces"
}

test "pieces keeps paragraphs whole where it can" {
  run main()
  expect "a b c\n\nd e\n\nf".pieces(3) == ["a b c", "d e\n\nf"]
  expect "a b c d e".pieces(2) == ["a b", "c d", "e"]
  expect "a b c d e f g".pieces(4, 1) == ["a b c", "c d e f", "f g"]
}
```

---

## Methods every value has

A text also has the methods every value has: [`exists`](#existsself---bool),
`or`, `to_text`, `to_json` and `vouch`. They are described once, in
[the standard library's index](index.md#methods-on-every-value).

## See also

- [Built-in functions](functions.md) for `scaled`, `date_in`, `labelled` and
  the others written as functions.
- [Optional values](optional.md) for what to do with a `Text?`.
- [Reference: Text and interpolation](../appendix-01-reference.md#text-and-interpolation).
