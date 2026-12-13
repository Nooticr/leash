# Brindle support policy (customer tickets)

Brindle sells kitchen appliances online. Each ticket is about one order.
Amounts are in the order's currency (EUR or GBP); a refund or a store credit
is made in that currency.

## Finding the order

A ticket is about the order whose number it gives (`BR-` and five digits),
if that order is in `orders.csv`. A ticket that gives no such number is
about the order of the address it came from, when that address placed
exactly one order. Otherwise the ticket has no order.

## Deciding a ticket

The first of these that applies decides the ticket.

1. **Duplicate.** A ticket about the same order and the same problem as an
   earlier ticket of this run (earlier by the day it was received; on the
   same day, by file name) is merged into that one: action `merge`, rule
   `duplicate_ticket`. It gets no reply of its own.
2. **Safety.** A ticket that reports smoke, fire, sparks, melting, a
   burning smell or an electric shock is escalated to product safety:
   action `escalate_safety`, rule `safety`. Nothing is refunded or replaced
   in this run; the reply tells the customer to stop using the appliance
   and that the safety team will contact them. (A ticket that says there was
   no smoke reports none.)
3. **No order.** A ticket with no order: action `ask_info`, rule
   `no_order_found`; the reply asks for the order number.
4. By the problem the ticket is about:
   - **Damaged on arrival.** Reported more than 14 days after delivery:
     `reject`, `damage_reported_late`. With no photo of the damage attached:
     `ask_info`, `photo_needed` (the reply asks for one). Otherwise a
     refund if the customer asks for their money back, else a replacement
     (`refund` or `replace`, rule `damaged_in_transit`). The refund is the
     price paid for the item (quantity times unit price) plus the shipping
     paid.
   - **Defective (a fault in use).** When the warranty has ended on the day
     the ticket was received: `reject`, `out_of_warranty`. The warranty
     runs for the product's warranty months from the day of delivery (24
     months from 10 March 2027 end on 10 March 2029, the last day covered).
     Otherwise a refund if asked for, else a replacement (`refund` or
     `replace`, rule `defective_in_warranty`), refunded as for damage.
   - **Wrong item sent:** `replace`, `wrong_item`. The reply says a return
     label for the wrong item comes with the right one.
   - **Return (the customer changed their mind):** received more than the
     product's return days after delivery: `reject`, `outside_return_window`.
     Otherwise `refund`, `change_of_mind`, of the item price less a return
     fee of 4.90 EUR or 4.50 GBP. Shipping is not refunded.
   - **Charged twice.** When `payments.csv` holds more than one capture
     for the order: `refund`, `double_charge`, of every capture past the
     first. Otherwise `answer`, `no_double_charge`.
   - **Late delivery.** An order not delivered more than 10 days after it
     was ordered (on the day the ticket was received): `store_credit`,
     `late_delivery`, of 10% of what was paid (items and shipping), rounded
     to the cent, halves up. An order delivered: `answer`, `delivered`.
     Not yet late: `answer`, `question`.
   - **Anything else** (a question): `answer`, `question`.

## Refunds that need approval

A refund worth more than 150.00 EUR (at the rates in `rates.json`, rounded
to the cent, halves up) is not made until the support supervisor approves
it. A refund the supervisor denies becomes a store credit of the same
amount and currency (action `store_credit`, rule `refund_denied`), which
needs no approval.

## Incidents

When three or more different orders of the same product and the same batch
have a defective ticket (a safety ticket counts) in this run, that is an
incident: the product team gets a report naming the product, the batch,
the orders and what the customers describe.

## Replies

Every ticket that is not merged gets a reply by email, to the address it
came from, in the language the customer wrote in. It names the order (when
there is one) and the decision, with the amount and currency of any refund
or store credit, and what the customer has to do next, if anything. It
never names another customer's order, and promises nothing the decision
does not give.

## The day's summary

The support lead gets a summary: how many tickets were decided each way,
the refunds made and the store credit given (each in EUR, at the rates,
each amount converted and rounded to the cent before adding), the
incidents, and the tickets waiting on the customer.
