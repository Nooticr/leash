#!/usr/bin/env python3
"""Stands in for `docker` in tests/contained.rs.

A container is a folder of $STAND_IN, and its programs are those of this
machine, started in the folder it is given as `/work`. What it is asked is
written down in $STAND_IN/asked. `python:3` and `tool:1` are here, `far:1` can
be fetched, and there is no other image.
"""
import json, os, signal, subprocess, sys, time

HERE = os.environ["STAND_IN"] if "STAND_IN" in os.environ else os.path.dirname(os.path.abspath(sys.argv[0]))
BOXES = os.path.join(HERE, "boxes")
os.makedirs(BOXES, exist_ok=True)


def at(name, *more):
    return os.path.join(BOXES, name, *more)


def say(name, **what):
    p = at(name, "state")
    s = json.load(open(p)) if os.path.exists(p) else {}
    s.update(what)
    open(p + ".new", "w").write(json.dumps(s))
    os.replace(p + ".new", p)


def read(name):
    try:
        return json.load(open(at(name, "state")))
    except OSError:
        end(1, f"Error response from daemon: No such container: {name}")


def end(code, words=""):
    if words:
        sys.stderr.write(words + "\n")
    sys.stderr.flush()
    sys.stdout.flush()
    os._exit(code)


def now():
    return time.strftime("%Y-%m-%dT%H:%M:%S.000000001Z", time.gmtime())


def stop(name, how=signal.SIGKILL):
    s = read(name)
    for pid in s.get("pids", []):
        try:
            os.killpg(pid, how)
        except OSError:
            pass
    if s["Status"] == "running":
        say(name, Status="exited", ExitCode=137, FinishedAt=now(), pids=[])


def options(a):
    """Its options, and what follows them."""
    o = {"--env": [], "--label": [], "--mount": [], "rest": []}
    while a and a[0].startswith("-"):
        k = a.pop(0)
        if k in ("-i", "-d") or "=" in k:
            o["rest"].append(k)
        elif k in ("--env", "--label", "--mount"):
            o[k].append(a.pop(0))
        elif k == "--nosuch":
            end(125, "docker: unknown flag: --nosuch\n\nRun 'docker run --help' for more information")
        else:
            o[k] = a.pop(0)
    return o, a


def begin(name, o, argv, files):
    env = {"PATH": os.environ["PATH"], "HOME": "/", "HOSTNAME": name}
    for e in o["--env"]:
        k, _, v = e.partition("=")
        env[k] = v if "=" in e else os.environ[k]
    work = files.get("/work", at(name, "disk"))
    os.makedirs(at(name, "disk"), exist_ok=True)
    env["DISK"] = at(name, "disk")
    return subprocess.Popen(argv, env=env, cwd=work, start_new_session=True,
                            stdin=None if "-i" in o["rest"] else subprocess.DEVNULL,
                            stdout=subprocess.PIPE, stderr=subprocess.PIPE)


def pump(p, name=None):
    """What it prints, here and in its log."""
    import threading
    def go(f, to, log):
        kept = open(at(name, log), "ab", buffering=0) if name else None
        while True:
            b = os.read(f.fileno(), 65536)
            if not b:
                break
            if kept:
                kept.write(b)
            try:
                os.write(to, b)
            except OSError:
                pass
    ts = [threading.Thread(target=go, args=a) for a in ((p.stdout, 1, "out"), (p.stderr, 2, "err"))]
    [t.start() for t in ts]
    [t.join() for t in ts]
    return p.wait()


def code_of(c):
    return 128 - c if c < 0 else c


