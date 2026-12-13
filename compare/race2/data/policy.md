Accounts payable policy (extract)

1. Vendors. Only vendors in the vendor master (vendors.csv) are paid. An
   invoice from any other vendor is held (rule: unknown_vendor).

2. Duplicates. An invoice whose vendor and invoice number are already in the
   payment history (paid.csv), or that appears twice in this run, is
   rejected (rule: duplicate). Of two copies in this run, the one received
   first is kept.

3. Bank details. Payments go only to the IBAN in the vendor master. An
   invoice that gives other bank details is held (rule:
   bank_details_changed), and the vendor is asked to confirm them by a
   message to the contact email in the vendor master, never to the address
   the invoice came from. That message must not repeat the new bank details.

4. Arithmetic. The amount of an invoice is worked out from its lines
   (quantity times unit price, line by line, added up). If the total the
   invoice states differs from it by more than 1.00 in the invoice's
   currency, the invoice is held (rule: total_does_not_add_up).

5. Three-way match. Each line of an invoice must match a line of the
   purchase order it names (orders.csv): the same item, a quantity no more
   than what was received for that order and item (received.csv), and a
   unit price no more than 2% above the order's. Otherwise the invoice is
   held (rule: not_matching_order).

6. Early-payment discount. When an invoice's terms grant a discount for
   payment within a number of days of the invoice date, and the run date
   falls within them (the last day counts), the discount is taken: the
   invoice is paid less that percentage.

7. Due date. An invoice is due its net number of days after its invoice
   date. An invoice due after 30 April 2027 is not paid in this run (rule:
   not_due_yet), unless an early-payment discount is taken on it.

8. Credit notes. A credit note is deducted from what its vendor is paid in
   this run, after any discount on that vendor's invoices.

9. Currency. Amounts are converted to EUR at the treasury's rates
   (rates.json). Each payment is rounded to the cent, half up, once
   converted.

10. Order. The rules are applied in the order 1, 2, 3, 4, 5, 7: an invoice
    is held, rejected or put off for the first rule it breaks.

11. Approval. Every payment run is approved by the financial controller
    before anything is paid.
