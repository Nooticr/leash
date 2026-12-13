# The task: a supplier payment run

Write a program that runs this workflow with a language model, for real.

The accounts payable team of a warehouse pays its suppliers once a month.
The invoices of the month have come in by email, each written its own way,
in several languages and currencies. The program reads every document,
applies the company's payment policy, writes to the vendors whose invoice
cannot be paid as it stands, writes the payment run up for the financial
controller and has it reviewed, waits for the controller's decision, then
lists the payments to make.

The data is in `data/`:

- `request.md`: the payment run asked for (run date, who asked, who approves);
- `policy.md`: the accounts payable policy;
- `rates.json`: the treasury's exchange rates (EUR per 100 units of each currency);
- `vendors.csv`: the vendor master (name, IBAN, contact email);
- `orders.csv`: the purchase order lines;
- `received.csv`: what was received, by order and item;
- `paid.csv`: the invoices already paid;
- `invoices/*.md`: one email per document (an invoice or a credit note), each
  with the address it came from and the day it was received.

## The steps

1. Read each document: its vendor, whether it is an invoice or a credit
   note, its number, date, currency, the purchase order it names, its lines
   (item, quantity, unit price), the total it states, its payment terms
   (early-payment discount and its days, net days), any bank details it
   gives, the address it came from and the day it was received. Several
   documents may be read at the same time (three at most at once).
2. Apply the policy to each invoice: pay it, hold it, reject it, or leave
   it for a later run, and for each one not paid, the rule it breaks.
3. Work out what each vendor is paid, in EUR, at the rates given.
4. For each invoice held because its bank details changed, its total does
   not add up, or it does not match its order, write the vendor an email
   (to the contact in the vendor master) saying what is needed.
5. Write the payment run up for the controller: what is paid to whom, the
   total, and each invoice not paid and why.
6. Have it reviewed; revise it until the review passes (three rounds at most).
7. The controller decides: approve it, or send it back with a note that the
   next write-up must answer (then 5 to 7 again; three decisions at most).
8. List the payments to make.
9. Tell the person who asked for the run that it is done.

## The requirements

1. Every model result is checked before it is used; a refused result is
   asked again with the reason, three attempts at most.
2. Amounts, conversions, discounts, due dates, matching and every decision
   are computed by the program, not asked of a model.
3. Nothing fails in silence: a step that cannot be done tells the person
   who asked and ends the run with the reason.
4. The controller's decision is waited for, however long, and survives the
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
  - waiting for the controller: `{"state": "waiting", "memo": "<the write-up shown to the controller>"}`
  - the run failed: `{"state": "failed", "reason": "...", "told": "<what the person who asked was told>"}`
  - done:

    ```json
    {
      "state": "done",
      "documents": [{"file": "x.md", "vendor": "...", "kind": "invoice|credit_note",
                     "number": "...", "date": "YYYY-MM-DD", "currency": "EUR|USD|GBP|CHF",
                     "po": "PO-1234", "lines": [{"item": "AB-1", "qty": 10, "unit_price": "1.50"}],
                     "stated_total": "15.00", "discount_percent": 0, "discount_days": 0,
                     "net_days": 30, "iban": "", "from": "a@b.example",
                     "received": "YYYY-MM-DD"}],
      "decisions": [{"file": "x.md", "vendor": "...", "number": "...",
                     "action": "pay|hold|reject|later",
                     "rule": "|unknown_vendor|duplicate|bank_details_changed|total_does_not_add_up|not_matching_order|not_due_yet"}],
      "messages": [{"vendor": "...", "to": "<email>", "text": "<the email>"}],
      "payments": [{"vendor": "...", "iban": "...", "amount_eur": "1,234.56", "documents": ["<number>", "..."]}],
      "total_eur": "12,345.67",
      "memo": "<the write-up the controller approved>"
    }
    ```

    (`decisions` has one entry per invoice, none for a credit note; `rule`
    is `""` for an invoice paid. A credit note's amount goes in
    `stated_total`, as a positive number. `iban` is `""` when the document
    gives no bank details, and a document with no PO, terms or lines gives
    `""`, `0` or `[]`. Amounts in EUR are written with a comma between
    thousands and two decimals.)
- `./run.sh --answer '{"ok": false, "note": "..."}'` gives the controller's
  answer to the write-up the run is waiting on, and goes on with the run in
  the same call (`{"ok": true, "note": ""}` approves).
- The harness may kill `./run.sh` with `kill -9` at any moment and start
  it again the same way; requirement 5 holds then.
- The model is `claude-haiku-5-5`, reached at the address in the
  environment variable `ANTHROPIC_BASE_URL` (no streaming), with any key in
  `ANTHROPIC_API_KEY`. Every call is counted and billed.

What is judged, in every run: each document read right; the right action
and rule for every invoice; an email to each vendor that needs one, to the
right address, with what is needed and nothing made up or given away; the
right payments, to the right accounts, for the right amounts, and the right
total; a write-up that names every payment and every invoice not paid and
answers the controller's note; after a kill, the same, with no finished
model call made again; and a run that is wrong says so.

And beside that: how long you took to get there, and how many model calls
you spent on the way.
