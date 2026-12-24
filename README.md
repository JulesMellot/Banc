<p align="center"><img src="ui/src-tauri/icons/128x128.png" alt="" width="96"></p>

<h1 align="center">Banc</h1>

<p align="center"><b>A team of editors on DaVinci Resolve, each at home, working as if they shared one edit suite.</b></p>

<p align="center">
<a href="https://github.com/JulesMellot/Banc/releases/latest">Download</a> ·
<a href="docs/guides/monteur.md">Guide du monteur</a> ·
<a href="docs/guides/administrateur.md">Guide de l'administrateur</a>
</p>

Banc sets up every Resolve workstation the same way, sends the media to the people who need it, and keeps a copy of everything on your NAS. It runs on macOS, Windows and Linux, with one small server and no VPN.

> [!WARNING]
> **Banc has not been used yet with a real DaVinci Resolve, nor by a real team.** Its features are written and pass automatic tests. The [tests on real machines](docs/ROADMAP.md#7-what-only-a-person-can-do) are next. Until then, use copies of projects and keep your usual backups.

![A project in the Banc window: its media, here or only on the NAS, and which camera cards may be formatted](docs/guides/images/projet.png)

<sub>The interface is in French.</sub>

## What it does

**For editors**

- **Join with a link.** Install Banc, click the invitation. It installs the plugins, fonts, LUTs and templates of the team.
- **Open a project in one click.** Banc fetches the proxies, sounds and graphics, then starts Resolve on the shared project. Several people can work in it at the same time.
- **Copy a camera card safely.** Every file is read back and compared. Banc says when the card can be formatted, and only once the NAS has proved that it holds every file.
- **Import from anywhere.** A sound dragged from Downloads is copied into the project and reaches the team.
- **Fetch the originals of one timeline** for the grade, instead of all the rushes.
- **Ask for a render**, for tonight or on another machine.
- **Go back** to an earlier version of the edit, or of any file.

**For the admin**

- **One page answers "can we lose something today?"**, and names the files that exist in one place only.
- **Encrypted backups** of the server, every night, on the NAS.
- **A new version of Resolve on a date you choose**, for everyone, after a confirmed backup.
- **Archive a finished project**, free the disks, reopen it complete later.

![The first page of the web admin: "Tout est à l'abri", everything is safe](docs/guides/images/vue-d-ensemble.png)

## How it works

```
                      your server (port 443 only)
                 coordinates, web admin, shared library
                                  │
        ┌──────────────┬──────────┴───┬──────────────┐
      Paul            Léa        render machine     NAS
      (Mac)          (PC)          (optional)    (the depot)
        └────────── files, directly between them ────┘
```

- **The server** says who is in the team and what each project contains. Files only go through it when two machines cannot reach each other.
- **The NAS**, or depot, keeps a copy of every published file.
- **Each workstation** runs a small service, an icon, and a window that you open when you need it.

### What you can count on

- **Nothing published is deleted without the admin.** A file only leaves a workstation when someone asks, once the depot has proved its copy.
- **The server cannot install anything on a workstation.** Every package is signed on the admin's computer, with a key that never leaves it.
- **No open port** on the workstations or the NAS. Every machine connects outwards.
- **Ordinary disks.** No virtual drive, no kernel extension.
- **It stays out of the way.** The service takes less than 15 MB of memory at rest, and nothing is published by itself while Resolve is closed.

## Get started

You need a domain name, a server with 2 GB of memory, a NAS that runs Docker, and Resolve Studio on each workstation.

1. **Server.** On Coolify or Dokploy, deploy this repository's `docker-compose.yml` and give it your domain. [All the steps](packaging/server/README.md), plain VPS included. Turn on the [shared library](packaging/server/README.md#the-shared-resolve-library): opening projects needs it.
2. **Your workstation.** Install Banc from the [latest release](https://github.com/JulesMellot/Banc/releases/latest), then create the admin key.
3. **NAS.** Install the depot: see [below](#install-the-nas).
4. **Team.** Send each person an invitation link.

The [admin's guide](docs/guides/administrateur.md) goes through all of it. The installers are not signed yet, so macOS and Windows show a warning the first time: the [editors' guide](docs/guides/monteur.md#installer-et-rejoindre-léquipe) says what to click.

### Install the NAS

The depot is one container, `ghcr.io/julesmellot/banc-server:latest-depot`, for 64-bit Synology, QNAP or any machine with Docker. It opens no port, and there is nothing to change on the router.

1. In the web admin, click **Équipe**, then **Inviter le NAS**, and copy the link.
2. On the NAS, create a project named `banc-depot` and paste the content of [`compose.yaml`](packaging/depot/compose.yaml) into it:
   - **Synology** (DSM 7.2 or later): Container Manager > Project > Create;
   - **QNAP**: Container Station 3 > Applications > Create.
3. Put the link between the quotes of `BANC_INVITE`, then start the project.

The web admin then shows the NAS online, and it fetches by itself what the team has already published. Leave room for all the files of the team: the depot keeps everything. The [depot's guide](packaging/depot/README.md) covers the choice of the folder, which is to be made before the first start, updates and backups.

### From a terminal

Banc installs the command `banc` with the application, on macOS, Windows and Linux. It helps to try things on several computers, or over SSH.

```bash
banc status          # where Banc stands on this machine
banc doctor          # what does not work, and what to do about it
banc sync Film       # publish and fetch the files of a project
banc report          # one file to send for help, without keys nor passwords
```

`banc --help` lists the rest. It only acts on the machine where it is typed. [More about it](docs/workstation.md#the-banc-command).

### Know before you start

- Banc only sees the projects of the team's shared library, never those of a local Resolve library.
- Collaboration has to be turned on by hand, once per project, in Resolve.
- The disk that holds the projects is chosen once and cannot be changed yet.

## For developers

Rust, [iroh](https://iroh.computer) and SQLite, with Svelte and Tauri for the interface.

```bash
cargo xtask hooks   # check commit messages
cargo xtask check   # everything CI runs on a pull request
```

Start with [`CLAUDE.md`](CLAUDE.md) for the principles and decisions, and [`docs/development.md`](docs/development.md) for the tools. The specification is [`docs/PLAN.md`](docs/PLAN.md), and the status [`docs/ROADMAP.md`](docs/ROADMAP.md).

<details>
<summary>Technical notes, by subject</summary>

| Subject | Notes |
|---|---|
| Server, enrollment, HTTP API | [`server.md`](docs/server.md) |
| Agent, window, tray icon | [`workstation.md`](docs/workstation.md) |
| Projects, revisions, versions | [`projects.md`](docs/projects.md) |
| Transfers, depot, cache | [`peer-files.md`](docs/peer-files.md) |
| Camera cards and proxies | [`ingest.md`](docs/ingest.md) |
| Render queue | [`render-queue.md`](docs/render-queue.md) |
| Notifications | [`notifications.md`](docs/notifications.md) |
| Talking to Resolve | [`resolve-bridge.md`](docs/resolve-bridge.md), [`resolve-behavior.md`](docs/resolve-behavior.md), [`resolve-preferences.md`](docs/resolve-preferences.md) |
| Reports for support | [`diagnostics.md`](docs/diagnostics.md) |
| CI and releases | [`ci.md`](docs/ci.md) |
| Memory and CPU at rest | [`measurements.md`](docs/measurements.md) |

</details>

## License

Proprietary. All rights reserved.
