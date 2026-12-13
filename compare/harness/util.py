"""Stands in for the notebooks' `util.py`: the same two functions.
`llm_call` is sent either to a model served on this machine (an
OpenAI-compatible `/v1/chat/completions`, the default), or, with
`COMPARE_MODEL` set to a Claude model, to Anthropic's API as the published
`util.py` does: `client.messages.create` with `max_tokens=4096`, less the
`temperature=0.1` it sets, which the current models refuse. The key is read
from the environment by the client. Nothing else of the published workflows
is changed.
"""
import json
import os
import re
import threading
import urllib.request

URL = os.environ.get("COMPARE_URL", "http://127.0.0.1:18700/v1")
MODEL = os.environ.get("COMPARE_MODEL", "")
MAX_TOKENS = int(os.environ.get("COMPARE_MAX_TOKENS", "4096" if MODEL.startswith("claude-") else "700"))
# How many calls a run may make: the evaluator loop is written `while True`.
BUDGET = int(os.environ.get("COMPARE_CALLS", "12"))

calls = 0
tokens = {"in": 0, "out": 0}
# What the model answered, call by call, and why it stopped ("stop", or
# "length" when it was cut at MAX_TOKENS): kept for whoever reads a run
# afterwards. The workflows do not see it.
answers: list = []
_lock = threading.Lock()


class OutOfCalls(Exception):
    pass


def llm_call(prompt: str, system_prompt: str = "", model: str = "local") -> str:
    global calls
    with _lock:
        calls += 1
        if calls > BUDGET:
            raise OutOfCalls(f"stopped by the harness after {BUDGET} model calls")
    if MODEL.startswith("claude-"):
        text, stopped = _claude(prompt, system_prompt)
    else:
        text, stopped = _served(prompt, system_prompt, model)
    with _lock:
        answers.append({"stopped": stopped, "words": len(text.split()), "text": text[:3000]})
    return text


def _served(prompt: str, system_prompt: str, model: str) -> tuple[str, str]:
    messages = []
    if system_prompt:
        messages.append({"role": "system", "content": system_prompt})
    messages.append({"role": "user", "content": prompt})
    body = json.dumps({"model": model, "messages": messages, "max_tokens": MAX_TOKENS}).encode()
    req = urllib.request.Request(
        URL + "/chat/completions", body, {"content-type": "application/json"}
    )
    with urllib.request.urlopen(req, timeout=900) as r:
        choice = json.load(r)["choices"][0]
    return choice["message"]["content"] or "", choice.get("finish_reason")


_client = None


def _claude(prompt: str, system_prompt: str) -> tuple[str, str]:
    global _client
    import anthropic

    with _lock:
        if _client is None:
            _client = anthropic.Anthropic()
    more = {"system": system_prompt} if system_prompt else {}
    r = _client.messages.create(
        model=MODEL, max_tokens=MAX_TOKENS, messages=[{"role": "user", "content": prompt}], **more
    )
    with _lock:
        tokens["in"] += r.usage.input_tokens
        tokens["out"] += r.usage.output_tokens
    # As the published `util.py` reads it: the text of the answer. (It reads
    # `content[0].text`; with thinking on, the text is not the first block.)
    return "".join(b.text for b in r.content if b.type == "text"), r.stop_reason


def extract_xml(text: str, tag: str) -> str:
    # As published.
    match = re.search(f"<{tag}>(.*?)</{tag}>", text, re.DOTALL)
    return match.group(1) if match else ""
