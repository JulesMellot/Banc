# The Banc server and its web admin. Built from the root of the repository:
#   docker build -f packaging/server/Dockerfile -t banc-server:latest .
# The NAS depot (packaging/depot) is a target of the same file, so that both
# programs share the dependencies compiled once:
#   docker build -f packaging/server/Dockerfile --target depot -t banc-server:depot .
# So is the shared library (packaging/server/postgres), which needs a small
# program of ours beside PostgreSQL:
#   docker build -f packaging/server/Dockerfile --target postgres -t banc-server:postgres .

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
# The words of the notifications.
COPY ui/src/lib/i18n/ ui/src/lib/i18n/
ARG BANC_REVISION
# The number and the date that the web admin shows. Also for the depot, which
# is built from this stage.
ARG BANC_VERSION
ARG BANC_BUILT_AT
# Optional: fewer jobs on a small machine.
ARG CARGO_BUILD_JOBS
RUN cargo build --release --locked -p banc-server --bin banc-server \
    -p banc-tunnel --bin banc-library-relay

# Only built for the depot target.
FROM server AS agent
COPY resolve-scripts/ resolve-scripts/
RUN cargo build --release --locked -p banc-agent --features viewers \
    --bin banc-agent --bin banc

FROM debian:trixie-slim AS depot
LABEL org.opencontainers.image.source="https://github.com/JulesMellot/Banc"
# The agent checks the server's certificate against the system's authorities.
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates tini \
    && rm -rf /var/lib/apt/lists/*
# /run/banc is open to every account, like /tmp: on a NAS, `user:` may name the
# owner of the shared folder that holds the volume.
RUN groupadd --gid 10001 banc \
    && useradd --system --uid 10001 --gid banc --no-create-home --shell /usr/sbin/nologin banc \
    && install -d -o banc -g banc -m 0700 /var/lib/banc \
    && install -d -m 1777 /run/banc
COPY --from=agent /src/target/release/banc-agent /usr/local/bin/banc-agent
# For `docker exec`: banc status, banc doctor.
COPY --from=agent /src/target/release/banc /usr/local/bin/banc
COPY --chmod=0755 packaging/depot/entrypoint.sh /usr/local/bin/banc-depot
COPY --chmod=0755 packaging/depot/latest-backup.sh /usr/local/bin/banc-latest-backup
USER banc
VOLUME /var/lib/banc
# No EXPOSE: the depot only connects outwards.
ENTRYPOINT ["/usr/local/bin/banc-depot"]

# The team's shared Resolve library: PostgreSQL, its hourly backups and the
# command that restores one. The major version is also in the image's tag
# (postgres-18): the data of one major version cannot be read by the next.
FROM postgres:18-trixie AS postgres
LABEL org.opencontainers.image.source="https://github.com/JulesMellot/Banc"
# Same group id as the server's image, which reads the library's password and
# its latest backup.
RUN groupadd --gid 10001 banc && usermod --append --groups banc postgres \
    && install -d -o postgres -g banc -m 2750 /var/lib/banc-postgres /var/lib/banc-backups \
    && install -d -o 10001 -g banc -m 0755 /var/lib/banc-backup-requests
COPY --from=server /src/target/release/banc-library-relay /usr/local/bin/banc-library-relay
COPY packaging/server/postgres/pg_hba.conf /etc/banc-postgres/pg_hba.conf
COPY --chmod=0755 packaging/server/postgres/create-library.sh /docker-entrypoint-initdb.d/create-library.sh
COPY --chmod=0755 packaging/server/postgres/entrypoint.sh /usr/local/bin/banc-postgres
COPY --chmod=0755 packaging/server/postgres/backup.sh /usr/local/bin/banc-postgres-backup
COPY --chmod=0755 packaging/server/postgres/restore.sh /usr/local/bin/banc-postgres-restore
COPY --chmod=0755 packaging/server/postgres/password.sh /usr/local/bin/banc-postgres-password
USER postgres
VOLUME ["/var/lib/banc-postgres", "/var/lib/banc-backups"]
# Over TCP: during the first start, PostgreSQL only answers on its socket.
HEALTHCHECK --interval=10s --timeout=3s --start-period=60s --retries=6 \
    CMD ["pg_isready", "--quiet", "--host=127.0.0.1", "--username=banc", "--dbname=banc"]
ENTRYPOINT ["/usr/local/bin/banc-postgres"]

FROM debian:trixie-slim
LABEL org.opencontainers.image.source="https://github.com/JulesMellot/Banc"
# The group has its number too: PostgreSQL's image gives it the password to read.
RUN groupadd --gid 10001 banc \
    && useradd --system --uid 10001 --gid banc --no-create-home --shell /usr/sbin/nologin banc \
    && install -d -o banc -g banc -m 0700 /var/lib/banc /run/banc
# The volumes of the library's password and of its backups take their rights
# from the first container that mounts them, this one or PostgreSQL's: the same
# in both images. The owner is PostgreSQL's account there.
RUN install -d -o 999 -g banc -m 2750 /var/lib/banc-postgres /var/lib/banc-backups \
    && install -d -o banc -g banc -m 0755 /var/lib/banc-backup-requests
COPY --from=server /src/target/release/banc-server /usr/local/bin/banc-server
COPY --from=admin /src/ui/dist/ /usr/share/banc/admin/
COPY packaging/server/entrypoint.sh /usr/local/bin/banc-entrypoint
COPY packaging/server/reset-password.sh /usr/local/bin/banc-reset-password
COPY packaging/server/restore.sh /usr/local/bin/banc-restore
COPY packaging/server/check-udp.sh /usr/local/bin/banc-check-udp
RUN chmod 0755 /usr/local/bin/banc-entrypoint /usr/local/bin/banc-reset-password \
    /usr/local/bin/banc-restore /usr/local/bin/banc-check-udp
USER banc
VOLUME /var/lib/banc
# HTTP: API, web admin and relay. UDP: optional direct iroh connections.
EXPOSE 8080/tcp 443/udp
HEALTHCHECK --interval=10s --timeout=3s --start-period=5s --retries=6 \
    CMD ["bash", "-c", "exec 3<>/dev/tcp/127.0.0.1/8080"]
ENTRYPOINT ["/usr/local/bin/banc-entrypoint"]
