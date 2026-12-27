# Ratings, r3 (Enterprise Integration Patterns)

## E17 Message Expiration: `+`
Asked: the sender gives a message a time limit; unconsumed after it, it is ignored by consumers as if never sent; rerouted to a dead letter channel or discarded, configurable; a receiver that has it in hand when it goes stale throws it away; (vendors) limit on the channel as well as on the message.
Shown: `17-expiration.leash` (8 tests: in time, expired -> `dead`, the channel's own limit, dropped where no `to`, stale in the receiver's hands, stale after a failed run, signal expired / not), real: `17-expiration-real.leash` on 22301 (queue 4 s, signals with `expires`, CloudEvents `expirytime`, already past on arrival: `"expired":true`).
Real too: an event with `expires: 4s` that waits in `events` for an address that is down is not sent once it is up (`55-outbox.leash`, 22316).
Decided: `add q x expires ...`, `queue ... expires in 1h to dead`, `emit s(x) { expires: 30m }` say it. Smaller than the vendors': an expired *signal* is only dropped (no dead letter), `POST /carried/{queue}` takes no `expires` from outside (item, until, reason, replacing).

## E20 Message Filter: `+`
Asked: one input, one output, criteria on content; what does not match is discarded; (RabbitMQ) several consumers of one stream each with a filter.
Shown: `20-filter.leash` (6 tests), real on 22300: Widget/Gadget/Nut, a message sent twice; the answer says who `skipped`.
Decided: `on signal items as shop skip i when ...`.

## E26 Composed Message Processor: `+`
Asked: split a composite message, route each part by its content to the right destination, put the answers back into one message, the flow of the whole kept.
Shown: `26-27-gather.leash` (3 tests: order kept, an inventory down and a line of no kind named beside the rest, answers that come as messages out of order and one never). Real: `check_order` against the stand-in on 22310, one slow (stopped at 2 s), one 500, one unknown.
Decided: `for l in lines parallel N isolated as lost { match l.kind {...} yield }` is split, route and aggregate in one.

## E27 Scatter-Gather: `+`
Asked: send to several, gather the replies into one; by a recipient list or by publish-subscribe to unknown bidders; completeness by all, first best, timeout; errors of a route shown beside what succeeded.
Shown: `26-27-gather.leash` (11 tests). Real: four banks on 22310 (one down, one too slow); two auctions on 22302, 80 bids posted at once, server killed with -9 in the middle and begun again, 3 more bids and one duplicate: 43 bids counted in each.
Limit met (`27-many-bids.py`, 22302): 1300 bids to each of two auctions of 25 s, all accepted (201) within 2 s; when the time was over only 232 of 1300 were in the result, and nothing says so: a run takes signals more slowly the more of them came while it lived (some 10 a second at 2600). 60 at once in a 3 s auction were all counted.
Decided: `parallel N first 2 isolated as`, `race {...} or { wait }`; the auction is `emit` + a race of `wait for signal` and the time, or `for ... and each signal`.

## E28 Routing Slip: `+`
Asked: a component at the start computes the list of steps for each message and attaches it; each step does its part, reads the slip and passes the message to the next; sequence unknown at design time.
Shown: `28-routing-slip.leash` (6 tests): (a) `for s in slip { run play(previous(out) ?? d, s) }`, (b) as the page draws it, the slip in the message and each component emitting to the next, (c) steps that are other systems, the slip a list of addresses. Real on 22303: three messages with three slips, four HTTP steps, one that refuses (the message goes no further).
Decided: said directly. Limit met: (b) is a ring of signals, `depth` holds it to 32 steps at most (`depth: 40` refused); (a) and (c) have no such limit.

## E31 Envelope Wrapper: `+`
Asked: wrap application data in an envelope that the messaging system asks for (header fields, encryption), unwrap it at the destination; the application on either side knows nothing of it.
Shown: `31-envelope.leash` (4 tests). Real: sender on 22304, receiver on 22305, a copy of the wire on 22310: CloudEvents with its attributes in `ce-` headers (or whole), body sealed (JWE) and marked (HMAC); a forged one fails in `unwrap` and tells the owner, a wrong key is a 401, the true one sent again begins nothing.
Decided: `events` / `webhook from cloudevents` are envelope and unwrapping by the engine; `seal`/`unseal`, `sign`/`signed` the encryption and mark. (Observed: an event leaves up to 5 s after it was said, on an idle server.)

