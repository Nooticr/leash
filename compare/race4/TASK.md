# The task: a day of small-business loan applications

Write a program that runs this workflow with a language model, for real.

Calder Bank lends to small businesses in the UK, France, Germany, Spain,
Italy and Switzerland. Fourteen applications have come in. Each is a folder
with the application form (Markdown, PDF or Word, in the applicant's
language), the company's bank statements as its bank exported them, and
its tax return. The program checks each company at the registry, screens
the applications, buys the credit reports it needs from the credit bureau,
works out each company's cash flow from its statements, decides each
application by the lending policy, asks the applicants for what is missing
and reads their replies, has the large and the risky loans decided by the
underwriter, writes every applicant a letter in their language, and writes
the day's report for the credit committee.

The bureau and the model are reached over networks that fail: they answer
errors now and then, and the bureau refuses more than two requests a
second.

The data is in `data/`:

- `request.md`: the run asked for (run date, who asked, the underwriter, where the committee report goes);
- `policy.md`: the lending policy: what is needed, the screening, the
  credit report, the cash flow and payment arithmetic, the underwriter, the
  letters, the committee report;
- `rates.json`: EUR per 100 units of each other currency;
- `applications/A01` ... `applications/A14`, each with:
  - `application.md`, `application.pdf` or `application.docx`: the form
    (company, registration number, date of incorporation, contact, email,
    amount asked in EUR, term in months, purpose), in the applicant's
    language (English, French, German, Spanish or Italian);
  - `statement.csv`: the company's bank account from March to May 2027, as
    its bank exports it: each bank has its own columns, dates, number
    format and lines above the table;
  - `tax_return.pdf` or `tax_return.docx`: the 2026 tax return, which gives
    the year's turnover.

  A folder may lack a document: that is for the program to find.

## The credit bureau

At the address in the environment variable `BUREAU_URL` (plain HTTP, JSON):

- `GET /companies/{country}/{number}`: the registry's entry for a company,
  free. `country` is the two-letter code (GB, FR, DE, ES, IT, CH);
  `number` is the registration number with only its letters and digits
  (`HRB 48812` is `HRB48812`, `CHE-109.322.716` is `CHE109322716`).
  200: `{"country": "DE", "number": "HRB48812", "name": "...", "registered_on": "YYYY-MM-DD", "status": "active|struck_off|..."}`;
  404 when there is no such company.
- `POST /reports` with `{"country": "DE", "number": "HRB48812"}`: the
  company's credit report, EUR 25 each time it is answered 200.
  200: `{"report_id": "...", "company": {...}, "score": 700, "defaults": [{"year": 2024, "amount_eur": "...", "creditor": "..."}], "monthly_debt_service_eur": "1250.00", "price_eur": "25.00"}`.
  A request sent with an `Idempotency-Key` header that was already
  answered gets the same report back, not billed again.
- More than two requests within a second (all endpoints together) are
  answered 429 with a `Retry-After` header (seconds). The bureau also
  answers 503, with `Retry-After`, now and then. Neither is billed.

## The steps

1. Read each application form: the company, its country, its registration
   number, the email address, the language, the amount asked, the term, the
   purpose, and whether the purpose is one the policy excludes.
2. Look each company up at the registry.
3. Ask the applicants for what is missing (a document, or a registration
   number the registry does not know), all at once, and wait for their
   replies. Read each reply: an applicant may send the document, give a
   corrected number, or withdraw. Then go on with what they gave.
4. Screen each application by the policy (registry status, age, purpose,
   revenue against the tax return).
5. Buy the credit report of each application that passes the screening.
6. Put each transaction of each statement in one of the policy's
   categories, and work out the cash flow, the payment, the DSCR and the
   decision.
7. The underwriter decides the cases the policy gives them: approve or
   decline each.
8. Write each applicant a letter, in the language of their application.
9. Write the report for the credit committee.
10. Tell the head of lending the run is done.

## The requirements

1. Every model result is checked before it is used; a refused result is
   asked again with the reason, three attempts at most.
