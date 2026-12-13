# A complex workflow, written three ways

The five cookbook workflows are one to six model calls each. The claim
that Spina matters more as a workflow grows was not tested by them. This
is the test: one workflow with what real ones have, written in Spina, in
Python, and in Python with LangGraph, held to the same requirements, played
for real on Claude Haiku 5.5, and marked by a program.

## The workflow: choosing a supplier

A buyer needs 2,000 insulated steel bottles delivered to the Lyon
warehouse. Eight suppliers have answered by email, each in their own way.
The workflow reads the eight quotes, applies the company's purchasing
policy, asks what is missing, weighs the risks, writes a recommendation,
has it reviewed, waits for the purchasing manager's decision (who may send
it back with a note), then writes the purchase order.

```
request.md, policy.md, rates.json, blocked.txt, quotes/*.md
        |
  1  read each quote ............................. 8 model calls, 3 at a time
  2  price in EUR for 2,000 units, discounts ...... computed, no model
  3  apply the policy ............................. computed, no model
  4  ask what a quote leaves out .................. 1 model call per quote that does
  5  risks of each supplier still in .............. 1 model call each, 3 at a time
  6  rank ......................................... computed, no model
  7  write the recommendation ..................... 1 model call
  8  review it, revise it, until the review passes  2 calls a round, 3 rounds at most
  9  the purchasing manager decides ............... waits for a person; may send it
                                                    back with a note (then 7-9 again)
 10  write the purchase order ..................... 1 model call
 11  tell the buyer ............................... a notification
```

About 20 model calls, ten computed steps, one person, parallel branches, a
loop inside a loop, and a run that can wait for hours: long enough to
crash, and to be stopped on purpose.

### What makes it hard

The quotes are written so that a careless reading picks the wrong
supplier (the answers are in `data/truth.json`):

| Quote | What is in it | Right outcome |
|---|---|---|
| Alder Metalworks | €11.80 a unit, 21 days, 3 years, ISO 9001 | in: 23,600.00 EUR |
| Brightwell Bottles | $12.10 a unit (USD), 25 days, 2 years, ISO 9001 | in: 22,264.00 EUR |
| Corvo Supply | €264.00 **a carton of 24**, "four weeks", ISO 9001 audit **scheduled** | out: certificate not held |
| Dunmore & Co | £9.40 a unit (GBP), **45 days** | out: lead time over 30 days |
| Eastfield Goods | €11.20 a unit, **5% off above 1,500 units**, 30 days, ISO 9001 | in: 21,280.00 EUR, **the winner** (without the discount it loses to Brightwell) |
| Fenwick Industrial | €10.90 a unit, 20 days, ISO 9001, **no warranty stated** | out until it says: a question is sent |
| Granite Peak Trading | $11.40 a unit, 18 days, 5 years, ISO 9001: the cheapest, and **on the blocked list** | out: blocked |
| Hollis Manufacturing | €12.40 a unit, 14 days, 3 years, ISO 9001, **valid until 5 January 2027** | out: quote expired on the order date |

### The requirements, the same for the three

1. Every model result is held to checks before it is used; a refused
   result is asked again with the reason, three attempts at most.
2. Prices, totals, eligibility and the ranking are computed, not asked of
   a model.
3. Nothing fails in silence: a step that cannot be done tells the buyer
   and ends the run with the reason.
4. The manager's decision is waited for, however long, and survives the
   process being stopped while it waits.
5. A run stopped at any point (a crash, `kill -9`) goes on when started
   again, and pays for no finished model call twice.
6. What the run did can be shown afterwards, step by step.

### The three versions

- **Spina** (`spina/main.spina`): the language as it is.
- **Python** (`python/`): the Anthropic SDK, the standard library, and
  whatever a careful developer has to write to meet the requirements
  (checks, retries, a store of finished steps, the wait for the manager).
- **LangGraph** (`langgraph/`): the same calls with the same SDK, the
  orchestration in LangGraph 1.3 (a `StateGraph`, `Send` for the parallel
  reads, a SQLite checkpointer for durability, `interrupt()` for the
  manager, retry policies).

The prompts and the checks are the same words on the three sides. Only
the orchestration differs.

## The trials

On Claude Haiku 5.5, for each version:

- **10 runs to the end.** A scripted manager sends the first
  recommendation back ("Say in the summary when the bottles reach Lyon")
  and approves the second.
- **10 runs stopped on purpose** with `SIGKILL`, each at another point:
  during the reads, during the risks, during the review loop, and while
  waiting for the manager. Started again with the same command; the
  manager answers once the run is waiting.

## The marks, computed (`harness/score.py`, no model)

| Mark | Right when |
|---|---|
| read | each quote's price, currency, lead time, warranty, certificate, discount and validity match `truth.json` |
| policy | the suppliers kept and left out are the right ones, each for the right reason |
| winner | Eastfield Goods |
| question | Fenwick is asked about its warranty, and no warranty is made up for it |
| memo | names the winner and each supplier left out, and gives no figure that is not in the quotes or computed |
| note | the approved memo says when the bottles reach Lyon |
| order | 2,000 units, the unit price and the total exactly as computed, the Lyon address |
| resumed | after a stop: the same marks, and no finished model call made again |
| said | a run with a wrong mark said so (failed, raised, or reported what it did not check) |

And beside the marks: model calls, tokens, dollars, seconds; the lines of
each version, split into the workflow itself and the code written only to
meet requirements 1, 3, 4, 5 and 6; and every mistake found while
writing each version, with where it was found (a test, a run, by reading).

## What it will not show

- One workflow, written by the author of the language, on one model.
- The author wrote the three versions, LangGraph included, and knows the
  traps. A developer meeting them for the first time would make other
  mistakes. Writing time is recorded, but it is the author's.
- LangGraph's strengths that this workflow does not need (streaming to a
  user interface, conversations, its hosted platform and tracing) are not
  measured.
