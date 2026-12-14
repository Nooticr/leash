# Deploying

`leash serve` on your laptop is a deployment of one machine. A program that
works for real customers needs more: an image that is rebuilt the same way
each time and cannot be built from a broken program, a disk for the runs
that survives a restart, keys that never end up in the image, a certificate
in front of the plain-HTTP server, and, for an organisation of several
programs, a way for each to run on its own machine and still hear the
others. Some teams also want their models on their own machines, for cost,
for privacy, or because the network is not allowed out.

Leash does not leave these to a pile of hand-written files. The engine
writes them from what it already knows about the program: which keys and
addresses it names, which members a workspace has and which signals pass
between them, which models its agents use. What it cannot know (the image's
registry, the host name, the sizes of disks) you say in one small file,
`deploy.toml`, and the engine checks it against the programs before it
writes anything.

- [Containers and `deploy.toml`](ch16-01-deploy.md) builds an image of a
  program with `leash docker`, then a whole deployment, for Docker Compose
  or Kubernetes, with `leash deploy`: every field of `deploy.toml`, what is
  written, and what is refused.
- [NATS and several machines](ch16-02-nats.md) runs each member of a
  workspace in a process of its own, talking through NATS JetStream, with
  TLS and NKey or `.creds` credentials.
- [Models on your own hardware](ch16-03-hardware.md) runs the agents'
  models on your machines: a GGUF file served by llama.cpp, a vLLM server,
  AWS Inferentia, and `leash doctor` to see what a machine has and lacks.

The examples are the refund program of [Running](ch15-00-running.md) and the
repository's [`examples/org`](https://github.com/nooticr/leash/tree/main/examples/org),
a small shop of three employees.