## E35 Normalizer: `+`
Asked: a router that detects the format of what comes in (type field in a header, name of a file, root element, existence of a sub-node, number and type of fields) and one translator for each, all to one common format.
Shown: `35-normalizer.leash` (8 tests: two XML formats of one root, attributes, CSV with and without a header, JSON, none of them, a name that lies). Real: seven bodies posted to `route post "/orders"` on 22306 with their headers.
Decided: `match detect(body, name, type) { ... }`, `Text.element/.attribute/.elements`, `T.from_csv`, `T.from_json`, `headers: { name: "X-File-Name" }`. Two small things by hand: the name of the root element is read with a regular expression (no method gives it), and an element is found by its name at any depth, not by a path (no XPath).

## E39 Transactional Client: `+`
Asked: the client says where its transaction begins and ends; what a sender sends is on the channel only at the commit; what a receiver took is off it only at the commit, and is there again if it does not; senders with and without a transaction on one channel; (SQS) a client that dies with the message in hand loses nothing.
Shown: `39-transactional.leash` (7 tests: three messages and a signal or none, receipt + stock + message + signal in one, the work fails, a refusal). Real: `39-transactional-real.leash` on 22307, 12 orders with a second of work each, server killed with -9 fourteen times in the middle: at each kill as many parcels as orders closed, in the end 12/12/12 signals, 12 labels, stock down by 12.
Decided: `together { close orders o done  add parcels ...  note ...  emit ... }`; an item that is taken is held by its run and comes back. The transaction is over Leash's own channels, not over a session of another broker (none is spoken); no `call`, `task` or `ask` inside the block (do it before).

## E44 Selective Consumer: `+`
Asked: a selection value in the message, a consumer that only receives what fits; on a point-to-point channel competing consumers whose criteria may overlap (either takes it), what fits nobody stays until it expires; on publish-subscribe a copy each, ignored without being delivered.
Shown: `44-selective.leash` (6 tests). Real on 22308: 61 jobs put at once, three selective consumers (`any_letters` 40, `parcels` 20, the crate left `ready` with 0 attempts), two subscribers that select by a header and by content.
Decided: `for j in jobs.ready where ...`, `on ready jobs skip j when ...`, `on signal s skip x when received(x).attributes...`, `wait for signal s where ...`.

## E50 Wire Tap: `+`
Asked: put into a point-to-point channel, publishes each message unmodified to the main channel and to a second one; generic, no danger to the primary channel.
Shown: `50-wire-tap.leash` (3 tests): a queue in, `together { add orders o  add tapped o  close incoming o done }`; on a signal, one more listener or an `events` address, nothing else changes; between two systems, a `route` that passes the body on and says a copy. Real on 22309 with the second channel down: the main one answers in 0.05 s, three copies fail alone; the `events` copy arrives when the second channel comes up.
Decided: a fixed recipient list of two, said directly. (A `Json` body is passed on by value: `1.10` left as `1.1`; take `Text` for the very bytes.)

## E51 Message History: `+/-`
Asked: the message carries, in its header, a list of all the applications it passed through since its origin; each component (the originator too) adds its entry; for a message made of several, a tree, or the history of one.
Shown: `51-history.leash` (2 tests), `51a/` + `51b/` (two applications over CloudEvents, real on 22311 and 22312), `51w/` (a workspace of two members, real on 22313, by `memory://` and in one process).
Decided: within a program, and between the members of a workspace, `received(x).trail` is all of it and nobody has to add anything: five workflows with a splitter and an aggregator give the tree (`after [A7-lamp, A7-mug]`). But "a list of all **applications** that the message passed through": at the edge of the workspace it is cut. The event that leaves by `events` does not have the trail (51a: six hops known in `label`), and what comes in by `webhook` begins an empty one (51b: `parcel_ready/A7 by clerk after []`; the book: "What comes from outside begins a trail"). There each program reads, extends and sends the list by hand, in an attribute (`with_entry` in `51-history.leash`, seen on the wire on 22310). A hop names the workflow, not the member or application.

