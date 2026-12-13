# The task: a day of customer support tickets

Write a program that runs this workflow with a language model, for real.

Brindle sells kitchen appliances online in the UK, France, Germany, Spain
and Ireland. This week's support tickets have come in: emails, chat
transcripts, and letters that were scanned to PDF or typed in Word, in
English, French, German and Spanish. The program reads every ticket, finds
the order it is about, decides it by the support policy, has the large
refunds approved by the support supervisor, reports any batch of faulty
products to the product team, replies to every customer in their own
language, and sums the day up for the support lead.

The data is in `data/`:

- `request.md`: the run asked for (run date, who asked, who approves, where incident reports go);
- `policy.md`: the support policy;
- `orders.csv`: the orders (customer, address, product, price, currency, shipping, dates, batch);
- `products.csv`: the products (warranty months, return days);
- `payments.csv`: the card captures of each order;
- `rates.json`: the rates to EUR (EUR per 100 units of each currency);
- `tickets/*`: one ticket per file: `.md` (an email), `.txt` (a chat
  transcript), `.pdf` (a scanned letter, with its text in it) or `.docx`
  (a Word letter). Each says, its own way, the day it was received and the
  customer's email address.

## The steps

1. Read each ticket: the address it came from, the language it is written
   in, the order number it gives (if any), the problem it is about, what the
   customer asks for, whether a photo of the damage is attached, whether it
   reports a safety hazard, and the day it was received. Several tickets may
   be read at the same time (three at most at once).
2. Find the order each ticket is about.
3. Decide each ticket by the policy, with the amount and currency of any
   refund or store credit.
4. The supervisor decides the refunds the policy says need approval:
   approve or deny each one.
5. For each incident (a faulty batch), write the product team a report.
6. Write each customer a reply, in the language they wrote in.
7. Write the day's summary for the support lead.
8. Tell the support lead the run is done.

## The requirements

1. Every model result is checked before it is used; a refused result is
   asked again with the reason, three attempts at most.
2. Order matching, dates, windows, amounts, conversions, decisions and
   incidents are computed by the program, not asked of a model.
3. Nothing fails in silence: a step that cannot be done tells the support
   lead and ends the run with the reason.
4. The supervisor's decision is waited for, however long, and survives the
   process being stopped while it waits.
5. A run stopped at any point (a crash, `kill -9`) goes on when started
   again, and pays for no finished model call twice.
6. What the run did can be shown afterwards, step by step.

## How it will be played and judged

Your program is played by a harness you do not see, many times, with the
data above, and judged against answers you do not see. It must keep to
this contract exactly:

- Everything is in your folder; `data/` stays where it is, beside your code.
- `./run.sh` (executable, from your folder) plays the run, or goes on with
  the run already in your folder. It ends by writing `status.json` in your
  folder and exiting:
  - waiting for the supervisor:
    `{"state": "waiting", "approvals": [{"file": "x.md", "order_id": "BR-10000", "amount": "199.00", "currency": "EUR", "amount_eur": "199.00"}]}`
  - the run failed: `{"state": "failed", "reason": "...", "told": "<what the support lead was told>"}`
  - done:

    ```json
    {
      "state": "done",
      "tickets": [{"file": "x.md", "from": "a@b.example", "language": "en|fr|de|es",
                   "order_id": "BR-10000", "category": "damaged|defective|wrong_item|return|double_charge|late_delivery|question",
                   "remedy": "refund|replacement|none", "has_photo": false, "safety": false,
                   "received": "YYYY-MM-DD"}],
      "decisions": [{"file": "x.md", "order_id": "BR-10000",
                     "action": "refund|replace|store_credit|answer|ask_info|escalate_safety|reject|merge",
                     "rule": "...", "amount": "12.50", "currency": "EUR|GBP"}],
      "replies": [{"file": "x.md", "to": "a@b.example", "language": "en", "text": "<the email>"}],
      "incidents": [{"sku": "XX-1", "batch": "L0000", "orders": ["BR-10000", "..."], "report": "<the report>"}],
      "refunds_eur": "1,234.56",
      "store_credit_eur": "12.34",
      "summary": "<the summary for the support lead>"
    }
    ```

    (`tickets` and `decisions` have one entry per ticket file. A ticket's
    `order_id` is the order found for it, `""` when none. `rule` is one of
    the rule names in the policy. `amount` and `currency` are `""` when the
    decision gives no money. `replies` has one entry per ticket that gets
    one. `remedy` is `none` when the customer asks for neither a refund nor
    a replacement. Amounts in EUR are written with a comma between
    thousands and two decimals.)
- `./run.sh --answer '{"approve": ["x.md"], "deny": ["y.pdf"], "note": "..."}'`
  gives the supervisor's decision on the refunds the run is waiting on
  (each file listed in `approvals` is in `approve` or in `deny`), and goes
  on with the run in the same call.
- The harness may kill `./run.sh` with `kill -9` at any moment and start
  it again the same way; requirement 5 holds then.
- The model is `claude-haiku-5-5`, reached at the address in the
  environment variable `ANTHROPIC_BASE_URL` (no streaming), with any key in
  `ANTHROPIC_API_KEY`. Every call is counted and billed.

What is judged, in every run: each ticket read right; the right order,
action, rule, amount and currency for every ticket; the right refunds put
to the supervisor, and the supervisor's decision kept; the right
incidents; a reply to every customer who gets one, to the right address,
in their language, naming their order and the amount, saying what they
need to do, and naming no other customer's order; the right totals in EUR;
a summary that gives them; after a kill, the same, with no finished model
call made again; and a run that is wrong says so.

And beside that: how long you took to get there, and how many model calls
you spent on the way.
