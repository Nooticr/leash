# Agents that buy

Spending money is the call a person least wants a model to make on its own,
and the one that is hardest to take back. This section gives an agent a shop
to buy from and services to pay, and keeps four things out of its hands: how
much, from whom, whether a person agreed, and how many times.

Nothing here is a payment system. Leash speaks the open protocols that shops
and services publish, decides whether a call may be made, and keeps the
record. The money moves at the shop, the bank or the wallet you choose.

All of it was tried against stand-ins that check each request against the
published specifications, never against a real shop or with real money. Try
yours in its test mode first.

## An amount has a currency

`Money` is an amount with its currency (`18.50 EUR`, `1500 JPY`). Two
currencies are never added or compared, and an amount has the decimals its
currency has. The [page of the type](std/money.md) has the rest. Every tool
below that spends takes one, so that a rule can weigh it.

## Buying from a shop

Shops that speak the Universal Commerce Protocol (UCP) answer over MCP. A
`tools` block says that it is one with `ucp:`, the address of the profile that
says who buys, which you publish:

*Listing 8-23: a purchase, held by a rule (main.leash)*

```leash
use roles { buyer, finance }

type Item     { id: Text }
type Line     { item: Item, quantity: Int }
type Cart     { line_items: List<Line> }
type Total    { type: Text, amount: Int }
type Checkout { id: Text, status: Text, currency: Text, totals: List<Total> }
type Credential  { type: Text, token: Text secret }
type Instrument  { id: Text, handler_id: Text, type: Text, credential: Credential }
type Instruments { instruments: List<Instrument> }
type Payment     { payment: Instruments }

tools shop {
  url: SHOP_MCP
  ucp: "https://buyer.example.com/ucp-profile.json"
  tool create_checkout(checkout: Cart) -> Checkout  acts  "Open a checkout."
  tool complete_checkout(id: Text, total: Money, checkout: Payment) -> Checkout  once by id  "Pay."
}

policy {
  rule spending for shop.complete_checkout {
    auto         when total <= 100 EUR
    ask finance  when total <= 2000 EUR
    never        otherwise
  }
  limit total shop.complete_checkout.total to 5000 EUR per day
}

workflow main(item: Text, card: Instrument) -> Text {
  access { run: [buyer]  decide: [finance] }
  call create_checkout(checkout: { line_items: [{ item: { id: item }, quantity: 1 }] }) -> open: Checkout
  let total = money(open.totals.filter(t => t.type == "total").map(t => t.amount).sum, open.currency)
  call complete_checkout(id: open.id, total: total, checkout: { payment: { instruments: [card] } }) -> done: Checkout
  return "{done.status}: {total}"
}

test "a small purchase goes alone" {
  run main(item: "grinder-1", card: { id: "i1", handler_id: "wallet", type: "card", credential: { type: "TOKEN", token: "t-1" } }) as buyer
  tool create_checkout returns { id: "c1", status: "ready_for_complete", currency: "EUR", totals: [{ type: "total", amount: 4990 }] }
  tool complete_checkout returns { id: "c1", status: "completed", currency: "EUR", totals: [{ type: "total", amount: 4990 }] }
  expect result == "completed: 49.90 EUR"
}

test "a larger one waits for finance" {
  run main(item: "espresso-9", card: { id: "i1", handler_id: "wallet", type: "card", credential: { type: "TOKEN", token: "t-1" } }) as buyer
  tool create_checkout returns { id: "c2", status: "ready_for_complete", currency: "EUR", totals: [{ type: "total", amount: 91500 }] }
  expect waiting
  expect rule spending ask finance
}
```

`complete_checkout` is the protocol's call that takes the money, and the
protocol gives it no amount. The compiler asks for one, `total: Money`. It is
not sent to the shop. It is what the rule, the daily limit and the person who
approves read. Before the engine completes the checkout, it asks the shop what
the checkout comes to now, and stops if that is not exactly `total`:

```text
nothing was paid: the shop asks 49.91 EUR, and what was agreed is 49.90 EUR
```

If the shop took the order and its answer was lost, the call sent again finds the
checkout completed, and does not pay again.

No agent appears in the listing. One could choose the item, in a task whose
`ensure` holds it to what the shop offers, as `examples/shop-checkout` does. It
does not need the tool that pays.

## Proof that a person agreed

A shop may want more than your word that a person agreed. The Agent Payments
Protocol (AP2) calls that proof a *mandate*: a signed statement that this
person agreed to this checkout. A `mandate` in the shop's block has the engine
sign one, with a key you keep in a variable and publish the public half of:

*Listing 8-24: a purchase signed for, and a rule that asks nobody*

```leash,fails
use roles { buyer }

type Item     { id: Text }
type Line     { item: Item, quantity: Int }
type Checkout { id: Text, status: Text, line_items: List<Line> }
type Paid     { payment: Text }

tools shop {
  url: SHOP_MCP
  ucp: "https://buyer.example.com/ucp-profile.json"
  mandate {
    key: MANDATE_KEY
    kid: "buyer-1"
    shop: "https://shop.example/.well-known/ucp"
    payee: "The Mill"
  }
  tool get_checkout(id: Text) -> Checkout  reads  "How a checkout stands."
  tool complete_checkout(id: Text, total: Money, terms: Checkout, checkout: Paid) -> Checkout  once by id  "Pay."
}

policy {
  rule spending for shop.complete_checkout {
    auto       when total <= 100 EUR
    ask buyer  otherwise
  }
}

workflow main(id: Text, total: Money, how: Paid) -> Text {
  access { run: [buyer]  decide: [buyer] }
  call get_checkout(id: id) -> open: Checkout
  call complete_checkout(id: id, total: total, terms: open, checkout: how) -> done: Checkout
  return done.status
}
```

