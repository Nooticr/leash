"""The cookbook's `chain`, held: a model reads the figures out of the
report; converting, sorting and laying out the table are computed."""
import re
from typing import Literal

from pydantic import BaseModel

from held import ask

REPORT = "Q3 Performance Summary:\nOur customer satisfaction score rose to 92 points this quarter.\nRevenue grew by 45% compared to last year.\nMarket share is now at 23% in our primary market.\nCustomer churn decreased to 5% from 8%.\nNew user acquisition cost is $43 per user.\nProduct adoption rate increased to 78%.\nEmployee satisfaction is at 87 points.\nOperating margin improved to 34%."


class Metric(BaseModel):
    name: str
    value: int
    unit: Literal["percent", "points", "dollars"]


def shown(m: Metric) -> str:
    return f"${m.value}" if m.unit == "dollars" else f"{m.value}%"


def numbers(text: str) -> list[str]:
    return re.sub(r"[%$.,\n]", " ", text).split(" ")


def main(report: str = REPORT) -> str:
    low = report.lower()
    metrics = ask(
        f"List every metric this report gives a current value for: its name, its value as a whole number, and its unit.\n{report}",
        list[Metric],
        checks=[
            (lambda ms: len(ms) >= 2, "more than one metric"),
            (lambda ms: all(str(m.value) in numbers(report) for m in ms), "every value is a number the report gives, as it gives it"),
            (lambda ms: all(1 <= len(m.name.split()) <= 6 for m in ms), "a metric's name is one to six words"),
            (lambda ms: len({m.name.lower() for m in ms}) == len(ms), "each metric once"),
            (lambda ms: all(any(len(w) > 3 and w in low for w in m.name.lower().split(" ")) for m in ms), "every metric is named with a word of the report"),
        ],
        told="The report was not read",
    )
    rows = [f"| {m.name} | {shown(m)} |" for m in sorted(metrics, key=lambda m: -m.value)]
    return "| Metric | Value |\n|:--|--:|\n" + "\n".join(rows)
