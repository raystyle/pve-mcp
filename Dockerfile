# pve-mcp image: remote-mode MCP server (streamable HTTP + bearer gate).
# Build context = repo root. The image carries ONE job: `pve-mcp http`,
# config mounted read-only at /etc/pve-mcp/pve-mcp.toml.
#
# Multi-stage: chef layer caches workspace deps (cargo-chef pattern), the
# runtime stage ships a static glibc binary on a slim Debian base. No shell
# entrypoint indirection — the binary IS the entrypoint, so `docker stop`
# signals hit it directly (SIGTERM -> graceful shutdown).

FROM rust:1.93-slim AS chef
RUN cargo install cargo-chef --locked
WORKDIR /app

FROM chef AS plan
COPY . .
RUN cargo chef prepare --recipe-path recipe.json

FROM chef AS build
COPY --from=plan /app/recipe.json recipe.json
RUN cargo chef cook --release --recipe-path recipe.json
COPY . .
RUN cargo build --release --workspace --bin pve-mcp

FROM debian:trixie-slim AS runtime
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --home /nonexistent --shell /usr/sbin/nologin pve-mcp \
    # The daemon writes its lock + port files to PVE_MCP_HOME=/data; the
    # non-root user must own it. Deliberately NO VOLUME for /data: it holds
    # ONLY runtime state (lock + port), and a recreated container must start
    # with a clean PID namespace — a persisted lock from a previous
    # container collides with transient probe PIDs and the takeover refuses.
    && mkdir /data && chown pve-mcp /data
COPY --from=build /app/target/release/pve-mcp /usr/local/bin/pve-mcp
USER pve-mcp
ENV PVE_MCP_HOME=/data \
    PVE_MCP_CONFIG=/etc/pve-mcp/pve-mcp.toml
EXPOSE 8766
# Bearer-gated /mcp stays closed to probes; /healthz is the probe surface.
HEALTHCHECK --interval=30s --timeout=3s --start-period=5s --retries=3 \
    CMD ["/usr/local/bin/pve-mcp", "http-probe"]
ENTRYPOINT ["/usr/local/bin/pve-mcp"]
CMD ["http"]
