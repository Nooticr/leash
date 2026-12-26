# Reading a database

Much of what an agent has to know is in a database: orders, stock, customers. A `db` gives a program tools that ask it questions in SQL. Postgres, MySQL (MariaDB
too) and SQLite are read; nothing is written.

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

- **`url:`** says which database. A file of SQLite is written out, `"sqlite:data/shop.db"`, from the program's folder. For a server it is the name of a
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

## It only reads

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
main.leash:3:8: tool `clear` of db `shop`: it begins with `delete`: a query of a db reads, and begins with `select` or `with`
       3 |   tool clear(name: Text) -> Int
         |        ^^^^^
```

Postgres and MySQL then play each query in a transaction that can only read, and SQLite opens the file so. Give the program a database user that can only read
all the same: the user is the first wall, and these are the second.

What changes your data goes through the tools of your application (an `api`, an MCP server), where its rules are. There a call can be `once`, wait
for a yes, and be put right by an `undo`.

## Settings

| Setting | What it says |
|---|---|
| `url: SHOP_DB` | the variable with the connection string; `url: SHOP_DB per tenant` for a database of each client's own |
| `kind: postgres` | which database that is: `postgres`, `mysql` or `sqlite` |
| `timeout: 10s` | how long one query may take, 60 seconds if unset |
| `tenant: none` | the data belongs to no client |

The connection string says the rest. Over a network, use TLS: `postgres://…/shop?sslmode=verify-full` goes nowhere without it, and holds the certificate to an authority this
machine trusts and to the name of the host. `sslrootcert=/path/ca.pem` names an authority of your own. For MySQL it is `?ssl=true`.

A query that answers more than 1,000 rows fails: it lacks a `limit`. What a customer wrote is still their text when it comes out of a database: say so in the type,
`note: Text untrusted`, and [it is kept away from what acts](ch08-02-untrusted.md).

[SPEC §3](https://github.com/nooticr/leash/blob/main/SPEC.md#a-database-read-only-db) has the exact rules, and what each database's own types become.

## Summary

A `db` holds tools that are queries: written by the program, filled in with inputs that cannot change them, held to one client's rows, and only ever reading. An agent is offered
the questions you chose, not the database.

The next section is about [agents that work together](ch08-05-together.md).
