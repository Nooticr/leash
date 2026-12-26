# With a key the run is given

An `api` has one key, the program's, and a [person's own account](ch08-06-accounts.md) is one they signed in to for the program. There is a third
case: whoever begins the run brings the key. A customer sends the key of *their* account at a billing service. A person who is signed in to
your application asks something, and the agent must ask the next service as that person, not as itself.

Three things say so in Leash:

- **`Secret`**, a type: a key, a token or a password that a run is given;
- **`key: per run`**, in an `api` or `tools`: its key is not the program's, but one that the run has;
- **`connect billing with token`**, a step: from here on, `billing` is asked with this one.

## The key of whoever asks

```leash
use roles { member }

type Invoice { id: Text  total: Money  paid: Bool }

api billing {
  url: "https://api.billing.example.com/v1"
  key: per run
  tool open_invoices() -> List<Invoice> reads get "/invoices" "The invoices of the account that nobody has paid."
  tool remind(invoice: Text) -> Text post "/reminders" once "Reminds whoever has to pay it."
}

main(token: Secret, least: Money) -> Int {
  access { run: [member] }
  connect billing with token
  call open_invoices() -> all: List<Invoice>
  let due = all.filter(i => i.total >= least)
  for invoice in due {
    call remind(invoice: invoice.id)
  }
  return due.len
}

test "the large ones are reminded" {
  tool open_invoices returns [
    { id: "i-1", total: 900.00 EUR, paid: false },
    { id: "i-2", total: 12.00 EUR, paid: false },
  ]
  tool remind returns "sent"
  run main(token: "key-of-ana", least: 100.00 EUR) as member
  expect result == 1
  expect called remind(invoice: "i-1") 1 times
}
```

<span class="caption">Listing 8-35: reminders from the account of whoever brings its key (main.leash)</span>

`connect billing with token` holds from there to the end of its block, as `connect calendar for user` does. A call of `billing` with no `connect` before
it is refused by `leash check`, and so is a task that offers an agent one of its tools: nothing is asked with a key that nobody gave. Two runs, or two
rounds of a loop, each ask with their own.

An application gives the key as any other input, and `leash run` is told where it is: the name of a variable, or a file. The key itself is never
written on the command line, where the shell would keep it:

```text
$ leash run . token=key-of-ana "least=100.00 EUR" --as member
input `token` is a `Secret`: say the name of the variable that holds it, `token=SHOP_KEY`, or a file, `token=@key.txt`. No variable of the name given is set
```

## A secret is given on, and shown to nobody

A `Secret` can be stored in a record or a list, given to another workflow, and handed to `connect` or to an input of a tool. Everything else is refused: to
write it in a text, turn it into JSON, take its length, compare it with a text, show it to a person or put it before a model.

```leash,fails
use roles { member }
main(token: Secret) -> Text {
  access { run: [member] }
  say "Asked with {token}"
  return "done"
}
```

```text
main.leash:4:3: a `Secret` is written in no text: a run only gives it on, `connect shop with token` or as an input of a tool
       4 |   say "Asked with {token}"
         |   ^^^^^^^^^^^^^^^^^^^^^^^^
1 error(s): nothing was run
```

<span class="caption">Listing 8-36: a key does not go in a text</span>

The run's record has a name in its place, `secret:` and a number. What it is stands apart, in `secrets/` in the folder of the runs, readable by the server's user alone,
and sealed where `LEASH_ACCOUNTS_KEY` is set. A run that is played again after a restart finds it there. It is deleted once every run that holds it
is over. If a service says the key back, in an error or in its answer, `[secret:given to the run]` stands in its place, for the record, the program and the model.

## As the person who signed in

