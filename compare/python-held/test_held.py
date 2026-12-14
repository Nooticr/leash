"""The tests of the held Leash programs, for the Python: no model is asked,
each answer is written here.

    python3 -m pytest compare/python-held
"""
import json

import pytest

import chain
import evaluator
import held
import orchestrator
import parallel
import route


@pytest.fixture
def model(monkeypatch):
    """Answers in turn with what the test wrote; the last one is repeated."""
    asked = []

    def script(*answers):
        left = [a if isinstance(a, str) else json.dumps(a) for a in answers]

        def llm_call(prompt, system_prompt=""):
            asked.append(prompt)
            return left.pop(0) if len(left) > 1 else left[0]

        monkeypatch.setattr(held.util, "llm_call", llm_call)
        return asked

    return script


def test_figures_are_read_by_a_model_and_sorted_here(model):
    asked = model(
        [{"name": "churn", "value": 6, "unit": "percent"}, {"name": "satisfaction", "value": 92, "unit": "points"}],
        [{"name": "churn", "value": 5, "unit": "percent"}, {"name": "satisfaction", "value": 92, "unit": "points"}, {"name": "seat", "value": 43, "unit": "dollars"}],
    )
    result = chain.main("Churn fell to 5%. Satisfaction is at 92 points. A seat costs $43.")
    assert result == "| Metric | Value |\n|:--|--:|\n| satisfaction | 92% |\n| seat | $43 |\n| churn | 5% |"
    assert "every value is a number the report gives" in asked[1]


def test_each_group_gets_impacts_and_actions(model):
    asked = model(
        {"impacts": ["Prices will rise."], "actions": ["Hold prices."]},
        {
            "impacts": [
                "Prices rise with costs, and the price sensitive among them look elsewhere first.",
                "Newer technology reaches them later than it reaches the customers of larger rivals.",
                "Those who care for the environment ask where each part comes from, and want an answer.",
            ],
            "actions": [
                "Hold the entry price for a year, and say so in public before anyone asks.",
                "Offer a cheaper plan with fewer features, so that nobody has to leave to pay less.",
                "Publish where each part is made, on the page where the product is sold.",
            ],
        },
    )
    result = parallel.main([("Customers", ["Price sensitive"])])
    assert len(result) == 1
    assert result[0].startswith("Customers\n\nImpacts:\n- Prices rise")
    assert "three to six impacts" in asked[1]


def test_a_ticket_is_sorted_then_answered_by_its_teams_rules(model):
    asked = model(
        '"billing"',
        "Thanks for writing in, we will look into the charge.",
        "Billing Support Response: I am sorry about the unexpected charge of $49.99. You are on the $29.99 plan, so the difference of $20 is refunded within five working days. Nothing more is needed from you, and you can reply here if the refund has not arrived by then.",
    )
    team, reply = route.main("Subject: Unexpected charge on my card. I was charged $49.99 but I am on the $29.99 plan.")
    assert team == "billing" and reply.startswith("Billing Support Response:")
    assert "the reply begins with" in asked[2]


GOOD = "class Stack:\n    def __init__(self):\n        self.items = []\n        self.mins = []\n\n    def push(self, x):\n        self.items.append(x)\n        self.mins.append(x if not self.mins else min(x, self.mins[-1]))\n\n    def pop(self):\n        self.mins.pop()\n        return self.items.pop()\n\n    def getMin(self):\n        return self.mins[-1]"
SLOW = "class Stack:\n    def __init__(self):\n        self.items = []\n\n    def push(self, x):\n        self.items.append(x)\n\n    def pop(self):\n        return self.items.pop()\n\n    def getMin(self):\n        return min(self.items)"


def test_code_that_fails_its_tests_is_written_again(model, tmp_path):
    asked = model("class Stack: pass", SLOW, GOOD)
    assert evaluator.main(folder=str(tmp_path)) == GOOD
    assert "a whole class, not a line" in asked[1]
    assert "The tests said: FAILED" in asked[2]


def test_a_stack_that_never_passes_ends_the_run(model, tmp_path, capsys):
    model(SLOW)
    with pytest.raises(held.Failed):
        evaluator.main(folder=str(tmp_path))
    assert "[to owner] No stack was written" in capsys.readouterr().err


def test_two_approaches_are_planned_and_each_is_written(model):
    asked = model(
        [{"style": "formal", "guidelines": "Precise and technical."}],
        [
            {"style": "formal", "guidelines": "Write a precise version that gives the specifications."},
            {"style": "friendly", "guidelines": "Write an engaging version that speaks to the reader."},
        ],
        "This bottle is insulated: a double wall of steel keeps a drink cold for a day and hot for half of one. It is made without plastic, it is washed like any cup, and it is guaranteed for as long as you keep it, which is the idea.",
    )
    result = orchestrator.main(features=["insulated"])
    assert [p["style"] for p in result] == ["formal", "friendly"]
    assert "two or three approaches" in asked[1]
