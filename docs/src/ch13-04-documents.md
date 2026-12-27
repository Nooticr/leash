# Documents kept at an address

Your company keeps the schema of an order on a server of its own. Four teams
read it, and one of them is yours. You could copy it beside your program, and
find out in March that the original changed in January. You could read it from
the server each time a run begins, and stop every run on the morning that the
server is down.

Leash does neither. You name the address, `leash fetch` reads the document
once, and `packages.lock` says exactly what was there.

Listing 13-4 takes the type of an order from such a server, and the wording of
a letter from another.

```leash,fragment
use roles { owner }

type Order from "https://schemas.acme.example/order.json#/$defs/Order"
import "https://texts.acme.example/tone.md" as tone(who: Text)

agent writer { provider: anthropic  model: "claude-haiku-5-5"  system: tone("Acme") }

main(order: Order) -> Text {
  agent: writer
  letter: Text = task write {
    goal: "Tell {order.customer} that order {order.id} has left."
    ensure letter.contains(order.id) else "the letter names the order"
  }
  return letter
}
```

<span class="caption">Listing 13-4: a type and a text that are kept elsewhere</span>

The first `leash check` refuses it:

```text
main.leash:3:1: `type Order from "https://schemas.acme.example/order.json#/$defs/Order"`: https://schemas.acme.example/order.json is not fetched: `leash fetch` reads it, keeps it in .leash/documents, and writes its sha256 in packages.lock. Nothing else goes to the network for it
```

So you fetch it. The schema of an order names that of an address in a file
beside it, which comes along:

```text
$ leash fetch
document         https://schemas.acme.example/order.json  1fd05698f6f2  fetched
document         https://texts.acme.example/tone.md  5ef2676f89b3  fetched
document         https://schemas.acme.example/address.yaml  b7fef9ccd50e  fetched
written to /home/ana/desk/packages.lock
```

Commit `packages.lock`, and not `.leash/`. On another machine, or where your
tests run, `leash fetch` comes before `leash check`, and reads the same
documents: one that is no longer what the lock says stops it.

```text
main.leash:3: https://schemas.acme.example/order.json is not what packages.lock says it was (sha256 783bb50024ca, locked 1fd05698f6f2): `leash fetch --update yes` locks it as it is now, after reading what changed
```

That is the moment to look, and not one you meet in the middle of a run. With
`--update yes` the lock takes the new one, and `leash check` names each line of
your program that no longer fits it.

## What can be kept elsewhere