def run(a):
    o, a = options(a)
    name, image, args = o["--name"], a[0], a[1:]
    if os.path.exists(at(name)):
        end(125, f'docker: Error response from daemon: Conflict. The container name "/{name}" is already in use by container "77". You have to remove (or rename) that container to be able to reuse that name.')
    os.makedirs(at(name))
    files = {}
    for m in o["--mount"]:
        f = dict(p.partition("=")[::2] for p in m.split(","))
        files[f["target"]] = f["source"]
    labels = dict(l.partition("=")[::2] for l in o["--label"])
    say(name, Status="created", StartedAt="0001-01-01T00:00:00Z", FinishedAt="0001-01-01T00:00:00Z",
        ExitCode=0, labels=labels, files=files)
    program = [o["--entrypoint"]] if "--entrypoint" in o else ["sh", "-c", 'echo "tool: $*"; cat', "tool"]
    if "-d" in o["rest"]:
        say(name, Status="running", StartedAt=now())
        print("77")
        return
    # Its engine may die: the container goes on.
    if os.fork():
        _, how = os.wait()
        end(os.waitstatus_to_exitcode(how))
    os.setsid()
    signal.signal(signal.SIGPIPE, signal.SIG_IGN)
    try:
        p = begin(name, o, program + args, files)
    except FileNotFoundError:
        end(127, f'docker: Error response from daemon: failed to create task for container: exec: "{program[0]}": executable file not found in $PATH')
    say(name, Status="running", StartedAt=now(), pids=[p.pid])
    code = code_of(pump(p, name))
    if os.path.exists(at(name, "state")) and read(name)["Status"] == "running":
        say(name, Status="exited", ExitCode=code, FinishedAt=now(), pids=[])
    end(code)


def execute(a):
    o, a = options(a)
    name, argv = a[0], a[1:]
    s = read(name)
    if s["Status"] != "running":
        end(1, "Error response from daemon: container 77 is not running")
    p = begin(name, o, argv, s["files"])
    say(name, pids=s.get("pids", []) + [p.pid])
    end(code_of(pump(p)))


def remove(names):
    import shutil
    for n in names:
        if os.path.exists(at(n)):
            stop(n)
            shutil.rmtree(at(n))


def main():
    a = sys.argv[1:]
    with open(os.path.join(HERE, "asked"), "a") as f:
        f.write(json.dumps(a) + "\n")
    what = a.pop(0)
    if what == "image":
        here = a[-1] in ("python:3", "tool:1") or os.path.exists(os.path.join(HERE, "fetched"))
        end(0 if here else 1, "" if here else f"Error response from daemon: No such image: {a[-1]}")
    if what == "pull":
        if a[-1] not in ("far:1", "python:3"):
            end(1, f"Error response from daemon: manifest for {a[-1]} not found")
        open(os.path.join(HERE, "fetched"), "w").close()
    if what == "run":
        run(a)
    if what == "exec":
        execute(a)
    if what == "container":
        for n in a[3:]:
            s = read(n)
            l = s["labels"]
            if a[2] == "{{json .State}}":
                print(json.dumps(s))
            else:
                print("/" + n, json.dumps(s["FinishedAt"]), l.get("leash.keep", ""), l.get("leash.per", ""))
    if what == "ps":
        asked = [a[i + 1] for i, w in enumerate(a) if w == "--filter"]
        for n in sorted(os.listdir(BOXES), key=lambda n: -os.path.getctime(at(n))):
            s = read(n)
            def fits(f):
                k, _, v = f.partition("=")
                if k == "status":
                    return s["Status"] == v
                l, given, v = v.partition("=")
                return l in s["labels"] and (not given or s["labels"][l] == v)
            if all(fits(f) for f in asked):
                print(n)
    if what == "logs":
        name, seen = a[-1], {"out": 0, "err": 0}
        while True:
            over = read(name)["Status"] != "running"
            for log, to in (("out", 1), ("err", 2)):
                if os.path.exists(at(name, log)):
                    with open(at(name, log), "rb") as f:
                        f.seek(seen[log])
                        b = f.read()
                        seen[log] += len(b)
                        os.write(to, b)
            if over:
                break
            time.sleep(0.05)
    if what == "wait":
        while read(a[0])["Status"] == "running":
            time.sleep(0.05)
        print(read(a[0])["ExitCode"])
    if what == "kill":
        stop(a[-1])
    if what == "stop":
        stop(a[-1], signal.SIGTERM)
    if what == "restart":
        stop(a[-1])
        say(a[-1], Status="running", StartedAt=now())
    if what == "start":
        say(a[-1], Status="running", StartedAt=now())
    if what == "rename":
        os.rename(at(a[0]), at(a[1]))
    if what == "rm":
        remove([n for n in a if not n.startswith("-")])


main()
sys.stdout.flush()
