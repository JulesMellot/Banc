# The team's shared Resolve library: PostgreSQL, its hourly backups and the
# command that restores one. Built from its own folder:
#   docker build -t banc-server:postgres packaging/server/postgres
#
# The major version is also in the image's tag (postgres-18): the data of one
# major version cannot be read by the next.
FROM postgres:18-trixie
LABEL org.opencontainers.image.source="https://github.com/JulesMellot/Banc"
# Same group id as the server's image, which reads the library's password and
# its latest backup.
RUN groupadd --gid 10001 banc && usermod --append --groups banc postgres \
    && install -d -o postgres -g banc -m 2750 /var/lib/banc-postgres /var/lib/banc-backups \
    && install -d -o 10001 -g banc -m 0755 /var/lib/banc-backup-requests
COPY pg_hba.conf /etc/banc-postgres/pg_hba.conf
COPY --chmod=0755 create-library.sh /docker-entrypoint-initdb.d/create-library.sh
COPY --chmod=0755 entrypoint.sh /usr/local/bin/banc-postgres
COPY --chmod=0755 backup.sh /usr/local/bin/banc-postgres-backup
COPY --chmod=0755 restore.sh /usr/local/bin/banc-postgres-restore
COPY --chmod=0755 password.sh /usr/local/bin/banc-postgres-password
USER postgres
VOLUME ["/var/lib/banc-postgres", "/var/lib/banc-backups"]
# Over TCP: during the first start, PostgreSQL only answers on its socket.
HEALTHCHECK --interval=10s --timeout=3s --start-period=60s --retries=6 \
    CMD ["pg_isready", "--quiet", "--host=127.0.0.1", "--username=banc", "--dbname=banc"]
ENTRYPOINT ["/usr/local/bin/banc-postgres"]
