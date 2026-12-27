# On a person's own account

A key belongs to the program. With it, an agent sees one calendar, one mailbox, one drive: those of whoever made the key. Many agents
work for people instead, and must do in *each* person's calendar what that person could do there, and nothing in anybody else's.

For that each person signs in to the service once, in their own browser, and allows the program to act for them. The program never sees
their password. Two things say so in Leash:

- **`account: per person`**, in the `oauth` of a set of tools: its calls act on a person's own account;
- **`connect`**, a step: from here on, the run acts for this person, and waits for them where they are not signed in yet.

## One person's calendar

```leash
use roles { member }

type Meeting { title: Text  at: Text }

api calendar {
  url: "https://api.calendar.example.com/v1"
  oauth {
    account: per person
    issuer: "https://login.calendar.example.com"
    client: CALENDAR_ID  secret: CALENDAR_SECRET
    scopes: ["events"]
  }
  tool meetings(day: Text) -> List<Meeting> reads get "/events" "What is in the calendar that day."
  tool book(title: Text, at: Text) -> Meeting post "/events" once "Puts a meeting in the calendar."
}

main(user: Text, day: Text) -> Meeting {
  access { run: [member] }
  connect calendar for user "To find an hour for you and book it" timeout 2d
  call meetings(day: day) -> all: List<Meeting>
  let at = if all.any(m => m.at == "10:00") { "14:00" } else { "10:00" }
  call book(title: "Yearly talk", at: at) -> made: Meeting
  return made
}

test "at ten, or at two where ten is taken" {
  tool meetings returns [{ title: "Stand-up", at: "10:00" }]
  tool book returns { title: "Yearly talk", at: "14:00" }
  run main(user: "u-7", day: "2026-12-28") as member
  expect result.at == "14:00"
}

test "somebody who signs in the next morning" {
  given calendar for "u-7" not connected
  tool meetings returns []
  tool book returns { title: "Yearly talk", at: "10:00" }
  run main(user: "u-7", day: "2026-12-28") as member
  expect waiting
  later 12h
  connect calendar for "u-7"
  expect result.at == "10:00"
}

test "somebody who never does" {
  given calendar for "u-7" not connected
  run main(user: "u-7", day: "2026-12-28") as member
  later 2d
  expect failed "u-7 did not sign in"
  expect called meetings 0 times
}
```

<span class="caption">Listing 8-29: a meeting in the calendar of whoever asks (main.leash)</span>

`connect calendar for user` names the set of tools and the person, as your program names them: a number of your own, an e-mail
address. The text that follows is shown to them where they sign in. `timeout` is how long the run waits, and must be there: people forget.

If they signed in before, the step takes no time. If not, the run waits, as it does for
[an answer](ch09-01-ask.md), and goes on by itself once they have. Somebody who has not come when the time is over fails the run,
and nothing was called.

In a test everybody is signed in, unless a line says otherwise. `given calendar for "u-7" not connected` takes one person out, `given
calendar not connected` everybody; `connect calendar for "u-7"` is them signing in later:

```text
$ leash test .
ok    at ten, or at two where ten is taken  (11 events)
ok    somebody who signs in the next morning  (13 events)
ok    somebody who never does  (8 events)
3 test(s), 0 failed
```

A run that waits says for whom:

```text
$ leash run . user=u-7 day=2026-12-28 --as member
#1    1             main             run.started         main by member  plan 54252e9e57b5…
#2    1             main             workflow.started
#3    1.1           wait             until.waiting       u-7 signs in to calendar, at most 2d
#4    1.1           wait             account.asked       u-7 to sign in to calendar
-- waiting for u-7 to sign in to `calendar`, at most until 2026-12-27 18:22 UTC (`leash connect <program> calendar --for u-7`, or the link of its server); `leash serve` goes on with it as soon as they have, or play it again with `leash run <program> --journal runs/main-20261225-182217.jsonl`
```

## What the service has to know

Before anybody can sign in, the service has to know your program. Register an application there, and give it the address people come back
to, which is `/connected` at the address of your server:

```text
https://agents.example.com/connected
```

`leash serve` prints it as it begins. Behind a proxy or a name, say that name with `LEASH_PUBLIC_URL=https://agents.example.com`. The
service gives you a name for the program (`client:`) and, most often, a secret (`secret:`); both are variables, as a key is.

