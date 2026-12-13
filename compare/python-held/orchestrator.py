"""The cookbook's orchestrator and workers, held: one call plans two or
three approaches, and each is written out with every feature named."""
from pydantic import BaseModel

from held import ask

JOB = "Write a product description for a new eco-friendly water bottle"
AUDIENCE = "environmentally conscious millennials"
FEATURES = ["plastic-free", "insulated", "lifetime warranty"]


class Approach(BaseModel):
    style: str
    guidelines: str


def main(job: str = JOB, audience: str = AUDIENCE, features: list[str] = FEATURES) -> list[dict]:
    approaches = ask(
        f"Break this task down into 2-3 distinct approaches, each a style and the guidelines to write in it. Task: {job}, for {audience}.",
        list[Approach],
        checks=[
            (lambda aa: 2 <= len(aa) <= 3, "two or three approaches"),
            (lambda aa: len({a.style.lower() for a in aa}) == len(aa), "each style once"),
            (lambda aa: all(len(a.style.split()) <= 4 for a in aa), "a style is a word or a few"),
            (lambda aa: all(a.style.lower() != audience.lower() for a in aa), "a style, not the audience"),
            (lambda aa: all(5 <= len(a.guidelines.split()) <= 40 for a in aa), "guidelines a writer can follow: five to forty words"),
            (lambda aa: all(a.guidelines.lower() != job.lower() for a in aa), "guidelines, not the task again"),
        ],
        told="The descriptions were not written",
    )
    pieces = []
    for a in approaches:
        text = ask(
            f"{job}, for {audience}. It names each of these features: {', '.join(features)}. Style: {a.style}. Guidelines: {a.guidelines}",
            checks=[
                (lambda t: len(t.split()) >= 40, "a description, not a line"),
                (lambda t: len(t.split()) <= 300, "at most three hundred words"),
                (lambda t: all(f.lower() in t.lower() for f in features), f"it names every feature: {', '.join(features)}"),
            ],
            told="The descriptions were not written",
        )
        pieces.append({"style": a.style, "text": text})
    return pieces
