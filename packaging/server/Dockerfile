# The Banc server and its web admin. Built from the root of the repository:
#   docker build -f packaging/server/Dockerfile -t banc-server:latest .

FROM node:22-trixie-slim AS admin
WORKDIR /src/ui
COPY ui/ ./
RUN corepack enable && pnpm install --frozen-lockfile && pnpm build

# Same version as rust-toolchain.toml: the build stops if they differ.
FROM rust:1.100.1-slim-trixie AS server
WORKDIR /src
COPY rust-toolchain.toml /tmp/rust-toolchain.toml
RUN test "$(rustc -V | cut -d' ' -f2)" = \
    "$(sed -n 's/^channel = "\(.*\)"$/\1/p' /tmp/rust-toolchain.toml)"
COPY Cargo.toml Cargo.lock ./
COPY .cargo/ .cargo/
COPY crates/ crates/
COPY migrations/ migrations/
ARG BANC_REVISION
RUN cargo build --release --locked -p banc-server --bin banc-server

FROM debian:trixie-slim
LABEL org.opencontainers.image.source="https://github.com/JulesMellot/Banc"
# The group has its number too: PostgreSQL's image gives it the password to read.
RUN groupadd --gid 10001 banc \
    && useradd --system --uid 10001 --gid banc --no-create-home --shell /usr/sbin/nologin banc \
    && install -d -o banc -g banc -m 0700 /var/lib/banc /run/banc
# The volume of the library's password takes its rights from the first container
# that mounts it, this one or PostgreSQL's: the same in both images. The owner
# is PostgreSQL's account there.
RUN install -d -o 999 -g banc -m 2750 /var/lib/banc-postgres
COPY --from=server /src/target/release/banc-server /usr/local/bin/banc-server
COPY --from=admin /src/ui/dist/ /usr/share/banc/admin/
COPY packaging/server/entrypoint.sh /usr/local/bin/banc-entrypoint
COPY packaging/server/reset-password.sh /usr/local/bin/banc-reset-password
RUN chmod 0755 /usr/local/bin/banc-entrypoint /usr/local/bin/banc-reset-password
USER banc
VOLUME /var/lib/banc
# HTTP: API, web admin and relay. UDP: optional direct iroh connections.
EXPOSE 8080/tcp 443/udp
HEALTHCHECK --interval=10s --timeout=3s --start-period=5s --retries=6 \
    CMD ["bash", "-c", "exec 3<>/dev/tcp/127.0.0.1/8080"]
ENTRYPOINT ["/usr/local/bin/banc-entrypoint"]
