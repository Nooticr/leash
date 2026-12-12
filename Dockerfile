# The Spina engine as an image: the `spina` command, and nothing else.
#
#   docker build -t spina .
#   docker run --rm -v "$PWD/examples/hello:/app" spina run /app name=Ana
#
# A program gets an image of its own on top of this one: `spina docker
# <program>` writes its Dockerfile and its compose.yaml (see README.md).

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
COPY --from=build /src/target/release/spina /usr/local/bin/spina
# Not root: an agent's file tools and the programs a `tools ... { allow }`
# set lists run as the engine does.
RUN useradd --create-home --uid 10001 spina \
    && mkdir -p /app /runs /models /out \
    && chown spina:spina /app /runs /models /out
USER spina
WORKDIR /app
ENTRYPOINT ["spina"]
