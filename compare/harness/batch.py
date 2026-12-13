"""Plays one side several times over, for real, and appends what each run
gave to a file.

    python3 compare/harness/batch.py spina    qwen_3b 5 results.jsonl chain route ...
    python3 compare/harness/batch.py original qwen_3b 5 results.jsonl chain route ...
    python3 compare/harness/batch.py short    qwen_3b 5 results.jsonl chain route ...

`spina`: the programs of compare/spina are copied, and played with the
engine built in target/release on the model named (one of the catalogue's).
`short`: the same with the programs of compare/spina-short, the notebooks
as published with no check added.
`original`: the published cells fetched under compare/.work/orig are played
by `run_original.py` against the server `util.py` names, which has to be
running; the model's name is only written down.
"""
import json
import os
import shutil
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
WORK = os.path.join(os.path.dirname(HERE), ".work")


def main(side: str, model: str, n: int, out: str, workflows: list[str]) -> None:
    if side == "original":
        cmd = [sys.executable, os.path.join(HERE, "run_original.py"), os.path.join(WORK, "orig")]
    elif side in ("spina", "short"):
        run = os.path.join(WORK, side + "-run")
        shutil.rmtree(run, ignore_errors=True)
        shutil.copytree(os.path.join(os.path.dirname(HERE), "spina" if side == "spina" else "spina-short"), run)
        if model != "qwen_3b":
            for wf in os.listdir(run):
                p = os.path.join(run, wf, "main.spina")
                src = open(p).read().replace("hub::text::qwen_3b", "hub::text::" + model)
                open(p, "w").write(src)
        cmd = [sys.executable, os.path.join(HERE, "run_spina.py"), os.path.join(ROOT, "target", "release", "spina"), run]
    else:
        raise SystemExit("a side is `spina`, `short` or `original`")
    more = ["short"] if side == "short" else []
    for wf in workflows:
        for i in range(n):
            p = subprocess.run([*cmd, wf, *more], capture_output=True, text=True)
            try:
                r = json.loads(p.stdout.strip().split("\n")[-1])
            except (ValueError, IndexError):
                r = {"workflow": wf, "ok": False, "error": (p.stderr or "nothing was printed").strip()[-400:]}
            r.update(side=side, model=model, run=i + 1)
            with open(out, "a") as f:
                f.write(json.dumps(r) + "\n")
            print(side, model, wf, i + 1, "ok" if r.get("ok") else "FAILED: " + str(r.get("error"))[:100], flush=True)


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2], int(sys.argv[3]), sys.argv[4], sys.argv[5:])
