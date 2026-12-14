## Running and deploying

A run is its journal. The same command resumes it, a server runs many of them, and a parked run finishes on the version of the program it began on.

### The journal

Every event goes to an append-only journal. Resuming walks the plan again and skips what the journal already holds. A run played again calls no model and no tool that it had not already called.

```sh
leash history run.jsonl                       # the points a run can go back to
leash fork examples/welcome run.jsonl --to new.jsonl --at 7
leash trace run.jsonl --to http://localhost:4318 --service support-desk
```

`fork` makes a new run of the run as it stood after event N, or with `--set STEP=JSON` a step's result changed. `trace` writes the run as OpenTelemetry spans (OTLP/JSON, `gen_ai.*` attributes).

### audit: the proof

`leash audit` reads a journal against the plan and says whether every step was played, in order. A finished run can be proved.

```sh
leash audit examples/welcome run.jsonl
```

### The server

An application starts runs, follows them and answers their questions over HTTP. Set `LEASH_TOKEN` to require a token. There is no TLS in the server: put it behind a proxy.

```sh
leash serve examples/outreach --port 7700 --runs runs/

curl -X POST localhost:7700/runs -d '{
  "workflow": "outreach",
  "inputs":   {"segment": {"name": "Industrial SMEs"}, "n": 5},
  "as":       "owner"
}'                                                   # -> {"id": "r…"}

curl "localhost:7700/runs/r…?as=owner"               # where it stands, who is awaited, the cost
curl -N "localhost:7700/runs/r…/events?as=owner"     # the live feed
curl -X POST localhost:7700/runs/r…/answers \
  -d '{"ask": "1.4", "answer": "approve", "as": "owner"}'
```

### A door for others: expose

The routes above are the owner's. A door for others is written in the program, on the workflow it opens. Every caller acts as the role you name.

_examples/sdr_

```leash
workflow main(goal: Text, seller: Text = "Atelier Nord") -> Outreach {
  expose "/sdr" as client {
    key:     SDR_KEY                        // or  open: yes
    limit:   30 per hour
    origins: ["https://app.example.com"]
  }
  access { run: [owner, client]  decide: [owner] }
  …
}
```

```sh
curl localhost:7700/.well-known/leash.json           # what this server exposes
curl -H "Authorization: Bearer s3cret" localhost:7700/sdr/openapi.json
curl -X POST "localhost:7700/sdr?wait=20" -H "Authorization: Bearer s3cret" \
  -H "Idempotency-Key: order-118" \
  -d '{"inputs": {"goal": "Forge Sud, they make bikes"}}'
```

A caller sees its run's state, result, the workflow's own `say`, and the questions put to its role. It never sees the steps, the prompts or another caller's run. The same `Idempotency-Key` never begins two runs. The limit answers `429`.

### In a container

The engine is one image, and a program is another on top of it.

```sh
docker build -t leash .                    # the engine, once, from the repository
docker run --rm -v "$PWD/examples/hello:/app" leash run /app name=Ana

leash docker my-program/                   # writes Dockerfile, .dockerignore, compose.yaml
cd my-program && docker compose up --build # serves it on :7700, runs kept in a volume
```

- The program's image is not built if the compiler refuses it or one of its tests fails. Both are played during the build, with no model and no network.
- Keys are given to the container when it starts and never copied into the image. `.env` stays out of it.
- What a program reaches on `127.0.0.1` is not there inside a container. Write the address as a variable (`url: MODEL_URL`).
- Set `LEASH_TOKEN`: the server listens beyond the container.

### Versions pinned for waiting runs

A run may park for ninety days. The program may be edited, and the server restarted, meanwhile. The run goes on under the program it began with: the engine copies that version beside the run's journal, named by its plan.

_Diagram: A parked run finishes on its own version. New runs begin on the newest._

- New runs, schedules, signal listeners and exposed paths use the newest version.
- `leash versions ` lists the versions kept and how many runs are on each. `leash versions prune` removes those no run needs.
- `leash migrate  ` carries a parked run over to the program as it is now, if what it waits for is in it and compatible. `--dry-run yes` only says.

### What the engine protects

- What it downloads is what was named: pinned versions, checked against a SHA-256 or a commit hash.
- A key goes where the program addressed it: to `https://` or to this machine, never in the clear to another machine, and never into a journal or an error (it is replaced by `[secret:NAME]`).
- Journals are created `0600`. `keep journals 90d` and `redact` with `leash prune` delete finished runs and take personal data out of them.
- Without a `LEASH_TOKEN` the server answers the programs of this machine and no browser page.

### What it does not do yet

- Schedules fire only while `leash serve` is up.
- No TLS in the server.
- Roles are announced, not proved: the server checks the token, the calling application says who is acting.
- A workflow's own `budget` is still in credits and time. Money is limited by the policy only.
- A judge is as good as its model.

The full list is in SPEC §14.