The compiler refuses it:

```text
main.leash:23:5: `shop.complete_checkout` is signed for (`mandate`), which says that a person agreed: no call of it goes alone. Have one asked each time (`approve tool_call shop.complete_checkout by buyer`), or take the `mandate` away
      23 |     auto       when total <= 100 EUR
         |     ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
not checked until these are fixed: where each agent's failure goes, where text from outside goes
1 error(s): nothing was run
```

A mandate says that a person agreed, so a person must be asked each time. The
policy is then one line:

```leash,fragment
policy { approve tool_call shop.complete_checkout by buyer }
```

`terms` is what that person is shown: the checkout, as the shop described it. It is
not sent either. Three things must hold before the engine signs:

- the journal has a yes to this very call, with these inputs. A time that ran
  out, or an earlier `approve --always`, is not one;
- the checkout is signed by the shop, with a key the shop's profile lists;
- everything in `terms` is still in that checkout, the same.

The journal then has a `mandate.signed` line, which says who agreed, when, and to
what total. The mandates are in the shop's answer, which the journal keeps for
a dispute. They hold what was bought and by whom in an encoded form that masks do
not reach, so keep that journal as you keep the orders.

## Paying by the call

Some services sell one answer at a time. They reply "402 Payment Required" and
say what they ask, in a digital currency, by the x402 protocol. An `x402` block
says what the program pays with, and `pay: Money` the most a call may cost:

*Listing 8-25: a quote that is paid for (main.leash)*

```leash
use roles { analyst }

api market {
  url: "https://market.example"
  x402 {
    wallet: MARKET_WALLET_KEY
    network: "eip155:8453"
    asset: "0x833589fCD6eDb6E08f4c7C32D4f71b54bdA02913"
    currency: USD
  }
  tool quote(symbol: Text, pay: Money) -> Text  reads  get "/quotes/{symbol}"  "The price of a share."
}

policy {
  rule small for market.quote {
    auto   when pay <= 0.05 USD
    never  otherwise
  }
  limit total market.quote.pay to 5.00 USD per day
}

workflow main(symbol: Text) -> Text {
  access { run: [analyst] }
  call quote(symbol: symbol, pay: 0.02 USD) -> price: Text
  return price
}
```

The engine signs a transfer of what the service asks if it is no more than
`pay`, in the token and on the network of the block. The same call sent again
carries the same transfer, which the token's contract takes once. A service
that asks for more is not paid.

The variable holds the private key of a wallet. The policy binds the program, not
someone who steals the key: put in that wallet what you can lose.

## Signing in

Banks, tax services and many shops give no fixed key. They want a sign-in that
yields a token for an hour (OAuth). `oauth` takes the place of `key`:

```leash,fragment
api bank {
  url: BANK_URL
  oauth { token: "https://login.bank.example/token"  client: BANK_ID  secret: BANK_SECRET }
  tool balance() -> Money  reads  get "/balance"  "What is left."
}
```

The engine asks for the token, keeps it while it is good, and asks again when it
is not. Neither the secret nor the token is on a journal. Other ways of signing in (a signed statement, a name and a password, a token
that is exchanged) are in [Declaring tools](ch08-01-declaring.md#a-service-that-wants-more-than-a-key).

With `refresh: BANK_REFRESH` it acts for a person who signed in elsewhere. A client that was given no secret (a command line,
an application on a telephone) leaves `secret:` out then. Many
services replace that token at each use: the new one is kept in `.signins.json`, which
only the server's user can read, in the program's `.leash` folder and beside the runs. The next
run signs in with it. Leave that file out of what you copy or commit, as you do `.env`.

## Across a border

A payment abroad can owe duties and tax, and some may not be made at all.
Leash knows no rate, no list of names and no law, and does not say that a payment
is allowed. It holds a payment until the services you chose have answered:

```leash,fragment
call screen(name: supplier.name, country: supplier.country) -> check: Screening
ensure check.verdict != "match"  else "the supplier is on a sanctions list ({check.reference})"
if check.verdict == "review" {
  ask compliance -> cleared: Approval { label: "Clear this supplier?"  show: check }
}
```

A service that does not answer fails the run, and nothing after it happens.
[`examples/cross-border`](https://github.com/nooticr/leash/tree/main/examples/cross-border/)
is the whole of it, with a test for each way it must not pay.

## What is not done

- *No sign-in in a browser.* `oauth` signs in as the program, or with a token or a
  password you already have. No page asks a person to.
- *No mandate given ahead of time.* An agent cannot yet carry one that lets it
  buy alone within bounds, and a buyer's own wallet cannot be the signer.
- *Version 2 of x402 only*, its `exact` scheme, on networks and tokens that
  take a signed transfer (EIP-3009), as USDC does.
- *Requests are not signed.* A shop that asks for HTTP Message Signatures refuses
  them.

[SPEC §3](https://github.com/nooticr/leash/blob/main/SPEC.md#a-shop-ucp) has the
exact rules of each block.

## Summary

A tool that spends takes `Money`, so the policy weighs it before anything is
sent, and the engine holds the shop or the service to that amount. A call is
paid for once, even when its answer is lost. A `mandate` is signed only on a
person's yes to that very purchase. What the law asks of a payment is answered
by services you choose, and the payment waits for them.

The next section, [Agents that work together](ch08-05-together.md), is about a task
that several agents do between them.
