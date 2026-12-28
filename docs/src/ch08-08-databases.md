# Databases

Much of what an agent has to know is in a database: orders, stock, customers. A `db` gives a program tools that ask it questions in SQL, and tools that change rows where
they say so. It speaks to Postgres, MySQL (MariaDB too) and SQLite.

The queries are the program's. An agent chooses a tool and what goes into it, and never writes SQL itself.

```leash
use roles { owner }

type Sale { name: Text, units: Int, active: Bool }

db shop {
  url: "sqlite:data/shop.db"
  tool top(min: Int) -> List<Sale>
    sql "select name, units, active from sales
         where workspace_id = {tenant} and units >= {min}
         order by units desc limit 50"
    "The best sellers"
  tool sold(name: Text) -> Int?
    sql "select units from sales where workspace_id = {tenant} and name = {name}"
    "How many of one product were sold"
}

agent clerk { provider: anthropic  model: "claude-haiku-5-5" }

main(question: Text = "Does the lamp sell?") -> Text {
  call top(min: 10) -> best: List<Sale>
  task answer -> said: Text {
    by: clerk
    goal: "Answer in one sentence: {question} Best sellers: {best}"
    tools: [sold]
    ensure said.words <= 60
  }
  return said
}

workflow names() -> Text {
  call top(min: 10) -> best: List<Sale>
  return best.map(s => s.name).join(", ")
}

test "the best sellers are put before the model, and it may look up one" {
  run main() as owner
  tool top returns [Sale { name: "lamp", units: 12, active: true }]
  tool sold returns 12
  task answer calls sold(name: "lamp") then returns "Yes: 12 lamps were sold."
  expect result.contains("12")
  expect called top(min: 10)
}
```

<span class="caption">Listing 8-40: the shop's best sellers, for a workflow and for an agent (main.leash)</span>

- **`url:`** says which database. A file of SQLite is written out, `"sqlite:data/shop.db"`, from the program's folder (`sqlite::memory:` is refused: it is empty at each query). For a server it is the name of a
  variable, `url: SHOP_DB`, whose value is the connection string (`postgres://user:password@host/shop`): it holds a password, so `leash check` refuses it
  in the program.
- **Each tool is one query**, after `sql`, with the words an agent reads. `{min}` stands where an input goes.
- **The type of its answer** says how many rows are meant: `List<Sale>` all of them, `Sale` one and no other number, `Sale?` one or none. The columns are named as the fields
  of the type. A query of one column gives plain values: `Int`, `List<Text>`.

They are tools as any other: a `call` asks one, a task has it in its `tools:`, a test says what it answers, and a policy limits it as `shop.top`.

With a file `data/shop.db` in which the default client sold 40 rugs, 12 lamps and 3 desks, and another client 99 sofas:

```bash
leash run . --workflow names --quiet yes
```

```text
rug, lamp
```

## What goes into a query cannot change it

An input is sent beside the query, not pasted into it. For a customer whose name is `x' or '1'='1`, `where name = {name}` looks for exactly that name.

`{tenant}` is no input. It is the client the run is for, filled in by the engine, so that nobody reads another's rows by asking for them. Where all clients
share a database, a query that does not name it is refused:

```leash,fails
db shop {
  url: SHOP_DB
  kind: postgres
  tool sold(name: Text) -> Int?
    sql "select units from sales where name = {name}"
    "How many of one product were sold"
}
main() -> Int { call sold(name: "lamp") -> n: Int?  return n ?? 0 }
```

<span class="caption">Listing 8-41: a query that reads every client's rows</span>

```text
main.leash:4:8: tool `sold` of db `shop`: its query does not name `{tenant}`, and the database is shared: keep it to the tenant's rows (`where workspace_id = {tenant}`), give each tenant its own (`url: VAR per tenant`), or say the data is no tenant's (`tenant: none`)
       4 |   tool sold(name: Text) -> Int?
         |        ^^^^
```

It is one of three things: `where workspace_id = {tenant}` in the query, a database for each client (`url: SHOP_DB per tenant`), or `tenant: none` in the `db`
for what belongs to no client, such as a price list. `kind:` says which database the variable holds, since each reads SQL a little differently and the
query is checked as that one reads it.

## It only reads, unless it says so

A query that writes, that is two statements, or that calls a function which acts is refused before the program runs:

```leash,fails
db shop {
  url: "sqlite:data/shop.db"
  tool clear(name: Text) -> Int
    sql "delete from sales where workspace_id = {tenant} and name = {name}"
    "Takes a product out"
}
main() -> Int { call clear(name: "lamp") -> n: Int  return n }
```

<span class="caption">Listing 8-42: a query that deletes</span>

```text
main.leash:3:8: tool `clear` of db `shop`: it begins with `delete`: a query of a db reads, and begins with `select` or `with`. One that changes rows says so before its `sql`: `once` (done once, whatever is tried again) or `acts`
       3 |   tool clear(name: Text) -> Int
         |        ^^^^^
```

