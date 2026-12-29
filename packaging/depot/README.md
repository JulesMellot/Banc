# The depot on a NAS

The depot keeps a copy of everything the team publishes. On a Synology or QNAP NAS it is one Docker image, `ghcr.io/julesmellot/banc-server:latest-depot`, for amd64 and arm64. A NAS with a 32-bit processor cannot run it.

It opens no port and needs nothing on the router: it connects outwards to the Banc server. It runs as a normal user, not as root.

These steps have not been tried on a real NAS yet. The names of the menus may differ a little from one version to another.

## Before you start

- The Banc server runs, and the admin key exists.
- In the web admin, click **Équipe**, then **Inviter le NAS**, and copy the link. It works once, for 7 days.
- The NAS has room for the whole catalog: the depot never deletes a file, and there is no quota.

## On Synology (DSM 7.2 or later)

1. Install **Container Manager** from the Package Center.
2. In Container Manager, open **Project**, then **Create**. Name it `banc-depot` and choose an empty folder for it.
3. As the source, choose to create a `docker-compose.yml`, and paste the content of [`compose.yaml`](compose.yaml).
4. Paste the invitation link between the quotes of `BANC_INVITE`.
5. Finish without a web portal. The project starts.

## On QNAP (Container Station 3)

1. Install **Container Station** from the App Center.
2. Open **Applications**, then **Create**. Name it `banc-depot`.
3. Paste the content of [`compose.yaml`](compose.yaml), with the invitation link between the quotes of `BANC_INVITE`.
4. **Validate**, then **Create**.

## On TrueNAS (custom app)

In the app's storage, the **Mount Path** must be exactly `/var/lib/banc`. With another path, Docker keeps the depot in a volume without a name, and TrueNAS starts the next version on an empty one. The depot then refuses to join, and its log says `NOT joining`: correct the path, the invitation has not been used.

A depot that joined before this check says `WARNING` in its log instead. Before any update, stop its container, copy the whole content of the unnamed volume to the storage with `cp -a`, then correct the Mount Path. `docker inspect` gives both folders.

## On any machine with Docker

Put the link in `compose.yaml`, then run `docker compose up -d` next to it.

## Check that it works

The container's log says `joined the team`, and the web admin shows it online in **Équipe**, under **NAS et machines de rendu**. The depot then fetches by itself what the team has already published.

The log says `invitation refused` when the link is wrong, already used or expired: create another invitation. If it says `NOT as a depot`, the invitation was for another type of machine: follow what the log says.

**Remove the link afterwards** by putting `BANC_INVITE` back to `""` the next time you edit the project. This is tidiness, not a required step: the link is single-use, and a depot that has joined ignores it at every restart.

To join without writing the link in the project, leave `BANC_INVITE` empty and run this in the container's terminal (add `--name <name>` to choose the name):

```sh
banc-agent enroll 'banc://join?...'
```

`banc status` in the same terminal shows the team and the connection, and `banc doctor` says what is wrong. The logs are those of the container (`docker logs`), or `banc logs --log-dir /var/lib/banc/logs`.

## Where the files are

Everything is in one volume, `depot-data`: the depot's identity (`secrets/machine-key`), its enrollment, its logs and the files, stored by hash. The volume survives a new container. **Deleting it deletes the depot's copies and its identity.** Snapshots or a backup of the NAS should include it, and the machine key in it must stay private.

To use a shared folder instead, replace `depot-data` in the service's `volumes` with its path, for example `/volume1/banc-depot:/var/lib/banc`, and add a line `user: "1026:100"` to the service with the numbers of the account that owns the folder (`id <account>` over SSH). Decide this before the first start.

## Backups of the server

Every night the depot also receives a backup of the Banc server, encrypted: the NAS cannot read it. They are next to the files, in `identities/<identity>/backups`, named after the date they arrived, in UTC. The depot keeps the last 10, then the last one of each of 14 days, 8 weeks and 12 months. It deletes nothing because of its age alone. Whatever the server sends, the depot refuses a file that is not an encrypted backup, one over 8 GiB, more than 10 in 24 hours, and one that would leave less than 1 GiB free.

```sh
docker compose exec -T depot banc-latest-backup --list
docker compose exec -T depot banc-latest-backup > banc.backup
```

What to do with that file: [restoring a lost server](../server/README.md#restoring-a-lost-server).

## The monthly check

Once a month, the depot reads each of its files whole, slowly and between the transfers, and compares it with its hash. A file that the disk damaged no longer counts as a copy, and the depot fetches it again from a workstation that has it. If none has it, the page **Sauvegardes** of the web admin says so, and the depot keeps what is left of the file.

## Videos watched from outside

When someone opens a link to an export, the depot sends them the video directly if both networks allow it, without any port to open. It then knows their public address, and they know the one of your network. An admin can turn this off in **Liens**. Eight people at once, and 25 MiB/s for all of them. [How it works](../../docs/server.md#the-video-straight-from-the-nas).

## Updating

After updating the server, open **Équipe → NAS et machines de rendu** in the web admin. Choose **Mettre à jour** next to one depot, or **Tout mettre à jour** for all eligible depots. Confirm the version. An offline depot takes the request when it reconnects. The page shows progress and the last ten requests per NAS.

The target is the server's numbered version. Only a newer release is accepted. The NAS needs outbound access to GitHub Releases and a persistent, executable volume at `/var/lib/banc`. The built-in supervisor downloads the agent for the NAS processor, checks the release signature and file hash, then waits for transfers, viewers and backups to finish. Only Banc restarts. The container, identity and catalog stay in place. If the new agent cannot open the store and contact the server within two minutes, the supervisor starts the old agent again. The active program in `updates/` is checked again at every container start.

If the download fails, see the container logs and retry from **Équipe**. The server image can be published before the signed release is ready. Development builds (`0.0.0`) do not update remotely.

### First upgrade and changes to the base image

Existing NAS installations need one manual image update to get the supervisor. Use the same procedure later to refresh Linux, the supervisor and the bundled command-line tools. Keep the same volume. Check the TrueNAS note above before recreating a container.

- **Synology**: in **Project**, stop `banc-depot`, then **Action**, **Build**.
- **QNAP**: in **Applications**, select `banc-depot`, **Edit**, then **Recreate** and **Update**.
- **Over SSH**, or on another machine: `docker compose pull && docker compose up -d` in the project's folder.

No second container, Docker socket or incoming port is needed.
