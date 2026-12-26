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
3. Open TCP 80 and TCP 443 on the firewall, nothing else. UDP 443 is not needed: see [direct links](#direct-links).
4. `docker compose up -d`
5. `docker compose exec banc-server cat /var/lib/banc/setup-token` gives the first-admin code for `https://<domain>`.

## Direct links

Workstations talk to the server directly, without going through its relay, and no port has to be opened for it ([how](../../docs/server.md#direct-links-with-no-open-port)). The only condition is that UDP can go out, which is the case nearly everywhere. To check, in the service's **Terminal**:

```sh
banc-check-udp
```

It takes a few seconds, changes nothing, and the server may run meanwhile. It asks two services outside which address they see, and says whether they see the same port. On a plain VPS: `docker compose exec banc-server banc-check-udp`.

These two services belong to the authors of iroh and see the public address of your server and workstations, nothing else. Set `BANC_ADDRESS_DISCOVERY` to other names separated by commas to use yours, or to `off` for none: everything then goes through the relay. It applies to the whole team.

The videos of the links go straight from the NAS to the browser in the same way ([how, and who sees what](../../docs/server.md#the-video-straight-from-the-nas)). Browsers need another kind of service: by default `stun.cloudflare.com` and `stun.nextcloud.com`, which see the public address of the viewer and of the NAS. `BANC_REVIEW_DISCOVERY` changes them in the same way, and `off` sends these videos through the server only. `BANC_ADDRESS_DISCOVERY` set to `off` does so too, and set to services of your own it asks nobody else until you also name some here.

## Forgotten admin password

In the service's **Terminal** on Coolify or Dokploy, run:

```sh
banc-reset-password
```

On a plain VPS, run `docker compose exec banc-server banc-reset-password` instead.

The command prints the admin's name and a new random password, which works at once without a restart. It closes every open session of that admin and turns off their two-step sign-in, so it also helps after losing the telephone and the recovery codes. With several admins, add the name: `banc-reset-password jules`. The team's admin key and the enrolled machines do not change.

To choose the password yourself, add `--choose`: the command asks for it twice, without showing what you type, and does everything else in the same way.

```sh
banc-reset-password --choose
```

On a plain VPS: `docker compose exec banc-server banc-reset-password --choose`. Never write the password on the command line. After many failed attempts, signing in with a chosen password may have to wait up to 15 minutes.

If you still know your password, you do not need the terminal: change it in the web admin, under "Réglages", then "Connexion", then "Changer le mot de passe".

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

Two people can only have the same project open if everything knows how to connect their Resolves: the server, PostgreSQL and Banc on each workstation. After an update from an older version, redeploy the application, which downloads both images again, then update Banc on the workstations. Until then the library works for one person at a time in a project, and Banc says which machine to update.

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

### Changing the version of Resolve

A newer Resolve upgrades the shared library for good: an older one can no longer open it. So the whole team changes on one day. You need an admin key and a [depot](../depot/README.md), connected on that day: **without a backup confirmed by the depot, the change does not start.**

1. Try the new version and its installer on a machine that does not matter, on a copy of a project.
2. On the page **Logiciels**, click **Prévoir un changement de version de Resolve**. Give the version, the date and the installers, save, then click **Publier** on **Logiciels** and sign in the application. Leave the current version as it is.
3. Until the date, nothing changes, and the workstations download the installer. The page shows which ones have it. You can postpone or cancel, up to the moment a workstation opens the library in the new version.
4. At the date, Banc asks everyone to quit Resolve, waits for the last one, backs the library up and waits for the depot. The page shows who is still there. Banc cuts nobody: call them.
5. Then each person clicks to install. The first one who opens Resolve upgrades the library, and the others wait. If Resolve has finished and the page does not notice it, click **La bibliothèque est à jour**.
6. On an updated workstation, with Resolve open, run `banc-session bridge-check` ([how](../../docs/resolve-bridge.md#the-self-test)). Then publish the packages once more: the new version is already filled in as the required one.

A server deployed before this feature needs the new Compose file for the backup to be made at once. With the old one, step 4 can wait for the hourly backup, up to an hour.

#### Going back

**Before the library is upgraded**, cancel on the page. The library has not changed. A workstation that already installed the new version stays out of it, and needs the old one again: put the installers of the old version under **Installateurs de Resolve**, tick **Remplacer aussi une version plus récente**, and publish.

**After it**, the work done since the change is lost for the library: export what matters from Resolve first (File > Export Project), although an older version may refuse it. Then:

1. If the page still says that a workstation upgrades the library, click **La bibliothèque est à jour**. That only ends the change.
2. Plan a change to the **old** version, as above: its number, a date in a few minutes, its installers, and **Remplacer aussi une version plus récente** ticked. Sign it. Ask everyone to quit Resolve, and **not to open it again before you say so**.
3. Wait until the page says that the library is saved and that the version can be installed.
4. Restore the library as it was before the first change, in the **Terminal** of `banc-postgres-backup`. The page gave the name of the file, and the list shows it, the last three being kept:

   ```sh
   banc-postgres-restore                                              # the list
   banc-postgres-restore 20270115T190412Z-before-switchover.backup    # the one of the first change, not of this one
   ```

   On a plain VPS, put `docker compose exec banc-postgres-backup` in front of both. The library in the new version is kept too, in a file ending in `-before-restore.backup`.
5. Install the old version on each workstation, from Banc. Open Resolve on one of them and check the projects. Then tell the others.

If that file is gone, the depot has it: take the backup of the server of that day (`banc-latest-backup --list`), open it as in steps 1 and 2 of [Restoring a lost server](#restoring-a-lost-server), and give `library.backup` to `banc-postgres-restore -`. Leave the rest of the backup alone.

A server rebuilt from a backup made during a change starts again at the step it was at. If the library stays closed for nothing, cancel or postpone on the page.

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
| The files of the packages, installers of Resolve included | They weigh gigabytes. The restore lists the missing ones: add the same files again on the page **Logiciels**, and the published manifest works as before |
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

The version is at the bottom of the menu of the web admin. **Réglages** adds the date and the commit, since two images in a row may have the same number. The home page says when a workstation has a newer version than the server.

An image is ready about 15 minutes after a merge into `main`. A platform that redeploys by itself at each change of the repository therefore takes the previous one: turn that off (**Auto Deploy** on Coolify) and redeploy by hand.
