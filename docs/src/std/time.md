# Time and durations

A workflow deals with time in two ways. It reads and computes **dates**: an
invoice is due thirty days after it was sent, a reply is late, a report
covers last week. And it **waits**: three days for a customer's reply,
forty-eight hours for an approval, an hour before trying a tool again. Leash
keeps the two apart. A date is a value, written as a text. A length of time is a
[`Duration`](#durations): `90s`, `1h30m`, `2d`.

There is no `Time` or `Date` type, and an `fn` cannot read a
clock: what it gives depends on what it is handed and on nothing else. A
workflow reads the time as a step, which is written down. This page explains
why, and what to use.

## Dates are texts written YYYY-MM-DD

A date is a `Text` in the form `YYYY-MM-DD`: `"2027-03-30"`. That form reads
the same in every country, is what JSON and most APIs exchange, and is what a
model hands in when its result type says so. The methods that work on dates
take and give texts of that form:

| Method or function | Gives |
|---|---|
| [`d.is_date`](text.md#is_dateself---bool) | whether `d` is a real date written `YYYY-MM-DD` |
| [`t.to_date`](text.md#to_dateself---text), [`date_in(t)`](functions.md#date_intext-text---text) | the first date a text writes, however written, as `YYYY-MM-DD`, or `none` |
| [`d.add_days(n)`](text.md#add_daysself-days-int---text), [`add_days(d, n)`](functions.md#add_daysdate-text-days-int---text) | the date `n` days later (earlier, below zero) |
| [`a.days_until(b)`](text.md#days_untilself-other-text---int), [`days_between(a, b)`](functions.md#days_betweenfrom-text-to-text---int) | the days from `a` to `b`, below zero when `b` comes first |
| [`d.weekday`](text.md#weekdayself---text), [`weekday(d)`](functions.md#weekdaydate-text---text) | `"Monday"` … `"Sunday"` |
| `d.add_months(n)`, `d.add_years(n)` | the date `n` months (years) later, the day kept or the month's last: `"2027-01-31".add_months(1)` is `"2027-02-28"` |
| `d.add_workdays(n)`, `a.workdays_until(b)` | the date `n` working days later (Monday to Friday); the working days after `a` up to `b`, `b` included |
| `d.is_weekend` | whether `d` is a Saturday or a Sunday |
| `d.month_start`, `d.month_end`, `d.week_start` | the first and last day of its month; the Monday of its week |
| `d.year_of`, `d.month_of`, `d.day_of`, `d.iso_week` | its year, month (1–12), day of the month, and ISO week number (1–53) |
| `d.formatted(pattern)` | the date written another way: `YYYY`, `YY`, `MMMM` (the month in English), `MMM`, `MM`, `M`, `DD`, `D`, `dddd` (the day), `ddd`: `"2027-03-08".formatted("D MMMM YYYY")` is `"8 March 2027"` |

The calendar is the Gregorian one, leap years included, for any year.

```leash
fn due(sent: Text, terms_days: Int) -> Text {
  sent.add_days(terms_days)
}

fn days_late(sent: Text, terms_days: Int, paid: Text) -> Int {
  due(sent, terms_days).days_until(paid).max(0)
}

main(email: Text = "Invoice sent on 28 February 2027, payment within 30 days.") {
  let sent = email.to_date ?? today
  say "due {due(sent, 30)}, a {due(sent, 30).weekday()}"
}

test "due dates cross months" {
  run main()
  expect due("2027-02-28", 30) == "2027-03-30"
  expect days_late("2027-02-28", 30, "2027-04-05") == 6
  expect days_late("2027-02-28", 30, "2027-03-01") == 0
}
```

```bash
$ leash run . --quiet yes
due 2027-03-30, a Tuesday
```

### Comparing dates

Texts cannot be ordered with `<` or `>`: only numbers can. To ask whether
one date comes before another, count the days between them:
`a.days_until(b) > 0` is "`a` comes before `b`". Two dates are the same day
when they are `==`.

```leash
fn before(a: Text, b: Text) -> Bool {
  a.days_until(b) > 0
}

main {
  say "{before("2027-03-30", "2027-04-05")}"
}

test "a date before another" {
  run main()
  expect before("2027-03-30", "2027-04-05")
  expect !before("2027-04-05", "2027-03-30")
  expect !before("2027-04-05", "2027-04-05")
}
```

```leash,fails
main(a: Text = "2027-03-30", b: Text = "2027-04-05") {
  let first = a < b
  say "{first}"
}
```

```text
main.leash:2:17: `<` puts numbers and amounts in order, not texts: of two days or two moments, `a.is_before(b)` says that `b` is later; texts are put in order by `xs.sort`
```

### Dates that are not dates

`add_days`, `days_until`, `weekday` and their functions stop the run when a
date is not written `YYYY-MM-DD` or does not exist (`"2027-02-30"`), with
`` `add_days`: "2027-02-30" is not a date written YYYY-MM-DD ``. Check a date
from outside with `is_date` first, or read it with `to_date`, which gives
`none` instead of stopping. One exception: `weekday` written without
brackets (`d.weekday`) gives `none` for a text that is not a date; write
`d.weekday()` where that must not pass unseen.

## The day the run began: `today` and `started`

Two names are always there:

- `today` is the day the run began, `YYYY-MM-DD`, in the program's time zone
  (UTC unless the program says otherwise, below).
- `started` is the moment it began, `YYYY-MM-DDTHH:MM:SSZ`, always in UTC.

Both are read from the first line of the run's journal, so they are the
same every time the run is played or resumed, on whichever machine and
whichever day. That is what makes a run replayable; it also means `today`
does **not** move while a run waits. A run that began on Monday and waited
three days still reads Monday's date. For the moment a step is reached, there
is [`now()`](#the-moment-a-step-is-reached-now).

`started` is not a date written `YYYY-MM-DD`: `started.to_date` is `none`.
Use `today` for the day.

```leash
workflow stamp() -> Bool {
  say "began on {today}, a {today.weekday()}, at {started}"
  return today.is_date && started.starts_with(today) && started.len == 20
}

test "today is a date, started a moment" {
  run stamp()
  expect result == true
}
```

### Whose day: `zone`

A program whose people live in Paris wants a run begun at half past midnight
on 2 January to read `today == "2027-01-02"`, not the first. One line at the
top of a file says so:

```leash
zone "Europe/Paris"

workflow stamp() -> Text {
  return "{today} {started}"
}

test "half past midnight in Paris is already the second" {
  clock "2027-01-01T23:30:00Z"
  run stamp()
  expect result == "2027-01-02 2027-01-01T23:30:00Z"
  expect today == "2027-01-02"
}
```

- The name is one of the IANA database (`Europe/Paris`, `America/New_York`,
  `UTC`). Anything else is refused, with the zone you most likely meant
  (`` `Paris` is not a time zone of the IANA database (did you mean
  `Europe/Paris`?) ``). A program has one `zone`, in whichever of its files.
- Only the day moves: `started` is still the moment in UTC, so in a program
  with a zone `started.starts_with(today)` does not always hold.
- A `schedule` that names no `zone` counts its hours in the program's.
- A program that serves several businesses (see
  [Tenants](../ch15-04-tenants.md#the-tenants-day-zone)) can give each its own
  zone in its profile, which wins over the program's.
- The zone is written on the run's first line, like the moment it began. A
  run played again, resumed or audited reads the same `today` even if the
  program's `zone` has changed since; a run recorded before there were zones
  reads UTC's day.
- A test's `clock` is read in the zone too, as above.

Without a `zone`, the day is UTC's, as it always was.

### The moment a step is reached: `now()`

`started` does not move while the run goes on. `let at = now()` reads the clock
at that step, in the same form (`"2027-01-01T23:30:00Z"`). It is a step and not
a function: it stands alone in a `let` of a workflow, its answer is written on
the journal, and a run played again reads the same moment. The day it falls on,
or the hour, is asked of it: `at.day_in("Europe/Paris")`, `at.time_in("Europe/Paris")`.
`now("ms")` reads it to the millisecond, `"2027-01-01T23:30:00.250Z"`, for what is over in less than
a second.

```leash
use roles { owner }

main(order: Text = "A-17") {
  let asked = now()
  ask owner -> ok: Approval { label: "Send it?"  show: order }
  let answered = now()
  return "{order} waited {asked.minutes_until(answered)} minutes"
}

test "a slow answer" {
  run main() as owner
  clock "2027-03-02T10:00:00Z"
  later 90m
  answer ok with approve
  expect result == "A-17 waited 90 minutes"
}
```

### Moments

A moment is a `Text` written in RFC 3339, as `started` is
(`"2027-01-01T23:30:00Z"`). Holidays and opening hours are the program's to
know; the methods below know the calendar and the time zones:

| Method | Gives |
|---|---|
| `m.is_moment` | whether `m` is a moment written so |
| `m.add_minutes(n)`, `m.add_hours(n)` | the moment `n` minutes (hours) later, in UTC |
| `m.add_seconds(n)`, `m.add_ms(n)` | the same in seconds, or milliseconds |
| `m.later_by(d)` | the moment a [duration](#durations) later, in UTC: `started.later_by(1h30m)`. Of a day, the day so many whole days later |
| `a.time_until(b)` | the duration from `a` to `b`, two moments or two days, below zero when `b` comes first |
| `a.minutes_until(b)`, `a.seconds_until(b)`, `a.ms_until(b)` | the whole minutes, seconds or milliseconds from `a` to `b`, below zero when `b` comes first |
| `a.is_before(b)` | whether `a` comes first, of two moments (whatever zone each is written in) or of two dates |
| `m.day_in(zone)`, `m.time_in(zone)` | the date, and the hour as `HH:MM`, at that moment in an IANA time zone (`"Europe/Paris"`) |
| `m.next_at("02:00", zone)` | the next moment, after `m`, at which a clock there says so |
| `m.next_cron("0 */2 * * *", zone)` | the next moment, after `m`, that a cron of five fields lets through, on the clocks there |
| `t.is_cron` | whether a text is such a cron, and some day fits it: `0 0 31 2 *` is none |
| `day.moment_at("09:00", zone)` | from a date: the moment that day at which a clock there says so |

```leash
fn answer_by(received: Text) -> Text {
  received.day_in("Europe/Paris").add_workdays(2)
}

main {
  say answer_by("2027-03-05T22:30:00Z")
}

test "two working days from a Friday night in Paris" {
  run main()
  expect answer_by("2027-03-05T22:30:00Z") == "2027-03-09"
  expect "2027-01-01T23:30:00Z".time_in("Europe/Paris") == "00:30"
}
```

`next_at` and `moment_at` are how a run waits for an hour somebody chose, where that
person lives ([Long lives](../ch11-06-long-lives.md)). An hour is written `HH:MM`, from
`00:00` to `23:59`. Where the clocks go forward over the hour, the moment is the one they
come out at; where they go back over it, it is the first of the two:

```leash
main {
  let night = "2027-01-10T20:00:00Z"
  say night.next_at("02:00", "Europe/Paris")
  say "2027-07-01".moment_at("09:00", "Europe/Paris")
  say "2027-03-28".moment_at("02:30", "Europe/Paris")    // no clock there says 02:30 that night
}
```

```text
2027-01-11T01:00:00Z
2027-07-01T07:00:00Z
2027-03-28T01:00:00Z
```

## Durations

A duration is a length of time, written as whole numbers and their units, the
larger units first:

| Written | Means |
|---|---|
| `30s` | thirty seconds |
| `10m` | ten minutes |
| `1h30m` | an hour and a half |
| `3d` | three days |
| `200ms`, `1s500ms` | a fifth of a second, a second and a half |

There is no `w` for weeks: a week is `7d`. A month has no length of its own: move a
date with `add_months`.

It is a value of the type `Duration`. A workflow takes one as an input, a record
holds one, and it is worked with like a number that has a unit:

```leash
use roles { owner }

type Visit { place: Text  lasts: Duration }

fn whole_day(visits: List<Visit>, travel: Duration) -> Duration {
  visits.map(v => v.lasts).sum() + travel * visits.len
}

main(travel: Duration = 20m) {
  let day = whole_day([
    Visit { place: "Lyon", lasts: 1h30m },
    Visit { place: "Vienne", lasts: 45m },
  ], travel)
  say "{day}, {day.in_minutes} minutes, {day.to_iso}"
  if day > 8h { say "too long for one day" }
  return "2027-03-08T09:00:00Z".later_by(day)
}

test "two visits, and half an hour between them" {
  run main(travel: 30m) as owner
  expect result == "2027-03-08T12:15:00Z"
}
```

```bash
$ leash run . --quiet yes travel=PT5M
2h25m, 145 minutes, PT2H25M
```

| Written | Gives |
|---|---|
| `a + b`, `a - b`, `-a` | a `Duration`, below zero where it comes to that |
| `d * n`, `n * d`, `d / n` | a `Duration`, `n` being an `Int` or a `Number`, kept to the thousandth of a second |
| `a / b` | how many times `b` goes into `a`: a `Number` |
| `a < b`, `a >= b`, `a == b` | by how long they are: `60s == 1m` |
| `d.in_seconds`, `d.in_minutes`, `d.in_hours`, `d.in_days` | a `Number`: `(90s).in_minutes` is `1.5`. `d.in_ms` is an `Int` |
| `d.in_units`, `d.to_iso` | texts: `"1h30m"`, `"PT1H30M"` |
| `d.abs`, `a.min(b)`, `a.max(b)` | without its sign, the shorter, the longer |
| `ds.sum`, `.average`, `.min`, `.max`, `.sort`, `.unique` | of a `List<Duration>`, by how long each is |
| `t.to_duration` | the `Duration?` that a text writes, none where it writes no such thing |

**From outside.** A caller, a file, a service or a model writes one the same way, or as ISO
8601 does (`PT1H30M`, `P2DT12H`, `PT0.5S`); anything else is refused, and a month (`P1M`) with it.
JSON has no durations, so there it is a text. It stays as it was written until it is worked with, so in a record
compared whole with `==`, `"60s"` and `"1m"` are not the same.

A number has no unit, and a text is no duration until it is read as one:

```leash,fails
main(minutes: Int = 5) {
  wait minutes
}
```

```text
main.leash:2:3: how long it waits is an Int, and lacks a unit: `minutes * 1s` is that many seconds (or `* 1m`, `* 1h`, `* 1d`)
```

**One time for several settings.** A setting outside a workflow is read before any run, so
it takes a duration that is written out. To write it once, name it with an `fn` that takes nothing:

```leash
use roles { owner }

fn patience() -> Duration { 1m30s }

api shop {
  url: "https://shop.example"
  timeout: patience()
  tool stock(item: Text) -> Int reads get "/stock/{item}" "How many are left."
}

api bank {
  url: "https://bank.example"
  timeout: patience()
  tool balance() -> Int reads get "/balance" "What is on the account."
}

main(item: Text = "lamp", limit: Duration = 10s) -> Int {
  call stock(item: item) -> n: Int { within: limit }     // in a workflow, any duration
  return n
}

test "a slow shop is given up" {
  tool stock takes 20s returns 3
  run main() as owner
  later 10s
  expect failed "10s"
}
```

It stands where a step or a setting waits or keeps something. A step takes any duration the run works out,
and a number of times one (`wait n * 6h`); a setting takes one written out:

| Where | Example | Chapter |
|---|---|---|
| `wait` | `wait 3d`, `wait pause`, `wait n * 6h`, `wait (n + 1) * 5m` | [Waiting](../ch11-02-waiting.md) |
| `wait for signal … timeout` | `wait for signal replied timeout 3d -> r` | [Waiting](../ch11-02-waiting.md) |
| an `ask`'s `timeout` | `timeout 48h then notify admin "…"` | [Roles and `ask`](../ch09-01-ask.md) |
| `follow … every … for` | `every 30m for 2d` | [Waiting](../ch11-02-waiting.md) |
| `within`, of a task, a call, a `run` or a `try` | `within: 2m`, `try within limit { … }` | [A step that takes too long](../ch10-02-kinds.md#a-step-that-takes-too-long-and-one-that-has-stopped) |
| `on fail` | `retry 3 backoff 2s`, `backoff base up to base * 10`, `wait 1h` | [`on fail`](../ch10-01-on-fail.md) |
| `schedule every`, `watch … every` | `schedule every 6h as owner` | [Watchers and follow-ups](../ch11-03-watchers.md) |
| `on signal … gather` | `gather 2m` | [Signals](../ch11-01-signals.md) |
| `defer … for` | `defer q item for 1d` | [Notes and carried work](../ch12-03-notes.md) |
| `hold … within` | `hold account(id) within 10m { … }` | [Locks and unique ids](../ch12-04-locks.md) |
| a workflow's `budget` | `budget { credits: 20  time: 10m }` | [Declaring a workflow](../ch04-01-declaring.md) |
| a tool's or remote agent's `timeout:` | `timeout: 30s` | [Declaring tools](../ch08-01-declaring.md) |
| a policy's `approve … timeout`, `limit … per`, `keep`, `redact … after` | `keep journals 90d` | [Approvals and gates](../ch09-02-approvals.md) |
| a test's `later`, and a lock `held for` | `later 3d`, `given account("A") held for 5m` | [Tests](../ch14-01-tests.md) |

A waiting run costs nothing: the engine writes down where it stopped and
comes back when the time is up, whether the process was restarted or not.
In a test, `later <duration>` makes the time pass at once.

```leash
use roles { owner }

workflow remind(due: Text) -> Text {
  wait 3d
  let late = due.days_until(today) > 0
  return if late { "late" } else { "on time" }
}

test "three days go by in a test at once" {
  run remind(due: "2000-01-01") as owner
  later 3d
  expect done
  expect result == "late"
}
```

## See also

- [Text: dates written in a text](text.md#dates-written-in-a-text) for each
  date method in detail.
- [Built-in functions](functions.md#dates) for the same as functions.
- [Waiting](../ch11-02-waiting.md) for runs that wait days.
