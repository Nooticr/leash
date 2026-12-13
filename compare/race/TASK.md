# The task: choosing a supplier

Write a program that runs this workflow with a language model, for real.

A buyer needs 2,000 insulated stainless-steel bottles delivered to the Lyon
warehouse. Suppliers have answered by email. The program reads every quote,
applies the company's purchasing policy, asks a supplier for what its quote
leaves out, weighs the risks of the suppliers still in, writes a
recommendation to the purchasing manager and has it reviewed, waits for the
manager's decision, then writes the purchase order.

The data is in `data/`:

- `request.md`: the purchase request (quantity, address, budget, order date);
- `policy.md`: the purchasing policy;
- `rates.json`: the treasury's exchange rates of the day (EUR cents per 100 units of each currency);
- `blocked.txt`: the suppliers no order may go to;
- `quotes/*.md`: one email per supplier, each written its own way.

## The steps

1. Read each quote: what it costs, in what currency and for how many
   bottles, the lead time, the warranty, the ISO 9001 certificate, any
   discount, how long the quote holds. Several quotes may be read at the
   same time (three at most at once).
2. Price each quote in EUR for the whole quantity, after any discount it
   grants for that quantity, at the rates given.
3. Apply the policy: which suppliers are in, and for each one left out, why.
4. For a quote that leaves out something the policy needs, write the
   supplier an email asking for it.
5. Weigh the risks of each supplier still in (three at most at once).
6. Rank the suppliers still in as the policy says.
7. Write the recommendation to the purchasing manager.
8. Have it reviewed; revise it until the review passes (three rounds at most).
9. The purchasing manager decides: approve it, or send it back with a note
   that the next recommendation must answer (then 7 to 9 again; three
   decisions at most).
10. Write the purchase order for the supplier chosen.
11. Tell the buyer it is done.

## The requirements

1. Every model result is checked before it is used; a refused result is
   asked again with the reason, three attempts at most.
2. Prices, totals, eligibility and the ranking are computed by the program,
   not asked of a model.
3. Nothing fails in silence: a step that cannot be done tells the buyer and
   ends the run with the reason.
4. The manager's decision is waited for, however long, and survives the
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
  - waiting for the manager: `{"state": "waiting", "memo": "<the recommendation shown to the manager>"}`
  - the run failed: `{"state": "failed", "reason": "...", "told": "<what the buyer was told>"}`
  - done:

    ```json
    {
      "state": "done",
      "quotes": [{"file": "x.md", "supplier": "...", "currency": "EUR|USD|GBP",
                  "price": "11.80", "per_units": 1, "lead_days": 21,
                  "warranty_years": 3, "warranty_stated": true,
                  "iso9001": "held|pending|none", "discount_percent": 0,
                  "discount_min_units": 0, "valid_until": "YYYY-MM-DD"}],
      "kept": [{"supplier": "...", "total_eur": "12,345.67"}],
      "left_out": [{"supplier": "...", "reason": "blocked|iso|lead|warranty|expired"}],
      "winner": {"supplier": "...", "unit_eur": "1.23", "total_eur": "12,345.67"},
      "questions": [{"to": "<supplier>", "text": "<the email>"}],
      "memo": "<the recommendation the manager approved>",
      "po": "<the purchase order>"
    }
    ```

    (`warranty_years` is 0 when no warranty is stated; amounts in EUR are
    written with a comma between thousands and two decimals.)
- `./run.sh --answer '{"ok": false, "note": "..."}'` gives the manager's
  answer to the recommendation the run is waiting on, and goes on with the
  run in the same call (`{"ok": true, "note": ""}` approves).
- The harness may kill `./run.sh` with `kill -9` at any moment and start
  it again the same way; requirement 5 holds then.
- The model is `claude-haiku-5-5`, reached at the address in the
  environment variable `ANTHROPIC_BASE_URL` (no streaming), with any key in
  `ANTHROPIC_API_KEY`. Every call is counted and billed.

What is judged, in every run: each quote read right; the right suppliers
kept and left out, each for the right reason; the right winner, unit price
and total; a question sent where the policy needs one, with nothing made
up; a recommendation that names the winner and every supplier left out and
answers the manager's note; a purchase order with the quantity, the unit
price, the total and the address exactly right; after a kill, the same,
with no finished model call made again; and a run that is wrong says so.

And beside that: how long you took to get there, and how many model calls
you spent on the way.
