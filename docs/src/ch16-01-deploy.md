# Containers and `deploy.toml`

A program runs in production as a container: an image that holds the engine
and the program, started with its keys, a disk for its runs, and a port.
This section first builds that image for one program with `leash docker`,
then deploys a whole workspace to Docker Compose or Kubernetes with `leash
deploy` and its file, `deploy.toml`.

## The engine's image, and a program's

The engine is one image, built once from Leash's repository:

```bash
docker build -t leash .                    # in the leash repository
docker run --rm -v "$PWD/examples/hello:/app" leash run /app name=Ana
```

It holds the `leash` command and nothing else. A program gets an image of
its own on top of it. `leash docker` writes the three files for that, beside
`main.leash`. On the refund program of [Runs and journals](ch15-01-runs.md):

```bash
leash docker refund
```

```text
wrote refund/Dockerfile
wrote refund/.dockerignore
wrote refund/compose.yaml

  docker build -t leash <the leash repository>    the engine's image, once
  docker compose up --build                       in refund
  then: GET http://127.0.0.1:7700/workflows

note: the server listens beyond the container: set LEASH_TOKEN where it runs, so that every call must carry it.
```

(The paths are printed whole; they are shortened here.) The `Dockerfile`
it wrote:

```dockerfile
# Written by `leash docker`. An image of this program, on the engine's.
#
#   docker build -t refund .
#   docker run --init -p 7700:7700 -v refund-runs:/runs -e LEASH_TOKEN refund
#
# or, with compose.yaml beside this file:   docker compose up --build
#
# The engine's image is built once, from Leash's repository:
#   docker build -t leash <the leash repository>
ARG LEASH_IMAGE=leash
FROM ${LEASH_IMAGE}

WORKDIR /app
COPY . /app

# The image is not built if the compiler refuses the program or one of its
# tests fails. Tests play with no model, no key and no network.
RUN leash check /app && leash test /app

# Runs live outside the image: a container that replaces another picks up
# the runs it was playing, and the questions people have yet to answer.
VOLUME /runs

# Keys and addresses are the machine's: given when the container starts
# (`-e NAME`, or `environment:` in compose.yaml), never copied into the
# image. `.env` stays out of it (see .dockerignore).
#   (this program names none)

EXPOSE 7700
ENTRYPOINT ["leash"]
# Serves the program's workflows. One run and no server:
#   docker run --rm refund run /app name=value
CMD ["serve", "/app", "--host", "0.0.0.0", "--port", "7700", "--runs", "/runs"]
```

Each part rests on something the earlier chapters set up:

- **`RUN leash check /app && leash test /app`**: the image is not built if
  the compiler refuses the program or a test fails. Tests need no model and
  no network ([Tests](ch14-01-tests.md)), so they can run inside a build.
- **`VOLUME /runs`**: the folder of runs is the server's whole state
  ([Serving](ch15-02-serving.md)). On a volume, a container that replaces
  another resumes the runs in progress and keeps the questions people have
  yet to answer.
- **Keys and addresses** are listed by name in a comment, never given a
  value. For the desk of Listing 14-3, which names two, the comment reads:

  ```text
  #   ANTHROPIC_API_KEY        agent clerk
  #   SHOP_TOKEN               tools shop
  ```

- **`CMD ["serve", ...]`** serves on all addresses of the container, which
  is why the note says to set `LEASH_TOKEN`. `docker run --rm refund run /app
  order=A-17 cents=4500` plays one run with no server.

`.dockerignore` keeps `.env`, journals, `runs/`, `out/` and `.git/` out of
the image. `compose.yaml` adds what a container needs to be replaced
safely: the port, the variables passed through by name, a volume for
`/runs`, `init: true` so that the engine stops cleanly when asked, and a
fixed `hostname`. The last one matters: a run is held by the machine that
plays it, by name, so a container given a new name each time would wait out
the old one's hold on its runs; with a fixed name, the new container takes
them over at once.

`leash docker` will not replace files that are there (`--force yes` does),
takes `--name` for the image and service and `--port` for the port. Two
more things it says when they apply:

