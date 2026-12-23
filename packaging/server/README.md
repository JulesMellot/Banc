# Installing the Banc server

The server is one Docker image, `ghcr.io/julesmellot/banc-server`, for amd64 and arm64. Nothing is compiled on your server. Everything goes through one HTTP port, 8080: the API, the web admin and the relay.

There is no setting to fill in. The server learns its address when you create the first admin. Its data lives in the `banc-data` volume: keep it, it holds the team's database and the server's identity.

For a JSON report from the web admin or the VPS shell, see [team diagnostics](../../docs/diagnostics.md).

## On Coolify

1. Point your domain's DNS record to the Coolify server.
2. **New Resource**, then **Public Repository**, and paste `https://github.com/JulesMellot/Banc`.
3. Set **Build Pack** to **Docker Compose** and continue.
4. Give the `banc` service your domain, in `https://`, for example `https://banc.mycompany.com`.
5. **Deploy**.
6. In the service's **Terminal**, run `cat /var/lib/banc/setup-token`.
7. Open `https://banc.mycompany.com`, enter that code and create your admin account.

## On Dokploy

1. Point your domain's DNS record to the Dokploy server.
2. Create a **Compose** service from the Git repository `https://github.com/JulesMellot/Banc`, branch `main`, path `./docker-compose.yml`.
3. In **Domains**, add your domain for the service `banc`, port `8080`, with HTTPS.
4. **Deploy**, then follow steps 6 and 7 above.

## On another platform

Deploy `docker-compose.yml` from this repository, or run the image with a volume on `/var/lib/banc`, and send HTTPS traffic to port 8080. The proxy must allow WebSocket upgrades and pass the `X-Forwarded-Host` and `X-Forwarded-Proto` headers.

Create the first admin through the `https://` address: the server refuses to learn a plain `http://` one. If the address changes later, set `BANC_DOMAIN` to the new domain and redeploy.

## On a plain VPS

Docker with Compose is enough. Caddy obtains the certificate.

1. Copy `compose.yaml`, `Caddyfile` and `.env.example` to the VPS.
2. `cp .env.example .env`, then set `BANC_DOMAIN` and `BANC_PUBLIC_IP`.
3. Open TCP 80, TCP 443 and UDP 443 on the firewall, nothing else.
4. `docker compose up -d`
5. `docker compose exec banc-server cat /var/lib/banc/setup-token` gives the first-admin code for `https://<domain>`.

## Forgotten admin password

In the service's **Terminal** on Coolify or Dokploy, run:

```sh
banc-reset-password
```

On a plain VPS, run `docker compose exec banc-server banc-reset-password` instead.

The command prints the admin's name and a new random password, which works at once without a restart. It closes every open session of that admin and turns off their two-step sign-in ("Sécurité" page of the web admin), so it also helps after losing the telephone and the recovery codes. With several admins, add the name: `banc-reset-password jules`. The team's admin key and the enrolled machines do not change.

## The shared Resolve library

The team's projects live in one shared Resolve library, a PostgreSQL database next to the server. It is off until you turn it on, and a server without it downloads and runs nothing more.

| Where | How to turn it on |
|---|---|
| Coolify | **Environment Variables**: add `COMPOSE_PROFILES` with the value `collaboration`, then **Redeploy** |
| Dokploy | **Environment**: add `COMPOSE_PROFILES=collaboration`, then **Deploy** |
| Plain VPS | Uncomment `COMPOSE_PROFILES=collaboration` in `.env`, then `docker compose up -d`. A server installed before this feature needs the new `compose.yaml` first. |

There is nothing else to fill in: the password is generated at the first start. The database has no public port, and Banc is the only way in. Do not add a domain or a port to `banc-postgres`.

The server notices the library within a few seconds, without a restart. On each workstation, open Banc with Resolve open: the window shows four values to paste once into Resolve, then opens the library by itself.

To turn it off, remove the variable and deploy again. If `banc-postgres` and `banc-postgres-backup` are still running, stop the application and start it again. The data, the backups and the password stay in their volumes, so workstations still see a library, but an unreachable one.

### Backups

The library is backed up when it starts, then every hour, in the `banc-backups` volume. Banc keeps the last 24 backups, then the last one of each day for 14 days. `BANC_BACKUP_KEEP_HOURLY` and `BANC_BACKUP_KEEP_DAILY` change these numbers. If backups fail for two hours, the `banc-postgres-backup` service becomes unhealthy, and its logs say why.

The backups are on the same server as the database: they undo a mistake, not the loss of the server. Until Banc copies them to the depot, copy them elsewhere yourself.

### Restoring a backup

In the **Terminal** of the `banc-postgres-backup` service (on a plain VPS, put `docker compose exec banc-postgres-backup` in front):

```sh
banc-postgres-restore                          # lists the backups
banc-postgres-restore 20261222T130000Z.backup  # restores that one
banc-postgres-restore latest                   # or the last hourly one
```

Times are in UTC. Ask the editors to close their projects first: the command cuts their connections. It loads the backup next to the library before replacing it, so a damaged file changes nothing. It also saves the library's last state in a file ending in `-before-restore.backup`, which restores the same way. The last five of those are kept.

The files are in the custom format of `pg_dump`, the one Resolve restores.

## Updating

Redeploy the service on your platform, or run `docker compose pull && docker compose up -d` on a plain VPS.