People who [signed in](ch15-02-serving.md#callers-who-signed-in-signed_in) send a token with each call. `claims: { token: bearer }` gives the run
that token itself. It was made for your endpoint, and most services rightly refuse a token made for another. So the program has it changed at the place
they sign in for one that is good at the next service, and is still theirs (a *token exchange*, or *on behalf of*):

```leash
use roles { member }

type Meeting { title: Text  at: Text }

api calendar {
  url: "https://calendar.example.com/v1"
  oauth {
    issuer: "https://login.example.com"
    client: DESK_ID  secret: DESK_SECRET
    subject: per run  audience: "https://calendar.example.com"
  }
  tool meetings(day: Text) -> List<Meeting> reads get "/events" "What is in their calendar that day."
}

workflow my_day(token: Secret, person: Text, day: Text) -> Text {
  expose "/my-day" as member {
    signed_in: "https://login.example.com" for "desk"
    claims: { token: bearer  person: "sub" }
    limit: 60 per hour
  }
  connect calendar with token
  call meetings(day: day) -> all: List<Meeting>
  return "{person} has {all.len} meetings: {all.map(m => m.title).join(", ")}"
}

test "their own calendar" {
  tool meetings returns [{ title: "Stand-up", at: "10:00" }]
  run my_day(token: "token-of-ana", person: "ana", day: "2027-01-04") as member
  expect result == "ana has 1 meetings: Stand-up"
}
```

<span class="caption">Listing 8-37: an agent's service asks another as the person who called it (main.leash)</span>

`subject: per run` is the token to change, `client` and `secret` are how the program is known there, and `audience` is the service the new one is for. The program never has more
rights than the person who asks, and the calendar's own log names them.

Nobody else can give `token`: a call that has one in its inputs is refused, as for every claim.

## What a key of the run may be

| The service takes | Write in the `api` or `tools` | What `connect … with` is given |
|---|---|---|
| a key, or a token as it is | `key: per run` (with `header:`, `query:` or `cookie:` as for any key) | the key |
| a name and a password | `basic { user: per run  password: per run }`, and `digest` the same | `name:password` |
| a password for a name of yours | `basic { user: SHOP_USER  password: per run }` | the password |
| a token changed for one of its own (RFC 8693) | `oauth { …  subject: per run }` | the caller's token |
| the same as Microsoft Entra ID and others have it (RFC 7523) | `oauth { …  grant: assertion  assertion: per run }` | the caller's token |
| a name and a password, for a token | `oauth { …  user: SHOP_USER  password: per run }` | the password |
| the key in its address, or in a field of what it is sent | an input of the tool: `tool send(token: Secret, …) -> … post "/bot{token}/send" "…"` | nothing: the program gives it with the call |

An agent is never asked for a `Secret`. Where a tool with such an input is offered to one, the program says it: `tools: [send(token: token)]`.

## A token that a service gives

Some services have a sign-in of their own, a call that answers a token for the ones after it. The type of its answer says which field is the secret, and it is kept
apart like one the run was given:

```leash
use roles { member }

type Session { token: Secret  user: Text }

api portal {
  url: "https://portal.example.com"
  tool sign_in(user: Text, password: Secret) -> Session post "/sessions" "Signs in, and answers a token."
}
api orders {
  url: "https://portal.example.com/orders"
  key: per run
  tool last_order() -> Text reads get "/last" "The last order of whoever asks."
}

main(user: Text, password: Secret) -> Text {
  access { run: [member] }
  call sign_in(user: user, password: password) -> session: Session
  connect orders with session.token
  call last_order() -> order: Text
  return order
}

test "asked with what the sign-in answered" {
  tool sign_in returns { token: "t-1", user: "ana" }
  tool last_order returns "A-7"
  run main(user: "ana", password: "pw") as member
  expect result == "A-7"
}
```

<span class="caption">Listing 8-38: the token of one call is the key of the next (main.leash)</span>

A test writes secrets as texts, as above.

## Which of the three

| Whose key | Write |
|---|---|
| the program's | `key: BILLING_KEY`: [a variable of the server](ch08-01-declaring.md) |
| the tenant's | `key: BILLING_KEY per tenant`: [each tenant's own](ch15-04-tenants.md) |
| a person's, who signs in once and is acted for later too | `oauth { account: per person … }`: [their own account](ch08-06-accounts.md) |
| that of whoever begins the run, for this run | `key: per run` |

A run that goes on for days outlives a token that is good for an hour. For that, let people sign in to the service itself, with `account: per person`: the engine renews those.

[SPEC §3](https://github.com/nooticr/leash/blob/main/SPEC.md#a-key-that-the-run-is-given-secret-and-key-per-run) has the exact rules.

## Summary

`Secret` is the type of a key or a token that a run is given. `key: per run` says that a set of tools is asked with one, and `connect SET with token` with which. It is
given on and nothing else, the record of the run never has it, and it is deleted when the run is over. `claims: { token: bearer }` gives a run the token of who
called it, and `subject: per run` changes that for one of the next service.

The next section is about [agents that work together](ch08-05-together.md).