| The service | Write |
|---|---|
| says itself where its sign-in is | `issuer: "https://login.example.com"` |
| says who signs people in to it, as most MCP servers do | `issuer: discover` ([below](#a-server-that-says-where-people-sign-in-issuer-discover)) |
| tells you two addresses | `token: "https://…/token"  authorize: "https://…/authorize"` |
| gives no secret (a public client) | leave `secret:` out |
| lets a program register itself, as many MCP servers do | `client: register`, and no variable at all |
| does so at an address that no `issuer` says | `register: "https://…/register"` beside it |
| renews a token at another address | `renew: "https://…/refresh"` |
| was told of another path to send people back to | `redirect: "/oauth/callback"`: the server answers there too |
| must prove that it checks who comes back with the code | `pkce: required`, beside `issuer:` |

A code that somebody else caught on its way back is worthless to them if the service checks a proof that only your server has (PKCE). Leash always sends it. A service that says it does not
check it is refused: nobody is sent there. Many say nothing of it, and are taken as they are; with `pkce: required` they are refused too.

`scopes:` is what the program asks to be allowed. A person who signed in before you asked for more is asked again.

### A server that says where people sign in: `issuer: discover`

Most MCP servers that need an account say themselves who signs people in. Then you need to know the server's address and nothing else:

```leash
use roles { member }

tools notes {
  url: "https://mcp.notes.example.com/mcp"
  oauth {
    account: per person
    issuer: discover
    client: register
  }
  tool add_note(title: Text, text: Text) -> Text once "Writes a note down."
}

main(user: Text, text: Text) -> Text {
  access { run: [member] }
  connect notes for user "To keep your notes" timeout 2d
  call add_note(title: "From today", text: text) -> id: Text
  return id
}

test "a note, once they are signed in" {
  given notes for "u-7" not connected
  tool add_note returns "n-1"
  run main(user: "u-7", text: "Call Ben") as member
  connect notes for "u-7"
  expect result == "n-1"
  expect called add_note(title: "From today") 1 times
}
```

<span class="caption">Listing 8-30b: a server that says itself where people sign in (main.leash)</span>

An `api` may say it too, where its service has the document for it (RFC 9728): Leash asks for the `url` of the block.

Leash asks the server without a token. The server refuses, and names a document that says where people sign in and what to ask for. Write `scopes:` if you want to
ask for something else.

What a server says is the word of whoever runs it, so Leash holds it to a few rules. The document has to be about that server. The addresses in it have to be on `https://`, outside
your private network, and allowed by your [`egress` rules](ch08-03-data.md#where-the-engine-may-go-egress). And no secret goes there: `issuer: discover` beside a `secret:` is refused by `leash check`.

A call may need more than the person allowed. It fails with the kind `auth` and names what was missing. The next `connect` asks them for that too.

## Where people sign in

*On your server.* The run has a link for the person it waits for, `https://agents.example.com/connect/…`. It opens a page that says who
asks, for whom, why and for what, and where the button leads. If the account is then used at another host, or your program gave itself its name there (`client: register`), the page says that too. Whoever began the run is given the link:

| Who began it | Where the link is |
|---|---|
| an application, [over HTTP](ch15-02-serving.md) | `connects` in what the endpoint answers: `[{"to": "calendar", "for": "u-7", "why": "…", "url": "…"}]` |
| a person on [the page](ch15-02-serving.md#a-page-for-people-page) of the workflow | a card with the button **Sign in** |
| another agent, over A2A | a task in the state `auth-required`, with the link in its message |
| an assistant, over MCP | `connects` in the tool's answer, and the advice to show it to its user |
| a page that speaks AG-UI | a `CUSTOM` event named `connect` |
| you, as the operator | `GET /runs/{id}`, in `waits_until` |

*Before any run*, for somebody you invite: `POST /accounts/calendar` with `{"for": "u-7"}` answers a link that is good for an hour and for one
sign-in; `"minutes"` makes that up to a week.

*On your own machine*, with no server:

```text
$ leash connect . calendar --for u-7
To sign u-7 in to `calendar`, open this address in a browser of this machine:

  https://login.calendar.example.com/authorize?response_type=code&client_id=diary&redirect_uri=http%3A%2F%2Flocalhost%3A7700%2Fconnected&scope=events&state=316bb0ff65f9d1baef3e8e541d2875ed&code_challenge=yOGmZM-1UZTgviI3FumIdYhmEx8tZvCAcjy7B9mU89k&code_challenge_method=S256
```

The command waits until they are back. The service has to know `http://localhost:7700/connected` for this; `--port` takes another port, and `redirect:` says another path.

**Show a link to the person it is for, and to nobody else.** Whoever opens it signs in with an account of *theirs*, and what the agent then writes
"for u-7" lands there. On a page where people sign in themselves, the server sees to that: the link opens for the person who began the
run alone.

## Whose account it is

Nothing is called for nobody. A call with no `connect` before it, in its block or in one around it, is refused:

```leash,fails
use roles { member }
api calendar {
  url: "https://api.calendar.example.com/v1"
  oauth { account: per person  issuer: "https://login.calendar.example.com"  client: CALENDAR_ID  secret: CALENDAR_SECRET }
  tool book(title: Text) -> Text post "/events" once "Puts a meeting in the calendar."
}
main(user: Text) -> Text {
  access { run: [member] }
  call book(title: "Yearly talk") -> made: Text
  return made
}
```

```text
main.leash:9:3: `call book`: `calendar` acts on a person's own account, and nothing before it in this block, or in one around it, says whose: `connect calendar for user "What it is for." timeout 2d`
       9 |   call book(title: "Yearly talk") -> made: Text
         |   ^^^^^^^^^
not checked until these are fixed: where each agent's failure goes, where text from outside goes
1 error(s): nothing was run
```

<span class="caption">Listing 8-30: on whose account?</span>

And a caller you know nothing about does not choose the person. Here anybody could write `user: "the-director"`:

```leash,fails
use roles { member }
api calendar {
  url: "https://api.calendar.example.com/v1"
  oauth { account: per person  issuer: "https://login.calendar.example.com"  client: CALENDAR_ID  secret: CALENDAR_SECRET }
  tool book(title: Text) -> Text post "/events" once "Puts a meeting in the calendar."
}
main(user: Text) -> Text {
  access { run: [member] }
  expose "/book" as member { open: yes }
  connect calendar for user timeout 1d
  call book(title: "Yearly talk") -> made: Text
  return made
}
```

```text
main.leash:10:3: `connect calendar for user`: whose account the run acts on is named by untrusted text (the input `user` of `main`, which whoever calls it writes as they like), and text someone outside the program wrote must not choose it: name the person by who they signed in as (`signed_in ... claims: { user: "sub" }`), or by the program's own values, or say why it is safe with `.vouch("...")`
      10 |   connect calendar for user timeout 1d
         |   ^^^^^^^^^^^^^^^^^^^^^^^^^
1 error(s): nothing was run
```

<span class="caption">Listing 8-31: a stranger names the account</span>

Three ways are right:

- *An application of yours calls, with a key.* It knows who its user is, and says so. `expose "/book" as member { key: BOOK_KEY }` is accepted as it
  stands.
- *People call themselves, signed in.* `signed_in: "https://login.example.com" for "desk"  claims: { user: "sub" }` reads the person
  [from their token](ch15-02-serving.md#callers-who-signed-in-signed_in): no caller writes it.
- *You know better than the compiler.* `connect calendar for user.vouch("our gateway checked it")` says why.

## Several people in one run

What a block connects is its own. In a loop each round acts for its own person, and after the loop the run acts again for whoever it did before:

```leash
use roles { member }

type Booked { person: Text  id: Text? }

api calendar {
  url: "https://api.calendar.example.com/v1"
  oauth {
    account: per person
    issuer: "https://login.calendar.example.com"
    client: CALENDAR_ID  secret: CALENDAR_SECRET
  }
  tool book(title: Text) -> Text post "/events" once "Puts a meeting in the calendar."
}

main(people: List<Text>, title: Text) -> List<Booked> {
  access { run: [member] }
  let all = for person in people parallel 8 {
    connect calendar for person "To put {title} in your calendar" timeout 1d -> came
    if !came { yield Booked { person: person, id: none } }
    else {
      call book(title: title) -> id: Text
      yield Booked { person: person, id: id }
    }
  }
  return all
}

test "one of the two never signs in" {
  given calendar for "ben" not connected
  tool book returns "e-1"
  run main(people: ["ana", "ben"], title: "Yearly talk") as member
  later 1d
  expect result.filter(b => b.id != none).map(b => b.person) == ["ana"]
  expect called book 1 times
}
```

<span class="caption">Listing 8-32: one meeting, in everybody's calendar (main.leash)</span>

`-> came` takes whether they did, in place of failing the run. Somebody who did not is not replaced: a call after it is refused, and is
never made on the account of the person connected before.

## One sign-in for several services

A company's calendar and mail are often behind one sign-in. Give it a name at the top of the file, and each person signs in once for all that use it:

```leash
use roles { member }

oauth office {
  account: per person
  issuer: "https://login.office.example.com"
  client: OFFICE_ID  secret: OFFICE_SECRET
  scopes: ["events", "mail.send"]
}
api calendar {
  url: "https://calendar.office.example.com"
  oauth: office
  tool book(title: Text) -> Text post "/events" once "Puts a meeting in the calendar."
}
api mail {
  url: "https://mail.office.example.com"
  oauth: office
  tool send(to: Text, about: Text) -> Text post "/messages" once "Sends an invitation."
}

main(user: Text, guest: Text) -> Text {
  access { run: [member] }
  connect office for user "To book the meeting and invite {guest}" timeout 2d
  call book(title: "Yearly talk") -> meeting: Text
  call send(to: guest, about: meeting) -> sent: Text
  return sent
}

test "signed in once, for both" {
  given office for "u-7" not connected
  tool book returns "e-1"
  tool send returns "m-1"
  run main(user: "u-7", guest: "ben@example.com") as member
  connect office for "u-7"
  expect result == "m-1"
  expect called send(to: "ben@example.com", about: "e-1") 1 times
}
```

<span class="caption">Listing 8-33: one sign-in, a calendar and a mailbox (main.leash)</span>

`connect calendar for user` would do the same. An MCP server's token is good at that server alone: two of them share the sign-in, and each person signs in to each.

## Whose account later calls are on

An agent's tools act for the same person as the steps around its task. So does what comes later: a call that waits
[in a queue for a yes](ch09-02-approvals.md), whose question says on whose account it is; an `undo`; a call
that was cut off and is sent again. `once` counts for each person: the event `e-1` of one is not that of another. The journal says of every call
whose account it was made on.

## What is kept, and how it ends

What the service gives for a person is kept in `accounts/`, in the folder of the runs (a tenant's in its own), readable by the server's user alone. It is on no journal, in no
message and before no model. With `LEASH_ACCOUNTS_KEY` set to a key of 32 bytes (`openssl rand -base64 32`), it is sealed as well. Lose that key,
and everybody signs in again.

The engine renews it as it runs out. When a person takes it back at the service, or it is not renewed any more, the next call fails with the kind `auth`
and says so, and the next `connect` asks them again.

```text
$ leash accounts . --runs runs
calendar         u-7                      since 2026-12-25T18:18:00Z  events
$ leash accounts . drop calendar u-7
u-7 is not signed in to `calendar` any more, and the service was told
```

The service is told at the address its `issuer` names for that, or at the one the program says: `revoke: "https://…/revoke"`.

A server does the same with `GET /accounts` and `DELETE /accounts/calendar/u-7`. Do it when somebody leaves.

## What is not done

- *A person's no is not told to the run.* They see on the page that they are not signed in, and can try again; the run waits until its time is over.
- *One account for each person and set of tools.* Somebody with two calendars at one service has the one they signed in with last. Two sets of tools that do not share a sign-in, or two names for
  the person, keep them apart.
- *Nothing lists a server's tools for nobody.* An MCP server that people sign in to names its tools in the program: `use: all` is refused. `leash tools
  lock . --for u-7` asks it for them as that person.

[SPEC §3](https://github.com/nooticr/leash/blob/main/SPEC.md#on-a-persons-own-account-account-per-person) has the exact rules.

## Summary

`account: per person` says that the calls of a set act on people's own accounts, and `connect` for whom, from there on in the block. The run waits
for who has not signed in, and a link leads them there. No call is made for nobody, on somebody else's account, or on that of a person a stranger named. In a test
everybody is signed in, unless a line says they are not.

The next section, [With a key the run is given](ch08-07-given-keys.md), is about a key or a token that whoever begins the run brings.
