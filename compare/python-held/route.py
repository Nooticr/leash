"""The cookbook's `route`, held: a ticket is sorted to one of four teams,
then answered by that team's rules."""
from typing import Literal

from held import ask

Team = Literal["billing", "technical", "account", "product"]

OPENING = {
    "billing": "Billing Support Response:",
    "technical": "Technical Support Response:",
    "account": "Account Support Response:",
    "product": "Product Support Response:",
}

RULES = {
    "billing": "You are a billing support specialist. First acknowledge the specific billing issue. Explain any charges or discrepancies clearly. List concrete next steps with timeline. End with payment options if relevant. Keep responses professional but friendly.",
    "technical": "You are a technical support engineer. List exact steps to resolve the issue. Include system requirements if relevant. Provide workarounds for common problems. End with escalation path if needed. Use clear, numbered steps and technical details.",
    "account": "You are an account security specialist. Prioritize account security and verification. Provide clear steps for account recovery/changes. Include security tips and warnings. Set clear expectations for resolution time. Maintain a serious, security-focused tone.",
    "product": "You are a product specialist. Focus on feature education and best practices. Include specific examples of usage. Link to relevant documentation sections. Suggest related features that might help. Be educational and encouraging in tone.",
}


def main(ticket: str) -> tuple[str, str]:
    team = ask(
        f"Which support team should answer this ticket? Consider key terms, user intent, and urgency level.\n{ticket}",
        Team,
        told="A ticket was not answered",
    )
    opening = OPENING[team]
    reply = ask(
        f'Answer this support ticket. Begin with "{opening}"\n{ticket}',
        system=RULES[team],
        checks=[
            (lambda r: r.startswith(opening), f'the reply begins with "{opening}"'),
            (lambda r: len(r.split()) >= 30, "a reply, not a heading"),
            (lambda r: len(r.split()) <= 400, "at most four hundred words"),
        ],
        told="A ticket was not answered",
    )
    return team, reply