Postgres and MySQL then play each query in a transaction that can only read, and SQLite opens the file so. Give the program a database user that can only read
all the same: the user is the first wall, and these are the second.

## A change, made once

Here an account is opened, and a first payment written down. If the payment cannot be, the account is closed again:

```leash
use roles { owner }

type Account { id: Int, name: Text }

db books {
  url: "sqlite:data/books.db"
  tool open_account(name: Text) -> Account once
    sql "insert into accounts (workspace_id, name) values ({tenant}, {name}) returning id, name"
    "Opens an account"
  tool pay_in(ref: Text, account: Int, amount: Int) -> Int once by ref
    sql "insert into payments (workspace_id, ref, account, amount) values ({tenant}, {ref}, {account}, {amount})"
    "Writes a payment down"
  tool close_account(id: Int) -> Int acts
    sql "update accounts set closed = true where workspace_id = {tenant} and id = {id}"
    "Closes an account"
}

main(name: Text = "Ana", ref: Text = "bank-7731", amount: Int = 50) -> Text {
  call open_account(name: name) -> a: Account
  undo { call close_account(id: a.id) -> n: Int }
  call pay_in(ref: ref, account: a.id, amount: amount) -> rows: Int
  return "account {a.id} of {a.name}, {rows} payment written down"
}

test "an account is opened, and its first payment written down" {
  run main() as owner
  tool open_account returns Account { id: 7, name: "Ana" }
  tool pay_in returns 1
  expect result == "account 7 of Ana, 1 payment written down"
}

test "a payment that cannot be written down closes the account" {
  run main() as owner
  tool open_account returns Account { id: 7, name: "Ana" }
  tool pay_in fails "403 the account is frozen"
  tool close_account returns 1
  expect failed "frozen"
  expect called close_account(id: 7)
}
```

<span class="caption">Listing 8-43: an account and its first payment (main.leash)</span>

- **`once`** before `sql`: the row is written one time, however often the step is tried or the run is taken up after a crash. The change and a word that it was made go into the
  database together, in a table of its own there, `leash_once`. So there is no moment at which the one is there without the other.
- **`once by ref`** is one time for each payment, whichever run asks. Run the program again for the same payment, and the first answer is given.
  It is the database that says so: point the program at another one, and the payment is written there.
- **`acts`** changes something and may be done again: closing an account twice does no harm.
- **`returning id, name`** gives the row that was written, with the number the database gave it. Without `returning`, the answer is an `Int`: how many rows were changed. MySQL has
  no `returning`; MariaDB has.

```bash
leash run . --quiet yes
```

```text
account 1 of Ana, 1 payment written down
```

```bash
leash once .
```

```text
books.pay_in                 bank-7731        done    version 2  2026-12-26 19:53:42Z by 1a2b3ea8c9e-4b1-0
    answered: 1
```