## E54 Test Message: `+`
Asked: a generator of test data (constant, from a file, random), an injector that tags them in a header and puts them in the regular stream, a separator that takes their results out of the output stream, a verifier that compares and raises an exception; assures the health of a component that is up but garbles.
Shown: `54-test-message.leash` (6 tests: right, wrong, silent, the separator both ways, the header passed on). Real (`54-real.leash`, 22314): a probe every 5 s beside real orders; right twice, then a fault put in (19 for 20 per cent) found, then `billing` paused and found silent; no test message reached `deliver`, both real ones did.
Decided: `schedule every`, `random`, `emit ... { attributes: Map { "test": "yes" } }`, `skip b when received(b).attributes.has("test")`, `wait for signal ... timeout`, `notify`. The component has to pass the attributes on in its `emit` (one line); `received(b).trail` tells a test message without that.

## E55 Channel Purger: `+`
Asked: remove all the messages of a channel (tests, a system put back in a consistent state); in a running system remove one, or those that meet criteria (message id, values of fields); by hand from a console is enough.
Shown: `55-purger.leash` (2 tests: a purge the program does; a test begins with empty channels), real: `55-purge.sh` on 22315: `DELETE /carried/jobs/n1`, `?where=kind == "old" && size > 1`, `leash carried ... drop --where`, the whole queue (one that a run held too), signals kept for a wait and signals being gathered, by id and by criteria; a condition that reads no field is refused and drops nothing.
Decided: the server and the command line have it for queues and signals. One channel has none: what waits in `events` for an address that is down. `leash signals ... drop placed placed/V1` says `1 signal(s) placed taken back`, and it is sent all the same when the address is up (`55-outbox.leash`).

## E08 Messaging Bridge: `+/-`
Asked: a connection between two messaging systems, made of a pair of channel adapters for each pair of channels, so that what is on one is on the other; it maps channels to channels and turns one system's format into the other's.
Shown: `08-bridge.leash` (2 tests). Real on 22317 between two stand-ins (A pulled with a lease over HTTP on 22320, B speaking CloudEvents on 22321): six messages of two channels of A and one put there while the bridge was dead (`kill -9`), all once on B when B came up, in B's format and in order; one of B on A although sent twice; one that the bridge itself had sent not sent back.
Decided: between two systems that speak JSON over HTTP it is whole (`schedule`/`call` or `webhook` in, `events` or `call` out, ids and retries). But a messaging system is mostly met by a protocol of its own, and none is spoken but NATS, and that only between the members of a workspace, on its own subjects. The book: "Kafka, AMQP, MQTT and gRPC are not spoken. Put a bridge that takes CloudEvents over HTTP before them." So "a connection between messaging systems" takes another bridge, or a program of the machine (`tools { allow: [kcat] }`), beside Leash.

## E21 Dynamic Router: `+/-`
Asked: a router with a control channel; each possible recipient announces itself there at start-up with the conditions under which it takes a message; the router keeps them in a rule base, evaluates all the rules for each message and routes to the recipient whose rules hold; the router depends on no recipient.
Shown: `21-dynamic-router.leash` (4 tests: nobody yet, two announce, one changes its mind, one leaves). Real on 22318 with recipients at addresses on 22310: routed by priority and conditions, the rule base still there after `kill -9`, an address outside the egress list blocked, a condition that is none of the words refused with 400.
Decided: channel (`signal`), rule base (`memory ... { keep 1d }`, `remember`, `recall`, `forget`) and an address that comes with the message (`to: Url`) are there. "listing the **conditions** under which it can handle a message" is not: a condition is not a value in Leash (the server reads one as a text in `?where=`, a program cannot), so the program has a small language of its own (`Op`, `Condition`) and `fn holds` that reads it, and a recipient can ask only for what that foresees. Nor can a signal or a queue be named by a value: a recipient that is a channel of the program would be in a `match`.

