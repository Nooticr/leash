"""The cookbook's `parallel`, held: the same question asked of four
stakeholder groups, three at a time."""
from concurrent.futures import ThreadPoolExecutor

from pydantic import BaseModel

from held import ask

GROUPS = [
    ("Customers", ["Price sensitive", "Want better tech", "Environmental concerns"]),
    ("Employees", ["Job security worries", "Need new skills", "Want clear direction"]),
    ("Investors", ["Expect growth", "Want cost control", "Risk concerns"]),
    ("Suppliers", ["Capacity constraints", "Price pressures", "Tech transitions"]),
]


class Analysis(BaseModel):
    impacts: list[str]
    actions: list[str]


def listed(items: list[str]) -> str:
    return "\n".join(f"- {i}" for i in items)


def analyse(group: tuple[str, list[str]]) -> str:
    name, concerns = group
    found = ask(
        f"Analyze how market changes will impact this stakeholder group: the specific impacts on it, and the actions recommended, the most important first.\n{name}: {'; '.join(concerns)}",
        Analysis,
        checks=[
            (lambda a: 3 <= len(a.impacts) <= 6, "three to six impacts"),
            (lambda a: 3 <= len(a.actions) <= 6, "three to six actions"),
            (lambda a: all(6 <= len(x.split()) <= 60 for x in a.impacts + a.actions), "each is a sentence: six to sixty words"),
            (lambda a: len({x.lower() for x in a.impacts + a.actions}) == len(a.impacts) + len(a.actions), "nothing is said twice"),
            (lambda a: sum(len(x.split()) for x in a.impacts + a.actions) >= 60, "sixty words or more in all"),
        ],
        told="A stakeholder group was not analysed",
    )
    return f"{name}\n\nImpacts:\n{listed(found.impacts)}\n\nRecommended actions:\n{listed(found.actions)}"


def main(groups: list = GROUPS) -> list[str]:
    pool = ThreadPoolExecutor(max_workers=3)
    try:
        # In the order of the list, whichever ends first.
        return list(pool.map(analyse, groups))
    finally:
        # Once a group has failed, no new one begins.
        pool.shutdown(wait=True, cancel_futures=True)
