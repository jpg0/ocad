FROM rust:1-bookworm AS rust-builder

RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        cmake \
        g++ \
        ninja-build \
        pkg-config \
        clang \
        libclang-dev \
        libfontconfig1-dev \
        ca-certificates \
    && rm -rf /var/lib/apt/lists/*

ENV CMAKE_POLICY_VERSION_MINIMUM=3.5 \
    OCCT_FREETYPE_DIR=/src/third_party/freetype

WORKDIR /src

COPY Cargo.toml Cargo.lock ./
COPY third_party third_party
COPY crates crates
COPY docs docs

RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    --mount=type=cache,target=/src/target \
    cargo build --release -p ocad-web -p ocad-mcp \
    && mkdir -p /out/bin \
    && cp /src/target/release/ocad-web /src/target/release/ocad-mcp /out/bin/

FROM ocaml/opam:debian-12-ocaml-5.5 AS engine-builder

RUN opam install -y dune

WORKDIR /src/engine

COPY --chown=opam:opam engine/ /src/engine/

RUN opam exec -- dune build \
    && STDLIB="$(opam exec -- ocamlc -where)" \
    && mkdir -p /home/opam/out/engine/lib/.ocad.objs/byte /home/opam/out/engine/lib/stdlib \
    && cp _build/default/bin/serve.bc.exe _build/default/bin/worker.bc.exe /home/opam/out/engine/ \
    && cp _build/default/lib/ocad.cma /home/opam/out/engine/lib/ \
    && cp _build/default/lib/.ocad.objs/byte/*.cmi /home/opam/out/engine/lib/.ocad.objs/byte/ \
    && cp "$STDLIB"/*.cmi /home/opam/out/engine/lib/stdlib/

FROM node:22-bookworm-slim AS web-builder

WORKDIR /src/desktop

COPY desktop/package.json desktop/package-lock.json ./
RUN npm ci

COPY desktop/ ./
ARG GIT_HASH=""
ENV GIT_HASH=${GIT_HASH}
RUN npm run build

FROM debian:bookworm-slim AS runtime

ARG OCAD_UID=1010
ARG OCAD_GID=1010

RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        ca-certificates \
        curl \
        libfontconfig1 \
        tini \
    && rm -rf /var/lib/apt/lists/*

COPY --from=web-builder /usr/local/bin/node /usr/local/bin/node
COPY --from=web-builder /usr/local/lib/node_modules /usr/local/lib/node_modules

RUN ln -s /usr/local/lib/node_modules/npm/bin/npm-cli.js /usr/local/bin/npm \
    && ln -s /usr/local/lib/node_modules/npm/bin/npx-cli.js /usr/local/bin/npx \
    && npm install -g @anthropic-ai/claude-code \
    && npm cache clean --force

RUN groupadd --gid "${OCAD_GID}" ocad \
    && useradd --uid "${OCAD_UID}" --gid "${OCAD_GID}" --create-home --home-dir /data/claude-home --shell /bin/sh ocad

COPY --chown=ocad:ocad --from=rust-builder /out/bin/ /app/bin/
COPY --chown=ocad:ocad --from=engine-builder /home/opam/out/engine /app/engine
COPY --chown=ocad:ocad --from=web-builder /src/desktop/dist /app/web

RUN mkdir -p /workspace /data/claude-home \
    && chown ocad:ocad /workspace /data /data/claude-home /app

ARG GIT_HASH=""

ENV OCAD_LISTEN=0.0.0.0:3000 \
    OCAD_WORKSPACE_DIR=/workspace \
    OCAD_DATA_DIR=/data \
    OCAD_STATIC_DIR=/app/web \
    OCAD_ENGINE=/app/engine/serve.bc.exe \
    OCAD_LIB=/app/engine/lib \
    OCAD_MCP=/app/bin/ocad-mcp \
    HOME=/data/claude-home \
    GIT_HASH=${GIT_HASH}

USER ocad

VOLUME ["/workspace", "/data"]

EXPOSE 3000

HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
    CMD curl -fsS http://127.0.0.1:3000/api/health || exit 1

ENTRYPOINT ["/usr/bin/tini", "--", "/app/bin/ocad-web"]
