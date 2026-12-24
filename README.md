# Banc

**Every DaVinci Resolve workstation in your team, set up the same way. No VPN, no shared drive to mount, no "it works on my machine".**

An editor installs Banc, clicks an invitation link, and that's it. Banc checks their workstation, installs the plugins, fonts, LUTs and Fusion templates the team uses, fetches the media of the project they open, and launches Resolve on it. Everything they add to the project, rushes, music, graphics, renders, reaches the rest of the team without them thinking about it.

Mac, Windows and Linux. One small server on a VPS. A NAS as the permanent depot.

> Internal tool, built in the open. Banc is in active development: see [where it stands](#where-it-stands).

**Guides, in French:** [pour les monteurs](docs/guides/monteur.md) · [pour l'administrateur](docs/guides/administrateur.md)

## Why it's different

- **One click to join.** Install, type the computer's administrator password once, click the link. No terminal, no config file. The installers are not signed yet, so macOS and Windows show a warning the first time: the [guide](docs/guides/monteur.md) gives the steps.
- **Peer to peer first.** Machines connect directly to each other over [iroh](https://iroh.computer), across NATs, on the LAN or across the world. The VPS coordinates and only carries media as a last resort.
- **No VPN, no open port.** Every machine dials out. The server exposes one port, 443. Workstations and the NAS expose nothing.
- **The server cannot take over your machines.** What a workstation installs is described in a manifest signed with the admin's key, which never leaves the admin's computer. A compromised VPS can't get a single command run.
- **Banc follows you, not the other way around.** Drag a file into the timeline however you like: Banc notices, publishes it, and catches up behind you.
- **Nothing ever disappears on its own.** Published files are only deleted by an admin. A local file is only freed once the depot has confirmed its copy.
- **Light enough to forget.** Under 15 MB of RAM and 0% CPU at rest for the agent. Nothing happens while Resolve is closed, unless you asked for it.
- **Real disks.** No virtual drive, no kernel extension, no FUSE: a normal local volume, at the same path on every machine.

## How it works

```
                   VPS · banc-server (port 443 only)
          API · web admin · iroh relay · cache · coordination
                               │
                 outbound connections only (QUIC)
     ┌────────────┬────────────┼────────────┬────────────┐
   Mac         Windows       Linux       Render       NAS depot
 workstation  workstation  workstation  (optional)
     └──────────── direct peer-to-peer when possible ────┘
```

- **`banc-server`** on the VPS: invitations, machines, the team's manifest, the relay, the render queue. One Docker image, deployable on Coolify or Dokploy in a few clicks.
- **The agent**, a system service on each machine: checks the workstation, installs what is missing, moves files, installs signed updates once someone agrees, with automatic rollback.
- **The tray icon and the window**: what the editor sees. The window only runs while it is open.
- **The depot** on the NAS: keeps a copy of everything that has been published. A Docker image for Synology and QNAP: [`packaging/depot/README.md`](packaging/depot/README.md).

Every file is identified by its BLAKE3 hash and verified before it is used. Every package and every update is signed.

## Where it stands

Every lot of the roadmap is written and passes in CI, except the signed installers for macOS and Windows. **Nothing has been tested yet with a real DaVinci Resolve, nor by a real team**: try it on projects that do not matter, and keep your usual backups.

| | |
|---|---|
| Joining a team | Invitation link, machine identity, inventory, `.dmg`, `.exe`, `.deb` and `.rpm` |
| The workstation | Plugins, fonts, templates and the installer of Resolve, from a manifest signed by the admin |
| Projects | Shared folders, history, versions of the edit, opening in Resolve, the shared Resolve library |
| Media | Verified copy of camera cards, proxies, originals on demand, freeing space once the depot has proved its copy |
| Renders | Finished renders published, renders asked for later or on another machine |
| Looking after it | Encrypted backups, archiving, a page that says whether something can be lost today, signed updates that a person agrees to |

What is left, and the tests to do by hand, are in [`docs/ROADMAP.md`](docs/ROADMAP.md).

## Install the server

The server is a prebuilt image, `ghcr.io/julesmellot/banc-server` (amd64, arm64), that runs comfortably on a 2 GB VPS. On Coolify or Dokploy, point it at this repository's `docker-compose.yml` and give it a domain: there is nothing else to fill in. Step by step, including a plain VPS with Caddy: [`packaging/server/README.md`](packaging/server/README.md).

The workstation app for macOS (`.dmg`, Apple silicon and Intel), Windows (`.exe`) and Linux (`.deb`, `.rpm`, x86_64) is attached to each [release](https://github.com/JulesMellot/Banc/releases). `cargo xtask dist` builds the binaries alone.

## Build it

Rust (stable, pinned in `rust-toolchain.toml`), Tokio, iroh, axum and SQLite on the back; Svelte and Tauri 2 for the interface.

```bash
cargo xtask hooks   # enable the commit message check
cargo xtask check   # run everything CI runs
```

| To read | For |
|---|---|
| [`docs/guides/monteur.md`](docs/guides/monteur.md) | Editors: use Banc every day (in French) |
| [`docs/guides/administrateur.md`](docs/guides/administrateur.md) | The admin: set up and look after a team (in French) |
| [`docs/PLAN.md`](docs/PLAN.md) | The specification |
| [`docs/ROADMAP.md`](docs/ROADMAP.md) | The current status and the work left, lot by lot |
| [`CLAUDE.md`](CLAUDE.md) | Principles, stack, decisions and code rules |
| [`docs/development.md`](docs/development.md) | Tools to install, dev servers, checks |
| [`docs/server.md`](docs/server.md) | The server, enrollment, the HTTP API |
| [`docs/workstation.md`](docs/workstation.md) | The agent, the window, the tray icon |
| [`docs/diagnostics.md`](docs/diagnostics.md) | Collect and share a report from the VPS |
| [`docs/peer-files.md`](docs/peer-files.md) | Publish, replicate and fetch files |
| [`docs/ingest.md`](docs/ingest.md) | Copy a camera card, and when it can be formatted |
| [`docs/notifications.md`](docs/notifications.md) | Who is told what, and the messages to Discord, Slack or ntfy |
| [`docs/ci.md`](docs/ci.md) | Workflows, releases, GitHub settings |
| [`docs/measurements.md`](docs/measurements.md) | Memory and CPU at rest, phase by phase |
| [`docs/resolve-bridge.md`](docs/resolve-bridge.md) | How Banc talks to Resolve, and its self-test |
| [`docs/resolve-behavior.md`](docs/resolve-behavior.md) | What Resolve does on real machines |
| [`docs/prototypes.md`](docs/prototypes.md) | What we learned from Resolve itself |

## License

Proprietary. All rights reserved.