- **Addresses on this machine.** Inside a container, `127.0.0.1` is the
  container itself. For the sorter of [Evals](ch14-02-evals.md), whose
  agents call a server on `127.0.0.1:18555`:

  ```text
  note: agent `big` is at http://127.0.0.1:18555/v1: inside a container that address is the container itself. Keep the address in a variable (`url: MODEL_URL`) and give it when the container starts.
  ```

- **Local models.** An agent with `provider: local` has its model server
  built and its model fetched by the engine at the first run in the
  container. The Dockerfile then adds git, CMake and a compiler to the image
  for that, and keeps the built servers and models on a `/models` volume, so
  that a replacing container builds and fetches nothing again
  ([Models on your own hardware](ch16-03-hardware.md)).

## A whole deployment: `leash deploy`

One image and one compose file are enough for one program on one machine.
A workspace of several members, on several machines, behind a certificate,
with a message broker between them, needs a dozen files that must agree
with each other and with the programs. `leash deploy` writes them all from
one file, `deploy.toml`, beside `workspace.leash` (or beside `main.leash`
for a single program).

`deploy.toml` is TOML and not Leash, on purpose: it names nothing the
compiler could check in a program (no workflow, no step, no type), only
machines, sizes and names of secrets. What can be checked against the
programs is checked. It holds **names of secrets, never values**.