| Written | Read from the address |
|---|---|
| `type Order from "https://…"` | a [JSON Schema](ch03-02-types.md), or a message of a `.proto` |
| `openapi: "https://…"` in an `api` | the [document of a service](ch08-01-declaring.md#held-to-an-openapi-document), whose operations your tools name |
| `asyncapi: "https://…"` in an `events` | the [document of a message broker](ch15-02-serving.md#held-to-the-brokers-own-document) |
| `proto: "https://….proto"` in an `api` | a [gRPC service](ch08-01-declaring.md#a-service-that-speaks-grpc) |
| `import "https://…" as name` | a prompt, a script, or JSON with a type |

A `.leash` file is not in the table. The code of another program comes as a
[package](ch13-03-packages.md), from a repository and at a commit.

> **Note:** A text that you import is part of your program, as if you had
> written it. Whoever can change it at its address can change what your agents
> are told, from the day you fetch it with `--update yes`. Read what changed
> before you commit the lock.

What follows is the specification.

<!-- spec:begin "Documents kept at an address" level=2 -->

## Documents kept at an address

What a program reads from a file, it may name by its address instead: the
schema of a type, the document of a service, a `.proto`, a prompt, a script.

```
type Order from "https://schemas.acme.example/order.json#/$defs/Order"

api shop {
  openapi: "https://shop.example.com/openapi.yaml"
  key: SHOP_KEY
  tool order(id: Int) -> Order  operation "getOrder"  "One order."
}

import "https://texts.acme.example/tone.md" as tone(who: Text)
import "https://texts.acme.example/clean.py" as clean_py
```

- **`leash fetch` reads them, and nothing else does.** It asks for each
  document the program and its packages name, and for those that a schema
  (`$ref`) or a `.proto` (`import`) names in turn, keeps them in
  `.leash/documents/` in the program's folder, and writes each address with a
  sha256 of what was there in `packages.lock`. The lock is committed with the
  program; `.leash/` is not.
- **Every other command reads what was fetched.** `leash check`, `test`,
  `run`, `serve` and the rest refuse a document that is not fetched, and one
  whose copy is not what the lock says, each with the file, the line, and
  `leash fetch` to run.
- **A document changes when you say so.** One in the lock is read again only
  where its copy is missing, and is refused if the server now gives something
  else. `leash fetch --update yes` reads each again and locks it as it is now:
  the change is then a line of `packages.lock` to read in review, and what no
  longer fits the program is refused by `leash check`.
- **A run goes on with what it began with.** What a document holds is part of
  the plan's fingerprint ([§11](https://github.com/nooticr/leash/blob/main/SPEC.md#11-how-a-task-runs)), as a file of the program is, and a kept
  version holds a copy of each.
- **Where they may be.** At an `https://` address, or on this machine
  (`http://localhost:8000/order.json`, for working on one). A document from
  elsewhere does not lead to one on this machine. A `$ref` that is relative is
  read from where the document was in the end, after up to five redirects. An
  imported `.proto` is looked for in the folder of the file that names it, then
  in each folder above. One that no server has is told and passed over: what
  needs it is refused when it is read. A document may be 64 MB, and a program
  may lead to 300.
- **A key for a host that wants one** is given to the command, by the name of
  the variable that holds it: `leash fetch --key texts.acme.example=TEXTS_KEY`
  sends `Authorization: Bearer ...` to that host and to no other, also after a
  redirect; a value with a space in it (`Basic ...`, `token ...`) is sent as it is.
  `--key localhost:8080=TEXTS_KEY` is for one port. Each further host has a `--key` of its own. No name and password stand in an address.
- **A host that is signed in to** is named by the sign-in itself, which has a name and stands at the top of a file of the program:
  `oauth acme { token: "https://auth.acme.example/token"  client: ACME_ID  secret: ACME_SECRET  documents: ["schemas.acme.example"] }`; `basic`, `digest`, `aws` and `oci`
  take `documents` too. `leash fetch` then reads the documents of these hosts, and of no other, with it: after one `401`, once more with another token, or
  with an answer to the number a `digest` is given. A host stands as in the address, with its port where the address has one, and in one sign-in. A `--key` for it goes before. It is the
  program's own name that is signed in, so nothing in it is `per run`, `per person` or `per tenant`. The sign-ins of a package are for its own calls: `documents` in one is not read.
- **An address that a variable holds.** `openapi: SHOP_DOC`, `proto: ORDERS_PROTO`, `asyncapi: SHOP_EVENTS`, `type Order from ORDER_SCHEMA`
  and `import "{TONE_URL}" as tone` name the variable that holds the address, and `"https://schemas.acme.example/{API_VERSION}/order.json"` has a
  part of it from one: letters, digits, `-`, `.`, `_` and `~`. `leash fetch` alone reads the variable, on the machine that fetches. The lock keeps the address as the
  program writes it, beside where the document was (without what came after a `?`, which may be a key), so that every other command reads the
  copy with no variable set. Another value in the variable is read with `leash fetch --update yes`.
- **Code is a package.** A `.leash` file is not imported from an address: it is
  read from a repository, at a commit (`package`, above).
- **A file that is a program of its own** shares its folder's lock with the
  others: `leash fetch one.leash` adds what it names, and takes nothing out.

<!-- spec:end -->
