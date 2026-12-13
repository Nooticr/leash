"""Has a model that has never seen the programs read one version of the
five held workflows and answer the questions of `questions.json`, from the
files alone. Its answers are printed for a person to mark against the key:
nothing here marks them.

    python3 compare/harness/readers.py python  claude-haiku-5-5 3 answers.jsonl
    python3 compare/harness/readers.py spina   claude-haiku-5-5 3 answers.jsonl
    python3 compare/harness/readers.py unsaid  claude-haiku-5-5 3 answers.jsonl

`python`: compare/python-held, its helper and its tests included. `spina`:
the five programs of compare/spina, tests included. `unsaid`: the same,
each followed by what `spina explain --unsaid yes` prints for it.
"""
import json
import os
import subprocess
import sys

import anthropic

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
FIVE = ["chain", "parallel", "route", "evaluator", "orchestrator"]


def files(arm: str) -> str:
    out = []
    if arm == "python":
        folder = os.path.join(HERE, "..", "python-held")
        for name in ["held.py", *[w + ".py" for w in FIVE], "test_held.py"]:
            out.append(f"=== {name} ===\n" + open(os.path.join(folder, name)).read())
    else:
        for w in FIVE:
            folder = os.path.join(HERE, "..", "spina", w)
            out.append(f"=== {w}/main.spina ===\n" + open(os.path.join(folder, "main.spina")).read())
            if arm == "unsaid":
                spina = os.path.join(ROOT, "target", "release", "spina")
                said = subprocess.run([spina, "explain", folder, "--unsaid", "yes"], capture_output=True, text=True).stdout
                out.append(f"=== what `spina explain {w} --unsaid yes` prints ===\n" + said)
    return "\n\n".join(out)


def main(arm: str, model: str, n: int, out: str) -> None:
    with open(os.path.join(HERE, "questions.json")) as f:
        questions = json.load(f)
    asked = "\n".join(f"{i + 1}. {q['q']}" for i, q in enumerate(questions))
    prompt = (
        "Here are the source files of five small programs that ask a language model to do things and check what it answers. "
        "You have nothing but these files: no documentation, and nothing can be run.\n\n"
        f"{files(arm)}\n\n"
        "Answer each question below in one or two sentences, from what the files say. "
        "Where the files do not say and you are inferring or guessing, end that answer with the word (guess). "
        "Number your answers as the questions are numbered.\n\n" + asked
    )
    client = anthropic.Anthropic()
    for i in range(n):
        r = client.messages.create(model=model, max_tokens=4096, messages=[{"role": "user", "content": prompt}])
        text = "".join(b.text for b in r.content if b.type == "text")
        with open(out, "a") as f:
            f.write(json.dumps({"arm": arm, "model": model, "reader": i + 1, "answers": text,
                                "tokens_in": r.usage.input_tokens, "tokens_out": r.usage.output_tokens}) + "\n")
        print(arm, i + 1, "answered", flush=True)


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2], int(sys.argv[3]), sys.argv[4])
