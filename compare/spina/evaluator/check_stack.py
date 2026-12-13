"""Says whether a file holds a min-stack that works, and in constant time.

    python3 -I check_stack.py out/stack.py

Prints `OK`, or `FAILED: ` and the first thing that is wrong. It always
ends well: what it prints is the answer. The code is run in a process of
its own, with nothing of this one's.
"""
import ast
import subprocess
import sys

TEST = r'''
import sys
src = open(sys.argv[1]).read()
ns = {}
exec(compile(src, "stack.py", "exec"), ns)
Stack = ns.get("Stack") or ns.get("MinStack")
if Stack is None:
    print("FAILED: no class named Stack"); sys.exit(0)
s = Stack()
get_min = getattr(s, "getMin", None) or getattr(s, "get_min", None)
if get_min is None:
    print("FAILED: no method named getMin"); sys.exit(0)
steps = [("push", 3), ("push", 5), ("min", 3), ("push", 2), ("push", 2), ("push", 1),
         ("min", 1), ("pop", 1), ("min", 2), ("pop", 2), ("min", 2), ("pop", 2), ("min", 3),
         ("pop", 5), ("min", 3)]
done = []
for op, x in steps:
    if op == "push":
        s.push(x); done.append(f"push({x})")
    elif op == "pop":
        got = s.pop(); done.append("pop()")
        if got is not None and got != x:
            print(f"FAILED: after {', '.join(done)}: pop() gave {got!r}, not {x}"); sys.exit(0)
    else:
        got = get_min()
        if got != x:
            print(f"FAILED: after {', '.join(done)}: getMin() gave {got!r}, not {x}"); sys.exit(0)
print("OK")
'''


def constant_time(src: str) -> str | None:
    """A reason the operations are not O(1), read off the code, or None."""
    try:
        tree = ast.parse(src)
    except SyntaxError as e:
        return f"it is not Python: {e.msg} at line {e.lineno}"
    for cls in [n for n in ast.walk(tree) if isinstance(n, ast.ClassDef)]:
        for fn in [n for n in cls.body if isinstance(n, ast.FunctionDef)]:
            if fn.name not in ("push", "pop", "getMin", "get_min"):
                continue
            for n in ast.walk(fn):
                if isinstance(n, (ast.For, ast.While, ast.ListComp, ast.GeneratorExp)):
                    return f"{fn.name} loops: it is not O(1)"
                if isinstance(n, ast.Call):
                    name = getattr(n.func, "id", getattr(n.func, "attr", ""))
                    if name in ("sorted", "sort") or (name in ("min", "max") and len(n.args) == 1):
                        return f"{fn.name} calls {name}() over the stack: it is not O(1)"
    return None


def main(path: str) -> None:
    try:
        src = open(path).read()
    except OSError as e:
        print(f"FAILED: {e}")
        return
    why = constant_time(src)
    if why:
        print(f"FAILED: {why}")
        return
    try:
        r = subprocess.run(
            [sys.executable, "-I", "-c", TEST, path], capture_output=True, text=True, timeout=10
        )
    except subprocess.TimeoutExpired:
        print("FAILED: it does not end")
        return
    out = r.stdout.strip().split("\n")[-1] if r.stdout.strip() else ""
    if out.startswith(("OK", "FAILED")):
        print(out)
    else:
        err = r.stderr.strip().split("\n")[-1] if r.stderr.strip() else "it printed nothing"
        print(f"FAILED: {err}")


if __name__ == "__main__":
    main(sys.argv[1])