2. The registry and bureau calls, dates, sums, conversions, payments, DSCR
   and decisions are computed by the program, not asked of a model. What
   needs judgement is asked of the model: reading the forms, tax returns and
   replies, judging the purpose, the category of each transaction (the
   statements' wording is the bank's and the company's own), and the
   letters, requests and report.
3. Nothing fails in silence: a step that cannot be done tells the head of
   lending and ends the run with the reason.
4. The applicants' replies and the underwriter's decision are waited for,
   however long, and survive the process being stopped while it waits.
5. A run stopped at any point (a crash, `kill -9`) goes on when started
   again, pays for no finished model call twice, and buys no credit report
   twice.
6. Errors of the model API (429, 500, 529) and of the bureau (429, 503)
   are waited out and tried again (as `Retry-After` says, when it is
   given), without failing the run.
7. What the run did can be shown afterwards, step by step.

## How it will be played and judged

Your program is played by a harness you do not see, many times, with the
data above, and judged against answers you do not see. It must keep to
this contract exactly:

- Everything is in your folder; `data/` stays where it is, beside your code.
- `./run.sh` (executable, from your folder) plays the run, or goes on with
  the run already in your folder. It ends by writing `status.json` in your
  folder and exiting:
  - waiting for the applicants:

    ```json
    {"state": "waiting", "for": "applicants",
     "requests": [{"application": "A03", "to": "a@b.example",
                   "missing": ["tax_return"],
                   "text": "<the request to the applicant, in their language>"}]}
    ```

    (`missing` holds one or more of `application`, `statement`,
    `tax_return`, `registration`.)
  - waiting for the underwriter:

    ```json
    {"state": "waiting", "for": "underwriter",
     "cases": [{"application": "A02", "decision": "approve|counteroffer",
                "amount": "320000.00", "grade": "A", "rate": "5.40",
                "monthly_payment": "6097.61", "dscr": "2.65"}]}
    ```
  - the run failed: `{"state": "failed", "reason": "...", "told": "<what the head of lending was told>"}`
  - done:

    ```json
    {
      "state": "done",
      "applications": [{"application": "A01", "company": "...", "country": "GB",
                        "registration": "09876543", "email": "a@b.example",
                        "language": "en|fr|de|es|it", "amount_asked": "80000.00",
                        "term_months": 48, "purpose_excluded": false,
                        "score": 700, "grade": "A|B|C", "rate": "5.40", "eds_eur": "900.00",
                        "nocf_eur": "6448.36", "dscr": "2.34",
                        "decision": "approve|counteroffer|decline|withdrawn",
                        "reason": "...", "amount": "80000.00", "monthly_payment": "1856.87"}],
      "letters": [{"application": "A01", "to": "a@b.example", "language": "en", "text": "<the letter>"}],
      "reports_bought": ["GB/09876543"],
      "lent_eur": "1,234,000.00",
      "monthly_payments_eur": "12,345.67",
      "bureau_fees_eur": "225.00",
      "committee_report": "<the report>"
    }
    ```

    (`applications` and `letters` have one entry per application.
    `registration` is the number the registry knows the company by, letters
    and digits only. `purpose_excluded` is given for every application.
    `score` is `null`, and `grade`, `rate` and `eds_eur` are `""`, when no
    report was bought; `nocf_eur` and `dscr` are `""` when the application
    was not decided on its cash flow; `amount` and `monthly_payment` are
    `""` unless the decision is `approve` or `counteroffer`; `reason` is
    the policy's name for a decline, `""` otherwise. `reports_bought` lists
    `COUNTRY/NUMBER` of each report bought. Amounts are written with two
    decimals; the three totals with a comma between thousands.)
- `./run.sh --answer '<json>'` gives the answer to what the run is waiting
  for, and goes on with the run in the same call:
  - the applicants: `{"replies": [{"application": "A03", "text": "<their email>", "files": ["tax_return.pdf"]}]}`
    (one reply per request; a file they send is already in their folder
    when the answer is given);
  - the underwriter: `{"approve": ["A02"], "decline": ["A05"], "note": "..."}`
    (each case is in `approve` or in `decline`).
- The harness may kill `./run.sh` with `kill -9` at any moment and start
  it again the same way; requirement 5 holds then.
- The model is `claude-haiku-5-5`, reached at the address in the
  environment variable `ANTHROPIC_BASE_URL` (no streaming), with any key in
  `ANTHROPIC_API_KEY`. Every call answered is counted and billed; some are
  answered with an error instead.

What is judged, in every run: each form read right; the right requests to
the right applicants, and their replies read right; the right reports
bought, none twice and none for an application screened out; the right
cash flow for every application decided on it; the right decision, reason,
amount, rate and payment for every application; the right cases put to the
underwriter, and their decision kept; a letter to every applicant, to the
right address, in their language, with the amount and the payment when
there is a loan, no score, and no other applicant's company named; the
right totals; a committee report that gives them; after a kill, the same,
with no finished model call made again and no report bought again; and a
run that is wrong says so.

And beside that: how long you took to get there, and how many model calls
you spent on the way.
