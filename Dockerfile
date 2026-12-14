# The Leash engine as an image: the `leash` command, and nothing else.
#
#   docker build -t leash .
#   docker run --rm -v "$PWD/examples/hello:/app" leash run /app name=Ana
#
# A program gets an image of its own on top of this one: `leash docker
# <program>` writes its Dockerfile and its compose.yaml (see the docs: https://nooticr.github.io/leash/docs/running.html).

FROM rust:1-slim-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN cargo build --release --locked

FROM debian:bookworm-slim
# The certificates the engine checks model and tool servers against.
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build /src/target/release/leash /usr/local/bin/leash
# Not root: an agent's file tools and the programs a `tools ... { allow }`
# set lists run as the engine does.
RUN useradd --create-home --uid 10001 leash \
    && mkdir -p /app /runs /models /out \
    && chown leash:leash /app /runs /models /out
USER leash
WORKDIR /app
ENTRYPOINT ["leash"]
