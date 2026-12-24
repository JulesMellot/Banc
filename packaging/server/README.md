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

## The file cache

Off until you give it space. With it, a workstation that the depot cannot reach leaves its proxies and media on the server before it is turned off, and the depot takes them later ([details](../../docs/server.md#file-cache)). These files count in the bandwidth of the VPS.

Set `BANC_CACHE_QUOTA_GB` to a number of GB, for example `50`, in the same place as the variables below, then deploy again. Remove it to turn the cache off: what is there stays until the depot has it.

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

The backups are on the same server as the database: they undo a mistake, not the loss of the server. For that, the latest one goes to the depot every night, with the [backup of the server](#backup-on-the-depot).

### Restoring a backup

In the **Terminal** of the `banc-postgres-backup` service (on a plain VPS, put `docker compose exec banc-postgres-backup` in front):

```sh
banc-postgres-restore                          # lists the backups
banc-postgres-restore 20261222T130000Z.backup  # restores that one
banc-postgres-restore latest                   # or the last hourly one
banc-postgres-restore -                        # or the one given on standard input
```

Times are in UTC. Ask the editors to close their projects first: the command cuts their connections. It loads the backup next to the library before replacing it, so a damaged file changes nothing. It also saves the library's last state in a file ending in `-before-restore.backup`, which restores the same way. The last five of those are kept.

The files are in the custom format of `pg_dump`, the one Resolve restores.

## Backup on the depot

Every night after 02:00 UTC, the server makes one encrypted file of what a new server cannot make again, and the [depot](../depot/README.md) fetches it. There is nothing to set up. It needs an admin key and a depot in the team. The page **Sauvegardes** of the web admin shows the last good backup: one that the depot wrote, read again from its disk and confirmed. It warns when that one is more than 48 hours old, and has a button to make one now.

**The recovery code of the admin key opens it, and nothing else does.** Neither the server nor the NAS can read it. Keep that code away from both, on paper or in a password manager. If the admin key is replaced, a new backup is made at once, and the older ones still need the older code: the page lists which keys open the backups you have.

A backup holds:

| Inside | Why |
|---|---|
| The database | Machines, admins, projects, the list and history of the files, templates, the signed manifest, settings such as the public address |
| The server's identity (`server.key`) | The machines know the server by it: with another one, every machine would have to join again |
| The latest backup of the shared library, and its password | Only when PostgreSQL is turned on. It can be an hour older than the rest |

It does not hold:

| Left out | What to do |
|---|---|
| The files of the packages, installers of Resolve included | They weigh gigabytes. The restore lists the missing ones: add the same files again on the page **Paquets**, and the published manifest works as before |
| The environment variables (`BANC_DOMAIN`, `COMPOSE_PROFILES`…) | Set them again. Write down the ones you use |
| The files of the projects | They are on the depot already |
| Logs, and the backups themselves | Nothing |

## Restoring a lost server

You need the NAS, the recovery code of the admin key, a computer with a terminal, and a new server on **the same domain name**. Count an hour. The workstations keep their files and go on working on them in the meantime.

Never type the recovery code on the server or on the NAS: it signs what the workstations install.

**1. Take the last backup out of the NAS.** Over SSH to the NAS, or in its folder if the depot uses a shared one (`identities/…/backups`, the last file by name):

```sh
docker exec banc-depot-depot-1 banc-latest-backup --list   # dates, in UTC
docker exec banc-depot-depot-1 banc-latest-backup > banc.backup
```

`docker ps` gives the container's name if it is another one. Copy `banc.backup` to your computer.

**2. Open it on your computer.** Banc must be installed there, but it does not have to be in the team. In a terminal, in the folder of the file, run the line of your system, then type the recovery code when asked:

```sh
/Applications/Banc.app/Contents/MacOS/banc-agent backup open banc.backup restored
"C:\Program Files\Banc\banc-agent.exe" backup open banc.backup restored
```

It checks the whole file and creates the folder `restored`. If the code belongs to another admin key, it says so. If the file is damaged or incomplete, it writes nothing: take an earlier one with `banc-latest-backup <name>`.

**3. Install a new server** as at the beginning of this page, **without creating an admin**. Point the domain to it, with the same variables as before. If you had the shared library, turn it on now.

**4. Give it the backup.** From your computer, in the folder `restored`. `banc-server-1` stands for the container's name, that `docker ps` shows on the server. On Windows, use the Command Prompt: PowerShell damages the file.

```sh
ssh root@<server> docker exec -i banc-server-1 banc-restore < server.restore
```

It checks the backup before it accepts it, says how old it is, and lists the packages to upload again. Then restart the service (**Restart** on the platform, or `docker compose restart banc-server`). Whatever the new server held is moved to `before-restore-1` in its volume, not deleted.

**5. The shared library**, if you had it. The first line gives it back the password that the workstations know, the second its projects:

```sh
ssh root@<server> docker exec -i banc-postgres-1 banc-postgres-password < library.password
ssh root@<server> docker exec -i banc-postgres-backup-1 banc-postgres-restore - < library.backup
```

**6. Check.** Sign in with your usual password. The machines come back online by themselves within a few minutes. Then:

- **Machines revoked after the backup are active again: revoke them again first.** A machine that joined after it needs a new invitation.
- Upload the packages that step 4 listed. If you published a manifest after the backup, publish it again from the window: the workstations refuse an older one.
- Files published after the backup come back with the next synchronization of a workstation that has them.
- On the page **Sauvegardes**, make a backup now.
- Delete the folder `restored` and `banc.backup` from your computer: they hold the server's identity and the library's password in clear.

`packaging/server/restore-test.sh` runs these steps in containers, before every publication of the images.

## Updating

Redeploy the service on your platform, or run `docker compose pull && docker compose up -d` on a plain VPS.
