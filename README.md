<p align="center"><img src="ui/src-tauri/icons/128x128.png" alt="" width="96"></p>

<h1 align="center">Banc</h1>

<p align="center"><b>A remote DaVinci Resolve team working as if it shared one edit suite.</b></p>

<p align="center">
<a href="https://julesmellot.github.io/Banc/">Home page</a> ·
<a href="https://github.com/JulesMellot/Banc/releases/latest">Download</a> ·
<a href="https://github.com/JulesMellot/Banc/wiki">Wiki</a> ·
<a href="docs/guides/monteur.md">Guide du monteur (FR)</a> ·
<a href="docs/guides/assistant-camera.md">Guide de l'assistant caméra (FR)</a> ·
<a href="docs/guides/administrateur.md">Guide de l'administrateur (FR)</a>
</p>

Banc sets up every DaVinci Resolve workstation the same way, transfers media peer-to-peer to whoever needs it, and keeps a verified copy on your NAS. It runs on **macOS, Windows, and Linux**, with one small self-hosted server and **no VPN**.

![A project in the Banc window: its media, here or only on the NAS, and which camera cards may be formatted](docs/guides/images/projet.png)

<sub>The interface is available in French and English.</sub>

## Why Banc?

Teams usually glue together 3 to 5 tools to edit remotely in DaVinci Resolve. Banc replaces them with one lightweight agent (~15 MB RAM at rest) and a single Docker server.

| | **Banc** | Blackmagic Cloud | LucidLink | Hedge PostLab + OffShoot | Syncthing / Resilio |
|---|---|---|---|---|---|
| **Self-hosted** | Yes (2 GB VPS + NAS) | No | No | Partial (BYO storage) | Yes |
| **No per-seat fee** | Free (non-commercial) | Paid per user/storage | Paid per seat/TB | Paid per seat | Free / Paid |
| **No VPN / open ports** | Yes (`iroh` P2P + relay) | Yes | Yes | N/A | Yes |
| **Ordinary local disks (no FUSE)** | Yes | Yes | No (virtual drive) | Yes | Yes |
| **Shared Resolve library (Postgres)** | Built-in tunnel | Built-in | DIY | No | No |
| **Plugins, fonts, LUTs & updates** | Signed manifests | No | No | No | No |
| **Safe card offload (checksum)** | Verified by NAS | No | No | OffShoot | No |
| **Timeline originals on demand** | Yes | Cloud sync | Streamed | No | Manual |
| **Remote render queue** | Built-in | No | No | No | No |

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

- **Server**: coordinates the team, hosts the web admin and optional shared Resolve PostgreSQL library. Runs on a 2 GB VPS (Coolify, Dokploy, or plain Docker).
- **NAS (depot)**: one Docker container (`ghcr.io/julesmellot/banc-server:latest-depot`) on Synology, QNAP, or any 64-bit host. Keeps a permanent copy of every published file and nightly encrypted backups.
- **Workstations**: a background service (`< 15 MB` RAM at rest), a tray icon (`< 10 MB`), and a window opened only on demand. Nothing runs while Resolve is closed.
- **Security**: the server cannot execute anything on workstations. Every manifest, package, and update is signed on the admin's computer with a key that never leaves it.

![The first page of the web admin: "Tout est à l'abri", everything is safe](docs/guides/images/vue-d-ensemble.png)

## Get started

1. **Deploy the server** — Coolify, Dokploy, or Docker Compose ([Wiki: Getting Started (Admin)](https://github.com/JulesMellot/Banc/wiki/Getting-Started-Admin)).
2. **Set up the NAS depot** — Synology, QNAP, or Docker ([Wiki: NAS Depot](https://github.com/JulesMellot/Banc/wiki/NAS-Depot)).
3. **Invite your team** — send each editor an invitation link: its page gives them the right installer, and Banc does the rest ([Wiki: Getting Started (Editor)](https://github.com/JulesMellot/Banc/wiki/Getting-Started-Editor)).

Full documentation is on the **[Wiki](https://github.com/JulesMellot/Banc/wiki)**:
[How It Works](https://github.com/JulesMellot/Banc/wiki/How-It-Works) ·
[Backups & Recovery](https://github.com/JulesMellot/Banc/wiki/Backups-and-Recovery) ·
[CLI Reference](https://github.com/JulesMellot/Banc/wiki/CLI-Reference) ·
[FAQ & Limitations](https://github.com/JulesMellot/Banc/wiki/FAQ-and-Limitations)

## Help test Banc

Banc runs with DaVinci Resolve Studio on macOS and Windows: the shared library, live collaboration between a Mac and a PC over a direct link, a NAS depot, and review links. It is still young, so keep your usual backups.

If you want to help test Banc on macOS, Windows, Linux, or a Synology/QNAP NAS:
- Pick an item from the [manual test checklist](docs/ROADMAP.md#7-what-only-a-person-can-do).
- Run `banc report` to generate a redacted diagnostic bundle (no keys or passwords included).
- Open a [GitHub Issue](https://github.com/JulesMellot/Banc/issues) with your OS, Resolve version, what worked, and what broke.

## For developers

Rust, [iroh](https://iroh.computer), SQLite, Svelte, and Tauri.

```bash
cargo xtask hooks   # enable commit-msg hook
cargo xtask check   # run all PR checks
```

See the [Technical Documentation index](https://github.com/JulesMellot/Banc/wiki/Technical-Documentation) on the wiki, or [`CLAUDE.md`](CLAUDE.md) and [`docs/development.md`](docs/development.md) in this repository.

## License

Banc is free to use, modify, and share for **non-commercial purposes** under the [PolyForm Noncommercial License 1.0.0](LICENSE) (personal projects, experiments, hobbies, education, research, charities, and non-profits).

**Using Banc for a commercial project or business?** Please reach out by opening an issue or contacting [@JulesMellot](https://github.com/JulesMellot) to discuss a commercial license.
