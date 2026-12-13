# Calder Bank: lending to small businesses (policy of June 2027)

## 1. What an application needs

Three documents: the application form, the company's bank statements for
March, April and May 2027 (`statement.csv`), and its tax return for 2026.

If a document is missing, or the registration number on the form is not
found at the registry, the applicant is asked for it: one request per
application, all the requests sent together, and their replies waited for.
An applicant who withdraws is decided `withdrawn`. A reply that does not
give what was asked is declined `incomplete`.

## 2. Screening

In this order; the first that applies decides.

1. **Registry.** The company is looked up at the registry by its country
   and registration number. A company whose status is not `active` is
   declined `kyc_failed`.
2. **Age.** A company registered (by the registry's date, whatever the form
   says) less than 24 full months before the run date is declined
   `too_young`.
3. **Purpose.** These purposes are excluded and declined
   `excluded_purpose`: crypto-assets (buying, mining, trading or holding
   them); gambling; weapons; buying land or buildings to sell them on.
   (Buying the premises the company itself works in is not excluded.)
4. **Revenue.** The revenue in the statements over the three months, times
   four, against the turnover in the tax return, both in the statement's
   currency: above 1.6 times the turnover, or below half of it, is declined
   `inconsistent_revenue`.

Only an application that passes all four has its credit report bought.

## 3. Credit report

A credit report costs EUR 25 and is bought once per company.

- A default in the report in 2022 or later is declined `prior_default`.
- The score gives the grade and the yearly rate:

| Score | Grade | Rate |
|---|---|---|
| 750 and above | A | 5.40% |
| 650 to 749 | B | 7.20% |
| 560 to 649 | C | 9.60% |
| below 560 | declined `low_credit_score` | |

## 4. Cash flow

Each transaction of the statements is one of: `revenue` (money in from
customers), `payroll`, `rent`, `supplies` (goods, materials, services and
equipment for the business), `tax`, `loan_repayment`, `financing` (a loan
or credit line paid out to the company), `internal_transfer` (between the
company's own accounts, in or out), `other` (any other running cost:
telephone, insurance, bank fees...).

- **NOCF**, the monthly net operating cash flow: (revenue - payroll - rent -
  supplies - tax - other) / 3, each the sum of its transactions as a
  positive amount. `loan_repayment`, `financing` and `internal_transfer`
  are left out. A statement in another currency than EUR is converted with
  `rates.json` (EUR per 100 units): NOCF in its currency, then converted,
  rounded to the cent (a half up) once, at the end.
- **EDS**, the existing debt service: `monthly_debt_service_eur` in the
  report.
- **P**, the monthly payment of a loan of A euros over n months at the
  yearly rate r: P = A x i / (1 - (1 + i)^-n), with i = r / 12, rounded to
  the cent (a half up).
- **DSCR** = NOCF / (EDS + P), written with two decimals.

A DSCR of 1.25 or more: the amount asked is approved (`approve`).

Otherwise, a counteroffer: the largest whole thousand of euros, not above
the amount asked, for which NOCF >= 1.25 x (EDS + P), at the same rate and
term. If it is at least EUR 10,000 and at least 30% of the amount asked,
the decision is `counteroffer` with that amount; if not, the application is
declined `insufficient_cash_flow`.

## 5. The underwriter

An approval or counteroffer above EUR 250,000, or at grade C, is put to the
underwriter, who approves or declines each. One the underwriter declines is
declined `underwriter_declined`.

## 6. Letters

Every applicant is written a letter, in the language of their application,
to the address on it:

- approved or counteroffered: the amount, the yearly rate, the term and
  the monthly payment (for a counteroffer, that it is less than asked, and
  why);
- declined: that it is declined and why, in plain words (a score is never
  written in a letter);
- withdrawn: that the withdrawal is noted.

## 7. The credit committee

The day's report for the credit committee gives each application's decision,
the total lent (approved and counteroffered amounts), the sum of the
monthly payments, and the bureau fees paid.