Such a tool begins with `insert`, `update` or `delete`, and an `update` or a `delete` says `where`. For all the rows on purpose, write `where true`. Tables and rights are never changed.
The rest is as for any tool that acts: a policy can have a person say yes first (`approve tool_call books.close_account by owner`), and a test says what it answers,
or [tries the query itself](#its-queries-tried-in-a-test).

Keep the tools that change rows in a `db` of their own, with a database user that may change those tables and no others. That user also needs to make the table `leash_once`. Where it may
not, the failure holds the statement to give to whoever may. Rows of `leash_once` that are older than your longest run can be deleted; Leash deletes none.

One tool is one statement. What changes several tables together, or has rules that live in your application, goes through the application's own tools (an `api`, an MCP server).

## Its queries, tried in a test

A line `tool pay_in returns 1` says what the tool answers, so the query itself is never tried. A misspelt column is then found by the first real run.
Say what the database *holds* instead, and the test plays the program's own SQL:

```leash
use roles { owner }

type Account { id: Int, name: Text }

db books {
  url: BOOKS_DB
  tool open_account(name: Text) -> Account once
    sql "insert into accounts (workspace_id, name) values ({tenant}, {name}) returning id, name"
    "Opens an account"
  tool pay_in(ref: Text, account: Int, amount: Int) -> Int once by ref
    sql "insert into payments (workspace_id, ref, account, amount) values ({tenant}, {ref}, {account}, {amount})"
    "Writes a payment down"
  tool close_account(id: Int) -> Int acts
    sql "update accounts set closed = 1 where workspace_id = {tenant} and id = {id}"
    "Closes an account"
}

fn tables() -> Text {
  """
  create table accounts (id integer primary key, workspace_id text, name text, closed integer default 0);
  create table payments (workspace_id text, ref text, account integer, amount integer check (amount > 0));
  """
}

main(name: Text = "Ana", ref: Text = "bank-7731", amount: Int = 50) -> Text {
  call open_account(name: name) -> a: Account
  undo { call close_account(id: a.id) -> n: Int }
  call pay_in(ref: ref, account: a.id, amount: amount) -> rows: Int
  return "account {a.id} of {a.name}, {rows} payment written down"
}

test "a payment is written down once, whoever asks again" {
  given db books holds tables()
  run main() as owner
  expect result == "account 1 of Ana, 1 payment written down"
  run main() as owner
  expect db books "select ref, amount from payments" == [{ ref: "bank-7731", amount: 50 }]
}

test "a payment that cannot be written down closes the account" {
  given db books holds tables()
  run main(amount: 0) as owner
  expect failed "CHECK constraint"
  expect db books "select name, closed from accounts" == [{ name: "Ana", closed: 1 }]
  expect db books "select * from payments" == []
}
```

<span class="caption">Listing 8-49: the same account, with a database for each test (main.leash)</span>

- **`given db books holds TEXT`** gives the test a database of its own: the text makes the tables and puts rows in them. It is empty before, and gone afterwards. A second such line adds to
  it. Most programs keep the text in a file: `import "books.sql" as tables`, then `given db books holds tables`.
- The tools of `books` then run on it as they do in a real run, `once` and `once by` too. A tool with a `tool ... returns` or `tool ... fails` line of its own still answers what that line says.
- **`expect db books "select ..." == [...]`** looks into it when the run is over. It gives all the rows, in the order of the query, each with all its columns; `== []` is none.
- Several runs of one test share the database, as they would share the real one.

The test's database is SQLite, in a file that is deleted, and nothing needs to be installed. SQL that only Postgres or MySQL reads (`kind: postgres`) needs a server. Name a variable that
leads to one for tests:

```leash,fragment
given db books holds tables on TEST_DB      // TEST_DB=postgres://leash@localhost/tests
```

Each test then makes a schema of its own there (in MySQL, a database), and drops it when it ends. The user needs the right to make one. The variable may not be the one the program itself uses, so no
test is played on your real data.

## Settings

| Setting | What it says |
|---|---|
| `url: SHOP_DB` | the variable with the connection string; `url: SHOP_DB per tenant` for a database of each client's own |
| `kind: postgres` | which database that is: `postgres`, `mysql` or `sqlite` |
| `timeout: 10s` | how long one query may take, 60 seconds if unset |
| `tenant: none` | the data belongs to no client |

The connection string says the rest. Over a network, use TLS: `postgres://…/shop?sslmode=verify-full` goes nowhere without it, and holds the certificate to an authority this
machine trusts and to the name of the host. `sslrootcert=/path/ca.pem` names an authority of your own. For MySQL it is `?ssl=true`.

Without the word, Postgres is reached over TLS where the server offers it, and in clear where it does not (`prefer`, and `allow` is the same). `require` and `verify-ca` go nowhere without TLS, like `verify-full`.
Whichever you write, a certificate that is shown is held to the authority and to the name: here `require` is as strict as `verify-full`, where Postgres's own tools would look at neither.

Some databases let in only who shows a certificate. For Postgres, the string names its files as Postgres's own tools do: `sslcert=/path/client.crt&sslkey=/path/client.key`, and `sslcrl=/path/revoked.crl` for
the certificates that were taken back. Or the program says it once for the host, whichever database is there, in a [`tls` block](appendix-01-reference.md#tls):

*Listing 8-47: a database that asks for a certificate (safe/main.leash)*

```leash
use roles { owner }

type Sale { name: Text  units: Int }

tls house {
  hosts: ["*.internal.example"]
  cert:  DB_CERT
  key:   DB_KEY
  ca:    DB_CA
}

db shop {
  url:    SHOP_DB
  tenant: none
  tool top(min: Int) -> List<Sale>
    sql "select name, units from sales where units >= {min} order by units desc limit 10"
    "The best sellers"
}

main() -> Text {
  access { run: [owner] }
  call top(min: 10) -> best: List<Sale>
  return best.map(s => s.name).join(", ")
}
```

With `SHOP_DB=postgres://leash@db.internal.example/shop`, nothing goes to that database in clear, though the string does not ask for TLS. The three variables hold the certificates themselves or the paths of their files; for MySQL, the paths.

A query that answers more than 1,000 rows fails: it lacks a `limit`. What a customer wrote is still their text when it comes out of a database: say so in the type,
`note: Text untrusted`, and [it is kept away from what acts](ch08-02-untrusted.md).

[SPEC §3](https://github.com/nooticr/leash/blob/main/SPEC.md#a-database-db) has the exact rules, and what each database's own types become.

## Summary

A `db` holds tools that are queries: written by the program, filled in with inputs that cannot change them, held to one client's rows. They read, unless they say `once` or `acts`; a change that is `once` is made one time, whatever is tried again. A test can fill a database of its own, and try the queries on it. An agent is offered
what you chose, not the database.

The next section is about [agents that work together](ch08-05-together.md).
