"""Stands in for the notebooks' `util.py`: the same two functions, with
`llm_call` sent to a model served on this machine (an OpenAI-compatible
`/v1/chat/completions`) instead of Anthropic's API. Nothing else of the
published workflows is changed.
"""
import json
import os
import re
import threading
import urllib.request

URL = os.environ.get("COMPARE_URL", "http://127.0.0.1:18700/v1")
MAX_TOKENS = int(os.environ.get("COMPARE_MAX_TOKENS", "700"))
# How many calls a run may make: the evaluator loop is written `while True`.
BUDGET = int(os.environ.get("COMPARE_CALLS", "12"))

calls = 0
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
    text = choice["message"]["content"] or ""
    with _lock:
        answers.append({"stopped": choice.get("finish_reason"), "words": len(text.split()), "text": text[:3000]})
    return text


def extract_xml(text: str, tag: str) -> str:
    # As published.
    match = re.search(f"<{tag}>(.*?)</{tag}>", text, re.DOTALL)
    return match.group(1) if match else ""