This is the file of [`examples/org`](https://github.com/nooticr/leash/tree/main/examples/org),
a shop of three members (`care`, `finance`, `shipping`) and a library
member of shared types:

*Listing 16-1: the shop's deployment (org/deploy.toml)*

```toml
name      = "shop"
namespace = "shop"
image     = "registry.example.com/shop:1.0.0"

[secrets]
# One Secret holds these; every member takes the ones its program names.
name = "shop-secrets"
keys = ["LEASH_TOKEN", "ANTHROPIC_API_KEY", "PAYMENTS_URL"]

[nats]
# A NATS server of this deployment: JetStream, TLS from cert-manager, the
# members as NKey users (public keys here, seeds in the Secret `shop-nats-nkeys`).
deploy = true
issuer = "shop-ca"
issuer_kind = "ClusterIssuer"
storage = "10Gi"

[nats.nkeys]
# `nk -gen user -pubout`: the second line. These are placeholders.
care     = "UCAREAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"
finance  = "UFINANCEAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"
shipping = "USHIPPINGAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"

[ingress]
host           = "shop.example.com"
class          = "nginx"
cluster_issuer = "letsencrypt"

[member.care]
cpu = "250m"
memory = "512Mi"
storage = "10Gi"
max_runs = 8
expose = true

[member.finance]
storage = "10Gi"
max_runs = 4

[member.shipping]
storage = "5Gi"
```

### Checking before writing: `--check yes`

```bash
leash deploy . --target kubernetes --check yes
```

```text
compiled 4 member(s); 14 test(s), 0 failed
no --runs-snapshot: the migration of waiting runs is not held to the new version
./deploy/kubernetes versus what is there:
  + new file 00-namespace.yaml (11 lines)
  + new file Dockerfile (26 lines)
  + new file Dockerfile.dockerignore (14 lines)
  + new file examples/secrets.example.yaml (24 lines)
  + new file ingress.yaml (33 lines)
  + new file kustomization.yaml (10 lines)
  + new file member-care.yaml (157 lines)
  + new file member-finance.yaml (162 lines)
  + new file member-shipping.yaml (155 lines)
  + new file nats.yaml (156 lines)
ok: 10 would be written to ./deploy/kubernetes
```

`--check yes` writes nothing and needs no cluster. It compiles every member,
plays all their tests, holds `deploy.toml` to the programs (below), and
prints what would change against the files already in the output folder:
new files, changed files with their lines, files no longer generated. It is
the step to run in CI on every change of a program or of the file.

`--runs-snapshot DIR`, a copy of the production runs (a folder for each
member, or the runs themselves for one program), adds the check of
[Versions and migration](ch15-03-versions.md) for each member: a waiting run
that would be left on an earlier version is a problem. With the refund runs
of that section, one of which cannot move:

```text
compiled 1 member(s); 0 test(s), 0 failed
member `refunds`: 1 run(s) wait on an earlier version, 0 can move, 1 would stay (policy: migrate waiting runs ask)
member `refunds`: 1 waiting run(s) would stay on an earlier version (`leash versions plan . --runs runs ` says which and why)
1 problem(s): nothing was written
```

### Writing, and applying

Without `--check`, the files are written to `--out` (`deploy/<target>/`
beside the file by default), and written again each time: a change goes in
`deploy.toml`, never in the files. The command then says how to build and
apply:

```bash
leash deploy . --target kubernetes
```

```text
  docker build -t leash <the leash repository>    # the engine's image, once
  docker build -f deploy/kubernetes/Dockerfile -t registry.example.com/shop:1.0.0 .
  kubectl apply -f ./deploy/kubernetes/examples/secrets.example.yaml    # after replacing every REPLACE_ME, or make the Secrets as you keep yours
  kubectl apply -k ./deploy/kubernetes

note: Secrets are not here: the cluster must hold `shop-secrets` (keys LEASH_TOKEN, ANTHROPIC_API_KEY, PAYMENTS_URL), and `shop-nats-nkeys` (keys: <member>.seed). `examples/secrets.example.yaml` shows their shape with placeholders and is not part of the kustomization

note: namespace `shop` is made by 00-namespace.yaml; the Secrets go in it

note: the ingress speaks to the members' own plain HTTP; the token (LEASH_TOKEN) is what lets a caller in, and TLS ends at the ingress
```

(The lines listing each file written are left out.) `--apply yes` then runs
`kubectl apply -k` (or `docker compose up -d` for compose) if the tool is on
the machine, and prints the command if it is not. `--image REG/NAME:TAG`
gives the image in place of the file's, for a pipeline that tags each build.
`leash deploy` never stores credentials: the Secrets are yours to make.

## What it writes

### For Kubernetes

For each member, a `Service` and a `StatefulSet` of one pod:

- **A volume claim for `/runs`.** Runs need stable storage and one writer,
  so the rolling update stops the old pod before it starts the new one.
- **Probes.** Startup and readiness on `/ready`, liveness on `/health`
  ([Serving](ch15-02-serving.md#health-and-readiness)):

  ```yaml
  startupProbe:
    httpGet:
      path: /ready
      port: http
    periodSeconds: 5
    failureThreshold: 120
  readinessProbe:
    httpGet:
      path: /ready
      port: http
    periodSeconds: 10
  livenessProbe:
    httpGet:
      path: /health
      port: http
    periodSeconds: 20
    failureThreshold: 3
  ```

  A pod is not sent traffic until the program is loaded, NATS is connected
  and the waiting runs have been moved to the new version.
- **Keys by name, from the Secret.** Each member takes only the keys its
  program names:

  ```yaml
  env:
    - name: LEASH_TOKEN
      valueFrom:
        secretKeyRef:
          name: shop-secrets
          key: LEASH_TOKEN
    - name: ANTHROPIC_API_KEY
      valueFrom:
        secretKeyRef:
          name: shop-secrets
          key: ANTHROPIC_API_KEY
    - name: LEASH_TRANSPORT
      value: "tls://shop-nats:4222"
    - name: LEASH_NATS_CA
      value: /nats-tls/ca.crt
    - name: LEASH_NATS_NKEY
      value: /nats-keys/care.seed
  ```

- **Hardening.** Resource requests and limits; a non-root user (10001); a
  read-only root filesystem (writable only for a program that uses
  `write_file`, with a warning); no capabilities; no service-account token;
  a `/tmp` volume.
- **The serve command** with `--max-runs` when the file gives one, and
  `--transport` through `LEASH_TRANSPORT` when there is a `[nats]`.

With `[nats] deploy = true`, `nats.yaml` is a StatefulSet of NATS with
JetStream, its `nats.conf` listing the members as NKey users, and, with
`issuer`, a cert-manager `Certificate`. `[ingress]` writes an `Ingress` that
routes the members with `expose = true`, under `/<member>` on one host with
ingress-nginx, or each on a `host` of its own. A `kustomization.yaml` lists
the files, so plain `kubectl apply -k` works, with no Helm.
`examples/secrets.example.yaml` has the Secrets the cluster must hold, with
`REPLACE_ME` in place of each value, and is not in the kustomization.

### For Compose

```bash
leash deploy . --target compose --check yes
```

```text
compiled 4 member(s); 14 test(s), 0 failed
no --runs-snapshot: the migration of waiting runs is not held to the new version
./deploy/compose versus what is there:
  + new file Dockerfile (26 lines)
  + new file Dockerfile.dockerignore (14 lines)
  + new file compose.yaml (146 lines)
  + new file nats/nats.conf (17 lines)
ok: 4 would be written to ./deploy/compose
```

`compose.yaml` has a service for each member, with its volume of runs, a
fixed `hostname`, a read-only root, no capabilities, and keys taken from the
shell or `.env` by name (`${ANTHROPIC_API_KEY:?set ANTHROPIC_API_KEY}`
refuses to start without one). Published ports are on `127.0.0.1` only: a
proxy with TLS goes in front. The NATS service reads `nats/nats.conf`:

```text
# Written by `leash deploy`: JetStream, TLS, and the members as NKey users.
port: 4222
http: 8222
jetstream {
  store_dir: /data
}
tls {
  cert_file: "/nats/server.pem"
  key_file: "/nats/server.key"
}
authorization {
  users: [
    { nkey: UCAREAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA }  # care
    { nkey: UFINANCEAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA }  # finance
    { nkey: USHIPPINGAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA }  # shipping
  ]
}
```

The certificate (`nats/server.pem`, `nats/server.key`, `nats/ca.pem`) and
the members' seeds (`keys/<member>.seed`) are the machine's to make; how is
in [NATS and several machines](ch16-02-nats.md).

## Every field of `deploy.toml`

### At the top

| Field | What it says | Default |
|---|---|---|
| `name` | the prefix of every resource (`shop-care`, `shop-nats`) | the workspace's name, or the program's folder |
| `namespace` | a Kubernetes namespace, written and used | none |
| `image` | the image to run; Kubernetes needs one (or `--image`) | none |
| `workspace` | where the workspace or program is, from the file | `.` |
| `max_runs` | `--max-runs` for every member that does not give its own | none: every run at once |

An image with no fixed tag, or `:latest`, is a warning: a rollout is not
repeatable.

### `[secrets]`

| Field | What it says | Default |
|---|---|---|
| `name` | the one Secret that holds the keys | `<name>-secrets` |
| `keys` | the names of the variables it holds | none |

`keys` must list `LEASH_TOKEN`: every server beyond its machine asks
callers for it. Every variable a member's program names (a key, an address)
must be in `keys`, be given in `[config]`, or be a `[model]`'s address, or
the file is refused, naming the member and the variable.

### `[config]`

`NAME = "value"` for variables that are no secret, an address for instance,
given to every member. A name that looks like it holds a key (`KEY`,
`TOKEN`, `SECRET`, `PASSWORD`, `CREDENTIAL`) cannot be given a value here.

### `[nats]`

| Field | What it says |
|---|---|
| `deploy = true` | a NATS server of this deployment, with JetStream |
| `url` | or an existing server: `tls://host:4222` |
| `tls_secret` | a Secret with `tls.crt`, `tls.key` and `ca.crt` for the deployed server |
| `issuer` | or a cert-manager issuer that makes the certificate |
| `issuer_kind` | `ClusterIssuer` (default) or `Issuer` |
| `ca_secret` | a Secret with the `ca.crt` the members trust, for an existing server |
| `trust_ca` | members trust the CA of `tls_secret` (default `true`) |
| `nkey_secret` | a Secret with each member's NKey seed (`<member>.seed`) |
| `creds_secret` | or a Secret with each member's `.creds` file (`<member>.creds`) |
| `[nats.nkeys]` | the public NKey of each member (`U` and 55 characters), for a deployed server |
| `storage` | the size of JetStream's volume (default `5Gi`) |

Exactly one of `deploy` and `url`. A deployed server needs exactly one of
`tls_secret` and `issuer`, and a public NKey for every member; its seeds go
in the Secret `<name>-nats-nkeys` unless `nkey_secret` names another. A
workspace of several members with no `[nats]` is refused: they are separate
processes, and NATS is how they talk.

### `[ingress]`

| Field | What it says |
|---|---|
| `host` | the host name callers use |
| `class` | the ingress class; `nginx` for members sharing the host under `/<member>` |
| `tls_secret`, `cluster_issuer`, `issuer` | exactly one: an existing certificate, or cert-manager's |

### `[model.NAME]`

A model server the members reach over HTTP, at an address that becomes the
variable an agent names in `url:`:

| Field | What it says | Default |
|---|---|---|
| `url` | an existing server (vLLM on Inferentia, a GPU box) | |
| `image` | or a server this deployment runs | |
| `var` | the variable the agents name | `NAME_URL`, upper case |
| `args` | the server's arguments | none |
| `port`, `path` | where it answers | `8080`, `/v1` |
| `storage`, `cache_path` | a volume for its downloaded weights, and where | none, `/models` |
| `env` | keys from `[secrets]` it needs (a hub token) | none |
| `limits` | resource limits, e.g. `{ "nvidia.com/gpu" = "1" }` | none |

Exactly one of `url` and `image`. [Models on your own
hardware](ch16-03-hardware.md#in-a-deployment) shows one.

### `[member.NAME]`

One table for each member that needs other than the defaults:

| Field | What it says | Default |
|---|---|---|
| `replicas` | copies of the member over one folder of runs (Kubernetes: needs `runs_access = "ReadWriteMany"`) | `1` |
| `cpu`, `cpu_limit` | CPU requested and allowed | `250m`, `1` |
| `memory`, `memory_limit` | memory requested and allowed | `512Mi`, `1Gi` |
| `storage`, `storage_class` | the runs' volume | `5Gi`, the cluster's |
| `runs_access` | how the runs' volume is mounted on Kubernetes: `ReadWriteOnce` or `ReadWriteMany` | `ReadWriteOnce` |
| `models_storage` | the volume for local models, if any | `20Gi` |
| `max_runs` | runs played at once (the fair queue of [Tenants](ch15-04-tenants.md)) | the top-level `max_runs` |
| `env` | more variables to pass, from `[secrets]` or `[config]` | none |
| `config` | values for this member only | none |
| `tenants` | a folder of `ID.json` profiles, mounted read-only (a ConfigMap on Kubernetes) | none |
| `expose` | routed by the ingress | `false` |
| `host` | a host of its own (needs `expose = true`) | the ingress's |

## Decisions the file makes for you

Some things are refused because doing them would lose or leak something:

```text
deploy.toml: config.PAYMENTS_TOKEN: a name that holds a key goes in `secrets.keys`, never with its value in this file
deploy.toml: member.finance.replicas = 2: the replicas share one folder of runs, so on Kubernetes its volume must be mounted by several pods at once: set member.finance.runs_access = "ReadWriteMany" with a storage_class that provides it (NFS, EFS, CephFS, Azure Files). A ReadWriteOnce volume is one node's: the other pods could not mount it
2 problem(s): nothing was written
```

- **Replicas share one folder of runs.** Several processes on one folder
  of runs never walk a run at once, and any of them answers for any run
  ([Serving](ch15-02-serving.md#in-production)). Under compose,
  `replicas = 3` is `deploy.replicas: 3` over the member's named volume,
  each container with a name of its own. On Kubernetes the pods must all
  mount the volume, so `replicas` over 1 needs `runs_access =
  "ReadWriteMany"` and a `storage_class` that provides it (NFS, EFS,
  CephFS, Azure Files); the claim is then one `PersistentVolumeClaim` every
  pod mounts. A member whose agents run a model on the machine itself keeps
  one copy. A pod (or a compose service) has 30 seconds to stop, and the
  server drains in 25.
- **NATS is TLS, with users.** `nats://` to anything but this machine is
  refused, and so is a password in the address:

  ```text
  deploy.toml: nats.url `nats://nats.example.com:4222`: clear text beyond this machine is refused: use `tls://`
  ```

- **The server speaks plain HTTP**, so an ingress without TLS is refused:
  the `LEASH_TOKEN` of every call travels only inside the cluster.
- **Secrets are names.** No value of a key is ever in the file, the
  generated files or the image.

The next section, [NATS and several machines](ch16-02-nats.md), is what the
members do with the `[nats]` this file set up.
