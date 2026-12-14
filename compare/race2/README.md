# Race 2: a supplier payment run nobody had seen

Three agents wrote one workflow each from the same spec (`TASK.md`):
Leash, plain Python and LangGraph. The workflow reads 11 supplier documents
(invoices and credit notes, in four currencies, with dates written five
different ways), applies an 11-rule accounts payable policy, writes to the
vendors, writes a memo for the controller and has it reviewed. It then waits
for the controller, answers their note, lists the payments and tells the
person who asked. No side had seen the task, the data or the hidden truth
(`harness/truth.json`) before. Every model call is `claude-haiku-5-5`, through
the same relay.

Each program was played 20 times: 10 runs to the end and 10 runs killed
partway and started again (`harness/batch.py`, `harness/judge.py`).
`harness/score.py` scores each run. The runs are in `runs/`.

## Score

| Side | All right | Ended done | Controller's note right | Resumed after a kill | $ a run |
|---|---|---|---|---|---|
| Leash, as its agent left it | 0/20 | 20/20 | 0/20 | 10/10 | 0.014 |
| Python | **10/20** | 10/20 | 10/20 | 10/10 | 0.011 |
| LangGraph | 1/20 | 19/20 | 1/20 | 10/10 | 0.012 |
| Leash, with race 1's fix (`leash-code/`) | **20/20** | 20/20 | 20/20 | 10/10 | 0.017 |

- **Leash**: every document read, every decision, message and payment and the
  memo were right in 20/20. The one miss was the controller's note. It asks
  what the run would cost without early-payment discounts (4,988.52 EUR).
  The memo's own check refuses any figure the facts don't give, so the model
  could never write the answer.
- **Python**: half its runs worked out the note and were right everywhere.
  The other half failed, and each said so (no wrong run ended "done").
- **LangGraph**: ended "done" 19 times, but it mostly answered 4,988.51: the
  model's mental arithmetic, one cent off.
- **Leash with race 1's fix**: `run_python` on the memo task, plus a numbers
  check that accepts what the code worked out (`worked_out`). That is 6
  changed lines. 20/20.

**Who won.** As the three agents wrote them, Python: 10/20 against 1/20 and
0/20. With the change race 1 already made (the program asks the code for any
figure it does not have), Leash is the only side at 20/20.

Writing the programs cost: Leash 1063 s, 78 calls, $0.057. Python 538 s,
47 calls, $0.021. LangGraph 893 s, 85 calls, $0.058. Judging all 80 runs cost
$1.06.

## After the race: what the language now does itself

The Leash agent wrote about 140 lines of helpers by hand: reading amounts
written "1 060,00", digit checks, zero padding, thousands grouping, a
calendar (days since an epoch and back), month names, CSV rows, a JSON
escaper and five JSON writers. All of that is now part of the language:
`.to_cents`, `.to_money`, `.is_digits`, `.is_decimal(2)`, `.without(" ,.")`,
`.to_date`, `.add_days`, `days_between`, `csv_rows`, `json_at`, `labelled`,
`.sum_by`, `.find`, `.div_round`, records written with `.to_json`, records
read with `OrderLine.from_csv(...)`, `.currencies`, files read with
`read(...)` (PDF and Word included), IBANs checked with `.is_iban` and
`.to_iban`, Rust's iterator methods (`.enumerate`, `.partition`,
`.group_by`, ...), record field shorthand (`{ rule, detail }`) and `///`
field comments that are told to the model in place of a list in the prompt.

`leash-lib/` is the agent's program with those helpers replaced by the
language's own, and nothing else changed:

| | Lines |
|---|---|
| `leash/main.leash`, as the agent wrote it | 564 |
| `leash-lib/main.leash` | 413 (27.3k characters, from 34.1k) |

On the same engine both play the same way (`runs/leash-new.jsonl`,
`runs/leash-lib.jsonl`). The original was played 5 times to the end. The
shortened versions were played 20 times to the end, at 469, 438, 412 lines
and the present version (`runs/leash-doc.jsonl`, $0.016 a run).
All 25 runs ended done with every mark right except the note, but one: in a
438-line run the model read "Terms: 2% 10 days" as no discount, and the
program's checks let that through.

Every model task is also now offered `calc` by default, but that does not
fix the note on its own. The program's memo check still refuses any
figure the facts don't give, so it needs race 1's `worked_out` change.
